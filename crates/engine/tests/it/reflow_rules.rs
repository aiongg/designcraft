//! Smart Text Reflow: which pages exist after an edit, checked against a small model over random
//! edits, and the rules the model has no words for.
use std::sync::Arc;

use designcraft_doc::{Document, ItemId, PAGE_BREAK, StoryId};
use designcraft_engine::{Session, UiRequest, compose};
use serde_json::{Value, json};

fn doc(s: &Session) -> Arc<Document> {
    s.doc().unwrap().doc.clone()
}

/// How many pages Smart Text Reflow said it added and removed since this was last asked.
fn said(s: &mut Session) -> (usize, usize) {
    s.ui_requests.drain(..).fold((0, 0), |(a, r), request| match request {
        UiRequest::PagesReflowed { added, removed } => (a + added, r + removed),
        _ => (a, r),
    })
}

/// One document page: whether the primary story has a frame on it, whether another object is on
/// it, and whether a section starts there.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Page {
    id: u32,
    frame: bool,
    object: bool,
    section: bool,
}

/// The document as the rules see it. The story holds `text` parts with a page break between them, so
/// it needs as many frames.
#[derive(Clone, Debug)]
struct Model {
    pages: Vec<Page>,
    text: usize,
    facing: bool,
    on: bool,
    place: &'static str,
    keep_sides: bool,
    delete: bool,
    next_id: u32,
}

impl Model {
    fn frames(&self) -> Vec<Page> {
        self.pages.iter().copied().filter(|p| p.frame).collect()
    }

    fn holds_text(&self, id: u32) -> bool {
        self.frames().iter().take(self.text).any(|p| p.id == id)
    }

    /// What reflow does after the edit from `old` to this.
    fn reflow(&mut self, old: &Model) {
        if !self.on {
            return;
        }
        let have = self.frames().len();
        let keep_sides = self.keep_sides && self.facing;
        if self.text > have {
            let last = self.pages.iter().rposition(|p| p.frame).unwrap();
            let after = match self.place {
                "endOfStory" => last,
                "endOfSection" => (last + 1..self.pages.len()).find(|&i| self.pages[i].section).unwrap_or(self.pages.len()) - 1,
                _ => self.pages.len() - 1,
            };
            let missing = self.text - have;
            let balance = keep_sides && missing % 2 == 1 && after + 1 < self.pages.len();
            for _ in 0..missing + usize::from(balance) {
                self.pages.insert(after + 1, Page { id: self.next_id, frame: true, object: false, section: false });
                self.next_id += 1;
            }
            return;
        }
        if !self.delete {
            return;
        }
        let empty: Vec<u32> = self.frames().iter().skip(self.text).filter(|p| !p.object).map(|p| p.id).collect();
        let emptied = |id: u32| empty.contains(&id) && (old.holds_text(id) || old.pages.iter().any(|p| p.id == id && p.object));
        if !keep_sides {
            self.pages.retain(|p| !emptied(p.id));
            return;
        }
        // Page 1 is alone on the right; then an odd index is the left page of a spread.
        let mut i = self.pages.len();
        while i > 1 {
            i -= 1;
            if i >= self.pages.len() {
                continue;
            }
            let left = if i % 2 == 1 { i } else { i - 1 };
            let spread: Vec<u32> = self.pages[left..].iter().take(2).map(|p| p.id).collect();
            if spread.len() == 2 && spread.iter().all(|id| empty.contains(id)) && spread.iter().any(|id| emptied(*id)) {
                self.pages.drain(left..left + 2);
            } else if i + 1 == self.pages.len() && emptied(self.pages[i].id) {
                self.pages.remove(i);
            }
        }
    }
}

/// The same for the document of `s`, without the ids.
fn seen(s: &Session, sid: StoryId) -> Vec<(bool, bool, bool)> {
    let d = doc(s);
    let frames = &d.story(sid).unwrap().frames;
    let mut out: Vec<_> = (0..d.page_count()).map(|p| (false, false, p > 0 && d.sections.iter().any(|x| x.start == p))).collect();
    for it in d.spreads.iter().flat_map(|sp| sp.items.iter()) {
        let page = d.page_of_item(it.id).unwrap();
        if frames.contains(&it.id) { out[page].0 = true } else { out[page].1 = true }
    }
    out
}

fn add_object(s: &mut Session, page: usize) {
    let d = doc(s);
    let (si, pi) = d.page_loc(page).unwrap();
    let x = d.spreads[si].pages[pi].x + 5.0;
    s.execute("frame.create", &json!({"spread": si, "rect": [x, 5.0, x + 10.0, 15.0], "content": "unassigned"})).unwrap();
}

struct Random(u64);

impl Random {
    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % n as u64) as usize
    }
}

/// A document of `r`'s choosing and its model: pages with the primary story's frames, then pages of
/// the user's own with an object each, the second of which starts a section.
fn random_document(r: &mut Random, facing: bool) -> (Session, StoryId, Model) {
    let story_pages = 1 + r.below(4);
    let mut s = Session::new();
    s.execute("prefs.set", &json!({"documentDefaults": {"smartTextReflow": {"preserveFacingSpreads": true}}})).unwrap();
    s.execute("file.new", &json!({"pages": story_pages, "facingPages": facing, "primaryTextFrame": true})).unwrap();
    let sid = doc(&s).settings.primary_story.unwrap();
    let mut m = Model {
        pages: (0..story_pages).map(|i| Page { id: i as u32, frame: true, object: false, section: false }).collect(),
        text: 1,
        facing,
        on: true,
        place: "endOfStory",
        keep_sides: true,
        delete: true,
        next_id: 100,
    };
    for k in 0..r.below(5) {
        let page = story_pages + k;
        // Another parent: pages added after these still go on in the story's.
        s.execute("layout.pages.insert", &json!({"after": page - 1, "parent": null})).unwrap();
        add_object(&mut s, page);
        if k == 1 {
            s.execute("layout.numberingOptions", &json!({"page": page + 1})).unwrap();
        }
        m.pages.push(Page { id: 50 + k as u32, frame: false, object: true, section: k == 1 });
    }
    (s, sid, m)
}

/// The story's text becomes that of `m.text` parts.
fn set_text(s: &mut Session, sid: StoryId, m: &Model) {
    let text = vec!["Some words."; m.text].join(&format!("{PAGE_BREAK}\n"));
    let end = doc(s).story(sid).unwrap().len();
    s.execute("text.select", &json!({"story": sid.0, "anchor": 0, "focus": end})).unwrap();
    s.execute("text.insert", &json!({"text": text})).unwrap();
}

/// Put an object on page `page`, one of the story's, or take the one there away.
fn toggle_object(s: &mut Session, sid: StoryId, m: &mut Model, page: usize) {
    if m.pages[page].object {
        let d = doc(s);
        let own = &d.story(sid).unwrap().frames;
        let on_page = |id: &ItemId| d.page_of_item(*id) == Some(page) && !own.contains(id);
        let id = d.spreads.iter().flat_map(|sp| sp.items.iter()).map(|it| it.id).find(on_page).unwrap();
        s.execute("edit.clear", &json!({"ids": [id.0]})).unwrap();
    } else {
        add_object(s, page);
    }
    m.pages[page].object = !m.pages[page].object;
}

/// Another value for one of the Smart Text Reflow options, in `m` and as the command takes it.
fn change_option(r: &mut Random, m: &mut Model) -> Value {
    let flip = |on: &mut bool| {
        *on = !*on;
        *on
    };
    match r.below(5) {
        0 => json!({"enabled": flip(&mut m.on)}),
        1 => json!({"preserveFacingSpreads": flip(&mut m.keep_sides)}),
        2 => json!({"deleteEmptyPages": flip(&mut m.delete)}),
        _ => {
            m.place = ["endOfStory", "endOfSection", "endOfDocument"][r.below(3)];
            json!({"addPagesTo": m.place})
        }
    }
}

/// A random edit of the document and the same in its model, before reflow. Says what it did.
fn random_edit(r: &mut Random, s: &mut Session, sid: StoryId, m: &mut Model) -> String {
    match r.below(9) {
        0..=4 => {
            m.text = 1 + r.below(7);
            set_text(s, sid, m);
            format!("text of {} parts", m.text)
        }
        5 | 6 => {
            let frames: Vec<usize> = (0..m.pages.len()).filter(|&i| m.pages[i].frame).collect();
            let page = frames[r.below(frames.len())];
            toggle_object(s, sid, m, page);
            format!("object on page index {page}: {}", m.pages[page].object)
        }
        _ => {
            let change = change_option(r, m);
            s.execute("document.preferences", &json!({"smartTextReflow": change})).unwrap();
            change.to_string()
        }
    }
}

fn assert_as_modelled(s: &Session, sid: StoryId, m: &Model, context: &str) {
    let want: Vec<_> = m.pages.iter().map(|p| (p.frame, p.object, p.section)).collect();
    assert_eq!(seen(s, sid), want, "{context}");
    let d = doc(s);
    d.check().unwrap();
    assert!(d.story(sid).unwrap().frames.iter().all(|f| d.item(*f).unwrap().overrides.is_some()), "each frame overrides the parent's: {context}");
    let overset = compose::compose_story(&d, sid, &Default::default()).is_overset();
    assert_eq!(overset, m.text > m.frames().len(), "{context}");
}

/// Random text lengths, objects, options and undos in documents with pages of the user's own after
/// and between the story's: the pages are the ones the model has after each command.
#[test]
fn the_pages_after_each_edit_are_the_ones_the_rules_ask_for() {
    let mut r = Random(0x5EED_2026);
    for run in 0..14 {
        let (mut s, sid, mut m) = random_document(&mut r, run % 3 != 0);
        let mut history: Vec<Model> = Vec::new();
        for step in 0..36 {
            if r.below(10) == 0 {
                let Some(earlier) = history.pop() else { continue };
                s.execute("edit.undo", &json!({})).unwrap();
                m = earlier;
                assert_as_modelled(&s, sid, &m, &format!("run {run}, step {step}, undo"));
                continue;
            }
            let before = m.clone();
            let (pages, steps) = (doc(&s).page_count(), s.doc().unwrap().history.undo.len());
            said(&mut s);
            let what = random_edit(&mut r, &mut s, sid, &mut m);
            m.reflow(&before);
            let context = format!("run {run}, step {step}, {what}\nbefore: {before:?}");
            assert_as_modelled(&s, sid, &m, &context);
            let (added, removed) = said(&mut s);
            assert_eq!(pages + added - removed, doc(&s).page_count(), "what it says: {context}");
            match s.doc().unwrap().history.undo.len() - steps {
                0 => {}
                1 => history.push(before),
                more => panic!("{more} undo steps: {context}"),
            }
        }
    }
}

fn text_frame(s: &mut Session, page: usize, text: &str) -> (Value, StoryId) {
    let d = doc(s);
    let (si, pi) = d.page_loc(page).unwrap();
    let x = d.spreads[si].pages[pi].x + 72.0;
    let r =
        s.execute("frame.create", &json!({"spread": si, "rect": [x, 72, x + 200.0, 200], "content": "text", "text": text, "caret": false})).unwrap();
    (r["id"].clone(), StoryId(r["story"].as_u64().unwrap()))
}

fn type_at_end(s: &mut Session, sid: StoryId, text: &str) {
    let end = doc(s).story(sid).unwrap().len();
    s.execute("text.select", &json!({"story": sid.0, "anchor": end, "focus": end})).unwrap();
    s.execute("text.insert", &json!({"text": text})).unwrap();
}

#[test]
fn without_the_limit_an_edited_story_on_several_pages_gets_pages_with_one_column() {
    let mut s = Session::new();
    s.execute("file.new", &json!({"pages": 4, "facingPages": false, "columns": 3})).unwrap();
    let long = "Threaded text keeps flowing from one frame into the next one. ".repeat(60);
    let (first, threaded) = text_frame(&mut s, 0, &long);
    // On the page after it, still too small for the text.
    s.execute("text.thread", &json!({"from": first, "spread": 1, "rect": [72, 72, 272, 120]})).unwrap();
    s.execute("object.textFrameOptions", &json!({"ids": [first], "columns": 2})).unwrap();
    let (_, single) = text_frame(&mut s, 3, &long);
    type_at_end(&mut s, threaded, "More.");
    assert_eq!(doc(&s).page_count(), 4, "Limit to Primary Text Frames is on");
    s.execute("document.preferences", &json!({"smartTextReflow": {"limitToPrimary": false}})).unwrap();
    assert_eq!(doc(&s).page_count(), 4, "the switch edits no story");
    type_at_end(&mut s, single, "More.");
    type_at_end(&mut s, single, &format!("{PAGE_BREAK}\nMore."));
    assert_eq!(doc(&s).page_count(), 4, "a story in one frame never gets a page");

    type_at_end(&mut s, threaded, " More.");
    let d = doc(&s);
    assert!(d.page_count() > 4);
    assert!(!compose::compose_story(&d, threaded, &Default::default()).is_overset());
    for (at, f) in d.story(threaded).unwrap().frames.iter().enumerate().skip(2) {
        assert_eq!(d.page_of_item(*f), Some(at), "right after the story's last page");
        let it = d.item(*f).unwrap();
        assert_eq!(it.bounds(), d.page(at).unwrap().margin_rect());
        assert_eq!(it.text_frame().unwrap().options.columns, 1);
    }
    s.execute("edit.undo", &json!({})).unwrap();
    assert_eq!(doc(&s).page_count(), 4);
}

/// Pages of the side without a frame would show the story nothing to go on in.
#[test]
fn a_parent_with_a_primary_frame_on_one_side_adds_no_pages_and_the_document_says_why() {
    let mut s = Session::new();
    s.execute("file.new", &json!({"pages": 1, "facingPages": true, "primaryTextFrame": true})).unwrap();
    let sid = doc(&s).settings.primary_story.unwrap();
    let why = |s: &mut Session| s.execute("document.inspect", &json!({})).unwrap()["settings"]["primaryStoryNotReflowed"].clone();
    assert_eq!(why(&mut s), Value::Null);
    // The frame of the parent's left page; page 1 is a right page.
    let left = doc(&s).parents[0].items[0].id;
    s.execute("object.primaryTextFrame", &json!({"ids": [left.0], "on": false})).unwrap();
    assert!(why(&mut s).is_string());
    type_at_end(&mut s, sid, &format!("One{PAGE_BREAK}\nTwo"));
    assert_eq!(doc(&s).page_count(), 1);
    s.execute("object.primaryTextFrame", &json!({"ids": [left.0], "on": true})).unwrap();
    assert_eq!((doc(&s).page_count(), why(&mut s)), (2, Value::Null));
}

/// The same when the story's last frame, or its only one, is on the side the parent has no primary
/// frame for. A parent without any is an ordinary parent: the story gets its pages.
#[test]
fn a_story_that_ends_on_the_side_without_a_primary_frame_gets_no_pages_either() {
    for pages in [1, 3] {
        let mut s = Session::new();
        s.execute("file.new", &json!({"pages": pages, "facingPages": true, "primaryTextFrame": true})).unwrap();
        let sid = doc(&s).settings.primary_story.unwrap();
        // Pages 1 and 3 are right pages.
        let d = doc(&s);
        let right = d.item(*d.story(sid).unwrap().frames.last().unwrap()).unwrap().overrides.unwrap();
        let left = d.parents[0].items.iter().map(|it| it.id).find(|id| *id != right).unwrap();
        s.execute("object.primaryTextFrame", &json!({"ids": [right.0], "on": false})).unwrap();
        type_at_end(&mut s, sid, &vec!["Part"; pages + 1].join(&format!("{PAGE_BREAK}\n")));
        assert_eq!(doc(&s).page_count(), pages);
        let why = |s: &mut Session| s.execute("document.inspect", &json!({})).unwrap()["settings"]["primaryStoryNotReflowed"].clone();
        assert!(why(&mut s).is_string());
        s.execute("object.primaryTextFrame", &json!({"ids": [left.0], "on": false})).unwrap();
        assert_eq!((doc(&s).page_count(), why(&mut s)), (pages + 1, Value::Null));
    }
}

/// Pages inserted in the middle of the story take its text and leave its last pages empty. Those stay:
/// the command was to add pages.
#[test]
fn inserting_pages_removes_none() {
    let mut s = Session::new();
    s.execute("file.new", &json!({"pages": 4, "facingPages": false, "primaryTextFrame": true})).unwrap();
    let sid = doc(&s).settings.primary_story.unwrap();
    type_at_end(&mut s, sid, &"Running text goes on through every page of the story. ".repeat(210));
    let filled = doc(&s).page_count();
    assert!(filled > 2, "{filled}");
    s.execute("layout.pages.insert", &json!({"after": 0, "count": 2})).unwrap();
    assert_eq!(doc(&s).page_count(), filled + 2);
    s.execute("edit.undo", &json!({})).unwrap();
    assert_eq!(doc(&s).page_count(), filled);
}

/// An empty frame the user threads to the story on a page of their own keeps the page.
#[test]
fn threading_an_empty_frame_on_a_new_page_removes_no_page() {
    let mut s = Session::new();
    s.execute("file.new", &json!({"pages": 1, "facingPages": false, "primaryTextFrame": true})).unwrap();
    let primary = doc(&s).settings.primary_story.unwrap();
    let last = doc(&s).story(primary).unwrap().frames[0];
    s.execute("layout.pages.insert", &json!({"after": 0, "parent": null})).unwrap();
    let frame =
        s.execute("frame.create", &json!({"spread": 1, "rect": [72, 72, 272, 200], "content": "text", "caret": false})).unwrap()["id"].clone();
    s.execute("text.thread", &json!({"from": last.0, "to": frame})).unwrap();
    // The empty story joins the other one, which is the primary story from then on.
    let sid = doc(&s).settings.primary_story.unwrap();
    type_at_end(&mut s, sid, "A few words.");
    let d = doc(&s);
    assert_eq!((d.page_count(), d.story(sid).unwrap().frames.len()), (2, 2));
}
