//! The page a story is on, also when its frame is anchored in the text of another story.

use std::collections::HashMap;

use designcraft_doc::{Document, ItemId, StoryId};

/// Where the text frames of a document are, read once for a command that asks about several stories.
pub(in crate::cmd) struct StoryPlaces {
    /// The absolute page of each frame on a spread of the document.
    page: HashMap<ItemId, usize>,
    /// The story each anchored frame is in.
    anchored: HashMap<ItemId, StoryId>,
}

impl StoryPlaces {
    pub fn new(d: &Document) -> StoryPlaces {
        let mut page = HashMap::new();
        for (si, sp) in d.spreads.iter().enumerate() {
            let first = d.first_page_of_spread(si);
            for it in &sp.items {
                let at = first.saturating_add(sp.page_at_x(it.bounds().center().x).unwrap_or(0));
                it.walk(&mut |i| {
                    if i.text_frame().is_some() {
                        page.insert(i.id, at);
                    }
                });
            }
        }
        let anchored = d.anchored_items().into_iter().filter(|(_, it)| it.text_frame().is_some()).map(|(host, it)| (it.id, host)).collect();
        StoryPlaces { page, anchored }
    }

    /// The absolute page of the first frame of story `sid` that is on one; for a story in anchored frames, the page of
    /// the text they are in. None on a parent page.
    pub fn page_of(&self, d: &Document, sid: StoryId) -> Option<usize> {
        let mut at = sid;
        // A damaged file can anchor a story in itself: no chain is longer than there are stories.
        for _ in 0..d.stories.len() {
            let frames = &d.story(at)?.frames;
            if let Some(page) = frames.iter().find_map(|f| self.page.get(f)) {
                return Some(*page);
            }
            at = *frames.iter().find_map(|f| self.anchored.get(f))?;
        }
        None
    }
}
