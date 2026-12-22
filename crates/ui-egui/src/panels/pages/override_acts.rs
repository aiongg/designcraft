//! What the panel and the canvas do to local overrides: the override group of the Parent Pages submenu, the same
//! commands without parameters from Layout › Pages, Quick Apply and their shortcuts, and the canvas's context menus.

use designcraft_doc::{Document, ItemId, SpreadRef};
use serde_json::{Value, json};

use super::menu::{Act, Checked, MenuEntry};
use super::parent_acts::{counted, number, say};
use crate::DesignApp;

const ALLOW: &str = "layout.parents.allowItemOverrides";
const OVERRIDE: &str = "layout.overrideParentItems";
const REMOVE: &str = "layout.removeOverrides";
const DETACH: &str = "layout.detachAll";

/// What an entry of the group does.
#[derive(Clone)]
pub(super) enum OverrideAct {
    /// Allow Parent Item Overrides on Selection.
    Allow { ids: Vec<ItemId>, allow: bool },
    /// Override All, Remove All Local Overrides or Detach All on the spreads of `pages`.
    Spreads { id: &'static str, pages: Vec<usize> },
}

impl OverrideAct {
    pub(super) fn run(self, app: &mut DesignApp) {
        match self {
            OverrideAct::Allow { ids, allow } => {
                let _ = app.run(ALLOW, json!({"ids": numbers(&ids), "allow": allow}));
            }
            OverrideAct::Spreads { id, pages } => {
                let _ = run(app, id, json!({"pages": pages}));
            }
        }
    }
}

fn numbers(ids: &[ItemId]) -> Vec<u64> {
    ids.iter().map(|id| id.0).collect()
}

/// Runs override command `id` and says what it did.
fn run(app: &mut DesignApp, id: &str, params: Value) -> Result<Value, String> {
    let result = app.run(id, params)?;
    let text = match id {
        REMOVE => counted(app, number(&result, "removed"), "Removed 1 override.", "Removed {n} overrides."),
        DETACH => counted(app, number(&result, "detached"), "Detached 1 object from its parent.", "Detached {n} objects from their parents."),
        _ => overrode(app, &result),
    };
    app.status_announced(text);
    Ok(result)
}

fn overrode(app: &DesignApp, result: &Value) -> String {
    let (made, skipped) = (result.get("ids").and_then(Value::as_array).map_or(0, Vec::len), number(result, "skipped"));
    let mut text = Vec::new();
    if made > 0 || skipped == 0 {
        text.push(counted(app, made, "Overrode 1 parent item.", "Overrode {n} parent items."));
    }
    if skipped > 0 {
        text.push(counted(app, skipped, "1 parent item doesn't allow overrides.", "{n} parent items don't allow overrides."));
    }
    text.join(" ")
}

const SELECT_ITEMS: &str = "Select parent items to change this.";
const NO_OVERRIDES: &str = "No overrides on this spread.";

/// The selected parent items while parents are edited, and whether pages may override all of them. `None` when nothing
/// or something else is selected.
fn selected_parent_items(app: &DesignApp, doc: &Document) -> Option<(Vec<ItemId>, bool)> {
    let st = app.session.active().filter(|st| st.editing_parents && !st.selection.items.is_empty())?;
    let ids = st.selection.items.clone();
    let of = |id: &ItemId| doc.parents.iter().flat_map(|sp| sp.items.iter()).find(|it| it.id == *id).map(|it| it.allow_override);
    let allowed: Vec<bool> = ids.iter().map(of).collect::<Option<_>>()?;
    Some((ids, allowed.iter().all(|on| *on)))
}

/// Why command `id` has nothing to act on, on the spreads of `pages`.
fn refusal(doc: &Document, id: &str, pages: &[usize]) -> Option<&'static str> {
    let has = |si: usize| match id {
        // A deleted override still keeps its parent item away.
        REMOVE => doc.spreads.get(si).is_some_and(|sp| sp.pages.iter().any(|pg| !pg.overridden.is_empty())) || has_copies(doc, si),
        DETACH => has_copies(doc, si),
        _ => true,
    };
    let any = pages.iter().filter_map(|abs| doc.page_loc(*abs)).any(|(si, _)| has(si));
    (!any).then_some(NO_OVERRIDES)
}

fn has_copies(doc: &Document, si: usize) -> bool {
    !doc.override_copies(SpreadRef::Doc(si)).is_empty()
}

/// The group's entries, for the spreads of `pages`.
pub(super) fn entries(app: &DesignApp, doc: &Document, pages: &[usize]) -> Vec<MenuEntry> {
    let tr = |label: &str| crate::i18n::tr(&app.ui.language, label).to_owned();
    let selected = selected_parent_items(app, doc);
    let enabled = selected.is_some();
    let (ids, allowed) = selected.unwrap_or_default();
    let allow = MenuEntry::Item {
        label: tr("Allow Parent Item Overrides on Selection"),
        enabled,
        check: Some(Checked::from(allowed)),
        hint: (!enabled).then(|| tr(SELECT_ITEMS)),
        act: Act::Override(OverrideAct::Allow { ids, allow: !allowed }),
    };
    let on_spreads = |(id, label): (&'static str, &str)| {
        let refused = refusal(doc, id, pages);
        MenuEntry::Item {
            label: tr(label),
            enabled: refused.is_none(),
            check: None,
            hint: refused.map(tr),
            act: Act::Override(OverrideAct::Spreads { id, pages: pages.to_vec() }),
        }
    };
    let all = [
        (OVERRIDE, "Override All Parent Page Items"),
        (REMOVE, "Remove All Local Overrides"),
        (DETACH, "Detach All Objects from Parent"),
    ];
    std::iter::once(allow).chain(all.into_iter().map(on_spreads)).collect()
}

/// Runs command `id`, picked without parameters, on what is selected: parent items, or the pages picked in the panel, else
/// the current page. False when it is none of the group's.
pub(super) fn activate(app: &mut DesignApp, doc: &Document, id: &str) -> bool {
    let act = match id {
        ALLOW => match selected_parent_items(app, doc) {
            Some((ids, allowed)) => OverrideAct::Allow { ids, allow: !allowed },
            None => return say(app, SELECT_ITEMS),
        },
        OVERRIDE | REMOVE | DETACH => {
            let picked = super::explicit_selection(app, doc).filter(|pages| !pages.is_empty());
            let editing = app.session.active().is_some_and(|st| st.editing_parents);
            let current = || (!editing).then(|| vec![crate::canvas::current_page(app).unwrap_or(0)]);
            let Some(pages) = picked.or_else(current) else { return say(app, "Select a page in the Pages panel.") };
            if let Some(reason) = refusal(doc, id, &pages) {
                return say(app, reason);
            }
            let id = [OVERRIDE, REMOVE, DETACH].into_iter().find(|known| *known == id).unwrap_or(OVERRIDE);
            OverrideAct::Spreads { id, pages }
        }
        _ => return false,
    };
    act.run(app);
    true
}

/// The selected objects that override a parent item on a page.
pub(crate) fn selected_overrides(app: &DesignApp) -> Vec<ItemId> {
    let Some(st) = app.session.active() else { return Vec::new() };
    let is = |id: &&ItemId| {
        st.doc.item(**id).is_some_and(|it| it.overrides.is_some()) && st.doc.find(**id).is_some_and(|loc| matches!(loc.spread, SpreadRef::Doc(_)))
    };
    st.selection.items.iter().filter(is).copied().collect()
}

/// Override Parent Item: the parent item the context menu was opened on, or item `id` on page `page` (from 0).
pub(crate) fn override_one(app: &mut DesignApp, p: &Value) -> Result<Value, String> {
    let given = |key: &str| p.get(key).and_then(Value::as_u64);
    let named = given("page").and_then(|page| usize::try_from(page).ok()).zip(given("id").map(ItemId));
    let Some((page, id)) = named.or(app.parent_item_context) else {
        return Err("app.overrideParentItem: give the page and the parent item's id".into());
    };
    let refuses = |st: &designcraft_engine::DocState| st.doc.item(id).is_some_and(|it| !it.allow_override);
    if app.session.active().is_some_and(refuses) {
        say(app, "This parent item doesn't allow overrides.");
        return Ok(json!({"ids": []}));
    }
    run(app, OVERRIDE, json!({"page": page, "ids": [id.0]}))
}

/// Remove Selected Override from Parent, or with `detach` Detach Selection from Parent.
pub(crate) fn on_selected(app: &mut DesignApp, detach: bool) -> Result<Value, String> {
    let ids = selected_overrides(app);
    if ids.is_empty() {
        say(app, "Select an object that overrides a parent item.");
        return Ok(if detach { json!({"detached": 0}) } else { json!({"removed": 0}) });
    }
    run(app, if detach { DETACH } else { REMOVE }, json!({"ids": numbers(&ids)}))
}
