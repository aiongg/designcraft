//! Text files in the place cursor: what a drop changes, what it refuses, how it flows on, and what
//! undo puts back in the cursor.
use std::sync::Arc;

use designcraft_doc::{Document, ItemId, SpreadRef, StoryId};
use designcraft_engine::{Session, ViewInfo};
use designcraft_geom::Point;
use designcraft_tools::{Mods, PointerEvent, PointerKind, SnapView, thread::port_center};
use serde_json::{Value, json};

const WORDS: &str = "Placed text runs from one frame into the next until it ends. ";

fn session(params: Value) -> Session {
    let mut s = Session::new();
    s.execute("file.new", &params).unwrap();
    s
}

fn doc(s: &Session) -> Arc<Document> {
    s.doc().unwrap().doc.clone()
}

fn steps(s: &Session) -> usize {
    s.doc().unwrap().history.undo.len()
}

fn load(s: &mut Session, name: &str, text: &str) {
    let file = json!({"base64": designcraft_engine::cmd::base64_encode(text.as_bytes()), "name": name});
    s.execute("place.load", &json!({"files": [file], "append": true})).unwrap();
}

/// The names of the items in the cursor, the current one first.
fn loaded(s: &Session) -> Vec<String> {
    let d = doc(s);
    s.loaded.iter().chain(&s.loaded_queue).map(|item| item.name(&d).to_owned()).collect()
}

fn frame(s: &mut Session, params: Value) -> u64 {
    s.execute("frame.create", &params).unwrap()["id"].as_u64().unwrap()
}

#[test]
fn a_loaded_file_changes_nothing_until_it_is_placed_and_undo_loads_it_again() {
    let mut s = session(json!({"pages": 2, "facingPages": false}));
    let before = doc(&s);
    let file = json!({"base64": designcraft_engine::cmd::base64_encode(WORDS.as_bytes()), "name": "one.txt", "loadCursor": true});
    assert_eq!(s.execute("file.place", &file).unwrap()["loaded"], true);
    load(&mut s, "two.txt", "Second file");
    assert!(Arc::ptr_eq(&before, &doc(&s)));
    assert_eq!((steps(&s), s.tool_id()), (0, "placeGun"));

    for y in [100, 300] {
        s.execute("place.drop", &json!({"x": 100, "y": y})).unwrap();
    }
    assert_eq!((steps(&s), loaded(&s).len(), doc(&s).stories.len()), (2, 0, 2));

    s.execute("edit.undo", &json!({})).unwrap();
    assert_eq!(loaded(&s), ["two.txt"]);
    s.execute("edit.undo", &json!({})).unwrap();
    assert_eq!(loaded(&s), ["one.txt", "two.txt"]);
    assert!(doc(&s).stories.is_empty());
    s.execute("edit.redo", &json!({})).unwrap();
    assert_eq!(loaded(&s), ["two.txt"], "a redone placement takes its text out of the cursor");
    s.execute("place.drop", &json!({"x": 100, "y": 400})).unwrap();
    s.execute("edit.undo", &json!({})).unwrap();
    assert_eq!(loaded(&s), ["two.txt"]);

    // Escape leaves the document alone.
    let before = doc(&s);
    s.execute("place.skip", &json!({})).unwrap();
    assert!(loaded(&s).is_empty() && Arc::ptr_eq(&before, &doc(&s)));
}

#[test]
fn text_goes_only_into_empty_open_frames_and_starts_at_the_head_of_their_thread() {
    let mut s = session(json!({"pages": 1, "facingPages": false}));
    let empty = json!({"rect": [50, 50, 150, 90], "content": "text", "caret": false});
    let (a, b) = (frame(&mut s, empty.clone()), frame(&mut s, json!({"rect": [50, 100, 150, 140], "content": "text", "caret": false})));
    s.execute("text.thread", &json!({"from": a, "to": b})).unwrap();
    let filled = frame(&mut s, json!({"rect": [200, 50, 300, 90], "content": "text", "text": "Taken", "caret": false}));
    let graphic = frame(&mut s, json!({"rect": [200, 100, 300, 140], "content": "graphic"}));
    let picture = r#"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10"><rect width="10" height="10"/></svg>"#;
    let picture = designcraft_engine::cmd::base64_encode(picture.as_bytes());
    s.execute("file.place", &json!({"base64": picture, "name": "picture.svg", "frame": graphic})).unwrap();
    let locked = frame(&mut s, json!({"rect": [200, 150, 300, 190], "content": "text", "caret": false}));
    s.execute("object.lock", &json!({"ids": [locked]})).unwrap();

    load(&mut s, "file.txt", &WORDS.repeat(40));
    let (before, count) = (doc(&s), steps(&s));
    for (drop, why) in [
        (json!({"frame": filled}), "already holds text"),
        (json!({"frame": graphic}), "holds a graphic"),
        (json!({"frame": locked}), "is locked"),
        (json!({"frame": 999_999}), "no such frame"),
        (json!({"frame": a, "flow": "sideways"}), "unknown flow"),
        (json!({"frame": a, "flow": "fixed", "autoflow": true}), "autoflow and flow disagree"),
        (json!({"x": 10, "y": 10, "spread": 99}), "no such spread"),
    ] {
        let e = s.execute("place.drop", &drop).unwrap_err().to_string();
        assert!(e.contains(why), "{drop}: {e}");
    }
    assert!(Arc::ptr_eq(&before, &doc(&s)));
    assert_eq!((steps(&s), loaded(&s).len()), (count, 1));

    let r = s.execute("place.drop", &json!({"frame": b})).unwrap();
    assert_eq!((&r["frames"], &r["fromFirstFrame"], &r["overset"]), (&json!([a, b]), &json!(true), &json!(true)));
    let d = doc(&s);
    d.check().unwrap();
    assert!(d.story(StoryId(r["story"].as_u64().unwrap())).unwrap().text.starts_with(WORDS.trim_end()));
}

#[test]
fn semi_autoflow_loads_the_rest_until_none_is_left() {
    let mut s = session(json!({"pages": 4, "facingPages": false}));
    load(&mut s, "long.txt", &WORDS.repeat(30));
    load(&mut s, "next.txt", "Next");
    let mut stories = Vec::new();
    while loaded(&s).first().is_some_and(|name| name == "long.txt") {
        let n = stories.len();
        assert!(n < 40, "the cursor empties");
        let r = s.execute("place.drop", &json!({"spread": n % 4, "rect": [60, 60, 360, 180], "flow": "semi"})).unwrap();
        assert_eq!(r["pagesAdded"], 0);
        stories.push(r["story"].clone());
    }
    let (d, count) = (doc(&s), stories.len());
    assert!(count > 2 && stories.iter().all(|st| *st == stories[0]), "one story, one frame a click");
    assert_eq!(d.story(StoryId(stories[0].as_u64().unwrap())).unwrap().frames.len(), count);
    assert_eq!((d.page_count(), steps(&s), loaded(&s)), (4, count, vec!["next.txt".to_owned()]));

    // Back to the whole file, and on again.
    for _ in 0..count {
        s.execute("edit.undo", &json!({})).unwrap();
        assert_eq!(loaded(&s), ["long.txt", "next.txt"]);
    }
    assert!(doc(&s).stories.is_empty());
    let r = s.execute("place.drop", &json!({"x": 100, "y": 100, "flow": "auto"})).unwrap();
    assert_eq!((&r["overset"], loaded(&s)), (&json!(false), vec!["next.txt".to_owned()]));
}

/// The Selection tool's load from an out port ends when the frame it adds takes the last of the text.
#[test]
fn semi_autoflow_from_a_port_ends_with_the_text() {
    let mut s = session(json!({"pages": 1, "facingPages": false}));
    let text = json!({"rect": [60, 60, 260, 100], "content": "text", "text": WORDS.repeat(12), "caret": false});
    let id = ItemId(frame(&mut s, text));
    s.execute("tool.select", &json!({"tool": "selection"})).unwrap();
    s.execute("selection.set", &json!({"ids": [id.0]})).unwrap();
    let view = ViewInfo { snap: SnapView::OFF, ..ViewInfo::at_zoom(1.0) };
    let alt = Mods { alt: true, ..Mods::default() };
    let port = port_center(&doc(&s), &s.layout(), id, true, 1.0).unwrap();
    let at = |s: &Session, y: f64| s.layout().to_canvas(SpreadRef::Doc(0), Point::new(100.0, y));
    let gesture = |s: &mut Session, from: Point, to: Point| {
        for (kind, p) in [(PointerKind::Down, from), (PointerKind::Drag, to), (PointerKind::Up, to)] {
            s.pointer(&PointerEvent::new(kind, p.x, p.y).with_mods(alt), view).unwrap();
        }
    };
    gesture(&mut s, port, port);
    let (a, b) = (at(&s, 120.0), at(&s, 160.0));
    gesture(&mut s, a, Point::new(b.x + 200.0, b.y));
    assert!(s.loaded_text().is_some(), "more text is left");
    let (a, b) = (at(&s, 200.0), at(&s, 700.0));
    gesture(&mut s, a, Point::new(b.x + 300.0, b.y));
    let d = doc(&s);
    assert_eq!(d.story(d.item(id).unwrap().text_frame().unwrap().story).unwrap().frames.len(), 3);
    assert!(s.loaded_text().is_none());
}

/// The cursor shows that a click snaps exactly where the frame it makes starts on the line: not at a
/// line down the page, which gives way to the column's width, nor over an object.
#[test]
fn the_snap_sign_shows_where_a_new_frame_starts_on_a_line() {
    let mut s = session(json!({"pages": 1, "facingPages": false}));
    s.execute("guide.add", &json!({"orientation": "horizontal", "position": 200})).unwrap();
    s.execute("guide.add", &json!({"orientation": "vertical", "position": 150})).unwrap();
    let id = frame(&mut s, json!({"rect": [400, 60, 500, 120], "content": "text", "text": WORDS.repeat(30), "caret": false}));
    frame(&mut s, json!({"rect": [250, 500, 350, 600], "content": "graphic"}));
    let view = ViewInfo { snap: SnapView::FACTORY, ..ViewInfo::at_zoom(1.0) };
    let cases = [
        ("near the guide across", (100.0, 202.0), true),
        ("on it", (100.0, 200.0), true),
        ("near the guide down", (152.0, 340.0), false),
        ("on it", (150.0, 340.0), false),
        ("near both", (152.0, 202.0), true),
        ("near none", (100.0, 340.0), false),
        ("in the middle of an object", (300.0, 550.0), false),
        ("in the middle of the text's own frame", (450.0, 90.0), false),
    ];
    let signs = |s: &mut Session, from: &str| {
        for (what, (x, y), snaps) in cases {
            let p = s.layout().to_canvas(SpreadRef::Doc(0), Point::new(x, y));
            assert_eq!(s.loaded_text_look(p, view).snaps, snaps, "{from}, {what}");
        }
    };
    s.execute("tool.select", &json!({"tool": "selection"})).unwrap();
    s.execute("selection.set", &json!({"ids": [id]})).unwrap();
    let port = port_center(&doc(&s), &s.layout(), ItemId(id), true, 1.0).unwrap();
    for kind in [PointerKind::Down, PointerKind::Up] {
        s.pointer(&PointerEvent::new(kind, port.x, port.y), view).unwrap();
    }
    assert!(s.loaded_text().is_some());
    signs(&mut s, "from a port");
    s.tool_key(designcraft_tools::ToolKey::Escape, Mods::default(), view).unwrap();

    load(&mut s, "file.txt", WORDS);
    signs(&mut s, "a file");
    let p = s.layout().to_canvas(SpreadRef::Doc(0), Point::new(152.0, 202.0));
    for kind in [PointerKind::Down, PointerKind::Up] {
        s.pointer(&PointerEvent::new(kind, p.x, p.y), view).unwrap();
    }
    let d = doc(&s);
    let made = d.spreads[0].items.iter().map(|it| it.bounds()).find(|b| (b.y0 - 200.0).abs() < 1e-6).expect("a frame that starts on the guide");
    assert!(made.x0 < 100.0, "as wide as its column: {made:?}");
}

/// Parent A gets an empty text frame of three columns on each of its pages.
fn add_parent_frames(s: &mut Session) {
    let pages: Vec<_> = doc(s).parents[0].pages.iter().map(|p| p.margin_rect().inset(-40.0)).collect();
    for r in pages {
        let spread = json!({"kind": "parent", "index": 0});
        let id = frame(s, json!({"spread": spread, "rect": [r.x0, r.y0, r.x1, r.y1], "content": "text", "caret": false}));
        s.execute("object.textFrameOptions", &json!({"ids": [id], "columns": 3})).unwrap();
    }
}

#[test]
fn a_click_on_a_parents_text_frame_flows_through_the_parents_frames() {
    for facing in [false, true] {
        let mut s = session(json!({"pages": 2, "facingPages": facing}));
        add_parent_frames(&mut s);
        let before = doc(&s);
        let page = before.page(0).unwrap().bounds();
        let click = |flow: &str| json!({"spread": 0, "x": page.center().x, "y": page.center().y, "flow": flow});

        load(&mut s, "long.txt", &WORDS.repeat(1000));
        let r = s.execute("place.drop", &click("auto")).unwrap();
        let d = doc(&s);
        d.check().unwrap();
        assert!(r["pagesAdded"].as_u64().unwrap() > 0 && r["overset"] == false, "{facing}: {r}");
        let frames = &d.story(StoryId(r["story"].as_u64().unwrap())).unwrap().frames;
        assert_eq!(frames.len(), d.page_count());
        for (page, f) in frames.iter().enumerate() {
            let it = d.item(*f).unwrap();
            assert_eq!(d.page_of_item(*f), Some(page));
            assert_eq!(it.text_frame().unwrap().options.columns, 3, "{facing}: page {page}");
            assert!(d.page(page).unwrap().overridden.contains(&it.overrides.unwrap()), "{facing}: page {page} hides the parent's frame");
        }
        s.execute("edit.undo", &json!({})).unwrap();
        assert_eq!(*doc(&s), *before);

        // Text for one page: the next page shows the parent's frame as before.
        s.execute("place.cancel", &json!({})).unwrap();
        load(&mut s, "short.txt", WORDS);
        let r = s.execute("place.drop", &click("auto")).unwrap();
        assert_eq!((r["frames"].as_array().unwrap().len(), r["pagesAdded"].as_u64()), (1, Some(0)));
        assert_eq!(doc(&s).page(1).unwrap().overridden, before.page(1).unwrap().overridden);
    }
}

#[test]
fn odd_files_and_far_places_do_no_harm() {
    for text in ["", "\n\n\n", "\u{E000}\u{E007}\u{E010}\u{E1FF}", "\u{FEFF}"] {
        for flow in ["manual", "semi", "auto", "fixed"] {
            let mut s = session(json!({"pages": 1}));
            load(&mut s, "odd.txt", text);
            s.execute("place.drop", &json!({"x": 100, "y": 100, "flow": flow})).unwrap();
            let d = doc(&s);
            d.check().unwrap();
            assert!(d.page_count() == 1 && loaded(&s).is_empty(), "{text:?} {flow}");
        }
    }
    let mut s = session(json!({"pages": 1}));
    load(&mut s, "far.txt", WORDS);
    let rects = [json!([null, 0, 10, 10]), json!([1e308, 1e308, -1e308, -1e308]), json!([0, 0, 0, 0]), json!("rect")];
    for drop in rects.into_iter().map(|r| json!({"rect": r})).chain([json!({"x": 1e308, "y": -1e308})]) {
        // Refused or placed: the document stays sound either way.
        let _ = s.execute("place.drop", &drop);
        doc(&s).check().unwrap();
        load(&mut s, "far.txt", WORDS);
    }
}
