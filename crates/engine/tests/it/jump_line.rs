//! Jump lines: `text.jumpLine` sets a frame with a page-number marker at the edge of a threaded frame.
use std::sync::Arc;

use designcraft_doc::{Document, ItemId, NEXT_PAGE_NUMBER, PREV_PAGE_NUMBER};
use designcraft_engine::Session;
use designcraft_geom::Rect;
use serde_json::{Value, json};

fn doc(s: &Session) -> Arc<Document> {
    s.doc().unwrap().doc.clone()
}

fn frame(s: &mut Session, page: usize, rect: [f64; 4]) -> u64 {
    let r = s.execute("frame.create", &json!({"spread": page, "rect": rect, "content": "text", "caret": false})).unwrap();
    r["id"].as_u64().unwrap()
}

/// Two threaded frames on two pages, and one that stands alone. The first is at `rect`.
fn threaded(rect: [f64; 4]) -> (Session, [u64; 3]) {
    let mut s = Session::new();
    s.execute("file.new", &json!({"pages": 2, "facingPages": false, "width": 612, "height": 792})).unwrap();
    let ids = [frame(&mut s, 0, rect), frame(&mut s, 1, rect), frame(&mut s, 1, [300.0, 500.0, 400.0, 600.0])];
    s.execute("text.thread", &json!({"from": ids[0], "to": ids[1]})).unwrap();
    (s, ids)
}

fn bounds(d: &Document, id: u64) -> Rect {
    d.item(ItemId(id)).unwrap().bounds()
}

#[test]
fn a_jump_line_touches_its_frame_and_fits_its_text() {
    let height = 792.0;
    for rect in [[60.0, 100.0, 260.0, 400.0], [60.0, 0.0, 260.0, height]] {
        let (mut s, [first, last, _]) = threaded(rect);
        for (kind, frame, marker) in [("on", first, NEXT_PAGE_NUMBER), ("from", last, PREV_PAGE_NUMBER)] {
            s.execute("selection.set", &json!({"ids": [frame]})).unwrap();
            let steps = s.doc().unwrap().history.undo.len();
            let r = s.execute("text.jumpLine", &json!({"kind": kind})).unwrap();
            let id = r["id"].as_u64().unwrap();
            let d = doc(&s);
            d.check().unwrap();
            assert_eq!(s.doc().unwrap().history.undo.len(), steps + 1);
            assert_eq!(s.doc().unwrap().selection.items, [ItemId(id)]);
            let story = d.story(d.item(ItemId(id)).unwrap().text_frame().unwrap().story).unwrap();
            assert_eq!((story.frames.len(), story.text.ends_with(marker)), (1, true));
            assert!(designcraft_compose::compose_story(&d, story.id, &Default::default()).overset_at.is_none());

            let (line, tracked) = (bounds(&d, id), bounds(&d, frame));
            assert!(line.width() <= tracked.width() + 1e-6 && line.y0 >= 0.0 && line.y1 <= height + 1e-6, "{kind}: {line:?}");
            let (edge, side) = if kind == "on" { (line.y0 - tracked.y1, line.x1 - tracked.x1) } else { (line.y1 - tracked.y0, line.x0 - tracked.x0) };
            assert!(side.abs() < 1e-6, "{kind}: at the frame's side");
            let room = tracked.height() < height;
            assert_eq!(edge.abs() < 1e-6, room, "{kind}: outside the frame where the page has room");
            assert!(room || (line.y0 >= tracked.y0 && line.y1 <= tracked.y1), "{kind}: else inside it");
        }
    }
}

#[test]
fn a_jump_line_needs_a_frame_its_story_goes_on_from_or_comes_to() {
    let (mut s, [first, last, alone]) = threaded([60.0, 100.0, 260.0, 400.0]);
    s.execute("edit.deselectAll", &json!({})).unwrap();
    let before = doc(&s);
    let refused = |s: &mut Session, p: Value, why: &str| {
        let e = s.execute("text.jumpLine", &p).unwrap_err().to_string();
        assert!(e.contains(why), "{p}: {e}");
    };
    refused(&mut s, json!({"frame": first}), "kind must be on or from");
    refused(&mut s, json!({"kind": "x", "frame": first}), "kind must be on or from");
    refused(&mut s, json!({"kind": "on"}), "select a text frame");
    refused(&mut s, json!({"kind": "on", "frame": alone}), "not threaded to another frame");
    refused(&mut s, json!({"kind": "on", "frame": last}), "no frame follows this one");
    refused(&mut s, json!({"kind": "from", "frame": first}), "no frame comes before this one");
    assert!(Arc::ptr_eq(&before, &doc(&s)));
    let layer = before.item(ItemId(first)).unwrap().layer.0;
    s.execute("layer.set", &json!({"id": layer, "locked": true})).unwrap();
    refused(&mut s, json!({"kind": "on", "frame": first}), "locked or hidden");
}
