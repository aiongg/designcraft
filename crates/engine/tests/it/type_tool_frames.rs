//! The Type tool on frames: Cmd selects, moves and resizes them, and what a plain click takes.

use std::sync::Arc;

use designcraft_doc::{Document, ItemId, SpreadRef};
use designcraft_engine::{Session, SnapView, UiRequest, ViewInfo};
use designcraft_geom::Point;
use designcraft_tools::{Cursor, Mods, PointerEvent, PointerKind, ToolKey};
use serde_json::{Value, json};

const VIEW: ViewInfo = ViewInfo { snap: SnapView::OFF, ..ViewInfo::at_zoom(1.0) };
const PLAIN: Mods = Mods { shift: false, alt: false, cmd: false, ctrl: false, space: false };
const CMD: Mods = Mods { cmd: true, ..PLAIN };

fn new_document() -> Session {
    let mut s = Session::new();
    s.execute("file.new", &json!({})).unwrap();
    s
}

fn run(s: &mut Session, id: &str, params: Value) -> Value {
    s.execute(id, &params).unwrap_or_else(|e| panic!("{id} {params}: {e}"))
}

fn text_frame(s: &mut Session, rect: [f64; 4], text: &str) -> ItemId {
    ItemId(run(s, "frame.create", json!({"rect": rect, "content": "text", "text": text}))["id"].as_u64().unwrap())
}

fn doc(s: &Session) -> Arc<Document> {
    s.doc().unwrap().doc.clone()
}

fn undo_steps(s: &Session) -> usize {
    s.doc().unwrap().history.undo.len()
}

/// Sends one pointer event at spread point `p`, `ms` after the start of the test.
fn send(s: &mut Session, kind: PointerKind, p: Point, mods: Mods, ms: f64) {
    let c = s.layout().to_canvas(SpreadRef::Doc(0), p);
    s.pointer(&PointerEvent::new(kind, c.x, c.y).with_mods(mods).at_time(ms), VIEW).unwrap();
}

fn press(s: &mut Session, p: Point, mods: Mods) {
    send(s, PointerKind::Down, p, mods, 0.0);
}

/// Drags on in two quick steps from `from` to `to`, without the release.
fn drag(s: &mut Session, from: Point, to: Point, mods: Mods) {
    send(s, PointerKind::Drag, from.midpoint(to), mods, 100.0);
    send(s, PointerKind::Drag, to, mods, 200.0);
}

fn drag_and_release(s: &mut Session, from: Point, to: Point, mods: Mods) {
    press(s, from, mods);
    drag(s, from, to, mods);
    send(s, PointerKind::Up, to, mods, 300.0);
}

fn click(s: &mut Session, p: Point, mods: Mods) {
    press(s, p, mods);
    send(s, PointerKind::Up, p, mods, 100.0);
}

/// What the status line was asked to say since the last call.
fn said(s: &mut Session) -> Vec<String> {
    let status = |r| if let UiRequest::Status { text, .. } = r { Some(text) } else { None };
    s.ui_requests.drain(..).filter_map(status).collect()
}

/// The corners of `id`'s own box on the spread: top-left, top-right, bottom-right, bottom-left.
fn corners(s: &Session, id: ItemId) -> [Point; 4] {
    let d = doc(s);
    let it = d.item(id).unwrap();
    let m = d.parent_xf(&d.find(id).unwrap()) * it.xf;
    let r = it.inner_bounds();
    [Point::new(r.x0, r.y0), Point::new(r.x1, r.y0), Point::new(r.x1, r.y1), Point::new(r.x0, r.y1)].map(|p| m * p)
}

fn near(a: Point, b: Point) -> bool {
    (a - b).hypot() < 1e-6
}

/// A text frame with the Type tool's caret in it and the word at the click selected.
fn with_word_selected() -> (Session, ItemId) {
    let mut s = new_document();
    let id = text_frame(&mut s, [100.0, 100.0, 300.0, 200.0], "Several words of text");
    s.set_tool("type");
    run(&mut s, "text.selectAt", json!({"frame": id.0, "point": [110, 108], "unit": "word"}));
    (s, id)
}

#[test]
fn a_cmd_drag_moves_the_carets_frame_and_keeps_the_selected_text() {
    let (mut s, id) = with_word_selected();
    let (before, text, steps) = (doc(&s), s.doc().unwrap().selection.clone(), undo_steps(&s));
    let from = corners(&s, id)[0];
    press(&mut s, Point::new(200.0, 150.0), CMD);
    // Cmd let go during the drag changes nothing.
    drag(&mut s, Point::new(200.0, 150.0), Point::new(300.0, 200.0), PLAIN);
    send(&mut s, PointerKind::Up, Point::new(300.0, 200.0), PLAIN, 300.0);
    assert!(near(corners(&s, id)[0], from + designcraft_geom::Vec2::new(100.0, 50.0)));
    assert_eq!(s.doc().unwrap().selection, text);
    assert_eq!((s.tool_id(), undo_steps(&s)), ("type", steps + 1));
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(*doc(&s), *before);
    // With Alt a copy moves; the caret stays in the original.
    let copy = Mods { alt: true, ..CMD };
    drag_and_release(&mut s, Point::new(200.0, 150.0), Point::new(200.0, 400.0), copy);
    let d = doc(&s);
    assert_eq!(d.spreads[0].items.len(), before.spreads[0].items.len() + 1);
    assert_eq!(d.item(id), before.item(id), "the original stays");
    assert_eq!(s.doc().unwrap().selection, text);
}

#[test]
fn escape_during_a_cmd_drag_restores_the_frame_and_the_caret() {
    let (mut s, _) = with_word_selected();
    let (before, text, steps) = (doc(&s), s.doc().unwrap().selection.clone(), undo_steps(&s));
    let (inside, handle, to) = (Point::new(200.0, 150.0), Point::new(300.0, 200.0), Point::new(350.0, 330.0));
    for from in [inside, handle] {
        press(&mut s, from, CMD);
        drag(&mut s, from, to, CMD);
        assert!(s.tool_key(ToolKey::Escape, CMD, VIEW).unwrap());
        // The button is still down: the rest of the gesture does nothing.
        drag(&mut s, to, from, CMD);
        send(&mut s, PointerKind::Up, from, CMD, 300.0);
        assert_eq!(*doc(&s), *before, "{from:?}");
        assert_eq!(s.doc().unwrap().selection, text, "{from:?}");
        assert_eq!((s.tool_id(), undo_steps(&s)), ("type", steps), "{from:?}");
    }
}

#[test]
fn a_cmd_click_selects_the_frame_and_drops_the_caret_without_an_undo_step() {
    let (mut s, a) = with_word_selected();
    let b = text_frame(&mut s, [100.0, 300.0, 300.0, 400.0], "Beside it");
    run(&mut s, "text.placeCaret", json!({"frame": a.0, "point": [110, 108]}));
    let steps = undo_steps(&s);
    let (in_a, in_b) = (Point::new(200.0, 150.0), Point::new(200.0, 350.0));
    said(&mut s);
    // The caret's own frame, then the other one, twice; Shift adds and takes away.
    for (at, mods, want) in [
        (in_a, CMD, vec![a]),
        (in_b, CMD, vec![b]),
        (in_b, CMD, vec![b]),
        (in_a, Mods { shift: true, ..CMD }, vec![b, a]),
        (in_a, Mods { shift: true, ..CMD }, vec![b]),
    ] {
        click(&mut s, at, mods);
        let sel = &s.doc().unwrap().selection;
        assert_eq!((&sel.items, sel.text), (&want, None), "{at:?} {mods:?}");
        assert_eq!(said(&mut s).len(), 1, "each click says what it did");
    }
    assert_eq!((s.tool_id(), undo_steps(&s)), ("type", steps));
}

#[test]
fn a_locked_frame_is_selected_but_neither_moved_nor_resized() {
    let mut s = new_document();
    let id = text_frame(&mut s, [100.0, 100.0, 300.0, 200.0], "Locked");
    run(&mut s, "object.lock", json!({"ids": [id.0]}));
    s.set_tool("type");
    let (inside, handle) = (Point::new(200.0, 150.0), Point::new(300.0, 200.0));
    let (before, steps) = (doc(&s), undo_steps(&s));
    // The first drag starts at the caret, the others on the frame it selected.
    click(&mut s, inside, PLAIN);
    assert!(s.doc().unwrap().selection.text.is_some());
    for (from, mods) in [(inside, CMD), (inside, Mods { alt: true, ..CMD }), (handle, CMD)] {
        said(&mut s);
        drag_and_release(&mut s, from, Point::new(400.0, 300.0), mods);
        assert_eq!(said(&mut s), ["The frame is locked."], "{from:?}");
        assert_eq!(s.doc().unwrap().selection.items, [id], "{from:?}");
    }
    assert_eq!(*doc(&s), *before);
    assert_eq!(undo_steps(&s), steps);
}

/// The corner under the pointer follows it and the opposite one stays, on the frame's own axes, for
/// an upright frame, a turned one and one in a turned group that was moved.
#[test]
fn a_cmd_drag_on_a_handle_resizes_the_carets_frame_without_scaling_its_text() {
    for place in ["upright", "turned", "grouped"] {
        let mut s = new_document();
        let id = text_frame(&mut s, [150.0, 150.0, 350.0, 250.0], "Several words of text");
        if place == "turned" {
            run(&mut s, "transform.rotate", json!({"ids": [id.0], "angle": 30}));
        } else if place == "grouped" {
            let other = text_frame(&mut s, [150.0, 300.0, 350.0, 400.0], "The other member");
            let group = run(&mut s, "object.group", json!({"ids": [id.0, other.0]}))["id"].clone();
            run(&mut s, "transform.rotate", json!({"ids": [group], "angle": 20}));
            run(&mut s, "transform.move", json!({"ids": [group], "dx": 40, "dy": 25}));
        }
        s.set_tool("type");
        let c = corners(&s, id);
        click(&mut s, c[0].midpoint(c[2]), PLAIN);
        let caret = s.doc().unwrap().selection.clone();
        assert!(caret.text.is_some(), "{place}");
        let (before, steps) = (doc(&s), undo_steps(&s));
        let to = c[2] + designcraft_geom::Vec2::new(-60.0, -20.0);
        press(&mut s, c[2], CMD);
        drag(&mut s, c[2], to, CMD);
        assert_eq!(*doc(&s), *before, "{place}: only an outline until the release");
        send(&mut s, PointerKind::Up, to, CMD, 300.0);
        let now = corners(&s, id);
        assert!(near(now[2], to) && near(now[0], c[0]), "{place}: {c:?} became {now:?}");
        let story = |d: &Document| d.story(d.item(id).unwrap().text_frame().unwrap().story).unwrap().clone();
        assert_eq!(story(&doc(&s)), story(&before), "{place}: the text keeps its size");
        assert_eq!(s.doc().unwrap().selection, caret, "{place}");
        assert_eq!(undo_steps(&s), steps + 1, "{place}");
    }
}

#[test]
fn a_handle_held_for_a_second_resizes_at_every_step() {
    let (mut s, id) = with_word_selected();
    let (before, steps) = (doc(&s), undo_steps(&s));
    let (handle, to) = (Point::new(300.0, 200.0), Point::new(220.0, 160.0));
    press(&mut s, handle, CMD);
    said(&mut s);
    // The first event after the hold is already a move.
    send(&mut s, PointerKind::Drag, Point::new(260.0, 180.0), CMD, 1200.0);
    assert_eq!(said(&mut s), ["Live recompose"]);
    assert!(near(corners(&s, id)[2], Point::new(260.0, 180.0)));
    send(&mut s, PointerKind::Drag, to, CMD, 1300.0);
    assert!(near(corners(&s, id)[2], to));
    send(&mut s, PointerKind::Up, to, CMD, 1400.0);
    assert_eq!(said(&mut s), [""], "the status line is free again");
    let live = doc(&s).item(id).cloned();
    assert_eq!(undo_steps(&s), steps + 1);
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(*doc(&s), *before);
    // Escape gives the old size back, and the status line.
    press(&mut s, handle, CMD);
    send(&mut s, PointerKind::Drag, to, CMD, 1200.0);
    said(&mut s);
    s.tool_key(ToolKey::Escape, PLAIN, VIEW).unwrap();
    assert_eq!(said(&mut s), [""]);
    assert_eq!(*doc(&s), *before);
    send(&mut s, PointerKind::Up, to, PLAIN, 1300.0);
    // Moving first and holding later stays an outline, and ends at the same size.
    press(&mut s, handle, CMD);
    drag(&mut s, handle, to, CMD);
    send(&mut s, PointerKind::Drag, to, CMD, 2000.0);
    assert_eq!(*doc(&s), *before);
    send(&mut s, PointerKind::Up, to, CMD, 2100.0);
    assert_eq!(doc(&s).item(id).cloned(), live);
}

/// Cmd presses that are for no frame go to the selection tool the Type tool borrows.
#[test]
fn a_cmd_press_beside_the_frames_selects_and_rotates_as_with_other_tools() {
    let mut s = new_document();
    let a = text_frame(&mut s, [100.0, 100.0, 300.0, 200.0], "First");
    let b = text_frame(&mut s, [304.0, 204.0, 450.0, 300.0], "At its corner");
    let c = text_frame(&mut s, [350.0, 400.0, 550.0, 500.0], "On a locked layer");
    let layer = run(&mut s, "layer.new", json!({"name": "Locked"}))["id"].clone();
    run(&mut s, "object.setLayer", json!({"ids": [c.0], "layer": layer}));
    run(&mut s, "layer.set", json!({"id": layer, "locked": true}));
    s.set_tool("type");
    let before = doc(&s);
    // Nothing under the press, or only a locked layer: a marquee, never a new text frame.
    for (from, to, want) in
        [(Point::new(480.0, 90.0), Point::new(90.0, 310.0), vec![a, b]), (Point::new(400.0, 420.0), Point::new(500.0, 480.0), vec![])]
    {
        click(&mut s, Point::new(200.0, 150.0), PLAIN);
        assert!(s.doc().unwrap().selection.text.is_some());
        drag_and_release(&mut s, from, to, CMD);
        assert_eq!((s.doc().unwrap().selection.items.clone(), s.tool_id()), (want, "type"), "{from:?}");
    }
    click(&mut s, Point::new(200.0, 150.0), PLAIN);
    click(&mut s, Point::new(450.0, 450.0), CMD);
    assert!(s.doc().unwrap().selection.is_empty(), "a click there deselects");
    // The selected frame's out port, on its edge, and the rotate zone at its corner, over the other frame.
    click(&mut s, Point::new(200.0, 150.0), CMD);
    let to = Point::new(250.0, 290.0);
    drag_and_release(&mut s, Point::new(300.0, 186.0), to, CMD);
    assert_eq!(*doc(&s), *before, "a press on a port moves nothing");
    drag_and_release(&mut s, Point::new(310.0, 210.0), to, CMD);
    let d = doc(&s);
    assert!((corners(&s, a)[1] - corners(&s, a)[0]).y.abs() > 1.0, "the selected frame turned");
    assert_eq!(d.item(b), before.item(b));
    assert_eq!(s.tool_id(), "type");
}

#[test]
fn shift_adds_to_a_cmd_drag_and_keeps_it_straight_or_in_proportion() {
    let shift = Mods { shift: true, ..CMD };
    let mut s = new_document();
    let a = text_frame(&mut s, [100.0, 100.0, 300.0, 200.0], "First");
    let b = text_frame(&mut s, [100.0, 300.0, 300.0, 400.0], "Second");
    s.set_tool("type");
    click(&mut s, Point::new(200.0, 350.0), CMD);
    let (at, steps) = ([corners(&s, a)[0], corners(&s, b)[0]], undo_steps(&s));
    drag_and_release(&mut s, Point::new(200.0, 150.0), Point::new(260.0, 160.0), shift);
    let by = designcraft_geom::Vec2::new(60.0, 0.0);
    assert!(near(corners(&s, a)[0], at[0] + by) && near(corners(&s, b)[0], at[1] + by), "both move, and only across");
    assert_eq!((s.doc().unwrap().selection.items.clone(), undo_steps(&s)), (vec![b, a], steps + 1));

    let (mut s, id) = with_word_selected();
    let before = doc(&s);
    drag_and_release(&mut s, Point::new(300.0, 200.0), Point::new(240.0, 190.0), shift);
    let c = corners(&s, id);
    let size = c[2] - c[0];
    assert!(size != designcraft_geom::Vec2::new(200.0, 100.0) && (size.x / size.y - 2.0).abs() < 1e-6, "{size:?}");
    assert_eq!(doc(&s).stories, before.stories, "the text keeps its size");
}

/// The Type tool's cursor on a grid of points around and in the table.
fn cursors(s: &mut Session, mods: Mods) -> Vec<(Point, Cursor)> {
    let at = |i: i32, k: i32| Point::new(f64::from(90 + 3 * i), f64::from(90 + 3 * k));
    let points: Vec<Point> = (0..80).flat_map(|i| (0..40).map(move |k| at(i, k))).collect();
    let layout = s.layout();
    points.into_iter().map(|p| (p, s.cursor(layout.to_canvas(SpreadRef::Doc(0), p), mods, VIEW))).collect()
}

/// A text frame with a table and the caret in its first cell, and the Type tool.
fn with_table() -> (Session, ItemId) {
    let mut s = new_document();
    let id = text_frame(&mut s, [100.0, 100.0, 300.0, 300.0], "");
    s.set_tool("type");
    click(&mut s, Point::new(110.0, 110.0), PLAIN);
    run(&mut s, "table.insert", json!({"rows": 2, "cols": 2}));
    (s, id)
}

#[test]
fn a_cmd_drag_on_a_table_border_moves_the_frame() {
    let (mut s, id) = with_table();
    let at = cursors(&mut s, PLAIN).into_iter().find(|(p, c)| *c == Cursor::ResizeV && p.x > 110.0).expect("a row border").0;
    let before = doc(&s);
    let to = at + designcraft_geom::Vec2::new(0.0, 40.0);
    drag_and_release(&mut s, at, to, PLAIN);
    let resized = doc(&s);
    assert!(resized.stories != before.stories && resized.item(id) == before.item(id), "a plain drag resizes the row");
    run(&mut s, "edit.undo", json!({}));
    drag_and_release(&mut s, at, to, CMD);
    let moved = doc(&s);
    assert!(moved.stories == before.stories && moved.item(id) != before.item(id), "a Cmd-drag moves the frame");
}

#[test]
fn table_corners_borders_and_edges_work_in_a_group_unless_it_is_locked() {
    let (mut s, id) = with_table();
    let alone = cursors(&mut s, PLAIN);
    let parts: std::collections::HashSet<String> = alone.iter().map(|(_, c)| format!("{c:?}")).collect();
    for part in ["ResizeV", "ResizeH", "ResizeNwSe", "TableSelectS", "TableSelectE"] {
        assert!(parts.contains(part), "the grid of points reaches {part}: {parts:?}");
    }
    let other = text_frame(&mut s, [350.0, 100.0, 450.0, 200.0], "The other member");
    let group = run(&mut s, "object.group", json!({"ids": [id.0, other.0]}))["id"].clone();
    assert_eq!(cursors(&mut s, PLAIN), alone);
    run(&mut s, "object.lock", json!({"ids": [group]}));
    assert!(cursors(&mut s, PLAIN).iter().all(|(_, c)| *c == Cursor::Text));
}

#[test]
fn a_click_in_a_group_finds_the_text_frame_behind_another_member_and_converts_nothing() {
    let mut s = new_document();
    let text = text_frame(&mut s, [100.0, 100.0, 300.0, 200.0], "Behind");
    let cover = run(&mut s, "frame.create", json!({"rect": [150, 100, 400, 200]}))["id"].clone();
    run(&mut s, "object.group", json!({"ids": [text.0, cover]}));
    s.set_tool("type");
    let before = doc(&s);
    click(&mut s, Point::new(200.0, 150.0), PLAIN);
    assert_eq!(s.doc().unwrap().selection.text.and_then(|t| t.frame), Some(text));
    click(&mut s, Point::new(350.0, 150.0), PLAIN);
    assert!(s.doc().unwrap().selection.is_empty(), "a click on the empty member deselects");
    assert_eq!(*doc(&s), *before);
}

#[test]
fn with_the_preference_off_an_empty_frame_stays_as_it_is() {
    let mut s = new_document();
    let id = run(&mut s, "frame.create", json!({"rect": [100, 100, 300, 200]}))["id"].as_u64().unwrap();
    run(&mut s, "prefs.set", json!({"typeToolConvertsFrames": false}));
    run(&mut s, "selection.set", json!({"ids": [id]}));
    s.set_tool("type");
    let (before, selection, steps) = (doc(&s), s.doc().unwrap().selection.clone(), undo_steps(&s));
    let at = Point::new(200.0, 150.0);
    click(&mut s, at, PLAIN);
    // The second press of a double click.
    let c = s.layout().to_canvas(SpreadRef::Doc(0), at);
    s.pointer(&PointerEvent::new(PointerKind::Down, c.x, c.y).with_clicks(2), VIEW).unwrap();
    send(&mut s, PointerKind::Up, at, PLAIN, 0.0);
    for id_of in ["text.placeCaret", "text.extendTo"] {
        assert!(s.execute(id_of, &json!({"frame": id, "point": [200, 150]})).is_err(), "{id_of}");
    }
    assert_eq!(*doc(&s), *before);
    assert_eq!((&s.doc().unwrap().selection, undo_steps(&s)), (&selection, steps));
    // A drag from the same press still draws a text frame over it.
    drag_and_release(&mut s, at, Point::new(260.0, 190.0), PLAIN);
    let d = doc(&s);
    assert_eq!(d.item(ItemId(id)), before.item(ItemId(id)));
    assert_eq!(d.spreads[0].items.len(), before.spreads[0].items.len() + 1);
}
