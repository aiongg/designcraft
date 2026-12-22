//! Print › Output: the colours the pages print in, the PDF standard and the flattener.

use craft_ui::patterns::form_dialogs::{Param, ParamKind};
use serde_json::{Value, json};

use super::host::choice;
use super::{SectionSpec, color, print_choice, seed_field};
use crate::DesignApp;
use crate::dialogs::Dialog;

pub(super) const SECTION: SectionSpec = SectionSpec {
    keys: &["colorMode", "grayscale", "textAsBlack", "standard", "flatten"],
    seed,
    params,
    check: color::output_check,
    ..SectionSpec::new("output", "Output", rows)
};

fn rows(app: &mut DesignApp, d: &Dialog) -> Vec<Param> {
    let mut rows = color::output_rows(app, d);
    let lang = app.ui.language.as_str();
    let tr = |s: &str| crate::i18n::tr(lang, s).to_owned();
    let standards = [("none", "None"), ("x1a", "PDF/X-1a:2003"), ("x4", "PDF/X-4")];
    let flatteners = [("", "None"), ("high", "High Resolution"), ("medium", "Medium Resolution"), ("low", "Low Resolution")];
    rows.extend([
        Param::new("standard", tr("Standard:"), choice(lang, &standards, ParamKind::choice)),
        Param::new("flatten", tr("Transparency Flattener:"), choice(lang, &flatteners, ParamKind::choice)),
    ]);
    rows
}

fn seed(d: &mut Dialog, p: &Value) {
    color::output_seed(d, p);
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
    p["standard"] = print_choice(d, "standard", json!("none"));
    p["flatten"] = print_choice(d, "flatten", json!(false));
}
