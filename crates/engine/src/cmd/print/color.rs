//! How a print job's colours reach the printer: `colorMode` (with the older `grayscale`),
//! `colorManagement` and `textAsBlack`.
//!
//! Every conversion happens in the PDF the job sends, so a mode works on any printer. Reading the
//! keys loads no profile and changes nothing in the document.

use serde_json::{Map, Value};

use super::bool_opt;
use crate::Result;
use crate::cmd::bad;

/// `colorMode`: what the sent pages' colours are written as.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum ColorMode {
    /// As Export PDF writes them with the job's `output`.
    #[default]
    Unchanged,
    /// Grey pages.
    Gray,
    /// Every colour as sRGB.
    Rgb,
    /// Every colour as CMYK in the printer profile.
    Cmyk,
}

impl ColorMode {
    const ALL: [Self; 4] = [Self::Unchanged, Self::Gray, Self::Rgb, Self::Cmyk];

    pub(crate) fn id(self) -> &'static str {
        match self {
            Self::Unchanged => "unchanged",
            Self::Gray => "gray",
            Self::Rgb => "rgb",
            Self::Cmyk => "cmyk",
        }
    }

    /// The mode `p` asks for as command `id`: `colorMode`, else grey for `grayscale: true`, else
    /// unchanged. `grayscale: true` beside another mode is refused.
    pub(crate) fn resolve(id: &str, p: &Value) -> Result<Self> {
        let grayscale = bool_opt(id, p, "grayscale", false)?;
        let mode = match p.get("colorMode") {
            None | Some(Value::Null) => return Ok(if grayscale { Self::Gray } else { Self::Unchanged }),
            Some(Value::String(s)) if s == "separations" || s == "inRipSeparations" => {
                return Err(bad(id, format!("`colorMode` `{s}` isn't available in this build")));
            }
            Some(v) => v
                .as_str()
                .and_then(|s| Self::ALL.into_iter().find(|m| m.id() == s))
                .ok_or_else(|| bad(id, format!("`colorMode` is one of {}, not {v}", Self::ALL.map(Self::id).join(", "))))?,
        };
        if grayscale && mode != Self::Gray {
            return Err(bad(id, "`grayscale` and `colorMode` disagree: use `colorMode`"));
        }
        // A booklet is written without these conversions.
        if id == "file.printBooklet" && !matches!(mode, Self::Unchanged | Self::Gray) {
            return Err(bad(id, format!("`colorMode` `{}` isn't available for booklets: use unchanged or gray", mode.id())));
        }
        Ok(mode)
    }

    /// Asks the driver for this mode: nothing for unchanged colours, which keeps the queue's own
    /// choice.
    pub(crate) fn request(self, job: &mut craft_print::Job) {
        match self {
            Self::Unchanged => {}
            Self::Gray => job.set_output_color(Some(craft_print::OutputColor::Monochrome)),
            Self::Rgb | Self::Cmyk => job.set_output_color(Some(craft_print::OutputColor::Color)),
        }
    }
}

/// Makes stored settings `base` ready for the job's own keys `given` to merge over them, so a job
/// that changes the colour mode or handling isn't refused for what was stored with the old one:
/// - `colorMode` and `grayscale` are two forms of one choice, so either one given replaces both
///   (`grayscale: false` only takes grey away);
/// - a printer profile belongs to the mode it was stored with;
/// - with `handling: "printer"` given, the stored profile and preserve choices don't apply.
///
/// Keys of `given` that disagree with each other stay as they are, for the command to refuse.
pub(crate) fn settle_stored(base: &mut Map<String, Value>, given: &Map<String, Value>) {
    let before = choice(base);
    if given.contains_key("colorMode") {
        base.remove("grayscale");
    }
    let stored_gray = base.get("colorMode").and_then(Value::as_str) == Some(ColorMode::Gray.id());
    match given.get("grayscale") {
        Some(Value::Bool(true)) => {
            base.remove("colorMode");
        }
        Some(Value::Bool(false) | Value::Null) if stored_gray => {
            base.remove("colorMode");
        }
        _ => {}
    }
    let mut after = base.clone();
    for key in ["colorMode", "grayscale"] {
        if let Some(v) = given.get(key) {
            after.insert(key.into(), v.clone());
        }
    }
    let same_mode = before == choice(&after);
    let to_printer = given.get("colorManagement").and_then(|m| m.get("handling")).and_then(Value::as_str) == Some("printer");
    if let Some(Value::Object(management)) = base.get_mut("colorManagement") {
        if !same_mode || to_printer {
            management.remove("profile");
        }
        if to_printer {
            management.remove("preserveRgb");
            management.remove("preserveCmyk");
        }
    }
}

/// The colour mode `keys` name, `None` when they are refused.
fn choice(keys: &Map<String, Value>) -> Option<ColorMode> {
    let pick = |key: &str| (key.to_string(), keys.get(key).cloned().unwrap_or(Value::Null));
    ColorMode::resolve("file.print", &Value::Object(["colorMode", "grayscale"].map(pick).into_iter().collect())).ok()
}
