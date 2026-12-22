//! What the Export PDF and Print dialogs say of a job's inks: transparency over spot colors, around which a white box can
//! print, the Paper swatch (Print), and Export PDF's Simulate Overprint. The notes come from the document each time and
//! are never stored, so they go with their cause.

use craft_ui_widgets::choice::Checkbox;
use craft_ui_widgets::contract::{Bind, Politeness, Props as _, Show as _, Sizing, announce};
use craft_ui_widgets::display::{Shade, Text};
use designcraft_engine::cmd::{InkNotes, export_ink_notes, simulate_note, simulate_overprint_ruled_out};
use egui::Ui;
use serde_json::{Value, json};

use super::{Dialog, page_numbering_param, pdf_export_pages, pdf_export_params};
use crate::DesignApp;
use crate::i18n::tr;

/// The draft's field and the `file.exportPdf` key of Simulate Overprint.
const SIMULATE: &str = "simulateOverprint";

/// Said of a job when a note about it goes.
const REMOVED: &str = "Note removed";

/// The rows of Export PDF's Output group: Simulate Overprint, then the note about transparency over spot colors.
pub(super) fn export_rows(app: &DesignApp, ui: &mut Ui, d: &mut Dialog) {
    let p = pdf_export_params(d);
    simulate_overprint_row(app, ui, d, &p);
    // The box may have been switched just now.
    let mut p = pdf_export_params(d);
    if let Some(pages) = pdf_export_pages(d) {
        p["pages"] = json!(pages);
    }
    p["pageNumbering"] = page_numbering_param(app);
    spot_transparency_note(app, ui, d, &p);
}

/// Adds Simulate Overprint to the `file.exportPdf` params `p` of the draft, unless they rule it out: the draft keeps the
/// choice for when they don't.
pub(super) fn export_params(d: &Dialog, p: &mut Value) {
    if d.b(SIMULATE) && simulate_overprint_ruled_out(p).is_none() {
        p[SIMULATE] = json!(true);
    }
}

/// The Simulate Overprint box, with why the other settings `p` rule it out, or while it is on what it does.
pub(super) fn simulate_overprint_row(app: &DesignApp, ui: &mut Ui, d: &mut Dialog, p: &Value) {
    let lang = app.ui.language.as_str();
    let ruled_out = simulate_overprint_ruled_out(p);
    let on = d.b(SIMULATE) && ruled_out.is_none();
    let mut says = Vec::new();
    if let Some(why) = ruled_out {
        says.push(tr(lang, why.reason).to_owned());
    } else if on {
        says.push(tr(lang, "Pages are written as pictures, without links, bookmarks, form fields and tags.").to_owned());
        // A book's inks are those of its documents, not of the one that is open.
        let doc = app.session.active().map(|st| &st.doc).filter(|_| !d.b("book"));
        let spots = doc.and_then(|doc| simulate_note(doc, |text| tr(lang, text).to_owned()));
        says.push(spots.unwrap_or_else(|| tr(lang, "Do not use this for separations or final production.").to_owned()));
    }
    let out = simulate_overprint_box(lang, on, &says.join(" ")).enabled(ruled_out.is_none()).show(ui);
    if let Some(next) = out.events.committed().copied().filter(|next| *next != on) {
        d.fields.insert(SIMULATE.into(), json!(next));
    }
    for (at, line) in says.into_iter().enumerate() {
        note(ui, ("pdf_export_simulate_overprint_note", at), line);
    }
}

/// The Simulate Overprint box of Export PDF and Print. `says` is what stands under it, so that a screen reader reads it with
/// the box; empty when nothing does.
pub(super) fn simulate_overprint_box(lang: &str, on: bool, says: &str) -> Checkbox<'static> {
    let row = Checkbox::new(Bind::given(on)).label(tr(lang, "Simulate Overprint").to_owned()).id_salt("simulate_overprint");
    if says.is_empty() { row } else { row.description(says.to_owned()) }
}

/// What was last worked out of an export, and in which pass its dialog last showed it.
#[derive(Clone)]
struct Shown {
    of: String,
    notes: InkNotes,
    pass: u64,
}

/// The note about transparency over spot colors, for an export with the params `p`. A change is announced. Params the
/// command refuses, as while a value is typed, leave the note as it was.
pub(super) fn spot_transparency_note(app: &DesignApp, ui: &mut Ui, d: &Dialog, p: &Value) {
    let Some(st) = app.session.active().filter(|_| !d.b("book")) else { return };
    let id = egui::Id::unique("export_pdf_ink_notes");
    let pass = ui.ctx().cumulative_pass_nr();
    // What an earlier dialog showed is no change of this one.
    let before = ui.ctx().data(|data| data.get_temp::<Shown>(id)).filter(|shown| pass.saturating_sub(shown.pass) <= 2);
    let of = format!("{:?} {:?} {p}", st.uid, st.revision);
    let notes = match &before {
        Some(shown) if shown.of == of => shown.notes,
        _ => export_ink_notes(&app.session, p).unwrap_or_else(|_| before.as_ref().map(|shown| shown.notes).unwrap_or_default()),
    };
    let lang = app.ui.language.as_str();
    if let Some(said) = before.and_then(|shown| change(lang, shown.notes, notes)) {
        announce(ui.ctx(), said, Politeness::Polite);
    }
    ui.ctx().data_mut(|data| data.insert_temp(id, Shown { of, notes, pass }));
    if let Some(text) = spot_text(lang, notes) {
        note(ui, ("pdf_export_spot_transparency", 0), text);
    }
}

/// A muted line that wraps in the dialog's width.
fn note(ui: &mut Ui, salt: (&'static str, usize), text: String) {
    ui.push_id(salt, |ui| Text::new(text).shade(Shade::Muted).sizing(Sizing::FillWidth).show(ui));
}

fn counted(lang: &str, objects: usize) -> String {
    match objects {
        1 => tr(lang, "Note: 1 object combines transparency with spot colors.").to_owned(),
        count => tr(lang, "Note: {count} objects combine transparency with spot colors.").replace("{count}", &count.to_string()),
    }
}

/// The note about transparency over spot colors, when there is a reason for it.
pub(super) fn spot_text(lang: &str, notes: InkNotes) -> Option<String> {
    const ADVICE: &str = "A white box can show around such objects when printed. Turn on overprint for them, avoid spot colors under transparency, ask your service provider to enable overprint in the RIP, or use Simulate Overprint.";
    (notes.spot_objects > 0).then(|| format!("{} {}", counted(lang, notes.spot_objects), tr(lang, ADVICE)))
}

/// What to say through the polite live region when the notes of a job turned from `before` into `after`.
pub(super) fn change(lang: &str, before: InkNotes, after: InkNotes) -> Option<String> {
    let paper = || tr(lang, "Note: the Paper swatch prints as unprinted paper").to_owned();
    let mut said = Vec::new();
    if after.spot_objects > 0 && after.spot_objects != before.spot_objects {
        said.push(counted(lang, after.spot_objects));
    }
    if after.paper && !before.paper {
        said.push(paper());
    }
    if said.is_empty() && ((before.spot_objects > 0 && after.spot_objects == 0) || (before.paper && !after.paper)) {
        said.push(tr(lang, REMOVED).to_owned());
    }
    (!said.is_empty()).then(|| said.join(" "))
}

#[cfg(test)]
#[path = "ink_notes_tests.rs"]
mod tests;
