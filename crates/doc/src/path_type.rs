//! Type on a path: which objects take it, and the stretch of the path it covers.

use designcraft_geom::warp::{PathWarp, Stretch};

use crate::ids::{ItemId, StoryId};
use crate::item::{Content, Item, PathType, TextFrame, TextFrameOptions};
use crate::{DocError, Document};

/// Why a path of several subpaths takes no type.
pub const COMPOUND_PATH: &str = "Type can't go on a compound path. Release the compound path first.";

impl Document {
    /// Whether type on a closed path runs on over the path's first anchor. Under the first
    /// composition rules it stops there, as on an open path.
    pub fn wraps_type_on_paths(&self) -> bool {
        self.composition_revision() >= 2
    }

    /// The path of `it` measured the way type with options `pt` runs along it.
    pub fn path_type_warp(&self, it: &Item, pt: &PathType) -> PathWarp {
        PathWarp::new(&it.path.to_bezpath(), pt.flip).wrapping(self.wraps_type_on_paths())
    }

    /// The path of the type-on-a-path object `it` and the stretch of it between its brackets;
    /// `None` for every other object.
    pub fn path_type_stretch(&self, it: &Item) -> Option<(PathWarp, Stretch)> {
        let pt = it.text_frame()?.options.path.as_ref()?;
        let warp = self.path_type_warp(it, pt);
        let stretch = warp.stretch(pt.start, pt.end);
        Some((warp, stretch))
    }

    /// Why type can't be put on object `id`, or `None` when it can: it is one open or closed path
    /// with nothing in it, neither locked nor hidden (nor are its layer and the groups around it).
    pub fn refuses_path_type(&self, id: ItemId) -> Option<&'static str> {
        let (Some(it), Some(loc)) = (self.item(id), self.find(id)) else { return Some("This object is no longer here.") };
        let mut around: Vec<&Item> = Vec::with_capacity(loc.path.len());
        for &i in &loc.path {
            let next = match around.last() {
                Some(group) => group.children().get(i),
                None => self.spread(loc.spread).and_then(|sp| sp.items.get(i)),
            };
            around.extend(next.map(|it| &**it));
        }
        if around.iter().any(|a| a.locked || self.layer(a.layer).is_some_and(|l| l.locked)) {
            return Some("This object is locked.");
        }
        if around.iter().any(|a| a.hidden || self.layer(a.layer).is_some_and(|l| !l.visible)) {
            return Some("This object is hidden.");
        }
        match &it.content {
            Content::Text(_) => return Some("This object already holds text."),
            Content::Unassigned => {}
            _ => return Some("Type goes on an empty path."),
        }
        if it.is_group() || it.path.subpaths.is_empty() {
            return Some("Type goes on an empty path.");
        }
        if it.path.subpaths.len() > 1 {
            return Some(COMPOUND_PATH);
        }
        let length = PathWarp::new(&it.path.to_bezpath(), false).length();
        (!(length.is_finite() && length > 0.0)).then_some("The path has no length.")
    }

    /// What the empty object `it` becomes when a thread reaches it: type on the path when that is
    /// open, else a frame with the text inside it.
    pub(crate) fn threaded_frame(it: &Item, story: StoryId) -> TextFrame {
        let on_path = !it.path.is_closed() && it.path.subpaths.len() == 1;
        TextFrame { story, options: TextFrameOptions { path: on_path.then(PathType::default), ..Default::default() } }
    }

    /// Take the type off the path of `id`. A story other frames hold keeps its text and goes on
    /// without it; a story of this frame alone goes with it. The object stays as an empty path.
    pub fn delete_type_from_path(&mut self, id: ItemId) -> crate::Result<()> {
        let frame = self.item(id).ok_or(DocError::NoItem(id))?.text_frame();
        let story = frame.filter(|tf| tf.options.path.is_some()).map(|tf| tf.story).ok_or_else(|| DocError::Invalid("not type on a path".into()))?;
        let alone = if self.story(story).is_some_and(|st| st.frames.len() > 1) {
            // The frame leaves with a new empty story of its own.
            self.remove_from_thread(id)?;
            self.item(id).and_then(Item::text_frame).map(|tf| tf.story).ok_or(DocError::NoItem(id))?
        } else {
            self.story_element_to_item(story, id);
            story
        };
        self.stories.remove(&alone);
        self.item_mut(id).ok_or(DocError::NoItem(id))?.content = Content::Unassigned;
        Ok(())
    }
}
