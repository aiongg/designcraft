//! Move Parent: parents go to another open document, with what their objects use.

use std::collections::HashMap;

use super::incoming_parents::{Incoming, conflicts_param};
use super::other_document::{copy_across, delete_param, has_other_document, no_change_in_progress, other_document};
use super::parents::parents_param;
use super::{CommandSpec, Result, Session, SpreadId, Value, bad, cmd, json};

const MOVE: &str = "layout.parents.moveToDocument";
const LIST: &str = "layout.parents.moveToDocument.list";
const COPY: &str = "layout.parents.copyFromDocument";
/// The command that copies a parent within one document.
const HERE: &str = "layout.parents.duplicate";

pub(super) fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            noundo "layout.parents.moveToDocument",
            "Move Parent…",
            ["Layout", "Pages"],
            None,
            "{parents: [id|\"A-Parent\"|\"A\"] | parent: id|\"A-Parent\"|\"A\", document: index of the open document they go to (not this one), deleteAfterMoving?: bool (default false: a copy), conflicts?: rename|replace} → {document, parents: [{from: label here, to: label there, id: its id there}], replaced: [label there], renamed: [{from, to}], detachedOverrides, droppedActions?, warnings?} — copies the parents with the ones they are based on, their pages and objects, and what those and their styles use that the other document lacks; an undo step in each document. A copy remembers which parent of which document it is of. A parent that the other document has a copy of, else has under the same label, needs `conflicts`: `rename` brings it in beside that one, under the next free prefix; `replace` puts it in that one's place, where a local override of an old object follows the new object of the same kind in the same place, and one without becomes an ordinary object (`detachedOverrides`). A prefix alone that is taken gets the next free one. Deleting unapplies the named parents here, as `layout.parents.delete`",
            has_other_document,
            move_to_document
        ),
        cmd!(
            query "layout.parents.moveToDocument.list",
            "List Parents to Move",
            [],
            None,
            "{parents | parent, document: as `layout.parents.moveToDocument`} → {parents: [{label, pages, width, height, basedOn, clashes, clashesWith?: label there}]} — the parents that would go, with the ones they are based on; `clashes`: the other document has that parent, so `conflicts` is needed",
            has_other_document,
            list
        ),
        cmd!(
            "layout.parents.copyFromDocument",
            "Copy Parents from Document",
            [],
            None,
            "{document: index of the open document they come from (not this one), parents: [id|\"A-Parent\"|\"A\" there] | parent, conflicts?: rename|replace} → {parents: [{from, to, id}], replaced, renamed, detachedOverrides, droppedActions?, warnings?} — as `layout.parents.moveToDocument` brings them",
            has_other_document,
            copy_from_document
        ),
    ]
}

/// The parents `p` names in the open document `from`.
fn incoming(id: &str, s: &Session, from: usize, p: &Value) -> Result<(Incoming, Vec<SpreadId>)> {
    let st = s.documents().get(from).ok_or_else(|| bad(id, "no such document"))?;
    let roots = parents_param(id, &st.doc, p)?.ok_or_else(|| bad(id, "`parents` names the parents to move"))?;
    Ok((Incoming::new((*st.doc).clone(), Some(st.title()), roots.clone()), roots))
}

fn move_to_document(s: &mut Session, p: &Value) -> Result<Value> {
    let from = s.active_index().ok_or_else(|| bad(MOVE, "no document"))?;
    let to = other_document(MOVE, s, p, HERE)?;
    let (coming, roots) = incoming(MOVE, s, from, p)?;
    let delete = delete_param(MOVE, p)?.unwrap_or(false);
    let conflicts = conflicts_param(MOVE, p)?;
    no_change_in_progress(MOVE, s, to)?;
    if let Some(st) = s.documents().get(to) {
        coming.check(MOVE, &st.doc, conflicts)?;
    }
    let ids: Vec<u64> = roots.iter().map(|id| id.0).collect();
    let copy = json!({"document": from, "parents": ids, "conflicts": p.get("conflicts")});
    let delete = delete.then(|| ("layout.parents.delete", json!({"ids": ids})));
    let mut out = copy_across(s, MOVE, "parents", to, (COPY, copy), delete)?;
    out["document"] = json!(to);
    Ok(out)
}

fn list(s: &mut Session, p: &Value) -> Result<Value> {
    let from = s.active_index().ok_or_else(|| bad(LIST, "no document"))?;
    let to = other_document(LIST, s, p, HERE)?;
    let (coming, _) = incoming(LIST, s, from, p)?;
    let there = &s.documents().get(to).ok_or_else(|| bad(LIST, "no such document"))?.doc;
    Ok(json!({"parents": coming.list(there)}))
}

fn copy_from_document(s: &mut Session, p: &Value) -> Result<Value> {
    let from = other_document(COPY, s, p, HERE)?;
    let (coming, _) = incoming(COPY, s, from, p)?;
    let conflicts = conflicts_param(COPY, p)?;
    no_change_in_progress(COPY, s, from)?;
    let path = s.documents().get(from).and_then(|st| st.path.clone());
    coming.copy_into(s, COPY, conflicts, path.as_deref(), &HashMap::new())
}
