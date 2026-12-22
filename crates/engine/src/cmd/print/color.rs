//! How a print job's colours reach the printer: `colorMode` (with the older `grayscale`),
//! `colorManagement` and `textAsBlack`.
//!
//! Every conversion happens in the PDF the job sends, so a mode works on any printer. Reading the
//! keys loads no profile and changes nothing in the document.

use std::sync::Arc;

use designcraft_color::cms::{self, ProfileKind};
use designcraft_doc::Document;
use designcraft_pdf::{ColorConversion, DOCUMENT_CMYK, PdfOptions, Standard};
use serde_json::{Map, Value, json};

use super::bool_opt;
use crate::Result;
use crate::cmd::{bad, export, str_param};
use proof::PrintProof;

pub(crate) mod proof;
#[cfg(not(target_arch = "wasm32"))]
mod send;
#[cfg(test)]
mod tests;

/// Said in the job's warnings and in the Print dialog when DesignCraft converts the colours.
pub const DOUBLE_CONVERSION: &str =
    "DesignCraft converts the colors. Turn off color management in the printer's own settings, or colors are converted twice.";
/// The job warning for grey pages.
const GRAY_PAGES: &str = "Composite Gray prints each page as an image, placed graphics included.";

/// The warning for plates of pages that a transparency flattener goes over first.
pub(crate) const FLATTENED_INKS: &str =
    "The transparency flattener makes pictures of transparent areas: spot inks in them print as process colors, and overprinting there is lost.";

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
    /// A page for each ink's plate, or a proof of the plates.
    Separations,
}

impl ColorMode {
    const ALL: [Self; 5] = [Self::Unchanged, Self::Gray, Self::Rgb, Self::Cmyk, Self::Separations];

    pub(crate) fn id(self) -> &'static str {
        match self {
            Self::Unchanged => "unchanged",
            Self::Gray => "gray",
            Self::Rgb => "rgb",
            Self::Cmyk => "cmyk",
            Self::Separations => "separations",
        }
    }

    /// The mode `p` asks for as command `id`: `colorMode`, else grey for `grayscale: true`, else
    /// unchanged. `grayscale: true` beside another mode is refused.
    pub(crate) fn resolve(id: &str, p: &Value) -> Result<Self> {
        let grayscale = bool_opt(id, p, "grayscale", false)?;
        let mode = match p.get("colorMode") {
            None | Some(Value::Null) => return Ok(if grayscale { Self::Gray } else { Self::Unchanged }),
            Some(Value::String(s)) if s == "inRipSeparations" => return Err(bad(id, "In-RIP separations aren't available in this build")),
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

    /// Whether every colour converts into one destination, as an `output` conversion does.
    fn converts(self) -> bool {
        matches!(self, Self::Rgb | Self::Cmyk)
    }

    /// Asks the driver for this mode: nothing for unchanged colours, which keeps the queue's own
    /// choice. Plates are grey pages, a `proof` of them is in colour.
    pub(crate) fn request(self, job: &mut craft_print::Job, proof: bool) {
        match self {
            Self::Unchanged => {}
            Self::Separations if proof => job.set_output_color(Some(craft_print::OutputColor::Color)),
            Self::Gray | Self::Separations => job.set_output_color(Some(craft_print::OutputColor::Monochrome)),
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
    pub(crate) preserve: bool,
    /// The job's All Spots to Process; `None` takes the document's.
    all_spots: Option<bool>,
    /// The pages are made from plates, so the PDF keeps its inks and overprint until then.
    from_plates: bool,
    /// Transparent areas of those pages become RGB pictures before their plates are made.
    loses_inks: bool,
    /// The proof printed instead of the document.
    pub(crate) proof: Option<PrintProof>,
}

impl ColorPlan {
    /// The plan `p` asks for as command `id`. Checked in this order, so the first refusal is the
    /// setting to change first: the mode, the standard, the handling, the profile, `output`. `output`
    /// is checked as it is given, before [`Self::apply`] writes the mode's conversion into it.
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
        const KEYS: [&str; 6] = ["handling", "profile", "preserveRgb", "preserveCmyk", "source", "proof"];
        let management = match p.get("colorManagement") {
            None | Some(Value::Null) => &none,
            Some(Value::Object(m)) => m,
            Some(v) => return Err(bad(id, format!("bad `colorManagement`: {v} (an object with {})", KEYS.join(", ")))),
        };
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
            // A proof prints RGB pictures with colours left unchanged too.
            let printed = if mode == ColorMode::Unchanged && proof::prints_proof(p) { ColorMode::Rgb } else { mode };
            check_profile(id, name, printed, handling)?;
        }
        export::output_param(id, p)?;
        if mode.converts() && names_conversion(p.get("output")) {
            let mode = mode.id();
            return Err(bad(
                id,
                format!(
                    "`output.conversion` and `output.destination` can't be used with `colorMode` `{mode}`: both say what the colours convert into"
                ),
            ));
        }
        let proof = PrintProof::parse(id, p, management, mode)?;
        let [preserve_rgb, preserve_cmyk] = preserve;
        let preserve = match mode {
            ColorMode::Rgb => preserve_rgb,
            ColorMode::Cmyk => preserve_cmyk,
            ColorMode::Unchanged | ColorMode::Gray | ColorMode::Separations => false,
        };
        let all_spots = match p.get("allSpotsToProcess") {
            None | Some(Value::Null) => None,
            Some(_) => Some(bool_opt(id, p, "allSpotsToProcess", false)?),
        };
        let from_plates =
            mode == ColorMode::Separations || bool_opt(id, p, "simulateOverprint", false)? || proof.as_ref().is_some_and(PrintProof::keeps_inks);
        // PDF/X-1a is flattened in its inks.
        let flattened = p.get("flatten").is_some_and(|v| !matches!(v, Value::Null | Value::Bool(false)));
        let loses_inks = from_plates && flattened && str_param(p, "standard").and_then(Standard::parse) != Some(Standard::PdfX1a);
        Ok(Self { mode, handling, text_as_black, profile: profile.map(str::to_string), preserve, all_spots, from_plates, loses_inks, proof })
    }

    /// The colours the mode's pages come out in, with their destination; `None` when nothing
    /// converts them, or into grey.
    fn converted(&self) -> Option<(ColorConversion, &str)> {
        let conversion = if self.preserve { ColorConversion::PreserveNumbers } else { ColorConversion::Destination };
        match self.mode {
            ColorMode::Unchanged | ColorMode::Gray | ColorMode::Separations => None,
            ColorMode::Rgb => Some((conversion, cms::SRGB)),
            ColorMode::Cmyk => Some((conversion, self.profile.as_deref().unwrap_or(DOCUMENT_CMYK))),
        }
    }

    /// The Output conversion of the job's PDF; `None` when the job's own `output` applies.
    fn output(&self) -> Option<(ColorConversion, &str)> {
        if let Some(proof) = &self.proof {
            return Some(proof.conversion());
        }
        self.converted().filter(|_| !self.from_plates)
    }

    /// The conversion of the pages sent and its destination, for a job whose PDF is written with `opts`: none when the PDF
    /// standard leaves the conversion out.
    pub(crate) fn written<'a>(&'a self, opts: &'a PdfOptions) -> (ColorConversion, &'a str) {
        if self.proof.is_some() {
            return (ColorConversion::Destination, cms::SRGB);
        }
        let mixed = self.converted().filter(|_| self.from_plates);
        mixed.unwrap_or((conversion(opts), opts.output.destination.as_str()))
    }

    /// The CMYK profile a picture of the plates is written in, and whether the press's numbers stay
    /// as they are: when asked for, and when both are the same profile.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn plates_into(&self, doc: &Document) -> Option<(&str, bool)> {
        let (conversion, name) = self.converted().filter(|_| self.mode == ColorMode::Cmyk)?;
        let own = cms::for_document(&doc.color_profiles).settings().cmyk.clone();
        let same = name == DOCUMENT_CMYK || cms::same_profile(ProfileKind::Cmyk, name, &own) == Some(true);
        Some((name, same || conversion == ColorConversion::PreserveNumbers))
    }

    /// Whether every spot ink of `doc` prints as process colour in this job's plates.
    pub(super) fn all_spots(&self, doc: &Document) -> bool {
        self.all_spots.unwrap_or(doc.inks.all_to_process)
    }

    /// `doc` with the inks this job prints. A composite device has no spot plates: spots print as
    /// process colour in Composite CMYK, except where the pages are made from their plates.
    pub(crate) fn document(&self, doc: &Arc<Document>) -> Arc<Document> {
        let composite = self.mode == ColorMode::Cmyk && !self.from_plates;
        with_all_spots(doc, composite || self.all_spots(doc))
    }

    /// `p` with the mode's conversion in `output`, whose other members stay.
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
    pub(crate) fn warnings(&self) -> Vec<&'static str> {
        let mut out = Vec::new();
        if self.converts_twice() {
            out.push(DOUBLE_CONVERSION);
        }
        out.extend(self.proof.iter().flat_map(PrintProof::warnings));
        if self.mode == ColorMode::Gray {
            out.push(GRAY_PAGES);
        }
        if self.loses_inks {
            out.push(FLATTENED_INKS);
        }
        out
    }

    /// Whether DesignCraft converts the colours, so a printer that manages colour would convert
    /// them again. A proof needs the printer to convert its sRGB pictures.
    fn converts_twice(&self) -> bool {
        self.handling == Handling::App && self.mode != ColorMode::Unchanged && self.proof.is_none()
    }
}

/// The members of `output` that say what the colours convert into.
const CONVERSION: [&str; 2] = ["conversion", "destination"];

/// Whether an `output` value names a conversion or its destination, the choice a converting
/// `colorMode` makes too.
fn names_conversion(output: Option<&Value>) -> bool {
    CONVERSION.iter().any(|key| output.and_then(|o| o.get(key)).is_some_and(|v| !v.is_null()))
}

/// The conversion a file with the PDF options `opts` holds: PDF/A leaves out one into CMYK, PDF/X one
/// into sRGB.
fn conversion(opts: &PdfOptions) -> ColorConversion {
    let srgb = designcraft_pdf::srgb_destination(&opts.output);
    let left_out = if srgb { opts.standard.is_pdfx() } else { opts.standard == Standard::PdfA2b };
    if left_out { ColorConversion::None } else { opts.output.conversion }
}

/// The profile that `conversion` into `name` writes `doc`'s colours in; `None` without a conversion.
pub(super) fn destination(doc: &Document, conversion: ColorConversion, name: &str) -> Option<String> {
    match name.trim() {
        _ if conversion == ColorConversion::None => None,
        "" | DOCUMENT_CMYK => Some(cms::for_document(&doc.color_profiles).settings().cmyk.clone()),
        name => Some(name.to_string()),
    }
}

/// `doc` with All Spots to Process `on`.
pub(super) fn with_all_spots(doc: &Arc<Document>, on: bool) -> Arc<Document> {
    let mut doc = doc.clone();
    if doc.inks.all_to_process != on {
        Arc::make_mut(&mut doc).inks.all_to_process = on;
    }
    doc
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

/// Refuses the colour settings in `p` that `file.print` would refuse, for the Print dialog.
pub fn check_print_colors(p: &Value) -> Result<()> {
    ColorPlan::parse("file.print", p).map(drop)
}

/// `file.printProfiles`: the printer profiles each composite mode takes.
pub(super) fn profiles() -> Value {
    let cmyk: Vec<String> = cms::profiles().into_iter().filter(|p| p.kind == ProfileKind::Cmyk).map(|p| p.name).collect();
    json!({"rgb": [cms::SRGB], "cmyk": cmyk})
}

/// Makes stored settings `base` ready for the job's own keys `given` to merge over them, so that what
/// the job chooses replaces what was stored for the same choice instead of standing beside it:
/// - `colorMode`, `grayscale` and `output`'s conversion are one choice. A given `colorMode` replaces
///   the stored mode, and with a converting mode the stored conversion; `grayscale: true` replaces the
///   stored mode, `grayscale: false` only takes grey away; a given `output.conversion` or
///   `output.destination`, without a mode beside it, replaces a stored converting mode;
/// - a printer profile belongs to the mode it was stored with;
/// - with `handling: "printer"` given, the stored profile and preserve choices don't apply;
/// - Flip, Negative and Simulate Overprint belong to the modes that take them;
/// - a stored proof and what it can't be printed with: see [`proof::settle_stored`].
///
/// Keys of `given` that disagree with each other stay as they are, for the command to refuse.
pub(crate) fn settle_stored(base: &mut Map<String, Value>, given: &Map<String, Value>) {
    proof::settle_stored(base, given);
    let before = choice(base);
    let names_mode = given.get("colorMode").is_some_and(|v| !v.is_null());
    let to_gray = given.get("grayscale") == Some(&Value::Bool(true));
    let converts_itself = !names_mode && !to_gray && names_conversion(given.get("output"));
    if given.contains_key("colorMode") {
        base.remove("grayscale");
    }
    let not_gray = matches!(given.get("grayscale"), Some(Value::Bool(false) | Value::Null)) && before == Some(ColorMode::Gray);
    if to_gray || not_gray || (converts_itself && before.is_some_and(ColorMode::converts)) {
        base.remove("colorMode");
    }
    let mut after = base.clone();
    for key in ["colorMode", "grayscale"] {
        if let Some(v) = given.get(key) {
            after.insert(key.into(), v.clone());
        }
    }
    let after = choice(&after);
    if names_mode
        && after.is_some_and(ColorMode::converts)
        && let Some(Value::Object(output)) = base.get_mut("output")
    {
        for key in CONVERSION {
            output.remove(key);
        }
    }
    let to_printer = given.get("colorManagement").and_then(|m| m.get("handling")).and_then(Value::as_str) == Some("printer");
    if let Some(Value::Object(management)) = base.get_mut("colorManagement") {
        if before != after || to_printer {
            management.remove("profile");
        }
        if to_printer {
            management.remove("preserveRgb");
            management.remove("preserveCmyk");
        }
    }
    if let Some(mode) = choice(&after) {
        super::separation::settle_stored(base, given, mode);
    }
}

/// The colour mode `keys` name, `None` when they are refused.
fn choice(keys: &Map<String, Value>) -> Option<ColorMode> {
    let pick = |key: &str| (key.to_string(), keys.get(key).cloned().unwrap_or(Value::Null));
    ColorMode::resolve("file.print", &Value::Object(["colorMode", "grayscale"].map(pick).into_iter().collect())).ok()
}
