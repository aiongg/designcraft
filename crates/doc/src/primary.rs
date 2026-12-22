//! Primary text frames: the text frame of a parent page that the document's primary story
//! ([`DocSettings::primary_story`](crate::DocSettings::primary_story)) runs through. Each document
//! page the story runs over holds a frame that overrides its parent page's primary text frame.

use std::collections::HashMap;
use std::sync::Arc;

use crate::ids::ItemId;
use crate::item::Item;
use crate::overrides::FollowGroup;
use crate::{Document, ParaFormat, SpreadRef};
use designcraft_geom::Vec2;

impl Item {
    /// Whether this is marked as a primary text frame. The mark means something only on an object
    /// that stands on a parent page itself, not in a group there.
    pub fn is_primary_text_frame(&self) -> bool {
        self.text_frame().is_some_and(|t| t.options.primary && t.options.path.is_none())
    }

    /// Take the primary text frame mark off this object and the objects in it.
    pub(crate) fn clear_primary_marks(&mut self) {
        let mut marked = false;
        self.walk(&mut |i| marked |= i.text_frame().is_some_and(|t| t.options.primary));
        if !marked {
            return;
        }
        if let Some(t) = self.text_frame_mut() {
            t.options.primary = false;
        }
        for c in self.children_mut().into_iter().flatten() {
            Arc::make_mut(c).clear_primary_marks();
        }
    }
}

impl Document {
    /// The primary text frames of the parent pages, each with the index of its parent spread.
    pub fn primary_parent_frames(&self) -> HashMap<ItemId, usize> {
        let frames =
            |(i, sp): (usize, &Arc<crate::Spread>)| sp.items.iter().filter(|it| it.is_primary_text_frame()).map(|it| (it.id, i)).collect::<Vec<_>>();
        self.parents.iter().enumerate().flat_map(frames).collect()
    }

    /// The primary text frame document page `page` gets from its parent, and the x offset from its
    /// parent spread to the page's spread. A parent without one of its own passes on the frame of
    /// the parent it is based on. The page's own overrides and its Hide Parent Items don't matter.
    pub fn primary_frame_for_page(&self, page: usize) -> Option<(ItemId, f64)> {
        let (si, pi) = self.page_loc(page)?;
        let sr = SpreadRef::Doc(si);
        let x = self.spread(sr)?.pages.get(pi)?.x;
        // Front to back; what a parent page overrides of the parents behind it doesn't show.
        let mut overridden = Vec::new();
        for (ppi, ppage) in self.shown_parent_pages(sr, pi).into_iter().rev() {
            let Some(parent) = self.parents.get(ppi) else { continue };
            let Some(pg) = parent.pages.get(ppage) else { continue };
            let on_page = |it: &Item| parent.pages.len() < 2 || parent.page_at_x(it.bounds().center().x) == Some(ppage);
            if let Some(it) = parent.items.iter().rfind(|it| it.is_primary_text_frame() && on_page(it) && !overridden.contains(&it.id)) {
                return Some((it.id, x - pg.x));
            }
            overridden.extend(pg.overridden.iter().copied());
        }
        None
    }

    /// New Document's Primary Text Frame: a margin-sized frame on each page of the first parent,
    /// and on every document page a frame that overrides it, threaded into the primary story. The
    /// parent's frames are threaded too, in the order of its pages.
    pub(crate) fn add_primary_frames(&mut self, columns: u32, gutter: f64) {
        let pages: Vec<(SpreadRef, usize)> =
            self.spreads.iter().enumerate().flat_map(|(si, sp)| (0..sp.pages.len()).map(move |pi| (SpreadRef::Doc(si), pi))).collect();
        let on_pages = self.add_threaded_frames(&pages, columns, gutter);
        self.settings.primary_story = on_pages.first().and_then(|(_, f)| self.item(*f)?.text_frame()).map(|t| t.story);
        let parent_pages: Vec<(SpreadRef, usize)> =
            (0..self.parents.first().map_or(0, |p| p.pages.len())).map(|pi| (SpreadRef::Parent(0), pi)).collect();
        for (_, f) in self.add_threaded_frames(&parent_pages, columns, gutter) {
            if let Some(t) = self.item_mut(f).and_then(Item::text_frame_mut) {
                t.options.primary = true;
            }
        }
        for (page, f) in on_pages {
            let Some((parent, dx)) = self.primary_frame_for_page(page) else { continue };
            let shift = Vec2::new(dx, 0.0);
            let Some(from) = self.item(parent).cloned() else { continue };
            if let Some(it) = self.item_mut(f) {
                it.retarget_override(Some(parent));
                // In the same place, but in the coordinates of the parent's frame, as every other override: what is drawn over
                // the frame then stays on it when the frame takes the parent's outline.
                let off = it.bounds().origin() - (from.bounds().origin() + shift);
                if off.hypot() < 1e-6 && (it.bounds().size() - from.bounds().size()).to_vec2().hypot() < 1e-6 {
                    it.take_group(&from, FollowGroup::Transform, shift);
                }
            }
            if let Some((si, pi)) = self.page_loc(page) {
                Arc::make_mut(&mut self.spreads[si]).pages[pi].overridden.push(parent);
            }
        }
        // They are what the parent's frames are, but for the text.
        self.follow_where_equal(|_| true);
    }

    /// A margin-sized text frame on each of `pages` (a spread and a page in it), threaded in that
    /// order into one new empty story. Each comes with the index of its page in `pages`.
    fn add_threaded_frames(&mut self, pages: &[(SpreadRef, usize)], columns: u32, gutter: f64) -> Vec<(usize, ItemId)> {
        let layer = self.default_layer();
        let mut made: Vec<(usize, ItemId)> = Vec::new();
        for (i, &(sr, pi)) in pages.iter().enumerate() {
            let Some(r) = self.spread(sr).and_then(|sp| sp.pages.get(pi)).map(|pg| pg.margin_rect()) else { continue };
            let Ok((f, _)) = self.add_text_frame(sr, r, layer, "", ParaFormat::default()) else { continue };
            if let Some(t) = self.item_mut(f).and_then(Item::text_frame_mut) {
                t.options.columns = columns.max(1);
                t.options.gutter = gutter;
            }
            if let Some(&(_, before)) = made.last() {
                let _ = self.thread(before, f);
            }
            made.push((i, f));
        }
        made
    }

    /// A facing page that changes sides shows the other page of its parent spread: its frame that
    /// overrides the primary text frame there overrides the one of the page it shows now. The
    /// frame itself stays as it is. What the user hasn't changed on it follows the new one, from the
    /// next change of that on.
    pub fn relink_primary_frames(&mut self) {
        let primary = self.primary_parent_frames();
        if primary.is_empty() {
            return;
        }
        let mut first_page = 0;
        for si in 0..self.spreads.len() {
            let sp = &self.spreads[si];
            let mut relink = Vec::new();
            for it in &sp.items {
                let Some(from) = it.overrides.filter(|o| primary.contains_key(o)) else { continue };
                let Some(pi) = sp.page_at_x(it.bounds().center().x) else { continue };
                let Some((to, _)) = self.primary_frame_for_page(first_page + pi) else { continue };
                // A frame of another parent spread stays linked until a parent is applied.
                if to != from && primary.get(&to) == primary.get(&from) && !sp.pages[pi].overridden.contains(&to) {
                    relink.push((it.id, pi, from, to));
                }
            }
            first_page += sp.pages.len();
            for (id, pi, from, to) in relink {
                if let Some(it) = self.item_mut(id) {
                    it.retarget_override(Some(to));
                }
                for o in Arc::make_mut(&mut self.spreads[si]).pages[pi].overridden.iter_mut().filter(|o| **o == from) {
                    *o = to;
                }
            }
        }
    }
}
