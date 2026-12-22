//! Object › Select: the next, previous, first and last frame of a story, in thread order.

use designcraft_doc::{ItemId, Selection};
use serde_json::{Value, json};

use super::{CommandSpec, cmd, has_doc};
use crate::{EngineError, Result, Session, UiRequest};

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            noundo "select.nextFrameInStory",
            "Next Frame in Story",
            ["Object", "Select"],
            Some("Cmd+Alt+PageDown"),
            "{} — selects the text frame the story of the selected text frame (or of the one the caret is in) goes on in; hidden frames are skipped, and after the last frame it is refused → {id, index: its place in the story's frames, from 0, count: how many frames the story has}",
            has_story_frame,
            |s, _| select(s, "select.nextFrameInStory", Step::Next)
        ),
        cmd!(
            noundo "select.previousFrameInStory",
            "Previous Frame in Story",
            ["Object", "Select"],
            Some("Cmd+Alt+PageUp"),
            "{} — as select.nextFrameInStory, the frame before",
            has_story_frame,
            |s, _| select(s, "select.previousFrameInStory", Step::Previous)
        ),
        cmd!(
            noundo "select.firstFrameInStory",
            "First Frame in Story",
            ["Object", "Select"],
            Some("Cmd+Alt+Shift+PageUp"),
            "{} — as select.nextFrameInStory, the story's first frame that shows",
            has_story_frame,
            |s, _| select(s, "select.firstFrameInStory", Step::First)
        ),
        cmd!(
            noundo "select.lastFrameInStory",
            "Last Frame in Story",
            ["Object", "Select"],
            Some("Cmd+Alt+Shift+PageDown"),
            "{} — as select.nextFrameInStory, the story's last frame that shows",
            has_story_frame,
            |s, _| select(s, "select.lastFrameInStory", Step::Last)
        ),
    ]
}

#[derive(Clone, Copy)]
enum Step {
    Next,
    Previous,
    First,
    Last,
}

/// One text frame is selected, or the caret or selected table cells are in one. Menus ask this every
/// frame, so it doesn't look for the caret's frame.
fn has_story_frame(s: &Session) -> std::result::Result<(), String> {
    has_doc(s)?;
    let Some(st) = s.active() else { return Ok(()) };
    let sel = &st.selection;
    let found = match sel.items.as_slice() {
        [id] => st.doc.item(*id).is_some_and(|i| i.is_text_frame()),
        [] => sel.text.is_some() || sel.cells.is_some(),
        _ => false,
    };
    if found { Ok(()) } else { Err("select one text frame, or place the caret in one".into()) }
}

/// The frame the walk starts from: the selected text frame, else the one the caret is in.
fn start(s: &Session) -> Option<ItemId> {
    let st = s.active()?;
    match st.selection.items.as_slice() {
        [id] => Some(*id),
        [] => designcraft_tools::caret_frame(&st.doc, &s.cache, &st.selection),
        _ => None,
    }
}

fn select(s: &mut Session, id: &str, step: Step) -> Result<Value> {
    let refuse = |why: &str| EngineError::Other(format!("{id}: {why}"));
    let from = start(s).ok_or_else(|| refuse("no text frame"))?;
    let doc = s.doc()?.doc.clone();
    let story = doc.item(from).and_then(|i| i.text_frame()).and_then(|t| doc.story(t.story)).ok_or_else(|| refuse("no text frame"))?;
    let frames = &story.frames;
    let at = frames.iter().position(|f| *f == from).ok_or_else(|| refuse("no text frame"))?;
    let shown = |i: &usize| doc.is_shown(frames[*i]);
    let (to, end) = match step {
        Step::Next => ((at + 1..frames.len()).find(shown), "no frame follows"),
        Step::Previous => ((0..at).rev().find(shown), "no frame precedes"),
        Step::First => ((0..frames.len()).find(shown).filter(|i| *i != at), "already the first frame"),
        Step::Last => ((0..frames.len()).rev().find(shown).filter(|i| *i != at), "already the last frame"),
    };
    let index = to.ok_or_else(|| refuse(end))?;
    let target = frames[index];
    s.typing_format = None;
    let st = s.doc_mut()?;
    st.selection = Selection::items(vec![target]);
    st.bump_revision();
    let (text, params) = designcraft_tools::selected_message(&doc, target);
    s.ui_requests.push(UiRequest::Status { text, params });
    s.ui_requests.push(UiRequest::View { params: json!({"showItem": target.0}) });
    Ok(json!({"id": target.0, "index": index, "count": frames.len()}))
}
