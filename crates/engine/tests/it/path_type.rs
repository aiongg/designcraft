//! Type on a path: placing it with the tool, what refuses it, its marks and ports, threads and tables
//! through it, and deleting it.

use std::sync::Arc;

use designcraft_doc::{Content, Document, ItemId, PathType, SpreadRef, StoryId, TABLE_ANCHOR};
use designcraft_engine::{Session, SnapView, UiRequest, ViewInfo};
use designcraft_geom::{Affine, Point, warp::PathWarp};
use designcraft_tools::{Cursor, Mods, PointerEvent, PointerKind, ToolKey};
use serde_json::{Value, json};

const VIEW: ViewInfo = ViewInfo { snap: SnapView::OFF, ..ViewInfo::at_zoom(1.0) };

pub(crate) fn new_document() -> Session {
    let mut s = Session::new();
    s.execute("file.new", &json!({})).unwrap();
    s
}

pub(crate) fn run(s: &mut Session, id: &str, params: Value) -> Value {
    s.execute(id, &params).unwrap_or_else(|e| panic!("{id} {params}: {e}"))
}

fn made(s: &mut Session, id: &str, params: Value) -> ItemId {
    ItemId(run(s, id, params)["id"].as_u64().unwrap())
}

/// Selects `ids` and runs `id` on them; the object it made, or the first of them.
pub(crate) fn on(s: &mut Session, id: &str, ids: &[ItemId], extra: Value) -> ItemId {
    let ids: Vec<u64> = ids.iter().map(|id| id.0).collect();
    run(s, "selection.set", json!({"ids": ids}));
    ItemId(run(s, id, extra)["id"].as_u64().unwrap_or(ids[0]))
}

/// A horizontal line 400 pt long at height `y`.
pub(crate) fn line(s: &mut Session, y: f64) -> ItemId {
    made(s, "line.create", json!({"a": [100, y], "b": [500, y]}))
}

fn text_frame(s: &mut Session, y: f64, text: &str) -> ItemId {
    made(s, "frame.create", json!({"rect": [100, y, 400, y + 60.0], "content": "text", "text": text}))
}

pub(crate) fn empty_frame(s: &mut Session, y: f64) -> ItemId {
    made(s, "frame.create", json!({"rect": [100, y, 300, y + 100.0], "content": "unassigned"}))
}

pub(crate) fn doc(s: &Session) -> Arc<Document> {
    s.doc().unwrap().doc.clone()
}

pub(crate) fn undo_steps(s: &Session) -> usize {
    s.doc().unwrap().history.undo.len()
}

pub(crate) fn path_type(s: &Session, id: ItemId) -> Option<PathType> {
    doc(s).item(id)?.text_frame()?.options.path.clone()
}

fn frames(s: &Session, id: ItemId) -> Vec<ItemId> {
    let d = doc(s);
    d.story(d.item(id).unwrap().text_frame().unwrap().story).unwrap().frames.clone()
}

/// The path of `id` and the transform from its own space to the spread's.
fn path_of(s: &Session, id: ItemId) -> (PathWarp, Affine) {
    let d = doc(s);
    let it = d.item(id).unwrap();
    (PathWarp::new(&it.path.to_bezpath(), false), d.parent_xf(&d.find(id).unwrap()) * it.xf)
}

/// The point `distance` along the path of `id`, on the spread.
pub(crate) fn along(s: &Session, id: ItemId, distance: f64) -> Point {
    let (warp, xf) = path_of(s, id);
    xf * warp.at(distance).unwrap().0
}

fn send(s: &mut Session, kind: PointerKind, p: Point) {
    let c = s.layout().to_canvas(SpreadRef::Doc(0), p);
    s.pointer(&PointerEvent::new(kind, c.x, c.y), VIEW).unwrap();
}

/// A press at the first of `points`, drags through the others and a release at the last.
fn gesture(s: &mut Session, points: &[Point]) {
    send(s, PointerKind::Down, points[0]);
    for p in &points[1..] {
        send(s, PointerKind::Drag, *p);
    }
    send(s, PointerKind::Up, points[points.len() - 1]);
}

fn cursor(s: &mut Session, p: Point) -> Cursor {
    let c = s.layout().to_canvas(SpreadRef::Doc(0), p);
    s.cursor(c, Mods::default(), VIEW)
}

fn point(v: &Value) -> Point {
    Point::new(v[0].as_f64().unwrap(), v[1].as_f64().unwrap())
}

/// A click starts type at that point with the rest of the path; a drag, whichever way, confines it to
/// what the pointer passed, over the first point of a closed path too. Each is one undo step.
#[test]
fn a_click_or_drag_with_the_tool_sets_where_the_type_runs() {
    let mut s = new_document();
    let (open, closed) = (line(&mut s, 300.0), empty_frame(&mut s, 400.0));
    let length = path_of(&s, closed).0.length();
    let cases: [(ItemId, &[f64], f64, Option<f64>); 5] = [
        (open, &[100.0], 100.0, None),
        (open, &[80.0, 160.0, 240.0], 80.0, Some(240.0)),
        (open, &[240.0, 160.0, 80.0], 80.0, Some(240.0)),
        (closed, &[length - 50.0, length - 10.0, 30.0], length - 50.0, Some(30.0)),
        (closed, &[30.0, length - 10.0, length - 50.0], length - 50.0, Some(30.0)),
    ];
    for (id, distances, start, end) in cases {
        s.set_tool("typeOnPath");
        let (before, steps) = (doc(&s), undo_steps(&s));
        let points: Vec<Point> = distances.iter().map(|d| along(&s, id, *d)).collect();
        assert_eq!(cursor(&mut s, points[0]), Cursor::TextOnPath);
        gesture(&mut s, &points);
        let placed = path_type(&s, id).unwrap_or_else(|| panic!("{distances:?} placed no type"));
        assert!((placed.start - start).abs() < 0.01, "{distances:?}: {placed:?}");
        assert!(placed.end.is_some() == end.is_some() && placed.end.zip(end).is_none_or(|(a, b)| (a - b).abs() < 0.01), "{distances:?}: {placed:?}");
        assert_eq!((s.tool_id(), undo_steps(&s)), ("type", steps + 1));
        assert!(s.doc().unwrap().selection.text.is_some(), "typing goes into it");
        run(&mut s, "edit.undo", json!({}));
        assert_eq!(*doc(&s), *before);
    }
    // Escape during the drag leaves the path as it was.
    s.set_tool("typeOnPath");
    let (before, points) = (doc(&s), [along(&s, open, 80.0), along(&s, open, 200.0)]);
    send(&mut s, PointerKind::Down, points[0]);
    send(&mut s, PointerKind::Drag, points[1]);
    s.tool_key(ToolKey::Escape, Mods::default(), VIEW).unwrap();
    send(&mut s, PointerKind::Up, points[1]);
    assert_eq!(*doc(&s), *before);
}

/// On type that is on a path already the tool edits: a click puts the caret between the letters there.
#[test]
fn the_tool_edits_type_that_is_on_a_path() {
    let mut s = new_document();
    let id = line(&mut s, 300.0);
    let sid = StoryId(run(&mut s, "type.onPath", json!({"id": id.0, "text": "ABCDEFGHIJ"}))["story"].as_u64().unwrap());
    let cs = designcraft_compose::compose_story(&doc(&s), sid, &Default::default());
    let f = cs.frames[0].lines[0].glyphs.iter().find(|g| g.byte == 5).unwrap().x;
    s.set_tool("typeOnPath");
    let at = along(&s, id, f + 0.5);
    gesture(&mut s, &[at]);
    run(&mut s, "text.insert", json!({"text": "x"}));
    assert_eq!(doc(&s).story(sid).unwrap().text, "ABCDExFGHIJ");
}

/// What takes no type on its path: the command and the tool say the same reason, and neither changes
/// the document.
#[test]
fn objects_that_take_no_type_on_their_path_say_why() {
    let mut s = new_document();
    let (a, b) = (empty_frame(&mut s, 100.0), empty_frame(&mut s, 220.0));
    let compound = on(&mut s, "object.makeCompoundPath", &[a, b], json!({}));
    let text = text_frame(&mut s, 340.0, "Hello");
    let locked = line(&mut s, 440.0);
    on(&mut s, "object.lock", &[locked], json!({}));
    for (id, reason) in
        [(compound, designcraft_doc::path_type::COMPOUND_PATH), (text, "This object already holds text."), (locked, "This object is locked.")]
    {
        s.set_tool("selection");
        s.set_tool("typeOnPath");
        let (before, steps) = (doc(&s), undo_steps(&s));
        assert_eq!(s.execute("type.onPath", &json!({"id": id.0})).unwrap_err().to_string(), reason);
        let p = along(&s, id, 20.0);
        s.ui_requests.clear();
        send(&mut s, PointerKind::Move, p);
        let said = s.ui_requests.iter().any(|r| matches!(r, UiRequest::Status { text, .. } if text == reason));
        assert!(said, "hovering doesn't say: {reason}");
        assert_eq!(cursor(&mut s, p), Cursor::TextRefused, "{reason}");
        gesture(&mut s, &[p]);
        assert_eq!((*doc(&s) == *before, undo_steps(&s)), (true, steps), "{reason}");
    }
    // The pieces of the compound path take type again.
    on(&mut s, "object.releaseCompoundPath", &[compound], json!({}));
    run(&mut s, "type.onPath", json!({"id": compound.0}));
}

/// The marks stand on the path in a turned group as well, so what `type.pathMarks` reports is what a
/// drag from one bracket to the other places.
#[test]
fn marks_and_placing_agree_in_a_turned_group() {
    let mut s = new_document();
    let (id, other) = (line(&mut s, 300.0), empty_frame(&mut s, 400.0));
    let group = on(&mut s, "object.group", &[id, other], json!({}));
    on(&mut s, "transform.rotate", &[group], json!({"angle": 30}));
    for flip in [false, true] {
        run(&mut s, "type.onPath", json!({"id": id.0, "text": "Turned", "start": 120, "end": 250, "flip": flip}));
        let marks = run(&mut s, "type.pathMarks", json!({"id": id.0}));
        let distance = |along: f64| if flip { 400.0 - along } else { along };
        for (mark, at) in [("startPoint", 120.0), ("centrePoint", 185.0), ("endPoint", 250.0)] {
            assert!(point(&marks[mark]).distance(along(&s, id, distance(at))) < 0.01, "flip {flip}, {mark}: {marks}");
        }
        if !flip {
            let placed = run(&mut s, "type.pathPlace", json!({"id": id.0, "from": marks["startPoint"], "to": marks["endPoint"]}));
            assert!((placed["start"].as_f64().unwrap() - 120.0).abs() < 0.01 && (placed["end"].as_f64().unwrap() - 250.0).abs() < 0.01, "{placed}");
        }
        run(&mut s, "type.pathOptions", json!({"id": id.0, "delete": true}));
    }
}

/// The ports stand beside the brackets and move with them; a thread from the out port takes the
/// overset text on into a frame.
#[test]
fn the_ports_follow_the_brackets_and_thread() {
    let mut s = new_document();
    let (id, next) = (line(&mut s, 300.0), text_frame(&mut s, 400.0, ""));
    run(&mut s, "type.onPath", json!({"id": id.0, "text": "Words that go on along the line. ".repeat(5), "start": 60, "end": 300}));
    let overset = |s: &mut Session| !run(s, "story.get", json!({"frame": id.0}))["overset"].is_null();
    assert!(overset(&mut s));
    run(&mut s, "selection.set", json!({"ids": [id.0]}));
    let out_port = |s: &mut Session| {
        let marks = run(s, "type.pathMarks", json!({}));
        for (port, bracket) in [("inPort", "startPoint"), ("outPort", "endPoint")] {
            assert!(point(&marks[port]).distance(point(&marks[bracket])) < 20.0, "{marks}");
        }
        point(&marks["outPort"])
    };
    let port = out_port(&mut s);
    s.set_tool("selection");
    gesture(&mut s, &[port]);
    gesture(&mut s, &[Point::new(250.0, 430.0)]);
    assert_eq!(frames(&s, id), [id, next]);
    assert!(!overset(&mut s));
    let shown = |s: &Session| {
        let d = doc(s);
        let sid = d.item(id).unwrap().text_frame().unwrap().story;
        designcraft_compose::compose_story(&d, sid, &Default::default()).frame(next).unwrap().range.clone()
    };
    let before = shown(&s);
    run(&mut s, "type.pathOptions", json!({"id": id.0, "end": 200}));
    assert!(shown(&s).start < before.start, "more text goes on into the frame");
    run(&mut s, "selection.set", json!({"ids": [id.0]}));
    assert!((port.x - out_port(&mut s).x - 100.0).abs() < 0.01, "the port went back with the bracket");
}

/// A thread that reaches an empty open path sets the text on it, one that reaches an empty closed
/// shape sets it inside, and a compound path is refused.
#[test]
fn a_thread_puts_type_on_an_empty_open_path() {
    let mut s = new_document();
    let (from, open, shape) = (text_frame(&mut s, 100.0, &"Words flow on. ".repeat(60)), line(&mut s, 300.0), empty_frame(&mut s, 400.0));
    let steps = undo_steps(&s);
    run(&mut s, "text.thread", json!({"from": from.0, "to": open.0}));
    run(&mut s, "text.thread", json!({"from": open.0, "to": shape.0}));
    assert_eq!(undo_steps(&s), steps + 2);
    assert_eq!(path_type(&s, open), Some(PathType::default()));
    assert_eq!(path_type(&s, shape), None);
    assert_eq!(frames(&s, from), [from, open, shape]);
    let (a, b) = (empty_frame(&mut s, 520.0), empty_frame(&mut s, 640.0));
    let compound = on(&mut s, "object.makeCompoundPath", &[a, b], json!({}));
    let refused = s.execute("text.thread", &json!({"from": shape.0, "to": compound.0})).unwrap_err().to_string();
    assert_eq!(refused, designcraft_doc::path_type::COMPOUND_PATH);
}

/// Deleting type from a path in the middle of a thread leaves its text to the other frames; the type
/// of a path that is alone in its story goes with the story. One undo step brings back all of it.
#[test]
fn deleting_type_from_paths_keeps_the_text_other_frames_hold() {
    let mut s = new_document();
    let (first, middle, last) = (text_frame(&mut s, 100.0, &"Words flow on. ".repeat(60)), line(&mut s, 300.0), text_frame(&mut s, 400.0, ""));
    run(&mut s, "text.thread", json!({"from": first.0, "to": middle.0}));
    run(&mut s, "text.thread", json!({"from": middle.0, "to": last.0}));
    let alone = line(&mut s, 500.0);
    let gone = StoryId(run(&mut s, "type.onPath", json!({"id": alone.0, "text": "Alone"}))["story"].as_u64().unwrap());
    let kept = doc(&s).item(first).unwrap().text_frame().unwrap().story;
    let (before, steps) = (doc(&s), undo_steps(&s));
    // The plain frame in the selection is passed over.
    run(&mut s, "selection.set", json!({"ids": [middle.0, alone.0, first.0]}));
    run(&mut s, "type.pathOptions", json!({"delete": true}));
    let d = doc(&s);
    d.check().unwrap();
    assert_eq!(frames(&s, first), [first, last]);
    assert_eq!(d.story(kept).unwrap().text, before.story(kept).unwrap().text);
    assert!(d.story(gone).is_none());
    assert!([middle, alone].iter().all(|id| matches!(d.item(*id).unwrap().content, Content::Unassigned)));
    assert_eq!((s.doc().unwrap().selection.items.len(), undo_steps(&s)), (3, steps + 1));
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(*doc(&s), *before);
    // A locked object keeps its type, and nothing else is deleted either.
    on(&mut s, "object.lock", &[alone], json!({}));
    let locked = doc(&s);
    run(&mut s, "selection.set", json!({"ids": [middle.0, alone.0]}));
    assert!(s.execute("type.pathOptions", &json!({"delete": true})).is_err());
    assert_eq!(*doc(&s), *locked);
}

/// A story that runs through a path and a frame takes a table where the caret is in the frame, not
/// where it is on the path.
#[test]
fn a_table_goes_in_beside_a_path_in_the_thread_but_not_on_it() {
    let mut s = new_document();
    let (path, frame) = (line(&mut s, 300.0), text_frame(&mut s, 400.0, ""));
    run(&mut s, "type.onPath", json!({"id": path.0, "text": "Words that go on along the line. ".repeat(4)}));
    run(&mut s, "text.thread", json!({"from": path.0, "to": frame.0}));
    let on_path = along(&s, path, 100.0);
    run(&mut s, "text.placeCaret", json!({"frame": path.0, "point": [on_path.x, on_path.y]}));
    let before = doc(&s);
    assert!(s.execute("table.insert", &json!({"rows": 1, "cols": 2})).is_err());
    assert_eq!(*doc(&s), *before);
    run(&mut s, "text.placeCaret", json!({"frame": frame.0, "point": [110, 405]}));
    run(&mut s, "table.insert", json!({"rows": 1, "cols": 2}));
    let d = doc(&s);
    d.check().unwrap();
    let story = d.story(d.item(path).unwrap().text_frame().unwrap().story).unwrap();
    assert!(story.text.contains(TABLE_ANCHOR));
    let cs = designcraft_compose::compose_story(&d, story.id, &Default::default());
    assert!(cs.frame(path).unwrap().tables.is_empty() && !cs.frame(frame).unwrap().tables.is_empty());
}

/// The effect, the side of the stroke and the spacing: each change is one undo step, a value that
/// means nothing changes nothing, and a saved document keeps them.
#[test]
fn the_effect_side_and_spacing_are_set_undone_and_saved() {
    let mut s = new_document();
    let id = line(&mut s, 300.0);
    run(&mut s, "type.onPath", json!({"id": id.0, "text": "Along the line"}));
    let default = path_type(&s, id).unwrap();
    let steps = undo_steps(&s);
    for (key, value) in [("effect", "twirl"), ("toPath", "left"), ("spacing", "wide")] {
        let said = s.execute("type.pathOptions", &json!({"id": id.0, key: value})).unwrap_err().to_string();
        assert!(said.contains(key), "{said}");
    }
    assert_eq!((path_type(&s, id).unwrap(), undo_steps(&s)), (default.clone(), steps));
    let state = run(&mut s, "type.pathOptions", json!({"id": id.0, "effect": "gravity", "toPath": "top", "spacing": 5}));
    assert_eq!((&state["effect"], &state["toPath"], &state["spacing"]), (&json!("gravity"), &json!("top"), &json!(5.0)));
    assert_eq!(undo_steps(&s), steps + 1);
    // The other options stay when one is set.
    let state = run(&mut s, "type.pathOptions", json!({"id": id.0, "spacing": 150}));
    assert_eq!((&state["effect"], &state["toPath"], &state["spacing"]), (&json!("gravity"), &json!("top"), &json!(PathType::MAX_SPACING)));
    let saved = serde_json::to_value(&*doc(&s)).unwrap();
    assert_eq!(serde_json::from_value::<Document>(saved).unwrap().item(id).unwrap().text_frame().unwrap().options.path, path_type(&s, id));
    run(&mut s, "edit.undo", json!({}));
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(path_type(&s, id), Some(default));
}

/// On an arch with a thick stroke in a turned group, a click on a letter puts the caret at it under
/// every effect.
#[test]
fn a_click_on_a_letter_finds_it_under_every_effect() {
    let mut s = new_document();
    let arch = json!({"anchors": [{"p": [100, 400], "out": [100, 250]}, {"p": [300, 200], "in": [200, 200], "out": [400, 200]}, {"p": [500, 400], "in": [500, 250]}]});
    let (id, other) = (made(&mut s, "path.create", arch), empty_frame(&mut s, 450.0));
    run(&mut s, "object.stroke", json!({"ids": [id.0], "weight": 12}));
    run(&mut s, "type.onPath", json!({"id": id.0, "text": "AAAA BBBB CCCC DDDD EEEE FFFF GGGG", "start": 220}));
    let group = on(&mut s, "object.group", &[id, other], json!({}));
    on(&mut s, "transform.rotate", &[group], json!({"angle": 30}));
    let sid = doc(&s).item(id).unwrap().text_frame().unwrap().story;
    for (effect, flip) in ["rainbow", "skew", "ribbon3d", "stairStep", "gravity"].into_iter().flat_map(|e| [(e, false), (e, true)]) {
        run(&mut s, "type.pathOptions", json!({"id": id.0, "effect": effect, "flip": flip, "toPath": "top", "spacing": 2}));
        let (d, xf) = (doc(&s), path_of(&s, id).1);
        let it = d.item(id).unwrap();
        assert!(it.stroke.drawn_weight() > 10.0);
        let cs = designcraft_compose::compose_story(&d, sid, &Default::default());
        let map = designcraft_compose::PathTextMap::new(it, &cs.frames[0]).unwrap();
        let l = &cs.frames[0].lines[0];
        for byte in [1, 10, 20, 30] {
            let g = l.glyphs.iter().find(|g| g.byte == byte).unwrap();
            let p = xf * map.to_path(Point::new(g.x + g.adv * 0.3, l.baseline - l.ascent / 2.0));
            let r = run(&mut s, "text.placeCaret", json!({"frame": id.0, "point": [p.x, p.y]}));
            assert_eq!(r["pos"], byte, "{effect}, flip {flip}: {r}");
        }
    }
}
