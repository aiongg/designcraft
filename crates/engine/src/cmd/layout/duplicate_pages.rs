//! Copies of pages in the document they are in: Duplicate Spread, for several spreads too, and Duplicate Page.

use std::ops::Range;
use std::sync::Arc;

use designcraft_doc::{Document, Guide, Item, Orientation, Page, PageId, PageOwners, Spread, SpreadRef};
use designcraft_geom::Vec2;

use super::other_document::page_loc_by_id;
use super::{Result, bad};
use crate::cmd::object::duplicate_from_placed;

/// What to copy.
#[derive(Clone, Copy)]
pub(super) enum Part {
    /// A spread, with all its objects.
    Spread(usize),
    /// A page, by its index in the document, with the objects on it.
    Page(usize),
}

/// The pages to copy of one spread, as it was before the command.
struct Source {
    spread: Arc<Spread>,
    pages: Range<usize>,
    /// Objects beside the pages are copied too.
    beside: bool,
}

/// A source and the ids of the copies of its pages.
type Copied<'a> = (&'a Source, Vec<PageId>);

impl Source {
    fn new(d: &Document, id: &str, part: Part) -> Result<Source> {
        let (si, pages, beside) = match part {
            Part::Spread(si) => (si, None, true),
            Part::Page(abs) => {
                let (si, pi) = d.page_loc(abs).ok_or_else(|| bad(id, format!("no page {abs}")))?;
                (si, Some(pi..pi.saturating_add(1)), false)
            }
        };
        let spread = d.spreads.get(si).cloned().ok_or_else(|| bad(id, "no such spread"))?;
        let pages = pages.unwrap_or(0..spread.pages.len());
        Ok(Source { spread, pages, beside })
    }

    fn pages(&self) -> &[Page] {
        self.spread.pages.get(self.pages.clone()).unwrap_or_default()
    }

    /// Insert the copies, blank, after the source's pages or at the end of `d`. A page of a spread that doesn't shuffle is
    /// copied after the whole spread.
    fn insert(&self, d: &mut Document, owners: &PageOwners, at_end: bool) -> Result<Vec<PageId>> {
        let followed = if !self.beside && self.spread.allow_shuffle { self.pages().last() } else { self.spread.pages.last() };
        let after = followed.filter(|_| !at_end).and_then(|page| d.page_positions(&[page.id]).first().copied());
        let after = after.unwrap_or_else(|| d.page_count().saturating_sub(1));
        let parent = self.pages().first().and_then(|page| page.parent);
        let ids = d.insert_pages_owned(owners, Some(after), self.pages().len(), parent)?;
        // Pages that don't shuffle are inserted one to a spread: the copy is one spread.
        d.group_copies(owners, &[ids.iter().copied().zip(self.pages().iter().map(|page| page.side)).collect()]);
        Ok(ids)
    }

    /// Give the copies the settings of their pages. The objects of the other pages stay with them when widths change.
    fn set_up(&self, d: &mut Document, ids: &[PageId], owners: &PageOwners) {
        for (src, id) in self.pages().iter().zip(ids) {
            let Some((si, pi)) = page_loc_by_id(d, *id) else { continue };
            let Some(sp) = d.spreads.get_mut(si).map(Arc::make_mut) else { continue };
            let Some(page) = sp.pages.get_mut(pi) else { continue };
            // A copy on the other side of the spine has its dragged columns mirrored.
            let columns = page.columns_from(src);
            *page = Page { id: page.id, x: page.x, side: page.side, columns, guides: Vec::new(), ..src.clone() };
            if !self.beside
                && let Some(first) = self.spread.pages.first()
            {
                // The spread's, which its first page stores.
                (page.transition, page.view_rotation) = (first.transition, first.view_rotation);
            }
            sp.relayout_with_items(owners);
            d.sync_page_margins(si, pi);
        }
    }

    /// The guides of the copy of page `pi` of the spread, in the spread's coordinates. One page of several takes the spread's
    /// guides that cross it as guides of its own, so that they don't cross the pages next to the copy.
    fn guides(&self, pi: usize) -> Vec<Guide> {
        let sp = &self.spread;
        let own = sp.pages.get(pi).map(|page| page.guides.clone()).unwrap_or_default();
        if self.pages.len() == sp.pages.len() {
            return own;
        }
        let crosses = |g: &&Guide| g.spread && (g.orientation == Orientation::Horizontal || sp.page_at_x(g.position) == Some(pi));
        let of_spread = sp.pages.iter().flat_map(|page| &page.guides).filter(crosses).map(|g| Guide { spread: false, ..g.clone() });
        own.into_iter().filter(|g| !g.spread).chain(of_spread).collect()
    }

    /// Give the copies the guides of their pages, once every page has its final place.
    fn copy_guides(&self, d: &mut Document, ids: &[PageId]) {
        for ((pi, src), id) in self.pages.clone().zip(self.pages()).zip(ids) {
            let Some((si, at)) = page_loc_by_id(d, *id) else { continue };
            let Some(page) = d.spreads.get_mut(si).and_then(|sp| Arc::make_mut(sp).pages.get_mut(at)) else { continue };
            let dx = page.x - src.x;
            page.guides = self.guides(pi);
            for g in page.guides.iter_mut().filter(|g| g.orientation == Orientation::Vertical) {
                g.position += dx;
            }
        }
    }

    /// Whether `it`, an object of page `page`, is copied with it.
    fn takes(&self, page: &Page, it: &Item) -> bool {
        let (p, b) = (page.bounds(), it.bounds());
        self.beside || (b.x0 <= p.x1 && b.x1 >= p.x0 && b.y0 <= p.y1 && b.y1 >= p.y0)
    }
}

/// Copy `parts` of `d`, each right after itself, or all at the end, and return the index of the first part's first copy.
/// With `to`, the first part's copy goes to that index, counted without it. `id` is the command to name in a refusal.
pub(super) fn duplicate(d: &mut Document, id: &str, parts: &[Part], at_end: bool, to: Option<usize>) -> Result<usize> {
    if to.is_some_and(|to| to > d.page_count()) {
        return Err(bad(id, "no such page"));
    }
    let src = d.clone();
    let mut owners = d.page_owners();
    let sources = parts.iter().map(|part| Source::new(&src, id, *part)).collect::<Result<Vec<_>>>()?;
    // All copies are inserted before one gets its settings or objects, so that no later one regroups them.
    let mut copies: Vec<Copied<'_>> = Vec::with_capacity(sources.len());
    for source in &sources {
        let ids = source.insert(d, &owners, at_end)?;
        copies.push((source, ids));
    }
    let hidden: Vec<PageId> = copies.iter().filter(|(source, _)| source.spread.hidden).flat_map(|(_, ids)| ids.iter().copied()).collect();
    d.hide_pages(&owners, &d.page_positions(&hidden));
    for (source, ids) in &copies {
        source.set_up(d, ids, &owners);
    }
    for (source, ids) in &copies {
        source.copy_guides(d, ids);
    }
    copy_objects(d, &src, &copies, &mut owners)?;
    // A copy on the other side of the spine shows the other page of its parent.
    d.relink_primary_frames();
    let Some((_, first)) = copies.first() else { return Ok(0) };
    let placed = d.page_positions(first);
    let at = placed.first().copied().ok_or_else(|| bad(id, "inserting a page failed"))?;
    let Some(to) = to else { return Ok(at) };
    // `to` counts pages without the copy.
    d.move_pages_owned(&owners, &placed, if to < at { to } else { to.saturating_add(placed.len()) })?;
    Ok(to)
}

/// Copy the objects of all `copies` in one operation, so that threads and cross-references between them stay linked.
fn copy_objects(d: &mut Document, src: &Document, copies: &[Copied<'_>], owners: &mut PageOwners) -> Result<()> {
    let (mut placed, mut on) = (Vec::new(), Vec::new());
    for (source, ids) in copies {
        let place = |id: &PageId| page_loc_by_id(d, *id).and_then(|(si, pi)| Some((*id, si, d.spreads.get(si)?.pages.get(pi)?.x)));
        let places: Vec<Option<(PageId, usize, f64)>> = ids.iter().map(place).collect();
        for it in &source.spread.items {
            let pi = owners.page_on(&source.spread, it).unwrap_or(0);
            let Some(k) = pi.checked_sub(source.pages.start) else { continue };
            let (Some(from), Some(Some((page, si, x)))) = (source.pages().get(k), places.get(k)) else { continue };
            if source.takes(from, it) {
                placed.push((it.id, SpreadRef::Doc(*si), Vec2::new(x - from.x, 0.0)));
                on.push(*page);
            }
        }
    }
    for (copy, page) in duplicate_from_placed(d, src, &placed)?.into_iter().zip(on) {
        owners.record(copy, page);
    }
    Ok(())
}
