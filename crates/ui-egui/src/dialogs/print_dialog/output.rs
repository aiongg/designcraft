//! Print › Output: the colours the pages print in, separations and film, traps, the PDF standard and the flattener.

use craft_ui::patterns::form_dialogs::{Param, ParamKind};
use serde_json::{Value, json};

use super::host::choice;
use super::{SectionSpec, color, ink_notes, print_choice, seed_field, separations, trapping};
use crate::DesignApp;
use crate::dialogs::Dialog;

pub(super) const SECTION: SectionSpec = SectionSpec {
    keys: &[
        "colorMode",
        "grayscale",
        "textAsBlack",
        "standard",
        "flatten",
        separations::KEYS[0],
        separations::KEYS[1],
        separations::KEYS[2],
        separations::KEYS[3],
        separations::KEYS[4],
        separations::KEYS[5],
        separations::KEYS[6],
        separations::KEYS[7],
        trapping::KEY,
    ],
    seed,
    params,
    check: |d| color::output_check(d).or_else(|| separations::check(d)),
    action: |app, d, id| {
        ink_notes::action(d, id);
        separations::action(app, d, id);
    },
    announcement: |lang, before, after| {
        separations::announcement(lang, before, after).or_else(|| trapping::announcement(lang, before, after))
    },
    ..SectionSpec::new("output", "Output", rows)
};

fn rows(app: &mut DesignApp, d: &Dialog) -> Vec<Param> {
    let mut rows = color::output_rows(app, d);
    rows.extend(separations::rows(&app.ui.language, d));
    rows.extend(trapping::rows(app, d));
    let lang = app.ui.language.as_str();
    rows.extend(ink_notes::rows(lang, d));
    let tr = |s: &str| crate::i18n::tr(lang, s).to_owned();
    let standards = [("none", "None"), ("x1a", "PDF/X-1a:2003"), ("x4", "PDF/X-4")];
    let mut standard = Param::new("standard", tr("Standard:"), choice(lang, &standards, ParamKind::choice));
    let mut note = None;
    if color::proof(d) {
        for (id, _) in standards.into_iter().skip(1) {
            standard = standard.disabled_option(id, tr(color::NO_STANDARD));
        }
        note = Some(Param::content_line("standardNote", tr(color::NO_STANDARD)));
    }
    let flatteners = [("", "None"), ("high", "High Resolution"), ("medium", "Medium Resolution"), ("low", "Low Resolution")];
    rows.push(standard);
    rows.extend(note);
    rows.push(Param::new("flatten", tr("Transparency Flattener:"), choice(lang, &flatteners, ParamKind::choice)));
    rows.extend(separations::placed_notes(lang, d));
    rows
}

fn seed(d: &mut Dialog, p: &Value) {
    color::output_seed(d, p);
    separations::seed(d, p);
    trapping::seed(d, p);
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
}

fn params(d: &Dialog, p: &mut Value) {
    color::output_params(d, p);
    separations::params(d, p);
    trapping::params(d, p);
    p["standard"] = print_choice(d, "standard", json!("none"));
    p["flatten"] = print_choice(d, "flatten", json!(false));
}
