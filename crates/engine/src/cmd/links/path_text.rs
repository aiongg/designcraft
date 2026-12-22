//! `links.pathText`: the path a link stores, as text to paste elsewhere.

use std::path::Path;

use designcraft_doc::Asset;
use serde_json::{Value, json};

use super::{LinkSelector, embedded_copy, graphic_asset, item_asset, link_selector, linked_story};
use crate::cmd::{bad, str_param};
use crate::io::Refused;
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
    let path = Resolved::of(stored, document);
    // A line break or NUL would make more, or less, than the one line of text asked for.
    if path.text.trim().is_empty() || path.text.chars().any(char::is_control) {
        return Err(bad(ID, "the link's stored path isn't usable"));
    }
    let text = match form {
        Form::Full if path.whole && path.backslash => path.text.replace('\\', "/"),
        Form::Full => path.text,
        Form::Platform if path.whole => platform(path.text),
        Form::Platform => path.text,
        Form::Folder => {
            let folder = path.folder().ok_or_else(|| bad(ID, "the link's stored path names no folder"))?;
            if path.whole { platform(folder) } else { folder }
        }
    };
    Ok(text)
}

fn drive(path: &str) -> bool {
    matches!(path.as_bytes(), [d, b':', ..] if d.is_ascii_alphabetic())
}

/// A stored path as far as it can be resolved without the file system.
struct Resolved {
    text: String,
    /// `\` separates too: in every path but an absolute one of a Unix system, where it is part of
    /// a name. A relative path is read as the link itself is followed, with both separators.
    backslash: bool,
    /// Whether the text reads the same with another separator. It doesn't in what stays as
    /// stored: a URL that names no file here, a volume or device path, and a path relative to the
    /// current folder of a drive that isn't the document's.
    whole: bool,
}

impl Resolved {
    /// `stored` as an absolute path: itself when it is one, a file URL as the path it names, and
    /// anything else as the link itself is resolved. A relative path that can't be resolved (the
    /// document isn't saved, the web build) stays relative.
    fn of(stored: &str, document: Option<&Path>) -> Self {
        let path = |text: String| Resolved { backslash: cfg!(windows) || !text.starts_with('/'), whole: true, text };
        let as_stored = || Resolved { text: stored.to_string(), backslash: true, whole: false };
        // `\\?\C:\a` and `\\?\UNC\host\share\a` are the long spellings of `C:\a` and
        // `\\host\share\a`. Other paths in that form have no shorter one.
        if let Some(rest) = stored.strip_prefix(r"\\?\") {
            return match rest.split_at_checked(4) {
                Some((unc, share)) if unc.eq_ignore_ascii_case(r"UNC\") => path(format!(r"\\{share}")),
                _ if absolute_on_drive(rest) => path(rest.to_string()),
                _ => as_stored(),
            };
        }
        if stored.starts_with(r"\\.\") {
            return as_stored();
        }
        if stored.get(..5).is_some_and(|s| s.eq_ignore_ascii_case("file:")) {
            return craft_docpath::resolve(stored, document).map_or_else(|_| as_stored(), |p| path(p.to_string_lossy().into_owned()));
        }
        if stored.starts_with('/') || stored.starts_with(r"\\") || absolute_on_drive(stored) {
            return path(stored.to_string());
        }
        match crate::io::document_path(stored, document) {
            Ok(resolved) => path(resolved.to_string_lossy().into_owned()),
            Err(Refused::Invalid) if !drive(stored) => path(stored.to_string()),
            Err(_) => as_stored(),
        }
    }

    /// The folder holding the file it names; `None` for a bare name, a root, or a drive alone.
    fn folder(&self) -> Option<String> {
        let separates = |c: char| c == '/' || (self.backslash && c == '\\');
        let named = self.text.trim_end_matches(separates);
        let end = named.rfind(separates)?;
        let folder = named.get(..end)?.trim_end_matches(separates);
        // A root's own separator is part of its name: `/`, `C:\`, `\\?\Volume{…}\`.
        let volume = folder.strip_prefix(r"\\?\").is_some_and(|volume| !volume.contains(separates));
        if folder.is_empty() || volume || (drive(folder) && folder.len() == 2) {
            return named.get(..end + 1).filter(|root| !root.starts_with(r"\\") || volume).map(str::to_string);
        }
        // What is left of a URL or a device path without a folder.
        let prefix = matches!(folder, r"\\?" | r"\\.") || (!self.whole && folder.ends_with(':'));
        (!prefix).then(|| folder.to_string())
    }
}

/// A path from the root of a drive (`C:\a`, `C:/a`), or the drive alone.
fn absolute_on_drive(path: &str) -> bool {
    drive(path) && matches!(path.as_bytes().get(2), None | Some(b'/' | b'\\'))
}

/// The path as this system writes it. A path from another system has no form here and stays.
fn platform(path: String) -> String {
    if cfg!(windows) { path.replace('/', r"\") } else { path }
}
