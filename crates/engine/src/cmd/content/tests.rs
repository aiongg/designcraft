//! Linked content through its commands. The rule for what the links of copies follow, together with
//! undo, saving and reopening, is checked against a model in `tests/it/linked_content.rs`.

use std::path::Path;

use designcraft_doc::{
    CellStyle, CharAttrs, CharacterStyle, DocRef, Document, Fill, ItemId, LinkedObject, ObjectStyle, ParagraphStyle, StoryId, StyleKind, TableStyle,
};
use serde_json::{Value, json};

use crate::Session;

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

fn refusal(s: &mut Session, id: &str, p: Value) -> String {
    s.execute(id, &p).unwrap_err().to_string()
}

fn frame(s: &mut Session, rect: [f64; 4], text: &str) -> (u64, u64) {
    let r = run(s, "frame.create", json!({"rect": rect, "content": "text", "text": text, "caret": false}));
    (r["id"].as_u64().unwrap(), r["story"].as_u64().unwrap())
}

fn rect(s: &mut Session, rect: [f64; 4]) -> u64 {
    run(s, "frame.create", json!({"rect": rect}))["id"].as_u64().unwrap()
}

fn new(s: &mut Session, pages: usize) -> usize {
    run(s, "file.new", json!({"pages": pages}))["index"].as_u64().unwrap() as usize
}

fn text(s: &Session, story: u64) -> String {
    s.doc().unwrap().doc.story(StoryId(story)).unwrap().text.clone()
}

fn info(s: &mut Session, item: u64) -> Value {
    run(s, "content.info", json!({"item": item}))
}

fn save_as(s: &mut Session, path: &Path) {
    run(s, "file.saveAs", json!({"path": path}));
}

fn undo_steps(s: &Session) -> usize {
    s.doc().unwrap().history.undo.len()
}

/// #3872: an object that can't be collected fails the whole call, whichever comes first, with
/// nothing on the conveyor and the selection as it was.
#[test]
fn a_failed_collect_changes_nothing() {
    let mut s = Session::new();
    new(&mut s, 1);
    let (a, b, c) = (rect(&mut s, [0.0, 0.0, 10.0, 10.0]), rect(&mut s, [20.0, 0.0, 30.0, 10.0]), rect(&mut s, [40.0, 0.0, 50.0, 10.0]));
    run(&mut s, "object.group", json!({"ids": [b, c]}));
    run(&mut s, "selection.set", json!({"ids": [a, b]}));
    let selection = s.doc().unwrap().selection.clone();
    assert!(refusal(&mut s, "conveyor.collect", json!({})).contains("group"));
    crate::cmd::file::FAIL_TO_BYTES.with(|f| f.set(true));
    let unwritable = s.execute("conveyor.collect", &json!({"ids": [a]}));
    crate::cmd::file::FAIL_TO_BYTES.with(|f| f.set(false));
    assert!(unwritable.is_err());
    assert_eq!(s.doc().unwrap().selection, selection);
    assert!(s.conveyor.is_empty());
    run(&mut s, "conveyor.collect", json!({"ids": [a]}));
    assert_eq!(s.doc().unwrap().selection, selection, "nor does one that works");
}

#[test]
fn a_full_conveyor_takes_nothing_more() {
    let mut s = Session::new();
    new(&mut s, 1);
    let (a, b) = (rect(&mut s, [0.0, 0.0, 10.0, 10.0]), rect(&mut s, [20.0, 0.0, 30.0, 10.0]));
    run(&mut s, "conveyor.collect", json!({"ids": [a]}));
    let entry = s.conveyor.entries[0].clone();
    s.conveyor.entries.resize(499, entry);
    assert!(refusal(&mut s, "conveyor.collect", json!({"ids": [a, b]})).contains("full"), "both or neither");
    assert_eq!(s.conveyor.entries.len(), 499);
    assert_eq!(run(&mut s, "conveyor.collect", json!({"ids": [a, b], "set": true}))["count"], 500);
}

/// A frame of a threaded story brings the others, wherever they are, when Collect All Threaded Frames is on.
#[test]
fn threaded_frames_are_collected_and_placed_together() {
    let mut s = Session::new();
    new(&mut s, 3);
    let (a, story) = frame(&mut s, [36.0, 36.0, 136.0, 60.0], "One story in two frames");
    let b = run(&mut s, "frame.create", json!({"rect": [36, 100, 136, 124], "content": "text", "caret": false}))["id"].as_u64().unwrap();
    run(&mut s, "text.thread", json!({"from": a, "to": b}));
    run(&mut s, "conveyor.options", json!({"collectThreaded": true}));
    assert_eq!(run(&mut s, "conveyor.collect", json!({"ids": [a]}))["added"], 1, "one item for the story");
    let placed = run(&mut s, "conveyor.place", json!({"x": 300, "y": 300}));
    let ids: Vec<ItemId> = placed["ids"].as_array().unwrap().iter().map(|v| ItemId(v.as_u64().unwrap())).collect();
    let d = &s.doc().unwrap().doc;
    let shown: Vec<_> = ids.iter().map(|id| d.item(*id).unwrap().text_frame().unwrap().story).collect();
    assert_eq!((ids.len(), shown[0]), (2, shown[1]), "the copies are threaded");
    assert_ne!(shown[0], StoryId(story));
    let apart = d.item(ids[1]).unwrap().bounds().y0 - d.item(ids[0]).unwrap().bounds().y0;
    assert!((apart - 64.0).abs() < 1e-6, "and lie as the originals do: {apart}");
    run(&mut s, "conveyor.collect", json!({"ids": [a], "threaded": false}));
    let alone = run(&mut s, "conveyor.place", json!({"x": 300, "y": 400}));
    assert_eq!(alone["ids"].as_array().unwrap().len(), 1);
}

#[test]
fn load_conveyor_takes_the_scope_in_page_order_once() {
    let mut s = Session::new();
    new(&mut s, 5);
    let on = |s: &mut Session, page: usize, y: f64| -> u64 {
        let d = &s.doc().unwrap().doc;
        let (si, pi) = d.page_loc(page).unwrap();
        let x = d.spreads[si].pages[pi].bounds().x0 + 40.0;
        run(s, "frame.create", json!({"rect": [x, y, x + 50.0, y + 20.0], "spread": si}))["id"].as_u64().unwrap()
    };
    let low = on(&mut s, 1, 300.0);
    let high = on(&mut s, 1, 40.0);
    let hidden = on(&mut s, 2, 40.0);
    run(&mut s, "object.label", json!({"ids": [low], "label": "low"}));
    run(&mut s, "object.label", json!({"ids": [high], "label": "high"}));
    run(&mut s, "object.hide", json!({"ids": [hidden]}));
    let other = on(&mut s, 2, 80.0);
    run(&mut s, "object.label", json!({"ids": [other], "label": "other"}));
    let beside = run(&mut s, "frame.create", json!({"rect": [-200, 40, -150, 60]}))["id"].as_u64().unwrap();
    run(&mut s, "object.label", json!({"ids": [beside], "label": "beside"}));
    run(&mut s, "selection.set", json!({"ids": []}));

    let none = run(&mut s, "conveyor.load", json!({"scope": "selection"}));
    assert_eq!((none["added"].as_u64(), none["note"].is_string()), (Some(0), true));
    for pages in ["9", "x", "1-99999", ""] {
        assert!(s.execute("conveyor.load", &json!({"scope": "pages", "pages": pages})).is_err(), "{pages:?}");
    }
    assert!(s.conveyor.is_empty());
    assert_eq!(run(&mut s, "conveyor.load", json!({"scope": "pages", "pages": "2-3"})), json!({"added": 3, "skipped": 0}));
    assert_eq!(s.conveyor.names(), ["high", "low", "other"]);
    assert_eq!(run(&mut s, "conveyor.load", json!({"scope": "all"})), json!({"added": 1, "skipped": 3}), "the pasteboard is new");
    run(&mut s, "object.opacity", json!({"ids": [low], "opacity": 0.5}));
    assert_eq!(run(&mut s, "conveyor.load", json!({"scope": "all"}))["added"], 1, "what changed since is loaded again");
}

#[test]
fn browsing_and_the_place_options_choose_the_next_item() {
    let mut s = Session::new();
    new(&mut s, 1);
    for (i, x) in [0.0, 20.0, 40.0].into_iter().enumerate() {
        let id = rect(&mut s, [x, 0.0, x + 10.0, 10.0]);
        run(&mut s, "object.label", json!({"ids": [id], "label": format!("n{i}")}));
        run(&mut s, "conveyor.collect", json!({"ids": [id]}));
    }
    assert_eq!(run(&mut s, "conveyor.browse", json!({"delta": -1}))["current"], 0);
    assert_eq!(run(&mut s, "conveyor.browse", json!({"delta": 9}))["current"], 2);
    run(&mut s, "conveyor.browse", json!({"index": 1}));
    let before = undo_steps(&s);
    run(&mut s, "conveyor.place", json!({"x": 100, "y": 100, "place": "next"}));
    assert_eq!((s.conveyor.current(), s.conveyor.entries().len(), undo_steps(&s)), (2, 3, before + 1));
    run(&mut s, "conveyor.place", json!({"x": 100, "y": 100, "place": "next"}));
    assert_eq!(s.conveyor.current(), 2, "it stays on the last");
    run(&mut s, "conveyor.browse", json!({"index": 1}));
    run(&mut s, "conveyor.place", json!({"x": 100, "y": 100}));
    assert_eq!((s.conveyor.current(), s.conveyor.names()), (1, vec!["n0".to_string(), "n2".to_string()]), "the next one moves up");
}

/// One object takes a drawn rectangle; several are scaled alike to fit in it, and text keeps its size.
#[test]
fn a_drawn_rectangle_sizes_what_is_placed() {
    let mut s = Session::new();
    new(&mut s, 1);
    let (a, b) = (rect(&mut s, [0.0, 0.0, 100.0, 50.0]), rect(&mut s, [100.0, 50.0, 200.0, 100.0]));
    run(&mut s, "conveyor.collect", json!({"ids": [a]}));
    let one = run(&mut s, "conveyor.place", json!({"rect": [300, 300, 340, 400]}))["ids"][0].as_u64().unwrap();
    let bounds = |s: &Session, id: u64| s.doc().unwrap().doc.item(ItemId(id)).unwrap().bounds();
    let r = bounds(&s, one);
    assert!((r.width() - 40.0).abs() < 1e-6 && (r.height() - 100.0).abs() < 1e-6, "{r:?}");
    run(&mut s, "conveyor.collect", json!({"ids": [a, b], "set": true}));
    let both = run(&mut s, "conveyor.place", json!({"rect": [300, 300, 400, 600]}));
    let all = bounds(&s, both["ids"][0].as_u64().unwrap()).union(bounds(&s, both["ids"][1].as_u64().unwrap()));
    assert!((all.width() - 100.0).abs() < 1e-6 && (all.height() - 50.0).abs() < 1e-6, "in proportion: {all:?}");
}

/// Where the parent is, is no part of what the child shows; what it holds is, and undoing an edit
/// is as if it had not been.
#[test]
fn the_status_follows_the_parents_content() {
    let mut s = Session::new();
    new(&mut s, 2);
    let parent = rect(&mut s, [10.0, 10.0, 60.0, 40.0]);
    let child = run(&mut s, "content.placeAndLink", json!({"ids": [parent], "spread": 1, "x": 50, "y": 50}))["ids"][0].as_u64().unwrap();
    let status = |s: &mut Session| info(s, child)["status"].as_str().unwrap().to_string();
    assert_eq!(info(&mut s, child)["localEdits"], json!([]));
    assert_eq!(status(&mut s), "ok");
    run(&mut s, "transform.move", json!({"ids": [parent], "dx": 100, "dy": 5}));
    run(&mut s, "object.label", json!({"ids": [parent], "label": "moved"}));
    assert_eq!(status(&mut s), "ok");
    run(&mut s, "object.opacity", json!({"ids": [parent], "opacity": 0.5}));
    assert_eq!(status(&mut s), "modified");
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(status(&mut s), "ok");
    run(&mut s, "edit.clear", json!({"ids": [parent]}));
    let gone = info(&mut s, child);
    assert_eq!((&gone["status"], &gone["parent"]["label"]), (&json!("missing"), &json!("rectangle")));
    assert!(refusal(&mut s, "content.update", json!({"item": child})).contains("isn't in"));
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(status(&mut s), "ok");
}

/// How the screen draws a picture is no part of what is linked: a parent saved without its display settings would
/// look changed to its children.
#[test]
fn a_display_setting_is_no_change_of_content() {
    let mut s = Session::new();
    new(&mut s, 1);
    let png = designcraft_render::Rendered { width: 2, height: 1, pixels: vec![90; 8] }.to_png();
    let place = json!({"base64": crate::cmd::base64_encode(&png), "name": "a.png", "x": 10, "y": 10});
    let parent = run(&mut s, "file.place", place)["id"].as_u64().unwrap();
    let child = run(&mut s, "content.placeAndLink", json!({"ids": [parent], "x": 200, "y": 200}))["ids"][0].as_u64().unwrap();
    run(&mut s, "object.displayQuality", json!({"ids": [parent], "mode": "fast"}));
    assert_eq!(info(&mut s, child)["status"], "ok", "set on the parent");
    run(&mut s, "object.displayQuality", json!({"ids": [child], "mode": "high"}));
    assert_eq!(info(&mut s, child)["localEdits"], json!([]), "set on the child");
    run(&mut s, "transform.resize", json!({"ids": [parent], "from": [0, 0, 10, 10], "to": [0, 0, 20, 10]}));
    assert_eq!(info(&mut s, child)["status"], "modified", "a real change still counts");
}

/// An update takes the parts the link doesn't keep, whether they were edited here or not, and leaves
/// the object where it is.
#[test]
fn an_update_keeps_the_parts_it_is_told_to() {
    let mut s = Session::new();
    new(&mut s, 1);
    let parent = rect(&mut s, [10.0, 10.0, 60.0, 40.0]);
    let child = run(&mut s, "content.placeAndLink", json!({"ids": [parent], "x": 200, "y": 200}))["ids"][0].as_u64().unwrap();
    run(&mut s, "object.opacity", json!({"ids": [parent], "opacity": 0.25}));
    run(&mut s, "transform.resize", json!({"ids": [parent], "from": [10, 10, 60, 40], "to": [10, 10, 110, 40]}));
    run(&mut s, "object.altText", json!({"ids": [parent], "text": "theirs"}));
    run(&mut s, "object.opacity", json!({"ids": [child], "opacity": 0.75}));
    run(&mut s, "object.altText", json!({"ids": [child], "text": "ours"}));
    assert_eq!(info(&mut s, child)["localEdits"], json!(["appearance", "others"]));
    let look = |s: &Session| {
        let it = s.doc().unwrap().doc.item(ItemId(child)).unwrap();
        (it.opacity, it.bounds(), it.alt_text.clone())
    };
    let (edited, steps) = (look(&s), undo_steps(&s));
    for (keep, opacity, width, alt, lost) in [
        (json!({}), 0.25, 100.0, "theirs", 1),
        (json!({"appearance": true}), 0.75, 100.0, "theirs", 1),
        (json!({"appearance": true, "sizeShape": true, "interactivity": true, "frameContent": true, "others": true}), 0.75, 50.0, "ours", 0),
    ] {
        run(&mut s, "content.setOptions", json!({"item": child, "options": {"preserve": keep}}));
        let before = undo_steps(&s);
        let r = run(&mut s, "content.update", json!({"item": child}));
        assert_eq!((undo_steps(&s), r["overwritten"].as_array().unwrap().len()), (before + 1, lost), "{keep}");
        let (o, b, a) = look(&s);
        assert!((o - opacity).abs() < 1e-6 && (b.width() - width).abs() < 1e-6 && a == alt, "{keep}: {o} {b:?} {a}");
        assert!((b.x0 - 200.0).abs() < 1e-6 && (b.y0 - 200.0).abs() < 1e-6, "{keep}: it moved to {b:?}");
        let now = info(&mut s, child);
        assert_eq!(now["status"], "ok", "{keep}");
        assert_eq!(now["localEdits"].as_array().unwrap().is_empty(), keep == json!({}), "what was kept is still an edit: {keep}");
        while undo_steps(&s) > steps {
            run(&mut s, "edit.undo", json!({}));
        }
        assert_eq!(look(&s), edited);
    }
    let left = run(&mut s, "content.update", json!({"overwrite": false}));
    assert_eq!((&left["updated"], &left["skipped"][0]["status"]), (&json!(0), &json!("edited")));
}

/// The content of a group and of a text frame comes with its own ids; nothing of the copy it is
/// taken from stays.
#[test]
fn updated_groups_and_text_leave_nothing_behind() {
    let mut s = Session::new();
    new(&mut s, 1);
    let ((a, story), b) = (frame(&mut s, [10.0, 10.0, 60.0, 40.0], "before"), rect(&mut s, [70.0, 10.0, 90.0, 40.0]));
    let group = run(&mut s, "object.group", json!({"ids": [a, b]}))["id"].as_u64().unwrap();
    let child = run(&mut s, "content.placeAndLink", json!({"ids": [group], "x": 200, "y": 200}))["ids"][0].as_u64().unwrap();
    let counts = |s: &Session| (s.doc().unwrap().doc.placed_items().len(), s.doc().unwrap().doc.stories.len());
    let before = counts(&s);
    run(&mut s, "story.setText", json!({"story": story, "text": "after"}));
    run(&mut s, "content.update", json!({}));
    let d = s.doc().unwrap().doc.clone();
    d.check().unwrap();
    assert_eq!(counts(&s), before);
    let inner = d.item(ItemId(child)).unwrap().children()[0].clone();
    assert_ne!(inner.id, ItemId(a));
    assert_eq!(d.story(inner.text_frame().unwrap().story).unwrap().text, "after");
    assert_eq!(info(&mut s, child)["status"], "ok");
}

/// A parent that is a child itself is updated first, and a circle of links ends.
#[test]
fn updating_everything_goes_down_a_chain_once() {
    let mut s = Session::new();
    new(&mut s, 1);
    let (a, story) = frame(&mut s, [10.0, 10.0, 60.0, 40.0], "one");
    let b = run(&mut s, "content.placeAndLink", json!({"ids": [a], "x": 100, "y": 10}))["ids"][0].as_u64().unwrap();
    let c = run(&mut s, "content.placeAndLink", json!({"ids": [b], "x": 200, "y": 10}))["ids"][0].as_u64().unwrap();
    run(&mut s, "story.setText", json!({"story": story, "text": "two"}));
    assert_eq!(run(&mut s, "content.update", json!({}))["updated"], 2);
    for id in [b, c] {
        assert_eq!(info(&mut s, id)["status"], "ok");
        let shown = s.doc().unwrap().doc.item(ItemId(id)).unwrap().text_frame().unwrap().story;
        assert_eq!(text(&s, shown.0), "two");
    }
    let d = std::sync::Arc::make_mut(&mut s.doc_mut().unwrap().doc);
    let mut link = d.item(ItemId(b)).unwrap().content_link.clone().unwrap();
    link.parent.object = LinkedObject::Item(ItemId(c));
    link.parent_stamp.clear();
    d.item_mut(ItemId(a)).unwrap().content_link = Some(link);
    s.doc_mut().unwrap().bump_revision();
    run(&mut s, "story.setText", json!({"story": story, "text": "three"}));
    run(&mut s, "content.update", json!({}));
}

/// Two documents saved in one folder: a parent in `a`, a child in `b`, which is active.
struct Pair {
    s: Session,
    dir: tempfile::TempDir,
    parent: u64,
    child: u64,
}

fn pair() -> Pair {
    let dir = tempfile::tempdir().unwrap();
    let mut s = Session::new();
    new(&mut s, 1);
    let parent = rect(&mut s, [10.0, 10.0, 60.0, 40.0]);
    save_as(&mut s, &dir.path().join("a.designcraft"));
    run(&mut s, "conveyor.collect", json!({"ids": [parent]}));
    new(&mut s, 1);
    save_as(&mut s, &dir.path().join("b.designcraft"));
    let child = run(&mut s, "conveyor.place", json!({"x": 100, "y": 100, "link": true}))["ids"][0].as_u64().unwrap();
    run(&mut s, "file.save", json!({}));
    Pair { s, dir, parent, child }
}

/// A closed parent is read from its file: as saved, once it is saved, and only when it is that
/// document. Its place is found again when both files move together.
#[test]
fn a_closed_parent_is_read_from_its_file() {
    let Pair { mut s, dir, parent, child } = pair();
    let a = dir.path().join("a.designcraft");
    assert_eq!(run(&mut s, "content.links", json!({"read": false}))[0]["status"], "ok", "open");
    run(&mut s, "file.close", json!({"index": 0}));
    assert_eq!(run(&mut s, "content.links", json!({"read": false}))[0]["status"], "checking");
    assert_eq!(info(&mut s, child)["status"], "ok");
    run(&mut s, "file.open", json!({"path": a}));
    run(&mut s, "object.opacity", json!({"ids": [parent], "opacity": 0.5}));
    run(&mut s, "file.activate", json!({"index": 0}));
    assert_eq!(info(&mut s, child)["status"], "modified", "an open parent counts as it is, saved or not");
    run(&mut s, "file.activate", json!({"index": 1}));
    run(&mut s, "file.save", json!({}));
    run(&mut s, "file.close", json!({"index": 1}));
    assert_eq!(info(&mut s, child)["status"], "modified");
    run(&mut s, "content.update", json!({"item": child}));
    assert!((s.doc().unwrap().doc.item(ItemId(child)).unwrap().opacity - 0.5).abs() < 1e-6);
    run(&mut s, "file.save", json!({}));

    // Both move to another folder: the path relative to the child's document leads there.
    let moved = dir.path().join("moved");
    std::fs::create_dir(&moved).unwrap();
    for name in ["a.designcraft", "b.designcraft"] {
        std::fs::rename(dir.path().join(name), moved.join(name)).unwrap();
    }
    let mut t = Session::new();
    run(&mut t, "file.open", json!({"path": moved.join("b.designcraft")}));
    assert_eq!(info(&mut t, child)["status"], "ok");

    // Another document in its place, and something that is none.
    run(&mut t, "file.new", json!({}));
    save_as(&mut t, &dir.path().join("other.designcraft"));
    std::fs::copy(dir.path().join("other.designcraft"), moved.join("a.designcraft")).unwrap();
    run(&mut t, "file.activate", json!({"index": 0}));
    let wrong = info(&mut t, child);
    assert_eq!((&wrong["status"], &wrong["lastKnown"]), (&json!("missing"), &json!(true)));
    assert!(refusal(&mut t, "content.update", json!({"item": child})).contains("is not the parent document"));
    std::fs::write(moved.join("a.designcraft"), b"no document").unwrap();
    assert_eq!(info(&mut t, child)["status"], "missing");
}

/// A window reads closed parents on a thread and shows what came back: also that there is no file, which is news once.
#[test]
fn a_window_learns_that_a_closed_parent_is_gone_and_back() {
    let Pair { mut s, dir, .. } = pair();
    let a = dir.path().join("a.designcraft");
    let elsewhere = dir.path().join("elsewhere");
    run(&mut s, "file.close", json!({"index": 0}));
    let look = |s: &mut Session| {
        let read: Vec<_> = super::parents_to_read(s).into_iter().map(|of| (super::read_parent_file(&of), of.path)).collect();
        let news = read.iter().filter(|(file, _)| file.is_some()).count();
        for (file, path) in read {
            file.into_iter().for_each(|file| s.keep_parent_file(path.clone(), file));
        }
        (news > 0, s.content_link_rows()[0]["status"].clone())
    };
    assert_eq!(s.content_link_rows()[0]["status"], "checking");
    std::fs::rename(&a, &elsewhere).unwrap();
    assert_eq!(look(&mut s), (true, json!("missing")));
    assert_eq!(look(&mut s), (false, json!("missing")));
    std::fs::rename(&elsewhere, &a).unwrap();
    assert_eq!(look(&mut s), (true, json!("ok")));
}

#[test]
fn several_named_links_update_in_one_step_or_not_at_all() {
    let mut s = Session::new();
    new(&mut s, 1);
    let parent = rect(&mut s, [10.0, 10.0, 60.0, 40.0]);
    let place = |s: &mut Session, x: i32| run(s, "content.placeAndLink", json!({"ids": [parent], "x": x, "y": 10}))["ids"][0].as_u64().unwrap();
    let (a, b, c) = (place(&mut s, 100), place(&mut s, 200), place(&mut s, 300));
    run(&mut s, "object.opacity", json!({"ids": [parent], "opacity": 0.5}));
    let steps = undo_steps(&s);
    assert!(s.execute("content.update", &json!({"ids": [a, parent]})).is_err());
    assert_eq!((undo_steps(&s), &info(&mut s, a)["status"]), (steps, &json!("modified")));
    assert_eq!(run(&mut s, "content.update", json!({"ids": [a, b]}))["updated"], 2);
    assert_eq!(undo_steps(&s), steps + 1);
    let status = |s: &mut Session, id: u64| info(s, id)["status"].clone();
    assert_eq!([status(&mut s, a), status(&mut s, b), status(&mut s, c)], [json!("ok"), json!("ok"), json!("modified")]);
}

/// Save As makes another document of it, which children don't follow; a parent that was moved is
/// found again by hand, and only that document is taken.
#[test]
fn links_follow_the_document_not_its_name() {
    let Pair { mut s, dir, parent, child } = pair();
    run(&mut s, "file.activate", json!({"index": 0}));
    save_as(&mut s, &dir.path().join("a2.designcraft"));
    run(&mut s, "object.opacity", json!({"ids": [parent], "opacity": 0.5}));
    let id = s.doc().unwrap().doc.link_id.clone();
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(s.doc().unwrap().doc.link_id, id, "undo doesn't bring the old identity back");
    run(&mut s, "edit.redo", json!({}));
    run(&mut s, "file.save", json!({}));
    run(&mut s, "file.activate", json!({"index": 1}));
    assert_eq!(info(&mut s, child)["status"], "ok", "it follows the first file");
    let moved = dir.path().join("elsewhere.designcraft");
    std::fs::rename(dir.path().join("a.designcraft"), &moved).unwrap();
    assert_eq!(info(&mut s, child)["status"], "missing");
    let relink = |s: &mut Session, path: &Path| s.execute("content.relinkParent", &json!({"item": child, "path": path}));
    let wrong = relink(&mut s, &dir.path().join("a2.designcraft")).unwrap_err().to_string();
    assert!(wrong.contains("is not the parent document"), "{wrong}");
    relink(&mut s, &moved).unwrap();
    assert_eq!(info(&mut s, child)["status"], "ok");
}

/// A link that names a document by an empty id finds nothing, not the documents without one.
#[test]
fn an_empty_document_id_names_nothing() {
    let Pair { mut s, child, .. } = pair();
    for st in &mut s.docs {
        std::sync::Arc::make_mut(&mut st.doc).link_id.clear();
        st.bump_revision();
    }
    let d = std::sync::Arc::make_mut(&mut s.doc_mut().unwrap().doc);
    d.item_mut(ItemId(child)).unwrap().content_link.as_mut().unwrap().parent.doc = Some(DocRef::default());
    s.doc_mut().unwrap().bump_revision();
    assert_eq!(info(&mut s, child)["status"], "missing");
}

/// What a library stores follows no parent by an id of the document it came from: `add`, `addPage` and `update` take such
/// a link out and say so. A child stored with its parent keeps following it, in every copy.
#[test]
fn library_items_keep_only_links_to_what_they_hold() {
    let mut s = Session::new();
    new(&mut s, 2);
    let parent = rect(&mut s, [10.0, 10.0, 60.0, 60.0]);
    let child = run(&mut s, "content.placeAndLink", json!({"ids": [parent], "x": 100, "y": 10}))["ids"][0].clone();
    run(&mut s, "library.new", json!({}));
    let lost = json!(["1 linked object was placed without its link"]);
    let select = |s: &mut Session, ids: Value| run(s, "selection.set", json!({"ids": ids}));

    select(&mut s, json!([parent, child]));
    let pair = run(&mut s, "library.add", json!({}));
    assert!(pair.get("warnings").is_none(), "{pair}");
    select(&mut s, json!([child]));
    assert_eq!(run(&mut s, "library.add", json!({}))["warnings"], lost);
    assert!(run(&mut s, "library.addPage", json!({"page": 0})).get("warnings").is_none());
    assert_eq!(run(&mut s, "library.addPage", json!({"page": 0, "separate": true}))["warnings"], lost);
    select(&mut s, json!([child]));
    assert_eq!(run(&mut s, "library.update", json!({"index": 1}))["warnings"], lost);
    assert_eq!(run(&mut s, "content.links", json!({})).as_array().unwrap().len(), 1, "the document keeps its link");

    new(&mut s, 1);
    for (index, links) in [(1, 0), (0, 1)] {
        let placed = run(&mut s, "library.place", json!({"index": index}));
        assert!(placed.get("warnings").is_none(), "{placed}");
        assert_eq!(run(&mut s, "content.links", json!({})).as_array().unwrap().len(), links, "item {index}");
    }
}

/// #3589, #3633: the unrelated story whose id the parent has in the source is never taken for it.
#[test]
fn copies_from_files_snippets_and_libraries_never_follow_an_unrelated_story() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("source.designcraft");
    let mut s = Session::new();
    new(&mut s, 2);
    let (_, parent) = frame(&mut s, [36.0, 36.0, 136.0, 60.0], "parent");
    let placed = run(&mut s, "content.placeAndLink", json!({"story": parent, "spread": 1, "rect": [36, 36, 136, 60]}));
    let child = placed["id"].as_u64().unwrap();
    save_as(&mut s, &path);
    run(&mut s, "selection.set", json!({"ids": [child]}));
    let snippet = run(&mut s, "snippet.export", json!({"format": "designcraft"}))["base64"].clone();
    run(&mut s, "library.new", json!({}));
    let lost = json!(["1 linked object was placed without its link"]);
    assert_eq!(run(&mut s, "library.add", json!({}))["warnings"], lost);
    // An older library file can hold objects with their links.
    let older = json!({"items": [{"name": "old", "description": "", "snippet": snippet}]}).to_string();

    new(&mut s, 2);
    let target = s.active_index().unwrap();
    // The same first ids, so that the parent's id names another story here.
    let (_, unrelated) = frame(&mut s, [36.0, 36.0, 136.0, 60.0], "unrelated");
    assert_eq!(unrelated, parent);
    let page = run(&mut s, "file.place", json!({"path": path, "layoutPage": 2, "x": 0, "y": 0}));
    let from_page = run(&mut s, "content.links", json!({}));
    assert_eq!(from_page[0]["parent"]["path"], json!(std::path::absolute(&path).unwrap()), "the page's child follows the source: {page}");
    assert!(run(&mut s, "library.place", json!({"index": 0})).get("warnings").is_none(), "said when it was stored");
    run(&mut s, "library.open", json!({"json": older}));
    for r in [run(&mut s, "snippet.place", json!({"base64": snippet})), run(&mut s, "library.place", json!({"index": 0}))] {
        assert_eq!(r["warnings"], lost);
    }
    assert_eq!(run(&mut s, "content.links", json!({})).as_array().unwrap().len(), 1);
    run(&mut s, "story.setText", json!({"story": unrelated, "text": "changed"}));
    assert_eq!(run(&mut s, "content.update", json!({}))["updated"], 0);
    assert_eq!(run(&mut s, "story.updateLink", json!({}))["updated"], 0);
    assert_eq!(s.active_index(), Some(target));
}

/// Saving updates the links that ask for it, as a step of its own, but none that would lose edits it
/// warns about.
#[test]
fn saving_updates_the_links_that_ask_for_it() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = Session::new();
    new(&mut s, 1);
    let (_, parent) = frame(&mut s, [36.0, 36.0, 136.0, 60.0], "one");
    let place = |s: &mut Session, y: f64| run(s, "content.placeAndLink", json!({"story": parent, "x": 200, "y": y}))["story"].as_u64().unwrap();
    let (plain, asks, edited) = (place(&mut s, 0.0), place(&mut s, 100.0), place(&mut s, 200.0));
    run(&mut s, "content.setOptions", json!({"ids": [asks, edited], "options": {"updateOnSave": true, "removeForcedLineBreaks": true}}));
    run(&mut s, "story.setText", json!({"story": edited, "text": "mine"}));
    run(&mut s, "story.setText", json!({"story": parent, "text": "two\u{2028}lines"}));
    let before = undo_steps(&s);
    let saved = run(&mut s, "file.save", json!({"path": dir.path().join("d.designcraft")}));
    assert_eq!((text(&s, plain), text(&s, asks), text(&s, edited)), ("one".into(), "two lines".into(), "mine".into()));
    assert_eq!(text(&s, parent), "two\u{2028}lines");
    assert_eq!(saved["warnings"], json!(["1 link with local edits was not updated"]));
    let history = &s.doc().unwrap().history.undo;
    assert_eq!((history.len(), history.last().unwrap().label.as_str()), (before + 1, "Update Links When Saving"));
    assert!(!s.doc().unwrap().is_dirty(), "what it brought in is saved");
}

/// Gives `d` a style `name` of every kind that sets one size: of text, a tint in tenths, an inset, the space before.
fn style_of_every_kind(d: &mut Document, name: &str, size: f64) {
    let (name, styles) = (name.to_string(), d.styles_mut());
    let chars = CharAttrs { size: Some(size), ..Default::default() };
    let para = Default::default();
    styles.paragraph.push(ParagraphStyle {
        name: name.clone(),
        based_on: None,
        next_style: None,
        para,
        chars: chars.clone(),
        shortcut: String::new(),
    });
    styles.character.push(CharacterStyle { name: name.clone(), based_on: None, chars, shortcut: String::new() });
    let fill = Fill { tint: size as f32 / 10.0, ..Fill::swatch("[Black]") };
    styles.object.push(ObjectStyle { name: name.clone(), fill: Some(fill), ..Default::default() });
    styles.cell.push(CellStyle { name: name.clone(), insets: Some([size; 4]), ..Default::default() });
    styles.table.push(TableStyle { name, space_before: Some(size), ..Default::default() });
}

/// The sizes that the content of `every_kind_of_style_looks_as_it_is_here` shows, by kind: where it follows its style, and
/// where it has its own.
fn sizes_shown(s: &Session, ids: &[ItemId]) -> Vec<(StyleKind, f64, f64)> {
    let d = &s.doc().unwrap().doc;
    let story = |at: usize| d.story(d.item(ids[at]).unwrap().text_frame().unwrap().story).unwrap();
    let text = |pos: usize| {
        let (st, format) = (story(2), story(2).format_after(pos));
        let of_paragraph = || d.styles.para(&st.paras[usize::from(pos > 4)].style).unwrap().chars.size;
        format.over.size.or_else(|| d.styles.char_style(&format.style).and_then(|c| c.chars.size)).or_else(of_paragraph).unwrap()
    };
    let tint = |at: usize| (f64::from(d.item(ids[at]).unwrap().fill.tint) * 10.0).round();
    let table = |at: usize| story(at).tables.values().next().unwrap();
    let inset = |c: usize| table(3).cell(0, c).unwrap().insets[0];
    let space = |at: usize| table(at).options.space_before;
    vec![
        (StyleKind::Paragraph, text(0), text(5)),
        (StyleKind::Character, text(2), text(7)),
        (StyleKind::Object, tint(0), tint(1)),
        (StyleKind::Cell, inset(0), inset(1)),
        (StyleKind::Table, space(3), space(4)),
    ]
}

/// Content takes the look of the style it has here, by its name or by a rule, in every kind of style; formatting of its
/// own stays. Without Map Styles it keeps the look it had. An update does the same.
#[test]
fn every_kind_of_style_looks_as_it_is_here() {
    let mut s = Session::new();
    new(&mut s, 1);
    let mut ids = vec![rect(&mut s, [0.0, 0.0, 20.0, 20.0]), rect(&mut s, [30.0, 0.0, 50.0, 20.0])];
    ids.push(frame(&mut s, [0.0, 30.0, 200.0, 90.0], "abcd\nefgh").0);
    for y in [100.0, 300.0] {
        let (id, story) = frame(&mut s, [0.0, y, 200.0, y + 150.0], "");
        run(&mut s, "text.select", json!({"story": story, "anchor": 0, "focus": 0}));
        run(&mut s, "table.insert", json!({"rows": 1, "cols": 2}));
        ids.push(id);
    }
    let items: Vec<ItemId> = ids.iter().map(|id| ItemId(*id)).collect();
    s.edit(|d, _| {
        style_of_every_kind(d, "Look", 2.0);
        let styles = d.styles.clone();
        for (at, own) in [(0, false), (1, true)] {
            let it = d.item_mut(items[at]).unwrap();
            it.object_style = "Look".into();
            styles.object_style("Look").unwrap().apply_to(it);
            if own {
                it.fill.tint = 0.5;
            }
        }
        let stories: Vec<StoryId> = items[2..].iter().map(|id| d.item(*id).unwrap().text_frame().unwrap().story).collect();
        let text = d.story_mut(stories[0]).unwrap();
        text.paras.iter_mut().for_each(|p| p.style = "Look".into());
        text.format_chars(2..4, |f| f.style = "Look".into());
        text.format_chars(7..9, |f| f.style = "Look".into());
        text.format_chars(5..9, |f| f.over.size = Some(5.0));
        for (story, own) in [(stories[1], false), (stories[2], true)] {
            let table = std::sync::Arc::make_mut(d.story_mut(story).unwrap().tables.values_mut().next().unwrap());
            table.style = "Look".into();
            table.options.space_before = if own { 5.0 } else { 2.0 };
            for c in 0..2 {
                let cell = table.cell_mut(0, c).unwrap();
                cell.set_style("Look", true);
                cell.insets = [if c == 1 { 5.0 } else { 2.0 }; 4];
            }
        }
        Ok(())
    })
    .unwrap();
    let source = s.doc().unwrap().doc.link_id.clone();
    let shown = |size: f64| StyleKind::ALL.map(|kind| (kind, size, 5.0)).to_vec();
    assert_eq!(sizes_shown(&s, &items), shown(2.0));
    run(&mut s, "conveyor.collect", json!({"ids": ids, "set": true}));

    new(&mut s, 1);
    s.edit(|d, _| {
        style_of_every_kind(d, "Look", 3.0);
        style_of_every_kind(d, "Other", 4.0);
        Ok(())
    })
    .unwrap();
    for (map, rule, size) in [(true, false, 3.0), (false, false, 2.0), (true, true, 4.0)] {
        if rule {
            for kind in StyleKind::ALL.into_iter().filter(|kind| *kind != StyleKind::Object) {
                run(&mut s, "style.mapping.set", json!({"source": source, "kind": kind.id(), "rules": [{"from": "Look", "to": "Other"}]}));
            }
        }
        let case = format!("Map Styles {map}, rule {rule}");
        let mut want = shown(size);
        // Object styles take no rule: the one of the same name is used.
        want.iter_mut().filter(|(kind, ..)| rule && *kind == StyleKind::Object).for_each(|(_, size, _)| *size = 3.0);
        let placed = run(&mut s, "conveyor.place", json!({"x": 0, "y": 0, "link": true, "mapStyles": map, "keep": true}))["ids"].clone();
        let copies: Vec<ItemId> = placed.as_array().unwrap().iter().map(|id| ItemId(id.as_u64().unwrap())).collect();
        assert_eq!(sizes_shown(&s, &copies), want, "{case}");
        let edits = |s: &mut Session| run(s, "content.links", json!({})).as_array().unwrap().iter().any(|row| row["localEdits"] != json!([]));
        assert!(!edits(&mut s), "{case}: what came from a style is no local edit");
        run(&mut s, "content.update", json!({"ids": placed}));
        assert_eq!(sizes_shown(&s, &copies), want, "{case}, updated");
        run(&mut s, "edit.undo", json!({}));
        run(&mut s, "edit.undo", json!({}));
    }
}

/// `a` with styles Head (24 pt) and Quote, `b` active with Head at 12 pt; the story in `a` uses both.
fn styled() -> (Session, u64) {
    let mut s = Session::new();
    new(&mut s, 1);
    let style = |s: &mut Session, name: &str, size: f64| run(s, "style.paragraph.create", json!({"name": name, "chars": {"size": size}}));
    style(&mut s, "Head", 24.0);
    style(&mut s, "Quote", 9.0);
    let (id, story) = frame(&mut s, [36.0, 36.0, 236.0, 136.0], "Head\nQuote");
    s.edit(|d, _| {
        let st = d.story_mut(StoryId(story)).unwrap();
        st.paras[0].style = "Head".into();
        st.paras[1].style = "Quote".into();
        Ok(())
    })
    .unwrap();
    run(&mut s, "conveyor.collect", json!({"ids": [id]}));
    new(&mut s, 1);
    style(&mut s, "Head", 12.0);
    (s, id)
}

fn styles_of(s: &Session, item: &Value) -> Vec<String> {
    let d = &s.doc().unwrap().doc;
    let story = d.item(ItemId(item.as_u64().unwrap())).unwrap().text_frame().unwrap().story;
    d.story(story).unwrap().paras.iter().map(|p| p.style.clone()).collect()
}

fn size(s: &Session, style: &str) -> Option<f64> {
    s.doc().unwrap().doc.styles.para(style).and_then(|p| p.chars.size)
}

/// With Map Styles a style of the same name is this document's; without it the content keeps its
/// look, under a name an update finds again.
#[test]
fn styles_map_by_name_or_keep_the_source() {
    let (mut s, _) = styled();
    let by_name = run(&mut s, "conveyor.place", json!({"x": 0, "y": 0, "link": true, "keep": true}));
    assert_eq!(styles_of(&s, &by_name["ids"][0]), ["Head", "Quote"]);
    assert_eq!((size(&s, "Head"), size(&s, "Quote")), (Some(12.0), Some(9.0)));
    assert_eq!((&by_name["styles"]["mapped"]["paragraph"]["Head"], &by_name["styles"]["added"]["paragraph"]), (&json!("Head"), &json!(["Quote"])));
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(size(&s, "Quote"), None, "the styles go with the placement");

    let kept = run(&mut s, "conveyor.place", json!({"x": 0, "y": 0, "link": true, "mapStyles": false}));
    let item = kept["ids"][0].clone();
    assert_eq!(styles_of(&s, &item), ["Head 2", "Quote"]);
    assert_eq!((size(&s, "Head"), size(&s, "Head 2")), (Some(12.0), Some(24.0)));
    let count = s.doc().unwrap().doc.styles.paragraph.len();
    run(&mut s, "file.activate", json!({"index": 0}));
    run(&mut s, "style.paragraph.edit", json!({"name": "Quote", "chars": {"size": 7}}));
    let story = s.doc().unwrap().doc.stories.values().next().unwrap().id.0;
    run(&mut s, "story.replaceRange", json!({"story": story, "start": 0, "end": 4, "text": "HEAD"}));
    run(&mut s, "file.activate", json!({"index": 1}));
    run(&mut s, "content.update", json!({}));
    assert_eq!(styles_of(&s, &item), ["Head 2", "Quote 2"], "the unchanged copy is used again");
    assert_eq!(s.doc().unwrap().doc.styles.paragraph.len(), count + 1);
}

/// The document's own rules come first; one whose style is gone is skipped and said.
#[test]
fn custom_rules_choose_the_styles_of_linked_content() {
    let (mut s, _) = styled();
    for name in ["Body", "Web/Quote"] {
        run(&mut s, "style.paragraph.create", json!({"name": name}));
    }
    let source = s.docs[0].doc.link_id.clone();
    let set = |s: &mut Session, rules: Value| s.execute("style.mapping.set", &json!({"source": source, "kind": "paragraph", "rules": rules}));
    for (rules, why) in [
        (json!([{"from": "Head", "to": "Head"}]), "itself"),
        (json!([{"from": "Head", "to": "Body"}, {"from": "Head", "to": "Head"}]), "itself"),
        (json!([{"from": "Head", "to": "Body"}, {"from": "Head", "to": "Web/Quote"}]), "twice"),
        (json!([{"from": "Head", "to": "Nowhere"}]), "doesn't exist"),
        (json!((0..201).map(|i| json!({"from": format!("s{i}"), "to": "Body"})).collect::<Vec<_>>()), "at most"),
    ] {
        let e = set(&mut s, rules).unwrap_err().to_string();
        assert!(e.contains(why), "{e}");
    }
    let object = json!({"source": source, "kind": "object", "rules": [{"from": "Look", "to": "[Basic Text Frame]"}]});
    let e = s.execute("style.mapping.set", &object).unwrap_err().to_string();
    assert!(e.contains("by name only"), "{e}");
    assert_eq!(run(&mut s, "style.mapping.list", json!({}))["mappings"], json!([]));
    set(&mut s, json!([{"from": "Head", "to": "Body"}])).unwrap();
    let r = run(&mut s, "conveyor.place", json!({"x": 0, "y": 0, "link": true}));
    assert_eq!(styles_of(&s, &r["ids"][0]), ["Body", "Quote"]);
    run(&mut s, "style.delete", json!({"kind": "paragraph", "names": ["Body"]}));
    run(&mut s, "file.activate", json!({"index": 0}));
    let story = s.doc().unwrap().doc.stories.values().next().unwrap().id.0;
    run(&mut s, "story.replaceRange", json!({"story": story, "start": 0, "end": 4, "text": "HEAD"}));
    run(&mut s, "file.activate", json!({"index": 1}));
    let updated = run(&mut s, "content.update", json!({}));
    assert_eq!(updated["warnings"], json!(["style Body no longer exists; the rule was skipped"]));
    assert_eq!(styles_of(&s, &r["ids"][0]), ["Head", "Quote"]);
}

/// A rule for a group maps its styles by their names in the other group.
#[test]
fn a_group_rule_maps_the_styles_of_the_group() {
    use designcraft_doc::{StyleMapping, StyleRule};
    let mut s = Session::new();
    new(&mut s, 1);
    for name in ["Web/Head", "Web/Deep/Head"] {
        run(&mut s, "style.paragraph.create", json!({"name": name}));
    }
    let rule = |from: &str, to: &str| StyleRule { from: from.into(), to: to.into(), group: true };
    let rules = vec![rule("Print", "Web"), rule("Print/Inner", "Web/Deep")];
    let mapping = [StyleMapping { source: "x".into(), source_name: String::new(), kind: StyleKind::Paragraph, rules }];
    let d = &s.doc().unwrap().doc;
    let to = |name: &str| match super::styles::custom(d, &mapping, StyleKind::Paragraph, name) {
        super::styles::Custom::To(to) => to,
        super::styles::Custom::Gone(to) => format!("no {to}"),
        super::styles::Custom::No => "-".into(),
    };
    let got = ["Print/Head", "Print/Inner/Head", "Print/Body", "Printed/Head", "Head"].map(to);
    assert_eq!(got, ["Web/Head", "Web/Deep/Head", "no Web/Body", "-", "-"]);
}

/// A linked story of a build that knew only the older record opens unchanged, says what that record
/// says, and gets the new one with its first update.
#[test]
fn an_older_link_reads_and_moves_on_with_an_update() {
    let mut s = Session::new();
    new(&mut s, 1);
    let (_, parent) = frame(&mut s, [36.0, 36.0, 136.0, 60.0], "one");
    let child = run(&mut s, "story.placeAndLink", json!({"story": parent, "rect": [200, 36, 300, 60]}))["story"].as_u64().unwrap();
    std::sync::Arc::make_mut(&mut s.doc_mut().unwrap().doc).link_id.clear();
    let bytes = run(&mut s, "file.serialize", json!({}))["base64"].clone();
    let mut t = Session::new();
    run(&mut t, "file.openBytes", json!({"name": "old.designcraft", "base64": bytes}));
    let row = |t: &mut Session| run(t, "content.info", json!({"story": child}));
    assert_eq!((&row(&mut t)["status"], &row(&mut t)["legacy"]), (&json!("ok"), &json!(true)));
    assert!(!t.doc().unwrap().is_dirty() && t.doc().unwrap().doc.link_id.is_empty());
    run(&mut t, "story.setText", json!({"story": parent, "text": "two"}));
    assert_eq!(row(&mut t)["status"], "modified");
    run(&mut t, "content.update", json!({}));
    let now = row(&mut t);
    assert_eq!((&now["status"], now["legacy"].is_null(), text(&t, child)), (&json!("ok"), true, "two".to_string()));
    let d = &t.doc().unwrap().doc;
    let step = d.story(StoryId(child)).unwrap().link;
    assert_eq!(step, Some((StoryId(parent), d.story(StoryId(parent)).unwrap().rev)), "older builds still follow it");
}

/// Content rows are asked for and counted apart, and a placed page lists what came with it.
#[test]
fn the_links_lists_keep_content_apart() {
    let dir = tempfile::tempdir().unwrap();
    let png = designcraft_render::Rendered { width: 2, height: 2, pixels: vec![200; 16] }.to_png();
    let path = dir.path().join("page.designcraft");
    let mut s = Session::new();
    new(&mut s, 1);
    run(&mut s, "file.place", json!({"base64": crate::cmd::base64_encode(&png), "name": "logo.png", "x": 10, "y": 10}));
    rect(&mut s, [100.0, 100.0, 120.0, 120.0]);
    save_as(&mut s, &path);
    new(&mut s, 1);
    let page = run(&mut s, "file.place", json!({"path": path, "layoutPage": 1, "x": 0, "y": 0}))["id"].as_u64().unwrap();
    let parent = rect(&mut s, [300.0, 300.0, 320.0, 320.0]);
    let child = run(&mut s, "content.placeAndLink", json!({"ids": [parent], "x": 0, "y": 400}))["ids"][0].as_u64().unwrap();
    run(&mut s, "object.opacity", json!({"ids": [parent], "opacity": 0.5}));
    assert_eq!(run(&mut s, "links.list", json!({})).as_array().unwrap().len(), 1, "files alone");
    let rows = run(&mut s, "links.list", json!({"content": true}));
    let row = |key: &str| rows.as_array().unwrap().iter().find(|r| r[key] == true).unwrap().clone();
    assert_eq!((&row("contentLink")["item"], &row("contentLink")["status"]), (&json!(child), &json!("modified")));
    let placed = row("placedPage");
    assert_eq!((&placed["item"], &placed["documentPage"], &placed["status"]), (&json!(page), &json!(1), &json!("ok")));
    assert_eq!((placed["children"].as_array().unwrap().len(), &placed["children"][0]["name"]), (1, &json!("logo.png")));
    let summary = run(&mut s, "links.summary", json!({}));
    assert_eq!((&summary["modified"], &summary["content"]["modified"][0]["item"]), (&json!([]), &json!(child)));
}
