//! Primary text frames: the text frame of a parent page that the document's primary story
//! ([`DocSettings::primary_story`](crate::DocSettings::primary_story)) runs through. Each document
//! page the story runs over holds a frame that overrides its parent page's primary text frame.

use std::collections::HashMap;
use std::sync::Arc;

use crate::ids::ItemId;
use crate::item::Item;
use crate::{Document, PageSide, ParaFormat, SpreadRef};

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
        let (frame, parent_x) = self.front_primary_frame(&self.shown_parent_pages(sr, pi))?;
        Some((frame, x - parent_x))
    }

    /// The front primary text frame of the parent pages `pages` (parent and page index, back to
    /// front), with the x of its page.
    fn front_primary_frame(&self, pages: &[(usize, usize)]) -> Option<(ItemId, f64)> {
        // Front to back; what a parent page overrides of the parents behind it doesn't show.
        let mut overridden = Vec::new();
        for &(ppi, ppage) in pages.iter().rev() {
            let Some(parent) = self.parents.get(ppi) else { continue };
            let Some(pg) = parent.pages.get(ppage) else { continue };
            let on_page = |it: &Item| parent.pages.len() < 2 || parent.page_at_x(it.bounds().center().x) == Some(ppage);
            if let Some(it) = parent.items.iter().rfind(|it| it.is_primary_text_frame() && on_page(it) && !overridden.contains(&it.id)) {
                return Some((it.id, pg.x));
            }
            overridden.extend(pg.overridden.iter().copied());
        }
        None
    }

    /// Whether the primary story of a document with facing pages runs through frames of parent pages,
    /// and the parent of the last of them has a primary text frame for only one side: pages of the
    /// other side have no frame for the story to go on in. A parent's own frames count, and those of
    /// the parent it is based on. The story's frames may stand on the side without one.
    pub fn primary_frame_missing_on_a_side(&self) -> bool {
        let Some(story) = self.settings.primary_story.filter(|_| self.settings.facing_pages).and_then(|sid| self.story(sid)) else { return false };
        let on_parent = |id: ItemId| matches!(self.find(id).map(|l| l.spread), Some(SpreadRef::Parent(_)));
        let follows = |f: &ItemId| self.item(*f).and_then(|it| it.overrides).is_some_and(on_parent);
        let Some(last) = story.frames.iter().copied().rfind(follows) else { return false };
        let parent = self.page_of_item(last).and_then(|p| self.page(p)?.parent).and_then(|id| self.parent_index(id));
        let Some((at, spread)) = parent.and_then(|at| Some((at, self.parents.get(at)?))) else { return false };
        let has_frame = |side: PageSide| {
            let Some(pi) = spread.parent_page_at(side, 0) else { return false };
            let mut pages = Vec::new();
            if spread.pages.get(pi).is_some_and(|pg| pg.show_parent_items) {
                pages = self.shown_parent_pages(SpreadRef::Parent(at), pi);
            }
            pages.push((at, pi));
            self.front_primary_frame(&pages).is_some()
        };
        // A parent without any is an ordinary parent, and the story goes on in the live area.
        has_frame(PageSide::Left) != has_frame(PageSide::Right)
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
            let Some((parent, _)) = self.primary_frame_for_page(page) else { continue };
            if let Some(it) = self.item_mut(f) {
                it.overrides = Some(parent);
            }
            if let Some((si, pi)) = self.page_loc(page) {
                Arc::make_mut(&mut self.spreads[si]).pages[pi].overridden.push(parent);
            }
        }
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
    /// frame itself stays as it is.
    pub(crate) fn relink_primary_frames(&mut self) {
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
                    it.overrides = Some(to);
                }
                for o in Arc::make_mut(&mut self.spreads[si]).pages[pi].overridden.iter_mut().filter(|o| **o == from) {
                    *o = to;
                }
            }
        }
    }
}
