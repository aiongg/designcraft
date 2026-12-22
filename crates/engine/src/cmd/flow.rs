//! How autoflow sets the frames that hold the rest of a story: which pages it uses, where it adds
//! pages, and the frames it makes on them. The flow modes are the ways a loaded text cursor
//! places text.

use designcraft_doc::{Document, StoryId};
use serde_json::Value;

use super::bad;
use crate::Result;

/// Pages autoflow from a command may add before it gives up.
pub(crate) const MAX_PAGES: usize = 2000;

/// Where autoflow adds pages once the pages it may use are full.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum AddPages {
    /// Nowhere: the text the document's pages can't hold stays overset.
    Never,
    /// Right after the page of the story's last frame.
    AfterStory,
    /// At the end of the document.
    DocumentEnd,
}

/// The frames autoflow sets on a page. A vertical story always gets one frame on the live area.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum FlowFrames {
    /// One frame per column of the page.
    PerColumn,
    /// One frame on the live area, with the page's columns.
    LiveArea,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct FlowOptions {
    /// Use the document's pages after the last frame's before adding any.
    pub following: bool,
    pub add: AddPages,
    pub frames: FlowFrames,
    /// Pages to add before giving up.
    pub max_pages: usize,
}

impl FlowOptions {
    /// Autoflow from a command: a frame per column on the pages that follow, then on pages added
    /// at the end of the document.
    pub(crate) fn auto(max_pages: usize) -> Self {
        FlowOptions { following: true, add: AddPages::DocumentEnd, frames: FlowFrames::PerColumn, max_pages }
    }

    /// Fixed-page autoflow: like autoflow on the document's own pages, adding none.
    pub(crate) fn fixed() -> Self {
        FlowOptions { add: AddPages::Never, ..Self::auto(0) }
    }

    /// Smart Text Reflow of the primary story: pages right after its last frame's.
    pub(crate) fn primary(max_pages: usize) -> Self {
        FlowOptions { following: false, add: AddPages::AfterStory, frames: FlowFrames::LiveArea, max_pages }
    }
}

/// How a click or drag with loaded text places it (the `flow` parameter).
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub(crate) enum FlowMode {
    /// One frame.
    #[default]
    Manual,
    /// Frames and pages until all of the text is placed.
    Auto,
    /// Frames on the document's pages, no new pages.
    Fixed,
}

impl FlowMode {
    /// The mode `p` asks for: `flow`, or the older `autoflow` flag (true: `auto`), which must agree
    /// with it. `None` when it names neither.
    pub(crate) fn param(p: &Value, cmd: &str) -> Result<Option<Self>> {
        let flow = match p.get("flow").filter(|v| !v.is_null()) {
            None => None,
            Some(v) => Some(match v.as_str() {
                Some("manual") => FlowMode::Manual,
                Some("auto") => FlowMode::Auto,
                Some("fixed") => FlowMode::Fixed,
                _ => return Err(bad(cmd, format!("unknown flow {v} (manual, auto, fixed)"))),
            }),
        };
        let autoflow = p.get("autoflow").and_then(Value::as_bool);
        match (flow, autoflow) {
            (Some(f), Some(a)) if a != (f == FlowMode::Auto) => Err(bad(cmd, "autoflow and flow disagree")),
            (Some(f), _) => Ok(Some(f)),
            (None, a) => Ok(a.map(|a| if a { FlowMode::Auto } else { FlowMode::Manual })),
        }
    }

    /// Flow the rest of story `sid` after its last frame, as the mode says. Returns pages added.
    pub(crate) fn run(self, d: &mut Document, sid: StoryId, cmd: &str) -> Result<usize> {
        match self {
            FlowMode::Manual => Ok(0),
            FlowMode::Auto => super::place_text_autoflow(d, sid, FlowOptions::auto(MAX_PAGES), cmd),
            FlowMode::Fixed => super::place_text_autoflow(d, sid, FlowOptions::fixed(), cmd),
        }
    }
}

/// How many characters of story `sid` its frames don't hold (0: it fits).
pub(crate) fn characters_left(d: &Document, sid: StoryId) -> usize {
    let Some(at) = designcraft_compose::compose_story(d, sid, &Default::default()).overset_at else { return 0 };
    // At least one, also where only a table's rows are left over.
    d.story(sid).and_then(|s| s.text.get(at..)).map_or(0, |rest| rest.chars().count()).max(1)
}
