//! Bringing a parent's content into its children again.
//!
//! The parent is copied into the document as a paste would, with its assets, styles and new ids; the
//! child takes from that copy the parts it doesn't keep, and the copy goes. So a child never holds
//! an id, asset or style of another document.

use std::collections::HashSet;
use std::path::Path;
use std::sync::Arc;

use designcraft_doc::{ButtonAction, Content, ContentLink, Document, Item, ItemId, LinkPart, LinkedObject, Selection, SpreadRef, Story, StoryId};
use designcraft_geom::{Affine, Vec2};
use serde_json::{Value, json};

use super::copies::{unlink_inside, write};
use super::identity::{doc_ref, ensure_link_id, now};
use super::place::without_forced_breaks;
use super::stamp::{AssetHashes, part_stamps, take, whole};
use super::status::{Checked, Source, Status, check, children, label_of, object_json, parts_of};
use super::styles::{StyleRules, bring, custom_rules};
use crate::cmd::content_fit::Pictures;
use crate::cmd::conveyor::refused;
use crate::cmd::object::{CopiedFieldNames, CopySource};
use crate::cmd::{bad, bool_or};
use crate::{Result, Session};

const ID: &str = "content.update";

/// The undo step of an update made by a save.
const ON_SAVE_LABEL: &str = "Update Links When Saving";

/// What an update did.
#[derive(Default)]
struct Report {
    updated: usize,
    overwritten: Vec<String>,
    skipped: Vec<Value>,
    warnings: Vec<String>,
}

impl Report {
    fn skip(&mut self, d: &Document, child: LinkedObject, status: &str, reason: String) {
        let mut row = object_json(child);
        row["name"] = json!(label_of(d, child));
        row["status"] = json!(status);
        row["reason"] = json!(reason);
        self.skipped.push(row);
    }
}

/// `content.update`.
pub(super) fn update(s: &mut Session, p: &Value) -> Result<Value> {
    let active = s.active_index().ok_or(crate::EngineError::NoDocument)?;
    let overwrite = bool_or(p, "overwrite", true);
    let on_save = bool_or(p, "onSave", false);
    let mut report = Report::default();
    let named = match (super::child_param(s, p, ID)?, super::children_param(s, p, ID)?) {
        (Some(_), Some(_)) => return Err(bad(ID, "give one of `item`, `story` and `ids`")),
        (Some(child), None) => Some(vec![child]),
        (None, several) => several,
    };
    match named {
        Some(children) => {
            let mut due = Vec::with_capacity(children.len());
            for child in children {
                let c = check(s, active, child, true).ok_or_else(|| bad(ID, format!("{} isn't linked to other content", object_json(child))))?;
                if c.status == Status::Missing {
                    return Err(refused(missing(s, &c)));
                }
                // Also when nothing says that it changed: the parent's styles may have.
                due.push((child, c));
            }
            update_ready(s, active, due, overwrite, &mut report)?;
        }
        None => {
            if on_save {
                s.step_label = Some(ON_SAVE_LABEL);
            }
            update_all(s, active, overwrite, on_save, &mut report)?;
        }
    }
    let mut out = json!({"updated": report.updated, "overwritten": report.overwritten, "skipped": report.skipped});
    if !report.warnings.is_empty() {
        out["warnings"] = json!(report.warnings);
    }
    Ok(out)
}

/// Why the parent of a link can't be read, for an update that names the link.
fn missing(s: &Session, c: &Checked) -> String {
    if let Some(file) = &c.other_document {
        return format!("{} is not the parent document", file.display());
    }
    let here = || s.active().map(crate::DocState::title).unwrap_or_default();
    match &c.reason {
        Some(reason) => reason.clone(),
        None => format!("{} isn't in {}", c.link.parent.label, c.link.parent.doc.as_ref().map_or_else(here, |r| r.name.clone())),
    }
}

/// Updates every changed link of the document, a parent that is itself a child before its own
/// children.
fn update_all(s: &mut Session, active: usize, overwrite: bool, on_save: bool, report: &mut Report) -> Result<()> {
    let mut done: HashSet<LinkedObject> = HashSet::new();
    loop {
        let mut due: Vec<(LinkedObject, Checked)> = Vec::new();
        for child in children(&s.doc()?.doc) {
            if done.contains(&child) {
                continue;
            }
            let Some(c) = check(s, active, child, true) else { continue };
            if on_save && !c.link.options.update_on_save {
                continue;
            }
            let d = &s.doc()?.doc;
            let unkept = c.edits.iter().any(|p| !c.link.options.preserve.keeps(*p));
            match c.status {
                Status::Modified if on_save && unkept && c.link.options.warn_on_overwrite => {
                    report.skip(d, child, "edited", "it has local edits".into());
                    done.insert(child);
                }
                Status::Modified => due.push((child, c)),
                Status::Missing => {
                    report.skip(d, child, "missing", c.reason.unwrap_or_default());
                    done.insert(child);
                }
                Status::Ok | Status::Checking => {}
            }
        }
        if due.is_empty() {
            return Ok(());
        }
        // A child whose parent is due waits for the next round, unless they all wait for another.
        let waiting: HashSet<LinkedObject> = due.iter().map(|(child, _)| *child).collect();
        let waits = |c: &Checked| c.link.parent.doc.is_none() && waiting.contains(&c.link.parent.object);
        if !due.iter().all(|(_, c)| waits(c)) {
            due.retain(|(_, c)| !waits(c));
        }
        done.extend(due.iter().map(|(child, _)| *child));
        update_ready(s, active, due, overwrite, report)?;
    }
}

/// Updates the links `due`, whose parents were found, in one edit.
fn update_ready(s: &mut Session, active: usize, due: Vec<(LinkedObject, Checked)>, overwrite: bool, report: &mut Report) -> Result<()> {
    let mut jobs = Vec::new();
    for (child, c) in due {
        let d = &s.doc()?.doc;
        let lost: Vec<LinkPart> = c.edits.iter().copied().filter(|p| !c.link.options.preserve.keeps(*p)).collect();
        if !overwrite && !lost.is_empty() {
            report.skip(d, child, "edited", "it has local edits".into());
            continue;
        }
        if !lost.is_empty() {
            report.overwritten.push(label_of(d, child).unwrap_or_default());
        }
        jobs.push(job(s, active, child, c)?);
    }
    if jobs.is_empty() {
        return Ok(());
    }
    ensure_link_id(s, active);
    let (count, notes) = s.edit(|d, sel| {
        // The selection may hold what an update replaces.
        let selected = sel.clone();
        let count = jobs.len();
        let mut notes = Vec::new();
        for job in jobs {
            for note in job.run(d)? {
                if !notes.contains(&note) {
                    notes.push(note);
                }
            }
        }
        let gone = |id: &ItemId| d.item(*id).is_none();
        *sel = if selected.items.iter().any(gone) {
            Selection::items(selected.items.iter().copied().filter(|id| !gone(id)).collect())
        } else {
            clamped(d, selected)
        };
        Ok((count, notes))
    })?;
    s.content.unsettled = true;
    report.updated += count;
    report.warnings.extend(notes);
    Ok(())
}

/// `sel` with its text range inside its story as it is now.
fn clamped(d: &Document, mut sel: Selection) -> Selection {
    if let Some(t) = sel.text.as_mut() {
        match d.text_story(t.story, t.cell) {
            Some(st) => {
                t.anchor = designcraft_doc::floor_char_boundary(&st.text, t.anchor);
                t.focus = designcraft_doc::floor_char_boundary(&st.text, t.focus);
            }
            None => sel.text = None,
        }
    }
    if sel.cells.is_some_and(|c| d.story(c.story).is_none_or(|st| st.find_table(c.table).is_none())) {
        sel.cells = None;
    }
    sel
}

/// One update, ready to run.
struct Job {
    child: LinkedObject,
    link: ContentLink,
    edits: Vec<LinkPart>,
    /// The parent's document; `None`: the document itself, as it is when the update runs.
    src: Option<Arc<Document>>,
    source: CopySource,
    rules: StyleRules,
}

fn job(s: &Session, active: usize, child: LinkedObject, c: Checked) -> Result<Job> {
    let from = c.source.ok_or_else(|| bad(ID, "the parent can't be read"))?;
    let mut link = c.link;
    let to_doc = s.doc()?.path.clone();
    let (src, source) = match from {
        Source::Open(i) if i == active => (None, CopySource::SameDocument),
        Source::Open(i) => {
            let st = s.docs.get(i).ok_or_else(|| bad(ID, "the parent's document has closed"))?;
            let source = CopySource::other(&st.doc, st.path.as_deref(), to_doc.as_deref()).open_as(st);
            // Where the parent is now is where it is found again.
            link.parent.doc = Some(doc_ref(st));
            let src = crate::cmd::native_links::for_paste(s, st.doc.clone(), st.path.as_deref().map(Path::new));
            (Some(src), source)
        }
        Source::File(path) => {
            let bytes = crate::io::read_file(&path).map_err(|e| bad(ID, e))?;
            let mut d = crate::cmd::file_from(&bytes)?;
            if link.parent.doc.as_ref().is_some_and(|r| r.id != d.link_id) {
                return Err(bad(ID, format!("{} is not the parent document", path.display())));
            }
            crate::cmd::native_links::resolve(&mut d, Some(&path), false);
            let text = path.to_string_lossy();
            let source = CopySource::other(&d, Some(&text), to_doc.as_deref());
            (Some(crate::cmd::native_links::for_paste(s, Arc::new(d), Some(&path))), source)
        }
    };
    let own = if link.options.custom_style_mapping { custom_rules(&s.doc()?.doc, link.parent.doc.as_ref().map(|r| r.id.as_str())) } else { Vec::new() };
    let rules = StyleRules { by_name: link.options.map_styles, custom: own, renamed: link.renamed_styles.clone() };
    Ok(Job { child, link, edits: c.edits, src, source, rules })
}

impl Job {
    /// Brings the parent's content into the child. → what to tell the user.
    fn run(self, d: &mut Document) -> Result<Vec<String>> {
        let same = self.src.is_none();
        let src = self.src.unwrap_or_else(|| Arc::new(d.clone()));
        let object = self.link.parent.object;
        let mut link = self.link;
        let gone = || bad(ID, format!("{} can't be read", link.parent.label));
        let stamp = part_stamps(&src, object, &mut AssetHashes::new()).map(|parts| whole(object, &parts)).ok_or_else(gone)?;
        // A story is copied in a frame of its own.
        let (src, id) = match object {
            LinkedObject::Item(id) => (src, id),
            LinkedObject::Story(id) => {
                let (clip, frame) = crate::cmd::conveyor::story_clip(&src, id)?;
                (Arc::new(clip), frame)
            }
        };
        let brought = bring(d, &src, &[id], &self.rules, same)?;
        let mut op = CopiedFieldNames::from_source(self.source);
        let spread = match self.child {
            LinkedObject::Item(child) => d.find(child).map(|loc| loc.spread),
            LinkedObject::Story(_) => None,
        };
        let to = [(id, spread.unwrap_or(SpreadRef::Doc(0)), Vec2::ZERO)];
        let (new, _) = crate::cmd::object::duplicate_from_other_with_story_map(d, &brought.src, &to, &mut op)?;
        let copy = *new.first().ok_or_else(gone)?;
        let mut notes = brought.warnings;
        if !same {
            notes.extend(crate::cmd::layout::adopt_styles(d, &brought.src, &new)?);
        }
        match self.child {
            LinkedObject::Item(child) => {
                unlink_inside(d, copy);
                item_from(d, child, copy, &link)?;
            }
            LinkedObject::Story(child) => {
                let from = d.item(copy).and_then(|it| it.text_frame()).map(|t| t.story).ok_or_else(gone)?;
                move_text(d, from, child)?;
            }
        }
        d.remove_item(copy)?;
        let keeps = |p: LinkPart| matches!(self.child, LinkedObject::Item(_)) && link.options.preserve.keeps(p);
        if link.options.remove_forced_line_breaks && !keeps(LinkPart::FrameContent) {
            without_forced_breaks(d, self.child);
        }
        // A part that was edited and kept stays edited; the others are as the parent has them, or
        // unedited, and are recorded once the command has settled.
        for part in parts_of(self.child) {
            if !(keeps(*part) && self.edits.contains(part)) {
                link.child_stamps.of_mut(*part).clear();
            }
        }
        link.parent_stamp = stamp;
        link.updated_at = now();
        link.renamed_styles = brought.renamed;
        if let Some(label) = label_of(&src, object) {
            link.parent.label = label;
        }
        let step = match object {
            LinkedObject::Story(parent) if same => d.story(parent).map(|st| (parent, st.rev)),
            _ => None,
        };
        write(d, self.child, Some(link), step);
        Ok(notes)
    }
}

/// Puts the text and formatting of story `from` of `d` in the place of those of `to`, which keeps its
/// id, frames and links. `from` is left empty.
fn move_text(d: &mut Document, from: StoryId, to: StoryId) -> Result<()> {
    let gone = |id: StoryId| designcraft_doc::DocError::NoStory(id);
    let st = d.story_mut(from).ok_or_else(|| gone(from))?;
    let empty = Story { frames: st.frames.clone(), ..Story::new(from) };
    let text = std::mem::replace(st, empty);
    let st = d.story_mut(to).ok_or_else(|| gone(to))?;
    *st = Story {
        id: to,
        frames: std::mem::take(&mut st.frames),
        rev: st.rev.wrapping_add(1),
        link: st.link,
        content_link: st.content_link.take(),
        file_link: st.file_link.take(),
        ..text
    };
    d.prune_story_text_ranges(to);
    Ok(())
}

/// The object `child` takes from `copy`, its parent's copy in the same document, every part its link
/// doesn't keep. It stays where it is: its top left keeps its place.
fn item_from(d: &mut Document, child: ItemId, copy: ItemId, link: &ContentLink) -> Result<()> {
    let gone = |id: ItemId| designcraft_doc::DocError::NoItem(id);
    let (layer, was_text) = {
        let it = d.item(child).or_else(|| d.anchored_item(child)).ok_or_else(|| gone(child))?;
        (it.layer, it.text_frame().map(|t| t.story))
    };
    if let Some(it) = d.item_mut(copy) {
        crate::cmd::object::set_layer_deep(it, layer, 0);
    }
    let from = d.item(copy).ok_or_else(|| gone(copy))?.clone();
    let parts: Vec<LinkPart> = LinkPart::ALL.into_iter().filter(|p| !link.options.preserve.keeps(*p)).collect();
    let mut old_content = None;
    let pictures = Pictures::of(d);
    d.update_placed_items(
        |it| it.id == child,
        |it| {
            let before = it.bounds().origin();
            let content = parts.contains(&LinkPart::FrameContent).then(|| it.content.clone());
            for part in &parts {
                take(it, &from, *part);
            }
            fix_states(it, &from);
            retarget_self(it, copy);
            // A frame that kept its size with a new picture, or its picture with a new size.
            if parts.contains(&LinkPart::SizeShape) != content.is_some() {
                pictures.refit(it);
            }
            if parts.contains(&LinkPart::SizeShape) || (it.is_group() && content.is_some()) {
                let moved = before - it.bounds().origin();
                it.xf = Affine::translate(moved) * it.xf;
            }
            old_content = content;
        },
    );
    let Some(old_content) = old_content else { return Ok(()) };
    match (was_text, from.text_frame().map(|t| t.story)) {
        (Some(own), Some(new)) => move_text(d, new, own),
        (own, new) => {
            // The copy takes the old content along when it goes.
            if let Some(it) = d.item_mut(copy) {
                it.content = old_content;
            }
            for (story, old, new) in [own.map(|st| (st, child, copy)), new.map(|st| (st, copy, child))].into_iter().flatten() {
                if let Some(st) = d.story_mut(story) {
                    st.frames.iter_mut().filter(|f| **f == old).for_each(|f| *f = new);
                }
            }
            Ok(())
        }
    }
}

/// A multi-state object has one name for each of its states, whichever of the two came from the
/// parent.
fn fix_states(it: &mut Item, from: &Item) {
    let shown = it.children().len();
    if it.states.is_empty() || it.states.len() == shown {
        return;
    }
    if from.states.len() == shown {
        it.states.clone_from(&from.states);
    } else {
        it.states.resize_with(shown, String::new);
    }
    it.active_state = it.active_state.min(shown.saturating_sub(1));
}

/// The actions of the button `it` that name the parent's copy `copy` name `it` itself.
fn retarget_self(it: &mut Item, copy: ItemId) {
    let own = it.id;
    let Some(button) = it.button.as_mut() else { return };
    for entry in button.events.iter_mut().flat_map(|e| &mut e.actions) {
        match &mut entry.action {
            ButtonAction::ShowHide { targets } => targets.iter_mut().filter(|t| t.id == copy).for_each(|t| t.id = own),
            ButtonAction::GoToState { object, .. } | ButtonAction::GoToNextState { object, .. } | ButtonAction::GoToPreviousState { object, .. }
                if *object == copy =>
            {
                *object = own;
            }
            _ => {}
        }
    }
}

/// Updates the links that ask for it before the document is saved, as an undo step of its own.
/// Nothing is asked: a link with local edits that would be lost stays as it is, and so does one whose
/// parent isn't there. → what to tell the user.
pub(crate) fn update_before_save(s: &mut Session) -> Result<Vec<String>> {
    let st = s.doc()?;
    let on_save = |link: &Option<Box<ContentLink>>| link.as_ref().is_some_and(|l| l.options.update_on_save);
    let any = st.doc.stories.values().any(|st| on_save(&st.content_link)) || st.doc.placed_items().iter().any(|it| on_save(&it.content_link));
    if !any || st.interaction.is_some() {
        return Ok(Vec::new());
    }
    let result = match s.execute(ID, &json!({"onSave": true})) {
        Ok(result) => result,
        // The document is saved all the same.
        Err(e) => return Ok(vec![format!("linked content was not updated: {e}")]),
    };
    let skipped = |status: &str| result["skipped"].as_array().into_iter().flatten().filter(|r| r["status"] == status).count();
    let mut notes = Vec::new();
    match skipped("edited") {
        0 => {}
        1 => notes.push("1 link with local edits was not updated".into()),
        n => notes.push(format!("{n} links with local edits were not updated")),
    }
    match skipped("missing") {
        0 => {}
        1 => notes.push("1 link was not updated: its parent is missing".into()),
        n => notes.push(format!("{n} links were not updated: their parents are missing")),
    }
    notes.extend(result["warnings"].as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_string));
    Ok(notes)
}
