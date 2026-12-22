//! The pages of layout documents placed in a document (File › Place), as rows of the Links panel,
//! each with the links that came with it.

use std::collections::BTreeSet;
use std::path::Path;

use designcraft_doc::Item;
use serde_json::{Value, json};

use super::identity::item_label;
use super::status::page_of;
use crate::Session;

/// The rows of the placed pages of the active document. `files` are the rows of its links to files
/// (`links.list`): those used in a placed page are repeated as its `children`, with the uses there.
/// `read`: whether the file itself may be looked for.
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
        let there = || {
            let places = [Some(&placed.path), placed.path_relative.as_ref()];
            places.into_iter().flatten().any(|p| crate::io::document_path(p, document).is_ok_and(crate::io::is_file))
        };
        let status = match read {
            false => "checking",
            true if there() => "ok",
            true => "missing",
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
    let uses: Vec<Value> = row.get("uses")?.as_array()?.iter().filter(|u| u.get("id").and_then(Value::as_u64).is_some_and(|id| inside.contains(&id))).cloned().collect();
    if uses.is_empty() {
        return None;
    }
    let mut row = row.clone();
    row["uses"] = Value::Array(uses);
    Some(row)
}
