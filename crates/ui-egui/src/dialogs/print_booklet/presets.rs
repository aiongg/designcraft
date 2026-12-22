//! Print Booklet's Print Preset menu: the only place that asks for print presets.

use designcraft_engine::cmd::print_preset_names;
use serde_json::{Map, Value};

use crate::DesignApp;
use crate::dialogs::print_dialog::presets::preset;

/// The names of the print presets, in the order of the menu.
pub(super) fn names(app: &DesignApp) -> Vec<String> {
    print_preset_names(&app.session)
}

/// The `file.print` settings the preset `name` holds; `None` without such a preset.
pub(super) fn settings(app: &DesignApp, name: &str) -> Option<Map<String, Value>> {
    preset(app, name).map(|(_, settings)| settings)
}

/// Opens the preset manager on the preset `name`. It holds the open dialog, which comes back when it closes.
pub(super) fn define(app: &mut DesignApp, name: &str) -> Result<Value, String> {
    let back = app.ui.dialog.clone();
    crate::presets_dialog::open(app, "print", Some(name), back)
}
