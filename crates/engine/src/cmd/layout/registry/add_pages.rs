//! Commands for one page: Add Page, Add Page at End of Document and Duplicate Page.

use super::super::duplicate_pages::{Part, duplicate};
use super::super::{CommandSpec, Result, Session, Value, bad, cmd, has_doc, json};
use super::pages::insert_pages;

/// Insert one page after page `after`, like it, or after its whole spread when that doesn't shuffle.
fn add_after(s: &mut Session, after: usize) -> Result<Value> {
    insert_pages(s, &json!({"after": after, "join": false}), false)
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
            "{page?: 0-based index of the page to follow (default: in the app the active page, which is the last page selected in the Pages panel, else the page in view; without a window the last page)} → {page: the new page (0-based), pages: 1, total, threaded: as for `layout.pages.insert`} — one page with the parent and the size of the page it follows; after the whole spread when that doesn't shuffle",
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
            "{} → {page: the new page (0-based), pages: 1, total, threaded: 0} — one page after the last, with its parent and size",
            has_doc,
            |s, _| {
                let after = last_page(s)?;
                add_after(s, after)
            }
        ),
        cmd!(
            "layout.pages.duplicatePage",
            "Duplicate Page",
            ["Layout", "Pages"],
            None,
            "{page: 0-based index of the page to copy, atEnd?: bool (Duplicate Page at End of Document)} → {page: the copy (0-based)} — one page with all its settings and guides and the objects on it (each belongs to the page its centre is over; none beside the page), right after it or, when its spread doesn't shuffle, after that spread; hidden if the page's spread is. Its text is a copy of the stories, not part of their threads",
            has_doc,
            duplicate_page
        ),
    ]
}

fn duplicate_page(s: &mut Session, p: &Value) -> Result<Value> {
    const ID: &str = "layout.pages.duplicatePage";
    let page = page_param(ID, s, p)?.ok_or_else(|| bad(ID, "missing `page`, the index of the page to copy"))?;
    let at_end = match p.get("atEnd") {
        None | Some(Value::Null) => false,
        Some(v) => v.as_bool().ok_or_else(|| bad(ID, format!("`atEnd` is true or false, not {v}")))?,
    };
    if s.doc()?.interaction.is_some() {
        return Err(bad(ID, "this document has a change in progress: finish or cancel it first"));
    }
    s.edit(|d, _| Ok(json!({"page": duplicate(d, ID, &[Part::Page(page)], at_end, None)?})))
}
