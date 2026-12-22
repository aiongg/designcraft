//! Print Booklet's Print Preset menu: the only place that asks for print presets.
//!
//! Waits for PRT-P06, which adds the preset kind `print`: [`names`] is then the engine's `print_preset_names`, [`settings`] the
//! kind's `get`, as `print_dialog::presets::preset` calls it, and [`define`] `presets_dialog::open` with this dialog to come
//! back to.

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
