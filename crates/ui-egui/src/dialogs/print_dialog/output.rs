//! Print › Output: the colours the pages print in, separations and film, traps, how images are compressed, the PDF standard
//! and the flattener; for a file the PDF preset, and for a printer that takes PDF whether it gets it as it is.

use craft_ui::patterns::form_dialogs::{Param, ParamKind};
use serde_json::{Value, json};

use super::host::choice;
use super::{
    SectionSpec, color, image_quality, ink_notes, pass_through, pdf_preset, preset_editor, print_choice, scope, seed_field, separations, trapping,
};
use crate::DesignApp;
use crate::dialogs::Dialog;
use crate::dialogs::export_forms::has_spread_overrides;
use crate::flattener_choice;

pub(super) const SECTION: SectionSpec = SectionSpec {
    keys: &[
        "colorMode",
        "grayscale",
        "textAsBlack",
        "standard",
        "flatten",
        "ignoreSpreadOverrides",
        "spotOverlapsToProcess",
        separations::KEYS[0],
        separations::KEYS[1],
        separations::KEYS[2],
        separations::KEYS[3],
        separations::KEYS[4],
        separations::KEYS[5],
        separations::KEYS[6],
        separations::KEYS[7],
        trapping::KEY,
        image_quality::KEY,
        pass_through::FIELD,
    ],
    seed,
    params,
    check: |d| color::output_check(d).or_else(|| separations::check(d)).or_else(|| image_quality::check(d)),
    action: |app, d, id| {
        ink_notes::action(d, id);
        separations::action(app, d, id);
    },
    announcement: |lang, before, after| {
        pass_through::announcement(lang, before, after)
            .or_else(|| separations::announcement(lang, before, after))
            .or_else(|| trapping::announcement(lang, before, after))
            .or_else(|| image_quality::announcement(lang, before, after))
    },
    ..SectionSpec::new("output", "Output", rows)
};

fn rows(app: &mut DesignApp, d: &Dialog) -> Vec<Param> {
    let mut rows = pdf_preset::rows(app, d);
    rows.extend(color::output_rows(app, d));
    rows.extend(separations::rows(&app.ui.language, d));
    rows.extend(trapping::rows(app, d));
    let lang = app.ui.language.as_str();
    rows.extend(ink_notes::rows(lang, d));
    rows.extend(pass_through::rows(lang, d));
    rows.extend(image_quality::rows(lang, d));
    let tr = |s: &str| crate::i18n::tr(lang, s).to_owned();
    let standards = [("none", "None"), ("x1a", "PDF/X-1a:2003"), ("x4", "PDF/X-4"), ("a2b", "PDF/A-2b")];
    let mut standard = Param::new("standard", tr("Standard:"), choice(lang, &standards, ParamKind::choice));
    let mut note = None;
    if color::proof(d) {
        for (id, _) in standards.into_iter().skip(1) {
            standard = standard.disabled_option(id, tr(color::NO_STANDARD));
        }
        note = Some(Param::content_line("standardNote", tr(color::NO_STANDARD)));
    }
    rows.push(standard);
    rows.extend(note);
    let flatteners = flattener_choice::rows_for(app, d.fields.get("flatten")).into_iter().map(|(value, caption)| (value, caption.into())).collect();
    rows.push(Param::new("flatten", tr("Transparency Flattener:"), ParamKind::choice(flatteners, None)));
    rows.extend(flattener_note(app, d).map(|text| Param::content_line("flattenNote", text)));
    let ignore = Param::new("ignoreSpreadOverrides", tr("Ignore Spread Overrides"), ParamKind::bool(false));
    // A book's documents are not read for this, and a preset is for any document.
    if scope::is_book(d) || d.id == preset_editor::ID || has_spread_overrides(app) {
        rows.push(ignore);
    } else {
        rows.extend([ignore.disabled(), Param::content_line("overridesNote", tr("No spread has a flattening override."))]);
    }
    rows.push(Param::new("spotOverlapsToProcess", tr("Convert spot color overlaps to process"), ParamKind::bool(false)));
    rows.extend(separations::placed_notes(lang, d));
    rows
}

/// What the flattener chosen means for the pages to print, while the section shows: finding out takes time.
fn flattener_note(app: &DesignApp, d: &Dialog) -> Option<String> {
    let ctx = app.egui_ctx.as_ref().filter(|_| d.s("section") == SECTION.id)?;
    super::document(app, d)?;
    let pages = if d.s("range") == "range" { d.s("pages") } else { "all".to_owned() };
    let numbering = crate::dialogs::typed_page_numbering(app);
    let transparency = || flattener_choice::pages_have_transparency(app, ctx, &pages, numbering);
    flattener_choice::note(&app.ui.language, &d.s("standard"), None, &d.s("flatten"), transparency)
}

fn seed(d: &mut Dialog, p: &Value) {
    color::output_seed(d, p);
    separations::seed(d, p);
    trapping::seed(d, p);
    image_quality::seed(d, p);
    // Every value but a name prints without a standard.
    if let Some(standard) = p.get("standard").filter(|v| !v.is_null()) {
        let name = standard.as_str().filter(|name| !name.trim().is_empty()).unwrap_or("none");
        d.fields.insert("standard".into(), json!(name));
    }
    match p.get("flatten") {
        Some(Value::Bool(false)) => {
            d.fields.insert("flatten".into(), json!(""));
        }
        _ => seed_field(d, p, "flatten"),
    }
    seed_field(d, p, "ignoreSpreadOverrides");
    seed_field(d, p, "spotOverlapsToProcess");
}

fn params(d: &Dialog, p: &mut Value) {
    color::output_params(d, p);
    separations::params(d, p);
    trapping::params(d, p);
    image_quality::params(d, p);
    p["standard"] = print_choice(d, "standard", json!("none"));
    p["flatten"] = print_choice(d, "flatten", json!(false));
    p["ignoreSpreadOverrides"] = print_choice(d, "ignoreSpreadOverrides", json!(false));
    p["spotOverlapsToProcess"] = print_choice(d, "spotOverlapsToProcess", json!(false));
}
