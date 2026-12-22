//! Print Booklet's Print Preset menu: the only place that asks for print presets.
//!
//! There are none to list until the preset store has the kind `print` (PRT-P06). Its list of names, its settings of a name and
//! its manager then stand behind the functions here; nothing else of the dialog changes.

use serde_json::{Map, Value};

use crate::DesignApp;

/// The names of the print presets, in the order of the menu.
pub(super) fn names(_: &DesignApp) -> Vec<String> {
    Vec::new()
}

/// The `file.print` settings the preset `name` holds; `None` without such a preset.
pub(super) fn settings(_: &DesignApp, _: &str) -> Option<Map<String, Value>> {
    None
}

/// Whether [`define`] has a manager to open.
pub(super) const DEFINES: bool = false;

/// Opens the preset manager, which holds the open dialog and comes back to it.
pub(super) fn define(_: &mut DesignApp) {}
