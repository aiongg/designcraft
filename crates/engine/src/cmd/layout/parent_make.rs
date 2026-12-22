//! New parents made from what the document has: from document spreads, and copies of parents.

use std::collections::BTreeSet;

use designcraft_doc::{Document, ItemId, Spread, SpreadRef};
use designcraft_geom::Vec2;

use super::parents::{parent_label_taken, parents_param};
use super::registry::apply_parent_pages;
use super::{Result, Session, Value, bad, json};
use crate::cmd::object::duplicate_from;

fn item_ids(sp: Option<&std::sync::Arc<Spread>>) -> Vec<ItemId> {
    sp.map(|sp| sp.items.iter().map(|it| it.id).collect()).unwrap_or_default()
}

/// The pages `layout.parents.fromSpread` was given (0-based), at least one.
fn source_pages(id: &str, count: usize, p: &Value) -> Result<Vec<usize>> {
    let past_end = |v: &Value| v.as_u64().is_some_and(|n| usize::try_from(n).unwrap_or(usize::MAX) >= count);
    match p.get("pages") {
        None | Some(Value::Null) => Err(bad(id, "no such page")),
        Some(Value::Array(list)) if list.is_empty() || list.iter().any(past_end) => Err(bad(id, "no such page")),
        _ => apply_parent_pages(id, count, p),
    }
}

/// `Parent`, or `Parent 2`, `Parent 3`… when the document has a parent `prefix`-`Parent`.
fn free_name(d: &Document, prefix: &str) -> String {
    let base = "Parent";
    let free = |name: &String| !parent_label_taken(d, &format!("{prefix}-{name}"), None);
    let first = base.to_string();
    if free(&first) {
        return first;
    }
    (2_u64..).map(|n| format!("{base} {n}")).find(free).unwrap_or(first)
}

/// `layout.parents.fromSpread`: one parent for each spread that holds one of `pages`, in spread
/// order.
pub(super) fn from_spread(s: &mut Session, p: &Value) -> Result<Value> {
    const ID: &str = "layout.parents.fromSpread";
    let doc = &s.doc()?.doc;
    let pages = source_pages(ID, doc.page_count(), p)?;
    let spreads: BTreeSet<usize> = pages.iter().filter_map(|abs| doc.page_loc(*abs)).map(|(si, _)| si).collect();
    s.edit(|d, _| {
        let src = d.clone();
        let mut made = Vec::with_capacity(spreads.len());
        let mut mixed = false;
        for &si in &spreads {
            let prefix = d.next_parent_prefix();
            let name = free_name(d, &prefix);
            mixed |= src.base_for_spread(si).1;
            let (id, at) = d.add_parent_from_spread(si, &prefix, &name).map_err(|e| bad(ID, e.to_string()))?;
            // One copy operation per spread, so that no text thread runs from one parent to another.
            duplicate_from(d, &src, &item_ids(src.spreads.get(si)), SpreadRef::Parent(at), Vec2::ZERO)?;
            d.keep_base_overrides(at);
            made.push(json!({"id": id.0, "prefix": prefix, "label": format!("{prefix}-{name}")}));
        }
        Ok(json!({"parents": made, "mixed": mixed}))
    })
}

/// `layout.parents.duplicate`: copies with the next free prefixes, their pages and items.
pub(super) fn duplicate(s: &mut Session, p: &Value) -> Result<Value> {
    const ID: &str = "layout.parents.duplicate";
    let originals = parents_param(ID, &s.doc()?.doc, p)?.ok_or_else(|| bad(ID, "`parent` names the parent to duplicate"))?;
    s.edit(|d, _| {
        let src = d.clone();
        let mut made = Vec::with_capacity(originals.len());
        let mut last = (Value::Null, Value::Null);
        for &id in &originals {
            let prefix = d.next_parent_prefix();
            let items = item_ids(src.parent_index(id).and_then(|i| src.parents.get(i)));
            let (new, at) = d.duplicate_parent_shell(id, &prefix)?;
            duplicate_from(d, &src, &items, SpreadRef::Parent(at), Vec2::ZERO)?;
            made.push(json!({"id": new.0, "prefix": prefix}));
            last = (json!(new.0), json!(prefix));
        }
        Ok(json!({"id": last.0, "prefix": last.1, "parents": made}))
    })
}
