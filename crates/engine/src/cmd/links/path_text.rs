//! `links.pathText`: the path a link stores, as text to paste elsewhere.

use std::path::Path;

use designcraft_doc::Asset;
use serde_json::{Value, json};

use super::{LinkSelector, embedded_copy, graphic_asset, item_asset, link_selector, linked_story};
use crate::cmd::{bad, str_param};
use crate::{Result, Session};

const ID: &str = "links.pathText";

#[derive(Clone, Copy)]
enum Form {
    Full,
    Platform,
    Folder,
}

pub(super) fn path_text(s: &mut Session, p: &Value) -> Result<Value> {
    let form = match str_param(p, "form") {
        Some("full") => Form::Full,
        Some("platform") => Form::Platform,
        Some("folder") => Form::Folder,
        _ => return Err(bad(ID, "`form` must be full, platform or folder")),
    };
    let st = s.doc()?;
    let stored = match link_selector(p, ID)? {
        LinkSelector::Asset(id) => graphic_path(graphic_asset(&st.doc, id, ID)?)?,
        LinkSelector::Item(id) => graphic_path(item_asset(&st.doc, id, ID)?)?,
        LinkSelector::Story(id) => linked_story(&st.doc, id, ID)?.1.path.as_str(),
    };
    Ok(json!({"text": text_of(stored, st.path.as_deref().map(Path::new), form)?}))
}

/// The path `a` links to. A graphic the Links panel shows as embedded has none, also when it
/// keeps the link record Unembed uses: it doesn't follow that file.
fn graphic_path(a: &Asset) -> Result<&str> {
    a.link.as_deref().filter(|_| !embedded_copy(a)).ok_or_else(|| bad(ID, "the graphic is embedded and has no file path"))
}

/// `stored` in `form`. Stored paths come from documents: this only handles text and never asks
/// the file system.
fn text_of(stored: &str, document: Option<&Path>, form: Form) -> Result<String> {
    let path = absolute(stored, document);
    // A line break or NUL would make more, or less, than the one line of text asked for.
    if path.trim().is_empty() || path.chars().any(char::is_control) {
        return Err(bad(ID, "the link's stored path isn't usable"));
    }
    let windows = windows_shaped(&path);
    Ok(match form {
        Form::Full if windows => path.replace('\\', "/"),
        Form::Full => path,
        Form::Platform => platform(path),
        Form::Folder => platform(folder(&path, windows).ok_or_else(|| bad(ID, "the link's stored path names no folder"))?),
    })
}

/// Whether both separators separate in `path`: on Windows, and anywhere for a path with a drive
/// letter or a server's share. Elsewhere on Unix a `\` is part of a name.
fn windows_shaped(path: &str) -> bool {
    cfg!(windows) || path.starts_with(r"\\") || drive(path)
}

fn drive(path: &str) -> bool {
    matches!(path.as_bytes(), [d, b':', ..] if d.is_ascii_alphabetic())
}

/// `stored` as an absolute path: itself when it is one, a relative path resolved against the
/// document's folder, a file URL as the path it names. What can't be resolved (the document isn't
/// saved, the web build) stays as stored.
fn absolute(stored: &str, document: Option<&Path>) -> String {
    let url = stored.get(..5).is_some_and(|s| s.eq_ignore_ascii_case("file:"));
    if url {
        return craft_docpath::resolve(stored, document).map_or_else(|_| stored.to_string(), |p| p.to_string_lossy().into_owned());
    }
    // `\\?\C:\a` and `\\?\UNC\host\share\a` are the long spellings of `C:\a` and `\\host\share\a`.
    if let Some(share) = stored.strip_prefix(r"\\?\UNC\") {
        return format!(r"\\{share}");
    }
    let plain = stored.strip_prefix(r"\\?\").unwrap_or(stored);
    if plain.starts_with('/') || plain.starts_with(r"\\") || drive(plain) {
        return plain.to_string();
    }
    crate::io::document_path(plain, document).map_or_else(|_| plain.to_string(), |p| p.to_string_lossy().into_owned())
}

/// The path as this system writes it. A path from another system has no form here and stays.
fn platform(path: String) -> String {
    if cfg!(windows) { path.replace('/', r"\") } else { path }
}

/// The folder holding the file `path` names; `None` for a bare name, a root, or a drive alone.
/// `windows`: `\` separates too.
fn folder(path: &str, windows: bool) -> Option<String> {
    let separates = |c: char| c == '/' || (windows && c == '\\');
    let named = path.trim_end_matches(separates);
    let end = named.rfind(separates)?;
    let folder = named.get(..end)?.trim_end_matches(separates);
    // The root's own separator is part of its name.
    if folder.is_empty() || (drive(folder) && folder.len() == 2) {
        return named.get(..end + 1).filter(|root| !root.starts_with(r"\\")).map(str::to_string);
    }
    Some(folder.to_string())
}
