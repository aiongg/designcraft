//! The override group of the Pages panel's Parent Pages submenu, and the same commands without parameters from Layout ›
//! Pages, Quick Apply and their shortcuts.

use designcraft_doc::{Document, ItemId};
use serde_json::json;

use super::menu::{Act, Checked, MenuEntry};
use crate::DesignApp;

/// What an entry of the group does.
#[derive(Clone)]
pub(super) enum OverrideAct {
    /// Allow Parent Item Overrides on Selection.
    Allow { ids: Vec<ItemId>, allow: bool },
}

impl OverrideAct {
    pub(super) fn run(self, app: &mut DesignApp) {
        match self {
            OverrideAct::Allow { ids, allow } => {
                let ids: Vec<u64> = ids.iter().map(|id| id.0).collect();
                let _ = app.run("layout.parents.allowItemOverrides", json!({"ids": ids, "allow": allow}));
            }
        }
    }
}

const SELECT_ITEMS: &str = "Select parent items to change this.";

/// The selected parent items while parents are edited, and whether pages may override all of them. `None` when nothing
/// or something else is selected.
fn selected_parent_items(app: &DesignApp, doc: &Document) -> Option<(Vec<ItemId>, bool)> {
    let st = app.session.active().filter(|st| st.editing_parents && !st.selection.items.is_empty())?;
    let ids = st.selection.items.clone();
    let of = |id: &ItemId| doc.parents.iter().flat_map(|sp| sp.items.iter()).find(|it| it.id == *id).map(|it| it.allow_override);
    let allowed: Vec<bool> = ids.iter().map(of).collect::<Option<_>>()?;
    Some((ids, allowed.iter().all(|on| *on)))
}

/// The group's entries.
pub(super) fn entries(app: &DesignApp, doc: &Document) -> Vec<MenuEntry> {
    let tr = |label: &str| crate::i18n::tr(&app.ui.language, label).to_owned();
    let selected = selected_parent_items(app, doc);
    let enabled = selected.is_some();
    let (ids, allowed) = selected.unwrap_or_default();
    vec![MenuEntry::Item {
        label: tr("Allow Parent Item Overrides on Selection"),
        enabled,
        check: Some(Checked::from(allowed)),
        hint: (!enabled).then(|| tr(SELECT_ITEMS)),
        act: Act::Override(OverrideAct::Allow { ids, allow: !allowed }),
    }]
}

/// Runs command `id`, picked without parameters, on what is selected. False when it is none of the group's.
pub(super) fn activate(app: &mut DesignApp, doc: &Document, id: &str) -> bool {
    let act = match id {
        "layout.parents.allowItemOverrides" => match selected_parent_items(app, doc) {
            Some((ids, allowed)) => OverrideAct::Allow { ids, allow: !allowed },
            None => return super::parent_acts::say(app, SELECT_ITEMS),
        },
        _ => return false,
    };
    act.run(app);
    true
}
