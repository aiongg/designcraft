//! The panel's part in loading and saving swatch files: which rows a save is for, and showing what a load brought.

use std::collections::HashMap;

use super::defaults::shown;
use super::groups::reveal;
use super::rows::{RowKey, group_names, mixed_group_names, set_group_open, settle, swatch_names};
use crate::DesignApp;

/// The swatches and the colour groups selected in the list, without those that are gone or that the filter hides. A mixed
/// ink group stands for its swatches.
pub(crate) fn selected_names(app: &mut DesignApp) -> (Vec<String>, Vec<String>) {
    settle(app);
    let (doc, identity) = shown(app);
    let keys = app.ui.lists.swatches.of(identity).keys();
    let mut names = swatch_names(keys);
    for group in mixed_group_names(keys) {
        let own: Vec<String> = doc.mixed_ink_children(&group).into_iter().filter(|name| !names.contains(name)).collect();
        names.extend(own);
    }
    (names, group_names(keys))
}

/// Selects the swatches `names` a load added, the last of them in front, or the groups `groups` it made when it added
/// none. Their groups open, and the list scrolls to the one in front.
pub(crate) fn present_loaded(app: &mut DesignApp, names: &[String], groups: &[String]) {
    let (doc, identity) = shown(app);
    let mut group_of: HashMap<&str, &str> = HashMap::new();
    for g in &doc.color_groups {
        for name in &g.swatches {
            group_of.entry(name.as_str()).or_insert(g.name.as_str());
        }
    }
    let rows: Vec<RowKey> = if names.is_empty() {
        groups.iter().cloned().map(RowKey::Group).collect()
    } else {
        names.iter().map(|name| RowKey::Swatch { group: group_of.get(name.as_str()).map(|g| (*g).to_owned()), name: name.clone() }).collect()
    };
    if let Some(ctx) = &app.egui_ctx {
        for row in &rows {
            if let RowKey::Group(group) | RowKey::Swatch { group: Some(group), .. } = row {
                set_group_open(ctx, group, true);
            }
        }
        if let Some(front) = rows.last() {
            reveal(ctx, identity, front.clone());
        }
    }
    app.ui.lists.swatches.of(identity).set(rows);
}
