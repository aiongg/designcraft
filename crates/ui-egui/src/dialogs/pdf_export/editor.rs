//! The preset editor: the Export PDF dialog over a preset's settings alone, opened by New…, Edit…
//! and Edit a Copy… of the preset manager, to which it returns.

use craft_ui_patterns::patterns::presets::PresetError;
use designcraft_doc::presets::same_name;
use designcraft_doc::{OutputParams, PdfExportOutput};
use designcraft_engine::cmd::{DEFAULT_PDF_PRESET, find_pdf_preset};
use designcraft_engine::presets::{self, PresetKind, Source};
use serde_json::{Value, json};

use super::model;
use super::{ID, refuse};
use crate::DesignApp;
use crate::dialogs::Dialog;
use crate::i18n::tr;

/// The fields of the name and the description being edited, and of the name the preset has now.
pub(super) const NAME: &str = "presetName";
pub(super) const DESCRIPTION: &str = "presetDescription";
const ORIGINAL: &str = "presetOriginal";

/// Whether `d` edits a preset rather than exporting.
pub(in crate::dialogs) fn is_editor(d: &Dialog) -> bool {
    d.id == ID && d.fields.contains_key(NAME)
}

/// Opens the editor over the open preset manager on `settings`, named `name`. `original`: the saved
/// preset they are.
fn open(app: &mut DesignApp, name: &str, settings: &OutputParams, original: Option<&str>) {
    let mut like = Dialog::new(ID, json!({}));
    like.unit = crate::dialogs::doc_unit(app);
    let mut d = model::filled_with(settings, &like);
    let description = settings.0.get("description").and_then(Value::as_str).unwrap_or_default();
    d.fields.insert(NAME.into(), json!(name));
    d.fields.insert(DESCRIPTION.into(), json!(description));
    if let Some(original) = original {
        d.fields.insert(ORIGINAL.into(), json!(original));
    }
    // What saving takes out of the preset is said before it happens.
    let unknown: Vec<String> =
        designcraft_engine::cmd::unusable_pdf_settings(&app.session, settings).into_iter().filter(|k| settings.0.contains_key(k)).collect();
    if original.is_some() && !unknown.is_empty() {
        let text = tr(&app.ui.language, "{n} option(s) in this preset are not available in this version and will be removed if you save: {keys}.");
        d.fields.insert("status".into(), json!(text.replace("{n}", &unknown.len().to_string()).replace("{keys}", &unknown.join(", "))));
        d.announce_status = true;
    }
    if let Some(table) = d.pdf_presets.changed(app) {
        d.pdf_presets = table;
    }
    d.under = app.ui.dialog.take_if(|open| open.id == crate::presets_dialog::ID).map(Box::new);
    app.ui.dialog = Some(d);
}

/// A new preset, from the settings of preset `based_on`, else the command's defaults.
pub(crate) fn open_new(app: &mut DesignApp, based_on: Option<&str>) {
    let settings = based_on.and_then(|name| find_pdf_preset(&app.session, name)).map(|(.., settings)| settings).unwrap_or_default();
    let mut settings = settings;
    settings.0.remove("description");
    let taken = |name: &str| find_pdf_preset(&app.session, name).is_some();
    let name = (1..=1000).map(|n| format!("{} {n}", tr(&app.ui.language, "PDF Preset"))).find(|name| !taken(name)).unwrap_or_default();
    open(app, &name, &settings, None);
}

/// The saved preset `name`.
pub(crate) fn open_edit(app: &mut DesignApp, name: &str) -> Result<(), String> {
    match find_pdf_preset(&app.session, name) {
        Some((name, Source::User, settings)) => {
            open(app, &name, &settings, Some(&name));
            Ok(())
        }
        _ => Err(tr(&app.ui.language, "There is no preset {name}.").replace("{name}", name)),
    }
}

/// A copy named `name` of the settings `settings`, which is saved only with the editor.
pub(crate) fn open_copy(app: &mut DesignApp, settings: &Value, name: &str) {
    let mut settings = settings.as_object().cloned().unwrap_or_default();
    settings.remove("description");
    open(app, name, &OutputParams(settings), None);
}

/// Why the name typed can't be the preset's.
pub(super) fn name_error(d: &Dialog, typed: &str) -> Option<PresetError> {
    let original = d.fields.get(ORIGINAL).and_then(Value::as_str);
    if original.is_some_and(|original| same_name(original, typed.trim())) {
        return None;
    }
    if presets::user_name::<PdfExportOutput>(typed).is_err() {
        return Some(PresetError::InvalidName);
    }
    // The built-in `[Default]` may get a version of the user's.
    let taken = d
        .pdf_presets
        .rows()
        .iter()
        .any(|row| same_name(&row.name, typed.trim()) && !(row.source == Source::BuiltIn && row.name == DEFAULT_PDF_PRESET));
    taken.then_some(PresetError::NameTaken)
}

/// The settings the editor saves.
pub(super) fn settings(d: &Dialog) -> OutputParams {
    let mut kept = model::kept_params(d).as_object().cloned().unwrap_or_default();
    let description = d.s(DESCRIPTION);
    if !description.trim().is_empty() {
        kept.insert("description".into(), json!(description));
    }
    OutputParams(kept)
}

/// Save Preset. Under another name an edited preset is saved beside the old one. A refusal keeps the
/// editor open and says why.
pub(super) fn save(app: &mut DesignApp, mut d: Dialog) -> Result<Value, String> {
    let name = d.s(NAME).trim().to_owned();
    let replace = d.fields.get(ORIGINAL).and_then(Value::as_str).is_some_and(|original| same_name(original, &name));
    let params = json!({"kind": PdfExportOutput::ID, "name": name, "settings": settings(&d).0, "replace": replace});
    let saved = match app.run("preset.save", params) {
        Ok(saved) => saved,
        Err(e) => {
            // Without a refusal of the settings it is about the name.
            let check = |params: &Value| {
                let settings = OutputParams(params.as_object().cloned().unwrap_or_default());
                designcraft_engine::cmd::check_pdf_preset(&app.session, &settings).err()
            };
            let params = Value::Object(settings(&d).0);
            let field = check(&params).and_then(|said| super::refused_field(&d, &params, &said, check));
            return refuse(app, d, e, field);
        }
    };
    app.ui.dialog = d.under.take().map(|under| *under);
    let name = saved["name"].as_str().unwrap_or(&name).to_owned();
    if let Some(manager) = app.ui.dialog.as_mut() {
        crate::presets_dialog::select_user(manager, PdfExportOutput::ID, &name);
    }
    let message = tr(&app.ui.language, "Saved {name}.").replace("{name}", &name);
    crate::presets_dialog::report(app, message);
    Ok(saved)
}
