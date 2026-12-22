//! What the Export PDF and Print dialogs say of a job's inks: transparency over spot colors, around which a white box can
//! print, the Paper swatch (Print), and Export PDF's Simulate Overprint. The notes come from the document each time and
//! are never stored, so they go with their cause.

use std::hash::{DefaultHasher, Hash, Hasher};

use craft_ui_widgets::choice::Checkbox;
use craft_ui_widgets::contract::{Bind, Politeness, Props as _, announce};
use designcraft_engine::cmd::{InkNotes, export_ink_notes, simulate_note};
use serde_json::Value;

use crate::DesignApp;
use crate::i18n::tr;

/// Said of a job when a note about it goes.
const REMOVED: &str = "Note removed";

/// What Simulate Overprint does to an export while it is on. `active`: the export is of the active document, whose spot
/// inks are then named; a book's or a preset's aren't known here.
pub(super) fn simulate_notes(app: &DesignApp, active: bool) -> [String; 2] {
    let lang = app.ui.language.as_str();
    let doc = app.session.active().map(|st| &st.doc).filter(|_| active);
    let spots = doc.and_then(|doc| simulate_note(doc, |text| tr(lang, text).to_owned()));
    [
        tr(lang, "Pages are written as pictures, without links, bookmarks, form fields, tags and PDF layers.").to_owned(),
        spots.unwrap_or_else(|| tr(lang, "Do not use this for separations or final production.").to_owned()),
    ]
}

/// The Simulate Overprint box of Print. `says` is what stands under it, so that a screen reader reads it with
/// the box; empty when nothing does.
pub(super) fn simulate_overprint_box(lang: &str, on: bool, says: &str) -> Checkbox<'static> {
    let row = Checkbox::new(Bind::given(on)).label(tr(lang, "Simulate Overprint").to_owned()).id_salt("simulate_overprint");
    if says.is_empty() { row } else { row.description(says.to_owned()) }
}

/// What was last worked out of an export, and in which pass its dialog last showed it. Only a hash of what it was worked
/// out of is kept: the parameters can hold passwords.
#[derive(Clone)]
struct Shown {
    of: u64,
    notes: InkNotes,
    pass: u64,
}

/// The note about transparency over spot colors for an export of the active document with the `file.exportPdf` params `p`.
/// Call it in each pass that shows it: a change is announced. Params the command refuses, as while a value is typed,
/// leave the note as it was.
pub(super) fn spot_transparency_note(app: &DesignApp, ctx: &egui::Context, p: &Value) -> Option<String> {
    let st = app.session.active()?;
    let id = egui::Id::unique("export_pdf_ink_notes");
    let pass = ctx.cumulative_pass_nr();
    // What an earlier dialog showed is no change of this one.
    let before = ctx.data(|data| data.get_temp::<Shown>(id)).filter(|shown| pass.saturating_sub(shown.pass) <= 2);
    let mut hasher = DefaultHasher::new();
    (st.uid, st.identity_epoch, st.revision, p.to_string()).hash(&mut hasher);
    let of = hasher.finish();
    let notes = match &before {
        Some(shown) if shown.of == of => shown.notes,
        _ => export_ink_notes(&app.session, p).unwrap_or_else(|_| before.as_ref().map(|shown| shown.notes).unwrap_or_default()),
    };
    let lang = app.ui.language.as_str();
    if let Some(said) = before.and_then(|shown| change(lang, shown.notes, notes)) {
        announce(ctx, said, Politeness::Polite);
    }
    ctx.data_mut(|data| data.insert_temp(id, Shown { of, notes, pass }));
    spot_text(lang, notes)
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
