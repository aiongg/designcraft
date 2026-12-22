//! The parent page overlay of the Page tool: the parent page's size drawn where the page shows its parent's items, and
//! the drag of its edge that moves them on that page.

use designcraft_doc::{Document, SpreadRef};
use designcraft_geom::{Point, Rect, format_measure};
use serde_json::json;

use crate::{Action, Overlay, PointerEvent, ToolContext};

/// How near an edge of the overlay, in screen pixels, a press takes hold of it.
const GRAB_PX: f64 = 6.0;

/// The farthest the overlay is dragged along either axis, in points: as far as `layout.parentOffset` takes it.
const MAX_OFFSET: f64 = 100_000.0;

/// The overlay of page `page` of spread `sr`, in spread coordinates: the parent page's size from the page's top left
/// corner, moved by the page's parent offset. `None` with the overlay off, without a parent, and on a parent page.
pub fn overlay_rect(doc: &Document, sr: SpreadRef, page: usize) -> Option<Rect> {
    let SpreadRef::Doc(si) = sr else { return None };
    let pg = doc.spreads.get(si)?.pages.get(page).filter(|pg| pg.show_parent_overlay)?;
    let (ppi, ppg) = doc.parent_page_for(doc.first_page_of_spread(si) + page)?;
    let parent = doc.parents.get(ppi)?.pages.get(ppg)?;
    Some(Rect::from_origin_size((pg.x, 0.0), (parent.width, parent.height)) + pg.parent_shift())
}

/// The overlay being dragged.
#[derive(Clone, Copy, Debug)]
pub(crate) struct OverlayDrag {
    spread: SpreadRef,
    /// The page, from 1.
    number: usize,
    start: Point,
    cur: Point,
    /// The page's offset when the drag began.
    from: (f64, f64),
}

impl OverlayDrag {
    /// The selected page whose overlay has an edge under `p`, as a drag from there.
    pub(crate) fn at(cx: &ToolContext, p: Point) -> Option<OverlayDrag> {
        let (spread, page) = cx.layout.selected_page(cx.doc, cx.selection)?;
        let SpreadRef::Doc(si) = spread else { return None };
        let r = cx.layout.slot(spread)?.xf.transform_rect_bbox(overlay_rect(cx.doc, spread, page)?);
        let near = cx.tol(GRAB_PX);
        // Near the outline: inside the overlay grown by the distance, but not inside it shrunk by as much.
        let (outer, inner) = (r.inflate(near, near), r.inflate(-near, -near));
        let within_inner = p.x > inner.x0 && p.x < inner.x1 && p.y > inner.y0 && p.y < inner.y1;
        if !outer.contains(p) || within_inner {
            return None;
        }
        let shift = cx.doc.spread(spread)?.pages.get(page)?.parent_shift();
        Some(OverlayDrag { spread, number: cx.doc.first_page_of_spread(si) + page + 1, start: p, cur: p, from: (shift.x, shift.y) })
    }

    /// The page's offset with the pointer where it is; Shift keeps the drag to its longer axis.
    fn offset(&self, cx: &ToolContext, shift: bool) -> (f64, f64) {
        let d = cx.layout.delta_to_spread(self.spread, self.cur - self.start);
        let (dx, dy) = match shift {
            true if d.x.abs() >= d.y.abs() => (d.x, 0.0),
            true => (0.0, d.y),
            false => (d.x, d.y),
        };
        ((self.from.0 + dx).clamp(-MAX_OFFSET, MAX_OFFSET), (self.from.1 + dy).clamp(-MAX_OFFSET, MAX_OFFSET))
    }

    pub(crate) fn drag(&mut self, cx: &ToolContext, ev: &PointerEvent) -> Vec<Action> {
        self.cur = ev.pos;
        let (x, y) = self.offset(cx, ev.mods.shift);
        vec![Action::Preview("layout.parentOffset".into(), json!({"pages": [self.number], "x": x, "y": y}))]
    }

    /// Letting go keeps the last place shown; a press that never moved changes nothing.
    pub(crate) fn release(self) -> Vec<Action> {
        vec![if self.cur == self.start { Action::Cancel } else { Action::Commit }]
    }

    /// The offset beside the pointer.
    pub(crate) fn readout(&self, cx: &ToolContext) -> Option<Overlay> {
        let shift = cx.doc.page(self.number - 1)?.parent_shift();
        let (x, y) = (format_measure(shift.x, cx.doc.settings.horizontal_units), format_measure(shift.y, cx.doc.settings.vertical_units));
        Some(Overlay::Measure { p: self.cur, text: format!("X: {x}\nY: {y}") })
    }
}
