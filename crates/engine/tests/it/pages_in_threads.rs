//! Pages inserted between the pages a story runs over: a story in primary text frames goes on through the new pages, any
//! other one skips them, and no thread changes its order. Smart Text Reflow takes no page away when a command adds some.
use designcraft_doc::{Document, ItemId, StoryId};
use designcraft_engine::Session;
use serde_json::{Value, json};

fn doc(s: &Session) -> &Document {
    &s.doc().unwrap().doc
}

/// A document of `pages` single pages whose primary story fills them.
fn flowed(pages: usize) -> (Session, StoryId) {
    let mut s = Session::new();
    s.execute("file.new", &json!({"pages": pages, "facingPages": false, "primaryTextFrame": true})).unwrap();
    let sid = doc(&s).settings.primary_story.unwrap();
    s.execute("text.select", &json!({"story": sid.0, "anchor": 0, "focus": 0})).unwrap();
    let mut words = 100;
    while doc(&s).page_count() <= pages {
        s.execute("text.insert", &json!({"text": "Words keep coming and the page fills up quickly with them. ".repeat(words)})).unwrap();
        words = 20;
    }
    (s, sid)
}

/// The page of each frame of `sid`, in thread order.
fn pages_of(d: &Document, sid: StoryId) -> Vec<usize> {
    d.story(sid).unwrap().frames.iter().map(|f| d.page_of_item(*f).unwrap()).collect()
}

fn undo_steps(s: &Session) -> usize {
    s.doc().unwrap().history.undo.len()
}

#[test]
fn the_primary_story_flows_through_pages_inserted_into_it_in_one_undo_step() {
    let (mut s, sid) = flowed(4);
    let (before, steps) = (doc(&s).clone(), undo_steps(&s));
    let old = before.story(sid).unwrap().frames.clone();
    let r = s.execute("layout.pages.insert", &json!({"after": 1, "count": 2})).unwrap();
    assert_eq!((&r["page"], &r["pages"], &r["threaded"]), (&json!(2), &json!(2), &json!(2)));
    let d = doc(&s);
    d.check().unwrap();
    let frames = &d.story(sid).unwrap().frames;
    assert_eq!(pages_of(d, sid), (0..frames.len()).collect::<Vec<_>>(), "one frame a page, in page order");
    assert_eq!(frames[..2], old[..2]);
    assert!(!old.contains(&frames[2]) && !old.contains(&frames[3]));
    for page in [2, 3] {
        assert_eq!(d.item(frames[page]).unwrap().overrides, d.primary_frame_for_page(page).map(|(id, _)| id));
    }
    assert_eq!(undo_steps(&s), steps + 1);
    s.execute("edit.undo", &json!({})).unwrap();
    assert!(*doc(&s) == before);
    // The commands that add one page do the same.
    let r = s.execute("layout.pages.add", &json!({"page": 1})).unwrap();
    assert_eq!((&r["pages"], &r["threaded"]), (&json!(1), &json!(1)));
}

/// Pages without a parent, pages outside the thread, and any page while Smart Text Reflow is off get no frame.
#[test]
fn pages_the_primary_story_does_not_reach_stay_empty() {
    for (params, reflow) in
        [(json!({"after": 1, "count": 2, "parent": null}), true), (json!({"before": 0, "count": 2}), true), (json!({"after": 1, "count": 2}), false)]
    {
        let (mut s, sid) = flowed(4);
        s.edit(|d, _| {
            d.settings.smart_text_reflow.enabled = reflow;
            Ok(())
        })
        .unwrap();
        let old = doc(&s).story(sid).unwrap().frames.clone();
        let r = s.execute("layout.pages.insert", &params).unwrap();
        assert_eq!(r["threaded"], 0, "{params}");
        assert_eq!(doc(&s).story(sid).unwrap().frames, old, "{params}");
        let first = params["after"].as_u64().map_or(0, |after| after as usize + 1);
        assert!([first, first + 1].iter().all(|page| !doc(&s).page_has_items(*page)), "{params}");
    }
}

/// Three frames threaded across pages 1 to 3, which override the parent's primary text frame when `primary`, in a document
/// whose primary story is another one or none.
fn other_story(primary: bool) -> (Session, StoryId) {
    let mut s = Session::new();
    s.execute("file.new", &json!({"pages": 3, "facingPages": false, "primaryTextFrame": primary})).unwrap();
    if primary {
        let sid = doc(&s).settings.primary_story.unwrap();
        s.edit(|d, _| {
            d.settings.primary_story = None;
            Ok(())
        })
        .unwrap();
        return (s, sid);
    }
    let mut frames = Vec::new();
    for spread in 0..3 {
        let frame = json!({"spread": spread, "rect": [50, 50, 250, 150], "content": "text", "caret": false});
        frames.push(s.execute("frame.create", &frame).unwrap()["id"].as_u64().unwrap());
    }
    for pair in frames.windows(2) {
        s.execute("text.thread", &json!({"from": pair[0], "to": pair[1]})).unwrap();
    }
    let sid = doc(&s).item(ItemId(frames[0])).unwrap().text_frame().unwrap().story;
    (s, sid)
}

/// A story that isn't the primary one flows through new pages only with Limit to Primary Text Frames off, and only in
/// primary text frames.
#[test]
fn other_stories_flow_through_new_pages_only_when_they_may() {
    for (primary, limited, want) in [(true, true, 0), (true, false, 1), (false, false, 0)] {
        let (mut s, sid) = other_story(primary);
        s.edit(|d, _| {
            d.settings.smart_text_reflow.limit_to_primary = limited;
            Ok(())
        })
        .unwrap();
        let old = doc(&s).story(sid).unwrap().frames.clone();
        let r = s.execute("layout.pages.insert", &json!({"after": 0, "count": 1})).unwrap();
        let case = format!("primary frames {primary}, limited {limited}");
        assert_eq!(r["threaded"], want, "{case}");
        let mut frames = doc(&s).story(sid).unwrap().frames.clone();
        assert_eq!(pages_of(doc(&s), sid).len(), 3 + want, "{case}");
        frames.retain(|f| old.contains(f));
        assert_eq!(frames, old, "{case}: the thread keeps its order");
    }
}

/// Between facing pages an odd number of pages in a flowing story becomes even, so that the later pages keep their sides,
/// unless Preserve Facing-Page Spreads is off. Add Page adds one page all the same.
#[test]
fn an_odd_number_of_pages_in_a_flowing_story_keeps_the_facing_pages() {
    let inserted = |command: &str, params: Value, preserve: bool| {
        let mut s = Session::new();
        s.execute("file.new", &json!({"pages": 6, "primaryTextFrame": true})).unwrap();
        s.edit(|d, _| {
            d.settings.smart_text_reflow.preserve_facing_spreads = preserve;
            Ok(())
        })
        .unwrap();
        let sid = doc(&s).settings.primary_story.unwrap();
        s.execute("text.select", &json!({"story": sid.0, "anchor": 0, "focus": 0})).unwrap();
        while doc(&s).page_count() < 7 {
            s.execute("text.insert", &json!({"text": "Words keep coming and the page fills up quickly with them. ".repeat(60)})).unwrap();
        }
        let r = s.execute(command, &params).unwrap();
        doc(&s).check().unwrap();
        (r["pages"].as_u64().unwrap(), r["threaded"].as_u64().unwrap())
    };
    let odd = json!({"after": 2, "count": 1});
    assert_eq!(inserted("layout.pages.insert", odd.clone(), true), (2, 2));
    assert_eq!(inserted("layout.pages.insert", odd, false), (1, 1));
    assert_eq!(inserted("layout.pages.insert", json!({"after": 2, "count": 1, "parent": null}), true), (1, 0));
    assert_eq!(inserted("layout.pages.add", json!({"page": 2}), true), (1, 1));
}

/// Applying a parent with an adjustment leaves the story's frame where the new parent's primary text frame puts it.
#[test]
fn a_frame_that_flows_into_a_new_parent_is_not_adjusted_as_well() {
    let mut s = Session::new();
    s.execute("file.new", &json!({"pages": 1, "facingPages": false, "margins": 36, "primaryTextFrame": true})).unwrap();
    s.execute("layout.parents.new", &json!({"prefix": "B"})).unwrap();
    s.edit(|d, _| {
        std::sync::Arc::make_mut(&mut d.parents[1]).pages[0].margins = designcraft_doc::Margins::uniform(100.0);
        Ok(())
    })
    .unwrap();
    let r = doc(&s).parents[1].pages[0].margin_rect();
    let frame = json!({"spread": {"kind": "parent", "index": 1}, "rect": [r.x0, r.y0, r.x1, r.y1], "content": "text", "caret": false});
    let id = s.execute("frame.create", &frame).unwrap()["id"].clone();
    s.execute("object.primaryTextFrame", &json!({"ids": [id], "on": true})).unwrap();
    s.execute("layout.pages.applyParent", &json!({"pages": [0], "parent": "B", "adjustLayout": true})).unwrap();
    let d = doc(&s);
    let flowed = d.story(d.settings.primary_story.unwrap()).unwrap().frames[0];
    let now = d.item(flowed).unwrap().bounds();
    assert!((now.x0 - r.x0).abs() < 0.01 && (now.x1 - r.x1).abs() < 0.01 && (now.y0 - r.y0).abs() < 0.01, "{now:?}, not {r:?}");
}

/// Lets Smart Text Reflow run or not, without an edit it would run after.
fn set_reflow(s: &mut Session, on: bool) {
    s.edit(|d, _| {
        d.settings.smart_text_reflow.enabled = on;
        Ok(())
    })
    .unwrap();
}

/// A document of `pages` single pages whose primary story holds `text`, whether that needs fewer pages or more.
fn typed(pages: usize, text: &str) -> (Session, StoryId) {
    let mut s = Session::new();
    s.execute("file.new", &json!({"pages": pages, "facingPages": false, "primaryTextFrame": true})).unwrap();
    let sid = doc(&s).settings.primary_story.unwrap();
    set_reflow(&mut s, false);
    s.execute("text.select", &json!({"story": sid.0, "anchor": 0, "focus": 0})).unwrap();
    s.execute("text.insert", &json!({"text": text})).unwrap();
    set_reflow(&mut s, true);
    assert_eq!(doc(&s).page_count(), pages);
    (s, sid)
}

/// A command that adds pages leaves the empty ones at the end of the primary story alone.
#[test]
fn adding_pages_removes_none() {
    for full in [true, false] {
        let last = if full { doc(&flowed(4).0).page_count() - 1 } else { 3 };
        for (command, params, added) in [
            ("layout.pages.insert", json!({"after": 1, "count": 2}), 2),
            ("layout.pages.insert", json!({"after": last, "count": 2}), 2),
            ("layout.pages.insert", json!({"count": 1}), 1),
            ("layout.pages.add", json!({"page": 1}), 1),
            ("layout.pages.addAtEnd", json!({}), 1),
            ("layout.pages.duplicatePage", json!({"page": 1}), 1),
            ("layout.pages.duplicatePage", json!({"page": 1, "atEnd": true}), 1),
            ("layout.pages.duplicateSpread", json!({"spread": 1}), 1),
        ] {
            let (mut s, _) = if full { flowed(4) } else { typed(4, "Short.") };
            let what = format!("{command} {params}, text on every page: {full}");
            let (before, steps) = (doc(&s).clone(), undo_steps(&s));
            let r = s.execute(command, &params).unwrap();
            let d = doc(&s);
            d.check().unwrap();
            assert_eq!(d.page_count(), before.page_count() + added, "{what}");
            assert!(before.pages().all(|(_, _, old)| d.pages().any(|(_, _, page)| page.id == old.id)), "{what}");
            assert!(r.get("total").is_none_or(|total| *total == d.page_count()), "{what}: {r}");
            assert_eq!(undo_steps(&s), steps + 1, "{what}");
            s.execute("edit.undo", &json!({})).unwrap();
            assert!(*doc(&s) == before, "{what}: undo");
        }
    }
}

/// The empty pages that adding pages leaves at the end go with the next edit.
#[test]
fn the_next_edit_removes_the_empty_pages_at_the_end() {
    let (mut s, _) = flowed(4);
    let pages = doc(&s).page_count();
    s.execute("layout.pages.insert", &json!({"after": 1, "count": 2})).unwrap();
    assert_eq!(doc(&s).page_count(), pages + 2);
    s.execute("frame.create", &json!({"rect": [10, 10, 20, 20], "content": "unassigned"})).unwrap();
    assert_eq!(doc(&s).page_count(), pages);
}

/// Text that has no room when pages are added still gets its pages, and the result counts these and names the new page where it is.
#[test]
fn a_page_added_after_overset_text_is_reported_where_it_ends_up() {
    for (command, params) in [
        ("layout.pages.insert", json!({"count": 1})),
        ("layout.pages.add", json!({"page": 0})),
        ("layout.pages.addAtEnd", json!({})),
        ("layout.pages.duplicatePage", json!({"page": 0})),
    ] {
        let (mut s, sid) = typed(1, &"Words keep coming and the page fills up quickly with them. ".repeat(300));
        let r = s.execute(command, &params).unwrap();
        let d = doc(&s);
        d.check().unwrap();
        assert!(d.page_count() > 2, "{command}: {r}");
        assert!(r.get("total").is_none_or(|total| *total == d.page_count()), "{command}: {r}");
        let page = r["page"].as_u64().unwrap() as usize;
        assert!(!pages_of(d, sid).contains(&page), "{command}: page {page} is one the text got");
        assert_eq!(pages_of(d, sid).len() + 1, d.page_count(), "{command}");
    }
}
