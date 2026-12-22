//! The Print dialog's colour settings: the Color and Text As Black rows of Output, and the Color
//! Management section.
//!
//! The dialog's fields: `colorMode`, `textAsBlack`, `colorHandling` (`app` or `printer`),
//! `printerProfile` (empty: Same as Source), `preserveRgb` and `preserveCmyk`. A profile stays in
//! its field while the chosen mode has no use for it, and comes back with the mode; the job's
//! parameters carry it only where it applies.

use craft_ui::patterns::form_dialogs::{Param, ParamKind};
use craft_ui_widgets::runtime::env::Label;
use designcraft_color::cms::{self, ProfileKind};
use designcraft_engine::cmd::{PRINT_DOUBLE_CONVERSION, check_print_colors};
use serde_json::{Map, Value, json};

use crate::DesignApp;
use crate::dialogs::Dialog;
use crate::i18n::tr;

const MODES: [(&str, &str); 4] =
    [("unchanged", "Composite Leave Unchanged"), ("gray", "Composite Gray"), ("rgb", "Composite RGB"), ("cmyk", "Composite CMYK")];
const HANDLING: [(&str, &str); 2] = [("app", "Let DesignCraft Determine Colors"), ("printer", "Let Printer Determine Colors")];

fn choices(lang: &str, options: &[(&str, &str)]) -> Vec<(String, Label)> {
    options.iter().map(|(id, label)| ((*id).to_owned(), Label::from(tr(lang, label).to_owned()))).collect()
}

fn line(lang: &str, key: &str, text: &str) -> Param {
    Param::content_line(key, tr(lang, text).to_owned())
}

/// The field `key` of a choice, `default` when it is unset.
fn chosen(d: &Dialog, key: &str, default: &'static str) -> String {
    Some(d.s(key)).filter(|v| !v.is_empty()).unwrap_or_else(|| default.to_owned())
}

fn mode(d: &Dialog) -> String {
    chosen(d, "colorMode", "unchanged")
}

/// The mode the PDF standard rules out, with the reason as the pane says it.
fn ruled_out(d: &Dialog) -> Option<(&'static str, &'static str)> {
    match d.s("standard").as_str() {
        "a2b" => Some(("cmyk", "Composite CMYK is unavailable: PDF/A files are RGB.")),
        "x4" | "x1a" => Some(("rgb", "Composite RGB is unavailable: PDF/X files are CMYK.")),
        _ => None,
    }
}

/// The colour rows of the Output section.
pub(super) fn output_rows(app: &DesignApp, d: &Dialog) -> Vec<Param> {
    let lang = &app.ui.language;
    let mut color = Param::new("colorMode", tr(lang, "Color:").to_owned(), ParamKind::choice(choices(lang, &MODES), Some("unchanged".to_owned())));
    let ruled_out = ruled_out(d);
    if let Some((id, why)) = ruled_out {
        color = color.disabled_option(id, tr(lang, why).to_owned());
    }
    let mut rows = vec![color];
    if let Some((_, why)) = ruled_out {
        rows.push(line(lang, "colorModeNote", why));
    }
    rows.push(Param::new("textAsBlack", tr(lang, "Text As Black").to_owned(), ParamKind::bool(false)));
    rows
}

/// The colour fields of the Output section from stored `params`. Settings stored with the older
/// `grayscale` open as Composite Gray.
pub(super) fn output_seed(d: &mut Dialog, params: &Value) {
    let old_gray = params.get("grayscale").and_then(Value::as_bool) == Some(true);
    if let Some(mode) = params.get("colorMode").and_then(Value::as_str).or(old_gray.then_some("gray")) {
        d.fields.insert("colorMode".into(), json!(mode));
    }
    if let Some(on) = params.get("textAsBlack").and_then(Value::as_bool) {
        d.fields.insert("textAsBlack".into(), json!(on));
    }
}

pub(super) fn output_params(d: &Dialog, params: &mut Value) {
    params["colorMode"] = json!(mode(d));
    params["textAsBlack"] = json!(d.b("textAsBlack"));
}

/// Why the mode can't print with the chosen standard.
pub(super) fn output_check(d: &Dialog) -> Option<String> {
    let mode = mode(d);
    ruled_out(d).filter(|(id, _)| *id == mode).map(|(_, why)| why.to_owned())
}

/// Whether the printer profile has a use: DesignCraft converts, into RGB or CMYK.
fn takes_profile(d: &Dialog) -> bool {
    chosen(d, "colorHandling", "app") == "app" && matches!(mode(d).as_str(), "rgb" | "cmyk")
}

/// Same as Source, sRGB and the CMYK profiles the colour settings know. Those the mode can't print
/// into are disabled; a chosen profile that is no longer loaded stays listed, so the row shows what
/// the job is refused for.
fn profile_row(lang: &str, d: &Dialog) -> Param {
    let picked = d.s("printerProfile");
    let cmyk: Vec<String> = cms::profiles().into_iter().filter(|p| p.kind == ProfileKind::Cmyk).map(|p| p.name).collect();
    let mut options = vec![(String::new(), Label::from(tr(lang, "Same as Source").to_owned()))];
    let known = picked.is_empty() || picked == cms::SRGB || cmyk.contains(&picked);
    options.extend(std::iter::once(cms::SRGB.to_owned()).chain(cmyk.iter().cloned()).map(|n| (n.clone(), Label::from(n))));
    if !known {
        options.push((picked.clone(), Label::from(tr(lang, "{name} (not loaded)").replace("{name}", &picked))));
    }
    let mut row = Param::new("printerProfile", tr(lang, "Printer Profile:").to_owned(), ParamKind::choice(options, Some(String::new())));
    if !takes_profile(d) {
        return row.disabled();
    }
    if mode(d) == "cmyk" {
        return row.disabled_option(cms::SRGB, tr(lang, "Composite CMYK needs a CMYK profile.").to_owned());
    }
    for name in cmyk {
        row = row.disabled_option(name, tr(lang, "Composite RGB prints into sRGB.").to_owned());
    }
    row
}

pub(super) fn rows(app: &DesignApp, d: &Dialog) -> Vec<Param> {
    let lang = &app.ui.language;
    let (mode, by_app) = (mode(d), chosen(d, "colorHandling", "app") == "app");
    let mut rows = vec![
        Param::read_only_text("printSource", tr(lang, "Print:").to_owned(), tr(lang, "Document").to_owned()),
        Param::new("colorHandling", tr(lang, "Color Handling:").to_owned(), ParamKind::choice(choices(lang, &HANDLING), Some("app".to_owned()))),
        profile_row(lang, d),
    ];
    if let Some(why) = unavailable(&mode, by_app) {
        rows.push(line(lang, "printerProfileNote", why));
    }
    for (key, label, of) in [("preserveRgb", "Preserve RGB Numbers", "rgb"), ("preserveCmyk", "Preserve CMYK Numbers", "cmyk")] {
        let row = Param::new(key, tr(lang, label).to_owned(), ParamKind::bool(false));
        rows.push(if by_app && mode == of { row } else { row.disabled() });
    }
    if by_app && matches!(mode.as_str(), "rgb" | "cmyk") {
        let why = if mode == "rgb" { "Preserve CMYK Numbers applies to Composite CMYK." } else { "Preserve RGB Numbers applies to Composite RGB." };
        rows.push(line(lang, "preserveNote", why));
    }
    if !by_app {
        rows.push(line(lang, "colorNote", "The printer converts the colors; DesignCraft sends them unchanged."));
    } else if mode != "unchanged" {
        rows.push(line(lang, "colorNote", PRINT_DOUBLE_CONVERSION));
    }
    rows
}

/// Why the printer profile and both preserve choices are disabled.
fn unavailable(mode: &str, by_app: bool) -> Option<&'static str> {
    if !by_app {
        Some("The printer determines the colors, so a printer profile and preserved numbers don't apply.")
    } else if !matches!(mode, "rgb" | "cmyk") {
        Some("Pick Composite RGB or Composite CMYK to use a printer profile.")
    } else {
        None
    }
}

/// What to say through the polite live region when an edit turned `before` into `after`: that the
/// printer profile became available or stopped being so, away from the control that changed.
pub(super) fn announcement(lang: &str, before: &Dialog, after: &Dialog) -> Option<String> {
    let state = |d: &Dialog| (mode(d), chosen(d, "colorHandling", "app") == "app");
    let (old, new) = (state(before), state(after));
    if unavailable(&old.0, old.1) == unavailable(&new.0, new.1) {
        return None;
    }
    let Some(why) = unavailable(&new.0, new.1) else { return Some(tr(lang, "Printer Profile available").to_owned()) };
    if new.1 {
        let label = MODES.iter().find(|(id, _)| *id == new.0).map_or(new.0.as_str(), |(_, label)| tr(lang, label));
        return Some(tr(lang, "Printer Profile unavailable: color is {mode}").replace("{mode}", label));
    }
    Some(tr(lang, why).to_owned())
}

pub(super) fn seed(d: &mut Dialog, params: &Value) {
    let Some(management) = params.get("colorManagement").and_then(Value::as_object) else { return };
    for (key, field) in
        [("handling", "colorHandling"), ("profile", "printerProfile"), ("preserveRgb", "preserveRgb"), ("preserveCmyk", "preserveCmyk")]
    {
        if let Some(v) = management.get(key).filter(|v| !v.is_null()) {
            d.fields.insert(field.into(), v.clone());
        }
    }
}

/// The settings that differ from the defaults and apply to the job; without any, no key.
pub(super) fn params(d: &Dialog, params: &mut Value) {
    let mut management = Map::new();
    if chosen(d, "colorHandling", "app") == "app" {
        let profile = d.s("printerProfile");
        if takes_profile(d) && !profile.is_empty() {
            management.insert("profile".into(), json!(profile));
        }
        for key in ["preserveRgb", "preserveCmyk"] {
            if d.b(key) {
                management.insert(key.into(), json!(true));
            }
        }
    } else {
        management.insert("handling".into(), json!("printer"));
    }
    if !management.is_empty() {
        params["colorManagement"] = Value::Object(management);
    }
}

/// The engine's refusal of these colours, apart from the standard, which Output's check says.
pub(super) fn check(d: &Dialog) -> Option<String> {
    let mut job = json!({});
    output_params(d, &mut job);
    params(d, &mut job);
    check_print_colors(&job).err().map(|e| e.to_string())
}
