//! The primary text frame of parent pages (`designcraft_doc`'s `primary` module) on the document
//! pages that use them: the frames the primary story runs through there override it.

use std::collections::{BTreeMap, HashSet};
use std::sync::Arc;

use designcraft_doc::{Document, Item, ItemId, SpreadId, SpreadRef, Story, StoryId};
use designcraft_geom::Vec2;
use serde_json::{Value, json};

use super::bad;
use super::overrides::override_on_page;
use crate::{Result, Session};

/// The command that applies a parent to pages.
pub(super) const APPLY_PARENT: &str = "layout.pages.applyParent";

/// Carry the thread `before` is in on to document page `page` through its parent's primary text
/// frame: an override of that frame, threaded after `before`. `None`, with nothing changed, when
/// `before` overrides no primary text frame, or the page shows none of its parent's.
pub(super) fn continue_on_page(d: &mut Document, page: usize, before: ItemId) -> Result<Option<ItemId>> {
    let primary = d.primary_parent_frames();
    if !d.item(before).and_then(|it| it.overrides).is_some_and(|o| primary.contains_key(&o)) {
        return Ok(None);
    }
    let Some(parent) = d.primary_frame_for_page(page).filter(|(id, _)| d.page(page).is_some_and(|p| !p.overridden.contains(id))) else {
        return Ok(None);
    };
    let Some(frame) = fill_on_page(d, page, parent)? else { return Ok(None) };
    d.thread(before, frame)?;
    Ok(Some(frame))
}

/// Override the parent page's text frame `parent` (with the x offset from its spread to the
/// page's) on document page `page`, empty and ready for a story: the page shows the text put
/// there, not the text the parent's frame holds.
pub(super) fn fill_on_page(d: &mut Document, page: usize, parent: (ItemId, f64)) -> Result<Option<ItemId>> {
    let parent = (parent.0, Vec2::new(parent.1, 0.0));
    let primary = d.item(parent.0).is_some_and(Item::is_primary_text_frame);
    let frame = if primary { override_primary_frame(d, page, parent)? } else { override_on_page(d, page, &[parent])?.first().copied() };
    if let Some(frame) = frame
        && let Some(copied) = d.item(frame).and_then(|it| it.text_frame()).and_then(|t| d.story(t.story))
        && !copied.text.is_empty()
    {
        let mut empty = Story::new(copied.id);
        empty.direction = copied.direction;
        empty.vertical = copied.vertical;
        empty.optical_margin = copied.optical_margin;
        empty.frame_grid = copied.frame_grid;
        empty.frames.push(frame);
        d.stories.insert(empty.id, Arc::new(empty));
    }
    Ok(frame)
}

/// The parent's text frames a thread goes on in on document page `page` after its frame
/// `before`, which overrides one: the frames threaded with that one on the parent that show on the
/// page, in thread order (on the page of `before` only those after it), else a frame that stands
/// at the same height in the same size, as on the facing page. `None` when `before` overrides no
/// text frame of a parent page.
pub(super) fn parent_frames_on_page(d: &Document, page: usize, before: ItemId) -> Option<Vec<(ItemId, f64)>> {
    let from = d.item(before)?.overrides?;
    if !matches!(d.find(from)?.spread, SpreadRef::Parent(_)) {
        return None;
    }
    let from = d.item(from)?;
    let thread = d.story(from.text_frame()?.story)?.frames.as_slice();
    let (si, pi) = d.page_loc(page)?;
    let shown = designcraft_tools::thread::parent_text_frames(d, SpreadRef::Doc(si), pi);
    let same_page = d.page_of_item(before) == Some(page);
    let after = if same_page { thread.iter().position(|f| *f == from.id).map_or(thread.len(), |i| i + 1) } else { 0 };
    let threaded: Vec<_> =
        thread.iter().skip(after).filter_map(|f| shown.iter().find(|s| s.item.id == *f)).map(|s| (s.item.id, s.dx)).collect();
    if same_page || !threaded.is_empty() {
        return Some(threaded);
    }
    let r = from.bounds();
    let alike = |s: &&designcraft_doc::build::ShownParentItem| {
        let b = s.item.bounds();
        [b.y0 - r.y0, b.width() - r.width(), b.height() - r.height()].iter().all(|v| v.abs() < 0.5)
    };
    Some(shown.iter().find(alike).map(|s| (s.item.id, s.dx)).into_iter().collect())
}

/// Override the primary text frame `parent` (with its offset, as `override_on_page` takes it) on
/// page `page`. The page has one: those of the parents further back stay hidden there too.
fn override_primary_frame(d: &mut Document, page: usize, parent: (ItemId, Vec2)) -> Result<Option<ItemId>> {
    let Some((si, pi)) = d.page_loc(page) else { return Ok(None) };
    // Listed once, also when the page left the item out before.
    Arc::make_mut(&mut d.spreads[si]).pages[pi].overridden.retain(|i| *i != parent.0);
    let copy = override_on_page(d, page, &[parent])?.first().copied();
    let others: Vec<ItemId> =
        d.shown_parent_items(SpreadRef::Doc(si), pi).iter().filter(|s| s.item.is_primary_text_frame()).map(|s| s.item.id).collect();
    if !others.is_empty() {
        Arc::make_mut(&mut d.spreads[si]).pages[pi].overridden.extend(others);
    }
    Ok(copy)
}

/// Apply `parent` (`None`: [None]) to `pages`. The primary story moves along: on a page where its
/// frame overrides a primary text frame, that frame becomes an override of the new parent's, with
/// its geometry, look and text frame options. It keeps its id, its place in the thread and its
/// place in the stacking order. Where the new parent has no primary text frame for the page, the
/// frame stays as it is, no longer linked to a parent. Returns those pages, in page order.
pub(super) fn apply_parent(d: &mut Document, pages: &[usize], parent: Option<SpreadId>) -> Result<Vec<usize>> {
    d.apply_parent(pages, parent)?;
    let Some(sid) = d.settings.primary_story else { return Ok(Vec::new()) };
    let primary = d.primary_parent_frames();
    let pages: HashSet<usize> = pages.iter().copied().collect();
    // The story's frames on those pages that override a primary text frame, in thread order.
    let mut linked: BTreeMap<usize, Vec<(ItemId, ItemId)>> = BTreeMap::new();
    for &frame in d.story(sid).map_or(&[][..], |s| s.frames.as_slice()) {
        let Some(from) = d.item(frame).and_then(|it| it.overrides).filter(|o| primary.contains_key(o)) else { continue };
        if let Some(page) = d.page_of_item(frame).filter(|p| pages.contains(p)) {
            linked.entry(page).or_default().push((frame, from));
        }
    }
    let mut unflowed = Vec::new();
    for (page, frames) in linked {
        let target = d.primary_frame_for_page(page);
        // The same parent again, or one that shows the same frame of the parent both are based on.
        if target.is_some_and(|(to, _)| frames.iter().any(|(_, from)| *from == to)) {
            continue;
        }
        // One frame takes the new parent's place, the first that stands on the page itself: a
        // grouped one keeps the shape its group gives it.
        let flowing = target.zip(frames.iter().copied().find(|(f, _)| d.find(*f).is_some_and(|l| l.path.len() == 1)));
        for (frame, _) in frames {
            if flowing.is_none_or(|(_, (f, _))| f != frame)
                && let Some(it) = d.item_mut(frame)
            {
                it.overrides = None;
            }
        }
        match flowing {
            Some(((to, dx), (frame, from))) => replace_frame(d, page, (frame, sid), from, (to, Vec2::new(dx, 0.0)))?,
            None => unflowed.push(page),
        }
    }
    Ok(unflowed)
}

/// Make `frame`, a frame of story `sid` on page `page` that overrides `from`, an override of the
/// parent item `to` shows there.
fn replace_frame(d: &mut Document, page: usize, (frame, sid): (ItemId, StoryId), from: ItemId, to: (ItemId, Vec2)) -> Result<()> {
    if let Some((si, pi)) = d.page_loc(page) {
        Arc::make_mut(&mut d.spreads[si]).pages[pi].overridden.retain(|i| *i != from);
    }
    let Some(copy) = override_primary_frame(d, page, to)? else { return Ok(()) };
    // Its copy of the parent frame's story goes with it.
    let mut new = Arc::unwrap_or_clone(d.remove_item(copy)?);
    new.id = frame;
    if let Some(t) = new.text_frame_mut() {
        t.story = sid;
    }
    if let Some(it) = d.item_mut(frame) {
        *it = new;
    }
    Ok(())
}

/// `object.primaryTextFrame` for frames on a parent page: mark the text frames among `ids` as the
/// primary text frame of their page, or take the mark off (`on`; default: the other way round for
/// the first). A page has one, so marking a frame unmarks the page's other ones. `None` when the
/// first text frame isn't on a parent page.
pub(super) fn mark_on_parent(s: &mut Session, ids: &[ItemId], on: Option<bool>) -> Option<Result<Value>> {
    const ID: &str = "object.primaryTextFrame";
    let d = &s.active()?.doc;
    let first = ids.iter().copied().find(|id| d.item(*id).is_some_and(|it| it.text_frame().is_some()))?;
    if !matches!(d.find(first)?.spread, SpreadRef::Parent(_)) {
        return None;
    }
    let on = on.unwrap_or(!d.item(first)?.is_primary_text_frame());
    Some(s.edit(|d, _| {
        for &id in ids {
            let Some(loc) = d.find(id).filter(|l| matches!(l.spread, SpreadRef::Parent(_))) else { continue };
            let Some(it) = d.item(id) else { continue };
            let Some(t) = it.text_frame() else { continue };
            if on && (loc.path.len() > 1 || t.options.path.is_some()) {
                return Err(bad(ID, "text on a path and a frame in a group can't be a parent page's primary text frame"));
            }
            let x = it.bounds().center().x;
            let Some(sp) = d.spread(loc.spread) else { continue };
            let page = sp.page_at_x(x);
            let others: Vec<ItemId> =
                sp.items.iter().filter(|o| on && o.is_primary_text_frame() && sp.page_at_x(o.bounds().center().x) == page).map(|o| o.id).collect();
            for (i, mark) in others.into_iter().map(|o| (o, false)).chain([(id, on)]) {
                if let Some(t) = d.item_mut(i).and_then(|it| it.text_frame_mut()) {
                    t.options.primary = mark;
                }
            }
        }
        Ok(json!({"primary": on}))
    }))
}

/// Whether the primary story runs through the same frames in `old` and `new`, each with the same
/// outline, place and text frame options.
pub(crate) fn same_primary_frames(old: &Document, new: &Document) -> bool {
    let frames = |d: &Document| Some(d.story(d.settings.primary_story?)?.frames.clone());
    let same = |f: &ItemId| match (old.item(*f), new.item(*f)) {
        (Some(a), Some(b)) => a.path == b.path && a.xf == b.xf && a.text_frame().map(|t| &t.options) == b.text_frame().map(|t| &t.options),
        (a, b) => a.is_none() && b.is_none(),
    };
    let now = frames(new);
    old.settings.primary_story == new.settings.primary_story && frames(old) == now && now.iter().flatten().all(same)
}

/// Whether command `id` leaves the pages of the primary story alone although it was run: applying a
/// parent reflows only when that changed the frames the story runs through.
pub(crate) fn keeps_pages(id: &str, old: Option<&Document>, new: &Document) -> bool {
    id == APPLY_PARENT && old.is_some_and(|old| same_primary_frames(old, new))
}
