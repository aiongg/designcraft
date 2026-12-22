//! Which parent items an override command copies, and the copies.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::Arc;

use designcraft_doc::{Document, FollowGroup, Item, ItemId, SpreadRef, StoryId};
use designcraft_geom::Vec2;

use super::allow::parent_items_that;
use super::parent_items;
use crate::Result;
use crate::cmd::object::{CopiedFieldNames, duplicate_from_other_with_story_map};

/// A parent item that shows on a page.
struct Shown {
    /// Index of the page on its spread.
    page: usize,
    id: ItemId,
    /// From the parent spread to the document spread.
    off: Vec2,
    /// The command names it, or names no item and it is visible.
    asked: bool,
    copied: bool,
}

/// What an override command copies.
#[derive(Default)]
pub(super) struct Plan {
    /// Each set is on one spread (its index) and is copied in one operation.
    sets: Vec<(usize, Vec<Shown>)>,
    /// How many visible parent items stay because they don't allow overrides.
    pub(super) skipped: usize,
}

impl Plan {
    /// The parent items of `pages` (0-based) that `wanted` lists, or else all visible ones, and with each text frame the
    /// other visible frames of its thread on the spread. Items that don't allow overrides stay.
    pub(super) fn new(d: &Document, pages: &[usize], wanted: Option<&[ItemId]>) -> Plan {
        let mut spreads: BTreeMap<usize, BTreeSet<usize>> = BTreeMap::new();
        for (si, pi) in pages.iter().filter_map(|abs| d.page_loc(*abs)) {
            spreads.entry(si).or_default().insert(pi);
        }
        let refused = parent_items_that(d, false);
        let items: HashMap<ItemId, &Arc<Item>> = d.parents.iter().flat_map(|sp| sp.items.iter()).map(|it| (it.id, it)).collect();
        let visible = |id: &ItemId| items.get(id).is_some_and(|it| !it.hidden && d.layer(it.layer).is_none_or(|l| l.visible));
        let stories = |id: &ItemId| items.get(id).map(|it| stories_in(it)).unwrap_or_default();
        let mut plan = Plan::default();
        for (si, asked_pages) in spreads {
            let first = d.first_page_of_spread(si);
            for set in same_parent_pages(d, si) {
                let mut shown = Vec::new();
                for page in set {
                    for (id, off) in parent_items(d, first.saturating_add(page)).unwrap_or_default() {
                        let asked = asked_pages.contains(&page) && wanted.map_or_else(|| visible(&id), |w| w.contains(&id));
                        shown.push(Shown { page, id, off, asked, copied: asked && !refused.contains(&id) });
                    }
                }
                let threads = join_threads(&mut shown, &stories, &|id: &ItemId| visible(id) && !refused.contains(id));
                let stays = |s: &&Shown| refused.contains(&s.id) && visible(&s.id) && (s.asked || !threads.is_disjoint(&stories(&s.id)));
                plan.skipped = plan.skipped.saturating_add(shown.iter().filter(stays).count());
                shown.retain(|s| s.copied);
                if !shown.is_empty() {
                    plan.sets.push((si, shown));
                }
            }
        }
        plan
    }

    pub(super) fn is_empty(&self) -> bool {
        self.sets.is_empty()
    }

    /// Makes the copies. Returns all of them, the frames of a thread in its order, and the ones the command asked for.
    pub(super) fn copy(&self, d: &mut Document) -> Result<(Vec<ItemId>, Vec<ItemId>)> {
        let (mut all, mut asked) = (Vec::new(), Vec::new());
        for (si, shown) in &self.sets {
            let picked: Vec<_> = shown.iter().map(|s| (s.page, s.id, s.off)).collect();
            let copies = copy_set(d, *si, &picked)?;
            asked.extend(copies.iter().zip(shown).filter(|(_, s)| s.asked).map(|(id, _)| *id));
            all.extend(in_thread_order(d, copies));
        }
        Ok((all, asked))
    }
}

/// The pages of document spread `si`, apart where the same parent page would show twice: two pages with a single-page
/// parent each show its threads for themselves, while the two sides of a facing parent show one thread together.
fn same_parent_pages(d: &Document, si: usize) -> Vec<Vec<usize>> {
    let count = d.spreads.get(si).map_or(0, |sp| sp.pages.len());
    let mut sets: Vec<Vec<usize>> = Vec::new();
    // The last page of each parent that the current set shows.
    let mut last: BTreeMap<usize, usize> = BTreeMap::new();
    for page in 0..count {
        let behind = d.shown_parent_pages(SpreadRef::Doc(si), page);
        let again = behind.iter().any(|(parent, at)| last.get(parent).is_some_and(|had| had >= at));
        match sets.last_mut() {
            Some(set) if !again => set.push(page),
            _ => {
                last.clear();
                sets.push(vec![page]);
            }
        }
        last.extend(behind);
    }
    sets
}

/// The stories the text frames of `it` show, those in groups included.
fn stories_in(it: &Item) -> HashSet<StoryId> {
    let mut out = HashSet::new();
    it.walk(&mut |i| out.extend(i.text_frame().map(|t| t.story)));
    out
}

/// Takes in every item that `may_join` and holds a frame of a story that a copied one shows. Returns those stories.
fn join_threads(shown: &mut [Shown], stories: &impl Fn(&ItemId) -> HashSet<StoryId>, may_join: &impl Fn(&ItemId) -> bool) -> HashSet<StoryId> {
    let mut threads: HashSet<StoryId> = shown.iter().filter(|s| s.copied).flat_map(|s| stories(&s.id)).collect();
    if threads.is_empty() {
        return threads;
    }
    // A group can hold frames of two stories, so one that joins can bring another thread.
    loop {
        let mut grew = false;
        for s in shown.iter_mut().filter(|s| !s.copied && may_join(&s.id)) {
            let own = stories(&s.id);
            if !own.is_disjoint(&threads) {
                threads.extend(own);
                s.copied = true;
                grew = true;
            }
        }
        if !grew {
            return threads;
        }
    }
}

/// Puts copies of `picked` (page on the spread, parent item, offset) on document spread `si`, each hiding the parent item
/// it overrides on its page. One operation: the frames of a thread stay threaded, in the parent's order, and copied form
/// fields keep the names they share. No parent item is listed twice.
pub(super) fn copy_set(d: &mut Document, si: usize, picked: &[(usize, ItemId, Vec2)]) -> Result<Vec<ItemId>> {
    let src = d.clone();
    let ids: Vec<ItemId> = picked.iter().map(|(_, id, _)| *id).collect();
    let entries: Vec<_> = picked.iter().filter(|(_, id, _)| src.item(*id).is_some()).map(|(_, id, off)| (*id, SpreadRef::Doc(si), *off)).collect();
    let (copies, _) = duplicate_from_other_with_story_map(d, &src, &entries, &mut CopiedFieldNames::excluding(&ids))?;
    for (copy, (of, _, _)) in copies.iter().zip(&entries) {
        if let Some(it) = d.item_mut(*copy) {
            it.detach();
            it.overrides = Some(*of);
        }
    }
    if let Some(sp) = d.spreads.get_mut(si).map(Arc::make_mut) {
        for (page, id, _) in picked {
            if let Some(pg) = sp.pages.get_mut(*page) {
                pg.overridden.push(*id);
            }
        }
    }
    let made: HashSet<ItemId> = copies.iter().copied().collect();
    for copy in d.override_copies(SpreadRef::Doc(si)).iter().filter(|copy| made.contains(&copy.id)) {
        d.follow(copy, FollowGroup::ALL);
    }
    Ok(copies)
}

/// `copies` with the text frames of each story in thread order, in the places they have among the others.
fn in_thread_order(d: &Document, mut copies: Vec<ItemId>) -> Vec<ItemId> {
    let mut threads: BTreeMap<StoryId, Vec<usize>> = BTreeMap::new();
    for (k, id) in copies.iter().enumerate() {
        if let Some(t) = d.item(*id).and_then(Item::text_frame) {
            threads.entry(t.story).or_default().push(k);
        }
    }
    for (story, places) in threads.iter().filter(|(_, places)| places.len() > 1) {
        let mut frames: Vec<ItemId> = places.iter().filter_map(|k| copies.get(*k).copied()).collect();
        let order = d.story(*story).map(|st| st.frames.as_slice()).unwrap_or_default();
        frames.sort_by_key(|id| order.iter().position(|f| f == id));
        for (k, id) in places.iter().zip(frames) {
            if let Some(place) = copies.get_mut(*k) {
                *place = id;
            }
        }
    }
    copies
}
