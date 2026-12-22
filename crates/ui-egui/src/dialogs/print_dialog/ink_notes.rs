//! Print › Output: the notes about transparency over spot colors and about the Paper swatch, with a button that prints
//! the pages as bitmaps.

use craft_ui::patterns::form_dialogs::Param;
use designcraft_engine::cmd::{InkNotes, PAPER_NOTE, print_ink_notes};
use serde_json::{Value, json};

use super::{job_params, output, pass_through, print_choice};
use crate::DesignApp;
use crate::dialogs::{Dialog, ink_notes};
use crate::i18n::tr;

/// What was worked out of the job last, and of which document and parameters.
const NOTES: &str = "_inkNotes";

/// The button of the note about the Paper swatch.
const AS_BITMAP: &str = "printAsBitmap";

fn notes(d: &Dialog) -> Option<InkNotes> {
    let held = d.fields.get(NOTES)?;
    Some(InkNotes { spot_objects: held["spots"].as_u64().and_then(|n| usize::try_from(n).ok())?, paper: held["paper"].as_bool()? })
}

/// Works the notes out while Output shows, when the job or the document changed. Returns what to say through the polite
/// live region. Settings the job would be refused for, as while a value is typed, leave the notes as they were.
pub(super) fn settle(app: &DesignApp, d: &mut Dialog) -> Option<String> {
    if d.s("section") != output::SECTION.id {
        return None;
    }
    let st = super::document(app, d)?;
    let params = job_params(app, d);
    let of = json!(format!("{:?} {:?} {params}", st.uid, st.revision));
    if d.fields.get(NOTES).is_some_and(|held| held["of"] == of) {
        return None;
    }
    let before = notes(d);
    let now = print_ink_notes(&app.session, &params).unwrap_or(before.unwrap_or_default());
    d.fields.insert(NOTES.into(), json!({"of": of, "spots": now.spot_objects, "paper": now.paper}));
    ink_notes::change(&app.ui.language, before?, now)
}

pub(super) fn rows(lang: &str, d: &Dialog) -> Vec<Param> {
    let Some(notes) = notes(d) else { return Vec::new() };
    let mut rows = Vec::new();
    rows.extend(ink_notes::spot_text(lang, notes).map(|text| Param::content_line("spotTransparencyNote", text)));
    if notes.paper {
        let text = format!("{} {}", tr(lang, "Note:"), tr(lang, PAPER_NOTE));
        rows.push(Param::content_line("paperNote", text));
        // Composite CMYK pages can't be bitmaps, nor can a PDF sent as it is.
        if !pass_through::on(d) && print_choice(d, "colorMode", json!("unchanged")) != "cmyk" {
            let advice = "If a printer driver prints the Paper swatch with a box or in the wrong color, print pages as bitmaps.";
            rows.push(Param::content_line("paperBitmap", tr(lang, advice).to_owned()).action(AS_BITMAP, tr(lang, "Print as Bitmap").to_owned()));
        }
    }
    rows
}

pub(super) fn action(d: &mut Dialog, id: &str) {
    if id == AS_BITMAP {
        d.fields.insert("asBitmap".into(), Value::Bool(true));
    }
}
