//! How a print job's colours reach the printer: `colorMode` (with the older `grayscale`),
//! `colorManagement` and `textAsBlack`.
//!
//! Every conversion happens in the PDF the job sends, so a mode works on any printer. Reading the
//! keys loads no profile and changes nothing in the document.

use designcraft_color::Color;
use designcraft_color::cms::{self, ProfileKind};
use designcraft_doc::Document;
use designcraft_pdf::{ColorConversion, DOCUMENT_CMYK, PdfOptions, Standard};
use serde_json::{Map, Value, json};

use super::{bad, bool_opt, str_param};
use crate::Result;
#[cfg(not(target_arch = "wasm32"))]
use crate::Session;

/// Said in the job's warnings and in the Print dialog when DesignCraft converts the colours.
pub const DOUBLE_CONVERSION: &str =
    "DesignCraft converts the colors. Turn off color management in the printer's own settings, or colors are converted twice.";
/// The job warning for grey pages.
const GRAY_PAGES: &str = "Composite Gray prints each page as an image, placed graphics included.";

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

/// `colorManagement.handling`: who converts the colours for the printer.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Handling {
    /// DesignCraft, into the printer profile.
    #[default]
    App,
    /// The printer: colours go out in the document's own spaces.
    Printer,
}

impl Handling {
    fn id(self) -> &'static str {
        match self {
            Self::App => "app",
            Self::Printer => "printer",
        }
    }
}

/// The colour settings of one print job, read and checked together.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ColorPlan {
    pub(crate) mode: ColorMode,
    pub(crate) handling: Handling,
    pub(crate) text_as_black: bool,
    /// The printer profile by name; `None` is Same as Source.
    profile: Option<String>,
    /// The mode's own colours keep their numbers.
    preserve: bool,
}

impl ColorPlan {
    /// The plan `p` asks for as command `id`. Checked in this order, so the first refusal is the
    /// setting to change first: the mode, the standard, the handling, the profile.
    pub(crate) fn parse(id: &str, p: &Value) -> Result<Self> {
        let mode = ColorMode::resolve(id, p)?;
        // The export leaves out a conversion its standard can't hold. A print job that asks for one
        // is refused instead: the pages would print in the other colours.
        match str_param(p, "standard").and_then(Standard::parse) {
            Some(Standard::PdfA2b) if mode == ColorMode::Cmyk => {
                return Err(bad(id, "`colorMode` `cmyk` can't be used with PDF/A: PDF/A exports are RGB"));
            }
            Some(s) if s.is_pdfx() && mode == ColorMode::Rgb => {
                return Err(bad(id, "`colorMode` `rgb` can't be used with PDF/X: PDF/X output is CMYK"));
            }
            _ => {}
        }
        let text_as_black = bool_opt(id, p, "textAsBlack", false)?;
        let none = Map::new();
        let management = match p.get("colorManagement") {
            None | Some(Value::Null) => &none,
            Some(Value::Object(m)) => m,
            Some(v) => return Err(bad(id, format!("bad `colorManagement`: {v} (an object with handling, profile, preserveRgb and preserveCmyk)"))),
        };
        const KEYS: [&str; 4] = ["handling", "profile", "preserveRgb", "preserveCmyk"];
        if let Some(k) = management.keys().find(|k| !KEYS.contains(&k.as_str())) {
            return Err(bad(id, format!("unknown `colorManagement.{k}` (one of {})", KEYS.join(", "))));
        }
        let handling = match management.get("handling") {
            None | Some(Value::Null) => Handling::App,
            Some(v) => [Handling::App, Handling::Printer]
                .into_iter()
                .find(|h| Some(h.id()) == v.as_str())
                .ok_or_else(|| bad(id, format!("`colorManagement.handling` is one of app, printer, not {v}")))?,
        };
        let profile = match management.get("profile") {
            None | Some(Value::Null) => None,
            Some(Value::String(name)) => Some(name.trim()).filter(|n| !n.is_empty()),
            Some(v) => return Err(bad(id, format!("`colorManagement.profile` must be a profile name, not {v}"))),
        };
        let mut preserve = [false; 2];
        for (on, key) in preserve.iter_mut().zip(["preserveRgb", "preserveCmyk"]) {
            *on = match management.get(key) {
                None | Some(Value::Null) => false,
                Some(Value::Bool(b)) => *b,
                Some(_) => return Err(bad(id, format!("`colorManagement.{key}` must be a boolean"))),
            };
            if *on && handling == Handling::Printer {
                return Err(bad(id, format!("`colorManagement.{key}` needs colour handling by DesignCraft (`handling` app)")));
            }
        }
        if let Some(name) = profile {
            check_profile(id, name, mode, handling)?;
        }
        let [preserve_rgb, preserve_cmyk] = preserve;
        let preserve = match mode {
            ColorMode::Rgb => preserve_rgb,
            ColorMode::Cmyk => preserve_cmyk,
            ColorMode::Unchanged | ColorMode::Gray => false,
        };
        Ok(Self { mode, handling, text_as_black, profile: profile.map(str::to_string), preserve })
    }

    /// The Output conversion the mode stands for, with its destination; `None` when the job's own
    /// `output` applies.
    fn output(&self) -> Option<(ColorConversion, &str)> {
        let conversion = if self.preserve { ColorConversion::PreserveNumbers } else { ColorConversion::Destination };
        match self.mode {
            ColorMode::Unchanged | ColorMode::Gray => None,
            ColorMode::Rgb => Some((conversion, cms::SRGB)),
            ColorMode::Cmyk => Some((conversion, self.profile.as_deref().unwrap_or(DOCUMENT_CMYK))),
        }
    }

    /// `p` with the mode's conversion in `output`, whose other members stay for the PDF options to
    /// check. An `output` that isn't an object is left for them to refuse.
    pub(crate) fn apply(&self, p: &Value) -> Value {
        let mut p = p.clone();
        let Some((conversion, destination)) = self.output() else { return p };
        let Some(params) = p.as_object_mut() else { return p };
        let output = params.entry("output").or_insert(Value::Null);
        if output.is_null() {
            *output = json!({});
        }
        if let Value::Object(output) = output {
            output.insert("conversion".into(), json!(conversion.id()));
            output.insert("destination".into(), json!(destination));
        }
        p
    }

    /// What the user should know about this job's colours before the pages are made.
    pub(crate) fn warnings(&self) -> Vec<String> {
        let mut out = Vec::new();
        if self.converts_twice() {
            out.push(DOUBLE_CONVERSION.to_string());
        }
        if self.mode == ColorMode::Gray {
            out.push(GRAY_PAGES.to_string());
        }
        out
    }

    /// Whether DesignCraft converts the colours, so a printer that manages colour would convert
    /// them again.
    pub(crate) fn converts_twice(&self) -> bool {
        self.handling == Handling::App && self.mode != ColorMode::Unchanged
    }

    /// The black text is drawn in with these PDF options, if any: the K ink, or RGB black where the
    /// pages end up RGB or grey, as K alone shows there as a dark grey.
    fn text_black(&self, opts: &PdfOptions) -> Option<Color> {
        let rgb = self.mode == ColorMode::Gray || designcraft_pdf::rgb_output(opts);
        self.text_as_black.then(|| if rgb { Color::rgb(0.0, 0.0, 0.0) } else { Color::cmyk(0.0, 0.0, 0.0, 1.0) })
    }

    /// The job's PDF for params `p` ([`Self::apply`]'s).
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn export(&self, s: &Session, p: &Value) -> Result<designcraft_pdf::ExportReport> {
        let doc = &s.doc()?.doc;
        // A composite device has no spot plates: spots print as process colour.
        let spots_as_process = (self.mode == ColorMode::Cmyk && !doc.inks.all_to_process).then(|| {
            let mut doc = doc.clone();
            doc.inks.all_to_process = true;
            doc
        });
        crate::cmd::export::pdf_report_with(spots_as_process.as_ref().unwrap_or(doc), &s.cache, p, |opts| opts.text_black = self.text_black(opts))
    }

    /// The job's colours as `file.print` reports them. `opts` are the job's PDF options; the
    /// destination is a profile name, null without a conversion.
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn describe(&self, doc: &Document, opts: &PdfOptions) -> Value {
        let destination = match opts.output.destination.trim() {
            _ if opts.output.conversion == ColorConversion::None => None,
            "" | DOCUMENT_CMYK => Some(cms::for_document(&doc.color_profiles).settings().cmyk.clone()),
            name => Some(name.to_string()),
        };
        json!({
            "mode": self.mode.id(),
            "handling": self.handling.id(),
            "destination": destination,
            "conversion": opts.output.conversion.id(),
            "textAsBlack": self.text_as_black,
        })
    }
}

/// Refuses printer profile `name` where `mode` can't print into it.
fn check_profile(id: &str, name: &str, mode: ColorMode, handling: Handling) -> Result<()> {
    if handling == Handling::Printer {
        return Err(bad(id, "`colorManagement.profile` needs colour handling by DesignCraft (`handling` app)"));
    }
    if !matches!(mode, ColorMode::Rgb | ColorMode::Cmyk) {
        return Err(bad(id, "`colorManagement.profile` needs `colorMode` rgb or cmyk"));
    }
    // The document's CMYK by the name Output gives it.
    let kind = if name == DOCUMENT_CMYK { Some(ProfileKind::Cmyk) } else { cms::profiles().into_iter().find(|i| i.name == name).map(|i| i.kind) };
    let refuse = |why: &str| Err(bad(id, format!("`colorManagement.profile` `{name}` {why}")));
    match (mode, kind) {
        (_, None) => refuse("isn't a profile the colour settings know (load it with color.loadProfile first)"),
        (ColorMode::Cmyk, Some(ProfileKind::Cmyk)) => Ok(()),
        (ColorMode::Cmyk, Some(_)) => refuse("isn't a CMYK profile; Composite CMYK needs one"),
        (_, Some(ProfileKind::Cmyk)) => refuse("is a CMYK profile; Composite RGB needs sRGB"),
        (_, Some(_)) if name == cms::SRGB => Ok(()),
        _ => refuse("can't be printed into: Composite RGB writes sRGB"),
    }
}

/// `file.printProfiles`: the printer profiles each composite mode takes.
pub(super) fn profiles() -> Value {
    let cmyk: Vec<String> = cms::profiles().into_iter().filter(|p| p.kind == ProfileKind::Cmyk).map(|p| p.name).collect();
    json!({"rgb": [cms::SRGB], "cmyk": cmyk})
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
