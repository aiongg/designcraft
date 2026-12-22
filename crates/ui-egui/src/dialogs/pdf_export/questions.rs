//! The two questions of an export: the passwords typed again, before it, and whether to write a file that misses its
//! standard, after it.

use craft_ui_widgets::contract::{Bind, Politeness, Props as _, Scroll, Show as _, ShowContainer as _, Sizing, announce};
use craft_ui_widgets::display::Text;
use craft_ui_widgets::form::{Field, FieldGroup};
use craft_ui_widgets::layout_components::Stack;
use craft_ui_widgets::runtime::focus::FocusRequest;
use craft_ui_widgets::text::TextField;
use craft_theme::variant::Tone;
use egui::Ui;
use serde_json::{Value, json};

use super::model::{CONFIRMED, PASSWORDS, typed_passwords};
use crate::DesignApp;
use crate::dialogs::Dialog;
use crate::dialogs::framework::Form;
use crate::export_jobs::ExportRequest;
use crate::i18n::tr;

/// The dialog that asks for the passwords again, over Export PDF.
pub(in crate::dialogs) const PASSWORDS_ID: &str = "pdfPasswords";
pub(in crate::dialogs) const PASSWORDS_FORM: Form = Form::new(passwords).width(420.0).fixed_size();

/// The question about a file that misses its standard.
pub(in crate::dialogs) const STANDARD_ID: &str = "pdfStandard";
pub(in crate::dialogs) const STANDARD_FORM: Form = Form::new(standard).width(520.0);

/// Set when the passwords didn't match, until the form has said so.
const MISMATCH: &str = "mismatch";

/// How much of the problems shows before they scroll, in points.
const ISSUES_HEIGHT: f32 = 240.0;

/// The export that waits for the answer. It holds the passwords in its parameters, so it lives in the question's
/// [`Dialog`] and goes with it, and its `Debug` says nothing.
#[derive(Clone)]
pub(in crate::dialogs) struct HeldExport {
    pub request: ExportRequest,
    pub path: String,
    pub document: u64,
}

impl std::fmt::Debug for HeldExport {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("HeldExport")
    }
}

/// The field a password is typed in again.
fn again(key: &str) -> String {
    format!("{key}Again")
}

/// Asks for the passwords of `d` again.
pub(super) fn ask_passwords(app: &mut DesignApp, d: Dialog) -> Result<Value, String> {
    let mut asked = Dialog::new(PASSWORDS_ID, json!({}));
    asked.under = Some(Box::new(d));
    app.ui.dialog = Some(asked);
    Ok(Value::Null)
}

fn passwords(app: &mut DesignApp, ui: &mut Ui, d: &mut Dialog) -> Option<bool> {
    let lang = app.ui.language.clone();
    let typed: Vec<&str> = PASSWORDS.into_iter().filter(|key| d.under.as_ref().is_some_and(|under| !under.s(key).is_empty())).collect();
    let drawn = !(ui.is_sizing_pass() || craft_ui_widgets::runtime::measure::active(ui.ctx()));
    let mismatch = d.b(MISMATCH);
    if drawn && mismatch {
        d.fields.remove(MISMATCH);
        announce(ui.ctx(), d.s("status"), Politeness::Assertive);
    }
    Stack::new().id_salt("pdf_passwords").fill_width().show(ui, |ui, _| {
        Text::new(tr(&lang, "Type each password again to confirm it.").to_owned()).sizing(Sizing::FillWidth).show(ui);
        FieldGroup::new(tr(&lang, "Passwords").to_owned()).id_salt("pdf_passwords_fields").show(ui, |ui, _| {
            for (at, key) in typed.iter().enumerate() {
                let label = tr(&lang, if *key == "openPassword" { "Document Open Password:" } else { "Permissions Password:" }).to_owned();
                let field = again(key);
                Field::new(label.clone()).id_salt(("pdf_password", at)).show(ui, |ui, _| {
                    let mut text = TextField::new(label.clone(), Bind::given(d.s(&field))).id_salt(("pdf_password_text", at)).masked();
                    if mismatch && at == 0 {
                        text = text.request_focus(FocusRequest::Take);
                    }
                    if let Some(next) = text.show(ui).events.landed().filter(|next| **next != d.s(&field)).cloned() {
                        d.fields.insert(field.clone(), json!(next));
                        d.fields.remove("status");
                    }
                });
            }
        });
        let status = d.s("status");
        if !status.is_empty() {
            Text::new(status).tone(Tone::Bad).sizing(Sizing::FillWidth).show(ui);
        }
    });
    None
}

/// OK: the export goes on when every password was typed the same again. Otherwise the dialog stays, empty, and says so.
pub(in crate::dialogs) fn confirm_passwords(app: &mut DesignApp, mut d: Dialog) -> Result<Value, String> {
    let Some(mut under) = d.under.take() else { return Ok(Value::Null) };
    if PASSWORDS.iter().any(|key| under.s(key) != d.s(&again(key))) {
        let message = tr(&app.ui.language, "The passwords don't match.").to_owned();
        let mut asked = Dialog::new(PASSWORDS_ID, json!({"status": message, MISMATCH: true}));
        asked.under = Some(under);
        app.ui.dialog = Some(asked);
        return Err(message);
    }
    if let Some(typed) = typed_passwords(&under) {
        under.fields.insert(CONFIRMED.into(), typed);
    }
    super::confirm(app, *under)
}

/// Asks whether to write the file of `held` although it misses its standard. A dialog opened meanwhile (an export runs
/// in the background) comes back after the answer.
pub(super) fn ask_standard(app: &mut DesignApp, held: HeldExport, result: &Value) {
    let standard = held.request.params["standard"].as_str().and_then(designcraft_engine::separations::Standard::parse).unwrap_or_default();
    let mut asked = Dialog::new(STANDARD_ID, json!({"standard": standard.label(), "issues": result["standardIssues"]}));
    asked.held_export = Some(Box::new(held));
    asked.under = app.ui.dialog.take().map(Box::new);
    app.ui.dialog = Some(asked);
}

fn standard(app: &mut DesignApp, ui: &mut Ui, d: &mut Dialog) -> Option<bool> {
    let lang = app.ui.language.as_str();
    let issues: Vec<&str> = d.fields.get("issues").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).collect();
    Stack::new().id_salt("pdf_standard").fill_width().show(ui, |ui, _| {
        let text = tr(lang, "The file doesn't meet {standard}. Nothing has been written yet. {n} problems:");
        Text::new(text.replace("{standard}", &d.s("standard")).replace("{n}", &issues.len().to_string())).sizing(Sizing::FillWidth).show(ui);
        Stack::new().id_salt("pdf_standard_issues").fill_width().scroll(Scroll::vertical()).room_height(ISSUES_HEIGHT).show(ui, |ui, _| {
            for issue in &issues {
                Text::new((*issue).to_owned()).sizing(Sizing::FillWidth).show(ui);
            }
        });
    });
    None
}

/// Create Non-Compliant File: the same export again, which now writes the file with the problems as warnings.
pub(in crate::dialogs) fn confirm_standard(app: &mut DesignApp, mut d: Dialog) -> Result<Value, String> {
    app.ui.dialog = d.under.take().map(|under| *under);
    let Some(held) = d.held_export.take() else { return Ok(Value::Null) };
    let HeldExport { mut request, path, document } = *held;
    request.params["onStandardFailure"] = json!("warn");
    app.start_export(request, path, document)
}
