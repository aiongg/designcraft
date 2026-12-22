//! Print Booklet's Print Preset menu: the only place that asks for print presets.
//!
//! The preset store has no kind `print` yet, so there are none to list. PRT-P06 brings it: [`names`] is then
//! `print_preset_names`, [`settings`] the kind's `get`, and [`define`] opens the preset manager.

use serde_json::{Map, Value};

use crate::DesignApp;

/// The names of the print presets, in the order of the menu.
pub(super) fn names(_: &DesignApp) -> Vec<String> {
    Vec::new()
}

/// The `file.print` settings the preset `name` holds; `None` without such a preset.
pub(super) fn settings(_: &DesignApp, _name: &str) -> Option<Map<String, Value>> {
    None
}

/// Whether [`define`] has a manager to open; the menu offers it only then.
pub(super) const DEFINES: bool = false;

/// Opens the preset manager on the preset `name`. It holds the open dialog, which comes back when it closes.
pub(super) fn define(_: &mut DesignApp, _name: &str) -> Result<Value, String> {
    Err("There are no print presets to define.".to_owned())
}
