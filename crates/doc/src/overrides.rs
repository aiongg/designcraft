//! Local overrides: the copies pages hold of parent items, and what each copy still takes from its parent item.
//!
//! A copy's attributes come in eight groups ([`FollowGroup`]). The copy follows its parent item in a group as long as the
//! user hasn't changed the group's values on the copy. To tell, it keeps a hash of the values it last took
//! ([`Follows`]): other values, or a hash that can't be compared, count as changed. The hashes leave out the ids of what
//! is copied along (stories, tables, anchors, nested objects), so equal values have equal hashes on the copy, on its
//! parent item and on a copy of the copy.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use designcraft_geom::{Affine, Vec2};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;

use crate::edit::{ItemLoc, SpreadRef};
use crate::ids::{ItemId, StoryId};
use crate::item::{Content, Item, TextFrameOptions, Transparency};
use crate::items::ItemFlags;
use crate::page::Spread;
use crate::story::Story;
use crate::{Document, Table};

/// Groups in groups, and stories in cells and notes, nesting deeper than this are not compared.
const MAX_NESTING: usize = 32;

/// Attributes that follow the parent item, or have been changed on the copy, together. An item's other attributes (name,
/// layer, visibility, text wrap, form field, export options and so on) are copied once.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FollowGroup {
    /// Fill, stroke and the object style's name.
    FillStroke,
    /// The text, the graphic or the objects inside.
    Content,
    /// The path and its place on the page.
    Transform,
    Corners,
    /// Text Frame Options.
    TextFrame,
    Lock,
    /// Opacity and blend mode of the object and of its fill, stroke and text; isolation and knockout.
    Transparency,
    Effects,
}

impl FollowGroup {
    pub const ALL: [FollowGroup; 8] = [
        FollowGroup::FillStroke,
        FollowGroup::Content,
        FollowGroup::Transform,
        FollowGroup::Corners,
        FollowGroup::TextFrame,
        FollowGroup::Lock,
        FollowGroup::Transparency,
        FollowGroup::Effects,
    ];

    pub fn name(self) -> &'static str {
        match self {
            FollowGroup::FillStroke => "fillStroke",
            FollowGroup::Content => "content",
            FollowGroup::Transform => "transform",
            FollowGroup::Corners => "corners",
            FollowGroup::TextFrame => "textFrame",
            FollowGroup::Lock => "lock",
            FollowGroup::Transparency => "transparency",
            FollowGroup::Effects => "effects",
        }
    }
}

/// The groups an override follows, each with the hash of the values it last took from its parent item.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Follows {
    #[serde(skip_serializing_if = "Option::is_none", deserialize_with = "hash")]
    fill_stroke: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none", deserialize_with = "hash")]
    content: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none", deserialize_with = "hash")]
    transform: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none", deserialize_with = "hash")]
    corners: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none", deserialize_with = "hash")]
    text_frame: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none", deserialize_with = "hash")]
    lock: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none", deserialize_with = "hash")]
    transparency: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none", deserialize_with = "hash")]
    effects: Option<u64>,
    /// The story the copy got with its content: a frame that shows another one has other content.
    #[serde(skip_serializing_if = "Option::is_none")]
    story: Option<StoryId>,
}

/// A stored hash; what isn't one counts as none, so that the group is the copy's own.
fn hash<'de, D: Deserializer<'de>>(d: D) -> Result<Option<u64>, D::Error> {
    Ok(Value::deserialize(d)?.as_u64())
}

impl Follows {
    fn slot(&mut self, group: FollowGroup) -> &mut Option<u64> {
        match group {
            FollowGroup::FillStroke => &mut self.fill_stroke,
            FollowGroup::Content => &mut self.content,
            FollowGroup::Transform => &mut self.transform,
            FollowGroup::Corners => &mut self.corners,
            FollowGroup::TextFrame => &mut self.text_frame,
            FollowGroup::Lock => &mut self.lock,
            FollowGroup::Transparency => &mut self.transparency,
            FollowGroup::Effects => &mut self.effects,
        }
    }

    fn get(&self, group: FollowGroup) -> Option<u64> {
        match group {
            FollowGroup::FillStroke => self.fill_stroke,
            FollowGroup::Content => self.content,
            FollowGroup::Transform => self.transform,
            FollowGroup::Corners => self.corners,
            FollowGroup::TextFrame => self.text_frame,
            FollowGroup::Lock => self.lock,
            FollowGroup::Transparency => self.transparency,
            FollowGroup::Effects => self.effects,
        }
    }

    pub fn groups(&self) -> Vec<FollowGroup> {
        FollowGroup::ALL.into_iter().filter(|g| self.get(*g).is_some()).collect()
    }
}

impl Item {
    /// Makes an override an ordinary item.
    pub fn detach(&mut self) {
        self.overrides = None;
        self.follows = None;
    }

    /// Points an override at `to`, or makes it an ordinary item when that is `None`.
    pub fn retarget_override(&mut self, to: Option<ItemId>) {
        if to.is_none() {
            self.detach();
        }
        self.overrides = to;
    }

    /// For an override that shows other text than its parent item from now on: a thread's.
    pub fn keep_own_text(&mut self) {
        if let Some(f) = self.follows.as_mut() {
            (f.content, f.story) = (None, None);
        }
    }

    /// For a copy of the item whose text is the copy `to` of the item's story `from`.
    pub fn retarget_follow_story(&mut self, from: StoryId, to: StoryId) {
        if let Some(f) = self.follows.as_mut() {
            f.story = (f.story == Some(from)).then_some(to);
        }
    }

    /// Takes the values of `group` from `parent`, moved by `shift`. For [`FollowGroup::Content`] these are the options that
    /// go with what is inside; the inside itself has to be copied.
    pub fn take_group(&mut self, parent: &Item, group: FollowGroup, shift: Vec2) {
        match group {
            FollowGroup::Content => {
                (self.graphic_type, self.pdf_layer_override, self.active_state) =
                    (parent.graphic_type, parent.pdf_layer_override, parent.active_state);
                self.pdf_hidden_layers.clone_from(&parent.pdf_hidden_layers);
                self.states.clone_from(&parent.states);
                self.media.clone_from(&parent.media);
                self.flex.clone_from(&parent.flex);
            }
            FollowGroup::FillStroke => {
                (self.fill, self.stroke, self.object_style) = (parent.fill.clone(), parent.stroke.clone(), parent.object_style.clone());
            }
            FollowGroup::Transform => {
                (self.shape, self.path, self.xf) = (parent.shape, parent.path.clone(), Affine::translate(shift) * parent.xf);
            }
            FollowGroup::Corners => self.corners = parent.corners,
            FollowGroup::TextFrame => {
                if let (Some(to), Some(from)) = (self.text_frame_mut(), parent.text_frame()) {
                    // The mark of a parent page's primary text frame is each frame's own.
                    to.options = TextFrameOptions { primary: to.options.primary, ..from.options.clone() };
                }
            }
            FollowGroup::Lock => self.locked = parent.locked,
            FollowGroup::Transparency => {
                (self.opacity, self.blend, self.isolate, self.knockout) = (parent.opacity, parent.blend, parent.isolate, parent.knockout);
                let (to, from) = (&mut self.levels, &parent.levels);
                for (to, from) in [(&mut to.fill, &from.fill), (&mut to.stroke, &from.stroke), (&mut to.text, &from.text)] {
                    (to.opacity, to.blend) = (from.opacity, from.blend);
                }
            }
            FollowGroup::Effects => {
                self.effects = parent.effects.clone();
                let (to, from) = (&mut self.levels, &parent.levels);
                for (to, from) in [(&mut to.fill, &from.fill), (&mut to.stroke, &from.stroke), (&mut to.text, &from.text)] {
                    to.effects = from.effects.clone();
                }
            }
        }
    }
}

/// An override on a spread.
#[derive(Clone, Debug)]
pub struct OverrideCopy {
    pub id: ItemId,
    /// The parent item it overrides.
    pub of: ItemId,
    pub loc: ItemLoc,
    /// Index on the spread of the page that hides the parent item for this copy: the page the copy is on, or, when that
    /// one doesn't hide it, the first that does.
    pub page: Option<usize>,
    /// Index on the spread of the page the copy is on.
    pub on: Option<usize>,
    /// The index of the parent spread the parent item is on, and that of its page there. `None` when it isn't a
    /// top-level item of a parent spread.
    pub parent: Option<(usize, usize)>,
}

impl Spread {
    /// The page of this parent spread that item `it` on it belongs to: its index and top left corner.
    fn page_of_parent_item(&self, it: &Item) -> Option<(usize, Vec2)> {
        let at = if self.pages.len() > 1 { self.page_at_x(it.bounds().center().x)? } else { 0 };
        Some((at, Vec2::new(self.pages.get(at)?.x, 0.0)))
    }
}

fn value(v: &impl Serialize) -> Option<Value> {
    serde_json::to_value(v).ok()
}

/// The hashed form of a number: thousandths of a hundredth of a point, so that moving a page and back, or a file format's
/// decimals, change nothing. The offset keeps values with few decimals off the edges of the steps.
fn step(x: f64) -> i64 {
    ((x + 3.141_59e-7) * 1e5).round() as i64
}

/// FNV-1a (64 bit).
struct Fnv(u64);

impl Fnv {
    fn bytes(&mut self, bytes: &[u8]) {
        for b in bytes {
            self.0 = (self.0 ^ u64::from(*b)).wrapping_mul(0x0000_0100_0000_01b3);
        }
    }

    fn text(&mut self, tag: u8, s: &str) {
        self.bytes(&[tag]);
        self.bytes(&(s.len() as u64).to_le_bytes());
        self.bytes(s.as_bytes());
    }

    fn value(&mut self, v: &Value) {
        match v {
            Value::Null => self.bytes(b"n"),
            Value::Bool(on) => self.bytes(if *on { b"t" } else { b"f" }),
            Value::Number(n) => match n.as_f64().filter(|_| n.is_f64()) {
                Some(x) => {
                    self.bytes(b"x");
                    self.bytes(&step(x).to_le_bytes());
                }
                None => self.text(b'i', &n.to_string()),
            },
            Value::String(s) => self.text(b's', s),
            Value::Array(list) => {
                self.bytes(b"[");
                self.bytes(&(list.len() as u64).to_le_bytes());
                for v in list {
                    self.value(v);
                }
            }
            Value::Object(map) => {
                self.bytes(b"{");
                self.bytes(&(map.len() as u64).to_le_bytes());
                let mut keys: Vec<&String> = map.keys().collect();
                keys.sort_unstable();
                for k in keys {
                    self.text(b'k', k);
                    self.value(&map[k]);
                }
            }
        }
    }
}

fn hash_of(v: &Value) -> u64 {
    let mut fnv = Fnv(0xcbf2_9ce4_8422_2325);
    fnv.value(v);
    fnv.0
}

/// Copies of stories and items with the ids of what is in them replaced by their order, so that equal content is equal.
struct Plain<'a> {
    doc: &'a Document,
    /// The stories met so far, in order: each is written out once, which also ends a loop of stories.
    stories: HashMap<StoryId, u64>,
}

impl Plain<'_> {
    /// `None`: nested too deeply to compare.
    fn item(&mut self, it: &Item, depth: usize) -> Option<Item> {
        if depth > MAX_NESTING {
            return None;
        }
        let mut it = it.clone();
        it.id = ItemId(0);
        it.detach();
        self.content(&mut it.content, depth)?;
        Some(it)
    }

    fn content(&mut self, content: &mut Content, depth: usize) -> Option<()> {
        match content {
            Content::Unassigned => {}
            // The graphic's text wrap is copied once, as the frame's is.
            Content::Graphic(g) => g.wrap = Default::default(),
            Content::Text(t) => {
                t.options.primary = false;
                t.story = self.nested_story(t.story, depth)?;
            }
            Content::Group { items } => {
                for child in items.iter_mut() {
                    *child = Arc::new(self.item(child, depth + 1)?);
                }
            }
        }
        Some(())
    }

    /// In place of the id of a story a nested frame shows: the hash of its text, or the place of one met before.
    fn nested_story(&mut self, id: StoryId, depth: usize) -> Option<StoryId> {
        if let Some(at) = self.stories.get(&id) {
            return Some(StoryId(*at));
        }
        self.stories.insert(id, self.stories.len() as u64);
        let Some(story) = self.doc.story(id) else { return Some(StoryId(0)) };
        let story = self.story(story, depth + 1)?;
        Some(StoryId(hash_of(&value(&story)?)))
    }

    fn story(&mut self, story: &Story, depth: usize) -> Option<Story> {
        if depth > MAX_NESTING {
            return None;
        }
        let mut st = story.clone();
        (st.id, st.rev, st.link, st.file_link) = (StoryId(0), 0, None, None);
        st.frames.clear();
        let mut tables = HashMap::new();
        for (k, (old, table)) in (1..).zip(std::mem::take(&mut st.tables)) {
            tables.insert(old, k);
            st.tables.insert(k, Arc::new(self.table(&table, k, depth)?));
        }
        for p in &mut st.paras {
            p.table = p.table.map(|t| tables.get(&t).copied().unwrap_or(0));
            p.caption_of = p.caption_of.map(|t| tables.get(&t).copied().unwrap_or(0));
        }
        let mut anchors = HashMap::new();
        for (k, anchor) in (1..).zip(st.anchors.iter_mut()) {
            anchors.insert(anchor.id, k);
            Arc::make_mut(anchor).id = k;
        }
        for x in &mut st.xrefs {
            if let Some(k) = anchors.get(&x.target) {
                Arc::make_mut(x).target = *k;
            }
        }
        for note in st.notes.iter_mut().chain(st.endnotes.iter_mut()) {
            let text = self.story(&note.text, depth + 1)?;
            Arc::make_mut(note).text = text;
        }
        for object in &mut st.objects {
            let item = self.item(&object.item, depth + 1)?;
            let object = Arc::make_mut(object);
            object.item = item;
            object.caption_id = object.caption_id.map(|_| ItemId(0));
        }
        Some(st)
    }

    fn table(&mut self, table: &Table, id: u64, depth: usize) -> Option<Table> {
        let mut t = table.clone();
        t.id = id;
        for cell in &mut t.cells {
            cell.text = self.story(&cell.text, depth + 1)?;
        }
        Some(t)
    }
}

impl Document {
    /// The overrides on spread `r`, those in groups included.
    pub fn override_copies(&self, r: SpreadRef) -> Vec<OverrideCopy> {
        let Some(sp) = self.spread(r).filter(|sp| sp.items.has_any(ItemFlags::OVERRIDE)) else { return Vec::new() };
        let mut out = Vec::new();
        let places = self.parent_item_places();
        let page_of = |(si, k): &(usize, usize)| {
            let parent = self.parents.get(*si)?;
            parent.page_of_parent_item(parent.items.get(*k)?).map(|(at, _)| (*si, at))
        };
        let mut stack: Vec<(&Item, Affine, Vec<usize>)> = Vec::new();
        for (k, top) in sp.items.iter().enumerate() {
            stack.push((&**top, Affine::IDENTITY, vec![k]));
            while let Some((it, outer, path)) = stack.pop() {
                for (k, child) in it.children().iter().enumerate() {
                    stack.push((&**child, outer * it.xf, path.iter().copied().chain([k]).collect()));
                }
                let Some(of) = it.overrides else { continue };
                let on = sp.page_at_x(outer.transform_rect_bbox(it.bounds()).center().x);
                let hides = |page: &usize| sp.pages.get(*page).is_some_and(|pg| pg.overridden.contains(&of));
                let page = on.filter(hides).or_else(|| (0..sp.pages.len()).find(hides));
                out.push(OverrideCopy { id: it.id, of, loc: ItemLoc { spread: r, path }, page, on, parent: places.get(&of).and_then(page_of) });
            }
        }
        out
    }

    /// Override `id`, where it is on a spread.
    pub fn override_copy(&self, id: ItemId) -> Option<OverrideCopy> {
        let r = self.find(id)?.spread;
        self.override_copies(r).into_iter().find(|copy| copy.id == id)
    }

    /// The top-level items of the parent spreads: each with the index of its spread and its own there.
    pub fn parent_item_places(&self) -> HashMap<ItemId, (usize, usize)> {
        let of = |(si, sp): (usize, &Arc<Spread>)| sp.items.iter().enumerate().map(|(k, it)| (it.id, (si, k))).collect::<Vec<_>>();
        self.parents.iter().enumerate().flat_map(of).collect()
    }

    fn group_hash(&self, it: &Item, group: FollowGroup, origin: Option<Vec2>) -> Option<u64> {
        let of = |f: fn(&Transparency) -> Option<Value>| Some((f(&it.levels.fill)?, f(&it.levels.stroke)?, f(&it.levels.text)?));
        let v = match group {
            FollowGroup::FillStroke => value(&(&it.fill, &it.stroke, &it.object_style)),
            FollowGroup::Content => self.content_value(it),
            FollowGroup::Transform => {
                // The same outline in the same place is equal however its coordinates and the transform share the way there: a
                // frame drawn on a right page has other coordinates than one drawn on a left page and moved.
                let corner = it.path.bounds().map_or(Vec2::ZERO, |b| b.origin().to_vec2());
                let place = Affine::translate(-origin?) * it.xf * Affine::translate(corner);
                value(&(&it.shape, it.path.transformed(Affine::translate(-corner)), place))
            }
            FollowGroup::Corners => value(&it.corners),
            FollowGroup::TextFrame => value(&it.text_frame().map(|t| TextFrameOptions { primary: false, ..t.options.clone() })),
            FollowGroup::Lock => value(&it.locked),
            FollowGroup::Transparency => value(&(it.opacity, it.blend, it.isolate, it.knockout, of(|t| value(&(t.opacity, t.blend)))?)),
            FollowGroup::Effects => value(&(&it.effects, of(|t| value(&t.effects))?)),
        };
        v.as_ref().map(hash_of)
    }

    /// What is inside `it`, with what belongs to it: a placed file's options, a multi-state object's states, a layout.
    fn content_value(&self, it: &Item) -> Option<Value> {
        let mut plain = Plain { doc: self, stories: HashMap::new() };
        let inside = match &it.content {
            Content::Text(t) => {
                plain.stories.insert(t.story, 0);
                value(&("text", plain.story(self.story(t.story)?, 0)?))?
            }
            other => {
                let mut content = other.clone();
                plain.content(&mut content, 0)?;
                value(&content)?
            }
        };
        value(&(inside, it.graphic_type, &it.pdf_hidden_layers, it.pdf_layer_override, &it.media, &it.states, it.active_state, &it.flex))
    }

    /// The hash of `group` on `copy`; `None` when its values can't be compared with the parent item's: the place of a copy
    /// in a group, or on a spread where no page hides the parent item.
    pub fn copy_hash(&self, copy: &OverrideCopy, group: FollowGroup) -> Option<u64> {
        let top = copy.loc.path.len() == 1;
        let page = copy.page.filter(|_| top && group == FollowGroup::Transform);
        let origin = page.and_then(|page| self.parent_page_origin(copy.loc.spread, page, copy.parent));
        self.group_hash(self.item_at(&copy.loc)?, group, origin)
    }

    /// Where, in spread `r`, the top left corner of the parent page `parent` (its spread and its page there) shows on page
    /// `page`. When the page doesn't show that one, such as after it changed sides: where the other page of the same
    /// parent shows, or else the page's frontmost parent page.
    fn parent_page_origin(&self, r: SpreadRef, page: usize, parent: Option<(usize, usize)>) -> Option<Vec2> {
        let shown = self.shown_parent_pages_moved(r, page);
        let of = |test: &dyn Fn(usize, usize) -> bool| shown.iter().rfind(|(si, at, _)| test(*si, *at));
        let (si, at) = parent.unzip();
        let found = of(&|s, a| Some(s) == si && Some(a) == at).or_else(|| of(&|s, _| Some(s) == si)).or_else(|| shown.last());
        match found {
            Some((si, at, shift)) => Some(Vec2::new(self.parents.get(*si)?.pages.get(*at)?.x, 0.0) + *shift),
            None => Some(Vec2::new(self.spread(r)?.pages.get(page)?.x, 0.0)),
        }
    }

    /// How far from its place on the page `copy`'s parent item shows: the parent offsets of the page and of the parent
    /// pages in front of the item's.
    pub fn parent_offset_of(&self, copy: &OverrideCopy) -> Option<Vec2> {
        let page = copy.page?;
        let x = self.spread(copy.loc.spread)?.pages.get(page)?.x;
        Some(self.parent_page_origin(copy.loc.spread, page, copy.parent)? - Vec2::new(x, 0.0))
    }

    /// Whether `copy` has the outline and the place on its page that `was`, itself in `before`, had there, wherever the page
    /// shows its parent.
    pub fn stands_where(&self, copy: &OverrideCopy, before: &Document, was: &OverrideCopy) -> bool {
        let place = |d: &Document, copy: &OverrideCopy| {
            let x = d.spread(copy.loc.spread)?.pages.get(copy.page.filter(|_| copy.loc.path.len() == 1)?)?.x;
            d.group_hash(d.item_at(&copy.loc)?, FollowGroup::Transform, Some(Vec2::new(x, 0.0)))
        };
        place(self, copy).is_some_and(|h| place(before, was) == Some(h))
    }

    /// The hash of `group` on the parent item at `place` ([`Self::parent_item_places`]).
    pub fn parent_hash(&self, (si, k): (usize, usize), group: FollowGroup) -> Option<u64> {
        let sp = self.parents.get(si)?;
        let it = sp.items.get(k)?;
        self.group_hash(it, group, sp.page_of_parent_item(it).map(|(_, origin)| origin))
    }

    /// Whether `it` shows the document's primary story. That one runs through the pages' frames whatever the text in the
    /// parent pages' frames is, so none of its frames follows a parent item in its content.
    fn in_primary_story(&self, it: &Item) -> bool {
        self.settings.primary_story.is_some_and(|story| it.text_frame().is_some_and(|t| t.story == story))
    }

    /// Whether the thread of the text frame `copy` is a copy of its parent item's: each of its frames overrides another
    /// frame. A story that runs over the pages of a document passes the same parent frame again and again.
    fn copies_thread(&self, copy: &OverrideCopy, (si, k): (usize, usize)) -> bool {
        let frames = |it: &Item| self.story(it.text_frame()?.story).map(|st| st.frames.as_slice());
        let parent = self.parents.get(si).and_then(|sp| sp.items.get(k)).map(|it| &**it);
        let (Some(own), Some(parent)) = (self.item_at(&copy.loc).and_then(frames), parent.and_then(frames)) else { return true };
        let mut seen = HashSet::new();
        own.len() <= parent.len() && own.iter().all(|f| self.item(*f).and_then(|it| it.overrides).is_some_and(|of| seen.insert(of)))
    }

    /// Whether `copy` follows its parent item in `group`: it holds the values it last took.
    pub fn follows(&self, copy: &OverrideCopy, group: FollowGroup) -> bool {
        let Some(it) = self.item_at(&copy.loc) else { return false };
        let Some(f) = it.follows.as_ref() else { return false };
        let other_story = group == FollowGroup::Content && (it.text_frame().map(|t| t.story) != f.story || self.in_primary_story(it));
        !other_story && f.get(group).is_some_and(|was| self.copy_hash(copy, group) == Some(was))
    }

    /// Whether `copy` has the values of its parent item, the one at `place`, in `group`.
    pub fn same_as_parent(&self, copy: &OverrideCopy, place: (usize, usize), group: FollowGroup) -> bool {
        self.copy_hash(copy, group).is_some_and(|h| self.parent_hash(place, group) == Some(h))
    }

    /// Override `id`, when it is one and follows its parent item in `group`.
    pub fn following(&self, id: ItemId, group: FollowGroup) -> Option<OverrideCopy> {
        self.item(id)?.follows.as_ref()?;
        self.override_copy(id).filter(|copy| self.follows(copy, group))
    }

    /// Lets `copy` go on following in `group` from the values it has now: the program changed them, not the user.
    pub fn go_on_following(&mut self, copy: &OverrideCopy, group: FollowGroup) {
        let hash = self.copy_hash(copy, group);
        self.set_followed(copy, group, hash);
    }

    /// Makes the values of `group` `copy`'s own.
    pub fn stop_following_in(&mut self, copy: &OverrideCopy, group: FollowGroup) {
        self.set_followed(copy, group, None);
    }

    fn set_followed(&mut self, copy: &OverrideCopy, group: FollowGroup, hash: Option<u64>) {
        let Some(it) = self.item_mut_at(&copy.loc) else { return };
        let Some(f) = it.follows.as_mut() else { return };
        *f.slot(group) = hash;
        if f.content.is_none() {
            f.story = None;
        }
        if f.groups().is_empty() {
            it.follows = None;
        }
    }

    /// The stories the text frames of `it` show, and those of the frames anchored in their text.
    pub fn stories_in(&self, it: &Item) -> HashSet<StoryId> {
        let (mut seen, mut todo) = (HashSet::new(), Vec::new());
        it.walk(&mut |i| todo.extend(i.text_frame().map(|t| t.story)));
        while let Some(id) = todo.pop() {
            if seen.insert(id)
                && let Some(st) = self.story(id)
            {
                crate::anchored::items(st, 0, &mut |i| todo.extend(i.text_frame().map(|t| t.story)));
            }
        }
        seen
    }

    /// Makes `copy` follow its parent item in `groups` and in no other, from the values it has.
    pub fn follow(&mut self, copy: &OverrideCopy, groups: impl IntoIterator<Item = FollowGroup>) {
        let mut f = Follows::default();
        let primary = self.item_at(&copy.loc).is_some_and(|it| self.in_primary_story(it));
        for group in groups.into_iter().filter(|group| !(primary && *group == FollowGroup::Content)) {
            *f.slot(group) = self.copy_hash(copy, group);
        }
        let Some(it) = self.item_mut_at(&copy.loc) else { return };
        f.story = it.text_frame().map(|t| t.story).filter(|_| f.content.is_some());
        it.follows = (!f.groups().is_empty()).then(|| Box::new(f));
    }

    /// Makes the overrides that `which` picks follow their parent items in the groups where both have the same values.
    pub fn follow_where_equal(&mut self, which: impl Fn(&OverrideCopy) -> bool) {
        let parents = self.parent_item_places();
        for r in self.spread_refs().collect::<Vec<_>>() {
            for copy in self.override_copies(r).into_iter().filter(&which) {
                let Some(place) = parents.get(&copy.of) else { continue };
                let own_text = self.item_at(&copy.loc).is_some_and(|it| self.in_primary_story(it)) || !self.copies_thread(&copy, *place);
                let same = |g: &FollowGroup| !(own_text && *g == FollowGroup::Content) && self.same_as_parent(&copy, *place, *g);
                let groups: Vec<_> = FollowGroup::ALL.into_iter().filter(same).collect();
                self.follow(&copy, groups);
            }
        }
    }

    /// The overrides on `pages` of parent items that belong to none of the parents their page has: they stay, linked, but
    /// have nothing to follow.
    pub(crate) fn stop_following(&mut self, pages: &[usize]) {
        let parents = self.parent_item_places();
        for (si, pi) in pages.iter().filter_map(|abs| self.page_loc(*abs)).collect::<Vec<_>>() {
            let r = SpreadRef::Doc(si);
            let has: HashSet<usize> = self.shown_parent_pages(r, pi).into_iter().map(|(parent, _)| parent).collect();
            let gone = |copy: &OverrideCopy| copy.page == Some(pi) && !parents.get(&copy.of).is_some_and(|(parent, _)| has.contains(parent));
            for copy in self.override_copies(r).into_iter().filter(gone) {
                if let Some(it) = self.item_mut_at(&copy.loc) {
                    it.follows = None;
                }
            }
        }
    }

    /// From the parent item at `place` to its copy on page `page` of spread `r`: the offset, once the parent item shows
    /// there. When it shows on another page of the spread now, since it was moved to the other side of a facing parent,
    /// that is the page.
    pub fn override_place(&self, r: SpreadRef, page: usize, (si, k): (usize, usize)) -> Option<(usize, Vec2)> {
        let parent = self.parents.get(si)?;
        let it = parent.items.get(k)?;
        let (at, from) = parent.page_of_parent_item(it)?;
        let sp = self.spread(r)?;
        let shows = |page: usize| self.shown_parent_pages(r, page).contains(&(si, at));
        sp.pages.get(page)?;
        let hides = |page: usize| sp.pages.get(page).is_some_and(|pg| pg.overridden.contains(&it.id));
        let moved = || (0..sp.pages.len()).filter(|p| *p != page && !hides(*p) && shows(*p)).min_by_key(|p| p.abs_diff(page));
        let page = if shows(page) { page } else { moved().unwrap_or(page) };
        Some((page, self.parent_page_origin(r, page, Some((si, at)))? - from))
    }

    /// The ids of the parent items, also those in groups.
    pub fn all_parent_items(&self) -> HashSet<ItemId> {
        let mut out = HashSet::new();
        for it in self.parents.iter().flat_map(|sp| sp.items.iter()) {
            it.walk(&mut |i| {
                out.insert(i.id);
            });
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Shape;
    use crate::build::NewDocument;
    use designcraft_geom::{Rect, shapes};

    /// A document whose page 1 overrides a square of its parent, and the override.
    fn overridden() -> (Document, OverrideCopy) {
        let mut d = Document::new(&NewDocument { facing_pages: false, ..NewDocument::default() });
        let (of, id, layer) = (ItemId(d.alloc()), ItemId(d.alloc()), d.default_layer());
        let square = |id| Item::new(id, layer, Shape::Rectangle, shapes::rectangle(Rect::new(10.0, 10.0, 50.0, 50.0)));
        d.insert_item(SpreadRef::Parent(0), square(of), None).unwrap();
        let mut copy = square(id);
        copy.overrides = Some(of);
        d.insert_item(SpreadRef::Doc(0), copy, None).unwrap();
        Arc::make_mut(&mut d.spreads[0]).pages[0].overridden.push(of);
        let copy = d.override_copy(id).unwrap();
        d.follow(&copy, FollowGroup::ALL);
        (d, copy)
    }

    /// A stored hash that is no hash, or isn't of the values the copy has, never lets the parent item's values in.
    #[test]
    fn a_baseline_that_cannot_be_compared_counts_as_changed() {
        let (d, copy) = overridden();
        assert!(FollowGroup::ALL.into_iter().all(|g| d.follows(&copy, g)));
        let item = serde_json::to_value(d.item(copy.id).unwrap()).unwrap();
        for bad in [Value::from("abc"), Value::from(-1), Value::from(0.5), Value::Null, Value::from(7)] {
            let mut item = item.clone();
            item["follows"]["fillStroke"] = bad.clone();
            let mut d = d.clone();
            *d.item_mut(copy.id).unwrap() = serde_json::from_value(item).unwrap();
            assert!(!d.follows(&copy, FollowGroup::FillStroke), "{bad}");
            assert!(d.follows(&copy, FollowGroup::Transform), "the other groups go on: {bad}");
        }
    }

    /// An outline in coordinates of its own, with a transform that makes up for them, is where the other one is.
    #[test]
    fn the_place_is_compared_whatever_the_coordinates_of_the_path() {
        let (mut d, copy) = overridden();
        let place = d.parent_item_places()[&copy.of];
        for turn in [0.0, 0.5] {
            let it = d.item_mut(copy.id).unwrap();
            it.path.transform(Affine::translate((612.0, 30.0)));
            it.xf *= Affine::translate((-612.0, -30.0));
            assert!(d.follows(&copy, FollowGroup::Transform), "turned by {turn}");
            assert_eq!(d.same_as_parent(&copy, place, FollowGroup::Transform), turn == 0.0);
            // The same once more on a turned copy.
            let it = d.item_mut(copy.id).unwrap();
            it.xf *= Affine::rotate(0.5);
            assert!(!d.follows(&copy, FollowGroup::Transform));
            d.follow(&copy, FollowGroup::ALL);
        }
    }

    /// Moving the page in its spread takes the copy and its place along; moving the copy alone doesn't.
    #[test]
    fn the_place_is_compared_from_the_page() {
        let (mut d, copy) = overridden();
        let shift = |d: &mut Document, page: f64, item: f64| {
            let sp = Arc::make_mut(&mut d.spreads[0]);
            sp.pages[0].x += page;
            let it = Arc::make_mut(sp.items.get_mut(0).unwrap());
            it.xf = Affine::translate((item, 0.0)) * it.xf;
        };
        shift(&mut d, 611.999_7, 611.999_7);
        assert!(d.follows(&copy, FollowGroup::Transform));
        shift(&mut d, 0.0, 0.01);
        assert!(!d.follows(&copy, FollowGroup::Transform));
    }
}
