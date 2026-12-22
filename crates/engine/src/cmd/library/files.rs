//! Creating, opening, saving and closing libraries.

use serde_json::{Value, json};

use super::super::{bad, ok, str_param};
use super::format;
use super::store::{Library, chosen};
use crate::{Result, Session};

/// What a call that opens a library answers.
fn opened(library: &Library) -> Value {
    json!({"library": library.handle, "id": library.id, "path": library.path, "items": library.items.len(), "readOnly": library.read_only})
}

/// Refuses `path` when it is the file of an open library, whose content would be lost.
#[cfg(not(target_arch = "wasm32"))]
fn check_free(s: &Session, path: &str, command: &str) -> Result<()> {
    let target = crate::io::write_target(path).map_err(crate::EngineError::Other)?.path;
    match s.libraries.iter().find(|library| library.disk.as_ref().is_some_and(|disk| disk.path == target)) {
        Some(library) => Err(bad(command, format!("{} is open. Close it before you replace its file", library.name()))),
        None => Ok(()),
    }
}

pub(super) fn new(s: &mut Session, p: &Value) -> Result<Value> {
    let path = str_param(p, "path").map(str::to_string);
    let mut library = Library::new(path);
    #[cfg(not(target_arch = "wasm32"))]
    if let Some(path) = library.path.clone() {
        check_free(s, &path, "library.new")?;
        library.save()?;
    }
    library.unsaved = false;
    let handle = s.libraries.add(library);
    Ok(s.libraries.get(handle).map(opened).unwrap_or_default())
}

pub(super) fn open(s: &mut Session, p: &Value) -> Result<Value> {
    const ID: &str = "library.open";
    if let Some(text) = str_param(p, "json") {
        let name = str_param(p, "name").filter(|name| !name.is_empty());
        if let Some(refused) = name.and_then(format::foreign) {
            return Err(bad(ID, refused));
        }
        let (mut library, warnings) = format::read(name.unwrap_or("The library"), text).map_err(|e| bad(ID, e))?;
        library.title = name.map(str::to_string);
        let handle = s.libraries.add(library);
        return Ok(s.libraries.get(handle).map(|library| told(library, &warnings)).unwrap_or_default());
    }
    let path = str_param(p, "path").ok_or_else(|| bad(ID, "`path` or `json` required"))?;
    let name = std::path::Path::new(path).file_name().map_or_else(|| path.to_string(), |name| name.to_string_lossy().into_owned());
    if let Some(refused) = format::foreign(&name) {
        return Err(bad(ID, refused));
    }
    open_file(s, path, &name)
}

/// `opened` with what the file's reading had to say.
fn told(library: &Library, warnings: &[String]) -> Value {
    let mut r = opened(library);
    if library.older {
        r["converted"] = json!(true);
    }
    if !warnings.is_empty() {
        r["warnings"] = json!(warnings);
    }
    r
}

#[cfg(target_arch = "wasm32")]
fn open_file(_: &mut Session, _: &str, _: &str) -> Result<Value> {
    Err(bad("library.open", "there is no file system here: give the library's text as `json`"))
}

/// Opens the file at `path`, called `name`. The file of an open library brings that one to the front, with the file's
/// content as it is now.
#[cfg(not(target_arch = "wasm32"))]
fn open_file(s: &mut Session, path: &str, name: &str) -> Result<Value> {
    use super::store::Disk;

    const ID: &str = "library.open";
    let bytes = crate::io::read_file(path).map_err(crate::EngineError::Other)?;
    let disk = Disk::of(path, &bytes);
    let here = s.libraries.iter().find(|open| disk.as_ref().is_some_and(|disk| open.disk.as_ref().is_some_and(|known| known.path == disk.path)));
    let here = here.map(|open| (open.handle, open.revision, open.disk == disk));
    if let Some((handle, _, true)) = here {
        s.libraries.activate(handle);
        let mut r = s.libraries.get(handle).map(opened).unwrap_or_default();
        r["alreadyOpen"] = json!(true);
        return Ok(r);
    }
    let text = String::from_utf8(bytes).map_err(|_| bad(ID, "not a library: it isn't text"))?;
    let (mut library, warnings) = format::read(name, &text).map_err(|e| bad(ID, e))?;
    library.path = Some(path.to_string());
    library.read_only = !crate::io::replaceable(path);
    library.disk = disk;
    let handle = match here {
        Some((handle, revision, _)) => {
            (library.handle, library.revision) = (handle, revision.saturating_add(1));
            s.libraries.put(library);
            s.libraries.activate(handle);
            handle
        }
        None => s.libraries.add(library),
    };
    let mut r = s.libraries.get(handle).map(|library| told(library, &warnings)).unwrap_or_default();
    if here.is_some() {
        r["alreadyOpen"] = json!(true);
        r["reloaded"] = json!(true);
    }
    Ok(r)
}

pub(super) fn activate(s: &mut Session, p: &Value) -> Result<Value> {
    const ID: &str = "library.activate";
    if p.get("library").is_none_or(Value::is_null) {
        return Err(bad(ID, "`library` required"));
    }
    let handle = chosen(s, p, "library", ID)?.handle;
    s.libraries.activate(handle);
    ok()
}

pub(super) fn close(s: &mut Session, p: &Value) -> Result<Value> {
    let handle = chosen(s, p, "library", "library.close")?.handle;
    s.libraries.close(handle);
    ok()
}

/// Gives a library in memory a file, or its text to someone who keeps it. A library with a file is saved at every change.
pub(super) fn save(s: &mut Session, p: &Value) -> Result<Value> {
    const ID: &str = "library.save";
    let library = chosen(s, p, "library", ID)?;
    let handle = library.handle;
    #[cfg(not(target_arch = "wasm32"))]
    {
        let path = str_param(p, "path");
        if library.path.is_some() {
            return match path {
                None => Ok(json!({"path": library.path})),
                Some(_) => Err(bad(ID, format!("{} has a file already, and every change is written to it", library.name()))),
            };
        }
        if let Some(path) = path {
            let mut library = library.clone();
            check_free(s, path, ID)?;
            library.path = Some(path.to_string());
            library.save()?;
            library.saved();
            library.revision = library.revision.saturating_add(1);
            s.libraries.put(library);
            return Ok(json!({"path": path}));
        }
    }
    let text = format::write(library)?;
    if let Some(library) = s.libraries.get_mut(handle) {
        library.saved();
    }
    Ok(json!({"json": text}))
}

pub(super) fn text(s: &mut Session, p: &Value) -> Result<Value> {
    Ok(json!({"json": format::write(chosen(s, p, "library", "library.json")?)?}))
}
