//! Taking what a view no longer shows out of the selection.

use designcraft_doc::{ItemId, SpreadId, SpreadRef, StoryId};

use crate::Session;

impl Session {
    /// Deselect the objects, guides, cells and anchored object on `spreads`, and with `caret` the
    /// text selection, whose moving end is on one of them. A page picked with the Page tool stays:
    /// the Pages panel still shows it. Returns whether the selection changed.
    pub fn deselect_on_spreads(&mut self, spreads: &[SpreadId], caret: bool) -> bool {
        let Some(st) = self.active() else { return false };
        let doc = st.doc.clone();
        let on = |r: SpreadRef| doc.spread(r).is_some_and(|sp| spreads.contains(&sp.id));
        let holds = |id: ItemId| doc.find(id).is_some_and(|loc| on(loc.spread));
        // Cells and an anchored object show wherever their story runs, so they go with all of it.
        let story_on = |id: StoryId| doc.story(id).is_some_and(|s| !s.frames.is_empty() && s.frames.iter().all(|f| holds(*f)));
        let mut next = st.selection.clone();
        next.items.retain(|id| !holds(*id));
        next.anchors.retain(|a| !holds(a.0));
        next.wrap_anchors.retain(|a| !holds(a.0));
        next.guides.retain(|g| !on(g.spread));
        next.key = next.key.filter(|id| !holds(*id));
        next.content &= !next.items.is_empty();
        next.cells = next.cells.filter(|c| !caret && !story_on(c.story));
        next.anchored = next.anchored.filter(|a| !story_on(a.story));
        if caret {
            next.text = None;
        }
        if next == st.selection {
            return false;
        }
        if caret && let Err(e) = self.end_composition() {
            log::warn!("ending the IME composition: {e}");
        }
        let Some(st) = self.active_mut() else { return false };
        st.selection = next;
        st.bump_revision();
        true
    }
}
