//! Print › Output: the colours the pages print in, separations and film, and the PDF standard.

use craft_ui::patterns::form_dialogs::{Param, ParamKind};
use serde_json::{Value, json};

use super::host::choice;
use super::{SectionSpec, color, print_choice, separations};
use crate::DesignApp;
use crate::dialogs::Dialog;

pub(super) const SECTION: SectionSpec = SectionSpec {
    keys: &[
        "colorMode",
        "grayscale",
        "textAsBlack",
        "standard",
        separations::KEYS[0],
        separations::KEYS[1],
        separations::KEYS[2],
        separations::KEYS[3],
        separations::KEYS[4],
        separations::KEYS[5],
        separations::KEYS[6],
    ],
    seed,
    params,
    check: |d| color::output_check(d).or_else(|| separations::check(d)),
    action: separations::action,
    announcement: separations::announcement,
    ..SectionSpec::new("output", "Output", rows)
};

fn rows(app: &mut DesignApp, d: &Dialog) -> Vec<Param> {
    let mut rows = color::output_rows(app, d);
    let lang = app.ui.language.as_str();
    rows.extend(separations::rows(lang, d));
    let standards = [("none", "None"), ("x1a", "PDF/X-1a:2003"), ("x4", "PDF/X-4"), ("a2b", "PDF/A-2b")];
    rows.push(Param::new("standard", crate::i18n::tr(lang, "Standard:").to_owned(), choice(lang, &standards, ParamKind::choice)));
    rows
}

fn seed(d: &mut Dialog, p: &Value) {
    color::output_seed(d, p);
    separations::seed(d, p);
    // Every value but a name prints without a standard.
    if let Some(standard) = p.get("standard").filter(|v| !v.is_null()) {
        let name = standard.as_str().filter(|name| !name.trim().is_empty()).unwrap_or("none");
        d.fields.insert("standard".into(), json!(name));
    }
}

fn params(d: &Dialog, p: &mut Value) {
    color::output_params(d, p);
    separations::params(d, p);
    p["standard"] = print_choice(d, "standard", json!("none"));
}
