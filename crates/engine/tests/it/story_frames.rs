//! Object › Select: the next, previous, first and last frame of a story.

use designcraft_doc::{ItemId, Selection};
use designcraft_engine::Session;
use serde_json::{Value, json};

const NEXT: &str = "select.nextFrameInStory";
const PREVIOUS: &str = "select.previousFrameInStory";
const FIRST: &str = "select.firstFrameInStory";
const LAST: &str = "select.lastFrameInStory";

fn run(s: &mut Session, id: &str, params: Value) -> Value {
    s.execute(id, &params).unwrap_or_else(|e| panic!("{id} {params}: {e}"))
}

/// A story threaded through `n` frames, with text in each.
fn threaded(n: usize) -> (Session, Vec<ItemId>) {
    let mut s = Session::new();
    run(&mut s, "file.new", json!({}));
    let mut frames: Vec<ItemId> = Vec::new();
    for i in 0..n {
        let y = 50.0 + 60.0 * i as f64;
        let text = if i == 0 { "Words that run on from frame to frame. ".repeat(40) } else { String::new() };
        let r = run(&mut s, "frame.create", json!({"rect": [72, y, 272, y + 40.0], "content": "text", "text": text}));
        let id = ItemId(r["id"].as_u64().unwrap());
        if let Some(from) = frames.last() {
            run(&mut s, "text.thread", json!({"from": from.0, "to": id.0}));
        }
        frames.push(id);
    }
    (s, frames)
}

fn select(s: &mut Session, ids: &[ItemId]) {
    run(s, "selection.set", json!({"ids": ids.iter().map(|i| i.0).collect::<Vec<_>>()}));
}

#[test]
fn the_steps_follow_the_thread_and_stop_at_its_ends() {
    let (mut s, f) = threaded(4);
    select(&mut s, &[f[1]]);
    let steps = s.doc().unwrap().history.undo.len();
    for (step, want) in [(NEXT, 2), (NEXT, 3), (PREVIOUS, 2), (FIRST, 0), (LAST, 3)] {
        let r = run(&mut s, step, json!({}));
        assert_eq!(r, json!({"id": f[want].0, "index": want, "count": 4}), "{step}");
        assert_eq!(s.doc().unwrap().selection, Selection::items(vec![f[want]]), "{step}");
    }
    assert_eq!(s.doc().unwrap().history.undo.len(), steps);
    // No step wraps around; a refusal leaves the selection.
    for (at, step) in [(3, NEXT), (3, LAST), (0, PREVIOUS), (0, FIRST)] {
        select(&mut s, &[f[at]]);
        assert!(s.execute(step, &json!({})).is_err(), "{step} from frame {at}");
        assert_eq!(s.doc().unwrap().selection.items, [f[at]], "{step}");
    }
    select(&mut s, &f[..2]);
    assert!([NEXT, PREVIOUS, FIRST, LAST].iter().all(|step| s.execute(step, &json!({})).is_err()), "two frames have no one place in the story");
}

#[test]
fn hidden_frames_are_passed_over() {
    let (mut s, f) = threaded(4);
    let layer = run(&mut s, "layer.new", json!({"name": "Hidden"}))["id"].clone();
    run(&mut s, "object.hide", json!({"ids": [f[1].0]}));
    run(&mut s, "object.setLayer", json!({"ids": [f[3].0], "layer": layer}));
    run(&mut s, "layer.set", json!({"id": layer, "visible": false}));
    select(&mut s, &[f[0]]);
    assert_eq!(run(&mut s, NEXT, json!({}))["id"], f[2].0, "the second frame is hidden");
    assert!(s.execute(NEXT, &json!({})).is_err(), "the last frame's layer is hidden");
    assert!(s.execute(LAST, &json!({})).is_err());
    assert_eq!(run(&mut s, PREVIOUS, json!({}))["id"], f[0].0);
}

#[test]
fn a_caret_steps_from_the_frame_that_shows_it() {
    let (mut s, f) = threaded(4);
    let story = s.doc().unwrap().doc.item(f[0]).unwrap().text_frame().unwrap().story;
    // A caret put in the text by its place in the story, not by a click in a frame.
    let cs = s.cache.get(&s.doc().unwrap().doc, story, None);
    let at = cs.frames[2].range.start + 3;
    for (step, want) in [(PREVIOUS, 1), (NEXT, 3)] {
        run(&mut s, "text.select", json!({"story": story.0, "anchor": at, "focus": at}));
        assert_eq!(run(&mut s, step, json!({}))["index"], want, "{step}");
        assert!(s.doc().unwrap().selection.text.is_none(), "the caret is gone");
    }
}
