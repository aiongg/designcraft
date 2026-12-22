//! Separations, the proof of them and Simulate Overprint: which of a job's pages are made from
//! plates, which inks print and how each is screened, and Flip and Negative for film.
//!
//! The settings are read here on every platform; [`plates`] makes the pages.

use std::ops::RangeInclusive;

use craft_prepress::{Process, normalize_name};
use designcraft_doc::Document;
use designcraft_pdf::inks::{self, InkKind};
use serde_json::{Map, Value, json};

use super::bool_opt;
use super::color::ColorMode;
use super::graphics::number;
use crate::cmd::bad;
use crate::halftone::DotShape;
use crate::{Result, Session};

#[cfg(not(target_arch = "wasm32"))]
pub(crate) mod plates;
#[cfg(test)]
#[cfg(not(target_arch = "wasm32"))]
mod gradient_tests;
#[cfg(test)]
#[cfg(not(target_arch = "wasm32"))]
mod tests;
#[cfg(not(target_arch = "wasm32"))]
pub(crate) mod traps;

/// `plateResolution`'s range, in dpi.
pub const PLATE_RESOLUTIONS: RangeInclusive<f64> = 150.0..=2400.0;
/// `plateResolution` when it isn't given.
pub const DEFAULT_PLATE_RESOLUTION: f64 = 600.0;
/// The range of an ink's `frequency`, in lines per inch.
pub const SCREEN_FREQUENCIES: RangeInclusive<f64> = 10.0..=400.0;

/// The Screening menu's choices besides Default: a frequency for every ink and a `plateResolution`.
pub const SCREEN_PRESETS: [(f64, f64); 3] = [(60.0, 600.0), (85.0, 1200.0), (150.0, 2400.0)];

/// The words of `dotShape`.
pub(crate) const DOT_SHAPES: [(&str, DotShape); 5] = [
    ("round", DotShape::Round),
    ("ellipse", DotShape::Ellipse),
    ("line", DotShape::Line),
    ("square", DotShape::Square),
    ("diamond", DotShape::Diamond),
];

/// The `dotShape` of `p`, a job or an entry of its `inks`.
fn dot_shape(id: &str, p: &Value) -> Result<Option<DotShape>> {
    let Some(given) = p.get("dotShape").filter(|v| !v.is_null()) else { return Ok(None) };
    let known = DOT_SHAPES.into_iter().find(|(word, _)| given.as_str() == Some(word));
    known.map(|(_, shape)| Some(shape)).ok_or_else(|| bad(id, format!("`dotShape`: round, ellipse, line, square or diamond, not {given}")))
}

/// Pixels a halftone cell needs a side for 17 grey levels.
#[cfg(not(target_arch = "wasm32"))]
const PIXELS_PER_CELL: f64 = 4.0;

/// Flip and Negative: how the pictures of grey pages and plates are turned for film.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Film {
    /// Left and right change places.
    pub(crate) horizontal: bool,
    /// Top and bottom change places.
    pub(crate) vertical: bool,
    pub(crate) negative: bool,
}

impl Film {
    fn parse(id: &str, p: &Value) -> Result<Self> {
        let (horizontal, vertical) = match p.get("flip") {
            None | Some(Value::Null) => (false, false),
            Some(v) => match v.as_str() {
                Some("none") => (false, false),
                Some("horizontal") => (true, false),
                Some("vertical") => (false, true),
                Some("both") => (true, true),
                _ => return Err(bad(id, format!("`flip` is one of none, horizontal, vertical, both, not {v}"))),
            },
        };
        Ok(Self { horizontal, vertical, negative: bool_opt(id, p, "negative", false)? })
    }

    fn turns(self) -> bool {
        self != Self::default()
    }

    /// The value of `flip`.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn flip_id(self) -> &'static str {
        match (self.horizontal, self.vertical) {
            (false, false) => "none",
            (true, false) => "horizontal",
            (false, true) => "vertical",
            (true, true) => "both",
        }
    }

    /// The flip as the Flip menu names it.
    pub(super) fn flip_label(self) -> &'static str {
        match (self.horizontal, self.vertical) {
            (false, false) => "None",
            (true, false) => "Horizontal",
            (false, true) => "Vertical",
            (true, true) => "Horizontal & Vertical",
        }
    }

    /// How the film reads and whether it is positive.
    pub(super) fn reading(self) -> &'static str {
        match (self.horizontal, self.vertical, self.negative) {
            (false, false, false) => "right reading with the emulsion facing you, positive",
            (true, false, false) => "wrong reading (mirrored), positive",
            (false, true, false) => "upside down, positive",
            (true, true, false) => "right reading with the emulsion facing away, positive",
            (false, false, true) => "right reading with the emulsion facing you, negative",
            (true, false, true) => "wrong reading (mirrored), negative",
            (false, true, true) => "upside down, negative",
            (true, true, true) => "right reading with the emulsion facing away, negative",
        }
    }

    /// Turns a page of grey `pixels`, a byte each and `width` a row.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn apply(self, pixels: &mut [u8], width: usize) {
        if width == 0 {
            return;
        }
        // Both flips turn the page by 180 degrees, which reverses all its pixels.
        if self.vertical {
            pixels.reverse();
        }
        if self.horizontal != self.vertical {
            pixels.chunks_exact_mut(width).for_each(<[u8]>::reverse);
        }
        if self.negative {
            pixels.iter_mut().for_each(|v| *v = 255 - *v);
        }
    }
}

/// An entry of `inks`: what the job sets for one ink.
#[derive(Clone, Debug, PartialEq)]
struct InkChoice {
    ink: String,
    print: Option<bool>,
    frequency: Option<f64>,
    angle: Option<f64>,
    shape: Option<DotShape>,
}

impl InkChoice {
    fn parse(id: &str, entry: &Value) -> Result<Self> {
        const KEYS: [&str; 5] = ["ink", "print", "frequency", "angle", "dotShape"];
        let object = entry.as_object().ok_or_else(|| bad(id, format!("bad entry of `inks`: {entry} (an object with {})", KEYS.join(", "))))?;
        if let Some(key) = object.keys().find(|key| !KEYS.contains(&key.as_str())) {
            return Err(bad(id, format!("unknown `inks` setting `{key}` (one of {})", KEYS.join(", "))));
        }
        let ink = match object.get("ink") {
            Some(Value::String(name)) if (1..=127).contains(&name.len()) && name != "All" && name != "None" => name.clone(),
            Some(v) => return Err(bad(id, format!("`inks`: {v} isn't an ink name"))),
            None => return Err(bad(id, "each entry of `inks` needs `ink`")),
        };
        let print = match object.get("print") {
            None | Some(Value::Null) => None,
            Some(Value::Bool(on)) => Some(*on),
            Some(_) => return Err(bad(id, "`inks`: `print` must be a boolean")),
        };
        let frequency = number(id, entry, "frequency", SCREEN_FREQUENCIES)?.map(tenths);
        let angle = match object.get("angle") {
            None | Some(Value::Null) => None,
            Some(v) => {
                Some(v.as_f64().filter(|a| a.is_finite()).map(turn).ok_or_else(|| bad(id, format!("`angle` is a number of degrees, not {v}")))?)
            }
        };
        Ok(Self { ink, print, frequency, angle, shape: dot_shape(id, entry)? })
    }
}

/// `lpi` to one decimal.
fn tenths(lpi: f64) -> f64 {
    (lpi * 10.0).round() / 10.0
}

/// `degrees` from 0 up to 360, to three decimals.
fn turn(degrees: f64) -> f64 {
    ((degrees.rem_euclid(360.0) * 1000.0).round() / 1000.0) % 360.0
}

fn same_ink(a: &str, b: &str) -> bool {
    normalize_name(a) == normalize_name(b)
}

/// What the pages of a job are made from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Pages {
    /// The PDF's own pages.
    Composite,
    /// A page for each plate.
    Plates,
    /// A picture of each page as its plates print it.
    Proof,
    /// A picture of each page with every ink, where overprinting inks mix.
    Overprint,
}

/// The separation, overprint and film settings of a job.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Separation {
    pub(crate) mode: ColorMode,
    pub(crate) pages: Pages,
    pub(crate) film: Film,
    /// `plateResolution`, in dpi.
    pub(crate) dpi: f64,
    /// The dots of the plates whose ink has no shape of its own.
    pub(crate) shape: DotShape,
    /// `trapping`: whether the plates are trapped.
    pub(crate) traps: bool,
    choices: Vec<InkChoice>,
}

impl Separation {
    /// The settings `p` asks for as command `id`. Settings without an effect in the job's colour
    /// mode are checked and ignored, except those that would print something else than asked for.
    pub(crate) fn parse(id: &str, p: &Value) -> Result<Self> {
        let mode = ColorMode::resolve(id, p)?;
        let choices = match p.get("inks") {
            None | Some(Value::Null) => Vec::new(),
            Some(Value::Array(entries)) => entries.iter().map(|entry| InkChoice::parse(id, entry)).collect::<Result<Vec<_>>>()?,
            Some(v) => return Err(bad(id, format!("`inks` is a list of {{ink, print, frequency, angle, dotShape}}, not {v}"))),
        };
        for (at, choice) in choices.iter().enumerate() {
            if choices.iter().take(at).any(|before| same_ink(&before.ink, &choice.ink)) {
                return Err(twice(id, &choice.ink));
            }
        }
        let film = Film::parse(id, p)?;
        let dpi = plate_resolution(id, p)?;
        let shape = dot_shape(id, p)?.unwrap_or_default();
        let traps = asks_for_traps(id, p, mode)?;
        let proof = asks_for_proof(id, p)?;
        let overprint = bool_opt(id, p, "simulateOverprint", false)?;
        let pages = match (mode, overprint) {
            (ColorMode::Separations, true) => {
                return Err(bad(id, "Simulate Overprint is for composite output; separations keep overprint on the plates"));
            }
            (ColorMode::Unchanged, true) => {
                return Err(bad(id, "`simulateOverprint` needs a composite colour mode other than Leave Unchanged"));
            }
            (_, true) => Pages::Overprint,
            (ColorMode::Separations, false) if proof => Pages::Proof,
            (ColorMode::Separations, false) => Pages::Plates,
            (_, false) => Pages::Composite,
        };
        if film.turns() {
            if !matches!(mode, ColorMode::Gray | ColorMode::Separations) {
                return Err(bad(id, "`flip` and `negative` apply to Composite Gray and separations"));
            }
            if pages == Pages::Proof {
                return Err(bad(id, "Flip and Negative apply to plates, not to a proof"));
            }
        }
        if pages == Pages::Overprint && bool_opt(id, p, "asBitmap", false)? {
            return Err(bad(id, "`asBitmap` can't be used with `simulateOverprint`: pages are already bitmaps"));
        }
        Ok(Self { mode, pages, film, dpi, shape, traps, choices })
    }

    /// The inks of the job on `doc`, whose Ink Manager settings are the job's, in the order their
    /// plates print. An ink the job names that `doc` doesn't list, as a placed graphic's may be, comes last.
    pub(crate) fn inks(&self, id: &str, doc: &Document) -> Result<Vec<JobInk>> {
        let mut out: Vec<JobInk> = inks::ink_list(doc)
            .into_iter()
            .map(|ink| {
                let own_plate = ink.plate.as_deref().is_some_and(|plate| same_ink(plate, &ink.name));
                JobInk { print: ink.print, own_plate, ..JobInk::new(doc, ink.name, ink.kind) }
            })
            .collect();
        let mut set = vec![false; out.len()];
        for choice in &self.choices {
            let exact = out.iter().position(|ink| same_ink(&ink.name, &choice.ink));
            // A process ink in any case, unless a spot has that name.
            let at = exact.or_else(|| {
                let process = designcraft_doc::process_ink_name(&choice.ink)?;
                out.iter().position(|ink| ink.name == process)
            });
            let at = at.unwrap_or_else(|| {
                let name = normalize_name(&choice.ink).into_owned();
                out.push(JobInk { own_plate: !doc.inks.all_to_process, ..JobInk::new(doc, name, InkKind::Other) });
                set.push(false);
                out.len() - 1
            });
            let (Some(ink), Some(set)) = (out.get_mut(at), set.get_mut(at)) else { continue };
            if std::mem::replace(set, true) {
                return Err(twice(id, &ink.name));
            }
            ink.print = choice.print.unwrap_or(ink.print);
            ink.frequency = choice.frequency.or(ink.frequency);
            ink.angle = choice.angle.unwrap_or(ink.angle);
            ink.shape = choice.shape;
        }
        if self.pages == Pages::Plates {
            // An ink without a plate of its own has no screen: what is stored for it waits for one.
            out.iter().filter(|ink| ink.print && ink.own_plate).try_for_each(|ink| check_frequency(id, ink, self.dpi))?;
        }
        Ok(out)
    }

    /// The job's screens on its `inks`, as the Screening menu names them.
    pub(super) fn screening(&self, inks: &[JobInk]) -> String {
        let turned = self.choices.iter().any(|choice| choice.angle.is_some());
        let every = |frequency: Option<f64>| !turned && inks.iter().filter(|ink| ink.own_plate).all(|ink| ink.frequency == frequency);
        if every(None) {
            return "Default".into();
        }
        // The presets are round dots.
        let round = self.shape == DotShape::Round && inks.iter().all(|ink| ink.shape.is_none_or(|shape| shape == DotShape::Round));
        if round && self.choices.iter().all(|choice| choice.angle.is_none() && choice.frequency.is_none()) {
            return "As in Ink Manager".into();
        }
        let preset = SCREEN_PRESETS.into_iter().find(|&(lpi, dpi)| round && dpi == self.dpi && every(Some(lpi)));
        preset.map_or_else(|| "Custom".into(), |(lpi, dpi)| format!("{lpi} lpi / {dpi} dpi"))
    }
}

impl Separation {
    /// Says which dot shapes the job asks for in vain, because only a plate with a frequency has dots.
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn shape_warnings(&self, inks: &[JobInk]) -> Vec<String> {
        if self.pages != Pages::Plates {
            return Vec::new();
        }
        let printed = || inks.iter().filter(|ink| ink.print && ink.own_plate);
        let unscreened = printed().filter(|ink| ink.shape.is_some() && ink.frequency.is_none());
        let mut out: Vec<String> = unscreened.map(|ink| format!("dotShape has no effect on {}: no frequency", ink.name)).collect();
        if self.shape != DotShape::Round && printed().all(|ink| ink.frequency.is_none()) {
            out.push("dotShape has no effect: no ink has a frequency".into());
        }
        out
    }
}

/// `plateResolution` of `p`, in dpi.
pub(crate) fn plate_resolution(id: &str, p: &Value) -> Result<f64> {
    Ok(number(id, p, "plateResolution", PLATE_RESOLUTIONS)?.unwrap_or(DEFAULT_PLATE_RESOLUTION))
}

/// Whether `p` asks for traps, which only plates get.
fn asks_for_traps(id: &str, p: &Value, mode: ColorMode) -> Result<bool> {
    match p.get("trapping") {
        None | Some(Value::Null) => Ok(false),
        Some(v) => match v.as_str() {
            Some("off") => Ok(false),
            Some("builtIn") if mode == ColorMode::Separations => Ok(true),
            Some("builtIn") => Err(bad(id, "`trapping` applies to separations only: composite output is never trapped")),
            Some("inRip") => Err(bad(id, "In-RIP trapping isn't available in this build")),
            _ => Err(bad(id, format!("`trapping` is one of off, builtIn, not {v}"))),
        },
    }
}

/// Whether `p` asks for a proof of the plates where it asks for separations.
pub(super) fn asks_for_proof(id: &str, p: &Value) -> Result<bool> {
    match p.get("separationsOutput") {
        None | Some(Value::Null) => Ok(false),
        Some(v) => match v.as_str() {
            Some("plates") => Ok(false),
            Some("proof") => Ok(true),
            _ => Err(bad(id, format!("`separationsOutput` is one of plates, proof, not {v}"))),
        },
    }
}

fn twice(id: &str, ink: &str) -> crate::EngineError {
    bad(id, format!("`inks` names `{ink}` twice"))
}

/// Refuses a screen whose dots would be smaller than two pixels.
fn check_frequency(id: &str, ink: &JobInk, dpi: f64) -> Result<()> {
    match ink.frequency {
        Some(lpi) if lpi > dpi / 2.0 => Err(bad(id, format!("`frequency` {lpi} lpi is too high for {dpi} dpi (`inks`: {})", ink.name))),
        _ => Ok(()),
    }
}

/// Refuses the separation, overprint and film settings in `p` that `file.print` would refuse whatever
/// the document's inks are, for the Print dialog. A screen too fine for the plates depends on them.
pub fn check_print_separations(p: &Value) -> Result<()> {
    Separation::parse("file.print", p).map(drop)
}

/// The screen the Ink Manager gives ink `name` in the document: its frequency in lines per inch, `None`
/// when the output device screens it, and its angle. Rounded as [`InkChoice`] rounds the job's.
fn document_screen(doc: &Document, name: &str) -> (Option<f64>, f64) {
    let screen = inks::screen(doc, name);
    (screen.frequency.map(|lpi| tenths(f64::from(lpi))), turn(f64::from(screen.angle)))
}

/// The screen angle of an ink nothing sets one for.
fn default_angle(kind: InkKind) -> f64 {
    match kind {
        InkKind::Process(Process::Cyan) => 105.0,
        InkKind::Process(Process::Magenta) => 75.0,
        InkKind::Process(Process::Yellow) => 90.0,
        InkKind::Process(Process::Black) | InkKind::Spot | InkKind::Other => 45.0,
    }
}

/// An ink of a job.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct JobInk {
    pub(crate) name: String,
    pub(crate) kind: InkKind,
    /// Whether its plate prints.
    pub(crate) print: bool,
    /// Whether it has a plate: a spot printed as process colour or on another ink's plate has none.
    pub(crate) own_plate: bool,
    /// Lines per inch of its halftone; `None` leaves screening to the device.
    pub(crate) frequency: Option<f64>,
    pub(crate) angle: f64,
    /// Its dots, when the job sets them for this ink: else they are the job's.
    pub(crate) shape: Option<DotShape>,
}

impl JobInk {
    fn new(doc: &Document, name: String, kind: InkKind) -> Self {
        let (frequency, angle) = document_screen(doc, &name);
        let print = inks::prints(doc, &name);
        Self { name, kind, print, own_plate: true, frequency, angle, shape: None }
    }
}

/// `file.printInks`: the inks a job prints plates of, with the document's settings.
pub(super) fn print_inks(s: &mut Session, p: &Value) -> Result<Value> {
    const ID: &str = "file.printInks";
    let doc = &s.doc()?.doc;
    let all = match p.get("allSpotsToProcess") {
        None | Some(Value::Null) => doc.inks.all_to_process,
        Some(_) => bool_opt(ID, p, "allSpotsToProcess", false)?,
    };
    let doc = super::color::with_all_spots(doc, all);
    let plates: Vec<Option<String>> = inks::ink_list(&doc).into_iter().map(|ink| ink.plate).collect();
    let inks: Vec<Value> = Separation::parse(ID, &json!({}))?
        .inks(ID, &doc)?
        .into_iter()
        .zip(plates)
        .map(|(ink, plate)| {
            let kind = match ink.kind {
                InkKind::Process(_) => "process",
                InkKind::Spot => "spot",
                InkKind::Other => "other",
            };
            json!({
                "name": ink.name, "kind": kind, "print": ink.print, "plate": plate,
                "frequency": ink.frequency, "angle": ink.angle, "defaultAngle": default_angle(ink.kind),
            })
        })
        .collect();
    Ok(json!({"inks": inks, "allSpotsToProcess": all}))
}

/// Makes stored settings `base` ready for the job's own keys `given` to merge over them, where the
/// job prints in `mode`: a stored choice that this mode refuses belongs to the mode it was stored
/// with. Keys of `given` stay for the command to refuse.
pub(super) fn settle_stored(base: &mut Map<String, Value>, given: &Map<String, Value>, mode: ColorMode) {
    let proof = given.get("separationsOutput").or_else(|| base.get("separationsOutput")).and_then(Value::as_str) == Some("proof");
    let film = match mode {
        ColorMode::Gray => true,
        ColorMode::Separations => !proof,
        ColorMode::Unchanged | ColorMode::Rgb | ColorMode::Cmyk => false,
    };
    if !film {
        base.remove("flip");
        base.remove("negative");
    }
    if matches!(mode, ColorMode::Unchanged | ColorMode::Separations) {
        base.remove("simulateOverprint");
    }
    if mode != ColorMode::Separations {
        base.remove("trapping");
    }
}
