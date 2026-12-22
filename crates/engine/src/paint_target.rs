//! What a colour dropped at a point of a spread lands on: the object under the point and whether its
//! fill or its stroke takes the colour. The canvas's drop and `document.hit` both ask here.
//!
//! The search goes front to back through what the renderer paints. The objects anchored in a text
//! frame (in its footnotes and table cells too) come before the frame that holds them, and the
//! frame's own fill and stroke come last. Two kinds of object take no drop of their own: an object
//! pasted into a frame (with what is anchored in its text), where the frame takes it, and an object
//! shown from a parent page, which is not the spread's.

use std::collections::HashMap;
use std::sync::Arc;

use designcraft_compose::{Cache, ComposedStory, FrameText};
use designcraft_doc::{AnchoredSel, CellAddr, Document, Item, ItemId, SpreadRef, Story, StoryId};
use designcraft_geom::{Affine, Point};

/// How deep the renderer follows groups and anchored frames into each other.
const MAX_DEPTH: usize = 64;

/// How far from an object's outline, in screen pixels at 100 %, a drop still lands on its edge
/// (beside half the stroke's weight).
pub const EDGE_PX: f64 = 4.0;

/// Where and how a drop is tested.
#[derive(Clone, Copy, Debug)]
pub struct PaintProbe {
    pub spread: SpreadRef,
    /// In spread space.
    pub at: Point,
    /// The edge tolerance in spread points ([`EDGE_PX`] over the zoom).
    pub tol: f64,
    /// Only what prints is shown (Preview, Bleed and Slug modes).
    pub printing: bool,
}

/// The object a drop colours.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PaintTarget {
    /// The object: a spread item, a group's member, an object anchored in text or a member of one.
    pub id: ItemId,
    /// The anchored object `id` is, or is a member of.
    pub anchored: Option<AnchoredSel>,
    /// Whether its stroke takes the colour, else its fill.
    pub stroke: bool,
    /// The object's own space → spread space.
    pub to_spread: Affine,
}

/// What is under the point.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PaintHit {
    /// No object, or one that shows nothing there.
    Empty,
    /// The object in front is locked, or something that holds it is: it is refused, and the drop is
    /// not handed to what is behind it.
    Locked(ItemId),
    Target(PaintTarget),
}

/// What a drop at `probe` lands on.
pub fn paint_target(doc: &Document, cache: &Cache, probe: PaintProbe) -> PaintHit {
    let Some(sp) = doc.spread(probe.spread) else { return PaintHit::Empty };
    if ![probe.at.x, probe.at.y, probe.tol].iter().all(|v| v.is_finite()) {
        return PaintHit::Empty;
    }
    let mut items: Vec<&Arc<Item>> = sp.items.iter().collect();
    items.sort_by_key(|it| doc.layer_rank(it.layer));
    let mut walk = Walk { doc, cache, probe, text: doc.has_anchored_items(), within: Vec::new(), stories: HashMap::new() };
    // The first object from the front that shows under the point, locked or not: a drop on a locked
    // object is refused, never handed to the object behind it.
    for it in items.into_iter().rev() {
        let layer = doc.layer(it.layer);
        if layer.is_some_and(|l| !l.visible || probe.printing && !l.printable) {
            continue;
        }
        if let Some(hit) = walk.item(it, Affine::IDENTITY, false, None) {
            return hit;
        }
    }
    PaintHit::Empty
}

/// The text an anchored object is in: a story, or one of its table cells or footnotes.
#[derive(Clone, Copy)]
struct Place {
    story: StoryId,
    cell: Option<CellAddr>,
}

struct Walk<'a> {
    doc: &'a Document,
    cache: &'a Cache,
    probe: PaintProbe,
    /// Whether any text of the document holds objects.
    text: bool,
    /// The objects being searched, outermost first: a text frame anchored in its own text is not
    /// followed again, as the renderer doesn't.
    within: Vec<ItemId>,
    /// The stories composed for this search.
    stories: HashMap<StoryId, Arc<ComposedStory>>,
}

impl Walk<'_> {
    /// What the drop lands on in `it`, whose parent space maps to the spread through `parent`;
    /// `None` when it isn't under the point. `held`: something around it is locked. Only a
    /// top-level object's layer can hide it: the renderer paints a group's members and a text's
    /// objects whether or not their own layers show. Their own layers' locks do count.
    fn item(&mut self, it: &Item, parent: Affine, held: bool, anchored: Option<AnchoredSel>) -> Option<PaintHit> {
        let unseen = it.hidden || self.probe.printing && it.nonprinting;
        if unseen || self.within.len() >= MAX_DEPTH || self.within.contains(&it.id) {
            return None;
        }
        self.within.push(it.id);
        let hit = self.shown_item(it, parent, held, anchored);
        self.within.pop();
        hit
    }

    fn shown_item(&mut self, it: &Item, parent: Affine, held: bool, anchored: Option<AnchoredSel>) -> Option<PaintHit> {
        let doc = self.doc;
        let held = held || it.locked || doc.layer(it.layer).is_some_and(|l| l.locked);
        let to_spread = parent * it.xf;
        // A group is coloured through the member under the point, as its own fill and stroke never
        // show; a multi-state object through its active state.
        if it.is_group() {
            let members: Vec<&Arc<Item>> = it.shown_children().collect();
            return members.into_iter().rev().find_map(|c| self.item(c, to_spread, held, anchored));
        }
        // Text on a path draws no objects.
        if self.text
            && let Some(tf) = it.text_frame()
            && tf.options.path.is_none()
            && let Some(hit) = self.frame_text(it, tf.story, to_spread * doc.text_local(it), held)
        {
            return Some(hit);
        }
        if !hits(doc, &self.probe, it, to_spread) {
            return None;
        }
        if held {
            return Some(PaintHit::Locked(it.id));
        }
        Some(PaintHit::Target(PaintTarget { id: it.id, anchored, stroke: on_edge(doc, &self.probe, it, to_spread), to_spread }))
    }

    /// The objects in the text of `frame`, whose text space maps to the spread through `xf`: those
    /// composition placed, so not one in overset text.
    fn frame_text(&mut self, frame: &Item, story: StoryId, xf: Affine, held: bool) -> Option<PaintHit> {
        let doc = self.doc;
        if xf.determinant().abs() < 1e-12 || !holds_objects(doc.story(story)?, 0) {
            return None;
        }
        let cache = self.cache;
        let cs = self.stories.entry(story).or_insert_with(|| cache.get(doc, story, None)).clone();
        self.objects_in(cs.frame(frame.id)?, xf, Place { story, cell: None }, held, true)
    }

    /// The objects in `ft` front to back: its footnotes', its own, its tables'. `tables`: whether
    /// the point is in the part of `ft` where its tables show (a cell cuts off a table nested in it).
    fn objects_in(&mut self, ft: &FrameText, xf: Affine, place: Place, held: bool, tables: bool) -> Option<PaintHit> {
        for n in ft.notes.iter().rev() {
            let Some(nft) = n.text.frames.first() else { continue };
            let at = Place { cell: Some(CellAddr::footnote(n.id)), ..place };
            if let Some(hit) = self.objects_in(nft, xf * Affine::translate(n.origin.to_vec2()), at, held, true) {
                return Some(hit);
            }
        }
        for o in ft.objects.iter().rev() {
            let it = &o.object.item;
            // The empty stand-in for a mark without its object.
            if it.id == ItemId(0) || o.size.0 <= 0.0 && o.size.1 <= 0.0 {
                continue;
            }
            let sel = AnchoredSel { story: place.story, index: o.index, cell: place.cell };
            // An address reaches the story, its footnotes and its tables, but not a footnote in a
            // cell or a table in a footnote; the id alone names an object there.
            let sel = sel.object(self.doc).is_some_and(|x| x.item.id == it.id).then_some(sel);
            if let Some(hit) = self.item(it, xf * Affine::translate(o.origin.to_vec2()), held, sel) {
                return Some(hit);
            }
        }
        if !tables || ft.tables.is_empty() {
            return None;
        }
        let p = xf.inverse() * self.probe.at;
        // A repeated header or footer cell shows the same objects as the row it repeats: a drop there
        // colours them everywhere they show. A graphic cell shows no text.
        for t in ft.tables.iter().rev() {
            for c in t.cells.iter().rev().filter(|c| c.graphic.is_none()) {
                let inside = c.rect.contains(p);
                if c.clip_contents && !inside {
                    continue;
                }
                let Some(cft) = c.text.frames.first() else { continue };
                let at = Place { cell: Some(CellAddr { table: t.table, row: c.row, col: c.col }), ..place };
                if let Some(hit) = self.objects_in(cft, xf * c.text_xf(), at, held, inside) {
                    return Some(hit);
                }
            }
        }
        None
    }
}

/// Whether `st`'s text, footnotes or table cells hold an object, so that a story without one isn't
/// composed for the search.
fn holds_objects(st: &Story, depth: usize) -> bool {
    !st.objects.is_empty()
        || depth < MAX_DEPTH
            && (st.notes.iter().any(|n| holds_objects(&n.text, depth + 1))
                || st.tables.values().any(|t| t.cells.iter().any(|c| holds_objects(&c.text, depth + 1))))
}

/// Whether the drop is on `it`, whose own space maps to the spread through `to_spread`: on its painted area (the inside
/// of a closed path, or of any path whose fill shows), on its visible stroke, or within the edge tolerance of the stroke
/// or of the outline. Unlike a click, a drop is refused where nothing is painted, even within the stroke's reach.
fn hits(doc: &Document, probe: &PaintProbe, it: &Item, to_spread: Affine) -> bool {
    use designcraft_geom::hit::{distance_to_outline, fill_contains};
    let (p, tol) = (probe.at, probe.tol);
    // Most objects are nowhere near the pointer: leave them before expanding any outline, by the box the renderer culls
    // with (the path's box grown by the stroke's reach).
    let [a, b, c, d, ..] = to_spread.as_coeffs();
    let stretch = (a * a + b * b + c * c + d * d).sqrt();
    // A miter join's tip reaches half the weight times the miter limit past a corner, and an inside or outside stroke on
    // a closed path is painted from a band twice as wide.
    let st = &it.stroke;
    let band = if it.path.is_closed() && matches!(st.align, designcraft_doc::StrokeAlign::Inside | designcraft_doc::StrokeAlign::Outside) {
        2.0
    } else {
        1.0
    };
    let miter = if st.join == designcraft_doc::Join::Miter { st.weight.max(0.0) * st.miter_limit.max(1.0) / 2.0 * band } else { 0.0 };
    let reach = st.extent().max(miter) * stretch + tol;
    let bounds = to_spread.transform_rect_bbox(it.inner_bounds()).inflate(reach, reach);
    if p.x < bounds.x0 || p.x > bounds.x1 || p.y < bounds.y0 || p.y > bounds.y1 {
        return false;
    }
    let path = designcraft_render::stroked_path(it);
    let q = to_spread.inverse() * p;
    let area = it.path.is_closed() || !it.fill.is_none() && fill_painted(doc, it);
    area && fill_contains(&closed_subpaths(&path), designcraft_geom::FillRule::NonZero, q)
        || on_stroke(doc, it, &path, to_spread, p, tol)
        || distance_to_outline(&(to_spread * path), p) <= tol
}

/// `path` with every open subpath closed, as the renderer fills it: the winding rule adds a closing segment only for an
/// explicit close.
fn closed_subpaths(path: &designcraft_geom::BezPath) -> designcraft_geom::BezPath {
    use designcraft_geom::PathEl;
    let mut out = designcraft_geom::BezPath::new();
    let mut open = false;
    for el in path.elements() {
        match el {
            PathEl::MoveTo(_) => {
                if open {
                    out.close_path();
                }
                open = false;
            }
            PathEl::ClosePath => open = false,
            _ => open = true,
        }
        out.push(*el);
    }
    if open {
        out.close_path();
    }
    out
}

/// Whether the renderer paints `it`'s fill: its swatch resolves to a colour or a gradient.
fn fill_painted(doc: &Document, it: &Item) -> bool {
    doc.resolve_color(&it.fill.swatch, it.fill.tint).is_some()
        || designcraft_color::swatch::resolve_gradient(&doc.swatches, &it.fill.swatch).is_some()
}

/// Whether `p` (spread space) is on `it`'s visible stroke, or within `tol` of its edge: the bands the renderer paints,
/// with the stroke's type, caps, joins, dash pattern, gap colour and alignment, its corners and its arrowheads. `path`
/// is the path the renderer strokes, in the item's own space.
fn on_stroke(doc: &Document, it: &Item, path: &designcraft_geom::BezPath, to_spread: Affine, p: Point, tol: f64) -> bool {
    use designcraft_geom::hit::{distance_to_outline, fill_contains};
    let bands = designcraft_render::stroke_bands(doc, it);
    if bands.is_empty() {
        return false;
    }
    let q = to_spread.inverse() * p;
    let inside = fill_contains(path, designcraft_geom::FillRule::NonZero, q);
    bands.iter().any(|band| {
        band.side.is_none_or(|side| side == inside)
            && (fill_contains(&band.region, designcraft_geom::FillRule::NonZero, q)
                || distance_to_outline(&(to_spread * band.region.clone()), p) <= tol)
    })
}

/// Whether the drop is on `it`'s edge: on its visible stroke, or within the edge tolerance of it or
/// of its outline, as the screen shows it. An open path has only its stroke to colour.
fn on_edge(doc: &Document, probe: &PaintProbe, it: &Item, to_spread: Affine) -> bool {
    if !it.path.is_closed() {
        return true;
    }
    let path = designcraft_render::stroked_path(it);
    on_stroke(doc, it, &path, to_spread, probe.at, probe.tol)
        || designcraft_geom::hit::distance_to_outline(&(to_spread * path), probe.at) <= probe.tol
}
