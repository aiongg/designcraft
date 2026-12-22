//! The built-in Transparency Flattener presets, and what a `flatten` value asks for.

use designcraft_doc::FlattenerSettings;
use serde_json::Value;

use crate::cmd::bad;
use crate::{Result, Session};

/// The flattener presets (Edit › Transparency Flattener Presets): High, Medium and Low
/// Resolution, in ppi.
pub const PRESETS: &[(&str, f64)] = &[("high", 300.0), ("medium", 150.0), ("low", 72.0)];

/// The resolution of flattener preset `name`.
pub fn preset_ppi(name: &str) -> Option<f64> {
    PRESETS.iter().find(|(n, _)| *n == name).map(|(_, ppi)| *ppi)
}

/// Id, name and settings of each built-in preset, in list order.
const BUILTINS: [(&str, &str, FlattenerSettings); 3] = [
    ("low", "[Low Resolution]", settings(25, 300, 72)),
    ("medium", "[Medium Resolution]", settings(50, 400, 150)),
    ("high", "[High Resolution]", settings(100, 1200, 300)),
];

const fn settings(raster_vector_balance: u32, line_art_ppi: u32, gradient_ppi: u32) -> FlattenerSettings {
    FlattenerSettings { raster_vector_balance, line_art_ppi, gradient_ppi, outline_text: false, outline_strokes: false, clip_complex_regions: true }
}

/// The built-in preset with id or name `name`, in any case: its name and settings.
pub fn builtin(name: &str) -> Option<(&'static str, FlattenerSettings)> {
    BUILTINS.iter().find(|(id, label, _)| id.eq_ignore_ascii_case(name) || label.eq_ignore_ascii_case(name)).map(|(_, label, s)| (*label, *s))
}

/// What `value`, the `flatten` parameter of command `cmd`, asks for: the name to report and the
/// settings, or `None` to keep transparency live.
pub fn resolve(_s: &Session, cmd: &str, value: Option<&Value>) -> Result<Option<(String, FlattenerSettings)>> {
    let from_ppi = |ppi: f64| Some((format!("{ppi} ppi"), FlattenerSettings::from_ppi(ppi)));
    Ok(match value {
        None | Some(Value::Null | Value::Bool(false)) => None,
        Some(Value::Bool(true)) => from_ppi(300.0),
        Some(Value::String(name)) => {
            let (label, s) = builtin(name).ok_or_else(|| {
                bad(cmd, format!("`flatten`: unknown flattener preset `{name}` (none, `[Low Resolution]`, `[Medium Resolution]`, `[High Resolution]`, or a custom name)"))
            })?;
            Some((label.to_string(), s))
        }
        Some(Value::Number(n)) => {
            let ppi = n.as_f64().filter(|v| (36.0..=1200.0).contains(v)).ok_or_else(|| bad(cmd, "`flatten`: 36 to 1200 ppi"))?;
            from_ppi(ppi)
        }
        Some(v @ Value::Object(_)) => {
            let s: FlattenerSettings = serde_json::from_value(v.clone()).map_err(|e| bad(cmd, format!("`flatten`: {e}")))?;
            s.check().map_err(|e| bad(cmd, e))?;
            Some(("inline".to_string(), s))
        }
        Some(_) => return Err(bad(cmd, "`flatten`: preset name, ppi 36 to 1200 or settings object")),
    })
}
