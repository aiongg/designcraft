//! How autoflow sets the frames that hold the rest of a story: which pages it uses, where it adds
//! pages, and the frames it makes on them.

use std::collections::HashMap;

use designcraft_doc::{AddPagesTo, Document, PageId, PageSide, SmartTextReflow, StoryId};
pub(crate) use designcraft_tools::FlowMode;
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
    /// After the last page of the section the story's last frame is in.
    SectionEnd,
    /// After the last page of the alternate layout the story's last frame is in; of the document,
    /// when it has one layout.
    LayoutEnd,
    /// At the end of the document, like the page there.
    DocumentEnd,
}

/// The frames autoflow sets on a page. A vertical story always gets one frame on the live area.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum FlowFrames {
    /// One frame per column of the page.
    PerColumn,
    /// One frame on the live area, with the page's columns.
    LiveArea,
    /// One frame of one column on the live area.
    OneColumn,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct FlowOptions {
    /// Use the document's pages after the last frame's before adding any.
    pub following: bool,
    pub add: AddPages,
    pub frames: FlowFrames,
    /// Add one more page, its frame left empty, where the pages after the added ones would change
    /// sides without it.
    pub keep_sides: bool,
    /// Pages to add before giving up.
    pub max_pages: usize,
}

impl FlowOptions {
    /// Autoflow from a command: a frame per column on the pages that follow, then on pages added
    /// at the end of the document.
    pub(crate) fn auto(max_pages: usize) -> Self {
        FlowOptions { following: true, add: AddPages::DocumentEnd, frames: FlowFrames::PerColumn, keep_sides: false, max_pages }
    }

    /// Fixed-page autoflow: like autoflow on the document's own pages, adding none.
    pub(crate) fn fixed() -> Self {
        FlowOptions { add: AddPages::Never, ..Self::auto(0) }
    }

    /// Smart Text Reflow of the `primary` story, or of another one: only on pages it adds, where
    /// `settings` say.
    pub(crate) fn reflow(settings: SmartTextReflow, primary: bool, max_pages: usize) -> Self {
        let add = match settings.add_pages_to {
            AddPagesTo::EndOfStory => AddPages::AfterStory,
            AddPagesTo::EndOfSection => AddPages::SectionEnd,
            AddPagesTo::EndOfDocument => AddPages::LayoutEnd,
        };
        let frames = if primary { FlowFrames::LiveArea } else { FlowFrames::OneColumn };
        FlowOptions { following: false, add, frames, keep_sides: settings.preserve_facing_spreads, max_pages }
    }
}

/// The side of the spine each document page is on.
pub(crate) fn page_sides(d: &Document) -> HashMap<PageId, PageSide> {
    d.pages().map(|(_, _, p)| (p.id, p.side)).collect()
}

/// Whether the pages of `d` that `sides` lists are on those sides still.
pub(crate) fn keeps_sides(d: &Document, sides: &HashMap<PageId, PageSide>) -> bool {
    d.pages().all(|(_, _, p)| sides.get(&p.id).is_none_or(|side| *side == p.side))
}

/// The flow mode `p` asks for, one of `modes`: `flow`, or the older `autoflow` flag (true: `auto`),
/// which must agree with it. `None` when it names neither.
pub(crate) fn mode_param(p: &Value, modes: &[FlowMode], cmd: &str) -> Result<Option<FlowMode>> {
    let flow = match p.get("flow").filter(|v| !v.is_null()) {
        None => None,
        Some(v) => {
            let known = v.as_str().and_then(FlowMode::parse).filter(|m| modes.contains(m));
            let names = || modes.iter().map(|m| m.name()).collect::<Vec<_>>().join(", ");
            Some(known.ok_or_else(|| bad(cmd, format!("unknown flow {v} ({})", names())))?)
        }
    };
    let autoflow = p.get("autoflow").and_then(Value::as_bool);
    match (flow, autoflow) {
        (Some(f), Some(a)) if a != (f == FlowMode::Auto) => Err(bad(cmd, "autoflow and flow disagree")),
        (Some(f), _) => Ok(Some(f)),
        (None, a) => Ok(a.map(|a| if a { FlowMode::Auto } else { FlowMode::Manual })),
    }
}

/// Flow the rest of story `sid` after its last frame as `mode` says. Returns pages added.
pub(crate) fn run(mode: FlowMode, d: &mut Document, sid: StoryId, cmd: &str) -> Result<usize> {
    match mode {
        FlowMode::Manual | FlowMode::Semi => Ok(0),
        FlowMode::Auto => super::place_text_autoflow(d, sid, FlowOptions::auto(MAX_PAGES), cmd),
        FlowMode::Fixed => super::place_text_autoflow(d, sid, FlowOptions::fixed(), cmd),
    }
}

/// How many characters of story `sid` its frames don't hold (0: it fits).
pub(crate) fn characters_left(d: &Document, sid: StoryId) -> usize {
    let Some(at) = designcraft_compose::compose_story(d, sid, &Default::default()).overset_at else { return 0 };
    // At least one, also where only a table's rows are left over.
    d.story(sid).and_then(|s| s.text.get(at..)).map_or(0, |rest| rest.chars().count()).max(1)
}
