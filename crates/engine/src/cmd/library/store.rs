//! The open libraries: what each holds, and the one way a library changes ([`change`]).

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use serde_json::Value;

use super::super::bad;
use crate::{Result, Session};

/// The most items a library holds.
pub const MAX_ITEMS: usize = 10_000;
/// The longest name and description of an item, in characters.
pub const MAX_NAME: usize = 255;
pub const MAX_DESCRIPTION: usize = 4_096;

const NONE_OPEN: &str = "no library open";

/// What kind of objects an item holds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum ItemKind {
    #[default]
    Geometry,
    Image,
    Text,
    Grouped,
    Page,
    Mixed,
}

impl ItemKind {
    /// In the order Sort by Type puts them.
    pub const ALL: [ItemKind; 6] = [ItemKind::Geometry, ItemKind::Image, ItemKind::Text, ItemKind::Grouped, ItemKind::Page, ItemKind::Mixed];

    /// The name files and commands use.
    pub fn key(self) -> &'static str {
        match self {
            ItemKind::Geometry => "geometry",
            ItemKind::Image => "image",
            ItemKind::Text => "text",
            ItemKind::Grouped => "grouped",
            ItemKind::Page => "page",
            ItemKind::Mixed => "mixed",
        }
    }

    pub fn from_key(key: &str) -> Option<ItemKind> {
        ItemKind::ALL.into_iter().find(|kind| kind.key() == key)
    }
}

/// An object, or several that are placed together. Copying one shares its snippet and thumbnail.
#[derive(Clone, Debug)]
pub struct LibraryItem {
    /// Unique in its library.
    pub id: String,
    pub name: String,
    pub description: String,
    pub kind: ItemKind,
    /// The user chose `kind`, so an update keeps it.
    pub kind_set: bool,
    /// Milliseconds since 1970; `None` for an item of a file that has no dates.
    pub created: Option<i64>,
    pub modified: Option<i64>,
    /// How many objects it holds, those in groups not counted.
    pub objects: usize,
    /// An object in it stands for a structure element.
    pub xml: bool,
    /// A PNG at most [`super::content::THUMB_SIDE`] pixels wide and high, base64.
    pub thumb: Option<Arc<str>>,
    /// A thumbnail was tried and there is none, so it isn't tried again.
    pub(super) no_thumb: bool,
    /// A DesignCraft document whose first spread has the objects, base64.
    pub snippet: Arc<str>,
    /// Why the snippet can't be read. The item stays in the file as it is.
    pub problem: Option<String>,
}

/// An open library.
#[derive(Clone, Debug)]
pub struct Library {
    /// Names it in this session; never given to another one.
    pub handle: u32,
    /// Its file; `None` for a library in memory.
    pub path: Option<String>,
    /// What a library in memory is called: the file its text came from.
    pub title: Option<String>,
    pub id: String,
    pub items: Vec<LibraryItem>,
    pub read_only: bool,
    /// It is in memory only and has changes [`Library::saved`] doesn't know of.
    pub unsaved: bool,
    /// It comes from a file in the older form, which the first change writes anew.
    pub older: bool,
    /// Goes up with every change.
    pub revision: u64,
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) disk: Option<Disk>,
}

/// The file of a library as it was read or written last.
#[cfg(not(target_arch = "wasm32"))]
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Disk {
    /// With links followed.
    pub path: std::path::PathBuf,
    pub hash: [u8; 32],
}

impl Library {
    pub(super) fn new(path: Option<String>) -> Self {
        Library {
            handle: 0,
            path,
            title: None,
            id: format!("{}{}", random_hex(), random_hex()),
            items: Vec::new(),
            read_only: false,
            unsaved: false,
            older: false,
            revision: 0,
            #[cfg(not(target_arch = "wasm32"))]
            disk: None,
        }
    }

    /// The name of its file, or of the file its text came from, without the extension.
    pub fn name(&self) -> String {
        let stem = self.path.as_deref().or(self.title.as_deref()).and_then(|path| std::path::Path::new(path).file_stem());
        stem.map_or_else(|| "Untitled Library".to_string(), |stem| stem.to_string_lossy().into_owned())
    }

    /// An id none of its items has.
    pub(super) fn new_item_id(&self) -> String {
        loop {
            let id = random_hex();
            if !self.items.iter().any(|item| item.id == id) {
                return id;
            }
        }
    }

    /// Refuses `more` items when they don't fit.
    pub(super) fn check_room(&self, more: usize, command: &str) -> Result<()> {
        if self.items.len().saturating_add(more) > MAX_ITEMS {
            return Err(bad(command, format!("{} is full: a library holds at most {MAX_ITEMS} items", self.name())));
        }
        Ok(())
    }

    pub(super) fn check_writable(&self, command: &str) -> Result<()> {
        if self.read_only { Err(bad(command, format!("{} is read-only: nothing was changed", self.name()))) } else { Ok(()) }
    }

    /// Writes its file, which must still be the one that was read or written last. A library in memory is `unsaved` then.
    pub(super) fn save(&mut self) -> Result<()> {
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(path) = self.path.clone() {
            let bytes = super::format::write(self)?.into_bytes();
            let (known, name) = (self.disk.take(), self.name());
            crate::io::write_file_checked(&path, &bytes, || known.as_ref().map_or(Ok(()), |known| known.check(&path, &name)))
                .map_err(crate::EngineError::Other)?;
            self.disk = Disk::of(&path, &bytes);
            self.older = false;
            return Ok(());
        }
        self.unsaved = true;
        Ok(())
    }

    /// Its content is kept somewhere the session doesn't know: a file the browser downloaded.
    pub(super) fn saved(&mut self) {
        self.unsaved = false;
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl Disk {
    /// The file `path`, which holds `bytes`.
    pub(super) fn of(path: &str, bytes: &[u8]) -> Option<Disk> {
        use sha2::{Digest, Sha256};
        let path = crate::io::write_target(path).map(|target| target.path).ok().or_else(|| crate::io::canonicalize(path).ok())?;
        Some(Disk { path, hash: Sha256::digest(bytes).into() })
    }

    /// Whether the library's file still holds what this says. A file that is gone is no obstacle: nothing is lost by
    /// writing it again.
    fn check(&self, path: &str, name: &str) -> std::result::Result<(), String> {
        match crate::io::file_matches_for_write(path, &self.hash) {
            Ok(true) => Ok(()),
            Ok(false) => {
                Err(format!("the file of {name} was changed by another program since it was opened. Open the library again to use the changed file"))
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(format!("the file of {name} can't be checked for changes: {e}")),
        }
    }
}

/// The libraries open in a session. The one in front is what commands without a `library` act on.
#[derive(Clone, Debug, Default)]
pub struct Libraries {
    open: Vec<Library>,
    front: u32,
    /// The highest handle given.
    handles: u32,
}

impl Libraries {
    /// In the order they were opened.
    pub fn iter(&self) -> std::slice::Iter<'_, Library> {
        self.open.iter()
    }

    pub fn front(&self) -> Option<&Library> {
        self.get(self.front)
    }

    pub fn get(&self, handle: u32) -> Option<&Library> {
        self.open.iter().find(|library| library.handle == handle)
    }

    pub(super) fn get_mut(&mut self, handle: u32) -> Option<&mut Library> {
        self.open.iter_mut().find(|library| library.handle == handle)
    }

    /// Opens `library` in front and gives it its handle.
    pub(super) fn add(&mut self, mut library: Library) -> u32 {
        self.handles = self.handles.saturating_add(1);
        library.handle = self.handles;
        self.front = self.handles;
        self.open.push(library);
        self.handles
    }

    pub(super) fn activate(&mut self, handle: u32) {
        self.front = handle;
    }

    /// Closes the library; the one before it comes to the front when it was there, else the first.
    pub(super) fn close(&mut self, handle: u32) {
        let Some(at) = self.open.iter().position(|library| library.handle == handle) else { return };
        self.open.remove(at);
        if self.front == handle {
            self.front = self.open.get(at.saturating_sub(1)).map_or(0, |library| library.handle);
        }
    }

    /// Puts `library` in the place of the one with its handle.
    pub(super) fn put(&mut self, library: Library) {
        if let Some(here) = self.get_mut(library.handle) {
            *here = library;
        }
    }
}

pub(super) fn has_library(s: &Session) -> std::result::Result<(), String> {
    if s.libraries.front().is_some() { Ok(()) } else { Err(NONE_OPEN.into()) }
}

/// The library the handle in parameter `key` names, else the one in front.
pub(super) fn chosen<'a>(s: &'a Session, p: &Value, key: &str, command: &str) -> Result<&'a Library> {
    let Some(value) = p.get(key).filter(|v| !v.is_null()) else {
        return s.libraries.front().ok_or_else(|| bad(command, NONE_OPEN));
    };
    let handle = value.as_u64().ok_or_else(|| bad(command, format!("`{key}` must be the number of an open library")))?;
    u32::try_from(handle).ok().and_then(|handle| s.libraries.get(handle)).ok_or_else(|| bad(command, format!("no open library {handle}")))
}

/// Where the items the call names are in `library`, in the order it names them, each once: `items` (ids), else `item`
/// (an id), else `index`. Never empty.
pub(super) fn picked(library: &Library, p: &Value, command: &str) -> Result<Vec<usize>> {
    let given = |key: &str| p.get(key).filter(|v| !v.is_null());
    let places: HashMap<&str, usize> = library.items.iter().enumerate().map(|(at, item)| (item.id.as_str(), at)).collect();
    let find = |value: &Value, key: &str| {
        let id = value.as_str().ok_or_else(|| bad(command, format!("`{key}` must be the id of an item")))?;
        places.get(id).copied().ok_or_else(|| bad(command, format!("no item {id} in {}", library.name())))
    };
    if let Some(items) = given("items") {
        let items = items.as_array().filter(|items| !items.is_empty()).ok_or_else(|| bad(command, "`items` must be a list of item ids"))?;
        let mut out = Vec::with_capacity(items.len());
        let mut seen = HashSet::new();
        for item in items {
            let at = find(item, "items")?;
            if seen.insert(at) {
                out.push(at);
            }
        }
        return Ok(out);
    }
    if let Some(item) = given("item") {
        return find(item, "item").map(|at| vec![at]);
    }
    let index = given("index").ok_or_else(|| bad(command, "`item` or `index` required"))?;
    let at = index.as_u64().and_then(|i| usize::try_from(i).ok()).filter(|i| *i < library.items.len());
    at.map(|at| vec![at]).ok_or_else(|| bad(command, format!("no item {index}")))
}

/// [`picked`] for a command that acts on one item.
pub(super) fn picked_one(library: &Library, p: &Value, command: &str) -> Result<usize> {
    picked(library, p, command)?.first().copied().ok_or_else(|| bad(command, "`item` or `index` required"))
}

/// Changes library `handle` with `f` and writes its file. `f` answers whether it changed something, with what the command
/// needs from it; without a change nothing is written. When `f` or the write fails, the library stays as it was.
pub(super) fn change<T>(s: &mut Session, handle: u32, command: &str, f: impl FnOnce(&mut Library) -> Result<(bool, T)>) -> Result<T> {
    let library = s.libraries.get(handle).ok_or_else(|| bad(command, NONE_OPEN))?;
    library.check_writable(command)?;
    let mut library = library.clone();
    let (changed, out) = f(&mut library)?;
    if changed {
        if library.older {
            super::content::add_thumbs(&mut library.items);
        }
        library.save()?;
        library.revision = library.revision.saturating_add(1);
        s.libraries.put(library);
    }
    Ok(out)
}

/// Milliseconds since 1970.
pub(super) fn now() -> i64 {
    let since = web_time::SystemTime::now().duration_since(web_time::UNIX_EPOCH).unwrap_or_default();
    i64::try_from(since.as_millis()).unwrap_or(i64::MAX)
}

/// Sixteen hex digits no earlier call gave.
fn random_hex() -> String {
    use std::hash::BuildHasher;
    use std::sync::atomic::{AtomicU64, Ordering};
    static GIVEN: AtomicU64 = AtomicU64::new(0);
    // The time too: a browser gives every page the same hash keys.
    let mark = (GIVEN.fetch_add(1, Ordering::Relaxed), now());
    format!("{:016x}", std::collections::hash_map::RandomState::new().hash_one(mark))
}
