//! Where a graphic in text shows: one anchored in a story, its table cells or its footnotes, at
//! any depth, or the picture of a graphic cell. The document says what a story holds;
//! composition says which frame lays it out, and a frame that is itself anchored shows where its
//! own host does.

use std::collections::{HashMap, HashSet, VecDeque};

use designcraft_compose::{Cache, FrameText};
use designcraft_doc::{AssetId, CellAddr, Content, Document, Graphic, Item, ItemId, Story, StoryId, TABLE_LOOKUP_DEPTH};
use designcraft_geom::Affine;

/// Anchoring can't loop; the limit only bounds a damaged document.
const MAX_HOSTS: usize = 64;

/// Something a story's text holds.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum Held {
    /// An anchored object, or an item inside one.
    Item(ItemId),
    /// The picture of a graphic cell: table, row and column.
    Picture(u64, usize, usize),
}

/// A graphic a story's text holds.
pub(super) struct HeldGraphic<'a> {
    pub held: Held,
    /// `None` for the picture of a graphic cell, which is no item.
    pub item: Option<&'a Item>,
    pub graphic: &'a Graphic,
}

/// The graphics showing `aid` in the text of `st`, its cells and its footnotes. Endnotes are not
/// looked at: their text is a story of its own in the document.
pub(super) fn graphics_of(st: &Story, aid: AssetId) -> Vec<HeldGraphic<'_>> {
    let mut out = Vec::new();
    let mut texts = VecDeque::from([(st, 0)]);
    while let Some((st, depth)) = texts.pop_front() {
        for o in &st.objects {
            preorder(&o.item, Affine::IDENTITY, |it, _| {
                if let Content::Graphic(graphic) = &it.content
                    && graphic.asset == aid
                {
                    out.push(HeldGraphic { held: Held::Item(it.id), item: Some(it), graphic });
                }
            });
        }
        for (table, t) in &st.tables {
            let columns = t.ncols().max(1);
            for (i, c) in t.cells.iter().enumerate() {
                if let Some(graphic) = c.graphic.as_ref().filter(|g| g.asset == aid) {
                    out.push(HeldGraphic { held: Held::Picture(*table, i / columns, i % columns), item: None, graphic });
                }
            }
        }
        if depth < TABLE_LOOKUP_DEPTH {
            let cells = st.tables.values().flat_map(|t| &t.cells).map(|c| &c.text);
            let more = cells.chain(st.notes.iter().map(|n| &n.text)).filter(|t| !t.objects.is_empty() || !t.tables.is_empty());
            texts.extend(more.map(|t| (t, depth + 1)));
        }
    }
    out
}

/// Pre-order over `root` and its descendants with an explicit stack (a deep group tree must not
/// exhaust the call stack); `visit` gets each item and its parent's transform.
pub(super) fn preorder<'a>(root: &'a Item, xf: Affine, mut visit: impl FnMut(&'a Item, Affine)) {
    visit(root, xf);
    let mut stack = vec![(root.children().iter(), xf * root.xf)];
    while let Some((kids, xf)) = stack.last_mut() {
        let Some(it) = kids.next() else {
            stack.pop();
            continue;
        };
        let xf = *xf;
        visit(it, xf);
        stack.push((it.children().iter(), xf * it.xf));
    }
}

/// The frame that lays out each of `wanted` in the text of `story`, and the map from that thing's
/// parent space into the frame's text. What is overset is left out.
pub(super) fn laid_out(d: &Document, cache: &Cache, story: StoryId, wanted: &HashSet<Held>) -> HashMap<Held, (ItemId, Affine)> {
    let cs = cache.get(d, story, None);
    let mut found: HashMap<Held, (ItemId, Affine, bool)> = HashMap::new();
    for ft in &cs.frames {
        walk(ft, Affine::IDENTITY, false, 0, &mut |held, xf, repeated| {
            // A repeated header or footer row shows copies: the row itself says where it is.
            if wanted.contains(&held) && found.get(&held).is_none_or(|(.., copy)| *copy && !repeated) {
                found.insert(held, (ft.frame, xf, repeated));
            }
        });
    }
    found.into_iter().map(|(held, (frame, xf, _))| (held, (frame, xf))).collect()
}

/// What `ft` lays out, with the map from its parent space into the outermost frame's text (`xf`
/// maps `ft`'s there) and whether it is in a repeated row.
fn walk(ft: &FrameText, xf: Affine, repeated: bool, depth: usize, visit: &mut dyn FnMut(Held, Affine, bool)) {
    for o in &ft.objects {
        preorder(&o.object.item, xf * Affine::translate(o.origin.to_vec2()), |it, xf| visit(Held::Item(it.id), xf, repeated));
    }
    if depth >= TABLE_LOOKUP_DEPTH {
        return;
    }
    for n in &ft.notes {
        if let Some(inner) = n.text.frames.first() {
            walk(inner, xf * Affine::translate(n.origin.to_vec2()), repeated, depth + 1, visit);
        }
    }
    for (table, c) in ft.tables.iter().flat_map(|t| t.cells.iter().map(|c| (t.table, c))) {
        let repeated = repeated || c.repeated;
        if c.graphic.is_some() {
            // The picture hides its cell's text.
            visit(Held::Picture(table, c.row, c.col), xf * Affine::translate((c.clip.x0, c.clip.y0)), repeated);
        } else if let Some(inner) = c.text.frames.first() {
            walk(inner, xf * c.text_xf(), repeated, depth + 1, visit);
        }
    }
}

/// The frame laying out item `id`, which is anchored in text or inside an object that is, and
/// the map from the item's parent space into that frame's text; `None` for an item no story
/// holds, and when it is overset.
pub(super) fn host_of(d: &Document, cache: &Cache, id: ItemId) -> Option<(ItemId, Affine)> {
    let held = Held::Item(id);
    owners(d, id).find_map(|story| laid_out(d, cache, story, &HashSet::from([held])).remove(&held))
}

/// The stories holding item `id` in their text: more than one for a copy that kept its id.
pub(super) fn owners(d: &Document, id: ItemId) -> impl Iterator<Item = StoryId> {
    let owners: Vec<StoryId> = d.anchored_items().into_iter().filter(|(_, it)| it.id == id).map(|(owner, _)| owner).collect();
    owners.into_iter()
}

/// The frame on a spread that shows `frame`, itself or through any number of anchored hosts, and
/// the map from the parent space of `frame` to the spread. `None` when a host is overset.
pub(super) fn on_spread(d: &Document, cache: &Cache, frame: ItemId) -> Option<(ItemId, Affine)> {
    let (mut id, mut xf) = (frame, Affine::IDENTITY);
    for _ in 0..MAX_HOSTS {
        if let Some(loc) = d.find(id) {
            return Some((id, d.parent_xf(&loc) * xf));
        }
        let (host, local) = host_of(d, cache, id)?;
        let frame = d.item(host).or_else(|| d.anchored_item(host))?;
        xf = d.text_xf(frame) * local * xf;
        id = host;
    }
    None
}

/// The last frame of `story` that shows on a spread, which its overset text would follow; for a
/// story whose frames are themselves in overset text, one of the story that holds them.
pub(super) fn story_frame(d: &Document, cache: &Cache, story: StoryId) -> Option<ItemId> {
    let mut sid = story;
    for _ in 0..MAX_HOSTS {
        let frames = &d.story(sid)?.frames;
        if let Some((frame, _)) = frames.iter().rev().find_map(|f| on_spread(d, cache, *f)) {
            return Some(frame);
        }
        sid = owners(d, *frames.last()?).next()?;
    }
    None
}
