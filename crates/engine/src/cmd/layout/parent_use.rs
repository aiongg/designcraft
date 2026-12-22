//! What uses the parents: finding the unused ones, deleting, and hiding or showing their items.

use std::collections::{BTreeSet, HashSet};

use designcraft_doc::{Document, SpreadRef};

use super::parents::parents_param;
use super::registry::apply_parent_pages;
use super::{Result, Session, SpreadId, Value, bad, json};

/// `layout.parents.selectUnused`: the parents no document page needs.
pub(super) fn unused(s: &mut Session, _: &Value) -> Result<Value> {
    let ids: Vec<u64> = s.doc()?.doc.unused_parents().iter().map(|id| id.0).collect();
    Ok(json!({"ids": ids}))
}

/// The parents `layout.parents.delete` was given, each once. All of them exist.
fn delete_params(id: &str, d: &Document, p: &Value) -> Result<BTreeSet<SpreadId>> {
    let given = |k: &str| p.get(k).filter(|v| !v.is_null());
    let list = match (given("id"), given("ids")) {
        (Some(_), Some(_)) => return Err(bad(id, "give `id` or `ids`, not both")),
        (None, None) => return Err(bad(id, "give `id` or `ids`")),
        (Some(v), None) => std::slice::from_ref(v),
        (None, Some(v)) => v.as_array().ok_or_else(|| bad(id, "`ids` is a list of parent ids"))?.as_slice(),
    };
    if list.is_empty() {
        return Err(bad(id, "`ids` names no parent"));
    }
    let have: HashSet<u64> = d.parents.iter().map(|sp| sp.id.0).collect();
    let mut out = BTreeSet::new();
    for v in list {
        let n = v.as_u64().ok_or_else(|| bad(id, format!("a parent id is a whole number, and {v} is not one")))?;
        if !have.contains(&n) {
            return Err(bad(id, format!("no parent {n}")));
        }
        out.insert(SpreadId(n));
    }
    Ok(out)
}

/// `layout.parents.delete`: delete parents, unapplying them wherever they are used.
pub(super) fn delete(s: &mut Session, p: &Value) -> Result<Value> {
    let doc = &s.doc()?.doc;
    let ids = delete_params("layout.parents.delete", doc, p)?;
    let unapplied = doc.pages().filter(|(_, _, pg)| pg.parent.is_some_and(|id| ids.contains(&id))).count();
    s.edit(|d, sel| {
        for id in &ids {
            d.delete_parent(*id)?;
        }
        *sel = Default::default();
        Ok(())
    })?;
    let st = s.doc_mut()?;
    if st.doc.parents.is_empty() && st.editing_parents {
        // Back on the document's pages: the local overrides kept as items there may
        // reach past a page's stored pasteboard, as on any other view switch.
        st.editing_parents = false;
        st.refresh_pasteboards();
    }
    Ok(json!({"deleted": ids.len(), "unapplied": unapplied}))
}

/// The spreads `layout.pages.parentItems` was given: those holding `pages`, or the parents' own.
fn shown_params(id: &str, d: &Document, p: &Value) -> Result<Vec<SpreadRef>> {
    let pages = p.get("pages").is_some_and(|v| !v.is_null());
    match parents_param(id, d, p)? {
        Some(_) if pages => Err(bad(id, "give `pages` or `parent`, not both")),
        Some(parents) => Ok(parents.into_iter().filter_map(|parent| d.parent_index(parent)).map(SpreadRef::Parent).collect()),
        None if !pages => Err(bad(id, "give `pages` or `parent`")),
        None => {
            let pages = apply_parent_pages(id, d.page_count(), p)?;
            if pages.is_empty() {
                return Err(bad(id, "`pages` names no page"));
            }
            let spreads: BTreeSet<usize> = pages.iter().filter_map(|abs| d.page_loc(*abs)).map(|(si, _)| si).collect();
            Ok(spreads.into_iter().map(SpreadRef::Doc).collect())
        }
    }
}

/// `layout.pages.parentItems`: show or hide parent items on whole spreads. Every page of a spread
/// gets the same value: IDML has one for the spread.
pub(super) fn show_items(s: &mut Session, p: &Value) -> Result<Value> {
    const ID: &str = "layout.pages.parentItems";
    let show = p.get("show").and_then(Value::as_bool).ok_or_else(|| bad(ID, "`show` must be true or false"))?;
    let doc = &s.doc()?.doc;
    let mut spreads = shown_params(ID, doc, p)?;
    let of_pages = matches!(spreads.first(), Some(SpreadRef::Doc(_)));
    // One without parent items beside others that have them stays as it is.
    spreads.retain(|r| doc.takes_parent_items(*r));
    if spreads.is_empty() {
        return Err(bad(ID, if of_pages { "none of these pages has a parent" } else { "none of these parents is based on another one" }));
    }
    spreads.retain(|r| doc.spread(*r).is_some_and(|sp| sp.pages.iter().any(|pg| pg.show_parent_items != show)));
    // Without an edit there is no undo step.
    if !spreads.is_empty() {
        s.edit(|d, _| {
            for r in &spreads {
                for pg in d.spread_mut(*r).into_iter().flat_map(|sp| sp.pages.iter_mut()) {
                    pg.show_parent_items = show;
                }
            }
            Ok(())
        })?;
    }
    Ok(json!({"changed": spreads.len()}))
}
