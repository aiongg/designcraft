//! Document Setup's page size: the fields, which of them OK sends, and what the user should know about the size.

use super::find_forms::picked;
use super::frame_forms::{field, message, text};
use super::framework::Form;
use super::{Dialog, exact_measure, set_exact_measure, setup_measure, setup_units};
use crate::DesignApp;
use crate::i18n::tr;
use craft_theme::variant::Tone;
use craft_ui_widgets::choice::Segmented;
use craft_ui_widgets::contract::{Bind, Politeness, Props as _, Show as _, ShowContainer as _, Sizing, announce};
use craft_ui_widgets::display::Text;
use craft_ui_widgets::form::FieldGroup;
use designcraft_doc::{LARGE_PAGE_SIDE, MAX_PAGE_SIDE, Page};
use designcraft_geom::units::parse_measure;
use egui::Ui;
use serde_json::{Value, json};

/// The question OK asks before it sends a size over 200 in: the Document Setup draft under another id.
pub(super) const LARGE: &str = "largePageSize";
pub(super) const LARGE_FORM: Form = Form::new(large_alert);

/// Draft fields: a size was chosen from the menu or turned, the question about a large size was answered with Use Size,
/// and whether each notice shows.
const PICKED: &str = "sizePicked";
const ACCEPTED: &str = "largeSizeAccepted";
const LARGE_SHOWN: &str = "_largeShown";
const MIXED_SHOWN: &str = "_mixedShown";

/// Two sizes nearer than this, in points, are the same.
const TOLERANCE: f64 = 1e-4;

/// Fills the draft with the size of the first of `pages`, and whether the others differ from it.
pub(super) fn open(d: &mut Dialog, pages: &[&Page]) {
    let Some(first) = pages.first() else { return };
    for (key, points) in [("width", first.width), ("height", first.height)] {
        set_exact_measure(d, key, points);
        let opened = d.fields.get(&format!("{key}Exact")).cloned().unwrap_or_default();
        d.fields.insert(format!("{key}Opened"), opened);
    }
    let differs = |pg: &&Page| (pg.width - first.width).abs() > TOLERANCE || (pg.height - first.height).abs() > TOLERANCE;
    d.fields.insert("sizesDiffer".into(), json!(pages.iter().any(differs)));
}

/// Whether `points` in the field `key` is another size than the one it opened with, however that was typed.
fn edited(d: &Dialog, key: &str, points: f64) -> bool {
    let Some([shown, exact]) = d.fields.get(&format!("{key}Opened")).and_then(Value::as_array).map(Vec::as_slice) else { return true };
    let read = shown.as_str().and_then(|text| parse_measure(text, setup_units(d)).ok());
    // The text shown is rounded, so the same size typed again is as near to it as to the exact one.
    ![exact.as_f64(), read].into_iter().flatten().any(|opened| (points - opened).abs() <= TOLERANCE)
}

/// The width and height OK sends: a side that was edited, and both once a size was picked. The first field that can't
/// be used is an error that begins with its key.
pub(super) fn sent(d: &Dialog) -> Result<[Option<f64>; 2], String> {
    let side = |key: &str| -> Result<Option<f64>, String> {
        let points = exact_measure(d, key).ok_or_else(|| format!("{key}: not a measure"))?;
        if !d.b(PICKED) && !edited(d, key, points) {
            return Ok(None);
        }
        if points > 0.0 && points <= MAX_PAGE_SIDE { Ok(Some(points)) } else { Err(format!("{key}: page size out of range (0 < size ≤ 216 in)")) }
    };
    Ok([side("width")?, side("height")?])
}

/// Asks about a size over 200 in, once per OK. `true` when the question took the dialog's place.
pub(super) fn asks_about_large(app: &mut DesignApp, d: &Dialog, sent: [Option<f64>; 2]) -> bool {
    let asks = !d.b(ACCEPTED) && sent.into_iter().flatten().any(|side| side > LARGE_PAGE_SIDE);
    if asks {
        let mut question = d.clone();
        question.id = LARGE.into();
        app.ui.dialog = Some(question);
    }
    asks
}

fn large_alert(app: &mut DesignApp, ui: &mut Ui, _: &mut Dialog) -> Option<bool> {
    let question = "This page size is larger than 200 by 200 inches. Pages this large may not print or export correctly. Use it anyway?";
    Text::new(tr(&app.ui.language, question).to_string()).sizing(Sizing::FillWidth).show(ui);
    None
}

/// Document Setup again after the question: `accepted` to run its OK with the large size, else to be corrected.
pub(super) fn after_question(mut d: Dialog, accepted: bool) -> Dialog {
    d.id = "documentSetup".into();
    if accepted {
        d.fields.insert(ACCEPTED.into(), json!(true));
    } else {
        forget_attempt(&mut d);
    }
    d
}

/// What belonged to one attempt only: the Adjust Layout button and the answer about a large size.
pub(super) fn forget_attempt(d: &mut Dialog) {
    d.fields.remove("adjustLayout");
    d.fields.remove(ACCEPTED);
}

/// Shows a picked or turned size.
fn set_size(d: &mut Dialog, width: f64, height: f64) {
    set_exact_measure(d, "width", width);
    set_exact_measure(d, "height", height);
    d.fields.insert(PICKED.into(), json!(true));
}

/// Page Size, Width, Height and Orientation, with why a size was refused under its field.
pub(super) fn fields(ui: &mut Ui, d: &mut Dialog, lang: &str) {
    let (width, height) = (setup_measure(d, "width").unwrap_or(612.0), setup_measure(d, "height").unwrap_or(792.0));
    let presets: Vec<(String, String)> = designcraft_doc::build::PRESETS.iter().map(|p| (p.name.to_owned(), tr(lang, p.name).to_string())).collect();
    let near = |a: f64, b: f64| (a - b).abs() < 0.5;
    let current = designcraft_doc::build::PRESETS
        .iter()
        .find(|p| (near(p.width, width) && near(p.height, height)) || (near(p.width, height) && near(p.height, width)))
        .map_or_else(|| tr(lang, "Custom").to_string(), |p| p.name.to_owned());
    let now = if height >= width { "portrait" } else { "landscape" };
    let caption = |s: &str| tr(lang, s).to_string();
    FieldGroup::new(caption("Page Size:")).id_salt("document_setup_size").show(ui, |ui, _| {
        field(ui, &caption("Page Size:"), "preset", |ui| {
            // Picking the size shown counts: it sets pages of other sizes to it.
            if let Some(name) = picked(ui, "preset", &caption("Page Size:"), &current, &presets, false)
                && let Some(p) = designcraft_doc::build::PRESETS.iter().find(|p| p.name == name)
            {
                // The orientation stays.
                let (long, short) = (p.width.max(p.height), p.width.min(p.height));
                let (w, h) = if width > height { (long, short) } else { (p.width, p.height) };
                set_size(d, w, h);
            }
        });
        for (label, key) in [("Width:", "width"), ("Height:", "height")] {
            field(ui, &caption(label), key, |ui| {
                text(ui, d, key, &caption(label), true);
            });
            if let Some(reason) = d.s("error").strip_prefix(key).and_then(|rest| rest.strip_prefix(": ")) {
                refusal(ui, tr(lang, reason));
            }
        }
        field(ui, &caption("Orientation:"), "orientation", |ui| {
            let entries = super::document_forms::orientation_entries(lang);
            let out =
                Segmented::new(caption("Orientation:"), Bind::given(now.to_owned()), &entries).id_salt("document_setup_orientation").show(ui);
            if out.events.committed().is_some_and(|next| next != now) {
                turn(d);
            }
        });
    });
    let differ = d.b("sizesDiffer");
    notice(ui, d, MIXED_SHOWN, differ, tr(lang, "Pages have different sizes. Sending a size sets all pages to it."));
    let large = ["width", "height"].iter().any(|key| setup_measure(d, key).is_some_and(|side| side > LARGE_PAGE_SIDE));
    notice(ui, d, LARGE_SHOWN, large, tr(lang, crate::layout_report::LARGE_PAGE));
}

/// Swaps the sides. Texts that are no measures swap as they are.
fn turn(d: &mut Dialog) {
    if let (Some(w), Some(h)) = (exact_measure(d, "width"), exact_measure(d, "height")) {
        set_size(d, h, w);
    } else {
        let (w, h) = (d.s("width"), d.s("height"));
        d.fields.insert("width".into(), json!(h));
        d.fields.insert("height".into(), json!(w));
    }
}

/// A line under the form that says why OK was refused.
pub(super) fn refusal(ui: &mut Ui, reason: &str) {
    Text::new(reason.to_owned()).tone(Tone::Bad).sizing(Sizing::FillWidth).show(ui);
}

/// The reason of the draft that belongs to no field shown by [`fields`].
pub(super) fn other_error(d: &Dialog) -> Option<String> {
    Some(d.s("error")).filter(|e| !e.is_empty() && !e.starts_with("width: ") && !e.starts_with("height: "))
}

/// `line` while `on`, said aloud when it appears; the draft field `shown` remembers that it did.
fn notice(ui: &mut Ui, d: &mut Dialog, shown: &str, on: bool, line: &str) {
    if on {
        message(ui, line);
    }
    if on == d.b(shown) || ui.is_sizing_pass() || craft_ui_widgets::runtime::measure::active(ui.ctx()) {
        return;
    }
    d.fields.insert(shown.into(), json!(on));
    if on {
        announce(ui.ctx(), line.to_owned(), Politeness::Polite);
    }
}
