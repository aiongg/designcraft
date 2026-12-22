//! The Image tab of a bitmap. It has no options yet, so no file shows it.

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

/// Writes the choices the preview shows into `options`.
pub(super) fn read_into(_d: &Dialog, _options: &mut designcraft_doc::ImportOptions) {}
