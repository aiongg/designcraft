//! Overrides take what an edit changed on their parent items, in the groups of attributes they follow.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use designcraft_doc::{Document, FollowGroup, Item, ItemFlags, ItemId, OverrideCopy, PageId, Spread, SpreadRef, StoryId};
use designcraft_geom::Vec2;

use crate::cmd::object::{copy_inside, refill_story};

/// Whether an edit that turned `before` into `d` can have changed the parent item of an override.
pub(crate) fn needed(d: &Document, before: &Document) -> bool {
    let has = |sp: &Arc<Spread>| sp.items.has_any(ItemFlags::OVERRIDE) || sp.pages.iter().any(|pg| !pg.overridden.is_empty());
    d.spreads.iter().chain(&d.parents).any(has) && (parents_differ(d, before) || offsets_differ(d, before) || parent_text_differs(d, before))
}

/// Whether a page shows its parent's items elsewhere than before.
fn offsets_differ(d: &Document, before: &Document) -> bool {
    let moved = |d: &Document| -> HashMap<PageId, Vec2> {
        d.spreads.iter().flat_map(|sp| &sp.pages).map(|pg| (pg.id, pg.parent_shift())).filter(|(_, by)| *by != Vec2::ZERO).collect()
    };
    let (now, then) = (moved(d), moved(before));
    now != then
}

fn parent_text_differs(d: &Document, before: &Document) -> bool {
    let all = || d.parents.iter().flat_map(|sp| sp.items.iter()).flat_map(|it| d.stories_in(it)).collect::<HashSet<StoryId>>();
    let mut texts = None;
    d.stories.any_diff(&before.stories, |id, _, _| texts.get_or_insert_with(all).contains(&id))
}

fn parents_differ(d: &Document, before: &Document) -> bool {
    d.parents.len() != before.parents.len() || d.parents.iter().zip(&before.parents).any(|(a, b)| !Arc::ptr_eq(a, b))
}

/// Brings the overrides of `d` up to date with what changed on their parent items since `before`. For each group of
/// attributes an override follows: one the user has changed on it since stays as it is and is followed no more, else it
/// takes the parent item's values. The overrides of deleted parent items become ordinary items. Returns whether anything
/// changed.
pub(crate) fn sync(d: &mut Document, before: &Document) -> bool {
    let mut pass = Pass::new(d, before);
    // A parent's own overrides first: pages follow the parent that follows its base.
    let mut spreads: Vec<(usize, SpreadRef)> = (0..d.parents.len()).map(|i| (d.parent_chain(i).len(), SpreadRef::Parent(i))).collect();
    spreads.sort_by_key(|(depth, _)| *depth);
    let docs = (0..d.spreads.len()).map(SpreadRef::Doc);
    for r in spreads.into_iter().map(|(_, r)| r).chain(docs).collect::<Vec<_>>() {
        for copy in d.override_copies(r) {
            pass.copy(d, copy);
        }
    }
    for sp in d.spreads.iter_mut().chain(&mut d.parents) {
        if sp.pages.iter().any(|pg| pg.overridden.iter().any(|id| pass.deleted.contains(id))) {
            pass.changed = true;
            for pg in &mut Arc::make_mut(sp).pages {
                pg.overridden.retain(|id| !pass.deleted.contains(id));
            }
        }
    }
    if pass.changed && d.anchored_items_changed_since(before) {
        d.fix_anchored_text_frames();
    }
    pass.changed
}

struct Pass<'a> {
    before: &'a Document,
    /// The parent items now and before, by place.
    now: HashMap<ItemId, (usize, usize)>,
    then: HashMap<ItemId, (usize, usize)>,
    /// The overrides as they were.
    were: HashMap<ItemId, OverrideCopy>,
    deleted: HashSet<ItemId>,
    /// Whether the edit changed the parent items asked about so far.
    edited: HashMap<ItemId, bool>,
    /// The stories of threaded copies that have the parent's new text.
    refilled: HashSet<StoryId>,
    changed: bool,
}

impl<'a> Pass<'a> {
    fn new(d: &Document, before: &'a Document) -> Pass<'a> {
        let mut deleted = HashSet::new();
        if parents_differ(d, before) {
            deleted = before.all_parent_items();
            for id in d.all_parent_items() {
                deleted.remove(&id);
            }
        }
        let were = before.spread_refs().flat_map(|r| before.override_copies(r)).map(|copy| (copy.id, copy)).collect();
        Pass {
            before,
            now: d.parent_item_places(),
            then: before.parent_item_places(),
            were,
            deleted,
            edited: HashMap::new(),
            refilled: HashSet::new(),
            changed: false,
        }
    }

    fn copy(&mut self, d: &mut Document, copy: OverrideCopy) {
        // An override in a group that took another inside is gone.
        if d.item_at(&copy.loc).is_none_or(|it| it.id != copy.id) {
            return;
        }
        if self.deleted.contains(&copy.of) {
            if let Some(it) = d.item_mut_at(&copy.loc) {
                it.detach();
                self.changed = true;
            }
            return;
        }
        let Some(place) = self.now.get(&copy.of).copied() else { return };
        let mut groups = d.item_at(&copy.loc).and_then(|it| it.follows.as_ref()).map(|f| f.groups()).unwrap_or_default();
        if groups.is_empty() {
            return;
        }
        if !self.edited(d, copy.of, place) {
            if !self.shows_elsewhere(d, &copy) {
                return;
            }
            // The parent item is as it was, so nothing but its place asks for the copy.
            groups.retain(|group| *group == FollowGroup::Transform);
        }
        self.take(d, copy, place, &groups);
    }

    /// Whether the page of `copy` shows the parent item farther from its place, or less far, than before: its own parent
    /// offset changed, or that of a parent page in between.
    fn shows_elsewhere(&self, d: &Document, copy: &OverrideCopy) -> bool {
        let then = self.were.get(&copy.id).filter(|was| was.of == copy.of).and_then(|was| self.before.parent_offset_of(was));
        then.is_some_and(|then| d.parent_offset_of(copy).is_some_and(|now| (now - then).hypot() > 1e-9))
    }

    /// Whether parent item `id`, at `place` now, or the text in it is another than before.
    fn edited(&mut self, d: &Document, id: ItemId, place: (usize, usize)) -> bool {
        if let Some(known) = self.edited.get(&id) {
            return *known;
        }
        let changed = match (parent_item(d, place), self.then.get(&id).and_then(|then| parent_item(self.before, *then))) {
            (Some(now), Some(then)) => (!Arc::ptr_eq(now, then) && now != then) || self.text_differs(d, now),
            _ => false,
        };
        self.edited.insert(id, changed);
        changed
    }

    fn text_differs(&self, d: &Document, it: &Item) -> bool {
        d.stories_in(it).iter().any(|id| match (d.stories.get(id), self.before.stories.get(id)) {
            (Some(now), Some(then)) => !Arc::ptr_eq(now, then),
            _ => true,
        })
    }

    /// Brings `copy` up to date in `groups`, those it followed, with the parent item at `place`.
    fn take(&mut self, d: &mut Document, mut copy: OverrideCopy, place: (usize, usize), groups: &[FollowGroup]) {
        let was = self.were.get(&copy.id).filter(|was| was.of == copy.of).cloned();
        let had = d.item_at(&copy.loc).and_then(|it| it.follows.clone());
        for group in groups.iter().copied() {
            // An edit that did the same to both, such as a swatch's new name, leaves the copy as it was to the user.
            let same = d.same_as_parent(&copy, place, group) && (group != FollowGroup::Transform || !changes_page(d, &copy, place));
            let untouched = match &was {
                Some(was) => {
                    // A copy that stands where it stood is untouched although its place is another one now.
                    let stands = group == FollowGroup::Transform && d.stands_where(&copy, self.before, was);
                    self.before.follows(was, group) && (same || stands || d.follows(&copy, group))
                }
                None => d.follows(&copy, group),
            };
            if untouched && (same || self.take_group(d, &mut copy, place, group)) {
                d.go_on_following(&copy, group);
            } else {
                d.stop_following_in(&copy, group);
            }
        }
        self.changed |= d.item_at(&copy.loc).is_some_and(|it| it.follows != had);
    }

    /// Gives `copy` the parent item's values of `group`. False when they can't be copied.
    fn take_group(&mut self, d: &mut Document, copy: &mut OverrideCopy, place: (usize, usize), group: FollowGroup) -> bool {
        let Some(parent) = parent_item(d, place).cloned() else { return false };
        self.changed = true;
        let mut shift = Vec2::ZERO;
        if group == FollowGroup::Transform {
            let Some(page) = copy.page else { return false };
            let Some((to, by)) = d.override_place(copy.loc.spread, page, place) else { return false };
            if to != page {
                hide_on(d, copy, page, to);
                copy.page = Some(to);
            }
            shift = by;
        }
        if group == FollowGroup::Content && !self.take_content(d, copy, &parent) {
            return false;
        }
        if let Some(it) = d.item_mut_at(&copy.loc) {
            it.take_group(&parent, group, shift);
        }
        true
    }

    fn take_content(&mut self, d: &mut Document, copy: &OverrideCopy, parent: &Item) -> bool {
        let story = |it: &Item| it.text_frame().map(|t| t.story);
        match (story(parent), d.item_at(&copy.loc).and_then(story)) {
            (Some(from), Some(to)) => {
                // The copies of a thread share a story.
                let done = self.refilled.contains(&to) || refill_story(d, from, to);
                if done {
                    self.refilled.insert(to);
                }
                done
            }
            _ => copy_inside(d, parent.id, copy.id),
        }
    }
}

fn parent_item(d: &Document, (si, k): (usize, usize)) -> Option<&Arc<Item>> {
    d.parents.get(si)?.items.get(k)
}

/// Whether the parent item at `place` shows on another page of the spread than its override `copy` is for.
fn changes_page(d: &Document, copy: &OverrideCopy, place: (usize, usize)) -> bool {
    copy.page.and_then(|page| d.override_place(copy.loc.spread, page, place)).is_some_and(|(to, _)| Some(to) != copy.page)
}

/// The parent item `copy` overrides shows on page `to` of the spread now, no more on page `from`.
fn hide_on(d: &mut Document, copy: &OverrideCopy, from: usize, to: usize) {
    let Some(sp) = d.spread_mut(copy.loc.spread) else { return };
    if let Some(pg) = sp.pages.get_mut(from) {
        pg.overridden.retain(|id| *id != copy.of);
    }
    if let Some(pg) = sp.pages.get_mut(to) {
        pg.overridden.push(copy.of);
    }
}
