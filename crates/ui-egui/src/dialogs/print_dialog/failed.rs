//! Print › a job the print queue didn't take: the message stands above the sections with a button that copies what a user can
//! pass on, and one that saves the job as a PDF instead.

use craft_ui::patterns::form_dialogs::Param;
use craft_ui_widgets::buttons::Button;
use craft_ui_widgets::contract::{Politeness, Props as _, Show as _, ShowContainer as _, announce};
use craft_ui_widgets::layout_components::Row;
use designcraft_engine::cmd::PrintFailure;
use serde_json::{Value, json};

use super::destination;
use crate::DesignApp;
use crate::dialogs::Dialog;
use crate::i18n::tr;

/// The draft's field for the failure: the message, which counts only while the dialog's status says it, and the details.
const FIELD: &str = "_failedJob";

/// The buttons' actions.
const COPY: &str = "copyPrintDetails";
const SAVE: &str = "saveFailedPrintAsPdf";

/// Keeps why the queue didn't take the draft's job; `None` when the print was refused before that.
pub(super) fn note(d: &mut Dialog, failure: Option<PrintFailure>) {
    match failure {
        Some(failure) => {
            d.fields.insert(FIELD.into(), json!({"message": failure.message, "details": failure.details}));
        }
        None => {
            d.fields.remove(FIELD);
        }
    }
}

/// The details of the failure the dialog's status is about.
fn details(d: &Dialog) -> Option<&str> {
    let failed = d.fields.get(FIELD)?;
    let status = d.fields.get("status").and_then(Value::as_str)?;
    (failed["message"].as_str() == Some(status)).then(|| failed["details"].as_str()).flatten()
}

/// Whether the dialog's status is about a job the queue didn't take.
pub(super) fn is_shown(d: &Dialog) -> bool {
    details(d).is_some()
}

/// The buttons under the message.
pub(super) fn row(lang: &str, d: &Dialog) -> Option<Param> {
    details(d)?;
    let (copy, save) = (tr(lang, "Copy details").to_owned(), tr(lang, "Save as PDF\u{2026}").to_owned());
    let buttons = Param::custom("failedJob", "", move |ui, _, row| {
        let shown = Row::new().id_salt("print_failed_job").wrap(true).show(ui, |ui, _| {
            for (label, action) in [(&copy, COPY), (&save, SAVE)] {
                if Button::new(label.clone()).id_salt(action).show(ui).clicked() {
                    row.request_action(action);
                }
            }
        });
        shown.output
    });
    Some(buttons.full_width())
}

/// Runs the action `id` when it is one of the buttons'. The message stays after Copy details.
pub(super) fn act(app: &mut DesignApp, ctx: &egui::Context, d: &mut Dialog, id: &str) -> bool {
    match id {
        COPY => {
            if let Some(details) = details(d) {
                ctx.copy_text(details.to_owned());
                announce(ctx, tr(&app.ui.language, "Details copied").to_owned(), Politeness::Polite);
            }
        }
        SAVE => {
            if let Some(said) = destination::pick_file(app, d) {
                announce(ctx, said, Politeness::Polite);
            }
            ctx.request_repaint();
        }
        _ => return false,
    }
    true
}
