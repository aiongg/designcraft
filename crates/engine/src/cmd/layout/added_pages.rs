//! What the commands that add pages say about them once Smart Text Reflow has run: it can add pages before the new ones.

use designcraft_doc::Document;
use serde_json::{Value, json};

/// Whether command `id` adds pages and reports the index of the first one as `page`.
pub(crate) fn reports_added_pages(id: &str) -> bool {
    matches!(
        id,
        "layout.pages.insert" | "layout.pages.add" | "layout.pages.addAtEnd" | "layout.pages.duplicatePage" | "layout.pages.duplicateSpread"
    )
}

/// Bring `report`, which is about the document `made`, up to date with the document `now`: the index of the first new page
/// and, if it is in there, the number of pages.
pub(crate) fn update_added_pages(report: &mut Value, made: &Document, now: &Document) {
    let Some(report) = report.as_object_mut() else { return };
    let page = report.get("page").and_then(Value::as_u64).and_then(|page| usize::try_from(page).ok());
    let moved = page.and_then(|page| made.page(page)).and_then(|page| now.page_positions(&[page.id]).first().copied());
    if let Some(page) = moved {
        report.insert("page".into(), json!(page));
    }
    if let Some(total) = report.get_mut("total") {
        *total = json!(now.page_count());
    }
}
