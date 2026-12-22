//! What waits in the place cursor, when other commands change the document or which one is active.

use designcraft_doc::{Content, ItemId, StoryId};
use serde_json::{Value, json};

use super::place_pages_tests::pdf;
use super::place_replace_tests::{png, session, shown};
use super::{base64_encode, to_bytes};
use crate::Session;

fn waiting(s: &Session) -> Vec<String> {
    let Some(st) = s.active() else { return Vec::new() };
    s.loaded.iter().chain(&s.loaded_queue).map(|entry| entry.name(&st.doc).to_string()).collect()
}

fn load(s: &mut Session, name: &str, width: u32) {
    s.execute("place.load", &json!({"base64": png(width, 10), "name": name, "append": true})).unwrap();
}

/// A layout document of one page with one frame on it, as `place.load` takes it.
fn layout_file() -> Value {
    let mut s = session();
    s.execute("frame.create", &json!({"rect": [10, 10, 60, 60]})).unwrap();
    json!({"base64": base64_encode(&to_bytes(&s.doc().unwrap().doc).unwrap()), "name": "layout.designcraft"})
}

/// The cursor and its tool agree, and the next file placed after what waits is the one a click places.
fn next_file_lands(s: &mut Session, case: &str) {
    assert_eq!(s.tool_id() == "placeGun", s.loaded.is_some(), "{case}: the tool");
    let before = waiting(s).len();
    load(s, "next.png", 77);
    assert_eq!(waiting(s).len(), before + 1, "{case}: {:?}", waiting(s));
    for _ in 0..before {
        s.execute("place.skip", &json!({})).unwrap();
    }
    let id = s.execute("place.drop", &json!({"x": 200, "y": 200})).unwrap()["id"].as_u64().unwrap();
    assert_eq!(shown(s, id).as_deref(), Some("next.png"), "{case}");
}

#[test]
fn three_files_loaded_one_by_one_leave_the_cursor_as_they_are_undone() {
    let mut s = session();
    for (name, width) in [("a.png", 20), ("b.png", 21), ("c.png", 22)] {
        load(&mut s, name, width);
    }
    s.execute("place.cycle", &json!({"dir": -1})).unwrap();
    assert_eq!(waiting(&s), ["c.png", "a.png", "b.png"]);
    s.execute("edit.undo", &json!({})).unwrap();
    assert_eq!(waiting(&s), ["a.png", "b.png"], "the current file was the one undone");
    s.execute("edit.undo", &json!({})).unwrap();
    assert_eq!(waiting(&s), ["a.png"]);
    s.execute("edit.redo", &json!({})).unwrap();
    assert_eq!(waiting(&s), ["a.png"]);
    next_file_lands(&mut s, "two undone, one redone");
}

/// Undo of a load takes the file out of the cursor, also when the page shows the same file and so keeps its asset.
#[test]
fn undoing_the_load_of_a_picture_already_on_the_page_takes_it_out_of_the_cursor() {
    let mut s = session();
    let placed = s.execute("file.place", &json!({"base64": png(20, 10), "name": "a.png", "x": 10, "y": 10})).unwrap()["id"].as_u64().unwrap();
    load(&mut s, "a.png", 20);
    load(&mut s, "a.png", 20);
    assert_eq!(s.doc().unwrap().doc.assets.len(), 1, "one asset for all three");
    s.execute("guide.add", &json!({"orientation": "vertical", "position": 20})).unwrap();
    s.execute("edit.undo", &json!({})).unwrap();
    assert_eq!(waiting(&s), ["a.png", "a.png"], "undoing a later edit");
    assert_eq!(s.execute("edit.undo", &json!({})).unwrap()["undone"], crate::place_cursor::STEP_LOAD);
    assert_eq!(waiting(&s), ["a.png"], "the second load undone");
    s.execute("edit.undo", &json!({})).unwrap();
    assert_eq!(waiting(&s), Vec::<String>::new(), "both undone");
    assert_eq!(s.tool_id(), "selection");
    s.execute("edit.redo", &json!({})).unwrap();
    assert_eq!(waiting(&s), Vec::<String>::new(), "a redo doesn't load it again");
    assert_eq!(shown(&s, placed).as_deref(), Some("a.png"));
    next_file_lands(&mut s, "a load of the same picture undone and redone");
}

#[test]
fn revert_and_reopen_leave_nothing_that_cannot_be_placed() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("doc.designcraft");
    let mut s = session();
    load(&mut s, "a.png", 20);
    s.execute("file.saveAs", &json!({"path": file})).unwrap();
    load(&mut s, "b.png", 21);
    s.execute("file.revert", &json!({})).unwrap();
    let live = |s: &Session| {
        let d = &s.doc().unwrap().doc;
        s.loaded.iter().chain(&s.loaded_queue).filter_map(crate::LoadedPlace::asset).all(|id| d.assets.contains_key(&id))
    };
    assert!(live(&s), "{:?}", waiting(&s));
    assert!(!waiting(&s).contains(&"b.png".to_string()), "{:?}", waiting(&s));
    next_file_lands(&mut s, "after Revert");

    load(&mut s, "c.png", 22);
    s.execute("file.close", &json!({})).unwrap();
    assert!(s.loaded.is_none() && s.loaded_queue.is_empty());
    s.execute("file.open", &json!({"path": file})).unwrap();
    next_file_lands(&mut s, "closed and opened again");
}

#[test]
fn a_page_and_a_picture_wait_together_and_undo_takes_only_the_picture() {
    let mut s = session();
    let files = json!([{"base64": png(20, 10), "name": "a.png"}, layout_file()]);
    s.execute("place.load", &json!({"files": files, "append": true})).unwrap();
    assert_eq!(waiting(&s), ["a.png", "layout.designcraft"]);
    s.execute("edit.undo", &json!({})).unwrap();
    assert_eq!(waiting(&s), ["layout.designcraft"], "a page is in no document before it is placed");
    next_file_lands(&mut s, "a page waits");

    // Another document has a cursor of its own.
    s.execute("place.load", &layout_file()).unwrap();
    s.execute("file.new", &json!({})).unwrap();
    assert!(s.loaded.is_none(), "{:?}", waiting(&s));
}

/// The one use of a picture is relinked while the same picture waits in the cursor: the one waiting stays as it is,
/// whether the new file is in the document already or not.
#[test]
fn a_relink_of_the_placed_picture_leaves_the_waiting_one() {
    let dir = tempfile::tempdir().unwrap();
    let path = |name: &str, width: u32| {
        let path = dir.path().join(name);
        std::fs::write(&path, crate::cmd::base64_decode(&png(width, 10))).unwrap();
        path
    };
    let (a, b) = (path("a.png", 20), path("b.png", 30));
    for b_is_placed in [false, true] {
        let mut s = session();
        let id = s.execute("file.place", &json!({"path": a, "x": 10, "y": 10})).unwrap()["id"].as_u64().unwrap();
        if b_is_placed {
            s.execute("file.place", &json!({"path": b, "x": 100, "y": 10})).unwrap();
        }
        s.execute("place.load", &json!({"path": a, "append": true})).unwrap();
        s.execute("links.relink", &json!({"item": id, "path": b})).unwrap();
        assert_eq!(shown(&s, id).as_deref(), Some("b.png"), "b is placed: {b_is_placed}");
        assert_eq!(waiting(&s), ["a.png"], "b is placed: {b_is_placed}");
        next_file_lands(&mut s, "a relink");
    }
}

/// New Document with its preview on makes another document active: what waited belongs to the one before.
#[test]
fn a_document_made_from_the_preview_starts_with_an_empty_cursor() {
    for (case, file) in [("a picture", json!({"base64": png(20, 10), "name": "old.png"})), ("a page", layout_file())] {
        let mut s = session();
        s.execute("place.load", &file).unwrap();
        s.preview_new_document(&json!({})).unwrap();
        s.keep_new_document_preview().unwrap();
        assert!(s.tool_id() != "placeGun", "{case}");
        // As the window asks: whether files wait, then the next file after them.
        let append = s.loaded.is_some();
        s.execute("place.load", &json!({"base64": png(33, 10), "name": "new.png", "append": append})).unwrap();
        assert_eq!(waiting(&s), ["new.png"], "{case} waited in the other document");
    }
}

/// A script that names a frame with words is refused when pictures would take their place, also with several pages.
#[test]
fn pages_placed_into_a_named_text_frame_leave_its_words() {
    let mut s = session();
    let made = s.execute("frame.create", &json!({"rect": [50, 50, 150, 150], "content": "text", "text": "Words"})).unwrap();
    let (frame, story) = (made["id"].as_u64().unwrap(), StoryId(made["story"].as_u64().unwrap()));
    let file = base64_encode(&pdf(&[(40, 40), (50, 50)]));
    for pages in ["1", "1-2"] {
        let r = s.execute("file.place", &json!({"base64": file, "name": "two.pdf", "frame": frame, "import": {"pages": pages}}));
        let d = &s.doc().unwrap().doc;
        assert!(matches!(d.item(ItemId(frame)).unwrap().content, Content::Text(_)), "pages {pages}: the frame shows a picture");
        assert!(d.story(story).is_some_and(|story| story.text.contains("Words")), "pages {pages}: the words are gone");
        assert!(r.is_err(), "pages {pages}: {r:?}");
    }
}
