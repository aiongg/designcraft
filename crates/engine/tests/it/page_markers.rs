//! Next and Previous Page Number through the commands: which frame a jump line follows, that its
//! number follows every edit, and what `story.pageMarkers` reports.
use designcraft_doc::story::{NEXT_PAGE_NUMBER, PAGE_NUMBER, PREV_PAGE_NUMBER};
use designcraft_doc::{Cell, ParaFormat, StoryId, Table};
use designcraft_engine::Session;
use serde_json::{Value, json};

/// A text frame: its id and its story's.
#[derive(Clone, Copy)]
struct Frame {
    id: u64,
    story: u64,
}

fn session(pages: usize) -> Session {
    let mut s = Session::new();
    s.execute("file.new", &json!({"pages": pages, "facingPages": false})).unwrap();
    s
}

fn frame(s: &mut Session, spread: Value, rect: [f64; 4], text: &str) -> Frame {
    let p = json!({"spread": spread, "rect": rect, "content": "text", "text": text, "caret": false});
    let r = s.execute("frame.create", &p).unwrap();
    Frame { id: r["id"].as_u64().unwrap(), story: r["story"].as_u64().unwrap() }
}

fn markers(s: &mut Session, p: Value) -> Vec<Value> {
    s.execute("story.pageMarkers", &p).unwrap()["markers"].as_array().unwrap().clone()
}

/// What the only marker of a frame's story shows, and the frame it follows.
fn shown(s: &mut Session, f: Frame) -> (String, Option<u64>) {
    let all = markers(s, json!({"story": f.story}));
    assert_eq!(all.len(), 1, "{all:?}");
    assert_eq!(all[0]["frame"], f.id);
    (all[0]["text"].as_str().unwrap().to_owned(), all[0]["tracked"].as_u64())
}

fn undo(s: &mut Session) {
    s.execute("edit.undo", &json!({})).unwrap();
}

/// A story on pages 1, 3 and 5 of a five-page document of single pages, a "Continued on" line
/// at the foot of its first frame and a "Continued from" line on top of its last.
struct Jump {
    s: Session,
    thread: [Frame; 3],
    on: Frame,
    from: Frame,
}

fn jump() -> Jump {
    let mut s = session(5);
    let mut at = |spread: usize, text: &str| frame(&mut s, json!(spread), [72.0, 72.0, 300.0, 200.0], text);
    let thread = [at(0, &"Lorem ipsum dolor sit amet. ".repeat(90)), at(2, ""), at(4, "")];
    s.execute("text.thread", &json!({"from": thread[0].id, "to": thread[1].id})).unwrap();
    s.execute("text.thread", &json!({"from": thread[1].id, "to": thread[2].id})).unwrap();
    let on = frame(&mut s, json!(0), [72.0, 200.0, 300.0, 220.0], &format!("Continued on page {NEXT_PAGE_NUMBER}"));
    let from = frame(&mut s, json!(4), [72.0, 52.0, 300.0, 72.0], &format!("Continued from page {PREV_PAGE_NUMBER}"));
    Jump { s, thread, on, from }
}

#[test]
fn a_jump_line_shows_the_page_its_thread_goes_on_to_or_comes_from() {
    let Jump { mut s, thread: [a, b, c], on, from } = jump();
    assert_eq!(shown(&mut s, on), ("3".into(), Some(a.id)));
    assert_eq!(shown(&mut s, from), ("3".into(), Some(c.id)));
    // At the ends of the thread there is no page to name.
    let last = frame(&mut s, json!(4), [72.0, 200.0, 300.0, 220.0], &NEXT_PAGE_NUMBER.to_string());
    let first = frame(&mut s, json!(0), [72.0, 52.0, 300.0, 72.0], &PREV_PAGE_NUMBER.to_string());
    assert_eq!(shown(&mut s, last), (String::new(), Some(c.id)));
    assert_eq!(shown(&mut s, first), (String::new(), Some(a.id)));
    // In the thread itself a marker follows the frame it is in.
    s.edit(|d, _| {
        d.story_mut(StoryId(a.story)).unwrap().insert(0, &format!("{PREV_PAGE_NUMBER}{NEXT_PAGE_NUMBER}{PAGE_NUMBER}"));
        Ok(())
    })
    .unwrap();
    let own = markers(&mut s, json!({"frame": a.id}));
    let texts: Vec<&str> = own.iter().map(|m| m["text"].as_str().unwrap()).collect();
    assert_eq!(texts, ["", "3", "1"]);
    assert_eq!(own[1]["tracked"], a.id);
    assert!(own[2]["tracked"].is_null(), "the current page number follows nothing");
    // Without its second frame the thread goes on to page 5.
    s.execute("text.removeFromThread", &json!({"frame": b.id})).unwrap();
    assert_eq!(shown(&mut s, on).0, "5");
    undo(&mut s);
    assert_eq!(shown(&mut s, on).0, "3");
}

#[test]
fn a_jump_line_follows_every_edit_within_its_undo_step() {
    let Jump { mut s, thread: [_, b, _], on, from } = jump();
    let edits = [
        ("layout.pages.insert", json!({"after": 0, "count": 1}), "4"),
        ("layout.pages.delete", json!({"pages": [1]}), "2"),
        ("transform.move", json!({"ids": [b.id], "dx": 0, "dy": 0, "toSpread": {"kind": "doc", "index": 3}}), "4"),
        ("transform.move", json!({"ids": [b.id], "dx": -900, "dy": 0}), "PB"),
        ("layout.section", json!({"page": 3, "style": "lowerRoman"}), "iii"),
        ("layout.section", json!({"page": 3, "startNumber": 3, "prefix": "S-", "includePrefix": true}), "S-3"),
    ];
    for (id, params, want) in edits {
        let steps = s.doc().unwrap().history.undo.len();
        s.execute(id, &params).unwrap();
        assert_eq!((shown(&mut s, on).0, shown(&mut s, from).0), (want.into(), want.into()), "{id} {params}");
        assert_eq!(s.doc().unwrap().history.undo.len(), steps + 1, "{id} {params}");
        undo(&mut s);
        assert_eq!((shown(&mut s, on).0, shown(&mut s, from).0), ("3".into(), "3".into()), "{id} {params}, undone");
    }
}

#[test]
fn a_jump_line_follows_the_topmost_thread_it_touches() {
    let mut s = session(4);
    // Two threads side by side on page 1, going on to pages 2 and 3; an unthreaded frame below.
    let mut thread = |x: f64, to: usize| {
        let a = frame(&mut s, json!(0), [x, 72.0, x + 100.0, 172.0], &"Lorem ipsum ".repeat(60));
        let b = frame(&mut s, json!(to), [x, 72.0, x + 100.0, 172.0], "");
        s.execute("text.thread", &json!({"from": a.id, "to": b.id})).unwrap();
        a
    };
    let (x, y) = (thread(72.0, 1), thread(172.0, 2));
    let alone = frame(&mut s, json!(0), [72.0, 400.0, 272.0, 500.0], "Alone");
    // It overlaps the first thread's corner and meets the second one's edge.
    let jump = frame(&mut s, json!(0), [132.0, 162.0, 172.0, 192.0], &NEXT_PAGE_NUMBER.to_string());
    assert_eq!(shown(&mut s, jump), ("3".into(), Some(y.id)));
    s.execute("object.arrange", &json!({"to": "back", "ids": [y.id]})).unwrap();
    assert_eq!(shown(&mut s, jump), ("2".into(), Some(x.id)), "the other thread is on top");
    undo(&mut s);
    // An object that doesn't show isn't followed.
    s.edit(|d, _| {
        d.item_mut(designcraft_doc::ItemId(y.id)).unwrap().hidden = true;
        Ok(())
    })
    .unwrap();
    assert_eq!(shown(&mut s, jump), ("2".into(), Some(x.id)), "the frame on top is hidden");
    undo(&mut s);
    // Grouped, the frame is where its group is.
    let group = s.execute("object.group", &json!({"ids": [y.id, alone.id]})).unwrap()["id"].as_u64().unwrap();
    s.execute("transform.move", &json!({"ids": [group], "dx": 200, "dy": 0})).unwrap();
    assert_eq!(shown(&mut s, jump), ("2".into(), Some(x.id)), "the frame on top moved away with its group");
    undo(&mut s);
    undo(&mut s);
    // Away from both threads it is a story of one frame, wherever it is.
    for (dx, dy) in [(0.0, 60.0), (-60.0, 230.0), (-700.0, 0.0)] {
        s.execute("transform.move", &json!({"ids": [jump.id], "dx": dx, "dy": dy})).unwrap();
        assert_eq!(shown(&mut s, jump), (String::new(), None), "{dx} {dy}");
        undo(&mut s);
    }
}

#[test]
fn a_page_number_beside_the_page_shows_pb() {
    let mut s = session(1);
    let number = PAGE_NUMBER.to_string();
    let beside = frame(&mut s, json!(0), [-300.0, 72.0, -100.0, 172.0], &number);
    let above = frame(&mut s, json!(0), [72.0, -300.0, 272.0, -100.0], &number);
    let edge = frame(&mut s, json!(0), [-50.0, 72.0, 150.0, 172.0], &number);
    assert_eq!([beside, above, edge].map(|f| shown(&mut s, f).0), ["PB", "PB", "1"]);
    s.execute("transform.move", &json!({"ids": [beside.id], "dx": 400, "dy": 0})).unwrap();
    assert_eq!(shown(&mut s, beside).0, "1");
    undo(&mut s);
    assert_eq!(shown(&mut s, beside).0, "PB");
}

#[test]
fn parent_items_have_no_next_or_previous_page() {
    let mut s = session(3);
    let text = format!("{PAGE_NUMBER}{NEXT_PAGE_NUMBER}{PREV_PAGE_NUMBER}");
    let f = frame(&mut s, json!({"kind": "parent", "index": 0}), [72.0, 700.0, 300.0, 740.0], &text);
    let mut texts = |p: Value| markers(&mut s, p).iter().map(|m| m["text"].as_str().unwrap().to_owned()).collect::<Vec<_>>();
    assert_eq!(texts(json!({"story": f.story})), ["A", "A", "A"], "the parent's prefix");
    assert_eq!(texts(json!({"story": f.story, "page": 1})), ["2", "", ""]);
}

#[test]
fn page_numbers_in_cells_and_footnotes_show_the_page_of_their_frame() {
    let mut s = session(4);
    let f = frame(&mut s, json!(1), [72.0, 72.0, 300.0, 400.0], "Note.");
    let table = s
        .edit(|d, _| {
            let id = d.alloc();
            let mut table = Table::new(id, 1, 1, 0, 0, 100.0);
            table.cells[0] = Cell::with_text(&format!("p{PAGE_NUMBER}"), ParaFormat::default());
            let st = d.story_mut(StoryId(f.story)).unwrap();
            st.insert_note(4, &PAGE_NUMBER.to_string(), ParaFormat::default());
            let end = st.len();
            st.insert_table(end, table);
            Ok(id)
        })
        .unwrap();
    let check = |s: &mut Session, page: &str| {
        let all = markers(s, json!({"story": f.story}));
        assert_eq!(all.len(), 2, "{all:?}");
        assert!(all.iter().all(|m| m["text"] == page && m["frame"] == f.id), "{page}: {all:?}");
        assert!(all[0]["note"].is_u64(), "{all:?}");
        assert_eq!((&all[1]["cell"], &all[1]["pos"]), (&json!({"table": table, "row": 0, "col": 0}), &json!(1)));
    };
    check(&mut s, "2");
    s.execute("transform.move", &json!({"ids": [f.id], "dx": 0, "dy": 0, "toSpread": {"kind": "doc", "index": 3}})).unwrap();
    check(&mut s, "4");
    undo(&mut s);
    check(&mut s, "2");
}

#[test]
fn page_markers_refuses_what_is_not_there_and_changes_nothing() {
    let Jump { mut s, thread: [a, b, _], on, .. } = jump();
    let (doc, steps) = (s.doc().unwrap().doc.clone(), s.doc().unwrap().history.undo.len());
    for (params, why) in [
        (json!({"story": 999_999}), "no story"),
        (json!({}), "no story"),
        (json!({"story": a.story, "frame": on.id}), "no such frame"),
        (json!({"frame": 999_999}), "no such frame"),
        (json!({"story": a.story, "page": 5}), "no such page"),
        (json!({"story": "5"}), "unsigned integer"),
    ] {
        let e = s.execute("story.pageMarkers", &params).unwrap_err().to_string();
        assert!(e.contains(why), "{params}: {e}");
    }
    assert!(markers(&mut s, json!({"story": a.story, "frame": b.id})).is_empty());
    assert!(*doc == *s.doc().unwrap().doc);
    assert_eq!(s.doc().unwrap().history.undo.len(), steps);
}
