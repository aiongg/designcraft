//! How autoflow sets the frames that hold the rest of a story: which pages it uses, where it adds
//! pages, and the frames it makes on them.

/// Pages autoflow from a command may add before it gives up.
pub(crate) const MAX_PAGES: usize = 2000;

/// Where autoflow adds pages once the pages it may use are full.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum AddPages {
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

    /// Smart Text Reflow of the primary story: pages right after its last frame's.
    pub(crate) fn primary(max_pages: usize) -> Self {
        FlowOptions { following: false, add: AddPages::AfterStory, frames: FlowFrames::LiveArea, max_pages }
    }
}
