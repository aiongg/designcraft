//! Dialogs about exports that run: their progress in the foreground, what an ended one has to say, and the questions
//! before the document or the app closes under one.

use craft_theme::variant::Tone;
use craft_ui_widgets::buttons::Button;
use craft_ui_widgets::contract::{Gap, Props as _, Show as _, ShowContainer as _};
use craft_ui_widgets::display::{Progress, Shade, Text};
use craft_ui_widgets::layout_components::{Row, Stack};
use egui::Ui;
use serde_json::{Value, json};

use super::framework::Form;
use crate::DesignApp;
use crate::dialogs::Dialog;

pub(crate) const QUIT: &str = "exportsRunning";
pub(crate) const CLOSE: &str = "exportClosing";
pub(crate) const PROGRESS: &str = "exportProgress";
pub(crate) const DETAILS: &str = "exportDetails";

/// Accepting waits for the exports; the extra button cancels them; Cancel stays.
pub(crate) const QUIT_FORM: Form = Form::new(quit).width(440.0).extra(&[("Cancel Exports and Quit", "cancelExports")]).fixed_size();
/// Accepting (and Escape) keeps the document open; the extra button cancels its export and closes it.
pub(crate) const CLOSE_FORM: Form = Form::new(close).width(440.0).extra(&[("Cancel Export and Close", "cancelExport")]).fixed_size();
/// Its one button cancels the export, as closing the dialog does (`DesignApp::cancel_foreground_export`).
pub(crate) const PROGRESS_FORM: Form = Form::new(progress).width(440.0).fixed_size();
pub(crate) const DETAILS_FORM: Form = Form::new(details).width(480.0);

pub(crate) fn title(d: &Dialog) -> &'static str {
    match d.id.as_str() {
        QUIT => "Exports Are in Progress",
        CLOSE => "Export in Progress",
        PROGRESS => "Exporting",
        _ if d.s("state") == "failed" => "Export Failed",
        _ => "Export Details",
    }
}

/// The text of a hint id (`designcraft_engine::cmd::export_hints`).
pub(crate) fn hint_text(id: &str) -> Option<&'static str> {
    Some(match id {
        "folder" => "Export to a folder on this computer, such as Documents.",
        "pageRange" => "Export part of the document to find the page that fails (for example pages 1 to 6, then 7 to 12).",
        "memory" => "Export a few pages at a time, or lower the image resolution in the export options.",
        "images" => "Update or replace the link to {name}; an unreadable image stops the export.",
        "fonts" => "Replace the missing fonts (Type › Find Font…) or reduce the number of fonts used.",
        "preset" => "Try another PDF preset, or export with no downsampling.",
        "idml" => "Export to IDML and open that file, then export again; this removes hidden damage.",
        "standard" => "Choose None for Standard to check whether the document itself exports.",
        _ => return None,
    })
}

fn quit(app: &mut DesignApp, ui: &mut Ui, d: &mut Dialog) -> Option<bool> {
    let count = d.fields.get("count").and_then(Value::as_u64).unwrap_or(1);
    let text = if count == 1 { "One export is not finished." } else { "{count} exports are not finished." };
    Text::new(crate::i18n::tr(&app.ui.language, text).replace("{count}", &count.to_string())).show(ui);
    None
}

fn close(app: &mut DesignApp, ui: &mut Ui, d: &mut Dialog) -> Option<bool> {
    let text = crate::i18n::tr(&app.ui.language, "“{}” is being exported. Cancel the export and close?").replace("{}", &d.s("title"));
    Text::new(text).show(ui);
    None
}

fn progress(app: &mut DesignApp, ui: &mut Ui, d: &mut Dialog) -> Option<bool> {
    let job = d.fields.get("job").and_then(Value::as_u64).and_then(|id| app.session.export_job(id))?;
    let text = crate::export_jobs::progress_text(&app.ui.language, &job);
    Stack::new().id_salt("export_progress").fill_width().gap(Gap::Section).show(ui, |ui, _| {
        Text::new(d.s("file")).show(ui);
        Progress::new(crate::export_jobs::fraction(&job)).label(text.clone()).show(ui);
        Text::new(text.clone()).shade(Shade::Muted).show(ui);
    });
    None
}

fn details(app: &mut DesignApp, ui: &mut Ui, d: &mut Dialog) -> Option<bool> {
    let lang = app.ui.language.clone();
    let tr = |s: &str| crate::i18n::tr(&lang, s).to_owned();
    let list = |key: &str| -> Vec<String> {
        d.fields.get(key).and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).map(str::to_owned).collect()
    };
    let id = d.fields.get("id").cloned().unwrap_or_default();
    let mut run = None;
    Stack::new().id_salt("export_details").fill_width().gap(Gap::Section).show(ui, |ui, _| {
        Text::new(d.s("path")).shade(Shade::Muted).show(ui);
        let error = d.s("error");
        if !error.is_empty() {
            Text::new(error.clone()).tone(Tone::Bad).show(ui);
        }
        // The document's name for the page, else its place in the export.
        let page = Some(d.s("failedPageName")).filter(|name| !name.is_empty() && name != "null").unwrap_or_else(|| d.s("failedPage"));
        if !page.is_empty() && page != "null" {
            Text::new(tr("Failed on page {n}").replace("{n}", &page)).show(ui);
        }
        let item = Some(d.s("failedItem")).filter(|i| !i.is_empty()).unwrap_or_else(|| tr("the image"));
        let hints = list("hints");
        for hint in hints.iter().filter_map(|id| hint_text(id)) {
            Text::new(format!("• {}", tr(hint).replace("{name}", &item))).show(ui);
        }
        let warnings = list("warnings");
        for warning in &warnings {
            Text::new(format!("• {warning}")).show(ui);
        }
        Row::new().id_salt("export_details_actions").wrap(true).show(ui, |ui, _| {
            if Button::new(tr("Copy")).id_salt("export_details_copy").show(ui).clicked() {
                let text: Vec<String> = std::iter::once(error.clone()).chain(warnings.iter().cloned()).filter(|t| !t.is_empty()).collect();
                ui.ctx().copy_text(text.join("\n"));
            }
            if d.b("again") {
                if Button::new(tr("Try Again")).id_salt("export_details_again").show(ui).clicked() {
                    run = Some(("app.exportRetry", json!({"id": id})));
                }
                if d.b("options") && Button::new(tr("Export Options…")).id_salt("export_details_options").show(ui).clicked() {
                    run = Some(("app.exportOptions", json!({"id": id})));
                }
                if Button::new(tr("Choose Another Folder…")).id_salt("export_details_folder").show(ui).clicked() {
                    run = Some(("app.exportElsewhere", json!({"id": id})));
                }
            }
            // The repair is a command of its own; without it the hint's text stands alone.
            if hints.iter().any(|h| h == "idml")
                && crate::menus::ui_label("app.exportIdmlRepair").is_some()
                && Button::new(tr("Export to IDML and Reopen")).id_salt("export_details_idml").show(ui).clicked()
            {
                run = Some(("app.exportIdmlRepair", json!({})));
            }
        });
    });
    // Runs once this dialog has closed (`confirm`).
    let (command, params) = run?;
    d.fields.insert("run".into(), json!(command));
    d.fields.insert("runParams".into(), params);
    Some(true)
}

pub(crate) fn confirm(app: &mut DesignApp, d: &Dialog) -> Result<Value, String> {
    match d.id.as_str() {
        QUIT => app.quit_after_exports(d.b("cancelExports")),
        PROGRESS => app.cancel_foreground_export(),
        CLOSE if d.b("cancelExport") => {
            let uid = d.fields.get("uid").and_then(Value::as_u64);
            app.session.cancel_exports(uid);
            // It may have moved in the tab row meanwhile.
            if let Some(at) = app.session.documents().iter().position(|st| Some(st.uid) == uid) {
                crate::menus::close_document_now(app, at);
            }
        }
        DETAILS => {
            let command = d.s("run");
            if !command.is_empty() {
                return app.run(&command, d.fields.get("runParams").cloned().unwrap_or_default());
            }
        }
        _ => {}
    }
    Ok(Value::Null)
}
