//! The primary text frame of parent pages: a new document has it on its parent, the pages override
//! it, and the primary story moves into the frame of a parent applied to a page.
use std::sync::Arc;

use designcraft_doc::{Document, ItemId, SpreadRef, StoryId};
use designcraft_engine::Session;
use serde_json::{Value, json};

fn new_document(params: Value) -> (Session, StoryId) {
    let mut s = Session::new();
    s.execute("file.new", &params).unwrap();
    let sid = doc(&s).settings.primary_story.unwrap();
    (s, sid)
}

fn doc(s: &Session) -> Arc<Document> {
    s.doc().unwrap().doc.clone()
}

fn type_words(s: &mut Session, sid: StoryId, count: usize) {
    s.execute("text.select", &json!({"story": sid.0, "anchor": 0, "focus": 0})).unwrap();
    s.execute("text.insert", &json!({"text": "Words keep coming and the page fills up quickly with them. ".repeat(count)})).unwrap();
}

/// The primary frame of each page of parent `parent`, marked with the command.
fn mark(s: &mut Session, parent: usize) {
    let frames: Vec<u64> = doc(s).parents[parent].items.iter().map(|it| it.id.0).collect();
    s.execute("object.primaryTextFrame", &json!({"ids": frames, "on": true})).unwrap();
}

/// Parent B with a primary text frame of two columns, `inset` points inside its margins, on each page.
fn add_parent_b(s: &mut Session, inset: f64) {
    s.execute("layout.parents.new", &json!({"prefix": "B"})).unwrap();
    let d = doc(s);
    let at = d.parents.len() - 1;
    for page in &d.parents[at].pages {
        let r = page.margin_rect().inset(-inset);
        let spread = json!({"kind": "parent", "index": at});
        let r = s.execute("frame.create", &json!({"spread": spread, "rect": [r.x0, r.y0, r.x1, r.y1], "content": "text", "caret": false})).unwrap();
        s.execute("object.textFrameOptions", &json!({"ids": [r["id"]], "columns": 2})).unwrap();
    }
    mark(s, at);
}

/// Each page shows one text frame: its own, which overrides the primary frame of its parent page and
/// has its outline, columns and thread; the parent's is hidden under it.
fn assert_overrides(d: &Document, sid: StoryId) {
    d.check().unwrap();
    let frames = &d.story(sid).unwrap().frames;
    assert_eq!(frames.len(), d.page_count());
    for (page, f) in frames.iter().enumerate() {
        assert_eq!(d.page_of_item(*f), Some(page), "the thread runs in page order");
        let it = d.item(*f).unwrap();
        let (parent, shift) = d.primary_frame_for_page(page).unwrap();
        assert_eq!(it.overrides, Some(parent), "page {page}");
        let from = d.item(parent).unwrap();
        let (a, b) = (it.bounds(), from.bounds());
        assert!((a.x0 - b.x0 - shift.x).abs() < 1e-6 && (a.width() - b.width()).abs() < 1e-6 && (a.y0 - b.y0 - shift.y).abs() < 1e-6, "page {page}");
        assert_eq!(it.text_frame().unwrap().options.columns, from.text_frame().unwrap().options.columns);
        assert!(from.is_primary_text_frame() && !it.is_primary_text_frame());
        let (si, pi) = d.page_loc(page).unwrap();
        assert!(d.shown_parent_items(SpreadRef::Doc(si), pi).iter().all(|s| s.item.text_frame().is_none()), "page {page}");
    }
}

#[test]
fn a_new_document_and_the_pages_reflow_adds_override_the_parents_primary_frames() {
    for params in [
        json!({"pages": 4, "facingPages": true, "columns": 2, "primaryTextFrame": true}),
        json!({"pages": 4, "facingPages": false, "primaryTextFrame": true}),
        json!({"pages": 4, "facingPages": true, "binding": "rightToLeft", "primaryTextFrame": true}),
    ] {
        let (mut s, sid) = new_document(params);
        let d = doc(&s);
        assert_eq!(d.parents[0].items.len(), d.parents[0].pages.len(), "one frame on each parent page");
        assert_overrides(&d, sid);
        type_words(&mut s, sid, 1000);
        let flowed = doc(&s);
        assert!(flowed.page_count() > d.page_count());
        assert_overrides(&flowed, sid);
        // Saved and opened again.
        let bytes = s.execute("file.serialize", &json!({})).unwrap();
        s.execute("file.openBytes", &json!({"name": "primary.designcraft", "base64": bytes["base64"]})).unwrap();
        assert_overrides(&doc(&s), sid);
    }
}

#[test]
fn a_page_that_changes_sides_overrides_the_other_parent_page() {
    let (mut s, sid) = new_document(json!({"pages": 4, "facingPages": true, "margins": 36, "primaryTextFrame": true}));
    type_words(&mut s, sid, 500);
    s.execute("layout.pages.delete", &json!({"pages": [0]})).unwrap();
    assert_overrides(&doc(&s), sid);
}

#[test]
fn applying_a_parent_moves_the_primary_story_into_its_frame_in_one_undo_step() {
    let (mut s, sid) = new_document(json!({"pages": 3, "primaryTextFrame": true}));
    type_words(&mut s, sid, 450);
    // Smaller frames than A's: the text needs more pages.
    add_parent_b(&mut s, 60.0);
    // Local edits of the frame on page 1 go: it takes the new parent's.
    let frames = doc(&s).story(sid).unwrap().frames.clone();
    s.execute("transform.move", &json!({"ids": [frames[0].0], "dx": 9, "dy": 9})).unwrap();
    let before = doc(&s);
    let undo = s.doc().unwrap().history.undo.len();
    let r = s.execute("layout.pages.applyParent", &json!({"pages": "all", "parent": "B"})).unwrap();
    assert_eq!(r["unflowed"], json!([]));
    let d = doc(&s);
    assert_eq!(s.doc().unwrap().history.undo.len(), undo + 1);
    assert!(d.page_count() > before.page_count(), "reflow adds the pages the smaller frames need");
    assert_overrides(&d, sid);
    let story = d.story(sid).unwrap();
    assert_eq!(story.frames[..frames.len()], frames, "the same thread");
    assert_eq!(story.text, before.story(sid).unwrap().text);
    assert_eq!(d.item(frames[0]).unwrap().text_frame().unwrap().options.columns, 2);
    s.execute("edit.undo", &json!({})).unwrap();
    assert!(Arc::ptr_eq(&doc(&s), &before));
}

#[test]
fn a_parent_without_a_primary_frame_leaves_the_frame_and_the_pages() {
    let (mut s, sid) = new_document(json!({"pages": 4, "primaryTextFrame": true}));
    s.execute("layout.parents.new", &json!({"prefix": "C"})).unwrap();
    s.execute("layout.parents.new", &json!({"prefix": "D", "basedOn": "A"})).unwrap();
    // Reflow is for the text: take the pages it leaves, all with text on them.
    type_words(&mut s, sid, 500);
    let before = doc(&s);
    let frames = before.story(sid).unwrap().frames.clone();
    let place = |d: &Document, f: ItemId| (d.item(f).unwrap().bounds(), d.item(f).unwrap().text_frame().unwrap().options.clone());
    for (page, parent) in [(1, json!("C")), (0, Value::Null)] {
        let r = s.execute("layout.pages.applyParent", &json!({"pages": [page], "parent": parent})).unwrap();
        assert_eq!(r["unflowed"], json!([page]));
        let d = doc(&s);
        assert_eq!(d.item(frames[page]).unwrap().overrides, None);
        assert_eq!(place(&d, frames[page]), place(&before, frames[page]));
        assert_eq!(d.story(sid).unwrap().frames, frames);
    }
    // D shows A's frame, which the page overrides already: an edited frame keeps its edits.
    s.execute("transform.move", &json!({"ids": [frames[2].0], "dx": 9, "dy": 9})).unwrap();
    let edited = doc(&s);
    let r = s.execute("layout.pages.applyParent", &json!({"pages": [2], "parent": "D"})).unwrap();
    assert_eq!(r["unflowed"], json!([]));
    let d = doc(&s);
    assert_eq!(d.item(frames[2]), edited.item(frames[2]));
    assert_eq!(d.page_count(), before.page_count());
    d.check().unwrap();
}

/// Applying a parent changes no page count unless it changes the primary story's frames, whatever
/// Smart Text Reflow would do after another command (#3407).
#[test]
fn applying_a_parent_that_changes_no_primary_frame_adds_and_removes_no_page() {
    let (mut s, _) = new_document(json!({"pages": 8, "primaryTextFrame": true}));
    s.execute("layout.pages.applyParent", &json!({"pages": [0], "parent": "A"})).unwrap();
    assert_eq!(doc(&s).page_count(), 8);
}

#[test]
fn a_copy_of_a_primary_frame_on_a_page_is_an_ordinary_frame() {
    let (mut s, _) = new_document(json!({"pages": 1, "facingPages": false, "primaryTextFrame": true}));
    let parent = doc(&s).parents[0].items[0].id;
    s.execute("selection.set", &json!({"ids": [parent.0]})).unwrap();
    s.execute("edit.copy", &json!({})).unwrap();
    let r = s.execute("edit.paste", &json!({"spread": 0})).unwrap();
    let copy = ItemId(r["ids"][0].as_u64().unwrap());
    let d = doc(&s);
    assert!(matches!(d.find(copy).unwrap().spread, SpreadRef::Doc(0)));
    assert!(!d.item(copy).unwrap().is_primary_text_frame());
    assert!(d.item(parent).unwrap().is_primary_text_frame());
}

/// A copy of a page hides the parent items the page hides, primary or not: they don't show under
/// its copies of their overrides.
#[test]
fn a_copied_page_keeps_its_overridden_parent_items_hidden() {
    for (command, params) in
        [("layout.pages.duplicateSpread", json!({"spread": 0})), ("layout.createAlternate", json!({"name": "Wide", "width": 900, "height": 600}))]
    {
        let mut s = Session::new();
        s.execute("file.new", &json!({"pages": 1, "facingPages": false})).unwrap();
        s.execute("frame.create", &json!({"spread": {"kind": "parent", "index": 0}, "rect": [100, 100, 200, 200]})).unwrap();
        s.execute("layout.overrideParentItems", &json!({"page": 0})).unwrap();
        s.execute(command, &params).unwrap();
        let d = doc(&s);
        assert_eq!(d.page_count(), 2, "{command}");
        for (_, si, _) in d.pages() {
            assert_eq!(d.spreads[si].items.len(), 1, "{command}");
            assert!(d.shown_parent_items(SpreadRef::Doc(si), 0).is_empty(), "{command}");
        }
    }
}

/// Text placed with autoflow into the primary frame goes on in the parent's frame, its columns
/// included, not in a frame per column.
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn placed_text_autoflows_through_the_parents_frame_on_the_pages_it_adds() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("long.txt");
    std::fs::write(&path, "Words keep coming and the page fills up quickly with them. ".repeat(600)).unwrap();
    let (mut s, sid) = new_document(json!({"pages": 1, "facingPages": false, "columns": 2, "primaryTextFrame": true}));
    let frame = doc(&s).story(sid).unwrap().frames[0];
    let r = s.execute("file.place", &json!({"path": path, "frame": frame.0, "autoflow": true})).unwrap();
    assert!(r["pagesAdded"].as_u64().unwrap() > 1, "{r}");
    assert_eq!((&r["overset"], &r["story"]), (&json!(false), &json!(sid.0)));
    assert_overrides(&doc(&s), sid);
}

/// The groups `frame` follows its parent's frame in.
fn follows(d: &Document, frame: ItemId) -> Vec<&'static str> {
    d.item(frame).unwrap().follows.as_ref().map(|f| f.groups().iter().map(|g| g.name()).collect()).unwrap_or_default()
}

fn parent_frames(d: &Document, parent: usize) -> Vec<u64> {
    d.parents[parent].items.iter().map(|it| it.id.0).collect()
}

/// A change of the parent's primary text frames reaches the frames of the pages, and the text flows once, in the same
/// undo step. The text itself is the thread's: what is typed on the parent stays there.
#[test]
fn the_pages_frames_follow_the_parents_primary_frames_in_all_but_the_text() {
    for facing in [true, false] {
        let (mut s, sid) = new_document(json!({"pages": 4, "facingPages": facing, "primaryTextFrame": true}));
        type_words(&mut s, sid, 500);
        let before = doc(&s);
        for f in &before.story(sid).unwrap().frames {
            let groups = follows(&before, *f);
            let page = before.page_of_item(*f).unwrap() + 1;
            assert!(groups.len() == 7 && !groups.contains(&"content"), "facing: {facing}, page {page}: {groups:?}");
        }
        let (frames, undo) = (parent_frames(&before, 0), s.doc().unwrap().history.undo.len());
        s.execute("object.textFrameOptions", &json!({"ids": frames, "columns": 2, "inset": 90})).unwrap();
        let d = doc(&s);
        assert_eq!(s.doc().unwrap().history.undo.len(), undo + 1);
        assert!(d.page_count() > before.page_count(), "smaller frames need more pages");
        assert_overrides(&d, sid);
        s.execute("edit.undo", &json!({})).unwrap();
        assert!(Arc::ptr_eq(&doc(&s), &before));

        let on_parent = before.item(ItemId(frames[0])).unwrap().text_frame().unwrap().story;
        s.execute("story.setText", &json!({"story": on_parent.0, "text": "Body text here"})).unwrap();
        assert_eq!(doc(&s).story(sid).unwrap().text, before.story(sid).unwrap().text);

        // Without its mark the parent's frame is still the one the pages' frames follow.
        s.execute("object.primaryTextFrame", &json!({"ids": frames, "on": false})).unwrap();
        s.execute("object.fill", &json!({"ids": frames, "swatch": "[Paper]"})).unwrap();
        let d = doc(&s);
        for f in &d.story(sid).unwrap().frames {
            let it = d.item(*f).unwrap();
            assert_eq!((it.fill.swatch.as_str(), it.text_frame().unwrap().options.primary), ("[Paper]", false));
        }
    }
}

/// A frame on a page that changed sides, and one that took the place of another parent's, follow the parent's frame they
/// override now. The first keeps the place it has until that one changes.
#[test]
fn a_relinked_frame_follows_the_parents_frame_it_overrides_now() {
    let margins = json!({"top": 36, "bottom": 36, "inside": 90, "outside": 36});
    let (mut s, sid) = new_document(json!({"pages": 5, "facingPages": true, "margins": margins, "primaryTextFrame": true}));
    type_words(&mut s, sid, 300);
    s.execute("layout.pages.delete", &json!({"pages": [0]})).unwrap();
    let parents = parent_frames(&doc(&s), 0);
    s.execute("object.effects", &json!({"ids": parents, "opacity": 0.5})).unwrap();
    let d = doc(&s);
    for f in &d.story(sid).unwrap().frames {
        let it = d.item(*f).unwrap();
        let (parent, shift) = d.primary_frame_for_page(d.page_of_item(*f).unwrap()).unwrap();
        assert_eq!((it.overrides, it.opacity), (Some(parent), 0.5));
        assert!((it.bounds().x0 - d.item(parent).unwrap().bounds().x0 - shift.x).abs() < 1e-6);
        assert_eq!(follows(&d, *f).len(), 7);
    }

    add_parent_b(&mut s, 20.0);
    s.execute("layout.pages.applyParent", &json!({"pages": "all", "parent": "B"})).unwrap();
    let parents = parent_frames(&doc(&s), 1);
    s.execute("transform.move", &json!({"ids": parents, "dx": 0, "dy": 12})).unwrap();
    assert_overrides(&doc(&s), sid);
}
