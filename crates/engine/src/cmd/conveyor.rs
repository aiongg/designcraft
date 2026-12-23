//! The Content Conveyor: objects and stories collected from any open document, to be placed again as
//! copies or as linked content. It belongs to the session: collecting, browsing and clearing change
//! no document.

use std::collections::HashSet;
use std::sync::Arc;

use designcraft_doc::{Content, DocRef, Document, Item, ItemId, LinkedObject, Selection, Shape, SpreadRef, StoryId, TextFrame, TextFrameOptions};
use designcraft_geom::{Rect, shapes};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::content::{identity, place, stamp_of_active};
use super::{CommandSpec, always, bad, bool_or, cmd, has_doc, ok, str_param};
use crate::{DocState, EngineError, Result, Session};

/// The most entries the conveyor holds, and the most bytes of them all.
const MAX_ENTRIES: usize = 500;
const MAX_BYTES: usize = 256 << 20;

/// How much of a story names its entry.
const STORY_NAME_CHARS: usize = 24;

/// Place Options: what happens to an entry once it is placed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AfterPlacing {
    /// It leaves the conveyor.
    #[default]
    Remove,
    /// It stays loaded, to be placed again.
    Multiple,
    /// It stays on the conveyor and the next entry is loaded.
    Next,
}

/// The conveyor's options.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ConveyorOptions {
    /// What is placed stays linked to what was collected.
    pub create_link: bool,
    pub map_styles: bool,
    /// Collecting a frame of a threaded story collects all its frames.
    pub collect_threaded: bool,
    pub place: AfterPlacing,
}

impl Default for ConveyorOptions {
    fn default() -> Self {
        ConveyorOptions { create_link: false, map_styles: true, collect_threaded: false, place: AfterPlacing::Remove }
    }
}

/// Where a top-level object of an entry was collected.
#[derive(Clone, Debug)]
pub struct EntrySource {
    /// The object's id in the entry's snippet.
    pub(super) item: ItemId,
    /// The document's [`DocState::uid`].
    pub(super) uid: u64,
    /// The document as it was then, for when it has closed.
    pub(super) doc: DocRef,
    pub(super) object: LinkedObject,
    /// The stamp of the content collected.
    pub(super) stamp: String,
    pub(super) label: String,
}

/// Why a command does nothing now, in words the status line shows as they are.
pub(super) fn refused(why: impl Into<String>) -> EngineError {
    EngineError::Other(why.into())
}

/// One entry: an object, a story, or several objects placed together.
#[derive(Clone, Debug)]
pub struct Entry {
    pub id: u64,
    pub name: String,
    pub(super) snippet: Arc<Vec<u8>>,
    pub(super) sources: Vec<EntrySource>,
    size: (f64, f64),
    /// Placed as linked content whatever Create Link says (Edit › Place and Link).
    pub link: bool,
    pub set: bool,
}

/// See the module's description.
#[derive(Default)]
pub struct Conveyor {
    pub(super) entries: Vec<Entry>,
    pub(super) current: usize,
    pub options: ConveyorOptions,
    next_id: u64,
}

/// The document an entry's snippet holds, as [`Entry::snippet`] gives it; `None` when it can't be read. On any thread.
pub fn read_snippet(bytes: &[u8]) -> Option<Document> {
    let mut d = super::file_from(bytes).ok()?;
    super::native_links::resolve(&mut d, None, false);
    Some(d)
}

impl Entry {
    /// The entry's objects, as a document of its own holds them, and their ids in it: what a thumbnail shows.
    pub fn snippet(&self) -> (Arc<Vec<u8>>, Vec<ItemId>) {
        (Arc::clone(&self.snippet), self.sources.iter().map(|source| source.item).collect())
    }

    /// How many top-level objects it places.
    pub fn objects(&self) -> usize {
        self.sources.len()
    }

    /// The width and height of its objects together, in points.
    pub fn size(&self) -> (f64, f64) {
        self.size
    }
}

impl Conveyor {
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    /// The position of the entry the next click places.
    pub fn current(&self) -> usize {
        self.current
    }

    pub fn names(&self) -> Vec<String> {
        self.entries.iter().map(|e| e.name.clone()).collect()
    }

    /// Takes entry `i` out. The entry now at its place is the current one when it was.
    pub(super) fn remove(&mut self, i: usize) {
        if i >= self.entries.len() {
            return;
        }
        self.entries.remove(i);
        if i < self.current {
            self.current -= 1;
        }
        self.current = self.current.min(self.entries.len().saturating_sub(1));
    }

    /// Adds `new`, all of them or none.
    fn add(&mut self, new: Vec<Entry>) -> Result<()> {
        let bytes: usize = self.entries.iter().chain(&new).map(|e| e.snippet.len()).sum();
        if self.entries.len() + new.len() > MAX_ENTRIES || bytes > MAX_BYTES {
            return Err(refused("The conveyor is full: place or remove items first."));
        }
        for mut entry in new {
            self.next_id += 1;
            entry.id = self.next_id;
            self.entries.push(entry);
        }
        Ok(())
    }

    /// Is `source` on the conveyor as it is now?
    fn holds(&self, source: &EntrySource) -> bool {
        let same = |s: &EntrySource| s.uid == source.uid && s.object == source.object && s.stamp == source.stamp;
        self.entries.iter().any(|e| e.sources.iter().any(same))
    }

    /// `conveyor.state`.
    pub fn state(&self) -> Value {
        let entry = |e: &Entry| json!({"id": e.id, "name": e.name, "set": e.set, "link": e.link, "objects": e.sources.len()});
        json!({
            "entries": self.entries.iter().map(entry).collect::<Vec<_>>(),
            "current": (!self.entries.is_empty()).then_some(self.current),
            "options": self.options,
        })
    }
}

/// What to collect.
pub(super) enum Collect {
    /// These top-level objects of the active document.
    Items(Vec<ItemId>),
    /// The text of a story alone.
    Story(StoryId),
}

/// What a collecting command names: `ids`, `story`, else the selection (with an insertion point, its
/// story). `None` when nothing is selected.
pub(super) fn named(s: &Session, p: &Value, command: &str) -> Result<Option<Collect>> {
    let given = |key: &str| p.get(key).filter(|v| !v.is_null());
    let st = s.doc()?;
    if given("story").is_some() && given("ids").is_some() {
        return Err(bad(command, "give `ids` or `story`, not both"));
    }
    if let Some(v) = given("story") {
        let id = v.as_u64().map(StoryId).ok_or_else(|| bad(command, "`story` must be an integer id"))?;
        return Ok(Some(Collect::Story(id)));
    }
    if let Some(v) = given("ids") {
        let ids = v.as_array().and_then(|list| list.iter().map(|v| v.as_u64().map(ItemId)).collect::<Option<Vec<_>>>());
        let ids = ids.ok_or_else(|| bad(command, "`ids` must be a list of ids"))?;
        return Ok((!ids.is_empty()).then_some(Collect::Items(ids)));
    }
    if let Some(id) = super::id_param(p, "id") {
        return Ok(Some(Collect::Items(vec![id])));
    }
    if !st.selection.items.is_empty() {
        return Ok(Some(Collect::Items(st.selection.items.clone())));
    }
    Ok(st.selection.text.map(|t| Collect::Story(t.story)))
}

/// Collects `what` from the active document, everything or nothing, and → how many entries were
/// added. The document and its selection stay as they are.
pub(super) fn collect(s: &mut Session, what: Collect, set: bool, threaded: bool, link: bool, command: &str) -> Result<usize> {
    let new = gather(s, what, set, threaded, link, command)?;
    let added = new.len();
    s.conveyor.add(new)?;
    Ok(added)
}

/// The entries [`collect`] adds, not on the conveyor yet.
pub(super) fn gather(s: &mut Session, what: Collect, set: bool, threaded: bool, link: bool, command: &str) -> Result<Vec<Entry>> {
    match what {
        Collect::Story(id) => Ok(vec![story_entry(s, id, link, command)?]),
        Collect::Items(ids) => {
            check_ids(&s.doc()?.doc, &ids, command)?;
            let groups = grouped(&s.doc()?.doc, &ids, set, threaded);
            groups.into_iter().map(|ids| entry(s, &ids, link)).collect()
        }
    }
}

/// Each of `ids` must be an object of its own on a spread.
fn check_ids(d: &Document, ids: &[ItemId], command: &str) -> Result<()> {
    for id in ids {
        match d.find(*id) {
            Some(loc) if loc.path.len() == 1 => {}
            Some(_) => return Err(refused(format!("object {} is inside a group; collect the group", id.0))),
            None if d.anchored_item(*id).is_some() => {
                return Err(refused(format!("object {} is anchored in text; collect the frame that holds the text", id.0)));
            }
            None => return Err(bad(command, format!("no object with id {}", id.0))),
        }
    }
    Ok(())
}

/// The objects of each entry that collecting `ids` makes: one for all with `set`, else one each. With
/// `threaded`, a text frame brings the other frames of its story into its entry.
fn grouped(d: &Document, ids: &[ItemId], set: bool, threaded: bool) -> Vec<Vec<ItemId>> {
    let thread = |id: ItemId| -> Vec<ItemId> {
        let frames = d.item(id).and_then(Item::text_frame).and_then(|t| d.story(t.story)).map(|st| st.frames.clone()).unwrap_or_default();
        if !threaded || frames.len() < 2 {
            return vec![id];
        }
        let mut whole: Vec<ItemId> = Vec::new();
        for top in frames.iter().filter_map(|f| d.top_level_of(*f)) {
            if !whole.contains(&top) {
                whole.push(top);
            }
        }
        whole
    };
    let mut seen = HashSet::new();
    let mut groups: Vec<Vec<ItemId>> = Vec::new();
    for id in ids {
        let new: Vec<ItemId> = if seen.contains(id) { Vec::new() } else { thread(*id).into_iter().filter(|i| seen.insert(*i)).collect() };
        match groups.first_mut() {
            Some(first) if set => first.extend(new),
            _ if new.is_empty() => {}
            _ => groups.push(new),
        }
    }
    groups
}

/// The top-level objects `ids` as one entry.
fn entry(s: &mut Session, ids: &[ItemId], link: bool) -> Result<Entry> {
    // The snippet is of the selection, which comes back whatever happens.
    let st = s.doc_mut()?;
    let keep = std::mem::replace(&mut st.selection, Selection::items(ids.to_vec()));
    let snippet = super::file::snippet_bytes(s);
    s.doc_mut()?.selection = keep;
    let snippet = Arc::new(snippet?);
    let mut sources = Vec::with_capacity(ids.len());
    for id in ids {
        sources.push(source(s, *id, LinkedObject::Item(*id))?);
    }
    let d = &s.doc()?.doc;
    let name = match ids {
        [id] => d.item(*id).map(item_name).unwrap_or_default(),
        _ => format!("{} objects", ids.len()),
    };
    let bounds = ids.iter().filter_map(|id| d.item(*id)).map(Item::bounds).reduce(|a, b| a.union(b)).unwrap_or(Rect::ZERO);
    Ok(Entry { id: 0, name, snippet, sources, size: (bounds.width(), bounds.height()), link, set: ids.len() > 1 })
}

/// An object's name in the conveyor: its script label, else what it is.
fn item_name(it: &Item) -> String {
    if it.label.is_empty() { it.default_label().trim_matches(|c| c == '<' || c == '>').to_string() } else { it.label.clone() }
}

/// The text of story `id` as one entry: a frame of the size of the story's first one shows it.
fn story_entry(s: &mut Session, id: StoryId, link: bool, command: &str) -> Result<Entry> {
    let st = s.doc()?;
    let story = st.doc.story(id).ok_or_else(|| bad(command, format!("no story {}", id.0)))?;
    let name = identity::story_label(story, STORY_NAME_CHARS);
    let (clip, item) = story_clip(&st.doc, id)?;
    let size = clip.item(item).map(Item::bounds).map_or((0.0, 0.0), |b| (b.width(), b.height()));
    let snippet = Arc::new(super::file_bytes(&clip)?);
    Ok(Entry { id: 0, name, snippet, sources: vec![source(s, item, LinkedObject::Story(id))?], size, link, set: false })
}

/// A document whose first spread holds one frame with story `id` of `d` in it, as a clipping holds
/// objects, and that frame's id.
pub(super) fn story_clip(d: &Document, id: StoryId) -> Result<(Document, ItemId)> {
    let first = d.story(id).and_then(|st| st.frames.iter().find_map(|f| d.item(*f)));
    let bounds = first.map(Item::bounds).filter(|b| b.width() > 0.0 && b.height() > 0.0).unwrap_or(Rect::new(0.0, 0.0, 200.0, 200.0));
    let layer = first.map_or_else(|| d.default_layer(), |it| it.layer);
    let mut clip = d.clone();
    // Ids of its own: the clone shares the original's floor, which this must not raise.
    clip.next_id = clip.id_base();
    clip.id_floor = Default::default();
    let mut kept = d.story(id).map(|st| d.anchored_stories(st)).unwrap_or_default();
    kept.extend(d.stories.get(&id).map(|st| (id, st.clone())));
    clip.stories = kept.into_iter().collect();
    for sp in clip.spreads.iter_mut().chain(clip.parents.iter_mut()) {
        Arc::make_mut(sp).items.clear();
    }
    let item = ItemId(clip.alloc());
    let mut frame = Item::new(item, layer, Shape::Rectangle, shapes::rectangle(bounds));
    frame.content = Content::Text(TextFrame { story: id, options: TextFrameOptions::default() });
    frame.object_style = clip.styles.default_text_frame.clone();
    if let Some(style) = clip.styles.object_style(&frame.object_style) {
        style.apply_to(&mut frame);
    }
    if let Some(st) = clip.story_mut(id) {
        st.frames = vec![item];
    }
    clip.insert_item(SpreadRef::Doc(0), frame, None)?;
    let assets = clip.used_assets();
    clip.assets.retain(|k, _| assets.contains(k));
    clip.hyperlinks.clear();
    clip.bookmarks.clear();
    Ok((clip, item))
}

fn source(s: &mut Session, item: ItemId, object: LinkedObject) -> Result<EntrySource> {
    let stamp = stamp_of_active(s, object).unwrap_or_default();
    let st: &DocState = s.doc()?;
    let label = super::content::label(&st.doc, object).unwrap_or_default();
    Ok(EntrySource { item, uid: st.uid, doc: identity::doc_ref(st), object, stamp, label })
}

/// The objects of the active document in a scope of `conveyor.load`, in page order: by page, then
/// from the top, then from the left; the pasteboard of a spread comes after its pages. Hidden
/// objects and those of parent spreads are left out. `pages`: those pages alone (from 0).
fn in_scope(d: &Document, pages: Option<&HashSet<usize>>) -> Vec<ItemId> {
    let mut found: Vec<(usize, usize, f64, f64, ItemId)> = Vec::new();
    let mut first_page = 0;
    for (si, sp) in d.spreads.iter().enumerate() {
        for it in &sp.items {
            if it.hidden || d.layer(it.layer).is_some_and(|l| !l.visible) {
                continue;
            }
            let b = it.bounds();
            let page = sp.pages.iter().position(|pg| pg.bounds().contains(b.center()));
            if pages.is_none_or(|pages| page.is_some_and(|p| pages.contains(&(first_page + p)))) {
                found.push((si, page.unwrap_or(sp.pages.len()), b.y0, b.x0, it.id));
            }
        }
        first_page += sp.pages.len();
    }
    found.sort_by(|a, b| (a.0, a.1).cmp(&(b.0, b.1)).then(a.2.total_cmp(&b.2)).then(a.3.total_cmp(&b.3)));
    found.into_iter().map(|f| f.4).collect()
}

fn load(s: &mut Session, p: &Value) -> Result<Value> {
    const ID: &str = "conveyor.load";
    let st = s.doc()?;
    let ids = match str_param(p, "scope") {
        Some("selection") => st.selection.items.clone(),
        Some("pages") => {
            let text = str_param(p, "pages").map(str::trim).filter(|t| !t.is_empty()).ok_or_else(|| bad(ID, "`pages` is missing"))?;
            let numbering = if s.prefs.absolute_page_numbers {
                designcraft_doc::page_range::PageNumbering::Absolute
            } else {
                designcraft_doc::page_range::PageNumbering::Section
            };
            let pages = designcraft_doc::page_range::resolve_page_range(Some(&st.doc), text, st.doc.page_count(), numbering)
                .map_err(|e| refused(format!("{text} is not a page range: {e}")))?;
            in_scope(&st.doc, Some(&pages.into_iter().collect()))
        }
        Some("all") => in_scope(&st.doc, None),
        _ => return Err(bad(ID, "`scope` must be selection, pages or all")),
    };
    if ids.is_empty() && str_param(p, "scope") == Some("selection") {
        return Ok(json!({"added": 0, "skipped": 0, "note": "Nothing is selected"}));
    }
    check_ids(&st.doc, &ids, ID)?;
    let single = bool_or(p, "single", false);
    let groups = grouped(&st.doc, &ids, false, s.conveyor.options.collect_threaded);
    let mut kept: Vec<Vec<ItemId>> = Vec::new();
    let mut skipped = 0;
    for group in groups {
        let mut held = true;
        for id in &group {
            let source = source(s, *id, LinkedObject::Item(*id))?;
            held &= s.conveyor.holds(&source);
        }
        if held {
            skipped += 1;
        } else {
            kept.push(group);
        }
    }
    if single && !kept.is_empty() {
        kept = vec![kept.concat()];
    }
    if s.conveyor.entries.len() + kept.len() > MAX_ENTRIES {
        return Err(refused("The conveyor is full: place or remove items first."));
    }
    let new = kept.iter().map(|ids| entry(s, ids, false)).collect::<Result<Vec<_>>>()?;
    let added = new.len();
    s.conveyor.add(new)?;
    Ok(json!({"added": added, "skipped": skipped}))
}

/// The entry a command's `index` names, which must be there.
fn index_param(s: &Session, p: &Value, command: &str) -> Result<Option<usize>> {
    let Some(v) = p.get("index").filter(|v| !v.is_null()) else { return Ok(None) };
    let i = v.as_u64().and_then(|i| usize::try_from(i).ok()).ok_or_else(|| bad(command, "`index` must be a whole number"))?;
    if i >= s.conveyor.entries.len() {
        return Err(bad(command, format!("the conveyor has no item {i}")));
    }
    Ok(Some(i))
}

fn browse(s: &mut Session, p: &Value) -> Result<Value> {
    const ID: &str = "conveyor.browse";
    let last = s.conveyor.entries.len().checked_sub(1).ok_or_else(|| refused("The conveyor is empty"))?;
    let current = match (index_param(s, p, ID)?, p.get("delta").and_then(Value::as_i64)) {
        (Some(i), None) => i,
        (None, Some(by)) => {
            let by_steps = usize::try_from(by.unsigned_abs()).unwrap_or(usize::MAX);
            if by < 0 { s.conveyor.current.saturating_sub(by_steps) } else { s.conveyor.current.saturating_add(by_steps).min(last) }
        }
        _ => return Err(bad(ID, "give `delta` or `index`")),
    };
    s.conveyor.current = current;
    Ok(json!({"current": current}))
}

fn set_options(s: &mut Session, p: &Value) -> Result<Value> {
    const ID: &str = "conveyor.options";
    let mut all = serde_json::to_value(s.conveyor.options).map_err(|e| bad(ID, e.to_string()))?;
    for (key, v) in p.as_object().into_iter().flatten().filter(|(_, v)| !v.is_null()) {
        if all.get(key).is_none() {
            return Err(bad(ID, format!("unknown option {key}")));
        }
        all[key.as_str()] = v.clone();
    }
    s.conveyor.options = serde_json::from_value(all).map_err(|e| bad(ID, e.to_string()))?;
    serde_json::to_value(s.conveyor.options).map_err(|e| bad(ID, e.to_string()))
}

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(noundo "conveyor.collect", "Collect", [], None,
        "{ids? (top-level objects; default: the selection, or the story of the insertion point), story?: a story's text alone, set?: bool (all as one item; default false), threaded?: bool (a text frame brings every frame of its story, as one item; default: the conveyor's option)} — onto the Content Conveyor, all or nothing; the selection stays → {count: items now there, added}. An object in a group or anchored in text is refused, and so is more than the conveyor holds (500 items, 256 MiB)",
        has_doc, |s, p| {
            const ID: &str = "conveyor.collect";
            let what = named(s, p, ID)?.ok_or_else(|| refused(super::NOTHING_TO_LINK))?;
            let threaded = bool_or(p, "threaded", s.conveyor.options.collect_threaded);
            let added = collect(s, what, bool_or(p, "set", false), threaded, false, ID)?;
            Ok(json!({"count": s.conveyor.entries.len(), "added": added}))
        }),
        cmd!(
            "conveyor.place",
            "Place",
            [],
            None,
            "{index? (default: the current item), spread? (0), x?, y? (the top left; default: where it was collected), rect?: [x0, y0, x1, y1] (instead of x and y: one object takes it as its frame, several are scaled to fit in it), link?: bool (default: the item's own, or Create Link), mapStyles?: bool (default: Map Styles), place?: remove|multiple|next (default: the Place Option), keep?: bool (true: as `multiple`)} — a collected item into this document, on the active layer, as one undo step → {ids, links?: how many are linked, styles?: {mapped, added, renamed}, warnings?}",
            has_doc,
            place::conveyor_place
        ),
        cmd!(noundo "conveyor.load", "Load Conveyor…", [], None,
            "{scope: selection|pages|all, pages?: a page range such as \"1-3, 5\" (with scope pages), single?: bool (everything as one item; default false)} — the document's top-level objects, in page order, after what is on the conveyor; hidden and parent-page objects are left out, and `all` takes the pasteboard along → {added, skipped: those already there unchanged, note?}",
            has_doc, load),
        cmd!(noundo "conveyor.browse", "Browse Conveyor", [], None, "{delta | index} — another item becomes the current one, which is placed next; stops at the ends → {current}", always, browse),
        cmd!(noundo "conveyor.options", "Conveyor Options", [], None,
            "{createLink?: bool, mapStyles?: bool, collectThreaded?: bool, place?: remove|multiple|next} — the options the conveyor's commands use when they aren't given → the options now",
            always, set_options),
        cmd!(noundo "conveyor.remove", "Remove Item", [], None, "{index? (default: the current item)} → {count}", always, |s, p| {
            const ID: &str = "conveyor.remove";
            if s.conveyor.is_empty() {
                return Err(refused("The conveyor is empty"));
            }
            let i = index_param(s, p, ID)?.unwrap_or(s.conveyor.current);
            s.conveyor.remove(i);
            Ok(json!({"count": s.conveyor.entries.len()}))
        }),
        cmd!(query "conveyor.state", "Conveyor Contents", [], None,
            "{} → {entries: [{id, name, set, link, objects: how many}], current: index or null, options: {createLink, mapStyles, collectThreaded, place}}", always, |s, _| Ok(s.conveyor.state())),
        cmd!(query "conveyor.list", "Conveyor", [], None, "{} → [name]", always, |s, _| Ok(json!(s.conveyor.names()))),
        cmd!(noundo "conveyor.clear", "Clear Conveyor", [], None, "{}", always, |s, _| {
            s.conveyor.entries.clear();
            s.conveyor.current = 0;
            ok()
        }),
    ]
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use crate::Session;

    #[test]
    fn content_collector_and_placer() {
        let mut s = Session::new();
        s.execute("file.new", &json!({"pages": 2})).unwrap();
        let a = s.execute("frame.create", &json!({"rect": [72, 72, 172, 122], "content": "text", "text": "Reused", "caret": false})).unwrap()["id"]
            .clone();
        let b = s.execute("frame.create", &json!({"rect": [200, 72, 260, 122]})).unwrap()["id"].clone();
        assert_eq!(s.execute("conveyor.collect", &json!({"ids": [a, b]})).unwrap()["count"], 2);
        let r = s.execute("conveyor.place", &json!({"spread": 1, "x": 300, "y": 300})).unwrap();
        let id = designcraft_doc::ItemId(r["ids"][0].as_u64().unwrap());
        let d = &s.doc().unwrap().doc;
        assert_eq!(d.item(id).unwrap().bounds().x0, 300.0);
        assert!(d.find(id).is_some_and(|l| l.spread == designcraft_doc::SpreadRef::Doc(1)));
        assert_eq!(s.execute("conveyor.list", &json!({})).unwrap().as_array().unwrap().len(), 1, "placed objects leave the conveyor");
        s.execute("conveyor.place", &json!({"keep": true})).unwrap();
        assert_eq!(s.execute("conveyor.list", &json!({})).unwrap().as_array().unwrap().len(), 1);
    }
}
