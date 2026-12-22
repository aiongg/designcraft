//! How far an object paints: the spread-space box of its fill, stroke, content and text. What the effects make of an
//! object is measured and drawn within that box, so whatever lies outside it is cut from them.

use designcraft_compose::ShownOn;
use designcraft_doc::Item;
use designcraft_geom::{Affine, BezPath, Rect, Shape};

use super::{drawn_as_group, levels_outset, max_scale, outset_scaled, text_margin};
use crate::draw::skipped;
use crate::stroke::{stroke_reach, stroked_path};
use crate::{Frame, Renderer};

impl Renderer {
    /// The spread-space box of all that `it` paints without the effects of its object level: [`Renderer::body_reach`]
    /// and the shadows, glows and outer bevels of its other levels.
    pub(crate) fn painted_reach(&mut self, f: &Frame, it: &Item, bp: &BezPath, xf: Affine, page: ShownOn) -> Rect {
        let pad = levels_outset(it, max_scale(xf).unwrap_or(1.0));
        self.body_reach(f, it, bp, xf, page).inflate(pad, pad)
    }

    /// The spread-space box of the shape of `it`, its stroke with the tips of its corners, its caps and its arrowheads,
    /// and its text wherever that lies.
    fn body_reach(&mut self, f: &Frame, it: &Item, bp: &BezPath, xf: Affine, page: ShownOn) -> Rect {
        // The stroke is drawn through `xf`, which stretches it.
        let sw = if it.stroke.is_none() { 0.0 } else { it.stroke.extent() * max_scale(xf).unwrap_or(1.0) };
        let shape = xf.transform_rect_bbox(bp.bounding_box()).inflate(sw, sw);
        let stroke = stroke_reach(f.doc, it, bp).map(|r| xf.transform_rect_bbox(r));
        let text = self.text_reach(f, it, bp, xf, page);
        [stroke, text].into_iter().flatten().fold(shape, |all, r| all.union(r)).inflate(1.0, 1.0)
    }

    /// Spread-space box of what a group's objects paint (`xf`: the group's spread transform): each shown object's
    /// [`Renderer::body_reach`] through its own transform, with the margin its text has. Walks iteratively, as
    /// [`Item::feather_bounds`] does.
    pub(crate) fn group_reach(&mut self, f: &Frame, it: &Item, xf: Affine, page: ShownOn) -> Rect {
        let mut stack: Vec<_> = it.shown_children().map(|c| (c.as_ref(), xf * c.xf)).collect();
        let mut bounds: Option<Rect> = None;
        while let Some((c, cxf)) = stack.pop() {
            if c.hidden {
                continue;
            }
            if c.is_group() {
                stack.extend(c.shown_children().map(|g| (g.as_ref(), cxf * g.xf)));
                continue;
            }
            let b = self.body_reach(f, c, &stroked_path(c), cxf, page);
            let margin = text_margin(c, b);
            let b = b.inflate(margin, margin);
            bounds = Some(bounds.map_or(b, |have| have.union(b)));
        }
        bounds.unwrap_or(Rect::ZERO)
    }

    /// The spread-space box of everything [`Renderer::draw_item`] paints for `it`, its effects included, or None when
    /// it draws nothing.
    pub(crate) fn item_reach(&mut self, f: &Frame, it: &Item, parent: Affine, page: ShownOn) -> Option<Rect> {
        // Nested as deep as draw_item draws, and not inside itself.
        if skipped(f, it) || self.drawing_items.len() >= 64 || self.drawing_items.contains(&it.id) {
            return None;
        }
        self.drawing_items.push(it.id);
        let xf = parent * it.xf;
        let painted = if drawn_as_group(it) { self.group_reach(f, it, xf, page) } else { self.painted_reach(f, it, &stroked_path(it), xf, page) };
        self.drawing_items.pop();
        let out = outset_scaled(it, max_scale(xf).unwrap_or(1.0));
        Some(painted.inflate(out, out))
    }
}
