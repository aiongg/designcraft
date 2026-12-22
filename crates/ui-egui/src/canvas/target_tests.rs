//! The targeted page: what a press on the canvas and the page jumps make current, and when scrolling gives it up.

use egui_kittest::Harness;

use super::*;

/// `pages` facing pages in a window, zoomed out far enough to show several spreads.
pub(super) fn zoomed_out(pages: usize) -> Harness<'static, DesignApp> {
    let mut app = DesignApp::new(designcraft_engine::Session::new(), crate::Services::default());
    app.run("file.new", json!({"pages": pages, "facingPages": true})).unwrap();
    app.session.set_tool("selection");
    let mut h = crate::test_window::builder().with_size(vec2(1440.0, 900.0)).with_step_dt(0.25).build_ui_state(
        |ui, app: &mut DesignApp| {
            let ctx = ui.ctx().clone();
            app.logic(&ctx);
            app.ui(ui);
        },
        app,
    );
    h.run_steps(4);
    h.state_mut().run("view.zoom", json!({"zoom": 0.12})).unwrap();
    h.run_steps(2);
    h
}

/// Canvas point of `p`, in the coordinates of document spread `si`.
fn canvas_point(app: &DesignApp, si: usize, p: Point) -> Point {
    app.session.active().unwrap().canvas_layout().to_canvas(SpreadRef::Doc(si), p)
}

pub(super) fn press(h: &mut Harness<'_, DesignApp>, si: usize, p: Point) {
    let app = h.state();
    let rect = app.canvas_rect.unwrap();
    let at = Xf::new(rect, app.view().unwrap()).to_screen(canvas_point(app, si, p));
    assert!(rect.contains(at), "{at:?} is in view");
    h.hover_at(at);
    h.step();
    for pressed in [true, false] {
        h.event(egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() });
        h.step();
    }
    h.run_steps(2);
}

pub(super) fn page_bounds(app: &DesignApp, abs: usize) -> (usize, DRect) {
    let doc = &app.session.active().unwrap().doc;
    let (si, pi) = doc.page_loc(abs).unwrap();
    (si, doc.spreads[si].pages[pi].bounds())
}

#[test]
fn a_press_targets_its_page_until_the_view_goes_to_another_spread() {
    // Pages 1 | 2-3 | 4-5 | 6-7 | 8, page 4 in the middle.
    let mut h = zoomed_out(8);
    go_to_page(h.state_mut(), 3);
    h.run_steps(2);
    let before = *h.state().view().unwrap();
    let (si, page7) = page_bounds(h.state(), 6);
    press(&mut h, si, page7.center());
    assert_eq!(current_page(h.state()), Some(6));
    assert_eq!(h.state().view().unwrap().origin, before.origin, "the view stays");
    // The pasteboard beside a spread is its nearest page's.
    let (si, page6) = page_bounds(h.state(), 5);
    press(&mut h, si, Point::new(page6.x0 - 40.0, page6.center().y));
    assert_eq!(current_page(h.state()), Some(5));
    // Scrolling to spread 2-3 gives the target up, and scrolling back doesn't return it.
    let (si, page2) = page_bounds(h.state(), 1);
    let to = canvas_point(h.state(), si, page2.center());
    let r = h.state().canvas_rect.unwrap();
    let half = designcraft_geom::Vec2::new(r.width() as f64 / 2.0 / before.zoom, r.height() as f64 / 2.0 / before.zoom);
    h.state_mut().view_mut().unwrap().origin = to - half;
    h.run_steps(2);
    assert_eq!(current_page(h.state()), Some(1));
    h.state_mut().view_mut().unwrap().origin = before.origin;
    h.run_steps(2);
    assert_eq!(current_page(h.state()), Some(3));
}

#[test]
fn a_press_on_an_object_targets_the_page_holding_its_centre() {
    let mut h = zoomed_out(8);
    let ((si, page4), (_, page5)) = (page_bounds(h.state(), 3), page_bounds(h.state(), 4));
    let x = page4.x1 - 100.0;
    h.state_mut().run("frame.create", json!({"spread": si, "rect": [x, 100, page5.x1 - 50.0, 300]})).unwrap();
    h.state_mut().run("edit.deselectAll", json!({})).unwrap();
    go_to_page(h.state_mut(), 3);
    h.run_steps(2);
    // The frame's left edge is on page 4; most of the frame is on page 5.
    press(&mut h, si, Point::new(x, 200.0));
    assert_eq!(h.state().session.active().unwrap().selection.items.len(), 1, "the press took the frame");
    assert_eq!(current_page(h.state()), Some(4));
}

#[test]
fn go_to_page_opens_a_parent_and_the_page_steps_then_walk_the_parents() {
    let mut h = zoomed_out(4);
    let app = h.state_mut();
    app.run("layout.parents.new", json!({"prefix": "B", "name": "Chapter Opener"})).unwrap();
    go_to_page(app, 2);
    let before = *app.view().unwrap();
    for page in [json!("x"), json!(0), json!(-1), json!(1.5), json!(5), json!(u64::MAX)] {
        assert!(app.run("view.goToPage", json!({"page": page})).is_err(), "{page}");
    }
    assert_eq!((current_page(app), app.view().unwrap().origin), (Some(2), before.origin), "a refused page goes nowhere");
    let opened = app.run("view.goToPage", json!({"page": "b"})).unwrap();
    h.run_steps(2);
    let app = h.state_mut();
    let parents: Vec<u64> = app.session.active().unwrap().doc.parents.iter().map(|p| p.id.0).collect();
    assert_eq!(opened["parent"].as_u64(), Some(parents[1]));
    assert_eq!(current_parent_page(app), Some((1, 0)), "its first page is the target");
    let zoom = app.view().unwrap().zoom;
    for (command, parent) in [("view.nextPage", 1), ("view.previousPage", 0), ("view.previousPage", 0), ("view.lastPage", 1)] {
        app.run(command, json!({})).unwrap();
        assert_eq!(current_parent_page(app).map(|(i, _)| i), Some(parent), "{command}");
    }
    assert_eq!(app.view().unwrap().zoom, zoom);
    app.run("view.goToPage", json!({"page": "3"})).unwrap();
    h.run_steps(2);
    assert!(!h.state().session.active().unwrap().editing_parents);
    assert_eq!(current_page(h.state()), Some(2));
}

/// Text pasted from another app lies on the targeted page, also when another spread is in the middle of the view.
#[test]
fn a_paste_lands_on_the_targeted_page_away_from_the_middle() {
    let mut h = zoomed_out(8);
    go_to_page(h.state_mut(), 3);
    h.run_steps(2);
    let (si, page7) = page_bounds(h.state(), 6);
    press(&mut h, si, page7.center());
    let count = |app: &DesignApp| app.session.active().unwrap().doc.spreads[si].items.len();
    let before = count(h.state());
    h.state_mut().run("edit.paste", json!({"text": "from another app"})).unwrap();
    assert_eq!(count(h.state()), before + 1);
    let doc = &h.state().session.active().unwrap().doc;
    let pasted = doc.spreads[si].items.iter().last().unwrap().bounds().center();
    assert!(page7.contains(pasted), "{pasted:?} on {page7:?}");
}

/// A page of A stays selected by the Page tool while Next Page goes on to B: the page box names B, and the panel's
/// commands act on it.
#[test]
fn a_parent_step_goes_past_the_page_tools_selection() {
    let mut h = zoomed_out(4);
    let app = h.state_mut();
    app.run("layout.parents.new", json!({"prefix": "B", "name": "Cover"})).unwrap();
    app.run("layout.parents.edit", json!({"on": true})).unwrap();
    let parents: Vec<_> = app.session.active().unwrap().doc.parents.iter().map(|p| p.id).collect();
    app.run("layout.selectParentPage", json!({"parent": parents[0].0, "page": 0})).unwrap();
    crate::panels::pages::select_parent(app, Some(parents[0]));
    app.run("view.nextPage", json!({})).unwrap();
    h.run_steps(2);
    let app = h.state();
    assert_eq!(page_box(app).unwrap().current_name(), "B-Cover");
    let doc = &app.session.active().unwrap().doc;
    assert_eq!(crate::panels::pages::target_parent(app, doc), Some(parents[1]));
}

/// Power Zoom zooms out to the spread in the middle of the view, whichever page is targeted.
#[test]
fn power_zoom_starts_from_the_spread_in_the_middle() {
    let mut h = zoomed_out(8);
    go_to_page(h.state_mut(), 3);
    h.run_steps(2);
    let (si, page7) = page_bounds(h.state(), 6);
    press(&mut h, si, page7.center());
    let app = h.state_mut();
    apply_view_request(app, &json!({"powerZoom": "start"}));
    let (v, r) = (*app.view().unwrap(), app.canvas_rect.unwrap());
    let middle = v.origin + designcraft_geom::Vec2::new(r.width() as f64 / 2.0 / v.zoom, r.height() as f64 / 2.0 / v.zoom);
    let over = app.session.active().unwrap().canvas_layout().spread_containing(middle, 0.0).map(|(sr, _)| sr);
    assert_eq!(over, Some(SpreadRef::Doc(page_bounds(app, 3).0)));
}
