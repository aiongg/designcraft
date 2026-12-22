//! Fill and stroke paint on an object by name: an object on a spread, one anchored in text, or the
//! image inside a frame.

use designcraft_doc::{AnchoredSel, ItemId};
use serde_json::{Value, json};

use super::CommandSpec;

/// How `object.applyPaint` (`to`) and `document.hit` name an object: its id, or for an object
/// anchored in text `{story, index, id}` with `table, row, col` in a table cell or `note` in a footnote.
pub fn target_ref(id: ItemId, anchored: Option<AnchoredSel>) -> Value {
    let Some(a) = anchored else { return json!(id.0) };
    let mut v = json!({"story": a.story.0, "index": a.index, "id": id.0});
    match a.cell {
        Some(c) if c.footnote_id().is_some() => v["note"] = json!(c.footnote_id()),
        Some(c) => (v["table"], v["row"], v["col"]) = (json!(c.table), json!(c.row), json!(c.col)),
        None => {}
    }
    v
}

pub(super) fn specs() -> Vec<CommandSpec> {
    Vec::new()
}
