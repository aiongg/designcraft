//! The pages of layout documents placed in a document (File › Place), as rows of the Links panel,
//! each with the links that came with it.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use designcraft_doc::Item;
use serde_json::{Value, json};

use super::identity::item_label;
use super::status::page_of;
use crate::Session;

/// The file of a placed page, as a window's worker looks for it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlacedFile {
    /// The path the page records, for [`Session::keep_placed_file`].
    pub path: String,
    places: Vec<PathBuf>,
}

impl PlacedFile {
    /// Whether the file is at one of its places. Asks the disk.
    pub fn is_there(&self) -> bool {
        self.places.iter().any(crate::io::is_file)
    }
}

/// The places the file of the page `placed` can be at, for a document at `document`.
fn places(placed: &designcraft_doc::PlacedPage, document: Option<&Path>) -> Vec<PathBuf> {
    let stored = [Some(&placed.path), placed.path_relative.as_ref()];
    stored.into_iter().flatten().filter_map(|p| crate::io::document_path(p, document).ok()).collect()
}

/// The files of the active document's placed pages, each once. Nothing is asked of the disk.
pub fn placed_files(s: &Session) -> Vec<PlacedFile> {
    let Some(st) = s.active() else { return Vec::new() };
    let document = st.path.as_deref().map(Path::new);
    let mut out: Vec<PlacedFile> = Vec::new();
    for placed in st.doc.placed_items().into_iter().filter_map(|it| it.placed_page.as_deref()) {
        if !out.iter().any(|file| file.path == placed.path) {
            out.push(PlacedFile { path: placed.path.clone(), places: places(placed, document) });
        }
    }
    out
}

/// The rows of the placed pages of the active document. `files` are the rows of its links to files
/// (`links.list`): those used in a placed page are repeated as its `children`, with the uses there.
/// `read`: whether the file itself may be looked for; without, what a worker found counts.
pub(crate) fn rows(s: &Session, files: &[Value], read: bool) -> Vec<Value> {
    let Some(st) = s.active() else { return Vec::new() };
    let d = &st.doc;
    let document = st.path.as_deref().map(Path::new);
    let row = |it: &Item| {
        let placed = it.placed_page.as_deref()?;
        let mut inside = BTreeSet::new();
        it.walk(&mut |i| {
            inside.insert(i.id.0);
        });
        let children: Vec<Value> = files.iter().filter_map(|row| used_in(row, &inside)).collect();
        let there = if read { Some(places(placed, document).iter().any(crate::io::is_file)) } else { s.content.placed_file(&placed.path) };
        let status = match there {
            None => "checking",
            Some(true) => "ok",
            Some(false) => "missing",
        };
        let page = page_of(d, it.id);
        Some(json!({
            "placedPage": true,
            "item": it.id.0,
            "name": placed.name,
            "label": item_label(d, it),
            "path": placed.path,
            "documentPage": u64::from(placed.page) + 1,
            "type": "Placed Page",
            "status": status,
            "page": page.map(|p| d.page_name(p)),
            "pageIndex": page,
            "layer": d.layer(it.layer).map(|l| l.name.clone()),
            "children": children,
        }))
    };
    d.placed_items().into_iter().filter_map(row).collect()
}

/// `row` with its uses among the objects `inside` alone; `None` when it has none there.
fn used_in(row: &Value, inside: &BTreeSet<u64>) -> Option<Value> {
    let uses: Vec<Value> =
        row.get("uses")?.as_array()?.iter().filter(|u| u.get("id").and_then(Value::as_u64).is_some_and(|id| inside.contains(&id))).cloned().collect();
    if uses.is_empty() {
        return None;
    }
    let mut row = row.clone();
    row["uses"] = Value::Array(uses);
    Some(row)
}
