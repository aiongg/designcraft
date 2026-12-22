//! Transparency Flattener presets (preset kind `flattener`): the built-ins, the names kept for
//! them, and what a `flatten` value asks for. User presets hold a [`FlattenerSettings`] and are
//! preferences: they don't travel in documents, and exports look them up when they run.

use designcraft_doc::FlattenerSettings;
use designcraft_doc::presets::same_name;
use serde::Serialize;
use serde_json::{Value, json};

use crate::cmd::bad;
use crate::presets::{self, PresetKind};
use crate::{Result, Session};

/// Whether flattening can leave strokes as strokes. Until it can, every stroke on a page with
/// transparency is outlined whatever [`FlattenerSettings::outline_strokes`] says, so dialogs show
/// [`STROKES_NOTE`] in place of the option.
pub const STROKES_OPTION: bool = false;

/// What dialogs say while [`STROKES_OPTION`] is off.
pub const STROKES_NOTE: &str = "Strokes on pages with transparency are always converted to outlines in this version.";

/// The flattener presets of the preview: High, Medium and Low Resolution, in ppi.
pub const PRESETS: &[(&str, f64)] = &[("high", 300.0), ("medium", 150.0), ("low", 72.0)];

/// The resolution of flattener preset `name`.
pub fn preset_ppi(name: &str) -> Option<f64> {
    PRESETS.iter().find(|(n, _)| *n == name).map(|(_, ppi)| *ppi)
}

/// A built-in preset. `id` is accepted wherever a `flatten` value is read and is what dialogs keep
/// for it, so settings stay readable by builds that know the ids only.
struct BuiltIn {
    id: &'static str,
    name: &'static str,
    use_for: &'static str,
    settings: FlattenerSettings,
}

/// The built-in presets, in list order.
const BUILTINS: [BuiltIn; 3] = [
    BuiltIn {
        id: "low",
        name: "[Low Resolution]",
        use_for: "Quick proofs on black-and-white desktop printers, web and SVG.",
        settings: settings(25, 300, 72),
    },
    BuiltIn {
        id: "medium",
        name: "[Medium Resolution]",
        use_for: "Desktop proofs and print-on-demand on color printers.",
        settings: settings(50, 400, 150),
    },
    BuiltIn {
        id: "high",
        name: "[High Resolution]",
        use_for: "Final press output and separation proofs; keeps as much vector artwork as possible.",
        settings: settings(100, 1200, 300),
    },
];

const fn settings(raster_vector_balance: u32, line_art_ppi: u32, gradient_ppi: u32) -> FlattenerSettings {
    FlattenerSettings { raster_vector_balance, line_art_ppi, gradient_ppi, outline_text: false, outline_strokes: false, clip_complex_regions: true }
}

/// `name` without the square brackets of a built-in's name.
fn unbracketed(name: &str) -> &str {
    name.strip_prefix('[').and_then(|n| n.strip_suffix(']')).unwrap_or(name)
}

fn find_builtin(name: &str) -> Option<&'static BuiltIn> {
    let name = name.trim();
    BUILTINS.iter().find(|b| same_name(b.id, name) || same_name(b.name, name))
}

/// The built-in preset with id or name `name`, in any case: its name and settings.
pub fn builtin(name: &str) -> Option<(&'static str, FlattenerSettings)> {
    find_builtin(name).map(|b| (b.name, b.settings))
}

impl PresetKind for FlattenerSettings {
    const ID: &'static str = "flattener";
    const LABEL: &'static str = "Transparency Flattener Presets";
    const MAX_USER: usize = 100;

    fn builtins() -> Vec<(String, Self)> {
        BUILTINS.iter().map(|b| (b.name.to_owned(), b.settings)).collect()
    }

    /// The ids, and the names without their brackets: a `flatten` value means the built-in.
    fn reserved(name: &str) -> bool {
        BUILTINS.iter().any(|b| same_name(b.id, name) || same_name(unbracketed(b.name), name))
    }

    fn description(builtin: &str) -> Option<&'static str> {
        find_builtin(builtin).map(|b| b.use_for)
    }

    fn check(&mut self) -> std::result::Result<(), String> {
        FlattenerSettings::check(self)
    }

    fn summary(&self) -> Vec<(&'static str, String)> {
        let on_off = |b: bool| if b { "On" } else { "Off" }.to_owned();
        let mut lines = vec![
            ("Raster/Vector Balance", self.raster_vector_balance.to_string()),
            ("Line Art and Text Resolution", format!("{} ppi", self.line_art_ppi)),
            ("Gradient and Mesh Resolution", format!("{} ppi", self.gradient_ppi)),
            ("Convert All Text to Outlines", on_off(self.outline_text)),
        ];
        if STROKES_OPTION {
            lines.push(("Convert All Strokes to Outlines", on_off(self.outline_strokes)));
        }
        lines.push(("Clip Complex Regions", on_off(self.clip_complex_regions)));
        lines
    }
}

/// Where the settings of a `flatten` value come from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum FlattenSource {
    BuiltIn,
    User,
    /// A plain number, or `true` (300 ppi).
    Ppi,
    /// A settings object in the parameter itself.
    Inline,
}

/// What a `flatten` value asks for.
#[derive(Clone, Debug, PartialEq)]
pub struct Resolved {
    /// The preset's name as stored, "300 ppi" for a number, or "inline".
    pub name: String,
    pub source: FlattenSource,
    pub settings: FlattenerSettings,
}

/// What `value`, the `flatten` parameter of command `cmd`, asks for: the name to report and the
/// settings, or `None` to keep transparency live. [`resolve_preset`] also says where they come from.
pub fn resolve(s: &Session, cmd: &str, value: Option<&Value>) -> Result<Option<(String, FlattenerSettings)>> {
    Ok(resolve_preset(s, cmd, value)?.map(|r| (r.name, r.settings)))
}

/// What `value`, the `flatten` parameter of command `cmd`, asks for; `None` keeps transparency
/// live. A name finds a built-in by id or name, then a user preset, all ignoring case.
pub fn resolve_preset(s: &Session, cmd: &str, value: Option<&Value>) -> Result<Option<Resolved>> {
    let from_ppi = |ppi: f64| Some(Resolved { name: format!("{ppi} ppi"), source: FlattenSource::Ppi, settings: FlattenerSettings::from_ppi(ppi) });
    Ok(match value {
        None | Some(Value::Null | Value::Bool(false)) => None,
        Some(Value::Bool(true)) => from_ppi(300.0),
        Some(Value::String(name)) => Some(named(s, name).ok_or_else(|| bad(cmd, unknown(name)))?),
        Some(Value::Number(n)) => {
            let ppi = n.as_f64().filter(|v| (36.0..=1200.0).contains(v)).ok_or_else(|| bad(cmd, "`flatten`: 36 to 1200 ppi"))?;
            from_ppi(ppi)
        }
        Some(v @ Value::Object(_)) => {
            Some(Resolved { name: "inline".into(), source: FlattenSource::Inline, settings: settings_object(cmd, "flatten", v)? })
        }
        Some(Value::Array(_)) => return Err(bad(cmd, "`flatten`: preset name, ppi 36 to 1200 or settings object")),
    })
}

fn unknown(name: &str) -> String {
    let builtins: Vec<String> = BUILTINS.iter().map(|b| format!("`{}`", b.name)).collect();
    format!("`flatten`: unknown flattener preset `{name}` (none, {}, or a custom name)", builtins.join(", "))
}

/// The preset `name` names: a built-in by id or name, else a user preset.
fn named(s: &Session, name: &str) -> Option<Resolved> {
    if let Some(b) = find_builtin(name) {
        return Some(Resolved { name: b.name.to_owned(), source: FlattenSource::BuiltIn, settings: b.settings });
    }
    let (name, settings) = presets::saved::<FlattenerSettings>(s).into_iter().find(|(n, _)| same_name(n, name.trim()))?;
    Some(Resolved { name, source: FlattenSource::User, settings })
}

/// A settings object, parameter `param` of command `cmd`: any of the settings, the others at their defaults. A key that is no setting
/// is refused, so a misspelt one doesn't flatten with a default unnoticed.
pub(crate) fn settings_object(cmd: &str, param: &str, v: &Value) -> Result<FlattenerSettings> {
    if !v.is_object() {
        return Err(bad(cmd, format!("`{param}`: an object of flattener settings")));
    }
    let known = json!(FlattenerSettings::default());
    if let Some(key) = v.as_object().into_iter().flatten().map(|(k, _)| k).find(|k| known.get(k.as_str()).is_none()) {
        let keys: Vec<&str> = known.as_object().into_iter().flatten().map(|(k, _)| k.as_str()).collect();
        return Err(bad(cmd, format!("`{param}`: unknown setting `{key}` ({})", keys.join(", "))));
    }
    let settings: FlattenerSettings = serde_json::from_value(v.clone()).map_err(|e| bad(cmd, format!("`{param}`: {e}")))?;
    settings.check().map_err(|e| bad(cmd, e))?;
    Ok(settings)
}

/// The value a dialog keeps for the preset named `name`: a built-in's id, else the name.
fn value_of(name: &str) -> String {
    find_builtin(name).map_or_else(|| name.to_owned(), |b| b.id.to_owned())
}

/// The presets a dialog offers, as (value, name): the built-ins by id, then the user presets by
/// name, sorted ignoring case. Keeping transparency live is not a preset, so it isn't listed.
pub fn choices(s: &Session) -> Vec<(String, String)> {
    presets::names::<FlattenerSettings>(s).into_iter().map(|l| (value_of(&l.name), l.name)).collect()
}

/// The [`choices`] value that `value`, a preset's id or name kept by a dialog or in preferences,
/// stands for now; empty for none. `None` when the preset no longer exists.
pub fn choice(s: &Session, value: &str) -> Option<String> {
    if value.trim().is_empty() {
        return Some(String::new());
    }
    named(s, value).map(|r| value_of(&r.name))
}

/// The [`choices`] value of the kind's default preset; empty without one.
pub fn default_choice(s: &Session) -> String {
    presets::default::<FlattenerSettings>(s).map_or_else(String::new, |(name, _)| value_of(&name))
}
