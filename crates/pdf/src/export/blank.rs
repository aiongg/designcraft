//! Which pages print nothing, for `printBlankPages: false`.
//!
//! What is drawn is exact: the items are the writer's own list ([`spread_items`]), culled as it
//! culls them ([`reaches`]), and text is read from the composed frame. Where it is drawn is an outer
//! bound: every mark counts with a box that holds it. So a page called blank has nothing on it, and
//! a mark that ends just short of a page may keep that page.

use super::text_marks::frame_marks;
use super::walk::{anchored_objects, common_box, hidden_by_cells, reaches, spread_items};
use super::*;
use designcraft_compose::ComposedStory;
use designcraft_doc::StoryId;

/// Finds the pages of a document that print nothing.
pub struct BlankCheck<'a> {
    doc: &'a Document,
    cache: &'a Cache,
    /// Each story as composed for the page it shows on, asked of the cache once.
    composed: HashMap<(StoryId, Option<usize>), Arc<ComposedStory>>,
}

impl<'a> BlankCheck<'a> {
    pub fn new(doc: &'a Document, cache: &'a Cache) -> Self {
        Self { doc, cache, composed: HashMap::new() }
    }

    /// Whether the writer, drawing spread `spread` inside `clip`, puts nothing in `counted` (both in
    /// spread space). `clip` is the area the writer clips the page to, bleed and slug included, or
    /// one that holds it; `counted` the areas whose content makes a page worth printing: the page,
    /// without its bleed.
    pub fn is_blank(&mut self, spread: usize, clip: Rect, counted: &[Rect]) -> bool {
        let shown = within(counted, clip);
        !spread_items(self.doc, spread)
            .into_iter()
            .any(|(xf, it, page)| self.paints(it, xf, page, clip, &shown, 0) || soft_effects_reach(it, xf, &shown))
    }

    fn composed(&mut self, story: StoryId, page: Option<usize>) -> Arc<ComposedStory> {
        let (doc, cache) = (self.doc, self.cache);
        self.composed.entry((story, page)).or_insert_with(|| cache.get(doc, story, page)).clone()
    }

    /// Whether `it` under `parent`, or an item in it, paints in `shown`: what the clips around it
    /// leave of the counted areas. Follows `Exporter::item`.
    fn paints(&mut self, it: &Item, parent: Affine, page: Option<usize>, clip: Rect, shown: &[Rect], depth: usize) -> bool {
        if shown.is_empty() || depth >= 64 || !item_exported(it) || !reaches(it, parent, clip) {
            return false;
        }
        let xf = parent * it.xf;
        if !it.has_nested_items() && !it.children().is_empty() {
            return drawn_children(it).any(|child| self.paints(child, xf, page, clip, shown, depth + 1));
        }
        let bp = if it.corners.is_none() { it.path.to_bezpath() } else { corners::apply(&it.path, &it.corners) };
        let frame = bp.bounding_box();
        let on = |local: Rect| meets(xf.transform_rect_bbox(local), shown);
        // A form field's widget fills its frame.
        if (!it.fill.is_none() || it.form_field.is_some()) && on(frame) {
            return true;
        }
        if !it.stroke.is_none() {
            let pad = stroke_pad(self.doc, it);
            if on(frame.inflate(pad, pad)) {
                return true;
            }
        }
        let soft = soft_reach(it, xf);
        if soft > 0.0 && meets(xf.transform_rect_bbox(frame).inflate(soft, soft), shown) {
            return true;
        }
        match &it.content {
            Content::Text(t) => self.text_paints(it, t, xf, page, clip, shown, &bp, depth),
            // Clipped to its frame, whose outline a placeholder draws.
            Content::Graphic(g) => on(if self.doc.is_placeholder(g) { frame.inflate(1.0, 1.0) } else { frame }),
            // Items pasted into a frame show only inside it.
            Content::Group { .. } => {
                let inside = within(shown, xf.transform_rect_bbox(frame));
                drawn_children(it).any(|child| self.paints(child, xf, page, clip, &inside, depth + 1))
            }
            Content::Unassigned => false,
        }
    }

    /// [`Self::paints`] for the text of frame `it` and the objects anchored in it.
    #[allow(clippy::too_many_arguments)]
    fn text_paints(
        &mut self,
        it: &Item,
        text: &designcraft_doc::TextFrame,
        xf: Affine,
        page: Option<usize>,
        clip: Rect,
        shown: &[Rect],
        bp: &BezPath,
        depth: usize,
    ) -> bool {
        let cs = self.composed(text.story, page);
        // The writer draws no text without a composed frame either.
        let Some(ft) = cs.frame(it.id) else { return false };
        let text_xf = xf * self.doc.text_local(it);
        let marked = match &text.options.path {
            Some(path) => designcraft_compose::path_glyphs(&cs, ft, bp, path).into_iter().any(|(style, glyphs)| {
                let inked = cs.styles.get(style as usize).is_none_or(|st| inks(&st.fill));
                inked && meets(xf.transform_rect_bbox(glyphs.bounding_box()), shown)
            }),
            None => frame_marks(self.doc, &cs, ft, text_xf, shown, shown),
        };
        marked
            || anchored_objects(ft, text_xf).into_iter().filter(|(_, _, _, clips)| !hidden_by_cells(clips)).any(|(object, at, _, clips)| {
                let inside = common_box(&clips).map_or_else(|| shown.to_vec(), |cells| within(shown, cells));
                self.paints(object, at, page, clip, &inside, depth + 1)
            })
    }
}

/// Whether painting with this swatch leaves anything: every swatch does but [None].
pub(super) fn inks(swatch: &str) -> bool {
    swatch != designcraft_color::swatch::NONE
}

/// Whether `r` shares more than an edge with one of `areas`. A line, which has no area, can.
pub(super) fn meets(r: Rect, areas: &[Rect]) -> bool {
    areas.iter().any(|a| r.x0 < a.x1 && a.x0 < r.x1 && r.y0 < a.y1 && a.y0 < r.y1)
}

/// The parts of `areas` inside `clip`.
pub(super) fn within(areas: &[Rect], clip: Rect) -> Vec<Rect> {
    areas.iter().map(|a| a.intersect(clip)).filter(|a| a.width() > 0.0 && a.height() > 0.0).collect()
}

/// How far a stroke of `weight` along a path can lie outside the path's box, whatever its joins,
/// caps and type: a miter reaches the miter limit times half the width, and stripes and gap colours
/// are drawn with a limit of 4.
pub(super) fn line_pad(weight: f64, miter_limit: f64) -> f64 {
    weight.abs() / 2.0 * miter_limit.max(4.0)
}

/// How far `it`'s stroke can lie outside its path's box, in the item's own space.
fn stroke_pad(doc: &Document, it: &Item) -> f64 {
    let st = &it.stroke;
    let closed = it.path.is_closed();
    let banded = !matches!(doc.stroke_kind(&st.kind), StrokeType::Solid | StrokeType::Dashed { .. } | StrokeType::Dotted);
    match st.align {
        // Clipped to the path. The banded types are drawn along it, whatever the alignment.
        StrokeAlign::Inside if closed && !banded => 0.0,
        // Drawn at twice its weight, with the inner half clipped away.
        StrokeAlign::Outside if closed && !banded => line_pad(2.0 * st.weight, st.miter_limit),
        // An arrowhead's own outline may be stroked too.
        _ => line_pad(st.weight, st.miter_limit) + if closed { 0.0 } else { 2.0 * st.extent() },
    }
}

/// How far the shadows and glows of `it` itself, not of the items in it, reach past its outline.
/// File › Print and Export PDF draw them as soft images; a booklet draws the plain shadow.
fn soft_reach(it: &Item, xf: Affine) -> f64 {
    let [a, b, c, d, ..] = xf.as_coeffs();
    // A shadow's spread grows with the object.
    let scale = a.hypot(b).max(c.hypot(d)).max(1.0);
    let one = |e: &designcraft_doc::Effects| {
        let (shadow, glow) = (&e.drop_shadow, &e.outer_glow);
        let shadow = if shadow.on { shadow.distance.abs() + 2.0 * scale * shadow.size.abs() + 1.0 } else { 0.0 };
        shadow.max(if glow.on { 2.0 * scale * glow.size.abs() + 1.0 } else { 0.0 })
    };
    let levels = [&it.levels.fill, &it.levels.stroke, &it.levels.text].map(|level| one(&level.effects)).into_iter().fold(0.0, f64::max);
    let graphic = it.graphic().map_or(0.0, |g| one(&g.transparency.effects));
    let all = one(&it.effects) + levels.max(graphic);
    if all > 0.0 && !it.stroke.is_none() { all + line_pad(2.0 * it.stroke.weight * scale, it.stroke.miter_limit) } else { all }
}

/// Whether a shadow or glow of the top-level item `it` or of an object in it may fall on `shown`.
/// File › Print draws the whole item with its soft effects as one image, which the writer then
/// places by the image's own box, so the item's box says nothing about where it is culled.
fn soft_effects_reach(it: &Item, parent: Affine, shown: &[Rect]) -> bool {
    /// The farthest the effects in `it` reach, each object's added to those of the objects in it.
    fn reach(it: &Item, parent: Affine, depth: usize) -> f64 {
        if depth >= 64 || !item_exported(it) {
            return 0.0;
        }
        let xf = parent * it.xf;
        soft_reach(it, xf) + drawn_children(it).map(|child| reach(child, xf, depth + 1)).fold(0.0, f64::max)
    }
    let soft = reach(it, parent, 0);
    soft > 0.0 && meets(parent.transform_rect_bbox(it.bounds()).inflate(soft, soft), shown)
}
