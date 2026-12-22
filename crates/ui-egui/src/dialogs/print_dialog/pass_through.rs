//! Print › Output › Send PDF as is, for a printer that says it takes PDF: DesignCraft leaves the pages alone and the printer
//! does the colour work. The box is in the draft's `passThrough`.
//!
//! The settings it rules out stay in the draft, which shows them at the values the job has, and in the settings a document
//! keeps.

use std::collections::BTreeSet;

use craft_ui::patterns::form_dialogs::{Param, ParamKind};
use designcraft_engine::cmd::print_app_page_keys;
use serde_json::{Value, json};

use super::destination::to_file;
use super::unused;
use crate::dialogs::Dialog;
use crate::i18n::tr;

pub(super) const FIELD: &str = "passThrough";

/// The colour rows, by key.
const COLOR: [&str; 6] = ["colorMode", "printSource", "colorHandling", "printerProfile", "preserveRgb", "preserveCmyk"];
/// The other rows of settings that need DesignCraft to make the pages, by key.
const PAGES: [&str; 9] =
    ["asBitmap", "bitmapResolution", "simulateOverprint", "flip", "negative", "inks", "allSpotsToProcess", "plateResolution", "separationsOutput"];

/// Whether the PDF goes to the printer as it is.
pub(super) fn on(d: &Dialog) -> bool {
    !to_file(d) && d.b(FIELD)
}

/// Whether the chosen printer has said that it takes PDF.
#[cfg(unix)]
fn offered(d: &Dialog) -> bool {
    !to_file(d) && d.print_queue.takes_pdf() == Some(true)
}

/// Only a CUPS queue can be asked.
#[cfg(not(unix))]
fn offered(_: &Dialog) -> bool {
    false
}

/// Ticks the box for a printer that turns out to take PDF, unless it is in `declined`, and takes the choice away with any other
/// printer. Returns whether the box appeared.
pub(super) fn settle(d: &mut Dialog, declined: &BTreeSet<String>) -> bool {
    if to_file(d) {
        return false;
    }
    if !offered(d) {
        d.fields.remove(FIELD);
        return false;
    }
    if d.fields.contains_key(FIELD) {
        return false;
    }
    let printer = d.s("printer");
    d.fields.insert(FIELD.into(), json!(!declined.contains(&printer)));
    true
}

/// Remembers in `declined` that the box was cleared for the draft's printer, or ticked again.
pub(super) fn remember(before: &Dialog, d: &Dialog, declined: &mut BTreeSet<String>) {
    if before.fields.get(FIELD) == d.fields.get(FIELD) {
        return;
    }
    let printer = d.s("printer");
    if d.b(FIELD) {
        declined.remove(&printer);
    } else {
        declined.insert(printer);
    }
}

/// The draft with the settings that are ruled out at the values the job has.
pub(super) fn as_sent(d: &Dialog) -> Dialog {
    let mut d = d.clone();
    if on(&d) {
        for (key, value) in [
            ("colorMode", json!("unchanged")),
            ("grayscale", json!(false)),
            ("printSource", json!("document")),
            ("colorHandling", json!("printer")),
            ("printerProfile", json!("")),
            ("preserveRgb", json!(false)),
            ("preserveCmyk", json!(false)),
            ("asBitmap", json!(false)),
        ] {
            d.fields.insert(key.into(), value);
        }
    }
    d
}

/// The box and what it means, for a printer that takes PDF; nothing is said of any other.
pub(super) fn rows(lang: &str, d: &Dialog) -> Vec<Param> {
    if to_file(d) {
        return Vec::new();
    }
    #[cfg(unix)]
    if d.print_queue.takes_pdf_loading() {
        return vec![Param::content_line("passThroughChecking", tr(lang, "Checking the printer\u{2026}").to_owned())];
    }
    if !offered(d) {
        return Vec::new();
    }
    let note = "This printer takes PDF directly. DesignCraft sends the PDF as made and the printer does the color work.";
    vec![
        Param::new(FIELD, tr(lang, "Send PDF as is (the printer decides colors)").to_owned(), ParamKind::bool(true)),
        Param::content_line("passThroughNote", tr(lang, note).to_owned()),
    ]
}

/// `rows` with the settings that are ruled out disabled.
pub(super) fn dim(lang: &str, d: &Dialog, rows: Vec<Param>) -> Vec<Param> {
    if !on(d) {
        return rows;
    }
    let rows = unused::dim(rows, "printerDecides", tr(lang, "The printer decides colors"), |key| COLOR.contains(&key));
    unused::dim(rows, "sentAsIs", tr(lang, "Not available when the PDF is sent as is"), |key| PAGES.contains(&key))
}

/// Takes the settings that are ruled out from the job `params` and asks for the PDF to be sent as it is.
pub(super) fn trim(params: &mut Value) {
    if let Some(params) = params.as_object_mut() {
        for key in print_app_page_keys() {
            params.remove(key);
        }
        params.insert(FIELD.into(), json!(true));
    }
}

/// What to say through the polite live region when an edit turned `before` into `after`: that the colour settings became fixed
/// or can be changed again.
pub(super) fn announcement(lang: &str, before: &Dialog, after: &Dialog) -> Option<String> {
    let said = match (on(before), on(after)) {
        (false, true) => "Color fixed: the printer decides colors",
        (true, false) => "Color available",
        _ => return None,
    };
    Some(tr(lang, said).to_owned())
}
