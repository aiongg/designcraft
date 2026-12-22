//! Print › Output: the PDF standard, the flattener, compression and grey.

use craft_ui::patterns::form_dialogs::{Param, ParamKind};
use serde_json::{Value, json};

use super::host::choice;
use super::{SectionSpec, print_choice, seed_field};
use crate::DesignApp;
use crate::dialogs::Dialog;

pub(super) const SECTION: SectionSpec =
    SectionSpec { keys: &["standard", "flatten", "compressImages", "grayscale"], seed, params, ..SectionSpec::new("output", "Output", rows) };

fn rows(app: &mut DesignApp, _: &Dialog) -> Vec<Param> {
    let lang = app.ui.language.as_str();
    let tr = |s: &str| crate::i18n::tr(lang, s).to_owned();
    let standards = [("none", "None"), ("x1a", "PDF/X-1a:2003"), ("x4", "PDF/X-4")];
    let flatteners = [("", "None"), ("high", "High Resolution"), ("medium", "Medium Resolution"), ("low", "Low Resolution")];
    vec![
        Param::new("grayscale", tr("Print in grayscale"), ParamKind::bool(false)),
        Param::new("standard", tr("Standard:"), choice(lang, &standards, ParamKind::choice)),
        Param::new("flatten", tr("Transparency Flattener:"), choice(lang, &flatteners, ParamKind::choice)),
        Param::new("compressImages", tr("Compress images"), ParamKind::bool(false)),
    ]
}

fn seed(d: &mut Dialog, p: &Value) {
    for key in ["standard", "compressImages", "grayscale"] {
        seed_field(d, p, key);
    }
    match p.get("flatten") {
        Some(Value::Bool(false)) => {
            d.fields.insert("flatten".into(), json!(""));
        }
        _ => seed_field(d, p, "flatten"),
    }
}

fn params(d: &Dialog, p: &mut Value) {
    p["grayscale"] = json!(d.b("grayscale"));
    p["standard"] = print_choice(d, "standard", json!("none"));
    p["flatten"] = print_choice(d, "flatten", json!(false));
    p["compressImages"] = json!(d.b("compressImages"));
}
