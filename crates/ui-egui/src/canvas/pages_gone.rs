//! Where a view goes when a change of the document (a command, Undo or Redo) takes pages away and leaves it on empty
//! pasteboard.

use std::collections::HashSet;

use designcraft_doc::PageId;

use super::view::centred_origin;
use super::{CanvasLayout, DRect, Document, Point, Rect, SpreadSlot, View};

/// A spread as a view shows it: its pages, and their bounds on the canvas.
pub(super) struct Place {
    pages: Vec<PageId>,
    bounds: DRect,
}

/// The spreads of `doc` as `layout` lays them out.
pub(super) fn places(doc: &Document, layout: &CanvasLayout) -> Vec<Place> {
    let place = |slot: &SpreadSlot| {
        let pages = doc.spread(slot.spread)?.pages.iter().map(|page| page.id).collect();
        Some(Place { pages, bounds: slot.bounds })
    };
    layout.slots.iter().filter_map(place).collect()
}

impl Place {
    fn shares(&self, other: &Place) -> bool {
        self.pages.iter().any(|id| other.pages.contains(id))
    }
}

/// The origin that brings pages back into `view`, which was on one of the spreads `old`, when pages of these are gone and
/// it is on none of the spreads `new`. The spread it was on comes back to where it was in the view. One that is gone gives
/// way to the next that is still there, else to the last, in the middle of the view.
pub(super) fn landing(view: &View, rect: Rect, old: &[Place], new: &[Place]) -> Option<Point> {
    if old.iter().map(|place| &place.pages).eq(new.iter().map(|place| &place.pages)) {
        return None;
    }
    let left: HashSet<PageId> = new.iter().flat_map(|place| place.pages.iter().copied()).collect();
    if old.iter().flat_map(|place| &place.pages).all(|id| left.contains(id)) {
        return None;
    }
    let (w, h) = (rect.width() as f64 / view.zoom, rect.height() as f64 / view.zoom);
    let seen = DRect::new(view.origin.x, view.origin.y, view.origin.x + w, view.origin.y + h);
    let centre = seen.center();
    // On a spread: its middle is in view, or it is in the middle of the view.
    let on = |place: &Place| seen.contains(place.bounds.center()) || place.bounds.contains(centre);
    if new.iter().any(on) {
        return None;
    }
    let far = |place: &Place| (place.bounds.center() - centre).hypot();
    let (at, was) = old.iter().enumerate().filter(|(_, place)| on(place)).min_by(|a, b| far(a.1).total_cmp(&far(b.1)))?;
    if let Some(now) = new.iter().find(|now| now.shares(was)) {
        return Some(view.origin + (now.bounds.origin() - was.bounds.origin()));
    }
    let next = old.iter().skip(at).find_map(|later| new.iter().find(|now| now.shares(later))).or(new.last())?;
    Some(centred_origin(view, rect, next.bounds.center()))
}

#[cfg(test)]
mod tests {
    use super::super::target_tests::zoomed_out;
    use super::super::{DesignApp, current_page, go_to_page, json};
    use super::*;

    fn pages(app: &DesignApp) -> usize {
        app.session.active().unwrap().doc.page_count()
    }

    /// The view at full size, on 0-based page `page`, of facing pages 1 | 2-3 | 4-5.
    fn on_page(page: usize) -> egui_kittest::Harness<'static, DesignApp> {
        let mut h = zoomed_out(5);
        h.state_mut().run("view.zoom", json!({"zoom": 1.0})).unwrap();
        go_to_page(h.state_mut(), page);
        h.run_steps(2);
        h
    }

    /// Whether the middle of the view is on a spread the canvas shows.
    fn on_a_spread(app: &DesignApp) -> bool {
        let (v, r) = (app.view().unwrap(), app.canvas_rect.unwrap());
        let centre = Point::new(v.origin.x + r.width() as f64 / 2.0 / v.zoom, v.origin.y + r.height() as f64 / 2.0 / v.zoom);
        app.session.active().unwrap().canvas_layout().slots.iter().any(|slot| slot.bounds.contains(centre))
    }

    /// Whatever put pages at the end, taking them away leaves the view on pages that are there.
    #[test]
    fn undoing_and_redoing_never_leave_the_view_without_pages() {
        for (command, params) in [
            ("layout.pages.addAtEnd", json!({})),
            ("layout.pages.insert", json!({"count": 6})),
            ("layout.pages.duplicatePage", json!({"page": 1, "atEnd": true})),
            ("layout.pages.duplicateSpread", json!({"spread": 1, "atEnd": true})),
        ] {
            let mut h = on_page(4);
            let app = h.state_mut();
            app.run(command, params).unwrap();
            let last = pages(app) - 1;
            go_to_page(app, last);
            app.run("edit.undo", json!({})).unwrap();
            assert_eq!(pages(app), 5);
            assert!(on_a_spread(app), "{command}: undo");
            assert!(current_page(app).is_some_and(|page| page >= 3), "{command}: the last spread");
        }
        // A deletion, and the same one redone.
        let mut h = on_page(4);
        let app = h.state_mut();
        app.run("layout.pages.delete", json!({"pages": [1, 2, 3, 4]})).unwrap();
        assert!(on_a_spread(app), "delete");
        app.run("edit.undo", json!({})).unwrap();
        go_to_page(app, 4);
        app.run("edit.redo", json!({})).unwrap();
        assert!(on_a_spread(app), "redo");
        assert_eq!(current_page(app), Some(0));
    }

    /// Pages taken away before the one in view, or far from it, leave the view on its page.
    #[test]
    fn the_view_stays_on_a_page_that_is_still_there() {
        let mut h = on_page(4);
        let app = h.state_mut();
        app.run("layout.pages.insert", json!({"count": 4, "before": 0})).unwrap();
        go_to_page(app, 8);
        let page = app.session.active().unwrap().doc.page(8).unwrap().id;
        app.run("edit.undo", json!({})).unwrap();
        assert!(on_a_spread(app));
        assert_eq!(app.session.active().unwrap().doc.page(4).unwrap().id, page);
        assert_eq!(current_page(app), Some(4));
        go_to_page(app, 0);
        let origin = app.view().unwrap().origin;
        app.run("layout.pages.delete", json!({"pages": [4]})).unwrap();
        assert_eq!(app.view().unwrap().origin, origin);
    }

    /// While parents are edited the view shows them, and the rule is the same.
    #[test]
    fn undoing_a_new_parent_leaves_the_view_on_a_parent() {
        let mut h = on_page(0);
        let app = h.state_mut();
        app.run("layout.parents.edit", json!({"on": true})).unwrap();
        app.run("layout.parents.new", json!({"prefix": "B"})).unwrap();
        let new = app.session.active().unwrap().doc.parents[1].id;
        super::super::show_parent(app, new);
        app.run("view.zoom", json!({"zoom": 1.0})).unwrap();
        h.run_steps(2);
        let app = h.state_mut();
        app.run("edit.undo", json!({})).unwrap();
        assert_eq!(app.session.active().unwrap().doc.parents.len(), 1);
        assert!(on_a_spread(app));
    }
}
