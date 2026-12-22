//! The Layers tab of a PDF, an .ai file or a PSD: the layers its placements show, and what an update of the file does with
//! that choice.

use super::super::Dialog;
use super::super::frame_forms::{captioned, field, select};
use super::super::layer_comps;
use super::super::layer_list::{self, Layer};
use super::preview::LeftOut;
use super::{Facts, Job, OPENED, line};
use crate::DesignApp;
use crate::i18n::tr;
use craft_ui_widgets::contract::{Props as _, ShowContainer as _};
use craft_ui_widgets::layout_components::Stack;
use designcraft_doc::{OwnLayers, UpdateLayers};
use egui::Ui;
use serde_json::{Map, Value, json};
use std::collections::{HashMap, HashSet};

/// The layers of the file `info` describes, as it shows them.
fn file_layers(info: &Value) -> Vec<Layer> {
    info["layers"].as_array().into_iter().flatten().map(Layer::read).collect()
}

/// Why the layers of the file `info` describes can't be chosen, an i18n key.
fn problem(info: &Value) -> Option<&str> {
    info["layerProblem"].as_str()
}

/// The choices the tab opens with for the file `info` describes.
pub(super) fn add_defaults(info: &Value, fields: &mut Map<String, Value>) {
    let layers = file_layers(info);
    if !layers.is_empty() {
        fields.insert("layers".into(), layers.iter().map(Layer::draft).collect());
        fields.insert("updateLayers".into(), json!(UpdateLayers::default().name()));
    }
}

/// The draft fields of a file that takes the place of one of its type, whose placements made the choice `own` (`None`: they
/// show the layers as the file does) and keep to `update`. A choice of layers this file has none of, or shows in one way
/// only, ends with the old one. A layer that this file hides and the choice says nothing of stays hidden, as the relink
/// leaves it.
pub(super) fn add_choices(info: &Value, own: Option<OwnLayers>, update: UpdateLayers, fields: &mut Map<String, Value>) {
    let mut layers = file_layers(info);
    if layers.is_empty() {
        return;
    }
    let set = |keys: Vec<String>| keys.into_iter().collect::<HashSet<_>>();
    if let Some((hidden, shown)) = own.filter(|_| problem(info).is_none()).map(|own| (set(own.hidden), own.shown.map(set)))
        && (hidden.is_empty() || layers.iter().any(|layer| hidden.contains(&layer.key)))
    {
        for layer in &mut layers {
            let unknown = !layer.visible && shown.as_ref().is_some_and(|shown| !shown.contains(&layer.key));
            layer.visible = !unknown && !hidden.contains(&layer.key);
        }
    }
    fields.insert("layers".into(), layers.iter().map(Layer::draft).collect());
    fields.insert("updateLayers".into(), json!(update.name()));
}

/// The file's layers with the choices made.
fn layers(d: &Dialog) -> Vec<Layer> {
    with_rows(d, d.fields.get("layers"))
}

/// The file's layers, shown and hidden as `rows` say. The rows are matched by place and key, else by key alone: a script
/// gives some rows only, and the file can change while the dialog is open. A row without a key is for every layer of its
/// name.
fn with_rows(d: &Dialog, rows: Option<&Value>) -> Vec<Layer> {
    let mut layers = d.fields.get("info").map(file_layers).unwrap_or_default();
    let Some(rows) = rows.and_then(Value::as_array) else { return layers };
    let visible = |row: &Value| row["visible"].as_bool();
    let by_key: HashMap<&str, bool> = rows.iter().filter_map(|row| Some((row["key"].as_str()?, visible(row)?))).collect();
    let keyless = rows.iter().filter(|row| row["key"].is_null());
    let by_name: HashMap<&str, bool> = keyless.filter_map(|row| Some((row["name"].as_str()?, visible(row)?))).collect();
    for (at, layer) in layers.iter_mut().enumerate() {
        let is_own = |row: &&Value| match row["key"].as_str() {
            Some(key) => key == layer.key,
            None => row["name"].as_str() == Some(layer.name.as_str()),
        };
        let own = rows.get(at).filter(is_own).and_then(visible);
        if let Some(visible) = own.or_else(|| by_key.get(layer.key.as_str()).copied()).or_else(|| by_name.get(layer.name.as_str()).copied()) {
            layer.visible = visible;
        }
    }
    layers
}

/// The layers that were shown or hidden in `d` since it opened.
pub(super) fn changed(d: &Dialog) -> Vec<Layer> {
    let opened = with_rows(d, d.fields.get(OPENED).map(|opened| &opened["layers"]));
    layers(d).into_iter().zip(opened).filter(|(layer, before)| layer.visible != before.visible).map(|(layer, _)| layer).collect()
}

/// Makes the changes `changed` to the layers with those keys in the draft `fields`.
pub(super) fn put_back(changed: &[Layer], fields: &mut Map<String, Value>) {
    let changed: HashMap<&str, bool> = changed.iter().map(|layer| (layer.key.as_str(), layer.visible)).collect();
    for row in fields.get_mut("layers").and_then(Value::as_array_mut).into_iter().flatten() {
        if let Some(visible) = changed.get(Layer::read(row).key.as_str()) {
            row["visible"] = json!(visible);
        }
    }
}

/// Whether the file has layers to choose, or a reason why they can't be.
pub(super) fn shown(d: &Dialog) -> bool {
    let told = |info: &Value| problem(info).is_some() || info["layers"].as_array().is_some_and(|layers| !layers.is_empty());
    Facts::of(d).layered() && d.fields.get("info").is_some_and(told)
}

/// What the picture in the preview is short of, a line each.
pub(super) fn notes(d: &Dialog, left: &LeftOut, lang: &str) -> Vec<String> {
    let told = d.fields.get("info").and_then(problem);
    // The list gives the file's own reason itself.
    let stored = left.problem.filter(|reason| Some(*reason) != told).map(|reason| tr(lang, reason).to_string());
    let unreadable = match left.unreadable {
        0 => None,
        1 => Some(tr(lang, "1 damaged layer can't be read and is left out.").to_string()),
        n => Some(tr(lang, "{n} damaged layers can't be read and are left out.").replace("{n}", &n.to_string())),
    };
    let approximated = layer_list::approximation(lang, Some(u64::try_from(left.approximated).unwrap_or(u64::MAX)));
    [stored, approximated, unreadable].into_iter().flatten().collect()
}

/// What the tab says under and over its list, for reading out.
pub(super) fn said(d: &Dialog, left: &LeftOut, lang: &str) -> String {
    let problem = d.fields.get("info").and_then(problem).map(|reason| tr(lang, reason).to_string());
    let warnings = d.fields.get("info").map(|info| layer_comps::warnings(&info["warnings"], lang)).unwrap_or_default();
    warnings.into_iter().chain(problem).chain(notes(d, left, lang)).collect::<Vec<_>>().join(" ")
}

/// The tab; `notes` say what the preview leaves out.
pub(super) fn show(app: &mut DesignApp, ui: &mut Ui, d: &mut Dialog, notes: &[String]) {
    let lang = app.ui.language.clone();
    Stack::new().id_salt("graphic_import_layers").show(ui, |ui, _| {
        let mut layers = layers(d);
        let info = d.fields.get("info").unwrap_or(&Value::Null);
        let problem = problem(info);
        for warning in layer_comps::warnings(&info["warnings"], &lang) {
            line(ui, &warning);
        }
        let comps = layer_comps::kept(&mut d.layer_comps, &info["comps"], &layers);
        let comp = layer_comps::show(ui, &lang, &d.s(layer_comps::CHOSEN), &comps, &mut layers, problem);
        let changed = layer_list::show(ui, &lang, &mut layers, problem);
        if changed || comp.is_some() {
            d.fields.insert("layers".into(), layers.iter().map(Layer::draft).collect());
        }
        if let Some(comp) = comp {
            d.fields.insert(layer_comps::CHOSEN.into(), json!(comp));
        }
        if layers.is_empty() {
            return;
        }
        for note in notes {
            line(ui, note);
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
    // The placements of a graphic that is relinked have choices of their own: only what was changed here goes to them.
    let relinks = Job::of(d) == Job::Relink;
    let changes: Vec<Value> = changed(d).iter().map(Layer::change).collect();
    if !changes.is_empty() {
        import.insert("layers".into(), json!(changes));
    }
    if let Some(update) = UpdateLayers::from_name(&d.s("updateLayers")).filter(|update| relinks || *update != UpdateLayers::default()) {
        import.insert("updateLayers".into(), json!(update.name()));
    }
}

/// The keys of the layers the preview leaves out; `None` shows them as the file saves them.
pub(super) fn hidden(d: &Dialog) -> Option<Vec<String>> {
    let layers = if shown(d) { layers(d) } else { Vec::new() };
    let chosen = layers.iter().any(|layer| layer.visible != layer.original);
    chosen.then(|| layers.into_iter().filter(|layer| !layer.visible).map(|layer| layer.key).collect())
}
