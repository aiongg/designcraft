//! What the interface shows and says about loaded text: a file's in the place cursor, or the rest
//! of a story the Selection tool loaded from a frame's port.

use designcraft_doc::TextDirection;
use designcraft_geom::Point;
use designcraft_tools::thread::{click_point, port_at};
use designcraft_tools::{Cursor, Mods};
use serde_json::Value;

use super::{UiRequest, ViewInfo};
use crate::{LoadedPlace, Session};

/// Text a click or drag would place.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LoadedTextState {
    /// The file it comes from. `None`: text loaded from a frame's port.
    pub name: Option<String>,
    /// The items the cursor holds, this one included.
    pub items: usize,
}

/// How the cursor of loaded text looks at a point.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LoadedTextLook {
    /// The text is set, or would be set there, in vertical lines.
    pub vertical: bool,
    /// The text's columns run right to left.
    pub right_to_left: bool,
    /// A click there makes a frame that starts on a guide or grid line in reach.
    pub snaps: bool,
}

impl Session {
    /// The text loaded in the pointer. `None` with no text loaded, or an image first in line.
    pub fn loaded_text(&self) -> Option<LoadedTextState> {
        let doc = &self.active()?.doc;
        if let Some(item) = &self.loaded {
            let state = || LoadedTextState { name: Some(item.name(doc).to_owned()), items: self.loaded_queue.len().saturating_add(1) };
            return item.as_graphic().is_none().then(state);
        }
        self.tool.loaded_frame(doc).map(|_| LoadedTextState { name: None, items: 1 })
    }

    /// How the loaded text cursor looks at `p` (canvas).
    pub fn loaded_text_look(&mut self, p: Point, view: ViewInfo) -> LoadedTextLook {
        self.with_ctx(view, |s, cx| {
            let of_frame = |id| cx.doc.item(id).and_then(|it| it.text_frame()).map(|t| t.story);
            let story = match &s.loaded {
                Some(LoadedPlace::Rest(rest)) => Some(rest.story),
                Some(_) => designcraft_tools::place_text_story(cx, p),
                None => s.tool.loaded_frame(cx.doc).or_else(|| port_at(cx, p).map(|(frame, _)| frame)).and_then(of_frame),
            };
            let story = story.and_then(|id| cx.doc.story(id));
            // Over the frame whose port is loaded the cursor is the same, but a click does nothing.
            let new_frame = (s.loaded.is_some() || s.tool.loaded_frame(cx.doc).is_some())
                && cx.hit_text_frame(p).or_else(|| cx.hit(p)).is_none()
                && s.gesture_tool().cursor(cx, p, Mods::default()) == Cursor::LoadedText;
            LoadedTextLook {
                vertical: story.is_some_and(|st| st.vertical),
                right_to_left: story.map_or_else(|| cx.doc.new_story_direction(), |st| st.direction) == TextDirection::RightToLeft,
                snaps: new_frame && click_point(cx, p).is_some_and(|to| to.snaps),
            }
        })
        .unwrap_or_default()
    }

    /// After the tool ran `cmd` with `result`: say what a click with loaded text placed, and end
    /// the Selection tool's semi-autoflow once no text is left.
    pub(super) fn loaded_text_placed(&mut self, cmd: &str, result: &Value) {
        if !matches!(cmd, "place.drop" | "text.thread") || result.get("charactersLeft").is_none() {
            return;
        }
        let count = |key: &str| result.get(key).and_then(Value::as_u64).and_then(|n| usize::try_from(n).ok()).unwrap_or(0);
        self.ui_requests.push(UiRequest::TextPlaced {
            frames: result.get("frames").and_then(Value::as_array).map_or(0, Vec::len),
            pages: count("pagesAdded"),
            left: count("charactersLeft"),
            from_first_frame: result.get("fromFirstFrame").and_then(Value::as_bool).unwrap_or(false),
        });
        if cmd == "text.thread" && count("charactersLeft") == 0 {
            self.gesture_tool().loaded_text_placed();
        }
    }
}
