//! Allow Parent Item Overrides on Selection: which parent items pages may override.

use std::collections::HashSet;
use std::sync::Arc;

use designcraft_doc::{Document, ItemId};
use serde_json::{Value, json};

use crate::cmd::{NOTHING_SELECTED, bad};
use crate::{Result, Session};

const ID: &str = "layout.parents.allowItemOverrides";

/// `ids`, when the call gives them: item ids and nothing else, so that a mistyped list never means all items.
pub(super) fn ids_of(cmd: &str, p: &Value) -> Result<Option<Vec<ItemId>>> {
    let Some(v) = p.get("ids").filter(|v| !v.is_null()) else { return Ok(None) };
    let ids: Option<Vec<ItemId>> = v.as_array().and_then(|a| a.iter().map(|id| id.as_u64().map(ItemId)).collect());
    ids.map(Some).ok_or_else(|| bad(cmd, "`ids` is a list of item ids"))
}

/// The top-level items of the parent spreads, by whether pages may override them.
pub(super) fn parent_items_that(d: &Document, allow: bool) -> HashSet<ItemId> {
    d.parents.iter().flat_map(|sp| sp.items.iter()).filter(|it| it.allow_override == allow).map(|it| it.id).collect()
}

/// `layout.parents.allowItemOverrides`: sets the flag on `ids`, or on the selected parent items.
pub(super) fn set(s: &mut Session, p: &Value) -> Result<Value> {
    let allow = p.get("allow").and_then(Value::as_bool).ok_or_else(|| bad(ID, "`allow` is true or false"))?;
    let st = s.doc()?;
    let ids = ids_of(ID, p)?.unwrap_or_else(|| st.selection.items.clone());
    if ids.is_empty() {
        return Err(bad(ID, NOTHING_SELECTED));
    }
    let (other, same) = (parent_items_that(&st.doc, !allow), parent_items_that(&st.doc, allow));
    if let Some(id) = ids.iter().find(|id| !other.contains(id) && !same.contains(id)) {
        return Err(bad(ID, format!("item {} is not a parent item", id.0)));
    }
    let change: HashSet<ItemId> = ids.into_iter().filter(|id| other.contains(id)).collect();
    if change.is_empty() {
        return Ok(json!({"changed": 0}));
    }
    s.edit(|d, _| {
        for sp in &mut d.parents {
            if sp.items.iter().any(|it| change.contains(&it.id)) {
                for it in Arc::make_mut(sp).items.iter_mut().filter(|it| change.contains(&it.id)) {
                    Arc::make_mut(it).allow_override = allow;
                }
            }
        }
        Ok(json!({"changed": change.len()}))
    })
}
