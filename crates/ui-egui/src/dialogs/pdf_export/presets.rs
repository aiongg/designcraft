//! What the Export PDF dialog does with presets: which one it holds, the commands its preset row
//! runs, and the settings kept with the document.

use craft_ui_patterns::patterns::form_dialogs::PdfPresetEvent;
use designcraft_doc::PdfExportOutput;
use designcraft_engine::cmd::check_export_pdf;
use designcraft_engine::presets::PresetKind;
use serde_json::{Value, json};

use super::ID;
use super::model::{self, CUSTOM, apply_pdf_preset};
use super::table::DOCUMENT_SETTINGS;
use crate::DesignApp;
use crate::dialogs::Dialog;
use crate::export_jobs::ExportRequest;
use crate::i18n::tr;

/// The most settings a notice names.
const MAX_NAMED: usize = 5;

/// Shows `message` in the dialog and announces it.
fn say(d: &mut Dialog, message: String) {
    d.fields.insert("status".into(), json!(message));
    d.announce_status = true;
}

/// Gives a dialog just opened its presets. A remembered preset that no longer exists isn't held; of one
/// that does, the options without a row come back.
pub(super) fn start(app: &DesignApp, d: &mut Dialog) {
    if let Some(table) = d.pdf_presets.changed(app) {
        d.pdf_presets = table;
    }
    let held = d.s("preset");
    let extras = match model::preset_draft(d, &held) {
        Some(mut filled) => filled.fields.remove(model::EXTRAS),
        None => {
            d.fields.insert("preset".into(), json!(CUSTOM));
            None
        }
    };
    d.fields.extend(extras.map(|extras| (model::EXTRAS.to_owned(), extras)));
}

/// Brings the dialog's presets up to date. The held preset is followed to its new name; when it is
/// gone, the settings stay and no preset is held.
pub(super) fn refresh(app: &DesignApp, d: &mut Dialog) {
    let Some(table) = d.pdf_presets.changed(app) else { return };
    let before = std::mem::replace(&mut d.pdf_presets, table);
    let held = d.s("preset");
    if d.pdf_presets.get(&held).is_some() {
        return;
    }
    let Some(gone) = before.get(&held) else { return };
    if let Some(now) = d.pdf_presets.renamed(&before, gone).map(|row| row.name.clone()) {
        d.fields.insert("preset".into(), json!(now));
        return;
    }
    d.fields.insert("preset".into(), json!(CUSTOM));
    if gone.name != DOCUMENT_SETTINGS {
        say(d, tr(&app.ui.language, "Preset {name} was removed").replace("{name}", &gone.name));
    }
}

/// Fills the settings from preset `name`. A book's merged pages then lose what a merge can't keep.
pub(super) fn apply(d: &mut Dialog, name: &str) {
    apply_pdf_preset(d, name);
    if d.b("merging") {
        model::keep_merge_options_off(d);
    }
}

/// The dialog now holds preset `name`, just saved from it: what it shows, but for the rows the standard greys. What
/// protects the file isn't in the preset and stays.
fn saved_as(d: &mut Dialog, name: &str) {
    let kept = model::protection(d);
    apply(d, name);
    model::protect(d, kept);
}

/// What to say of preset `name` just applied to a dialog that held preset `held`: the same one again is a reset. `Err`: some
/// of its settings can't be used here.
pub(super) fn applied(lang: &str, d: &Dialog, name: &str, held: &str) -> Result<String, String> {
    let reset = held == name;
    let row = d.pdf_presets.get(name);
    let unusable = row.map(|row| row.unusable.as_slice()).unwrap_or_default();
    if unusable.is_empty() {
        let said = if reset { "Options reset to {name}." } else { "Preset {name} applied. Review the settings before exporting." };
        return Ok(tr(lang, said).replace("{name}", name));
    }
    let mut named = unusable.iter().take(MAX_NAMED).map(String::as_str).collect::<Vec<_>>().join(", ");
    if unusable.len() > MAX_NAMED {
        named.push('…');
    }
    let text = if reset {
        "Options reset to {name}. {n} option(s) could not be used: {keys}. Review the settings before exporting."
    } else {
        "Preset {name} applied. {n} option(s) could not be used: {keys}. Review the settings before exporting."
    };
    Err(tr(lang, text).replace("{name}", name).replace("{n}", &unusable.len().to_string()).replace("{keys}", &named))
}

/// Carries out what the user did in the preset row of the open dialog. `before` is the preset it held.
pub(super) fn carry_out(app: &mut DesignApp, events: Vec<PdfPresetEvent>, before: &str) {
    for event in events {
        let Some(d) = app.ui.dialog.as_ref().filter(|d| d.id == ID) else { return };
        let lang = app.ui.language.clone();
        let kind = PdfExportOutput::ID;
        let saves = matches!(event, PdfPresetEvent::Saved(_));
        // The held preset after it, and what to say.
        let done = match event {
            PdfPresetEvent::Saved(preset) => {
                let params = json!({"kind": kind, "name": preset.name, "settings": model::kept_params(d), "replace": false});
                app.run("preset.save", params).map(|saved| {
                    let name = saved["name"].as_str().unwrap_or(&preset.name).to_owned();
                    let said = tr(&lang, "Saved {name}. Passwords, page range and file names are not saved.").replace("{name}", &name);
                    (name, said)
                })
            }
            PdfPresetEvent::Renamed { from, to, .. } => app.run("preset.rename", json!({"kind": kind, "name": from, "newName": to})).map(|renamed| {
                let name = renamed["name"].as_str().unwrap_or(&to).to_owned();
                let said = tr(&lang, "Renamed {name} to {newName}.").replace("{name}", &from).replace("{newName}", &name);
                (if before == from { name } else { before.to_owned() }, said)
            }),
            PdfPresetEvent::Deleted(name) => app.run("preset.delete", json!({"kind": kind, "names": [name]})).map(|_| {
                let said = tr(&lang, "Preset {name} was removed").replace("{name}", &name);
                (if before == name { CUSTOM.to_owned() } else { before.to_owned() }, said)
            }),
            _ => continue,
        };
        // The commands leave the dialog open.
        let Some(mut d) = app.ui.dialog.take_if(|d| d.id == ID) else { return };
        if let Some(table) = d.pdf_presets.changed(app) {
            d.pdf_presets = table;
        }
        match done {
            Ok((held, said)) => {
                if saves {
                    saved_as(&mut d, &held);
                }
                d.fields.insert("preset".into(), json!(held));
                app.status_announced(said);
            }
            // The row already shows the change: it goes back to the preset held before.
            Err(e) => {
                d.fields.insert("preset".into(), json!(before));
                say(&mut d, e);
            }
        }
        app.ui.dialog = Some(d);
    }
}

/// The section with the row of the option a refusal of the export names, when it names one that isn't in General.
pub(super) fn section_of(refusal: &str) -> Option<&'static str> {
    let named = [
        ("output", "output"),
        ("compression", "compression"),
        ("marks", "marks"),
        ("security", "security"),
        ("flatten", "advanced"),
        ("fontSubsetPercent", "advanced"),
    ];
    named.iter().find(|(key, _)| refusal.contains(&format!("`{key}"))).map(|(_, section)| *section)
}

/// Ends `before`, the dialog the one now open takes the place of.
fn in_place_of(app: &mut DesignApp, before: Option<Dialog>) {
    let Some(ended) = &before else { return };
    if ended.id == ID && model::protected(ended) {
        // Also one that waits for the answer about its links.
        let next = [app.ui.dialog.as_mut(), app.link_open.held_output.as_mut()];
        next.into_iter().flatten().filter(|d| d.id == ID).for_each(model::in_place_of_protected);
    }
    let shown = std::mem::replace(&mut app.ui.dialog, before);
    crate::dialogs::make_way(app);
    app.ui.dialog = shown;
}

/// What a refusal is about: the field to correct, where this app has its row, and the section otherwise.
type About = (Option<&'static str>, Option<&'static str>);

/// Export PDF, `d`, with `message` and what it is about, in place of `before`.
fn refuse_in_place_of(app: &mut DesignApp, mut d: Dialog, (field, section): About, message: String, before: Option<Dialog>) -> Result<Value, String> {
    d.fields.insert("section".into(), json!(section.unwrap_or("general")));
    let refused = super::refuse(app, d, message, field);
    in_place_of(app, before);
    refused
}

/// Exports every page with preset `name`, to `path` or where the user says. What stops it, and `review`, open the dialog
/// with the preset applied instead.
pub(crate) fn export_at_once(app: &mut DesignApp, name: &str, path: Option<String>, review: bool) -> Result<Value, String> {
    let open = app.ui.dialog.take();
    super::open_as_last_used(app);
    let Some(mut d) = app.ui.dialog.take() else { return Err("no dialog".into()) };
    for note in ["status", "destinationNote", super::FLATTEN_NOTE] {
        d.fields.remove(note);
    }
    d.announce_status = false;
    apply(&mut d, name);
    if review {
        app.ui.dialog = Some(d);
        in_place_of(app, open);
        return Ok(Value::Null);
    }
    // What can't be used here is looked at first: the file wouldn't be what the preset says.
    if let Err(said) = applied(&app.ui.language, &d, name, "") {
        // An option by its key, with the name of what is missing after it.
        let first = d.pdf_presets.get(name).and_then(|row| row.unusable.first());
        let key = first.and_then(|first| first.split(' ').next());
        let field = model::OPTION_FIELDS.iter().find(|(option, _)| key == Some(*option)).map(|(_, field)| *field);
        let section = first.and_then(|first| section_of(&format!("`{first}`")));
        return refuse_in_place_of(app, d, (field, section), said, open);
    }
    // The preset's own settings, not the dialog's reading of them: the file is then the one a script gets for the
    // preset. And not its name: Try Again repeats this export, whatever has become of the preset since.
    let mut params = Value::Object(d.pdf_presets.get(name).map(|row| row.settings.0.clone()).unwrap_or_default());
    if let Some(params) = params.as_object_mut() {
        params.remove("description");
    }
    if d.s("standard") != "none" {
        params["onStandardFailure"] = json!("ask");
    }
    if let Err(e) = check_export_pdf(&app.session, &params) {
        let message = e.to_string();
        let about = (super::refused_field(&d, &params, &message, |params| super::refusal_of(app, params)), section_of(&message));
        return refuse_in_place_of(app, d, about, message, open);
    }
    if let Some(message) = super::oversized(app, &params) {
        return refuse_in_place_of(app, d, (Some(super::CROP), None), message, open);
    }
    // Missing or modified links and preflight errors are asked about as for the dialog's own export, which goes on from
    // there. A script that names the file isn't asked: the export's warnings tell it of the links.
    let d = match if path.is_none() { crate::preflight_output::hold_links_and_preflight(app, d) } else { Ok(d) } {
        Ok(d) => d,
        Err(held) => {
            in_place_of(app, open);
            return held;
        }
    };
    app.ui.dialog = open;
    let request = ExportRequest { command: "file.exportPdf", params, extension: "pdf", dialog: Some(d), files: None, done: Some(super::exported) };
    match path {
        Some(path) => app.export_to(request, path),
        None => app.hand_over_export(request),
    }
}

/// A preset file was imported while Export PDF is open: the dialog takes the preset, and shows
/// `message`. False when it isn't open.
pub(crate) fn imported(app: &mut DesignApp, result: &Value, message: &str) -> bool {
    if result["kind"] != PdfExportOutput::ID {
        return false;
    }
    let Some(mut d) = app.ui.dialog.take_if(|d| d.id == ID && !super::is_editor(d)) else { return false };
    if let Some(table) = d.pdf_presets.changed(app) {
        d.pdf_presets = table;
    }
    let first = |key: &str| result[key].as_array().and_then(|list| list.first()).and_then(Value::as_str).map(str::to_owned);
    let name = result["renamed"][0]["to"].as_str().map(str::to_owned);
    if let Some(name) = name.or_else(|| first("added")).or_else(|| first("replaced")).or_else(|| first("unchanged")) {
        apply(&mut d, &name);
    }
    let left_out = result["converted"][0]["notes"].as_array().is_some_and(|notes| !notes.is_empty());
    if left_out {
        say(&mut d, message.to_owned());
    }
    app.ui.dialog = Some(d);
    if !left_out {
        app.status_announced(message);
    }
    true
}

/// Stores the settings of `d` with document `document` (its uid), one undo step.
pub(super) fn keep_with_document(app: &mut DesignApp, d: &Dialog, document: u64) {
    if app.session.active().is_none_or(|st| st.uid != document) {
        app.status(tr(&app.ui.language, "The settings were not kept with the document: another document is in front.").to_owned());
        return;
    }
    let params = json!({"kind": PdfExportOutput::ID, "settings": model::kept_params(d)});
    if let Err(e) = app.run("document.outputSettings", params) {
        app.status_error("Export PDF", e);
    }
}
