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
    for page in [json!("x"), json!(0), json!(-1), json!(1.5), json!(5), json!(5.0), json!(1e300), json!(u64::MAX)] {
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
    // A whole number is a position however JSON writes it.
    app.run("view.goToPage", json!({"page": 1.0})).unwrap();
    assert_eq!(current_page(app), Some(0));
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
    let pasted = doc.spreads[si].items.iter().next_back().unwrap().bounds().center();
    assert!(page7.contains(pasted), "{pasted:?} on {page7:?}");
}

/// With only a part of the targeted page in view, what has no place of its own goes to the middle of that part; with the
/// page in the middle of the view, to that middle.
#[test]
fn the_middle_of_the_view_is_on_the_part_of_the_target_it_shows() {
    let mut h = zoomed_out(8);
    let (si, page3) = page_bounds(h.state(), 2);
    let app = h.state_mut();
    go_to_page(app, 2);
    app.run("view.zoom", json!({"zoom": 2.0})).unwrap();
    let centre = view_centre(app).unwrap();
    assert!((centre.1 - page3.center()).hypot() < 1.0, "{centre:?}");
    // The facing page 2 in the middle of the view, a strip of page 3 at its right.
    let r = app.canvas_rect.unwrap();
    let width = r.width() as f64 / 2.0;
    app.view_mut().unwrap().origin.x -= page3.width() / 2.0 + width / 4.0;
    assert_eq!(current_page(app), Some(2), "its spread is still in the middle");
    let (sr, at) = view_centre(app).unwrap();
    assert_eq!(sr, SpreadRef::Doc(si));
    assert!(page3.x0 < at.x && at.x < page3.x0 + width / 4.0, "{at:?} in the strip of {page3:?}");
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

/// A way to change which parent is shown or picked, or to leave it as it is.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Way {
    /// A click on a row, an arrow key in the list and Select by Name all pick the row.
    PickRow,
    OpenRow,
    PageBox,
    GoToPage,
    NextPage,
    PreviousPage,
    LastPage,
    NextSpread,
    PreviousSpread,
    GoToRow,
    PageTool,
    Deselect,
    Press,
    Scroll,
    Zoom,
    GoBack,
    AddAndUndo,
    Redo,
    Delete,
    LeaveAndOpen,
}

impl Way {
    const ALL: [Way; 20] = [
        Way::PickRow,
        Way::OpenRow,
        Way::PageBox,
        Way::GoToPage,
        Way::NextPage,
        Way::PreviousPage,
        Way::LastPage,
        Way::NextSpread,
        Way::PreviousSpread,
        Way::GoToRow,
        Way::PageTool,
        Way::Deselect,
        Way::Press,
        Way::Scroll,
        Way::Zoom,
        Way::GoBack,
        Way::AddAndUndo,
        Way::Redo,
        Way::Delete,
        Way::LeaveAndOpen,
    ];

    /// Goes this way from parent `cur` of `count`, to another one where it can. The parent it must lead to; `None` where
    /// the readers only have to agree.
    fn go(self, app: &mut DesignApp, cur: usize, count: usize) -> Option<usize> {
        let to = (cur + 1) % count;
        let id = app.session.active().unwrap().doc.parents[to].id;
        let sr = SpreadRef::Parent(to);
        match self {
            Way::PickRow => crate::panels::pages::select_parent(app, Some(id)),
            Way::OpenRow => {
                crate::panels::pages::select_parent(app, Some(id));
                app.run("layout.parents.edit", json!({"on": true, "parent": id.0})).unwrap();
            }
            Way::PageBox => {
                let b = page_box(app).unwrap();
                page_box_go(app, &b, b.pages + to);
            }
            Way::GoToPage => {
                let label = app.session.active().unwrap().doc.parents[to].parent.as_ref().unwrap().label();
                app.run("view.goToPage", json!({"page": label})).unwrap();
            }
            Way::NextPage | Way::NextSpread => {
                app.run(if self == Way::NextPage { "view.nextPage" } else { "view.nextSpread" }, json!({})).unwrap();
                return Some((cur + 1).min(count - 1));
            }
            Way::PreviousPage | Way::PreviousSpread => {
                app.run(if self == Way::PreviousPage { "view.previousPage" } else { "view.previousSpread" }, json!({})).unwrap();
                return Some(cur.saturating_sub(1));
            }
            Way::LastPage => {
                app.run("view.lastPage", json!({})).unwrap();
                return Some(count - 1);
            }
            Way::GoToRow => go_to_spread_rect(app, sr, DRect::new(100.0, 100.0, 200.0, 120.0)),
            Way::PageTool => {
                let page = app.session.active().unwrap().doc.parents[to].pages.len() - 1;
                app.run("layout.selectParentPage", json!({"parent": id.0, "page": page})).unwrap();
            }
            Way::Deselect => {
                app.run("edit.deselectAll", json!({})).unwrap();
                return None;
            }
            Way::Press => {
                // Far enough out to see it.
                app.run("view.fitSpread", json!({})).unwrap();
                app.run("view.zoom", json!({"zoom": 0.08})).unwrap();
                let at = app.session.active().unwrap().canvas_layout().to_canvas(sr, Point::new(50.0, 50.0));
                super::view::target_pressed_page(app, at, None);
            }
            Way::Scroll => {
                let st = app.session.active().unwrap();
                let kept = app.view_key().and_then(|k| app.page_targets.get(&k)).is_some_and(|t| t.kept);
                let stays = kept || st.selection.parent_page.is_some();
                let centre = app.session.active().unwrap().canvas_layout().slot(sr).unwrap().bounds.center();
                let r = app.canvas_rect.unwrap();
                let v = app.view_mut().unwrap();
                v.origin = centre - designcraft_geom::Vec2::new(r.width() as f64 / 2.0 / v.zoom, r.height() as f64 / 2.0 / v.zoom);
                return Some(if stays { cur } else { to });
            }
            Way::Zoom => {
                app.run("view.zoomIn", json!({})).unwrap();
                return None;
            }
            Way::GoBack => {
                app.run("view.goBack", json!({})).unwrap();
                return Some(cur);
            }
            Way::AddAndUndo => {
                app.run("layout.parents.new", json!({})).unwrap();
                app.run("edit.undo", json!({})).unwrap();
                return None;
            }
            Way::Redo => {
                let _ = app.run("edit.redo", json!({}));
                return None;
            }
            Way::Delete => {
                app.run("layout.parents.new", json!({})).unwrap();
                app.run("layout.parents.delete", json!({"id": app.session.active().unwrap().doc.parents[cur].id.0})).unwrap();
                return None;
            }
            Way::LeaveAndOpen => {
                let left = app.session.active().unwrap().doc.parents[cur].id;
                app.run("layout.parents.edit", json!({"on": false})).unwrap();
                let doc = app.session.active().unwrap().doc.clone();
                assert_eq!(crate::panels::pages::target_parent(app, &doc), Some(left), "the row stays selected after leaving");
                app.run("layout.parents.edit", json!({"on": true, "parent": id.0})).unwrap();
            }
        }
        Some(to)
    }
}

/// While parents are edited, the selected row, the page box, the page steps, what the Page tool's readers take and Margins
/// and Columns name one parent, after any way to change it that follows any other.
#[test]
fn every_reader_names_the_same_parent_whatever_changed_it() {
    /// The parent all of them name.
    fn agreed(app: &mut DesignApp, after: &str) -> usize {
        let doc = app.session.active().unwrap().doc.clone();
        let current = current_parent(app).unwrap_or_else(|| panic!("a parent is current {after}"));
        let row = crate::panels::pages::target_parent(app, &doc).and_then(|id| doc.parent_index(id));
        let b = page_box(app).unwrap();
        crate::dialogs::open_margins_and_columns(app);
        let margins = app.ui.dialog.take().and_then(|d| d.fields.get("parent").and_then(Value::as_u64)).map(|i| i as usize);
        let page_tool = page_target(app).map(|(sr, _)| sr);
        assert_eq!(
            (row, b.current, margins, page_tool),
            (Some(current), b.pages + current, Some(current), Some(SpreadRef::Parent(current))),
            "row, page box, Margins and Columns, Page tool; {after}"
        );
        current
    }

    let mut h = zoomed_out(2);
    let app = h.state_mut();
    for name in ["Two", "Three"] {
        app.run("layout.parents.new", json!({"name": name})).unwrap();
    }
    app.run("layout.parents.edit", json!({"on": true})).unwrap();
    h.run_steps(2);

    // Every way after every other, itself included: each unordered pair there and back.
    let mut walk = Vec::new();
    for (i, a) in Way::ALL.into_iter().enumerate() {
        walk.push(a);
        for b in Way::ALL.into_iter().skip(i + 1) {
            walk.extend([a, b]);
        }
    }
    walk.push(Way::ALL[0]);
    let followed: std::collections::HashSet<_> = walk.windows(2).map(|w| (w[0] as usize, w[1] as usize)).collect();
    assert_eq!(followed.len(), Way::ALL.len() * Way::ALL.len(), "the walk has every pair");

    let mut last = None;
    for way in walk {
        let after = format!("after {last:?} and {way:?}");
        let app = h.state_mut();
        let cur = agreed(app, &format!("before {way:?}, {after}"));
        let count = app.session.active().unwrap().doc.parents.len();
        let expected = way.go(app, cur, count);
        let reached = agreed(app, &after);
        if let Some(expected) = expected {
            assert_eq!(reached, expected, "{after}");
        }
        if matches!(last, Some(Way::PickRow | Way::PageTool)) && matches!(way, Way::Scroll | Way::Zoom) {
            assert_eq!(reached, cur, "a picked parent stays, {after}");
        }
        h.step();
        assert_eq!(agreed(h.state_mut(), &format!("a pass {after}")), reached, "the pass keeps it, {after}");
        last = Some(way);
    }
}

/// In a view turned by a quarter, a page is in view where the screen shows it.
#[test]
fn a_target_in_a_turned_view_holds_while_the_screen_shows_it() {
    // Spreads far enough from page 7 to be off one side of the view and on the other.
    let mut h = zoomed_out(14);
    h.state_mut().view_mut().unwrap().rotation = 1;
    h.run_steps(2);
    go_to_page(h.state_mut(), 6);
    h.run_steps(2);
    let app = h.state();
    let xf = Xf::new(app.canvas_rect.unwrap(), app.view().unwrap());
    // The turned view's screen area: the unrotated one with its sides swapped.
    let screen = view_rect(app.canvas_rect.unwrap(), 1);
    // All but its own spread, which holds a target wherever its page is.
    for abs in (0..14).filter(|abs| ![5, 6].contains(abs)) {
        let app = h.state_mut();
        go_to_page(app, 6);
        let (si, b) = page_bounds(app, abs);
        let layout = app.session.active().unwrap().canvas_layout();
        super::view::target_pressed_page(app, layout.to_canvas(SpreadRef::Doc(si), b.center()), None);
        let shown = layout.slot(SpreadRef::Doc(si)).unwrap().xf.transform_rect_bbox(b);
        let on_screen = Rect::from_two_pos(xf.to_screen(Point::new(shown.x0, shown.y0)), xf.to_screen(Point::new(shown.x1, shown.y1)));
        assert_eq!(targeted_page(app).is_some(), on_screen.intersects(screen), "page {}", abs + 1);
    }
}
