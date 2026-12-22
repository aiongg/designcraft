//! Which pages and which parents the Pages panel has selected.

use craft_behavior::{Selection, SelectionChange, SelectionModel as _};
use designcraft_doc::SpreadId;

use crate::DesignApp;

fn page_id_at(doc: &designcraft_doc::Document, abs: usize) -> Option<designcraft_doc::PageId> {
    doc.page(abs).map(|p| p.id)
}

fn page_index_of(doc: &designcraft_doc::Document, id: designcraft_doc::PageId) -> Option<usize> {
    doc.pages().find(|(_, _, p)| p.id == id).map(|(abs, _, _)| abs)
}

fn page_survives(st: &designcraft_engine::DocState, removal_seq: u64, id: designcraft_doc::PageId) -> bool {
    removal_seq >= st.page_removed_floor && st.page_removed_at.get(&id).is_none_or(|&seq| seq <= removal_seq)
}

/// Drops stale selection entries once the active document, identity epoch, or selected page IDs leave the live document.
pub(crate) fn reconcile_selection(app: &mut DesignApp) {
    let Some(st) = app.session.active() else {
        app.ui.pages_selection = None;
        return;
    };
    app.ui.lists.parents.of((st.uid, st.identity_epoch)).settle(|id| st.doc.parent_index(*id).is_some());
    let Some(sel) = app.ui.pages_selection.as_mut() else {
        return;
    };
    if sel.uid != st.uid || sel.identity_epoch != st.identity_epoch {
        app.ui.pages_selection = None;
        return;
    }
    if sel.pages.is_empty() {
        sel.anchor = None;
        sel.removal_seq = st.page_removal_seq;
        sel.checked_revision = st.revision;
        return;
    }
    if sel.checked_revision == st.revision && sel.removal_seq == st.page_removal_seq {
        return;
    }
    let live: std::collections::HashSet<designcraft_doc::PageId> = st.doc.pages().map(|(_, _, p)| p.id).collect();
    let seq = sel.removal_seq;
    sel.pages.retain(|id| live.contains(id) && page_survives(st, seq, *id));
    if sel.anchor.is_some_and(|id| !live.contains(&id) || !page_survives(st, seq, id)) {
        sel.anchor = None;
    }
    if sel.pages.is_empty() {
        app.ui.pages_selection = None;
    } else {
        sel.removal_seq = st.page_removal_seq;
        sel.checked_revision = st.revision;
    }
}

/// Explicit document-page selection for the active document:
/// - `Some(vec![])` when explicitly cleared (toggling off the last selected page or picking a parent),
/// - `Some(indices)` (sorted, deduplicated) when at least one selected page still exists,
/// - `None` when there is no selection for this document or every selected page was deleted.
pub(crate) fn explicit_selection(app: &DesignApp, doc: &designcraft_doc::Document) -> Option<Vec<usize>> {
    let st = app.session.active()?;
    let sel = app.ui.pages_selection.as_ref().filter(|s| s.uid == st.uid && s.identity_epoch == st.identity_epoch)?;
    if sel.pages.is_empty() {
        return Some(Vec::new());
    }
    let wanted: std::collections::HashSet<designcraft_doc::PageId> =
        sel.pages.iter().copied().filter(|&id| page_survives(st, sel.removal_seq, id)).collect();
    if wanted.is_empty() {
        return None;
    }
    let indices: Vec<usize> = doc.pages().filter_map(|(abs, _, p)| wanted.contains(&p.id).then_some(abs)).collect();
    if indices.is_empty() { None } else { Some(indices) }
}

/// Selected 0-based page indices in the Pages panel; falls back to `[cur]` when no explicit
/// selection is active (unless editing parents).
pub(in crate::panels) fn selected_pages(app: &DesignApp, doc: &designcraft_doc::Document, cur: usize, editing_parents: bool) -> Vec<usize> {
    if let Some(indices) = explicit_selection(app, doc) {
        return indices;
    }
    if !editing_parents && cur < doc.page_count() { vec![cur] } else { Vec::new() }
}

fn live_selection_ids(
    app: &DesignApp,
    doc: &designcraft_doc::Document,
    st: &designcraft_engine::DocState,
    cur: usize,
    editing_parents: bool,
) -> Vec<designcraft_doc::PageId> {
    if let Some(sel) = app.ui.pages_selection.as_ref().filter(|s| s.uid == st.uid && s.identity_epoch == st.identity_epoch) {
        if sel.pages.is_empty() {
            return Vec::new();
        }
        let wanted: std::collections::HashSet<designcraft_doc::PageId> =
            sel.pages.iter().copied().filter(|&id| page_survives(st, sel.removal_seq, id)).collect();
        if !wanted.is_empty() {
            let live: Vec<_> = doc.pages().filter_map(|(_, _, p)| wanted.contains(&p.id).then_some(p.id)).collect();
            if !live.is_empty() {
                return live;
            }
        }
    }
    if !editing_parents { page_id_at(doc, cur).into_iter().collect() } else { Vec::new() }
}

fn resolve_anchor(
    app: &DesignApp,
    doc: &designcraft_doc::Document,
    st: &designcraft_engine::DocState,
    cur: usize,
    editing_parents: bool,
) -> Option<usize> {
    if let Some(sel) = app.ui.pages_selection.as_ref().filter(|s| s.uid == st.uid && s.identity_epoch == st.identity_epoch) {
        if sel.pages.is_empty() {
            return None;
        }
        if let Some(idx) = sel.anchor.filter(|&id| page_survives(st, sel.removal_seq, id)).and_then(|id| page_index_of(doc, id)) {
            return Some(idx);
        }
        let wanted: std::collections::HashSet<designcraft_doc::PageId> =
            sel.pages.iter().copied().filter(|&id| page_survives(st, sel.removal_seq, id)).collect();
        if !wanted.is_empty() && doc.pages().any(|(_, _, p)| wanted.contains(&p.id)) {
            return None;
        }
    }
    (!editing_parents && cur < doc.page_count()).then_some(cur)
}

pub(in crate::panels) fn select_single_page(app: &mut DesignApp, doc: &designcraft_doc::Document, abs: usize) {
    let Some((uid, identity_epoch, removal_seq, checked_revision)) =
        app.session.active().map(|st| (st.uid, st.identity_epoch, st.page_removal_seq, st.revision))
    else {
        return;
    };
    let Some(id) = page_id_at(doc, abs) else { return };
    app.ui.pages_selection =
        Some(crate::state::PagesSelection { uid, identity_epoch, removal_seq, checked_revision, pages: vec![id], anchor: Some(id) });
}

/// Selects the pages `ids`; a range extends from the first.
pub(super) fn select_pages(app: &mut DesignApp, ids: Vec<designcraft_doc::PageId>) {
    let Some((uid, identity_epoch, removal_seq, checked_revision)) =
        app.session.active().map(|st| (st.uid, st.identity_epoch, st.page_removal_seq, st.revision))
    else {
        return;
    };
    let anchor = ids.first().copied();
    app.ui.pages_selection = Some(crate::state::PagesSelection { uid, identity_epoch, removal_seq, checked_revision, pages: ids, anchor });
}

pub(in crate::panels) fn select_page_range(
    app: &mut DesignApp,
    doc: &designcraft_doc::Document,
    cur: usize,
    abs: usize,
    additive: bool,
    editing_parents: bool,
) {
    let Some(clicked_id) = page_id_at(doc, abs) else { return };
    let (uid, identity_epoch, removal_seq, checked_revision, pages, anchor) = {
        let Some(st) = app.session.active() else { return };
        let anchor_abs = resolve_anchor(app, doc, st, cur, editing_parents).unwrap_or(abs);
        let (lo, hi) = (anchor_abs.min(abs), anchor_abs.max(abs));
        let range_ids: Vec<_> = (lo..=hi).filter_map(|i| page_id_at(doc, i)).collect();
        let pages = if additive {
            let mut out = live_selection_ids(app, doc, st, cur, editing_parents);
            let mut seen: std::collections::HashSet<designcraft_doc::PageId> = out.iter().copied().collect();
            for id in range_ids {
                if seen.insert(id) {
                    out.push(id);
                }
            }
            out
        } else {
            range_ids
        };
        let anchor = page_id_at(doc, anchor_abs).or(Some(clicked_id));
        (st.uid, st.identity_epoch, st.page_removal_seq, st.revision, pages, anchor)
    };
    app.ui.pages_selection = Some(crate::state::PagesSelection { uid, identity_epoch, removal_seq, checked_revision, pages, anchor });
}

pub(in crate::panels) fn toggle_page_selection(app: &mut DesignApp, doc: &designcraft_doc::Document, cur: usize, abs: usize, editing_parents: bool) {
    let Some(id) = page_id_at(doc, abs) else { return };
    let (uid, identity_epoch, removal_seq, checked_revision, pages, anchor) = {
        let Some(st) = app.session.active() else { return };
        let mut pages = live_selection_ids(app, doc, st, cur, editing_parents);
        match pages.iter().position(|held| *held == id) {
            Some(pos) => {
                pages.remove(pos);
            }
            None => {
                pages.push(id);
            }
        }
        let anchor = if pages.is_empty() { None } else { Some(id) };
        (st.uid, st.identity_epoch, st.page_removal_seq, st.revision, pages, anchor)
    };
    app.ui.pages_selection = Some(crate::state::PagesSelection { uid, identity_epoch, removal_seq, checked_revision, pages, anchor });
}

pub(in crate::panels) fn select_spread_pages(
    app: &mut DesignApp,
    doc: &designcraft_doc::Document,
    (first, len): (usize, usize),
    (shift, cmd): (bool, bool),
    (cur, editing_parents): (usize, bool),
) {
    if len == 0 {
        return;
    }
    let last = first.saturating_add(len).saturating_sub(1);
    let (uid, identity_epoch, removal_seq, checked_revision, pages, anchor) = {
        let Some(st) = app.session.active() else { return };
        if shift {
            let anchor_abs = resolve_anchor(app, doc, st, cur, editing_parents).unwrap_or(first);
            let (lo, hi) = (anchor_abs.min(first), anchor_abs.max(last));
            let range_ids: Vec<_> = (lo..=hi).filter_map(|i| page_id_at(doc, i)).collect();
            let pages = if cmd {
                let mut out = live_selection_ids(app, doc, st, cur, editing_parents);
                for id in range_ids {
                    if !out.contains(&id) {
                        out.push(id);
                    }
                }
                out
            } else {
                range_ids
            };
            let anchor = page_id_at(doc, anchor_abs);
            (st.uid, st.identity_epoch, st.page_removal_seq, st.revision, pages, anchor)
        } else {
            let spread_ids: Vec<_> = (first..=last).filter_map(|i| page_id_at(doc, i)).collect();
            if cmd {
                let mut out = live_selection_ids(app, doc, st, cur, editing_parents);
                let all_in = !spread_ids.is_empty() && spread_ids.iter().all(|id| out.contains(id));
                if all_in {
                    out.retain(|id| !spread_ids.contains(id));
                } else {
                    for id in &spread_ids {
                        if !out.contains(id) {
                            out.push(*id);
                        }
                    }
                }
                let anchor = if out.is_empty() { None } else { spread_ids.first().copied() };
                (st.uid, st.identity_epoch, st.page_removal_seq, st.revision, out, anchor)
            } else {
                let anchor = spread_ids.first().copied();
                (st.uid, st.identity_epoch, st.page_removal_seq, st.revision, spread_ids, anchor)
            }
        }
    };
    app.ui.pages_selection = Some(crate::state::PagesSelection { uid, identity_epoch, removal_seq, checked_revision, pages, anchor });
}

/// The parent the canvas shows while parents are edited.
fn edited_parent(app: &DesignApp) -> Option<SpreadId> {
    let st = app.session.active().filter(|st| st.editing_parents)?;
    let i = crate::canvas::current_parent(app)?;
    st.doc.parents.get(i).map(|parent| parent.id)
}

/// The selected parents, in pick order with their lead and anchor: the ones picked in the list, else, while parents
/// are edited, the one the canvas shows. The list shows exactly these as selected, and the commands act on them.
pub(in crate::panels) fn parent_selection(app: &DesignApp) -> Selection<SpreadId> {
    let Some(st) = app.session.active() else { return Selection::default() };
    let (key, store) = ((st.uid, st.identity_epoch), &app.ui.lists.parents);
    let items: Vec<SpreadId> = store.keys_of(Some(key)).iter().copied().filter(|id| st.doc.parent_index(*id).is_some()).collect();
    let Some(last) = items.last().copied() else { return edited_parent(app).map_or_else(Selection::default, Selection::single) };
    let picked = store.selection_of(key);
    let end = |end: Option<SpreadId>| end.filter(|id| items.contains(id)).unwrap_or(last);
    let (lead, anchor) = (end(picked.and_then(|picked| picked.lead)), end(picked.and_then(|picked| picked.anchor)));
    Selection::new(items, Some(lead), Some(anchor))
}

/// The ids of [`parent_selection`].
pub(crate) fn selected_parents(app: &DesignApp) -> Vec<SpreadId> {
    parent_selection(app).items
}

/// The parent picked last in the parents list, when it belongs to the active document.
#[cfg(test)]
pub(crate) fn selected_parent(app: &DesignApp) -> Option<SpreadId> {
    let st = app.session.active()?;
    app.ui.lists.parents.selection_of((st.uid, st.identity_epoch))?.lead
}

/// Clear all explicitly selected document pages (recording an empty selection so actions do not fall back to `cur`).
pub(in crate::panels) fn clear_page_selection(app: &mut DesignApp) {
    if let Some((uid, identity_epoch, removal_seq, checked_revision)) =
        app.session.active().map(|st| (st.uid, st.identity_epoch, st.page_removal_seq, st.revision))
    {
        app.ui.pages_selection =
            Some(crate::state::PagesSelection { uid, identity_epoch, removal_seq, checked_revision, pages: Vec::new(), anchor: None });
    }
}

/// Makes `picked` the selected parents of the active document. Picking any clears the page selection.
pub(in crate::panels) fn pick_parents(app: &mut DesignApp, picked: Selection<SpreadId>) {
    let Some(key) = app.session.active().map(|st| (st.uid, st.identity_epoch)) else { return };
    let any = !picked.items.is_empty();
    let store = app.ui.lists.parents.of(key);
    *store.bound() = picked;
    store.settle(|_| true);
    if any {
        clear_page_selection(app);
    }
}

/// Select parent `id` (None: none) of the active document in the parents list, clearing page selection when picking a named parent.
pub(crate) fn select_parent(app: &mut DesignApp, id: Option<SpreadId>) {
    pick_parents(app, id.map_or_else(Selection::default, Selection::single));
}

/// Selects the parents `ids`, as a panel command does; the last is the lead.
pub(crate) fn select_parents(app: &mut DesignApp, ids: Vec<SpreadId>) {
    let (lead, anchor) = (ids.last().copied(), ids.first().copied());
    pick_parents(app, Selection::new(ids, lead, anchor));
}

/// What a click on parent `id` with these modifiers selects, of the parents `rows` in list order: the parent alone,
/// with Shift the range from the anchor, with Cmd the selection with it toggled, with both the range added.
pub(super) fn clicked_parents(was: &Selection<SpreadId>, rows: &[SpreadId], id: SpreadId, (shift, cmd): (bool, bool)) -> Selection<SpreadId> {
    if !shift {
        let mut picked = if cmd { was.clone() } else { Selection::default() };
        picked.apply(if cmd { SelectionChange::Toggle(id) } else { SelectionChange::Set(vec![id]) });
        return picked;
    }
    let anchor = was.anchor.filter(|id| rows.contains(id)).unwrap_or(id);
    let at = |id: SpreadId| rows.iter().position(|row| *row == id);
    let (Some(from), Some(to)) = (at(anchor), at(id)) else { return was.clone() };
    let mut range: Vec<SpreadId> = rows.iter().copied().skip(from.min(to)).take(from.abs_diff(to).saturating_add(1)).collect();
    if from > to {
        range.reverse();
    }
    let mut items = if cmd { was.items.clone() } else { Vec::new() };
    items.retain(|id| !range.contains(id));
    items.extend(range);
    Selection::new(items, Some(id), Some(anchor))
}

/// The canvas turned to a parent (it was opened, stepped to or pressed), which takes over from the
/// ones selected in the list.
pub(crate) fn canvas_took_parent(app: &mut DesignApp) {
    if let Some(key) = app.session.active().map(|st| (st.uid, st.identity_epoch)) {
        app.ui.lists.parents.of(key).clear();
    }
}

/// The parent the commands on a single parent act on: the lead of the selected ones.
pub(crate) fn target_parent(app: &DesignApp, doc: &designcraft_doc::Document) -> Option<SpreadId> {
    parent_selection(app).lead.filter(|id| doc.parent_index(*id).is_some())
}
