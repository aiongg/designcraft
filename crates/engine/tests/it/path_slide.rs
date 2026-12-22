//! Flipping type on a path and sliding it along: the commands, and dragging the centre mark.

use designcraft_doc::{ItemId, PathAlign, PathEffect, PathType, SpreadRef};
use designcraft_engine::{Session, SnapView, UiRequest, ViewInfo};
use designcraft_geom::{Point, Vec2};
use designcraft_tools::{Cursor, Mods, PointerEvent, PointerKind, ToolKey, path_centre::FILLS_PATH};
use serde_json::{Value, json};

use super::path_type::{along, doc, empty_frame, line, new_document, on, path_type, run, undo_steps};

/// Type on `id` between the brackets `start` and `end`, selected with the Selection tool.
fn set_type(s: &mut Session, id: ItemId, start: f64, end: Option<f64>) {
    run(s, "type.onPath", json!({"id": id.0, "text": "On the line", "start": start, "end": end}));
    select(s, &[id]);
    s.set_tool("selection");
}

fn select(s: &mut Session, ids: &[ItemId]) {
    let ids: Vec<u64> = ids.iter().map(|id| id.0).collect();
    run(s, "selection.set", json!({"ids": ids}));
}

fn near(a: f64, b: f64) -> bool {
    (a - b).abs() < 0.01
}

/// Whether the type on `id` stands between these brackets, on that side of its path.
fn is_at(s: &Session, id: ItemId, start: f64, end: Option<f64>, flip: bool) -> bool {
    let pt = path_type(s, id).unwrap();
    pt.flip == flip && near(pt.start, start) && pt.end.is_some() == end.is_some() && pt.end.zip(end).is_none_or(|(a, b)| near(a, b))
}

/// The pointer in a view of the first spread, in the spread's points.
struct Hand<'a> {
    s: &'a mut Session,
    view: ViewInfo,
}

impl Hand<'_> {
    fn send(&mut self, kind: PointerKind, p: Point) {
        let c = self.s.layout().to_canvas(SpreadRef::Doc(0), p);
        self.s.pointer(&PointerEvent::new(kind, c.x, c.y), self.view).unwrap();
    }
    /// Presses at `from`, drags through `points` and lets go at the last.
    fn drag(&mut self, from: Point, points: &[Point]) {
        self.send(PointerKind::Down, from);
        for p in points {
            self.send(PointerKind::Drag, *p);
        }
        self.send(PointerKind::Up, points.last().copied().unwrap_or(from));
    }
    fn cursor(&mut self, p: Point) -> Cursor {
        let c = self.s.layout().to_canvas(SpreadRef::Doc(0), p);
        self.s.cursor(c, Mods::default(), self.view)
    }
}

fn hand(s: &mut Session, zoom: f64) -> Hand<'_> {
    Hand { s, view: ViewInfo { snap: SnapView::OFF, ..ViewInfo::at_zoom(zoom) } }
}

fn centre(s: &mut Session, id: ItemId) -> Point {
    let marks = run(s, "type.pathMarks", json!({"id": id.0}));
    let at = |i: usize| marks["centrePoint"][i].as_f64().unwrap();
    Point::new(at(0), at(1))
}

fn last_step(s: &Session) -> String {
    s.doc().unwrap().history.undo.last().unwrap().label.clone()
}

/// A changed flip counts the brackets from the path's other end, before those given with it are set;
/// the value it has already changes nothing, and undo puts everything back.
#[test]
fn a_changed_flip_mirrors_the_brackets() {
    let mut s = new_document();
    let id = line(&mut s, 300.0);
    set_type(&mut s, id, 50.0, Some(200.0));
    let before = path_type(&s, id);
    run(&mut s, "type.pathOptions", json!({"flip": true}));
    assert!(is_at(&s, id, 200.0, Some(350.0), true), "{:?}", path_type(&s, id));
    run(&mut s, "type.pathOptions", json!({"flip": true, "align": "center"}));
    assert!(is_at(&s, id, 200.0, Some(350.0), true), "it was flipped already");
    run(&mut s, "edit.undo", json!({}));
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(path_type(&s, id), before);
    run(&mut s, "type.pathOptions", json!({"flip": true, "start": 120}));
    assert!(is_at(&s, id, 120.0, Some(350.0), true), "the start given is in the new direction");
}

/// Without an id every selected type on a path takes the options given and keeps its others, in one
/// undo step.
#[test]
fn options_go_to_every_selected_type_on_a_path() {
    let mut s = new_document();
    let (a, b) = (line(&mut s, 300.0), line(&mut s, 400.0));
    set_type(&mut s, a, 50.0, Some(200.0));
    set_type(&mut s, b, 10.0, None);
    run(&mut s, "type.pathOptions", json!({"id": b.0, "flip": true, "effect": "skew"}));
    select(&mut s, &[a, b]);
    let steps = undo_steps(&s);
    let r = run(&mut s, "type.pathOptions", json!({"flip": true, "align": "center"}));
    assert_eq!(undo_steps(&s), steps + 1);
    assert!(is_at(&s, a, 200.0, Some(350.0), true) && is_at(&s, b, 0.0, Some(390.0), true));
    assert!(near(r["start"].as_f64().unwrap(), 200.0), "the first one's: {r}");
    let (a, b) = (path_type(&s, a).unwrap(), path_type(&s, b).unwrap());
    assert_eq!((a.align, a.effect, b.align, b.effect), (PathAlign::Center, PathEffect::Rainbow, PathAlign::Center, PathEffect::Skew));
}

/// A slide stops at the ends of an open path and goes round a closed one.
#[test]
fn a_slide_stops_at_the_end_of_an_open_path_and_goes_round_a_closed_one() {
    let mut s = new_document();
    let (open, closed) = (line(&mut s, 300.0), empty_frame(&mut s, 400.0));
    set_type(&mut s, open, 40.0, Some(240.0));
    let slide = |s: &mut Session, id: ItemId, by: f64| run(s, "type.pathSlide", json!({"id": id.0, "by": by}));
    slide(&mut s, open, 60.0);
    assert!(is_at(&s, open, 100.0, Some(300.0), false));
    slide(&mut s, open, 500.0);
    assert!(is_at(&s, open, 200.0, None, false), "to the path's end");
    let steps = undo_steps(&s);
    slide(&mut s, open, 1.0);
    assert_eq!(undo_steps(&s), steps, "it is at the end already");
    slide(&mut s, open, -1000.0);
    assert!(is_at(&s, open, 0.0, Some(200.0), false));
    // The frame is 600 pt round.
    set_type(&mut s, closed, 500.0, Some(590.0));
    slide(&mut s, closed, 50.0);
    assert!(is_at(&s, closed, 550.0, Some(40.0), false));
    slide(&mut s, closed, -650.0);
    assert!(is_at(&s, closed, 500.0, Some(590.0), false));
    run(&mut s, "type.pathOptions", json!({"id": closed.0, "end": null}));
    slide(&mut s, closed, 150.0);
    assert!(is_at(&s, closed, 50.0, None, false), "type all the way round starts elsewhere");
}

/// Locked type stays where it is, for the commands and the pointer; type from end to end of its path
/// can't slide.
#[test]
fn locked_type_and_type_that_fills_its_path_do_not_slide() {
    let mut s = new_document();
    let id = line(&mut s, 300.0);
    set_type(&mut s, id, 0.0, None);
    let refusal = |s: &mut Session, params: Value| {
        let (before, steps) = (doc(s), undo_steps(s));
        let e = s.execute("type.pathSlide", &params).unwrap_err().to_string();
        assert!(*doc(s) == *before && undo_steps(s) == steps, "{e}");
        e
    };
    assert_eq!(refusal(&mut s, json!({"by": 10})), FILLS_PATH);
    refusal(&mut s, json!({}));
    run(&mut s, "type.pathOptions", json!({"end": 300}));
    let layer = doc(&s).item(id).unwrap().layer.0;
    for (lock, params, unlock, back) in [
        ("object.lock", json!({}), "object.unlockAll", json!({})),
        ("layer.set", json!({"id": layer, "locked": true}), "layer.set", json!({"id": layer, "locked": false})),
    ] {
        select(&mut s, &[id]);
        run(&mut s, lock, params);
        assert_eq!(refusal(&mut s, json!({"id": id.0, "by": 10})), "This object is locked.");
        assert!(s.execute("type.pathOptions", &json!({"id": id.0, "flip": true})).is_err());
        select(&mut s, &[id]);
        let p = centre(&mut s, id);
        let mut hand = hand(&mut s, 1.0);
        assert_ne!(hand.cursor(p), Cursor::PathCentre);
        hand.drag(p, &[p + Vec2::new(60.0, 0.0)]);
        assert!(is_at(&s, id, 0.0, Some(300.0), false), "after {lock}");
        run(&mut s, unlock, back);
    }
    select(&mut s, &[id]);
    run(&mut s, "type.pathSlide", json!({"by": 10}));
    assert!(is_at(&s, id, 10.0, Some(310.0), false));
}

/// Along the path the type slides with the pointer; across it the type goes to the pointer's side of
/// the path, on the same stretch. One drag is one undo step, named for what it did.
#[test]
fn dragging_the_centre_mark_slides_and_flips() {
    for (zoom, turned) in [(1.0, false), (4.0, false), (0.5, true)] {
        let mut s = new_document();
        let id = line(&mut s, 300.0);
        if turned {
            on(&mut s, "transform.rotate", &[id], json!({"angle": 30}));
        }
        set_type(&mut s, id, 40.0, Some(240.0));
        let direction = (along(&s, id, 100.0) - along(&s, id, 0.0)) / 100.0;
        // A screen pixel along the line, and one across it, away from the letters.
        let (pixel, below) = (direction / zoom, Vec2::new(-direction.y, direction.x) / zoom);
        // Drags the mark that far from where it stands; the undo steps that takes.
        let drag = |s: &mut Session, by: &[Vec2]| {
            let (p, steps) = (centre(s, id), undo_steps(s));
            let points: Vec<Point> = by.iter().map(|by| p + *by).collect();
            hand(s, zoom).drag(p, &points);
            undo_steps(s) - steps
        };
        let what = format!("zoom {zoom}, turned {turned}");
        assert_eq!(drag(&mut s, &[pixel * 3.0]), 0, "{what}: too short for a drag");
        assert_eq!(drag(&mut s, &[direction * 30.0, direction * 60.0]), 1, "{what}");
        assert!(is_at(&s, id, 100.0, Some(300.0), false), "{what}: {:?}", path_type(&s, id));
        assert_eq!(last_step(&s), "Slide Type");
        assert_eq!(drag(&mut s, &[below * 20.0, -below * 2.0]), 0, "{what}: it ends on the side it began on");
        assert_eq!(drag(&mut s, &[below * 20.0]), 1, "{what}");
        assert!(is_at(&s, id, 100.0, Some(300.0), true), "{what}: {:?}", path_type(&s, id));
        assert_eq!(last_step(&s), "Flip Type");
        run(&mut s, "edit.undo", json!({}));
        assert_eq!(drag(&mut s, &[direction * 50.0, direction * 50.0 + below * 20.0]), 1, "{what}");
        assert!(is_at(&s, id, 50.0, Some(250.0), true), "{what}: {:?}", path_type(&s, id));
        assert_eq!(last_step(&s), "Move Type");
        run(&mut s, "edit.undo", json!({}));
        assert!(is_at(&s, id, 100.0, Some(300.0), false), "{what}: one step");
        assert_eq!(drag(&mut s, &[direction * 500.0]), 1, "{what}");
        assert!(is_at(&s, id, 200.0, None, false), "{what}: {:?}", path_type(&s, id));
    }
}

/// Numbers from a fixed seed (xorshift).
struct Numbers(u64);

impl Numbers {
    fn below(&mut self, n: u64) -> f64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % n) as f64
    }
}

/// `type.pathSlide` and a drag of the centre mark move type alike, whichever way it reads: round a
/// closed path, and between the ends of an open one. In a document of the first composition rules
/// type doesn't run over the first point of a closed path, so there it stops as on an open one.
#[test]
fn slides_stop_where_type_can_not_run_on() {
    let mut numbers = Numbers(0x2545_F491_4F6C_DD1D);
    for revision in [1, 2] {
        let mut s = new_document();
        s.edit(|d, _| {
            d.settings.composition_revision = revision;
            Ok(())
        })
        .unwrap();
        // 400 pt long, and 600 pt round.
        for (closed, length) in [(false, 400.0), (true, 600.0)] {
            let id = if closed { empty_frame(&mut s, 400.0) } else { line(&mut s, 300.0) };
            set_type(&mut s, id, 0.0, None);
            let round = closed && doc(&s).wraps_type_on_paths();
            assert_eq!(round, closed && revision == 2);
            for case in 0..30 {
                let (span, flip) = (80.0 + numbers.below(200), numbers.below(2) == 1.0);
                // A quarter point off, so that no bracket lands on the first point of the closed path.
                let start = numbers.below(if round { 600 } else { (length - span) as u64 }) + 0.25;
                let by = (10.5 + numbers.below(380)) * if numbers.below(2) == 1.0 { -1.0 } else { 1.0 };
                let on_path = |v: f64| if round { v.rem_euclid(length) } else { v };
                let set = json!({"id": id.0, "flip": flip, "start": start, "end": on_path(start + span)});
                let from = if round { on_path(start + by) } else { (start + by).min(length - span).max(0.0) };
                let to = Some(on_path(from + span)).filter(|to| round || *to < length - 0.01);
                let what = format!("revision {revision}, closed {closed}, case {case}: {set} by {by}");

                run(&mut s, "type.pathOptions", set.clone());
                run(&mut s, "type.pathSlide", json!({"id": id.0, "by": by}));
                assert!(is_at(&s, id, from, to, flip), "{what}: {:?}", path_type(&s, id));

                run(&mut s, "type.pathOptions", set);
                // The pointer goes along the path, over the first point of the closed one.
                let place = |by: f64| {
                    let at = start + span / 2.0 + by;
                    along(&s, id, if flip { length - at } else { at })
                };
                let points: Vec<Point> = (1..=8).map(|step| place(by * f64::from(step) / 8.0)).collect();
                let press = place(0.0);
                hand(&mut s, 1.0).drag(press, &points);
                assert!(is_at(&s, id, from, to, flip), "{what}, dragged: {:?}", path_type(&s, id));
            }
        }
    }
}

/// Type from end to end of an open path stays there and says why, once. It flips all the same, and
/// Escape puts it back.
#[test]
fn type_that_fills_its_path_says_why_it_stays() {
    let mut s = new_document();
    let id = line(&mut s, 300.0);
    set_type(&mut s, id, 0.0, None);
    let (before, steps, p) = (path_type(&s, id).unwrap(), undo_steps(&s), centre(&mut s, id));
    s.ui_requests.clear();
    hand(&mut s, 1.0).drag(p, &[p + Vec2::new(30.0, 0.0), p + Vec2::new(60.0, 0.0)]);
    assert_eq!((path_type(&s, id), undo_steps(&s)), (Some(before.clone()), steps));
    let said = s.ui_requests.iter().filter(|r| matches!(r, UiRequest::Status { text, .. } if text == FILLS_PATH)).count();
    assert_eq!(said, 1);

    hand(&mut s, 1.0).send(PointerKind::Down, p);
    hand(&mut s, 1.0).send(PointerKind::Drag, p + Vec2::new(0.0, 20.0));
    assert_eq!(path_type(&s, id), Some(PathType { flip: true, ..before.clone() }));
    s.tool_key(ToolKey::Escape, Mods::default(), ViewInfo::at_zoom(1.0)).unwrap();
    let on = p + Vec2::new(0.0, 40.0);
    hand(&mut s, 1.0).send(PointerKind::Drag, on);
    hand(&mut s, 1.0).send(PointerKind::Up, on);
    assert_eq!((path_type(&s, id), undo_steps(&s)), (Some(before), steps));
}
