//! The Layers tab of a file with layers. It has no options yet, so no file shows it.

use super::super::Dialog;
use crate::DesignApp;
use egui::Ui;
use serde_json::{Map, Value};

/// Whether the file has anything to choose here.
pub(super) fn shown(_d: &Dialog) -> bool {
    false
}

pub(super) fn show(_app: &mut DesignApp, _ui: &mut Ui, _d: &mut Dialog) {}

/// Adds the tab's keys to the `import` parameter.
pub(super) fn add_params(_d: &Dialog, _import: &mut Map<String, Value>) {}

/// The layers the preview leaves out; `None` shows them as the file saves them.
pub(super) fn hidden(_d: &Dialog) -> Option<Vec<String>> {
    None
}
