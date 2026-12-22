//! Placing what the conveyor holds, as copies or as linked content.

use std::path::Path;
use std::sync::Arc;

use designcraft_doc::{
    Content, ContentLink, ContentParent, DocRef, Document, FORCED_LINE_BREAK, ItemId, LayerId, LinkOptions, LinkedObject, PartStamps, Selection,
    SpreadRef, Story, StoryId, StyleMapping,
};
use designcraft_geom::{Affine, Point, Rect, Vec2};
use serde_json::{Value, json};

use super::copies::{unlink_inside, write};
use super::identity::{doc_ref, ensure_link_id, now};
use super::styles::{StyleRules, bring, custom_rules};
use crate::cmd::content_fit::Pictures;
use crate::cmd::conveyor::{AfterPlacing, Entry, EntrySource, named, refused};
use crate::cmd::object::{CopiedFieldNames, CopySource, bake, resize_container, set_layer_deep};
use crate::cmd::{bad, bool_or, rect_param, spread_param};
use crate::{Result, Session};

/// Where an entry goes.
#[derive(Clone, Copy, Debug)]
enum At {
    /// Where it was collected, in the coordinates of the spread.
    Original,
    /// Its top left.
    Point(Point),
    /// The frame it takes, or fits in.
    Rect(Rect),
}

impl At {
    fn param(p: &Value, command: &str) -> Result<Self> {
        let number = |key: &str| match p.get(key).filter(|v| !v.is_null()) {
            None => Ok(None),
            Some(v) => v.as_f64().filter(|v| v.is_finite()).map(Some).ok_or_else(|| bad(command, format!("`{key}` must be a number"))),
        };
        if p.get("rect").is_some_and(|v| !v.is_null()) {
            let r = crate::cmd::finite_rect(command, rect_param(p, "rect").ok_or_else(|| bad(command, "`rect` must be [x0, y0, x1, y1]"))?)?;
            // A click that moved a little: a place, not a size.
            return Ok(if r.width() > 1e-6 && r.height() > 1e-6 { At::Rect(r) } else { At::Point(r.origin()) });
        }
        match (number("x")?, number("y")?) {
            (Some(x), Some(y)) => Ok(At::Point(Point::new(x, y))),
            (None, None) => Ok(At::Original),
            _ => Err(bad(command, "give both `x` and `y`")),
        }
    }
}

/// How an entry is placed.
struct How {
    spread: SpreadRef,
    at: At,
    link: bool,
    map_styles: bool,
}

/// `conveyor.place`.
pub(in crate::cmd) fn conveyor_place(s: &mut Session, p: &Value) -> Result<Value> {
    const ID: &str = "conveyor.place";
    if s.conveyor.is_empty() {
        return Err(refused("The conveyor is empty"));
    }
    let i = match p.get("index").filter(|v| !v.is_null()) {
        None => s.conveyor.current,
        Some(v) => v.as_u64().and_then(|i| usize::try_from(i).ok()).ok_or_else(|| bad(ID, "`index` must be a whole number"))?,
    };
    let entry = s.conveyor.entries.get(i).cloned().ok_or_else(|| bad(ID, format!("the conveyor has no item {i}")))?;
    let options = s.conveyor.options;
    let after = match p.get("place").filter(|v| !v.is_null()) {
        Some(v) => serde_json::from_value(v.clone()).map_err(|_| bad(ID, "`place` must be remove, multiple or next"))?,
        None => options.place,
    };
    let after = if bool_or(p, "keep", false) { AfterPlacing::Multiple } else { after };
    let how = How {
        spread: spread_param(p, ID)?,
        at: At::param(p, ID)?,
        link: bool_or(p, "link", entry.link || options.create_link),
        map_styles: bool_or(p, "mapStyles", options.map_styles),
    };
    let result = place(s, &entry, &how, ID)?;
    s.content_notes = result["warnings"].as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_string).collect();
    match after {
        AfterPlacing::Remove => s.conveyor.remove(i),
        AfterPlacing::Multiple => {}
        AfterPlacing::Next => s.conveyor.current = (i + 1).min(s.conveyor.entries.len().saturating_sub(1)),
    }
    Ok(result)
}

/// `content.placeAndLink`: with a place, linked copies there at once; without one, the objects go on
/// the conveyor, to be placed with the Content Placer.
pub(super) fn place_and_link(s: &mut Session, p: &Value) -> Result<Value> {
    const ID: &str = "content.placeAndLink";
    let what = named(s, p, ID)?.ok_or_else(|| refused(super::NOTHING_TO_LINK))?;
    let threaded = s.conveyor.options.collect_threaded;
    if ["spread", "x", "y", "rect"].iter().all(|key| p.get(*key).is_none_or(Value::is_null)) {
        let first = s.conveyor.entries.len();
        let loaded = crate::cmd::conveyor::collect(s, what, false, threaded, true, ID)?;
        s.conveyor.current = first;
        s.set_tool("contentPlacer");
        return Ok(json!({"loaded": loaded, "current": first}));
    }
    let how = How { spread: spread_param(p, ID)?, at: At::param(p, ID)?, link: true, map_styles: s.conveyor.options.map_styles };
    let entries = crate::cmd::conveyor::gather(s, what, true, threaded, true, ID)?;
    let entry = entries.first().ok_or_else(|| refused(super::NOTHING_TO_LINK))?;
    place(s, entry, &how, ID)
}

/// The parent's document as the links to `entry` name it.
enum Parents {
    /// The document it is placed in.
    Here,
    There(DocRef),
    /// It can't be named: the copies come without a link.
    Unknown,
}

/// Gets the document of `entry` and the active one ready to be linked. → how the links name the
/// first, and what to tell the user.
fn parents(s: &mut Session, entry: &Entry, open: Option<usize>, active: usize) -> (Parents, Vec<String>) {
    let mut notes = Vec::new();
    let recorded = entry.sources.first().map(|source| source.doc.clone()).unwrap_or_default();
    let parents = match open {
        Some(i) => {
            notes.extend(ensure_link_id(s, i));
            match s.docs.get(i) {
                Some(_) if i == active => Parents::Here,
                Some(st) => {
                    if st.path.is_none() {
                        notes = vec![format!("Save {} so this link can find its parent", st.title())];
                    }
                    Parents::There(doc_ref(st))
                }
                None => Parents::Unknown,
            }
        }
        // It has closed since: its file is all that is left of it.
        None if !recorded.id.is_empty() && recorded.path.is_some() => Parents::There(recorded),
        None => Parents::Unknown,
    };
    if !matches!(parents, Parents::Unknown) {
        ensure_link_id(s, active);
    }
    (parents, notes)
}

/// An entry ready to be placed: everything the edit needs that isn't in the document.
struct Ready<'a> {
    entry: &'a Entry,
    how: &'a How,
    src: Arc<Document>,
    /// It was collected in the document it goes to.
    same: bool,
    rules: StyleRules,
    layer: LayerId,
    /// How the copies are linked, and to which document; `None`: they aren't.
    link: Option<(LinkOptions, Option<DocRef>)>,
}

/// Places `entry` in the active document as one edit; what it made is selected.
fn place(s: &mut Session, entry: &Entry, how: &How, command: &str) -> Result<Value> {
    let active = s.active_index().ok_or(crate::EngineError::NoDocument)?;
    if s.doc()?.doc.spread(how.spread).is_none() {
        return Err(bad(command, "no such spread"));
    }
    let uid = entry.sources.first().map(|source| source.uid);
    let open = s.docs.iter().position(|st| Some(st.uid) == uid);
    let same = open == Some(active);
    let from_file = entry.sources.first().and_then(|source| source.doc.path.clone());
    let mut src = crate::cmd::file_from(&entry.snippet)?;
    crate::cmd::native_links::resolve(&mut src, None, false);
    let src = crate::cmd::native_links::for_paste(s, Arc::new(src), from_file.as_deref().map(Path::new));

    let (parents, mut warnings) = if how.link { parents(s, entry, open, active) } else { (Parents::Unknown, Vec::new()) };
    if how.link && matches!(parents, Parents::Unknown) {
        warnings.extend(super::copies::without_link(entry.sources.len()));
    }
    let custom = if how.map_styles { rules_for(s, entry, open, same) } else { Vec::new() };
    let options = LinkOptions { map_styles: how.map_styles, custom_style_mapping: !custom.is_empty(), ..s.prefs.link_options.clone() };
    let link = match parents {
        Parents::Here => Some((options, None)),
        Parents::There(r) => Some((options, Some(r))),
        Parents::Unknown => None,
    };
    let linked = link.is_some();
    let st = s.doc()?;
    let mut op = CopiedFieldNames::from_source(if same {
        CopySource::SameDocument
    } else {
        let source = CopySource::other(&src, from_file.as_deref(), st.path.as_deref());
        open.and_then(|i| s.docs.get(i)).into_iter().fold(source, |source, st| source.open_as(st))
    });
    let rules = StyleRules { by_name: how.map_styles, custom, renamed: Vec::new() };
    let ready = Ready { entry, how, src, same, rules, layer: st.active_layer, link };
    let (new, styles, notes) = s.edit(|d, sel| {
        let placed = ready.put(d, &mut op, command)?;
        *sel = Selection::items(placed.0.clone());
        Ok(placed)
    })?;
    s.content.unsettled |= linked;
    warnings.extend(notes);

    let mut result = json!({"ids": new.iter().map(|id| id.0).collect::<Vec<_>>()});
    if let ([id], Some(EntrySource { object: LinkedObject::Story(_), .. })) = (new.as_slice(), entry.sources.first()) {
        result["id"] = json!(id.0);
        result["story"] = json!(s.doc()?.doc.item(*id).and_then(|it| it.text_frame()).map(|t| t.story.0));
    }
    if linked {
        result["links"] = json!(new.len());
    }
    if styles.as_object().is_some_and(|kinds| kinds.values().any(|v| v.as_object().is_some_and(|o| !o.is_empty()))) {
        result["styles"] = styles;
    }
    if !warnings.is_empty() {
        result["warnings"] = json!(warnings);
    }
    Ok(crate::cmd::object::with_dropped_actions(result, &op))
}

/// The custom rules of the active document for the content of `entry`, whose document is open at
/// `open` or was when it was collected. One without a link id has none: the empty id stands for this
/// document.
fn rules_for(s: &Session, entry: &Entry, open: Option<usize>, same: bool) -> Vec<StyleMapping> {
    let Some(st) = s.active() else { return Vec::new() };
    if same {
        return custom_rules(&st.doc, None);
    }
    let recorded = entry.sources.first().map(|source| source.doc.id.as_str()).unwrap_or_default();
    let id = open.and_then(|i| s.docs.get(i)).map_or(recorded, |st| st.doc.link_id.as_str());
    if id.is_empty() { Vec::new() } else { custom_rules(&st.doc, Some(id)) }
}

impl Ready<'_> {
    /// Puts the copies into `d`. → their ids, what became of their styles, and what to tell the user.
    fn put(&self, d: &mut Document, op: &mut CopiedFieldNames, command: &str) -> Result<(Vec<ItemId>, Value, Vec<String>)> {
        let sources = &self.entry.sources;
        let ids: Vec<ItemId> = sources.iter().map(|source| source.item).collect();
        let brought = bring(d, &self.src, &ids, &self.rules, self.same)?;
        let bounds = ids.iter().filter_map(|id| self.src.item(*id)).map(|it| it.bounds()).reduce(|a, b| a.union(b)).unwrap_or(Rect::ZERO);
        let by = match self.how.at {
            At::Original => Vec2::ZERO,
            At::Point(p) => p - bounds.origin(),
            At::Rect(r) => r.origin() - bounds.origin(),
        };
        let copies: Vec<_> = ids.iter().map(|id| (*id, self.how.spread, by)).collect();
        let (new, stories) = crate::cmd::object::duplicate_from_other_with_story_map(d, &brought.src, &copies, op)?;
        if new.len() != ids.len() {
            return Err(bad(command, "the item can't be read"));
        }
        let mut notes = brought.warnings;
        if !self.same {
            notes.extend(crate::cmd::layout::adopt_styles(d, &brought.src, &new)?);
        }
        settle_in(d, &new, stories.values().copied(), self.layer);
        if let At::Rect(r) = self.how.at {
            fit(d, &new, bounds + by, r);
        }
        if let Some((options, doc)) = &self.link {
            for (id, source) in new.iter().zip(sources) {
                let link = ContentLink {
                    parent: ContentParent { doc: doc.clone(), object: source.object, label: source.label.clone() },
                    parent_stamp: source.stamp.clone(),
                    child_stamps: PartStamps::default(),
                    updated_at: now(),
                    options: options.clone(),
                    renamed_styles: brought.renamed.clone(),
                };
                link_child(d, *id, source, link, self.same);
            }
        }
        Ok((new, brought.report, notes))
    }
}

/// Puts the copies `new`, with the stories they brought, on `layer` as objects of their own: what was
/// locked, or a local copy of a parent object, isn't here.
fn settle_in(d: &mut Document, new: &[ItemId], stories: impl Iterator<Item = StoryId>, layer: LayerId) {
    for story in stories {
        let Some(st) = d.story_mut(story) else { continue };
        st.for_each_text_mut(&mut |text| {
            for object in &mut text.objects {
                set_layer_deep(&mut Arc::make_mut(object).item, layer, 0);
            }
        });
    }
    for id in new {
        if let Some(it) = d.item_mut(*id) {
            set_layer_deep(it, layer, 0);
            it.locked = false;
            it.overrides = None;
        }
    }
}

/// Links the placed object `id` of `d`, or the story in it, as `link` says.
fn link_child(d: &mut Document, id: ItemId, source: &EntrySource, link: ContentLink, same: bool) {
    let child = match source.object {
        LinkedObject::Item(_) => {
            unlink_inside(d, id);
            LinkedObject::Item(id)
        }
        LinkedObject::Story(_) => match d.item(id).and_then(|it| it.text_frame()) {
            Some(frame) => LinkedObject::Story(frame.story),
            None => return,
        },
    };
    if link.options.remove_forced_line_breaks {
        without_forced_breaks(d, child);
    }
    let step = match source.object {
        // The older record says by the parent's revision whether it changed. What was collected
        // may be older than the parent is now.
        LinkedObject::Story(parent) if same => {
            let now = super::stamp::part_stamps(d, source.object, &mut Default::default()).map(|p| super::stamp::whole(source.object, &p));
            let fresh = now.as_ref() == Some(&source.stamp);
            d.story(parent).map(|st| (parent, if fresh { st.rev } else { st.rev.wrapping_sub(1) }))
        }
        _ => None,
    };
    write(d, child, Some(link), step);
}

/// Gives the placed objects `ids`, which take up `from`, the rectangle `to`: one object as its frame,
/// what it holds following as a resize has it; several scaled alike to fit in it, their text keeping
/// its size.
fn fit(d: &mut Document, ids: &[ItemId], from: Rect, to: Rect) {
    let scale = |from: f64, to: f64| if from > 1e-9 { to / from } else { 1.0 };
    let (mut x, mut y) = (scale(from.width(), to.width()), scale(from.height(), to.height()));
    if ids.len() > 1 {
        let both = match (from.width() > 1e-9, from.height() > 1e-9) {
            (true, false) => x,
            (false, true) => y,
            _ => x.min(y),
        };
        (x, y) = (both, both);
    }
    let m = Affine::translate(to.origin().to_vec2()) * Affine::scale_non_uniform(x, y) * Affine::translate(-from.origin().to_vec2());
    let pictures = Pictures::of(d);
    for id in ids {
        let Some(it) = d.item_mut(*id) else { continue };
        if it.flex.is_some() {
            resize_container(it, m);
        } else if matches!(it.content, Content::Group { .. }) {
            it.xf = m * it.xf;
        } else if it.xf.determinant().abs() > 1e-12 {
            let inner = it.xf.inverse() * m * it.xf;
            bake(it, inner);
            pictures.refit(it);
        }
    }
}

/// Remove Forced Line Breaks: in the text of `child`, the text frames of a group included, each
/// becomes a space, or nothing beside one or at an end of a paragraph.
pub(super) fn without_forced_breaks(d: &mut Document, child: LinkedObject) {
    let mut stories = Vec::new();
    match child {
        LinkedObject::Story(id) => stories.push(id),
        LinkedObject::Item(id) => {
            if let Some(it) = d.item(id).or_else(|| d.anchored_item(id)) {
                it.walk(&mut |i| stories.extend(i.text_frame().map(|t| t.story)));
            }
        }
    }
    for id in stories {
        if d.story(id).is_none_or(|st| !st.text.contains(FORCED_LINE_BREAK)) {
            continue;
        }
        if let Some(st) = d.story_mut(id) {
            st.for_each_text_mut(&mut spaced);
        }
        d.prune_story_text_ranges(id);
    }
}

/// [`without_forced_breaks`] for one text.
fn spaced(st: &mut Story) {
    // From the end, so that the places before stay true.
    let breaks: Vec<usize> = st.text.match_indices(FORCED_LINE_BREAK).map(|(at, _)| at).collect();
    for at in breaks.into_iter().rev() {
        let after = at + FORCED_LINE_BREAK.len_utf8();
        let ends = |c: Option<char>| c.is_none_or(|c| c == '\n' || c.is_whitespace());
        let beside = ends(st.text.get(..at).and_then(|t| t.chars().next_back())) || ends(st.text.get(after..).and_then(|t| t.chars().next()));
        st.replace(at..after, if beside { "" } else { " " });
    }
}

#[cfg(test)]
mod tests {
    use designcraft_doc::{ParaFormat, Story, StoryId};

    /// A break between words becomes one space; beside a space, another break or a paragraph's
    /// edge it goes; paragraphs stay.
    #[test]
    fn forced_breaks_become_single_spaces() {
        for (text, want) in [
            ("one\u{2028}two", "one two"),
            ("one \u{2028}two", "one two"),
            ("one\u{2028} two", "one two"),
            ("\u{2028}one\u{2028}\ntwo\u{2028}", "one\ntwo"),
            ("one\u{2028}\u{2028}two", "one two"),
        ] {
            let mut st = Story::with_text(StoryId(1), text, ParaFormat::default());
            super::spaced(&mut st);
            assert_eq!(st.text, want, "{text:?}");
            st.check().unwrap();
        }
    }
}
