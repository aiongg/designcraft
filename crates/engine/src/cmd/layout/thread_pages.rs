//! Threaded text over pages inserted between two of its frames: a story that Smart Text Reflow lets flow, and that runs in
//! primary text frames, goes on through the ones the new pages have from their parent. Any other thread skips the new pages.

use std::collections::HashSet;

use designcraft_doc::{Document, ItemId, PageId, SpreadId, StoryId};

use super::Result;
use crate::cmd::primary_frame::continue_on_page;

/// The stories Smart Text Reflow lets flow, the primary one first.
fn flowing(d: &Document) -> Vec<StoryId> {
    let reflow = &d.settings.smart_text_reflow;
    if !reflow.enabled {
        return Vec::new();
    }
    let primary = d.settings.primary_story;
    let others = d.stories.keys().copied().filter(|sid| !reflow.limit_to_primary && Some(*sid) != primary);
    primary.into_iter().chain(others).collect()
}

/// Of each flowing story that has a frame on the page before page `at` and its next one on page `from` or later: the frame
/// before the gap.
fn threads_over(d: &Document, at: usize, from: usize) -> Vec<ItemId> {
    let Some((si, pi)) = at.checked_sub(1).and_then(|page| d.page_loc(page)) else { return Vec::new() };
    let Some(sp) = d.spreads.get(si) else { return Vec::new() };
    let mut on_page: HashSet<ItemId> = HashSet::new();
    for it in sp.items.iter().filter(|it| sp.page_at_x(it.bounds().center().x) == Some(pi)) {
        it.walk(&mut |it| {
            on_page.insert(it.id);
        });
    }
    let over = |pair: &[ItemId]| match pair {
        [before, next] if on_page.contains(before) => d.page_of_item(*next).filter(|page| *page >= from).map(|_| *before),
        _ => None,
    };
    let last = |sid: StoryId| d.story(sid)?.frames.windows(2).rev().find_map(over);
    flowing(d).into_iter().filter_map(last).collect()
}

/// Whether `parent`, or a parent it is based on, has a primary text frame.
fn has_primary_frame(d: &Document, parent: Option<SpreadId>) -> bool {
    let with: HashSet<usize> = d.primary_parent_frames().into_values().collect();
    let (mut next, mut seen) = (parent, HashSet::new());
    while let Some(id) = next.filter(|id| seen.insert(*id)) {
        let Some(at) = d.parent_index(id) else { return false };
        if with.contains(&at) {
            return true;
        }
        next = d.parents.get(at).and_then(|sp| sp.parent.as_ref()).and_then(|info| info.based_on);
    }
    false
}

/// How many pages Insert Pages adds before page `at` when it is asked for `count` pages with `parent`: one more than an odd
/// number, in a document that keeps its facing pages in place (Preserve Facing-Page Spreads), when text goes on through them.
pub(super) fn balanced(d: &Document, at: usize, count: usize, parent: Option<SpreadId>) -> usize {
    let keeps_sides = d.settings.facing_pages && d.settings.shuffle_pages && d.settings.smart_text_reflow.preserve_facing_spreads;
    let odd = count % 2 == 1 && keeps_sides && has_primary_frame(d, parent) && !threads_over(d, at, at).is_empty();
    count.saturating_add(usize::from(odd))
}

/// Carry the threads that run over the pages `new`, just inserted together, on through the primary text frames these have
/// from their parent, one story to a page. Returns how many frames that added.
pub(super) fn thread_through(d: &mut Document, new: &[PageId]) -> Result<usize> {
    let mut free = d.page_positions(new);
    let (Some(&first), Some(&last)) = (free.iter().min(), free.iter().max()) else { return Ok(0) };
    let mut added = 0_usize;
    for mut before in threads_over(d, first, last.saturating_add(1)) {
        let mut left = Vec::new();
        for page in free {
            match continue_on_page(d, page, before)? {
                Some(frame) => {
                    before = frame;
                    added = added.saturating_add(1);
                }
                None => left.push(page),
            }
        }
        free = left;
    }
    Ok(added)
}
