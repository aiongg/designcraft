//! Create Alternate Layout: what the copied pages, objects and stories are.

use designcraft_doc::{Document, ItemId, Page, PageLabel, Spread, Story, StoryId};
use serde_json::{Value, json};

use crate::Session;

fn doc(s: &Session) -> &Document {
    &s.doc().unwrap().doc
}

#[track_caller]
fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

/// `pages` single-sided pages of 600 × 800 pt.
fn session(pages: usize) -> Session {
    let mut s = Session::new();
    run(&mut s, "file.new", json!({"pages": pages, "facingPages": false, "width": 600, "height": 800, "margins": 36}));
    s
}

/// A text frame on spread `spread` with `text` → the frame and its story.
fn text(s: &mut Session, spread: usize, rect: [f64; 4], text: &str) -> (u64, StoryId) {
    let r = run(s, "frame.create", json!({"spread": spread, "rect": rect, "content": "text", "text": text, "caret": false}));
    (r["id"].as_u64().unwrap(), StoryId(r["story"].as_u64().unwrap()))
}

/// The copy of story `of`, by its link.
fn copy_of(s: &Session, of: StoryId) -> Story {
    let mut copies = doc(s).stories.values().filter(|st| st.link.is_some_and(|(parent, _)| parent == of));
    let copy = copies.next().unwrap_or_else(|| panic!("no copy of story {}", of.0));
    assert!(copies.next().is_none(), "one copy of story {}", of.0);
    (**copy).clone()
}

fn links(s: &mut Session) -> Vec<Value> {
    run(s, "story.links", json!({})).as_array().unwrap().clone()
}

/// One story over the three pages of "Print", and one frame with a story of its own.
fn threaded() -> (Session, StoryId, StoryId) {
    let mut s = session(3);
    let (first, long) = text(&mut s, 0, [36.0, 36.0, 300.0, 200.0], "A story that runs over three pages");
    let (second, _) = text(&mut s, 1, [36.0, 36.0, 300.0, 300.0], "");
    let (third, _) = text(&mut s, 2, [36.0, 36.0, 300.0, 400.0], "");
    run(&mut s, "text.thread", json!({"from": first, "to": second}));
    run(&mut s, "text.thread", json!({"from": second, "to": third}));
    let (_, short) = text(&mut s, 0, [320.0, 36.0, 500.0, 200.0], "Short");
    (s, long, short)
}

#[test]
fn a_story_over_several_pages_is_one_linked_story_over_the_copies() {
    let (mut s, long, short) = threaded();
    let undo = s.doc().unwrap().history.undo.len();
    let r = run(&mut s, "layout.createAlternate", json!({"name": "Tablet H", "width": 1024, "height": 768}));
    assert_eq!((&r["pages"], &r["linked"]), (&json!(3), &json!(2)), "{r}");
    assert_eq!(links(&mut s).len(), 2, "one pair for each story, not for each page");
    let copy = copy_of(&s, long);
    let d = doc(&s);
    d.check().unwrap();
    let pages: Vec<usize> = copy.frames.iter().map(|f| d.page_of_item(*f).unwrap()).collect();
    assert_eq!(pages, [3, 4, 5], "threaded in the order of the source pages");
    let heights: Vec<f64> = copy.frames.iter().map(|f| d.item(*f).unwrap().bounds().height()).collect();
    assert!(heights.windows(2).all(|w| w[0] < w[1]), "each frame is the copy of its own page's: {heights:?}");
    assert_eq!(copy.text, d.story(long).unwrap().text);
    assert_eq!(copy_of(&s, short).text, "Short");
    assert_eq!(s.doc().unwrap().history.undo.len(), undo + 1, "one undo step");

    // The copy follows on Update Link only.
    run(&mut s, "story.setText", json!({"story": long.0, "text": "Revised"}));
    assert_eq!(doc(&s).story(copy.id).unwrap().text, copy.text);
    assert_eq!(links(&mut s).iter().filter(|l| l["outOfDate"] == true).count(), 1);
    run(&mut s, "story.updateLink", json!({"story": copy.id.0}));
    assert_eq!(doc(&s).story(copy.id).unwrap().text, "Revised");
    assert_eq!(doc(&s).story(copy.id).unwrap().frames, copy.frames);
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(doc(&s).story(copy.id).unwrap().text, copy.text);
}

#[test]
fn without_link_stories_the_copies_are_stories_of_their_own() {
    let (mut s, long, short) = threaded();
    // A source story that is a linked copy itself: its copy isn't linked to that one's parent either.
    let linked = run(&mut s, "story.placeAndLink", json!({"story": short.0, "rect": [320, 300, 500, 400]}));
    let r = run(&mut s, "layout.createAlternate", json!({"name": "Detached", "width": 1024, "height": 768, "linkStories": false}));
    assert_eq!(r["linked"], 0);
    let pairs = links(&mut s);
    assert_eq!(pairs.iter().map(|l| &l["story"]).collect::<Vec<_>>(), [&linked["story"]], "only the link from before");
    let d = doc(&s);
    let copy = d.stories.values().find(|st| st.id != long && st.frames.len() == 3).expect("the copy is threaded over the copied pages").id;
    let before = d.story(copy).unwrap().text.clone();
    run(&mut s, "story.setText", json!({"story": long.0, "text": "Revised"}));
    run(&mut s, "story.updateLink", json!({}));
    assert_eq!(doc(&s).story(copy).unwrap().text, before);
}

#[test]
fn a_linked_source_story_is_the_parent_of_its_copy() {
    let mut s = session(1);
    let (_, original) = text(&mut s, 0, [36.0, 36.0, 200.0, 100.0], "Original");
    let child = run(&mut s, "story.placeAndLink", json!({"story": original.0, "rect": [36, 200, 200, 300]}));
    let child = StoryId(child["story"].as_u64().unwrap());
    let r = run(&mut s, "layout.createAlternate", json!({"name": "Wide", "width": 900, "height": 600}));
    assert_eq!(r["linked"], 2);
    let grandchild = doc(&s).stories.values().find(|st| st.link.is_some_and(|(parent, _)| parent == child));
    assert_eq!(grandchild.map(|st| st.text.as_str()), Some("Original"));
}

/// Where each object of the pages `pages` is: its height, which tells it from the others, and its left edge from its
/// page's.
fn places(d: &Document, pages: std::ops::Range<usize>) -> Vec<(i64, i64)> {
    let mut out = Vec::new();
    for sp in &d.spreads {
        for it in &sp.items {
            let at = d.page_of_item(it.id).unwrap();
            if pages.contains(&at) {
                out.push((it.bounds().height().round() as i64, (it.bounds().x0 - d.page(at).unwrap().x).round() as i64));
            }
        }
    }
    out.sort_unstable();
    out
}

/// In a right-to-left spread the left page's width decides where the first page, the right one, is.
#[test]
fn objects_keep_their_place_on_pages_of_different_widths() {
    for binding in ["leftToRight", "rightToLeft"] {
        let mut s = Session::new();
        run(&mut s, "file.new", json!({"pages": 5, "width": 400, "height": 600, "facingPages": true, "binding": binding}));
        for (page, width) in [(1, 300), (2, 350), (3, 500), (4, 250), (5, 450)] {
            run(&mut s, "layout.pageSize", json!({"pages": [page], "width": width}));
        }
        for (k, page) in (0..5).enumerate() {
            let d = doc(&s);
            let (si, x) = (d.page_loc(page).unwrap().0, d.page(page).unwrap().x);
            let left = x + 20.0 + k as f64;
            run(&mut s, "frame.create", json!({"spread": si, "rect": [left, 50, left + 80.0, 100 + 10 * k]}));
            run(&mut s, "guide.add", json!({"spread": si, "page": doc(&s).page_loc(page).unwrap().1, "orientation": "vertical", "position": left}));
        }
        let was = places(doc(&s), 0..5);
        assert_eq!(was.len(), 5);
        run(&mut s, "layout.alternate.duplicate", json!({"layout": 0}));
        let d = doc(&s);
        d.check().unwrap();
        assert_eq!(places(d, 5..10), was, "{binding}");
        let guide = |abs: usize| d.page(abs).map(|p| (p.guides[0].position - p.x).round());
        assert!((0..5).all(|abs| guide(abs) == guide(abs + 5)), "{binding}: a guide keeps its place on its page");
    }
}

#[test]
fn a_copied_page_keeps_what_is_set_on_it() {
    let mut s = session(3);
    let parent = doc(&s).parents[0].id;
    let on_parent = run(&mut s, "frame.create", json!({"spread": {"kind": "parent", "index": 0}, "rect": [40, 40, 100, 100]}));
    let on_parent = ItemId(on_parent["id"].as_u64().unwrap());
    s.edit(|d, _| {
        let page = |d: &mut Document, k: usize, f: &dyn Fn(&mut Page)| f(&mut std::sync::Arc::<Spread>::make_mut(&mut d.spreads[k]).pages[0]);
        page(d, 0, &|p| {
            p.color_label = PageLabel::named("Red");
            p.local_margins = true;
            p.margins.top = 99.0;
            p.columns.count = 3;
            p.overridden = vec![on_parent];
        });
        page(d, 1, &|p| {
            (p.show_parent_items, p.view_rotation, p.width, p.height) = (false, 1, 500.0, 700.0);
        });
        Ok(())
    })
    .unwrap();
    run(&mut s, "liquid.pageRule", json!({"rule": "scale", "pages": [2]}));
    run(&mut s, "layout.spreadVisibility", json!({"spreads": [2], "hidden": true}));
    run(&mut s, "layout.alternate.duplicate", json!({"layout": 0}));
    let d = doc(&s);
    for abs in 0..3 {
        let (from, copy) = (d.page(abs).unwrap(), d.page(abs + 3).unwrap());
        assert_ne!(copy.id, from.id);
        assert_eq!(&Page { id: from.id, x: from.x, side: from.side, ..copy.clone() }, from, "page {}", abs + 1);
        assert_eq!(copy.parent, from.parent);
    }
    assert_eq!(d.page(3).unwrap().parent, Some(parent));
    assert_eq!(d.hidden_pages(), [2, 5]);
}
