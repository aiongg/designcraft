//! The Swatches panel's list commands: duplicate, delete with a replacement, usage, merge, sort,
//! move, copy to another document, the colour groups, and the swatches new documents start with. The
//! rules are the document's (`designcraft_doc::SwatchList`).

use std::collections::{BTreeMap, BTreeSet, HashSet};

use designcraft_color::{SwatchClass, default_swatches};
use designcraft_doc::{Document, SwatchAdoption, SwatchClash, SwatchOrder, SwatchReplacement, repaired_swatches};

use super::color::check_text_nesting;
use super::{CommandSpec, Result, Session, Swatch, Value, bad, cmd, has_doc, json, str_param};
use crate::HistoryEntry;
use crate::cmd::text::follow_typing_swatches;

mod groups;

pub fn specs() -> Vec<CommandSpec> {
    let mut specs = vec![
        cmd!(
            "swatch.duplicate",
            "Duplicate Swatch",
            [],
            None,
            "{names: [string], spot?: bool} → {names: [the copies]} — a copy of each swatch right after it, in its colour group, named \"<name> copy\"; `spot`: colour swatches are copied as spot colours; a copy of [Paper] or [Black] is an ordinary swatch; [None] and [Registration] refuse",
            has_doc,
            duplicate
        ),
        cmd!(
            "swatch.delete",
            "Delete Swatch",
            [],
            None,
            "{name?: string, names?: [string] (one of them, or `groups` alone), groups?: [mixed ink group] (each goes with its swatches), replaceWith?: swatch, unnamed?: bool} → {deleted, replaced, converted?: [mixed inks that became process colours]} — a swatch in use (by objects, styles or tints, not counting the other swatches deleted) needs `replaceWith` (what used it takes that swatch; a colour swatch when a tint is based on it) or `unnamed` (what used it keeps its look with an unnamed colour; a spot colour becomes process); gradient stops keep their colour; unknown names are skipped, special swatches refuse; a deleted spot swatch's ink settings go with it. A spot swatch that mixed inks hold is in use: with `replaceWith` a spot swatch, or a process ink (Cyan, Magenta, Yellow, Black) when nothing else uses it, they take that ink with the same percentage; with `unnamed` they take the process inks nearest to it; one left without a spot ink becomes a process colour. A deleted mixed ink that is in use stays with `unnamed` as an unnamed mixed ink",
            has_doc,
            delete
        ),
        cmd!(
            query "swatch.usage",
            "Swatch Usage",
            [],
            None,
            "{names: [string]} → {swatches: [{name, objects, styles, tintBases: [swatches based on it], mixedInks: [mixed inks that hold it], placed: bool (a placed graphic uses it), inUse: bool (by anything but the other swatches in `names`)}], unknown: [names]} — `objects` and `styles` count references, so an object with the swatch on its fill and stroke counts twice",
            has_doc,
            usage
        ),
        cmd!(
            query "swatch.selectUnused",
            "Select All Unused",
            [],
            None,
            "{filter?: all|color|gradient|groups (the colours in colour groups)} → {names, mixedInkGroups} — the listed swatches that no object or style uses, directly or through a tint or gradient, in the Swatches panel's order; special swatches are left out; `mixedInkGroups`: the mixed ink groups with none of their swatches in use",
            has_doc,
            select_unused
        ),
        cmd!(
            "swatch.merge",
            "Merge Swatches",
            [],
            None,
            "{names: [string] (two or more), into?: one of them (default the first)} → {into, merged} — everything that uses the others uses `into`, which keeps its definition and place; special swatches and mixed inks refuse, and so does a gradient with a colour",
            has_doc,
            merge
        ),
        cmd!(
            "swatch.sort",
            "Sort Swatches",
            [],
            None,
            "{by: name|value, scope: all|selected, names?: [string] (needed for selected)} → {moved} — by name (numbers in names by value) or by colour model and components, the top level and each colour group among themselves; `all`: special swatches stay first; `selected`: the named swatches change places with one another; no undo step when nothing moves",
            has_doc,
            sort
        ),
        cmd!(
            "swatch.move",
            "Move Swatches",
            [],
            None,
            "{names: [string], before?: swatch | null (the end), group?: colour group | null (top level; left out: where `before` is)} → {moved} — in the order given; special swatches don't move and nothing goes before them; an unnamed colour that joins a group becomes a listed swatch; a mixed ink group's swatches only move within it, to its end with `before` null",
            has_doc,
            move_swatches
        ),
        cmd!(
            "swatch.addUnnamed",
            "Add Unnamed Colors",
            [],
            None,
            "{} → {added, names} — every unnamed colour that an object or style uses becomes a listed swatch",
            has_doc,
            add_unnamed
        ),
        cmd!(
            noundo "swatch.copy",
            "Copy Swatches to Document",
            [],
            None,
            "{names: [string], from?: document (default the active one), to: document (its index among the open ones, or its [uid, epoch] (ui.inspect))} → {added: [names there], reused: [names], renamed: {name: name there}, unknown: [names]} — with the swatches they are made from; one that document defines alike is reused, one it defines differently comes in as \"<name> 2\", or is that one when it is there already; an unnamed color or gradient is listed there, a gradient as \"New Gradient Swatch\"; special swatches are skipped; one undo step in that document",
            has_doc,
            copy
        ),
        cmd!(
            query "swatch.defaults",
            "Default Swatches",
            [],
            None,
            "{} → {swatches} — the swatches new documents start with, as stored in a document",
            crate::cmd::always,
            |s, _| Ok(json!({"swatches": s.prefs.new_document_swatches()}))
        ),
        cmd!(
            noundo "swatch.setDefaults",
            "Set Default Swatches",
            [],
            None,
            "{swatches: [swatch, as swatch.defaults gives them] | null (the ones the application comes with)} → {swatches} — what new documents start with; open documents don't change; the special swatches are always there and lead the list",
            crate::cmd::always,
            set_defaults
        ),
    ];
    specs.extend(groups::specs());
    specs.extend(super::mixed_inks::specs());
    specs
}

/// The strings in array `key`; absent is empty.
pub(super) fn names_param(id: &str, p: &Value, key: &str) -> Result<Vec<String>> {
    let Some(v) = p.get(key).filter(|v| !v.is_null()) else { return Ok(Vec::new()) };
    let strings = || bad(id, format!("{key} must be strings"));
    v.as_array().ok_or_else(strings)?.iter().map(|n| n.as_str().map(str::to_owned).ok_or_else(strings)).collect()
}

/// `names`, which must not be empty.
fn some_names(id: &str, p: &Value) -> Result<Vec<String>> {
    let names = names_param(id, p, "names")?;
    if names.is_empty() { Err(bad(id, "give names")) } else { Ok(names) }
}

/// A string at `key`: `None` when left out, `Some(None)` for null.
fn nullable<'a>(id: &str, p: &'a Value, key: &str) -> Result<Option<Option<&'a str>>> {
    match p.get(key) {
        None => Ok(None),
        Some(Value::Null) => Ok(Some(None)),
        Some(Value::String(s)) => Ok(Some(Some(s))),
        Some(_) => Err(bad(id, format!("{key} must be a string or null"))),
    }
}

pub(super) fn flag(id: &str, p: &Value, key: &str) -> Result<bool> {
    match p.get(key) {
        None | Some(Value::Null) => Ok(false),
        Some(v) => v.as_bool().ok_or_else(|| bad(id, format!("{key} must be true or false"))),
    }
}

/// What a delete command deletes: `name`, or `names`, which must not be empty.
fn names_to_delete(id: &str, p: &Value) -> Result<Vec<String>> {
    match (p.get("name"), p.get("names")) {
        (Some(name), None) => Ok(vec![name.as_str().ok_or_else(|| bad(id, "names must be strings"))?.to_owned()]),
        (None, Some(names)) if names.as_array().is_some_and(|a| !a.is_empty()) => names_param(id, p, "names"),
        _ => Err(bad(id, "give name or names")),
    }
}

/// What `replaceWith` or `unnamed` puts in the place of deleted swatches.
fn replacement_param(id: &str, p: &Value) -> Result<Option<SwatchReplacement>> {
    match (nullable(id, p, "replaceWith")?.flatten(), flag(id, p, "unnamed")?) {
        (Some(_), true) => Err(bad(id, "give replaceWith or unnamed, not both")),
        (Some(to), false) => Ok(Some(SwatchReplacement::Swatch(to.to_string()))),
        (None, true) => Ok(Some(SwatchReplacement::Unnamed)),
        (None, false) => Ok(None),
    }
}

/// Runs the list operation `f`, which returns how many swatches it moved: no edit, and so no undo
/// step, when none did.
fn rearrange(s: &mut Session, id: &str, f: impl FnOnce(&mut designcraft_doc::SwatchList) -> std::result::Result<usize, String>) -> Result<Value> {
    let d = &s.doc()?.doc;
    let (mut swatches, mut groups, mut mixed_groups) = (d.swatches.clone(), d.color_groups.clone(), d.mixed_ink_groups.clone());
    let mut list = designcraft_doc::SwatchList { swatches: &mut swatches, groups: &mut groups, mixed_groups: &mut mixed_groups };
    let moved = f(&mut list).map_err(|e| bad(id, e))?;
    if moved > 0 {
        s.edit(|d, _| {
            (d.swatches, d.color_groups, d.mixed_ink_groups) = (swatches, groups, mixed_groups);
            Ok(())
        })?;
    }
    Ok(json!({"moved": moved}))
}

pub(super) fn duplicate(s: &mut Session, p: &Value) -> Result<Value> {
    const ID: &str = "swatch.duplicate";
    let (names, spot) = (some_names(ID, p)?, flag(ID, p, "spot")?);
    let d = &s.doc()?.doc;
    if names.iter().any(|n| d.swatch(n).is_none() && d.mixed_ink_group(n).is_some()) {
        return Err(bad(ID, "a mixed ink group can't be duplicated"));
    }
    let made = s.edit(|d, _| d.swatch_list().duplicate(&names, spot).map_err(|e| bad(ID, e)))?;
    Ok(json!({"names": made}))
}

fn delete(s: &mut Session, p: &Value) -> Result<Value> {
    const ID: &str = "swatch.delete";
    let groups = names_param(ID, p, "groups")?;
    let given = groups.is_empty() || p.get("name").or(p.get("names")).is_some();
    let names = if given { names_to_delete(ID, p)? } else { Vec::new() };
    let d = &s.doc()?.doc;
    let names = super::mixed_inks::with_groups(d, ID, names, &groups)?;
    if names.iter().any(|n| d.swatch(n).is_some_and(|w| w.locked)) {
        return Err(bad(ID, "special swatches can't be deleted"));
    }
    let replacement = replacement_param(ID, p)?;
    if groups.is_empty() && names.iter().all(|n| d.swatch(n).is_none()) {
        return Ok(json!({"deleted": 0, "replaced": 0}));
    }
    check_text_nesting(d, ID)?;
    let done = s.edit(|d, _| d.delete_swatches_and_groups(&names, &groups, replacement.as_ref()).map_err(|e| bad(ID, e)))?;
    follow_typing_swatches(s, &done.deleted.iter().map(|n| (n.clone(), done.replaced.get(n).cloned())).collect());
    let mut out = json!({"deleted": done.deleted.len(), "replaced": done.replaced.len()});
    if !done.converted.is_empty() {
        out["converted"] = json!(done.converted);
    }
    Ok(out)
}

fn usage(s: &mut Session, p: &Value) -> Result<Value> {
    let names = some_names("swatch.usage", p)?;
    let d = &s.doc()?.doc;
    let mut seen = HashSet::new();
    let (known, unknown): (Vec<String>, Vec<String>) = names.into_iter().filter(|n| seen.insert(n.clone())).partition(|n| d.swatch(n).is_some());
    let swatches: Vec<Value> = d
        .swatch_usages(&known)
        .into_iter()
        .map(|mut u| {
            let tints = u.tint_bases.clone();
            u.tint_bases.retain(|n| !known.contains(n));
            let mixes = u.mixes.clone();
            u.mixes.retain(|n| !known.contains(n));
            json!({"name": u.name, "objects": u.objects, "styles": u.styles, "tintBases": tints, "mixedInks": mixes, "placed": u.placed, "inUse": u.in_use()})
        })
        .collect();
    Ok(json!({"swatches": swatches, "unknown": unknown}))
}

fn select_unused(s: &mut Session, p: &Value) -> Result<Value> {
    let (class, grouped) = match nullable("swatch.selectUnused", p, "filter")?.flatten() {
        None | Some("all") => (None, false),
        Some("color") => (Some(SwatchClass::Color), false),
        Some("gradient") => (Some(SwatchClass::Gradient), false),
        Some("groups") => (Some(SwatchClass::Color), true),
        Some(_) => return Err(bad("swatch.selectUnused", "filter must be all, color, gradient or groups")),
    };
    let d = &s.doc()?.doc;
    let mut names = d.unused_swatches();
    names.retain(|n| class.is_none() || d.swatch(n).map(|w| w.kind().class()) == class);
    names.retain(|n| !grouped || d.color_groups.iter().any(|g| g.swatches.contains(n)));
    let unused = |g: &&designcraft_color::MixedInkGroup| d.mixed_ink_children(&g.name).iter().all(|n| names.contains(n));
    let groups: Vec<&str> = d.mixed_ink_groups.iter().filter(unused).map(|g| g.name.as_str()).collect();
    Ok(json!({"names": names, "mixedInkGroups": groups}))
}

fn merge(s: &mut Session, p: &Value) -> Result<Value> {
    const ID: &str = "swatch.merge";
    let names = names_param(ID, p, "names")?;
    let into = nullable(ID, p, "into")?.flatten().map(str::to_string);
    check_text_nesting(&s.doc()?.doc, ID)?;
    let done = s.edit(|d, _| d.merge_swatches(&names, into.as_deref()).map_err(|e| bad(ID, e)))?;
    follow_typing_swatches(s, &done.gone.iter().map(|n| (n.clone(), Some(done.into.clone()))).collect());
    Ok(json!({"into": done.into, "merged": done.gone.len()}))
}

fn sort(s: &mut Session, p: &Value) -> Result<Value> {
    const ID: &str = "swatch.sort";
    let by = match str_param(p, "by") {
        Some("name") => SwatchOrder::Name,
        Some("value") => SwatchOrder::Value,
        _ => return Err(bad(ID, "by must be name or value")),
    };
    let only = match str_param(p, "scope") {
        Some("all") => None,
        Some("selected") => Some(names_param(ID, p, "names")?),
        _ => return Err(bad(ID, "scope must be all or selected")),
    };
    if only.as_ref().is_some_and(Vec::is_empty) {
        return Err(bad(ID, "give names for scope selected"));
    }
    rearrange(s, ID, |list| Ok(list.sort(by, only.as_deref())))
}

fn move_swatches(s: &mut Session, p: &Value) -> Result<Value> {
    const ID: &str = "swatch.move";
    let names = some_names(ID, p)?;
    let (before, group) = (nullable(ID, p, "before")?, nullable(ID, p, "group")?);
    if before.is_none() && group.is_none() {
        return Err(bad(ID, "give before or group"));
    }
    let before = before.flatten();
    let group = match group {
        Some(g) => g.map(str::to_string),
        None => {
            let groups = &s.doc()?.doc.color_groups;
            before.and_then(|b| groups.iter().find(|g| g.swatches.iter().any(|w| w == b))).map(|g| g.name.clone())
        }
    };
    rearrange(s, ID, |list| list.move_to(&names, group.as_deref(), before))
}

fn add_unnamed(s: &mut Session, _: &Value) -> Result<Value> {
    let d = &s.doc()?.doc;
    let hidden: Vec<String> = d.swatches.iter().filter(|w| w.hidden).map(|w| w.name.clone()).collect();
    let names: Vec<String> = d.swatch_usages(&hidden).into_iter().filter(|u| u.objects + u.styles > 0).map(|u| u.name).collect();
    if !names.is_empty() {
        let listed: HashSet<&str> = names.iter().map(String::as_str).collect();
        s.edit(|d, _| {
            d.swatches.iter_mut().filter(|w| listed.contains(w.name.as_str())).for_each(|w| w.hidden = false);
            Ok(())
        })?;
    }
    Ok(json!({"added": names.len(), "names": names}))
}

/// The open document `to` names: its index, or its uid and the epoch that Revert changes.
fn document_param(s: &Session, id: &str, to: Option<&Value>) -> Result<usize> {
    let found = match to {
        Some(Value::Array(key)) => match key.iter().map(Value::as_u64).collect::<Vec<_>>()[..] {
            [Some(uid), Some(epoch)] => s.documents().iter().position(|st| (st.uid, st.identity_epoch) == (uid, epoch)),
            _ => None,
        },
        Some(v) => v.as_u64().and_then(|i| usize::try_from(i).ok()).filter(|i| *i < s.documents().len()),
        None => None,
    };
    found.ok_or_else(|| bad(id, "no such document"))
}

/// Lists the unnamed swatches among `names`, which `op` and `done` say how they came into `d`: a
/// gradient as "New Gradient Swatch", a colour under its values. The names that changed: (old, new).
fn list_unnamed(
    d: &mut Document,
    names: &BTreeSet<String>,
    op: &mut SwatchAdoption,
    done: &mut designcraft_doc::AdoptedSwatches,
) -> Result<Vec<(String, String)>> {
    let mut changed = Vec::new();
    for name in names {
        let here = op.renamed.get(name).unwrap_or(name).clone();
        let Some(w) = d.swatches.iter_mut().find(|w| w.name == here && w.hidden) else { continue };
        w.hidden = false;
        let mut new = here.clone();
        if matches!(w.value, designcraft_color::SwatchValue::Gradient { .. }) {
            check_text_nesting(d, "swatch.copy")?;
            new = designcraft_doc::Styles::unique_name(|n| d.swatch(n).is_some(), "New Gradient Swatch");
            if let Some(w) = d.swatches.iter_mut().find(|w| w.name == here) {
                (w.name, w.named) = (new.clone(), true);
            }
            d.rename_swatch_refs(&here, &new);
            changed.push((here.clone(), new.clone()));
        }
        // It is new in the list, also where the document had it unlisted.
        done.added.retain(|n| *n != here);
        done.reused.retain(|n| *n != here);
        done.added.push(new.clone());
        if new != *name {
            op.renamed.insert(name.clone(), new);
        }
    }
    Ok(changed)
}

/// What one command brought in from other documents, by their index: a swatch it names twice comes in
/// once, under one name.
pub(crate) type Brought = BTreeMap<usize, SwatchAdoption>;

/// Where the swatch a paint or a gradient stop names is.
pub(crate) enum SwatchHere {
    /// No other document is named: the name is one of the active document's.
    Own,
    /// It was brought in and has this name here.
    Brought(String),
    /// The other document doesn't have it any more.
    Gone,
}

/// Brings the swatch `v.swatch` from the open document `v.from` into `d` with what it is made from, as
/// `swatch.copy` does. `brought` is the command's, shared by all its calls.
pub(crate) fn bring_swatch(s: &Session, d: &mut Document, v: &Value, id: &str, brought: &mut Brought) -> Result<SwatchHere> {
    let Some(from) = v.get("from").filter(|v| !v.is_null()) else { return Ok(SwatchHere::Own) };
    let from = document_param(s, id, Some(from))?;
    if s.active_index() == Some(from) {
        return Ok(SwatchHere::Own);
    }
    let name = str_param(v, "swatch").ok_or_else(|| bad(id, "`from` needs `swatch`"))?;
    let src = &s.documents()[from].doc;
    if src.swatch(name).is_none() {
        return Ok(SwatchHere::Gone);
    }
    let op = brought.entry(from).or_insert_with(|| SwatchAdoption::new(SwatchClash::Number));
    d.adopt_swatches(&src.swatches, BTreeSet::from([name.to_string()]), op);
    Ok(SwatchHere::Brought(op.renamed.get(name).cloned().unwrap_or_else(|| name.to_string())))
}

fn copy(s: &mut Session, p: &Value) -> Result<Value> {
    const ID: &str = "swatch.copy";
    let names = some_names(ID, p)?;
    let to = document_param(s, ID, p.get("to"))?;
    let from = match p.get("from").filter(|v| !v.is_null()) {
        Some(from) => document_param(s, ID, Some(from))?,
        None => s.active_index().ok_or(crate::EngineError::NoDocument)?,
    };
    if from == to {
        return Err(bad(ID, "choose another document"));
    }
    if s.documents().get(to).is_some_and(|st| st.interaction.is_some()) {
        return Err(bad(ID, "the other document has a change in progress: finish or cancel it first"));
    }
    let src = s.documents()[from].doc.clone();
    let (known, unknown): (BTreeSet<String>, BTreeSet<String>) = names.into_iter().partition(|n| src.swatch(n).is_some());
    let known: BTreeSet<String> = known.into_iter().filter(|n| src.swatch(n).is_some_and(|w| !w.locked)).collect();
    // On a copy first: a copy that brings nothing leaves no undo step there.
    let mut there: Document = (*s.documents()[to].doc).clone();
    let mut op = SwatchAdoption::new(SwatchClash::Number);
    let mut done = there.adopt_swatches(&src.swatches, known.clone(), &mut op);
    let listed = list_unnamed(&mut there, &known, &mut op, &mut done)?;
    done.reused.retain(|n| there.swatch(n).is_some_and(|w| !w.locked));
    if there.swatches != s.documents()[to].doc.swatches {
        s.in_document(to, |s| -> Result<()> {
            let st = s.doc()?;
            let before = HistoryEntry {
                label: "Copy Swatches to Document".into(),
                doc: st.doc.clone(),
                selection: st.selection.clone(),
                pasteboard_bounds: st.pasteboard_bounds.clone(),
            };
            s.edit(|d, _| {
                *d = there;
                Ok(())
            })?;
            follow_typing_swatches(s, &listed.into_iter().map(|(old, new)| (old, Some(new))).collect());
            s.record_undo_entry(before);
            Ok(())
        })?;
    }
    Ok(json!({"added": done.added, "reused": done.reused, "renamed": op.renamed, "unknown": unknown}))
}

fn set_defaults(s: &mut Session, p: &Value) -> Result<Value> {
    const ID: &str = "swatch.setDefaults";
    s.prefs.default_swatches = match p.get("swatches") {
        Some(Value::Null) => None,
        Some(list) => {
            let list: Vec<Swatch> = serde_json::from_value(list.clone()).map_err(|e| bad(ID, format!("swatches: {e}")))?;
            Some(repaired_swatches(list)).filter(|list| *list != default_swatches())
        }
        None => return Err(bad(ID, "give swatches, or null for the ones the application comes with")),
    };
    Ok(json!({"swatches": s.prefs.new_document_swatches()}))
}
