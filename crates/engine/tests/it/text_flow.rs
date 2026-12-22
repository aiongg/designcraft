//! The flow modes of `text.thread`: autoflow adds pages, Fixed-page autoflow keeps to the document's.

use designcraft_engine::Session;
use serde_json::{Value, json};

/// Three pages, and a frame on the first with more text than all of them hold.
fn overset() -> (Session, Value) {
    let mut s = Session::new();
    s.execute("file.new", &json!({"pages": 3, "facingPages": false})).unwrap();
    let text = "Threaded text keeps flowing from one frame into the next one. ".repeat(1200);
    let f = s.execute("frame.create", &json!({"rect": [72, 72, 300, 200], "content": "text", "text": text, "caret": false})).unwrap();
    (s, f["id"].clone())
}

fn pages(s: &Session) -> usize {
    s.doc().unwrap().doc.page_count()
}

#[test]
fn fixed_page_flow_fills_the_documents_pages_and_reflow_adds_none_afterwards() {
    for (flow, adds) in [("auto", true), ("fixed", false)] {
        let (mut s, frame) = overset();
        let r = s.execute("text.thread", &json!({"from": frame, "rect": [72, 250, 300, 700], "flow": flow})).unwrap();
        assert_eq!(r["pagesAdded"].as_u64().unwrap() > 0, adds, "{flow}: {r}");
        assert_eq!(r["overset"], !adds, "{flow}");
        assert_eq!(r["charactersLeft"].as_u64().unwrap() > 0, !adds, "{flow}");
        assert_eq!(pages(&s) > 3, adds, "{flow}");
        let d = s.doc().unwrap().doc.clone();
        d.check().unwrap();
        let sid = designcraft_doc::StoryId(r["story"].as_u64().unwrap());
        let last = *d.story(sid).unwrap().frames.last().unwrap();
        assert_eq!(d.page_of_item(last), Some(pages(&s) - 1), "{flow}: the thread reaches the last page");
    }

    // Smart Text Reflow of the primary story leaves the pages as the flow left them, until the text changes.
    for (flow, holds) in [("manual", false), ("fixed", true)] {
        let (mut s, frame) = overset();
        let r = s.execute("text.thread", &json!({"from": frame, "rect": [72, 250, 300, 700], "flow": flow})).unwrap();
        s.execute("object.primaryTextFrame", &json!({"ids": [frame], "on": true})).unwrap();
        assert_eq!(pages(&s) == 3, holds, "{flow}");
        s.execute("text.select", &json!({"story": r["story"], "anchor": 0, "focus": 0})).unwrap();
        s.execute("text.insert", &json!({"text": "More text. "})).unwrap();
        assert!(pages(&s) > 3, "{flow}");
    }
}

#[test]
fn a_flow_that_makes_no_sense_changes_nothing() {
    let (mut s, frame) = overset();
    let undo = s.doc().unwrap().history.undo.len();
    let before = s.doc().unwrap().doc.clone();
    for (flow, wants) in [
        (json!({"flow": "fixed", "autoflow": true}), "autoflow and flow disagree"),
        (json!({"flow": "sideways"}), "unknown flow"),
        (json!({"flow": 3}), "unknown flow"),
    ] {
        let mut p = json!({"from": frame, "rect": [72, 250, 300, 700]});
        p.as_object_mut().unwrap().extend(flow.as_object().unwrap().clone());
        let e = s.execute("text.thread", &p).unwrap_err().to_string();
        assert!(e.contains(wants), "{flow}: {e}");
    }
    assert_eq!(s.doc().unwrap().history.undo.len(), undo);
    assert_eq!(s.doc().unwrap().doc, before);
}

/// Only autoflow and Smart Text Reflow of the primary story add pages.
#[test]
fn a_page_break_in_another_story_leaves_the_rest_overset() {
    let mut s = Session::new();
    s.execute("file.new", &json!({"pages": 1, "facingPages": false})).unwrap();
    let text = "One paragraph.\nAnother one.";
    let f = s.execute("frame.create", &json!({"rect": [72, 72, 300, 200], "content": "text", "text": text, "caret": false})).unwrap();
    s.execute("text.select", &json!({"story": f["story"], "anchor": 5, "focus": 5})).unwrap();
    s.execute("text.insertBreak", &json!({"kind": "page"})).unwrap();
    assert_eq!(pages(&s), 1);
    let d = s.doc().unwrap().doc.clone();
    let story = designcraft_doc::StoryId(f["story"].as_u64().unwrap());
    assert!(designcraft_compose::compose_story(&d, story, &Default::default()).overset_at.is_some());
}
