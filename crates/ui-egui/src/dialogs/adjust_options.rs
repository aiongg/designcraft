//! The text and lock options of a layout adjustment: Adjust Layout and Margins and Columns show them, and Document
//! Setup's Adjust Layout button takes them from the last Adjust Layout dialog.

use super::Dialog;
use super::frame_forms::{check, field};
use crate::DesignApp;
use crate::i18n::tr;
use craft_ui_widgets::contract::{Bind, Props as _, Show as _, ShowContainer as _};
use craft_ui_widgets::form::FieldGroup;
use craft_ui_widgets::text::TextField;
use egui::Ui;
use serde_json::{Value, json};

/// The check boxes and the two font size limits. `scale` names what the text follows; nothing is `enabled` where the
/// layout isn't adjusted.
pub(super) fn controls(ui: &mut Ui, d: &mut Dialog, lang: &str, scale: &str, enabled: bool) {
    let limits = tr(lang, "Limit scaled text sizes").to_string();
    check(ui, d, "adjustFontSize", tr(lang, scale), enabled);
    let scales = enabled && d.b("adjustFontSize");
    check(ui, d, "fontSizeLimits", &limits, scales);
    let limited = scales && d.b("fontSizeLimits");
    FieldGroup::new(limits).id_salt("adjust_layout_font_limits").show(ui, |ui, _| {
        for (caption, key) in [("Min:", "minFontSize"), ("Max:", "maxFontSize")] {
            let label = tr(lang, caption).to_string();
            field(ui, &label, key, |ui| limit_field(ui, d, key, &label, limited));
        }
    });
    check(ui, d, "adjustLockedContent", tr(lang, "Include locked objects and guides"), enabled);
}

/// A font size limit field. Every edit is written to the draft as it is typed, so OK always sees
/// what is on screen.
fn limit_field(ui: &mut Ui, d: &mut Dialog, key: &str, label: &str, enabled: bool) {
    let shown = d.fields.get(key).and_then(|v| v.as_str().map(str::to_owned).or_else(|| v.as_f64().map(|n| format!("{n}")))).unwrap_or_default();
    let out = TextField::new(label.to_owned(), Bind::given(shown.clone()))
        .keeps_name(true)
        .enabled(enabled)
        .width_chars(8)
        .id_salt(("adjust_layout_font_limit", key))
        .show(ui);
    if let Some(next) = out.events.landed().filter(|next| **next != shown) {
        d.fields.insert(key.into(), Value::String(next.clone()));
    }
}

/// The options as `layout.adjust` and the other adjusting commands take them, or why a limit can't be used.
pub(super) fn params(lang: &str, d: &Dialog) -> Result<Value, String> {
    let adjust_font_size = d.b("adjustFontSize");
    let limited = adjust_font_size && d.b("fontSizeLimits");
    let mut p = json!({"adjustFontSize": adjust_font_size, "fontSizeLimits": limited, "adjustLockedContent": d.b("adjustLockedContent")});
    if limited {
        let font = |key: &str, default: f64| match d.fields.get(key) {
            None => Ok(default),
            Some(_) => d.n(key).or_else(|| d.pt(key)).filter(|v| v.is_finite()).ok_or_else(|| format!("{key}: not a font size")),
        };
        let (min, max) = (font("minFontSize", 6.0)?, font("maxFontSize", 324.0)?);
        if min < designcraft_doc::MIN_TYPE_SIZE || max > designcraft_doc::MAX_TYPE_SIZE || min > max {
            return Err(tr(lang, "Font size limits must satisfy {lowest} <= min <= max <= {highest} pt")
                .replace("{lowest}", &designcraft_doc::MIN_TYPE_SIZE.to_string())
                .replace("{highest}", &designcraft_doc::MAX_TYPE_SIZE.to_string()));
        }
        p["minFontSize"] = json!(min);
        p["maxFontSize"] = json!(max);
    }
    Ok(p)
}

/// Adds the options in `from` (an object) to a command's params.
pub(super) fn add(p: &mut Value, from: &Value) {
    for (key, value) in from.as_object().into_iter().flatten() {
        p[key.as_str()] = value.clone();
    }
}

/// Keeps the options of the Adjust Layout dialog `d`, applied or cancelled, for Document Setup's Adjust Layout button.
/// Limits that can't be used are left out.
pub(super) fn remember(app: &mut DesignApp, d: &Dialog) {
    let kept = params("en", d).or_else(|_| {
        let mut unlimited = d.clone();
        unlimited.fields.insert("fontSizeLimits".into(), json!(false));
        params("en", &unlimited)
    });
    app.ui.adjust_options = kept.ok();
}
