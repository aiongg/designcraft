//! Linked content (Edit › Place and Link, the Content Collector and Placer): objects and stories that
//! are copies of others, in this document or another, and take their content again when it changes.
//!
//! - [`identity`]: what links name a document by, and how it is found again
//! - [`stamp`]: telling changed content from unchanged
//! - [`status`]: the state of a link
//! - [`copies`]: what the links of copied objects follow
//! - [`styles`]: the styles content brings, and Custom Style Mapping
//! - [`place`], [`update`]: making links, and bringing the parent's content in again

pub(crate) mod copies;
pub(crate) mod identity;
pub(crate) mod mapping;
pub(crate) mod place;
mod placed_pages;
mod stamp;
mod status;
mod styles;
mod update;

use std::sync::Arc;

use designcraft_doc::{ContentLink, Document, ItemId, LinkOptions, LinkedObject, StoryId};
use serde_json::{Value, json};

use super::conveyor::refused;
use super::{CommandSpec, bad, cmd, has_doc, ok, str_param};
use crate::{Result, Session};
pub(crate) use placed_pages::rows as placed_page_rows;
pub use placed_pages::{PlacedFile, placed_files};
pub(crate) use status::rows;
pub use status::{ContentCache, ParentFile, ParentToRead, parents_to_read, read_parent_file};
pub(crate) use update::update_before_save;

/// Why Place and Link has nothing to act on.
const NOTHING_TO_LINK: &str = super::NOTHING_TO_LINK;

/// The object or story `item` or `story` of `p` names in the active document, if either is given.
fn child_param(s: &Session, p: &Value, command: &str) -> Result<Option<LinkedObject>> {
    let id = |key: &str| match p.get(key).filter(|v| !v.is_null()) {
        None => Ok(None),
        Some(v) => v.as_u64().map(Some).ok_or_else(|| bad(command, format!("`{key}` must be an integer id"))),
    };
    let d = &s.doc()?.doc;
    match (id("item")?, id("story")?) {
        (None, None) => Ok(None),
        (Some(id), None) if d.item(ItemId(id)).or_else(|| d.anchored_item(ItemId(id))).is_some() => Ok(Some(LinkedObject::Item(ItemId(id)))),
        (Some(id), None) => Err(bad(command, format!("no object with id {id}"))),
        (None, Some(id)) if d.story(StoryId(id)).is_some() => Ok(Some(LinkedObject::Story(StoryId(id)))),
        (None, Some(id)) => Err(bad(command, format!("no story {id}"))),
        (Some(_), Some(_)) => Err(bad(command, "give `item` or `story`, not both")),
    }
}

/// The linked objects and stories the list `ids` of `p` names, if it is given.
fn children_param(s: &Session, p: &Value, command: &str) -> Result<Option<Vec<LinkedObject>>> {
    let Some(ids) = p.get("ids").filter(|v| !v.is_null()) else { return Ok(None) };
    let ids = ids.as_array().and_then(|l| l.iter().map(Value::as_u64).collect::<Option<Vec<_>>>());
    let d = &s.doc()?.doc;
    // Objects and stories take their ids from one counter.
    let object = |id: u64| if d.story(StoryId(id)).is_some() { LinkedObject::Story(StoryId(id)) } else { LinkedObject::Item(ItemId(id)) };
    let mut out: Vec<LinkedObject> = Vec::new();
    for child in ids.ok_or_else(|| bad(command, "`ids` must be a list of ids"))?.into_iter().map(object) {
        if !out.contains(&child) {
            out.push(child);
        }
    }
    Ok(Some(out))
}

/// [`child_param`] for a command that needs one.
fn child(s: &Session, p: &Value, command: &str) -> Result<LinkedObject> {
    child_param(s, p, command)?.ok_or_else(|| bad(command, "give `item` or `story`"))
}

/// How `object` of `d` is named in the conveyor and in links.
pub(super) fn label(d: &Document, object: LinkedObject) -> Option<String> {
    status::label_of(d, object)
}

/// The stamp of `object` of the active document.
pub(super) fn stamp_of_active(s: &mut Session, object: LinkedObject) -> Option<String> {
    let i = s.active_index()?;
    status::stamp_in(s, i, object)
}

/// Records the content of the children that the command that just ran linked or updated, once
/// everything that follows an edit has run: only later edits are local ones.
pub(crate) fn settle(s: &mut Session) {
    if !std::mem::take(&mut s.content.unsettled) {
        return;
    }
    let (Some(i), Some(st)) = (s.active_index(), s.active()) else { return };
    let mut taken: Vec<(LinkedObject, ContentLink)> = Vec::new();
    for child in status::children(&st.doc) {
        let Some((link, None)) = status::link_of(&st.doc, child) else { continue };
        if status::parts_of(child).iter().any(|p| link.child_stamps.of(*p).is_empty()) {
            taken.push((child, link));
        }
    }
    for (child, link) in &mut taken {
        let Some(now) = status::stamps_in(s, i, *child) else { continue };
        for part in status::parts_of(*child) {
            let recorded = link.child_stamps.of_mut(*part);
            if recorded.is_empty() {
                recorded.clone_from(now.of(*part));
            }
        }
    }
    let Some(st) = s.active_mut().filter(|_| !taken.is_empty()) else { return };
    let d = Arc::make_mut(&mut st.doc);
    for (child, link) in taken {
        let step = story_step(d, child);
        copies::write(d, child, Some(link), step);
    }
    st.bump_revision();
}

/// The older record of a link within the document that story `child` of `d` has.
fn story_step(d: &Document, child: LinkedObject) -> Option<(StoryId, u64)> {
    match child {
        LinkedObject::Story(id) => d.story(id).and_then(|st| st.link),
        LinkedObject::Item(_) => None,
    }
}

fn unlink(s: &mut Session, p: &Value) -> Result<Value> {
    const ID: &str = "content.unlink";
    let child = child(s, p, ID)?;
    let d = &s.doc()?.doc;
    if status::link_of(d, child).is_none() {
        return Err(refused("it isn't linked to other content"));
    }
    let name = status::label_of(d, child);
    s.edit(|d, _| {
        copies::write(d, child, None, None);
        Ok(json!({"name": name}))
    })
}

/// `content.relinkParent`: the parent's document is the file at `path` now.
fn relink_parent(s: &mut Session, p: &Value) -> Result<Value> {
    const ID: &str = "content.relinkParent";
    let child = child(s, p, ID)?;
    let path = str_param(p, "path").ok_or_else(|| bad(ID, "`path` is missing"))?;
    let (mut link, _) = status::link_of(&s.doc()?.doc, child).ok_or_else(|| refused("it isn't linked to other content"))?;
    let Some(parent) = link.parent.doc.as_mut() else { return Err(refused("its parent is in this document")) };
    let bytes = crate::io::read_file(path).map_err(|e| bad(ID, e))?;
    let read = super::file_from(&bytes).ok().filter(|d| !d.link_id.is_empty() && d.link_id == parent.id);
    let file = read.ok_or_else(|| refused(format!("{path} is not the parent document")))?;
    if status::label_of(&file, link.parent.object).is_none() {
        return Err(refused(format!("the parent {} isn't in it", link.parent.label)));
    }
    let absolute = std::path::absolute(path).unwrap_or_else(|_| path.into());
    parent.name = absolute.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    parent.path = Some(absolute.to_string_lossy().into_owned());
    parent.path_relative = None;
    s.edit(|d, _| {
        copies::write(d, child, Some(link), None);
        ok()
    })
}

/// `options` with the keys of `given` replaced, those of `preserve` one by one.
pub(super) fn merged_options(options: &LinkOptions, given: &Value, command: &str) -> Result<LinkOptions> {
    let mut all = serde_json::to_value(options).map_err(|e| bad(command, e.to_string()))?;
    let given = given.as_object().ok_or_else(|| bad(command, "`options` must be an object"))?;
    for (key, v) in given {
        let Some(slot) = all.get_mut(key) else { return Err(bad(command, format!("unknown option {key}"))) };
        match (slot, v) {
            (Value::Object(old), Value::Object(new)) => {
                for (key, v) in new {
                    let slot = old.get_mut(key).ok_or_else(|| bad(command, format!("unknown option preserve.{key}")))?;
                    *slot = v.clone();
                }
            }
            (slot, v) => *slot = v.clone(),
        }
    }
    serde_json::from_value(all).map_err(|e| bad(command, e.to_string()))
}

fn set_options(s: &mut Session, p: &Value) -> Result<Value> {
    const ID: &str = "content.setOptions";
    let given = p.get("options").ok_or_else(|| bad(ID, "`options` is missing"))?;
    let i = s.active_index().ok_or(crate::EngineError::NoDocument)?;
    let named: Vec<LinkedObject> = match (child_param(s, p, ID)?, children_param(s, p, ID)?) {
        (Some(child), None) => vec![child],
        (None, Some(children)) => children,
        _ => return Err(bad(ID, "give one of `item`, `story` and `ids`")),
    };
    let mut changed = Vec::new();
    for child in named {
        let c = status::check(s, i, child, false).ok_or_else(|| bad(ID, format!("{} isn't linked to other content", status::object_json(child))))?;
        let mut link = c.link;
        let options = merged_options(&link.options, given, ID)?;
        if options == link.options && !c.legacy {
            continue;
        }
        link.options = options;
        // A link of an older build keeps what it says of its parent in the form that has options.
        if c.legacy && c.status == status::Status::Ok {
            link.parent_stamp = status::stamp_in(s, i, link.parent.object).unwrap_or_default();
        }
        changed.push((child, link));
    }
    if changed.is_empty() {
        return Ok(json!({"changed": 0}));
    }
    identity::ensure_link_id(s, i);
    let count = changed.len();
    s.edit(|d, _| {
        for (child, link) in changed {
            let step = story_step(d, child);
            copies::write(d, child, Some(link), step);
        }
        Ok(())
    })?;
    s.content.unsettled = true;
    Ok(json!({"changed": count}))
}

/// `content.info`: the row of one link.
fn info(s: &mut Session, p: &Value) -> Result<Value> {
    const ID: &str = "content.info";
    let child = child(s, p, ID)?;
    row_of(s, child).ok_or_else(|| refused("it isn't linked to other content"))
}

/// The row of the link of `child` of the active document, the parent's file read when it has
/// changed; `None` when it has none.
pub(crate) fn row_of(s: &mut Session, child: LinkedObject) -> Option<Value> {
    let i = s.active_index()?;
    status::row(s, i, child, true)
}

pub fn specs() -> Vec<CommandSpec> {
    let mut all = vec![
        cmd!(
            "content.placeAndLink",
            "Place and Link",
            ["Edit"],
            None,
            "{ids? (top-level objects; default: the selection, or the story of the insertion point) | story? (its text alone), spread?, x?, y? (the top left) | rect?: [x0, y0, x1, y1]} — with spread, x and y or rect: copies there that stay linked to what they copy, in this document → {ids, links, id? and story? (for a story), styles?, warnings?}. With none of them: the objects go on the Content Conveyor as linked items, one each, the first becomes the current one, and the Content Placer is chosen → {loaded, current}",
            has_something_to_link,
            place::place_and_link
        ),
        cmd!(
            "content.update",
            "Update Content Link",
            [],
            None,
            "{item? | story? (a linked object or story) | ids?: [ids of several] (default: every link whose parent has changed), all?: bool (the same as naming none), overwrite?: bool (false: links with local edits that would be lost are left out; default true), onSave?: bool (only links with Update Link When Saving, and none that would lose local edits it warns about)} — the child takes the parent's content as it is now, as one undo step; it keeps its place, layer, name, script label and lock, and the parts its options preserve → {updated, overwritten: [names that lost local edits], skipped: [{item|story, name, status: missing|edited, reason}], warnings?}. A named link whose parent isn't there fails",
            has_doc,
            update::update
        ),
        cmd!(
            "content.unlink",
            "Unlink Content",
            [],
            None,
            "{item | story} — a linked object or story becomes content of its own → {name}",
            has_doc,
            unlink
        ),
        cmd!(
            "content.relinkParent",
            "Relink Parent…",
            [],
            None,
            "{item | story, path} — the parent's document is at `path` now; it must be that document (the same link id) and hold the parent",
            has_doc,
            relink_parent
        ),
        cmd!(
            "content.setOptions",
            "Link Options…",
            [],
            None,
            "{item? | story? | ids?: [ids of linked objects and stories], options: {updateOnSave?, warnOnOverwrite?, preserve?: {appearance?, sizeShape?, interactivity?, frameContent?, others?}, removeForcedLineBreaks?, customStyleMapping?, mapStyles?: all bool}} — only the options given change, as one undo step → {changed}. New links take `prefs.set {linkOptions}`",
            has_doc,
            set_options
        ),
        cmd!(query "content.info", "Content Link Information", [], None, "{item | story} → its row of content.links", has_doc, info),
        cmd!(query "content.links", "Linked Content", [], None,
            "{read?: bool (default true; false: no file is looked at, and a closed parent never read is `checking`)} → [{contentLink: true, item | story, type: Linked Object|Linked Story, name, status: ok|modified|missing|checking, statusText, reason?, localEdits: [appearance|sizeShape|interactivity|frameContent|others|text], page, pageIndex, layer, updatedAt: seconds since 1970, options, frames: [the frames of a story], parent: {document: its name or null for this document, documentId, path, object: {item | story}, label, page}, lastKnown: the parent can't be read now, legacy?: a link of an older build}]",
            has_doc, |s, p| Ok(Value::Array(rows(s, super::bool_or(p, "read", true))))),
    ];
    all.extend(mapping::specs());
    all
}

fn has_something_to_link(s: &Session) -> std::result::Result<(), String> {
    has_doc(s)?;
    let selected = s.active().is_some_and(|st| !st.selection.items.is_empty() || st.selection.text.is_some());
    if selected { Ok(()) } else { Err(NOTHING_TO_LINK.into()) }
}

#[cfg(test)]
mod tests;
