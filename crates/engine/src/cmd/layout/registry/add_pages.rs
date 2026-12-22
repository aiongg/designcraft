//! Commands for one page: Add Page, and Add Page at End of Document.

use super::super::{CommandSpec, Result, Session, Value, bad, cmd, has_doc, json};
use super::pages::insert;

/// Insert one page after page `after`, like it, or after its whole spread when that doesn't shuffle.
fn add_after(s: &mut Session, after: usize) -> Result<Value> {
    insert(s, &json!({"after": after, "join": false}))
}

/// The `page` parameter of command `id`: the 0-based index of a page of the document, if given.
fn page_param(id: &str, s: &Session, p: &Value) -> Result<Option<usize>> {
    let Some(v) = p.get("page").filter(|v| !v.is_null()) else { return Ok(None) };
    let count = s.doc()?.doc.page_count();
    let page = v.as_u64().and_then(|n| usize::try_from(n).ok()).filter(|n| *n < count);
    page.map(Some).ok_or_else(|| bad(id, format!("no page {v} (the document has {count} pages, indices are 0-based)")))
}

fn last_page(s: &Session) -> Result<usize> {
    Ok(s.doc()?.doc.page_count().saturating_sub(1))
}

pub(super) fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            "layout.pages.add",
            "Add Page",
            ["Layout", "Pages"],
            None,
            "{page?: 0-based index of the page to follow (default: in the app the active page, which is the last page selected in the Pages panel, else the page in view; without a window the last page)} → {page: the new page (0-based), pages: 1, total} — one page with the parent and the size of the page it follows; after the whole spread when that doesn't shuffle",
            has_doc,
            |s, p| {
                let page = page_param("layout.pages.add", s, p)?;
                let after = page.map_or_else(|| last_page(s), Ok)?;
                add_after(s, after)
            }
        ),
        cmd!(
            "layout.pages.addAtEnd",
            "Add Page at End of Document",
            ["Layout", "Pages"],
            Some("Cmd+Shift+P"),
            "{} → {page: the new page (0-based), pages: 1, total} — one page after the last, with its parent and size",
            has_doc,
            |s, _| {
                let after = last_page(s)?;
                add_after(s, after)
            }
        ),
    ]
}
