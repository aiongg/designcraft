//! The Layers tab of a PDF or an .ai file: the layers its placements show, and what an update of the file does with
//! that choice.

use super::super::Dialog;
use super::super::frame_forms::{captioned, field, select};
use super::super::layer_list::{self, Layer};
use super::Facts;
use crate::DesignApp;
use crate::i18n::tr;
use craft_ui_widgets::contract::{Props as _, ShowContainer as _};
use craft_ui_widgets::layout_components::Stack;
use designcraft_doc::UpdateLayers;
use egui::Ui;
use serde_json::{Map, Value, json};
use std::collections::HashMap;

/// The layers of the file `info` describes, as it shows them.
fn file_layers(info: &Value) -> Vec<Layer> {
    info["layers"].as_array().into_iter().flatten().map(Layer::read).collect()
}

/// The choices the tab opens with for the file `info` describes.
pub(super) fn add_defaults(info: &Value, fields: &mut Map<String, Value>) {
    let layers = file_layers(info);
    if !layers.is_empty() {
        fields.insert("layers".into(), layers.iter().map(Layer::draft).collect());
        fields.insert("updateLayers".into(), json!(UpdateLayers::default().name()));
    }
}

/// The file's layers with the choices made. The draft's rows are matched by place and name, else by name alone: a
/// script gives some rows only, and the file can change while the dialog is open.
fn layers(d: &Dialog) -> Vec<Layer> {
    let mut layers = d.fields.get("info").map(file_layers).unwrap_or_default();
    let Some(rows) = d.fields.get("layers").and_then(Value::as_array) else { return layers };
    let by_name: HashMap<&str, bool> = rows.iter().filter_map(|row| Some((row["name"].as_str()?, row["visible"].as_bool()?))).collect();
    for (at, layer) in layers.iter_mut().enumerate() {
        let own = rows.get(at).filter(|row| row["name"].as_str() == Some(layer.name.as_str())).and_then(|row| row["visible"].as_bool());
        if let Some(visible) = own.or_else(|| by_name.get(layer.name.as_str()).copied()) {
            layer.visible = visible;
        }
    }
    layers
}

/// Whether the file has anything to choose here.
pub(super) fn shown(d: &Dialog) -> bool {
    Facts::of(d).pdf() && d.fields.get("info").is_some_and(|info| info["layers"].as_array().is_some_and(|layers| !layers.is_empty()))
}

pub(super) fn show(app: &mut DesignApp, ui: &mut Ui, d: &mut Dialog) {
    let lang = app.ui.language.clone();
    Stack::new().id_salt("graphic_import_layers").show(ui, |ui, _| {
        let mut layers = layers(d);
        if layer_list::show(ui, &lang, &mut layers) {
            d.fields.insert("layers".into(), layers.iter().map(Layer::draft).collect());
        }
        let label = tr(&lang, "Update Link Options");
        let (keep, file) = (UpdateLayers::Keep.name(), UpdateLayers::File.name());
        let options = [(keep, "Keep Layer Visibility Overrides"), (file, "Use the File's Layer Visibility")];
        field(ui, label, "updateLayers", |ui| select(ui, d, "updateLayers", label, &captioned(&lang, &options), true));
    });
}

/// Adds the tab's keys to the `import` parameter.
pub(super) fn add_params(d: &Dialog, import: &mut Map<String, Value>) {
    if !shown(d) {
        return;
    }
    let changes: Vec<Value> = layers(d).iter().filter(|layer| layer.visible != layer.original).map(Layer::change).collect();
    if !changes.is_empty() {
        import.insert("layers".into(), json!(changes));
    }
    if let Some(update) = UpdateLayers::from_name(&d.s("updateLayers")).filter(|update| *update != UpdateLayers::default()) {
        import.insert("updateLayers".into(), json!(update.name()));
    }
}

/// The layers the preview leaves out; `None` shows them as the file saves them.
pub(super) fn hidden(d: &Dialog) -> Option<Vec<String>> {
    let layers = if shown(d) { layers(d) } else { Vec::new() };
    let chosen = layers.iter().any(|layer| layer.visible != layer.original);
    chosen.then(|| layers.into_iter().filter(|layer| !layer.visible).map(|layer| layer.name).collect())
}
