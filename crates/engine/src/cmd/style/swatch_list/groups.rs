//! The colour group commands. The rules are the document's (`designcraft_doc::SwatchList`).

use designcraft_doc::{Item, ItemId};

use super::{check_text_nesting, follow_typing_swatches, names_param, names_to_delete, nullable, rearrange, replacement_param};
use crate::cmd::{CommandSpec, bad, cmd, has_doc, str_param};
use crate::{Result, Session};
use serde_json::{Value, json};

pub(super) fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            query "swatch.colorGroups",
            "Color Groups",
            [],
            None,
            "{} → {groups: [{name, swatches: [names]}]} — in the Swatches panel's order",
            has_doc,
            list
        ),
        cmd!(
            "swatch.newColorGroup",
            "New Color Group",
            [],
            None,
            "{name? (default \"Color Group N\"), swatches?: [names], fromItems?: true (the selected objects) | [ids]} → {name, added} — a Swatches panel folder; `swatches`, or without any the ones the objects of `fromItems` and their text use, move into it in the panel's order, unnamed colours among them become listed swatches; special swatches refuse in `swatches` and are skipped for objects; with none the group is empty",
            has_doc,
            create
        ),
        cmd!(
            "swatch.duplicateColorGroup",
            "Duplicate Color Group",
            [],
            None,
            "{name} → {name: the copy, swatches: [names of the copied swatches]} — copies the group and every swatch in it, right after them; copied tints and gradients made from swatches of the group are made from the copies; objects keep their swatches",
            has_doc,
            duplicate
        ),
        cmd!(
            "swatch.deleteColorGroup",
            "Delete Color Group",
            [],
            None,
            "{name?: string, names?: [string] (exactly one of them), replaceWith?: swatch, unnamed?: bool} → {groups, deleted, replaced} — deletes the groups and every swatch in them; swatches in use need `replaceWith` or `unnamed`, as for swatch.delete; swatch.ungroupColorGroup keeps the swatches",
            has_doc,
            delete
        ),
        cmd!(
            "swatch.renameColorGroup",
            "Color Group Options",
            [],
            None,
            "{name, to} → {name} — spaces around `to` are left out; another group's exact name refuses; no undo step when the name stays",
            has_doc,
            rename
        ),
        cmd!(
            "swatch.ungroupColorGroup",
            "Ungroup Color Group",
            [],
            None,
            "{name} → {moved} — its swatches go to the end of the top level",
            has_doc,
            ungroup
        ),
        cmd!(
            "swatch.moveToGroup",
            "Move to Color Group",
            [],
            None,
            "{swatches: [names], group: name | null (top level), before?: swatch there | null (the end)} → {moved} — in the order given, as swatch.move; special and unknown swatches refuse",
            has_doc,
            move_to_group
        ),
    ]
}

/// The group `name` names.
fn group_param(id: &str, p: &Value) -> Result<String> {
    str_param(p, "name").map(str::to_string).ok_or_else(|| bad(id, "give name"))
}

fn list(s: &mut Session, _: &Value) -> Result<Value> {
    let groups: Vec<Value> = s.doc()?.doc.color_groups.iter().map(|g| json!({"name": g.name, "swatches": g.swatches})).collect();
    Ok(json!({ "groups": groups }))
}

/// The swatches that the objects `from` (`fromItems`) use.
fn used_by_items(s: &Session, id: &str, from: &Value) -> Result<Vec<String>> {
    let st = s.doc()?;
    let d = &st.doc;
    let items: Vec<&Item> = match from {
        Value::Null | Value::Bool(false) => Vec::new(),
        Value::Bool(true) => {
            let anchored = st.selection.anchored.and_then(|a| a.object(d)).map(|o| &o.item);
            st.selection.items.iter().filter_map(|i| d.item(*i)).chain(anchored).collect()
        }
        Value::Array(ids) => {
            let item = |v: &Value| {
                let i = v.as_u64().ok_or_else(|| bad(id, "fromItems must be true or object ids"))?;
                d.item(ItemId(i)).ok_or_else(|| bad(id, format!("no object {i}")))
            };
            ids.iter().map(item).collect::<Result<_>>()?
        }
        _ => return Err(bad(id, "fromItems must be true or object ids")),
    };
    Ok(d.swatches_of_items(&items).into_iter().collect())
}

fn create(s: &mut Session, p: &Value) -> Result<Value> {
    const ID: &str = "swatch.newColorGroup";
    let name = nullable(ID, p, "name")?.flatten().map(str::to_string);
    let mut members = names_param(ID, p, "swatches")?;
    if members.is_empty() {
        members = used_by_items(s, ID, p.get("fromItems").unwrap_or(&Value::Null))?;
    }
    let (name, added) = s.edit(|d, _| d.swatch_list().new_group(name.as_deref(), &members).map_err(|e| bad(ID, e)))?;
    Ok(json!({"name": name, "added": added}))
}

fn duplicate(s: &mut Session, p: &Value) -> Result<Value> {
    const ID: &str = "swatch.duplicateColorGroup";
    let name = group_param(ID, p)?;
    let copy = s.edit(|d, _| d.swatch_list().duplicate_group(&name).map_err(|e| bad(ID, e)))?;
    Ok(json!({"name": copy.name, "swatches": copy.swatches}))
}

fn delete(s: &mut Session, p: &Value) -> Result<Value> {
    const ID: &str = "swatch.deleteColorGroup";
    let names = names_to_delete(ID, p)?;
    let replacement = replacement_param(ID, p)?;
    check_text_nesting(&s.doc()?.doc, ID)?;
    let done = s.edit(|d, _| d.delete_color_groups(&names, replacement.as_ref()).map_err(|e| bad(ID, e)))?;
    follow_typing_swatches(s, &done.swatches.deleted.iter().map(|n| (n.clone(), done.swatches.replaced.get(n).cloned())).collect());
    Ok(json!({"groups": done.groups, "deleted": done.swatches.deleted.len(), "replaced": done.swatches.replaced.len()}))
}

fn rename(s: &mut Session, p: &Value) -> Result<Value> {
    const ID: &str = "swatch.renameColorGroup";
    let name = group_param(ID, p)?;
    let to = str_param(p, "to").ok_or_else(|| bad(ID, "give to, the new name"))?;
    let mut groups = s.doc()?.doc.color_groups.clone();
    let mut swatches = Vec::new();
    let now = designcraft_doc::SwatchList { swatches: &mut swatches, groups: &mut groups, mixed_groups: &mut Vec::new() }
        .rename_group(&name, to)
        .map_err(|e| bad(ID, e))?;
    if now != name {
        s.edit(|d, _| {
            d.color_groups = groups;
            Ok(())
        })?;
    }
    Ok(json!({ "name": now }))
}

fn ungroup(s: &mut Session, p: &Value) -> Result<Value> {
    const ID: &str = "swatch.ungroupColorGroup";
    let name = group_param(ID, p)?;
    let moved = s.edit(|d, _| d.swatch_list().ungroup(&name).map_err(|e| bad(ID, e)))?;
    Ok(json!({ "moved": moved }))
}

fn move_to_group(s: &mut Session, p: &Value) -> Result<Value> {
    const ID: &str = "swatch.moveToGroup";
    let names = names_param(ID, p, "swatches")?;
    let (group, before) = (nullable(ID, p, "group")?.flatten(), nullable(ID, p, "before")?.flatten());
    let d = &s.doc()?.doc;
    if let Some(g) = group {
        if !d.color_groups.iter().any(|x| x.name == g) {
            return Err(bad(ID, format!("no color group `{g}`")));
        }
        if let Some(n) = names.iter().find(|n| d.swatch(n).is_some_and(|w| w.locked)) {
            return Err(bad(ID, format!("`{n}` can't go in a group")));
        }
    }
    if names.is_empty() {
        return Ok(json!({"moved": 0}));
    }
    rearrange(s, ID, |list| list.move_to(&names, group, before))
}
