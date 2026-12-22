//! Print › Output › PDF Preset, while the job is saved as a PDF: fills the dialog once from a built-in PDF preset, or from the
//! Export PDF settings stored with the document. The job carries the dialog's settings, never the preset.

use craft_ui::patterns::form_dialogs::{Param, ParamKind};
use craft_ui::runtime::env::Label;
use designcraft_doc::OutputKind;
use designcraft_engine::cmd::{pdf_preset, print_stored_keys};
use serde_json::{Map, Value, json};

use super::destination::to_file;
use super::{CARRIED, PRINT_SECTIONS};
use crate::DesignApp;
use crate::dialogs::Dialog;
use crate::dialogs::pdf_export::model::pdf_presets;
use crate::i18n::tr;

pub(super) const FIELD: &str = "pdfPreset";
/// The menu's value when the settings are the dialog's own.
const CUSTOM: &str = "Custom";
/// The menu's value for the settings the document stores for Export PDF.
const DOCUMENT: &str = "documentPdfExport";

pub(super) fn rows(app: &DesignApp, d: &Dialog) -> Vec<Param> {
    if !to_file(d) {
        return Vec::new();
    }
    let lang = &app.ui.language;
    let text = |s: &str| tr(lang, s).to_owned();
    let mut options: Vec<(String, Label)> = std::iter::once(CUSTOM).chain(pdf_presets()).map(|name| (name.to_owned(), text(name).into())).collect();
    if document_settings(app, d).is_some() {
        options.push((DOCUMENT.to_owned(), text("Export PDF settings of this document").into()));
    }
    vec![Param::new(FIELD, text("PDF Preset:"), ParamKind::choice(options, Some(CUSTOM.to_owned())))]
}

/// The Export PDF settings the draft's document stores; a book has none.
fn document_settings<'a>(app: &'a DesignApp, d: &Dialog) -> Option<&'a Map<String, Value>> {
    Some(&super::document(app, d)?.doc.settings.output.get(OutputKind::PdfExport)?.0)
}

/// Follows an edit that turned `before` into `d`: a preset picked fills the settings, and any other change makes them the dialog's
/// own again.
pub(super) fn follow(app: &DesignApp, before: &Dialog, d: &mut Dialog) {
    if !to_file(d) {
        return;
    }
    let picked = d.s(FIELD);
    if picked == before.s(FIELD) {
        d.fields.insert(FIELD.into(), json!(CUSTOM));
        return;
    }
    let settings = if picked == DOCUMENT { document_settings(app, d).cloned() } else { pdf_preset(&picked).map(|preset| preset.0) };
    if let Some(settings) = settings {
        fill(d, settings);
    }
}

/// Puts the print settings among `preset` into the draft, whose others stay.
fn fill(d: &mut Dialog, mut preset: Map<String, Value>) {
    preset.retain(|key, _| print_stored_keys().contains(&key.as_str()));
    let mut carried = d.fields.get(CARRIED).and_then(Value::as_object).cloned().unwrap_or_default();
    // Only Screen and Email converts into sRGB, so the conversion goes with it; one into CMYK is the user's.
    let srgb = json!(designcraft_color::cms::SRGB);
    if carried.get("output").and_then(|output| output.get("destination")) == Some(&srgb) {
        carried.remove("output");
    }
    carried.extend(
        preset.iter().filter(|(key, _)| !PRINT_SECTIONS.iter().any(|spec| spec.keys.contains(&key.as_str()))).map(|(k, v)| (k.clone(), v.clone())),
    );
    if carried.is_empty() {
        d.fields.remove(CARRIED);
    } else {
        d.fields.insert(CARRIED.into(), Value::Object(carried));
    }
    let preset = Value::Object(preset);
    for spec in PRINT_SECTIONS {
        (spec.seed)(d, &preset);
    }
}
