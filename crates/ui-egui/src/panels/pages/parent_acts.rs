//! What the Pages panel does to parents: the commands of their menus and of the footer, a click on a parent with Alt,
//! and what is dropped on the Parents section or carried from it to Create new page.

use std::collections::BTreeSet;

use craft_ui_widgets::contract::{DropMark, DropOperation, DropTarget};
use craft_ui_widgets::runtime::drag::{self, DropZone};
use designcraft_doc::{Document, SpreadId, SpreadRef};
use egui::{Pos2, Rect, Ui};
use serde_json::{Value, json};

use super::menu::LabelTarget;
use super::selection::{select_parents, selected_parents};
use super::{PageDrag, open_parent_options};
use crate::DesignApp;

/// What a parent entry of a menu does.
#[derive(Clone)]
pub(super) enum ParentAct {
    New,
    Options(SpreadId),
    Duplicate(Vec<SpreadId>),
    Delete(Vec<SpreadId>),
    /// Move Parent… to another open document.
    Move(Vec<SpreadId>),
    /// Load Parent Pages… from a file.
    Load,
    /// Save As Parent: a parent of each spread that holds one of these pages.
    FromPages(Vec<usize>),
    SelectUnused,
    /// Hide Parent Items and Show Parent Items.
    Items {
        target: LabelTarget,
        show: bool,
    },
}

impl ParentAct {
    pub(super) fn run(self, app: &mut DesignApp, doc: &Document) {
        match self {
            ParentAct::New => crate::menus::activate(app, "layout.parents.new", &Value::Null),
            ParentAct::Options(id) => open_parent_options(app, doc, id),
            ParentAct::Duplicate(ids) => duplicate(app, &ids),
            ParentAct::Delete(ids) => delete(app, &ids),
            ParentAct::Move(ids) => crate::dialogs::framework::parent_forms::open_move(app, &ids),
            ParentAct::Load => crate::menus::activate(app, "layout.parents.load", &Value::Null),
            ParentAct::FromPages(pages) => from_pages(app, &pages),
            ParentAct::SelectUnused => select_unused(app),
            ParentAct::Items { target, show } => show_items(app, doc, &target, show),
        }
    }
}

/// `one` for a count of 1, else `many` with the count for its `{n}`.
pub(super) fn counted(app: &DesignApp, n: usize, one: &str, many: &str) -> String {
    let text = if n == 1 { one } else { many };
    crate::i18n::tr(&app.ui.language, text).replace("{n}", &n.to_string())
}

/// The number `key` of a command's result.
pub(super) fn number(result: &Value, key: &str) -> usize {
    result.get(key).and_then(Value::as_u64).and_then(|n| usize::try_from(n).ok()).unwrap_or(0)
}

/// The parents a command's result lists under `parents`.
pub(super) fn made(result: &Value) -> Vec<SpreadId> {
    let listed = result.get("parents").and_then(Value::as_array);
    listed.into_iter().flatten().filter_map(|made| made.get("id").and_then(Value::as_u64)).map(SpreadId).collect()
}

fn numbers(ids: &[SpreadId]) -> Vec<u64> {
    ids.iter().map(|id| id.0).collect()
}

/// `A-Parent`, or `[None]`.
fn label(doc: &Document, id: Option<SpreadId>) -> String {
    let info = id.and_then(|id| doc.parent_index(id)).and_then(|i| doc.parents.get(i)).and_then(|sp| sp.parent.as_ref());
    info.map_or_else(|| "[None]".to_owned(), designcraft_doc::ParentInfo::label)
}

/// Copies the parents `ids`, in one undo step, and selects the copies.
pub(super) fn duplicate(app: &mut DesignApp, ids: &[SpreadId]) {
    let params = match ids {
        [] => return,
        [id] => json!({"parent": id.0}),
        _ => json!({"parents": numbers(ids)}),
    };
    if let Ok(result) = app.run("layout.parents.duplicate", params) {
        let copies = made(&result);
        let text = counted(app, copies.len(), "Copied 1 parent.", "Copied {n} parents.");
        select_parents(app, copies);
        app.status_announced(text);
    }
}

/// Deletes the parents `ids` in one undo step.
pub(super) fn delete(app: &mut DesignApp, ids: &[SpreadId]) {
    let params = match ids {
        [] => return,
        [id] => json!({"id": id.0}),
        _ => json!({"ids": numbers(ids)}),
    };
    let Ok(result) = app.run("layout.parents.delete", params) else { return };
    app.views.clear();
    let mut text = counted(app, number(&result, "deleted"), "Deleted 1 parent.", "Deleted {n} parents.");
    let bare = number(&result, "unapplied");
    if bare > 0 {
        text.push(' ');
        text.push_str(&counted(app, bare, "1 page now has no parent.", "{n} pages now have no parent."));
    }
    app.status_announced(text);
}

/// Delete in the parents list or on a parent's tile: deletes the parents that show as selected, not the one with the focus.
pub(super) fn delete_key(app: &mut DesignApp) {
    let ids = selected_parents(app);
    if ids.is_empty() {
        say(app, SELECT_A_PARENT);
    }
    delete(app, &ids);
}

const SELECT_A_PARENT: &str = "Select a parent in the Pages panel.";

/// Makes a parent of each spread that holds one of `pages`, and selects them.
pub(super) fn from_pages(app: &mut DesignApp, pages: &[usize]) {
    let Ok(result) = app.run("layout.parents.fromSpread", json!({"pages": pages})) else { return };
    let parents = made(&result);
    let mut text = counted(app, parents.len(), "Made 1 parent.", "Made {n} parents.");
    if result.get("mixed").and_then(Value::as_bool) == Some(true) {
        text.push(' ');
        text.push_str(crate::i18n::tr(&app.ui.language, "Pages use different parents; based on the first page's parent."));
    }
    select_parents(app, parents);
    app.status_announced(text);
}

/// Selects the parents nothing uses; with none, the selection stays.
pub(super) fn select_unused(app: &mut DesignApp) {
    let Ok(result) = app.run("layout.parents.selectUnused", json!({})) else { return };
    let ids: Vec<SpreadId> = result.get("ids").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_u64).map(SpreadId).collect();
    let text = if ids.is_empty() {
        crate::i18n::tr(&app.ui.language, "No unused parents.").to_owned()
    } else {
        counted(app, ids.len(), "1 unused parent selected.", "{n} unused parents selected.")
    };
    if !ids.is_empty() {
        select_parents(app, ids);
    }
    app.status_announced(text);
}

fn show_items(app: &mut DesignApp, doc: &Document, target: &LabelTarget, show: bool) {
    let mut params = target.params();
    params["show"] = json!(show);
    let Ok(result) = app.run("layout.pages.parentItems", params) else { return };
    let changed = number(&result, "changed");
    if changed == 0 {
        return;
    }
    let text = match (target, show) {
        (LabelTarget::Parents(ids), show) if ids.len() == 1 => {
            let text = if show { "Parent items shown on {parent}." } else { "Parent items hidden on {parent}." };
            crate::i18n::tr(&app.ui.language, text).replace("{parent}", &label(doc, ids.first().copied()))
        }
        (LabelTarget::Parents(_), true) => counted(app, changed, "Parent items shown on 1 parent.", "Parent items shown on {n} parents."),
        (LabelTarget::Parents(_), false) => counted(app, changed, "Parent items hidden on 1 parent.", "Parent items hidden on {n} parents."),
        (_, true) => counted(app, changed, "Parent items shown on 1 spread.", "Parent items shown on {n} spreads."),
        (_, false) => counted(app, changed, "Parent items hidden on 1 spread.", "Parent items hidden on {n} spreads."),
    };
    app.status_announced(text);
}

/// What Color Label and Hide Parent Items act on outside the menu of one page or parent: the pages picked in the panel,
/// else the selected parents, else page `current`.
pub(super) fn panel_target(app: &DesignApp, doc: &Document, current: usize) -> LabelTarget {
    if let Some(pages) = super::explicit_selection(app, doc).filter(|pages| !pages.is_empty()) {
        return LabelTarget::Pages(pages);
    }
    let parents = selected_parents(app);
    if parents.is_empty() { LabelTarget::Pages(vec![current]) } else { LabelTarget::Parents(parents) }
}

/// The pages Save As Parent acts on outside the menu of one page: the ones picked in the panel, else the current page. Or why
/// there are none: while parents are edited, no page is the current one.
pub(super) fn pages_to_save(app: &DesignApp, doc: &Document) -> Result<Vec<usize>, &'static str> {
    if let Some(pages) = super::explicit_selection(app, doc).filter(|pages| !pages.is_empty()) {
        return Ok(pages);
    }
    if app.session.active().is_some_and(|st| st.editing_parents) {
        return Err("Select the pages to save as a parent.");
    }
    Ok(vec![crate::canvas::current_page(app).unwrap_or(0)])
}

/// Why the parents `ids` can't be moved to another document, if so. Every entry point of Move Parent asks this.
pub(super) fn move_refusal(app: &DesignApp, ids: &[SpreadId]) -> Option<&'static str> {
    if app.session.documents().len() < 2 {
        return Some("Open another document to move parents to it.");
    }
    ids.is_empty().then_some(SELECT_A_PARENT)
}

/// Why Hide Parent Items has nothing to act on, if so (no page with a parent, no parent with a base), and whether it
/// hides: some of the spreads that have parent items show them. Every entry point asks this.
pub(super) fn items_state(doc: &Document, target: &LabelTarget) -> (Option<&'static str>, bool) {
    let (spreads, reason): (Vec<SpreadRef>, _) = match target {
        LabelTarget::Pages(pages) => {
            let spreads: BTreeSet<usize> = pages.iter().filter_map(|abs| doc.page_loc(*abs)).map(|(si, _)| si).collect();
            (spreads.into_iter().map(SpreadRef::Doc).collect(), "None of these pages has a parent.")
        }
        LabelTarget::Parents(ids) => {
            let parents = ids.iter().filter_map(|id| doc.parent_index(*id)).map(SpreadRef::Parent).collect();
            (parents, if ids.len() > 1 { "None of these parents is based on another one." } else { "This parent is not based on another one." })
        }
    };
    let shown = |r: &SpreadRef| doc.spread(*r).is_some_and(|sp| sp.pages.iter().any(|page| page.show_parent_items));
    let with_items: Vec<SpreadRef> = spreads.iter().copied().filter(|r| doc.takes_parent_items(*r)).collect();
    if with_items.is_empty() {
        return (Some(reason), spreads.iter().any(shown));
    }
    (None, with_items.iter().any(shown))
}

/// A click on `pressed` with Alt (None: [None]): it applies to the selected `pages`, or, with none selected, the one
/// selected parent is based on it.
pub(super) fn alt_click(app: &mut DesignApp, doc: &Document, pages: &[usize], pressed: Option<SpreadId>) {
    let tr = |app: &DesignApp, text: &str| crate::i18n::tr(&app.ui.language, text).to_owned();
    let text = if !pages.is_empty() {
        let params = json!({"pages": pages, "parent": pressed.map(|id| id.0)});
        let Ok(result) = app.run("layout.pages.applyParent", params) else { return };
        let applied = number(&result, "applied");
        match pressed {
            Some(_) => {
                counted(app, applied, "Applied {parent} to 1 page.", "Applied {parent} to {n} pages.").replace("{parent}", &label(doc, pressed))
            }
            None => counted(app, applied, "Removed the parent from 1 page.", "Removed the parent from {n} pages."),
        }
    } else if let [based] = selected_parents(app)[..] {
        let params = json!({"parent": based.0, "basedOn": pressed.map(|id| id.0)});
        if let Err(refusal) = app.run("layout.parents.options", params) {
            app.status_announced(refusal);
            return;
        }
        let text = if pressed.is_some() { "Based {parent} on {base}." } else { "{parent} is based on no parent." };
        tr(app, text).replace("{parent}", &label(doc, Some(based))).replace("{base}", &label(doc, pressed))
    } else {
        tr(app, "Select pages to apply it to, or a parent to base.")
    };
    app.status_announced(text);
}

/// Whether `pages` are all the pages of one or more spreads.
fn whole_spreads(doc: &Document, pages: &[usize]) -> bool {
    let dragged: BTreeSet<usize> = pages.iter().copied().collect();
    let whole = |abs: &usize| {
        doc.page_loc(*abs).is_some_and(|(si, pi)| {
            let first = abs.saturating_sub(pi);
            let len = doc.spreads.get(si).map_or(0, |sp| sp.pages.len());
            (first..first.saturating_add(len)).all(|page| dragged.contains(&page))
        })
    };
    !dragged.is_empty() && dragged.iter().all(whole)
}

/// The Parents section, which takes whole spreads.
struct ParentsSection<'a> {
    doc: &'a Document,
    rect: Rect,
}

impl DropTarget<PageDrag> for ParentsSection<'_> {
    type Drop = Vec<usize>;

    fn accept(&self, payload: &PageDrag, _: Pos2, _: DropOperation) -> Option<Self::Drop> {
        match payload {
            PageDrag::Pages(pages) if whole_spreads(self.doc, pages) => Some(pages.clone()),
            _ => None,
        }
    }

    fn mark(&self, _: &Self::Drop) -> DropMark {
        DropMark::Into(self.rect)
    }
}

/// After the parents, shown in `rect`: takes spreads dropped there, and says why part of one was not taken.
pub(super) fn take_spreads(app: &mut DesignApp, ui: &Ui, doc: &Document, rect: Rect) -> Option<Vec<usize>> {
    let released = drag::ended_with::<PageDrag>(ui.ctx(), ui.layer_id());
    if let Some(end) = released
        && end.op.is_none()
        && rect.contains(end.at)
        && let PageDrag::Pages(pages) = &end.payload
        && !whole_spreads(doc, pages)
    {
        let text = crate::i18n::tr(&app.ui.language, "Drag whole spreads to make parents.").to_owned();
        app.status_announced(text);
    }
    let zone = DropZone::new(ui.layer_id(), rect);
    drag::zone_target::<PageDrag, _>(ui, ui.scope_id().with("pages_parents_drop"), zone, &ParentsSection { doc, rect })
}

/// Says why a command picked in a menu does nothing. True: the command was taken.
pub(super) fn say(app: &mut DesignApp, reason: &str) -> bool {
    let text = crate::i18n::tr(&app.ui.language, reason).to_owned();
    app.status_announced(text);
    true
}

/// A parent command picked in Layout › Pages, Quick Apply or by its shortcut, without parameters: it acts on what the
/// Pages panel has selected. False when `id` is no such command.
pub(crate) fn activate(app: &mut DesignApp, id: &str) -> bool {
    let Some(doc) = app.session.active().map(|st| st.doc.clone()) else { return false };
    let act = match id {
        "layout.parents.moveToDocument" => {
            let ids = selected_parents(app);
            if let Some(reason) = move_refusal(app, &ids) {
                return say(app, reason);
            }
            ParentAct::Move(ids)
        }
        "layout.parents.duplicate" => ParentAct::Duplicate(selected_parents(app)),
        "layout.parents.delete" => ParentAct::Delete(selected_parents(app)),
        "layout.parents.fromSpread" => match pages_to_save(app, &doc) {
            Ok(pages) => ParentAct::FromPages(pages),
            Err(reason) => return say(app, reason),
        },
        "layout.parents.selectUnused" => ParentAct::SelectUnused,
        "layout.pages.parentItems" => {
            let target = panel_target(app, &doc, crate::canvas::current_page(app).unwrap_or(0));
            let (refused, shows) = items_state(&doc, &target);
            if let Some(reason) = refused {
                return say(app, reason);
            }
            ParentAct::Items { target, show: !shows }
        }
        _ => return super::override_acts::activate(app, &doc, id),
    };
    if let ParentAct::Duplicate(ids) | ParentAct::Delete(ids) = &act
        && ids.is_empty()
    {
        return say(app, SELECT_A_PARENT);
    }
    act.run(app, &doc);
    true
}
