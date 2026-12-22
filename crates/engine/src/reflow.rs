//! Smart Text Reflow ([`designcraft_doc::SmartTextReflow`]): after an edit, pages are added while a
//! story oversets, and the pages the edit emptied go, in the edit's own undo step.

use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use designcraft_compose::{Cache, ComposedStory, FrameText, compose_story};
use designcraft_doc::{Document, ItemId, PageId, StoryId};

use crate::cmd::flow::{self, FlowOptions};
use crate::{Session, UiRequest, cmd};

/// The most pages one reflow adds for a story.
const MAX_PAGES: usize = 500;

/// Why the primary story doesn't reflow where [`missing_side`] holds, for the Pages panel and
/// `document.inspect`.
pub const MISSING_SIDE: &str = "Smart Text Reflow is off: the parent needs a primary text frame on both sides.";

/// Whether Smart Text Reflow is on, but the primary story doesn't reflow, because its parent has a
/// primary text frame on only one of its facing pages.
pub fn missing_side(d: &Document) -> bool {
    d.settings.smart_text_reflow.enabled && d.primary_frame_missing_on_a_side() && d.settings.primary_story.is_some_and(|sid| !reflows(d, sid))
}

/// Whether story `sid` may get and lose pages: the primary story, and with Limit to Primary Text
/// Frames off every story threaded from one page to another.
fn reflows(d: &Document, sid: StoryId) -> bool {
    (d.settings.primary_story == Some(sid) && !d.primary_frame_missing_on_a_side())
        || (!d.settings.smart_text_reflow.limit_to_primary && spans_pages(d, sid))
}

/// Whether story `sid` has frames on two document pages or more.
fn spans_pages(d: &Document, sid: StoryId) -> bool {
    let Some(story) = d.story(sid).filter(|s| s.frames.len() > 1) else { return false };
    let mut pages = story.frames.iter().filter_map(|f| d.page_of_item(*f));
    pages.next().is_some_and(|first| pages.any(|p| p != first))
}

/// Whether both compositions set the same text in the same frames.
fn same_flow(a: &ComposedStory, b: &ComposedStory) -> bool {
    let same = |(a, b): (&FrameText, &FrameText)| a.frame == b.frame && a.range == b.range;
    a.overset_at == b.overset_at && a.frames.len() == b.frames.len() && a.frames.iter().zip(&b.frames).all(same)
}

fn holds_text(cs: &ComposedStory, frame: ItemId) -> bool {
    cs.frame(frame).is_some_and(|ft| !ft.range.is_empty())
}

/// The objects on each document page, in page order; an object belongs to the page its centre is
/// over, as when pages are deleted.
fn items_by_page(d: &Document) -> Vec<(PageId, Vec<ItemId>)> {
    let mut out = Vec::new();
    for sp in &d.spreads {
        let first = out.len();
        out.extend(sp.pages.iter().map(|p| (p.id, Vec::new())));
        for it in sp.items.iter() {
            let at = sp.page_at_x(it.bounds().center().x).map(|pi| first + pi);
            if let Some((_, items)) = at.and_then(|at| out.get_mut(at)) {
                items.push(it.id);
            }
        }
    }
    out
}

/// `d` without the pages that hold nothing but empty frames at the end of story `sid`, composed as
/// `cs`, when the edit from `old`, composed as `was`, left them so: it emptied a frame there or took
/// another object off the page. A page that was empty before the edit stays. Where facing pages
/// keep their sides, a page the later ones lean on goes only with its whole spread. `None`: no page
/// goes.
fn without_emptied_pages(d: &Document, sid: StoryId, cs: &ComposedStory, old: &Document, was: &ComposedStory) -> Option<Document> {
    let frames = &d.story(sid)?.frames;
    let old_frames: HashSet<ItemId> = old.story(sid)?.frames.iter().copied().collect();
    let last = frames.iter().rposition(|f| holds_text(cs, *f)).unwrap_or(0);
    let tail: HashSet<ItemId> = frames.iter().skip(last + 1).copied().collect();
    let pages = items_by_page(d);
    let empty: Vec<&(PageId, Vec<ItemId>)> = pages.iter().filter(|(_, items)| !items.is_empty() && items.iter().all(|i| tail.contains(i))).collect();
    if empty.is_empty() {
        return None;
    }
    let before: HashMap<PageId, Vec<ItemId>> = items_by_page(old).into_iter().collect();
    let emptied: HashSet<PageId> = empty
        .iter()
        .filter(|(page, items)| {
            before.get(page).into_iter().flatten().any(|i| {
                // A frame of another story that is still there was threaded into this one: no text and
                // no object left the page.
                if old_frames.contains(i) { holds_text(was, *i) } else { !items.contains(i) }
            })
        })
        .map(|(page, _)| *page)
        .collect();
    let mut out = d.clone();
    if !(d.settings.facing_pages && d.settings.smart_text_reflow.preserve_facing_spreads) {
        let gone: Vec<usize> = d.pages().filter(|(_, _, p)| emptied.contains(&p.id)).map(|(at, _, _)| at).collect();
        return (!gone.is_empty() && out.delete_pages(&gone).is_ok()).then_some(out);
    }
    let sides = flow::page_sides(d);
    let empty: HashSet<PageId> = empty.iter().map(|(page, _)| *page).collect();
    let mut removed = false;
    for (page, _) in pages.iter().rev().filter(|(page, _)| empty.contains(page)) {
        // Gone already with the page beside it.
        let Some((at, si)) = out.pages().find(|(_, _, p)| p.id == *page).map(|(at, si, _)| (at, si)) else { continue };
        let first = out.first_page_of_spread(si);
        let spread: Vec<PageId> = out.spreads[si].pages.iter().map(|p| p.id).collect();
        let alone = emptied.contains(page).then(|| vec![at]);
        let whole = (spread.iter().all(|p| empty.contains(p)) && spread.iter().any(|p| emptied.contains(p)))
            .then(|| (first..first + spread.len()).collect::<Vec<_>>());
        // The whole spread first: an object taken off one page also frees the empty page beside it.
        for gone in [whole, alone].into_iter().flatten() {
            let mut next = out.clone();
            if next.delete_pages(&gone).is_ok() && flow::keeps_sides(&next, &sides) {
                out = next;
                removed = true;
                break;
            }
        }
    }
    removed.then_some(out)
}

impl Session {
    /// Smart Text Reflow after an edit of the active document, which was `before` until then
    /// (`None`: not known, so nothing counts as emptied by the edit).
    pub(crate) fn smart_reflow(&mut self, before: Option<&Document>) {
        let Some(st) = self.active() else { return };
        if st.interaction.is_some() || !st.doc.settings.smart_text_reflow.enabled {
            return;
        }
        let pages = before.map_or(Ordering::Equal, |old| st.doc.page_count().cmp(&old.page_count()));
        let mut stories: Vec<StoryId> = st.doc.settings.primary_story.into_iter().collect();
        if let Some(old) = before.filter(|_| !st.doc.settings.smart_text_reflow.limit_to_primary) {
            stories.extend(self.edited_threads(old, &st.doc));
        }
        for sid in stories {
            self.reflow_story(sid, before, pages);
        }
    }

    /// The stories other than the primary one that run over several pages and whose text the edit from
    /// `old` to `d` changed, or how much of it each frame holds. A story whose thread the edit
    /// itself changed (threaded, placed, pasted) isn't one of them: its frames are where the user
    /// put them.
    fn edited_threads(&self, old: &Document, d: &Document) -> Vec<StoryId> {
        let mut found: Vec<StoryId> = d
            .stories
            .iter()
            .filter(|(sid, story)| {
                let sid = **sid;
                let Some(was) = old.stories.get(&sid).filter(|was| was.frames == story.frames) else { return false };
                if d.settings.primary_story == Some(sid) || !spans_pages(d, sid) {
                    return false;
                }
                if !Arc::ptr_eq(was, story) {
                    return true;
                }
                Cache::inputs_of(old, sid) != Cache::inputs_of(d, sid) && !same_flow(&self.composed(old, sid), &self.cache.get(d, sid, None))
            })
            .map(|(sid, _)| *sid)
            .collect();
        found.sort_unstable();
        found
    }

    /// Story `sid` as composed in `d`, a document the cache may no longer hold.
    fn composed(&self, d: &Document, sid: StoryId) -> Arc<ComposedStory> {
        self.cache.composed_for(d, sid).unwrap_or_else(|| Arc::new(compose_story(d, sid, &Default::default())))
    }

    /// Add threaded pages while story `sid` oversets, or remove those the edit emptied. After a
    /// command removes one of its frames or a page, do neither until one of the story's layout
    /// inputs changes. A command that adds pages removes none: text that moves into them empties
    /// the later pages. `pages`: how the page count compares with the one before the command.
    fn reflow_story(&mut self, sid: StoryId, before: Option<&Document>, pages: Ordering) {
        let Some(st) = self.active() else { return };
        let Some(story) = st.doc.story(sid) else { return };
        let primary = st.doc.settings.primary_story == Some(sid);
        // Removing a page or a frame is deliberate, even when the remaining text becomes overset:
        // remember this reduced document.
        let removed = before.filter(|old| !primary || old.settings.primary_story == Some(sid)).is_some_and(|old| {
            pages == Ordering::Less
                || old.story(sid).filter(|previous| previous.frames != story.frames).is_some_and(|previous| {
                    let remaining: HashSet<_> = story.frames.iter().copied().collect();
                    previous.frames.iter().any(|frame| !remaining.contains(frame))
                })
        });
        if removed {
            self.hold_reflow(sid, before);
            return;
        }
        // Use the renderer's existing dependency policy, including when its cache is cold.
        // No composition or independent document comparison is needed.
        if !st.reflow_holds.is_empty()
            && let Some(current) = Cache::inputs_of(&st.doc, sid)
            && st.reflow_holds.iter().any(|(held, doc)| *held == sid && Cache::inputs_of(doc, sid).as_ref() == Some(&current))
        {
            return;
        }
        if !reflows(&st.doc, sid) {
            return;
        }
        let settings = st.doc.settings.smart_text_reflow;
        let cs = self.cache.get(&st.doc, sid, None);
        let d = if cs.overset_at.is_some() {
            let mut d = (*st.doc).clone();
            // At its page limit autoflow reports the text left over; the pages it added stay.
            let _ = cmd::place_text_autoflow(&mut d, sid, FlowOptions::reflow(settings, primary, MAX_PAGES), "Smart Text Reflow");
            // The rest fits on no page: no new revision or undo step for it.
            if d.page_count() == st.doc.page_count() && d.story(sid).is_some_and(|s| s.frames == story.frames) {
                return;
            }
            d
        } else {
            let empty_tail = story.frames.len() > 1 && story.frames.last().is_some_and(|f| !holds_text(&cs, *f));
            let may_go = settings.delete_empty_pages && empty_tail && pages != Ordering::Greater;
            let Some(old) = before.filter(|old| may_go && old.story(sid).is_some()) else { return };
            // `None` as well where the last page holds another object, say: keep the document as it
            // is, so the command records no undo step.
            let Some(d) = without_emptied_pages(&st.doc, sid, &cs, old, &self.composed(old, sid)) else { return };
            d
        };
        let Some(st) = self.active_mut() else { return };
        let prev_doc = st.doc.clone();
        st.doc = Arc::new(d);
        // Frames that went with their pages are no longer selected.
        let (now, sel) = (&st.doc, &mut st.selection);
        sel.items.retain(|i| now.item(*i).is_some() || prev_doc.item(*i).is_none());
        st.remap_pasteboards(&prev_doc);
        st.bump_revision();
        let (was, now) = (prev_doc.page_count(), st.doc.page_count());
        self.say_reflow(now.saturating_sub(was), was.saturating_sub(now));
    }

    /// Tell the UI how many pages reflow added and removed: once for a command that reflows
    /// several stories or runs others.
    fn say_reflow(&mut self, added: usize, removed: usize) {
        if let Some(UiRequest::PagesReflowed { added: a, removed: r }) = self.ui_requests.last_mut() {
            *a = a.saturating_add(added);
            *r = r.saturating_add(removed);
        } else if added > 0 || removed > 0 {
            self.ui_requests.push(UiRequest::PagesReflowed { added, removed });
        }
    }
}
