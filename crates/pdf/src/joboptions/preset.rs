//! A parsed job-options file as the options of a PDF export preset.
//!
//! A setting the file doesn't name stays out of the preset. One this export can't do as asked is
//! left out, or replaced by the nearest it can do, and a note says so. Every setting of the file
//! is in the preset or in a note, unless it asks for nothing or the file isn't using it itself
//! (the JPEG settings beside a ZIP filter, say).

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};

use designcraft_color::cms::{ProfileKind, SRGB, profiles};
use designcraft_doc::OutputParams;
use serde_json::{Map, Value as Json, json};

use super::{JobOptions, Value};
use crate::{Compatibility, MONO_CODECS, MonoCodec, ProfilePolicy, Standard};

/// The export options of a job-options file.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Imported {
    /// Keys and values of `file.exportPdf`.
    pub params: OutputParams,
    /// `<setting>: <what was done>`, for each setting left out or changed.
    pub notes: Vec<String>,
}

/// Resolutions an image class can be downsampled to, in ppi, and the threshold above which it is.
const PPI: (f64, f64) = (9.0, 2400.0);
/// The threshold as a multiple of the resolution.
const THRESHOLD: (f64, f64) = (1.0, 10.0);
/// The mark weight and offset the Export PDF dialog takes, in points.
const MARK_WEIGHT: (f64, f64) = (0.05, 2.0);
const MARK_OFFSET: (f64, f64) = (0.0, 72.0);
/// The longest output condition, identifier and registry name, in characters.
const MAX_CONDITION: usize = 100;
/// The longest name of a profile or a flattener preset, in characters.
const MAX_NAME: usize = 200;
/// The most characters of a name or text a note repeats, and the most names it lists.
const MAX_SHOWN: usize = 60;
const MAX_LISTED: usize = 100;

/// The quantization factor of each image quality.
const QUALITIES: [(f64, &str); 5] = [(2.4, "minimum"), (1.3, "low"), (0.76, "medium"), (0.4, "high"), (0.15, "maximum")];

/// Settings that ask for something this export doesn't do when they are `true`.
const NOT_DONE: [(&str, &str); 11] = [
    ("AddColorBars", "color bars are not available"),
    ("AddRegMarks", "registration marks are not available"),
    ("CreateJDFFile", "job tickets are not written"),
    ("CreateJobTicket", "job tickets are not written"),
    ("IncludeInteractive", "buttons, video and sound are not set by a preset for print"),
    ("IncludeSlug", "the slug area is not exported"),
    ("OmitPlacedBitmaps", "OPI is not available, placed images are exported"),
    ("OmitPlacedEPS", "OPI is not available, placed EPS files are exported"),
    ("OmitPlacedPDF", "OPI is not available, placed PDF files are exported"),
    ("PreserveEditing", "editing data is not kept in a PDF"),
    ("PreserveOPIComments", "OPI is not available"),
];

/// Settings that are `true` or `false` in both programs.
const SAME: [(&str, &str); 9] = [
    ("AsReaderSpreads", "spreads"),
    ("DoThumbnails", "thumbnails"),
    ("FlattenerIgnoreSpreadOverrides", "ignoreSpreadOverrides"),
    ("GenerateStructure", "tagged"),
    ("IncludeBookmarks", "bookmarks"),
    ("IncludeGuidesGrids", "guides"),
    ("IncludeHyperlinks", "hyperlinks"),
    ("IncludeNonPrinting", "includeNonPrinting"),
    ("Optimize", "fastWebView"),
];

/// Settings of the file itself, which ask nothing of an export.
const ABOUT_THE_FILE: [&str; 5] = ["CoreDistVersion", "Description", "Namespace", "OtherNamespaces", "sRGBProfile"];

/// Whether `c` is an invisible mark that turns the direction of the text around it.
pub fn turns_text(c: char) -> bool {
    matches!(c, '\u{61c}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
}

/// `text` as a note shows it: cut, and without control characters and marks that turn text.
fn shown(text: &str) -> String {
    let mut out: String = text.trim().chars().filter(|c| !c.is_control() && !turns_text(*c)).take(MAX_SHOWN + 1).collect();
    if out.chars().count() > MAX_SHOWN {
        out.pop();
        out.push('…');
    }
    out
}

/// Whether a setting's key, of a job-options file or of a preset, is about passwords or what they allow. Its value is
/// never shown or kept.
pub fn is_security(key: &str) -> bool {
    let key = key.to_lowercase();
    ["password", "permission", "encrypt", "security"].iter().any(|word| key.contains(word))
}

fn within(v: f64, (lo, hi): (f64, f64)) -> bool {
    (lo..=hi).contains(&v)
}

/// Whether `value` asks for nothing: off, none, the default, or empty.
fn asks_nothing(value: &Value) -> bool {
    match value {
        Value::Bool(on) => !on,
        Value::Name(s) | Value::Str(s) => {
            let s = s.trim();
            s.is_empty() || ["none", "default", "off", "ok", "na", "false"].iter().any(|word| s.eq_ignore_ascii_case(word))
        }
        Value::Array(items) => items.iter().all(|v| *v == Value::Num(0.0) || *v == Value::Bool(true) || asks_nothing(v)),
        Value::Dict(map) => map.values().all(asks_nothing),
        Value::Num(_) | Value::Code => false,
    }
}

/// The settings, remembering which were read, and the notes.
struct Reader<'a> {
    /// The blocks the settings are in, in the order they are looked up.
    blocks: Vec<&'a BTreeMap<String, Value>>,
    read: RefCell<BTreeSet<String>>,
    /// The settings read that two blocks have with different values.
    doubled: RefCell<BTreeSet<String>>,
    notes: RefCell<Vec<String>>,
}

impl<'a> Reader<'a> {
    fn note(&self, key: &str, what: impl std::fmt::Display) {
        self.notes.borrow_mut().push(format!("{key}: {what}"));
    }

    fn value(&self, key: &str) -> Option<&'a Value> {
        self.read.borrow_mut().insert(key.to_owned());
        let mut values = self.blocks.iter().filter_map(|map| map.get(key));
        let first = values.next()?;
        if values.any(|other| other != first) {
            self.doubled.borrow_mut().insert(key.to_owned());
        }
        Some(first)
    }

    /// `value` of `key` when it has the type `read` wants, else a note.
    fn typed<T>(&self, key: &str, what: &str, read: impl Fn(&'a Value) -> Option<T>) -> Option<T> {
        let value = self.value(key)?;
        let typed = read(value);
        if typed.is_none() {
            self.note(key, format!("not {what}, not used"));
        }
        typed
    }

    fn flag(&self, key: &str) -> Option<bool> {
        self.typed(key, "true or false", |v| match v {
            Value::Bool(on) => Some(*on),
            Value::Name(s) if s.eq_ignore_ascii_case("true") => Some(true),
            Value::Name(s) if s.eq_ignore_ascii_case("false") => Some(false),
            _ => None,
        })
    }

    /// The number `key` when it is in `range`.
    fn number(&self, key: &str, range: (f64, f64), unit: &str) -> Option<f64> {
        let n = self.typed(key, "a number", |v| if let Value::Num(n) = v { Some(*n) } else { None })?;
        // Infinite when the file's number is too large for one.
        if within(n, range) {
            return Some(n);
        }
        self.note(key, format!("{} is not from {} to {}{unit}, not used", shown(&n.to_string()), range.0, range.1));
        None
    }

    /// A name, which some files write as a string.
    fn word(&self, key: &str) -> Option<&'a str> {
        self.typed(key, "a name", |v| if let Value::Name(s) | Value::Str(s) = v { Some(s.trim()) } else { None })
    }

    /// `key` as one of `choices`: file word to option.
    fn choice<T: Copy>(&self, key: &str, choices: &[(&str, T)]) -> Option<T> {
        let word = self.word(key)?;
        let found = choices.iter().find(|c| c.0.eq_ignore_ascii_case(word)).map(|c| c.1);
        if found.is_none() {
            self.note(key, format!("`{}` is not known, not used", shown(word)));
        }
        found
    }

    /// The profile `key` names, when it names one.
    fn profile_name(&self, key: &str) -> Option<&'a str> {
        let name = self.word(key)?;
        let id = name.trim_matches(['(', ')']);
        if ["", "none", "use output condition identifier"].iter().any(|none| id.eq_ignore_ascii_case(none)) {
            return None;
        }
        if !is_name(name) {
            self.note(key, format!("{} can't be a profile's name, not used", shown(name)));
            return None;
        }
        Some(name)
    }

    /// `key` is of no use beside the other settings of the file.
    fn inactive(&self, key: &str) {
        self.read.borrow_mut().insert(key.to_owned());
    }

    /// The quality of the JPEG settings `key`.
    fn quality(&self, key: &str) -> Option<&'static str> {
        let factor = self.typed(key, "JPEG settings", |v| match v {
            Value::Dict(map) => Some(map.iter().find(|(k, _)| k.eq_ignore_ascii_case("QFactor")).map(|(_, v)| v)),
            _ => None,
        })??;
        let Value::Num(factor) = factor else {
            self.note(key, "its quality is not a number, not used");
            return None;
        };
        if !factor.is_finite() || *factor <= 0.0 {
            self.note(key, "its quality is not above 0, not used");
            return None;
        }
        let distance = |q: f64| (q - factor).abs();
        let (exact, nearest) = QUALITIES.into_iter().min_by(|a, b| distance(a.0).total_cmp(&distance(b.0)))?;
        if distance(exact) > 0.005 {
            self.note(key, format!("image quality {} is written as {nearest}", shown(&factor.to_string())));
        }
        Some(nearest)
    }
}

/// The standard the file asks for: `None` when it says nothing. The compliance list decides, and
/// the older flags only without one.
fn standard(r: &Reader) -> Option<Standard> {
    let list = r.typed("CheckCompliance", "a list of standards", |v| match v {
        Value::Array(items) => items.iter().map(as_text).collect::<Option<Vec<&str>>>(),
        v => as_text(v).map(|name| vec![name]),
    });
    let flags = [("PDFX1aCheck", Standard::PdfX1a), ("PDFX3Check", Standard::PdfX3)].map(|(key, standard)| (key, r.flag(key), standard));
    let Some(list) = list else {
        let asked = flags.iter().find(|f| f.1 == Some(true)).map(|f| f.2);
        return asked.or_else(|| flags.iter().any(|f| f.1.is_some()).then_some(Standard::None));
    };
    let mut asked = list.into_iter().filter(|name| !name.trim().is_empty() && !name.trim().eq_ignore_ascii_case("none"));
    let first = asked.next();
    let more: Vec<String> = asked.take(MAX_LISTED).map(shown).collect();
    if !more.is_empty() {
        r.note("CheckCompliance", format!("a file meets one standard; {} not used", more.join(", ")));
    }
    let found = first.map_or(Standard::None, |name| {
        let id: String = name.chars().filter(char::is_ascii_alphanumeric).collect::<String>().to_lowercase();
        let (standard, exact) = if id.starts_with("pdfx1a") {
            (Standard::PdfX1a, !id.ends_with("2001"))
        } else if id.starts_with("pdfx3") {
            (Standard::PdfX3, !id.ends_with("2002"))
        } else if id.starts_with("pdfx4") {
            (Standard::PdfX4, true)
        } else if id.starts_with("pdfa") {
            (Standard::PdfA2b, id.starts_with("pdfa2b"))
        } else {
            r.note("CheckCompliance", format!("{} is not available, no standard is set", shown(name)));
            return Standard::None;
        };
        if !exact {
            let edition = if standard.flattens() { ":2003" } else { "" };
            r.note("CheckCompliance", format!("{} is written as {}{edition}", shown(name), standard.label()));
        }
        standard
    });
    for (key, _, _) in flags.iter().filter(|f| f.1 == Some(true) && f.2 != found) {
        r.note(key, "CheckCompliance decides the standard, not used");
    }
    Some(found)
}

fn as_text(v: &Value) -> Option<&str> {
    if let Value::Name(s) | Value::Str(s) = v { Some(s) } else { None }
}

fn text(v: &Value) -> &str {
    as_text(v).unwrap_or_default()
}

/// Whether a preset can keep `name` as the name of a profile or a flattener preset.
fn is_name(name: &str) -> bool {
    name.chars().count() <= MAX_NAME && !name.chars().any(char::is_control)
}

/// The PDF version, one `standard` can be, and whether the file asks for one without transparency.
fn version(r: &Reader, standard: Standard) -> (Option<Compatibility>, bool) {
    const KEY: &str = "CompatibilityLevel";
    let Some(level) = r.number(KEY, (1.0, 9.9), "") else { return (None, false) };
    let versions = Standard::None.versions();
    let number = |c: &Compatibility| c.id().parse::<f64>().unwrap_or_default();
    let distance = |c: &Compatibility| (number(c) - level).abs();
    let Some(mut version) = versions.iter().copied().min_by(|a, b| distance(a).total_cmp(&distance(b))) else { return (None, false) };
    let old = version == Compatibility::Pdf13;
    let mut why = None;
    if distance(&version) > 0.005 {
        why = Some(String::new());
    }
    if !standard.versions().contains(&version) {
        version = standard.default_version();
        why = Some(format!(" for {}", standard.label()));
    }
    if let Some(why) = why {
        r.note(KEY, format!("PDF {} is written as PDF {}{why}", shown(&level.to_string()), version.id()));
    }
    (Some(version), old)
}

/// Compression of one class of images: `Color`, `Gray` or `Mono` as the file's keys name it.
fn images(r: &Reader, class: &str) -> Map<String, Json> {
    let mut out = Map::new();
    downsampling(r, class, &mut out);
    if class == "Mono" {
        mono_codec(r, &mut out)
    } else {
        codec(r, class, &mut out)
    }
    out
}

fn downsampling(r: &Reader, class: &str, out: &mut Map<String, Json>) {
    let kinds = [("Average", "average"), ("Bicubic", "bicubic"), ("Subsample", "subsample"), ("None", "none")];
    let kind = r.choice(&format!("{class}ImageDownsampleType"), &kinds);
    let threshold_key = format!("{class}ImageDownsampleThreshold");
    let threshold = r.number(&threshold_key, THRESHOLD, "");
    let ppi = r.number(&format!("{class}ImageResolution"), PPI, " ppi");
    // A file that says how to downsample, but not whether to, does: that is the setting's default.
    let on = r.flag(&format!("Downsample{class}Images")).or((kind.is_some() || ppi.is_some()).then_some(true));
    if let Some(on) = on {
        out.insert("downsample".into(), json!(if on { kind.unwrap_or("bicubic") } else { "none" }));
    }
    let Some(ppi) = ppi else {
        if threshold.is_some() && on != Some(false) {
            r.note(&threshold_key, "the file has no resolution it applies to, not used");
        }
        return;
    };
    let above = (ppi * threshold.unwrap_or(1.5)).round();
    if above > PPI.1 && threshold.is_some() {
        r.note(&threshold_key, format!("images above {} ppi are downsampled, not above {above}", PPI.1));
    }
    out.insert("ppi".into(), json!(ppi));
    out.insert("abovePpi".into(), json!(above.clamp(PPI.0, PPI.1)));
}

fn mono_codec(r: &Reader, out: &mut Map<String, Json>) {
    let codecs = [("CCITTFaxEncode", "ccitt"), ("FlateEncode", "zip"), ("LZWEncode", "zip"), ("RunLengthEncode", "runLength")];
    let codec = r.choice("MonoImageFilter", &codecs);
    let fax = r.typed("MonoImageDict", "CCITT settings", |v| if let Value::Dict(map) = v { Some(map) } else { None });
    let group3 = fax.is_some_and(|map| matches!(map.get("K"), Some(Value::Num(k)) if *k >= 0.0));
    let codec = match (r.flag("EncodeMonoImages"), codec) {
        (Some(false), _) => {
            r.note("EncodeMonoImages", "images are always compressed, ZIP without loss is used");
            "zip"
        }
        (_, None) => return,
        (_, Some("ccitt")) if group3 && MONO_CODECS.contains(&MonoCodec::CcittG3) => "ccittG3",
        (_, Some("ccitt")) => {
            if group3 {
                r.note("MonoImageDict", "CCITT Group 3 is not available, Group 4 is used");
            }
            "ccittG4"
        }
        (_, Some(codec)) => codec,
    };
    out.insert("compression".into(), json!(codec));
}

/// The codec of color or grayscale images, and the quality of a JPEG.
fn codec(r: &Reader, class: &str, out: &mut Map<String, Json>) {
    let (encode, filter, strategy) = (format!("Encode{class}Images"), format!("{class}ImageFilter"), format!("{class}ImageAutoFilterStrategy"));
    let automatic = r.flag(&format!("AutoFilter{class}Images"));
    let jpeg2000 = r.choice(&strategy, &[("JPEG", false), ("JPEG2000", true)]);
    let codec = r.choice(&filter, &[("DCTEncode", "jpeg"), ("FlateEncode", "zip"), ("LZWEncode", "zip"), ("JPXEncode", "jpeg2000")]);
    let (settings, automatic_settings) = (format!("{class}ImageDict"), format!("{class}ACSImageDict"));
    // A file has the settings of the codecs it isn't using too.
    for unused in [&settings, &automatic_settings, &format!("JPEG2000{settings}"), &format!("JPEG2000{automatic_settings}")] {
        r.inactive(unused);
    }
    let (codec, settings) = match (r.flag(&encode), automatic, codec) {
        (Some(false), ..) => {
            r.note(&encode, "images are always compressed, ZIP without loss is used");
            ("zip", None)
        }
        (_, Some(true), _) => {
            if jpeg2000 == Some(true) {
                r.note(&strategy, "JPEG 2000 is not available, the automatic compression uses JPEG or ZIP");
            }
            ("auto", Some(automatic_settings))
        }
        (_, _, Some("jpeg2000")) => {
            r.note(&filter, "JPEG 2000 is not available, ZIP without loss is used");
            ("zip", None)
        }
        (_, _, Some("jpeg")) => ("jpeg", Some(settings)),
        (_, _, Some(codec)) => (codec, None),
        (_, _, None) => return,
    };
    out.insert("compression".into(), json!(codec));
    if let Some(quality) = settings.and_then(|key| r.quality(&key)) {
        out.insert("quality".into(), json!(quality));
    }
}

/// What the file's colours become.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Target {
    Keep,
    Cmyk,
    Rgb,
}

/// Where a file takes a CMYK profile from. An export takes it by name, or uses the document's.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Selector {
    Unset,
    Name,
    Document,
    Working,
    Rgb,
}

const SELECTORS: [(&str, Selector); 6] = [
    ("NA", Selector::Unset),
    ("UseName", Selector::Name),
    ("WorkingCMYK", Selector::Working),
    ("DocumentCMYK", Selector::Document),
    ("WorkingRGB", Selector::Rgb),
    ("DocumentRGB", Selector::Rgb),
];

impl Selector {
    /// What is done instead, when no profile is named and this asks for another than the document's.
    fn not_followed(self) -> Option<&'static str> {
        match self {
            Selector::Unset | Selector::Document => None,
            Selector::Name => Some("no profile is named, the document's CMYK profile is used"),
            Selector::Working => Some("the document's CMYK profile is used, not the working space"),
            Selector::Rgb => Some("the profile has to be a CMYK one, the document's is used"),
        }
    }
}

/// Whether a colour profile of that name is here, and whether it is a CMYK one.
fn profile(name: &str) -> Option<bool> {
    profiles().into_iter().find(|p| p.name == name).map(|p| p.kind == ProfileKind::Cmyk)
}

/// Color conversion, the destination and the profiles in the file.
fn colours(r: &Reader) -> Map<String, Json> {
    const STRATEGY: &str = "ColorConversionStrategy";
    let mut out = Map::new();
    let convert = r.choice("ConvertColors", &[("NoConversion", Target::Keep), ("ConvertToCMYK", Target::Cmyk), ("ConvertToRGB", Target::Rgb)]);
    // The second value: whether every colour gets a profile. Two of the names are spelled two ways in the documentation.
    let strategy = r.choice(
        STRATEGY,
        &[
            ("LeaveColorUnchanged", (Target::Keep, false)),
            ("LeaveColorsUnchanged", (Target::Keep, false)),
            ("UseDeviceIndependentColor", (Target::Keep, true)),
            ("UseDeviceIndependentColorForImages", (Target::Keep, false)),
            ("sRGB", (Target::Rgb, false)),
            ("RGB", (Target::Rgb, false)),
            ("CMYK", (Target::Cmyk, false)),
        ],
    );
    // The strategy counts where the two contradict each other: the design applications then drop their own key.
    let common = strategy.map(|s| s.0).filter(|s| convert != Some(*s));
    let Some(target) = common.or(convert) else { return out };
    if common.is_some() && convert.is_some_and(|c| c != Target::Keep) {
        r.note("ConvertColors", format!("{STRATEGY} says otherwise and decides, not used"));
    }
    let leaves_cmyk = r.choice("UntaggedCMYKHandling", &[("LeaveUntagged", true), ("UseDocumentProfile", false)]);
    let leaves_rgb = r.choice("UntaggedRGBHandling", &[("LeaveUntagged", true), ("UseDocumentProfile", false)]);
    let include = r.flag("IncludeProfiles");
    let selector = r.choice("DestinationProfileSelector", &SELECTORS);
    let named = r.profile_name("DestinationProfileName").filter(|_| matches!(selector, None | Some(Selector::Name)));

    let preserves = leaves_cmyk.unwrap_or(common.is_some());
    out.insert(
        "conversion".into(),
        json!(match target {
            Target::Keep => "none",
            Target::Cmyk if preserves => "preserveNumbers",
            Target::Cmyk | Target::Rgb => "destination",
        }),
    );
    match (target, named) {
        (Target::Keep, _) => {}
        (Target::Rgb, name) => {
            if let Some(name) = name.filter(|name| *name != SRGB) {
                r.note("DestinationProfileName", format!("RGB colors are converted to {SRGB}, not {}", shown(name)));
            } else if selector.is_some_and(|s| !matches!(s, Selector::Unset | Selector::Name)) {
                r.note("DestinationProfileSelector", format!("RGB colors are converted to {SRGB}"));
            }
            out.insert("destination".into(), json!(SRGB));
        }
        (Target::Cmyk, Some(name)) => {
            if profile(name) == Some(false) {
                r.note("DestinationProfileName", format!("{} is not a CMYK profile, the document's is used", shown(name)));
            } else {
                out.insert("destination".into(), json!(name));
            }
        }
        (Target::Cmyk, None) => {
            if let Some(why) = selector.and_then(Selector::not_followed) {
                r.note("DestinationProfileSelector", why);
            }
        }
    }
    let policy = match include {
        None if target == Target::Keep && strategy.is_some_and(|s| s.1) => ProfilePolicy::All,
        None => return out,
        Some(false) => ProfilePolicy::None,
        Some(true) if target != Target::Keep => ProfilePolicy::Destination,
        Some(true) if !leaves_cmyk.unwrap_or(true) => ProfilePolicy::All,
        Some(true) if leaves_rgb.unwrap_or(false) => ProfilePolicy::TaggedSource,
        Some(true) => ProfilePolicy::RgbAndTaggedCmyk,
    };
    out.insert("profiles".into(), json!(policy.id()));
    out
}

/// The output intent of a PDF/X file.
fn output_intent(r: &Reader, standard: Standard, out: &mut Map<String, Json>) {
    const PROFILE: &str = "PDFXOutputIntentProfile";
    let texts =
        [("PDFXOutputCondition", "outputCondition"), ("PDFXOutputConditionIdentifier", "outputConditionId"), ("PDFXRegistryName", "registry")];
    let selector = r.choice("PDFXOutputIntentProfileSelector", &SELECTORS);
    let named = r.profile_name(PROFILE);
    if !standard.is_pdfx() {
        let given = texts.iter().map(|t| t.0).filter(|key| r.value(key).is_some_and(|v| !asks_nothing(v)));
        for key in named.map(|_| PROFILE).into_iter().chain(given) {
            r.note(key, "an output intent is written in PDF/X files only, not used");
        }
        return;
    }
    if let Some(why) = selector.and_then(Selector::not_followed).filter(|_| selector != Some(Selector::Name) || named.is_none()) {
        r.note("PDFXOutputIntentProfileSelector", why);
    }
    if let Some(name) = named.filter(|_| matches!(selector, None | Some(Selector::Name))) {
        if profile(name) == Some(false) {
            r.note(PROFILE, format!("{} is not a CMYK profile, not used", shown(name)));
        } else {
            out.insert("outputIntent".into(), json!(name));
        }
    }
    for (key, option) in texts {
        let Some(said) = r.word(key).filter(|t| !t.is_empty()) else { continue };
        if said.chars().any(char::is_control) || said.chars().count() > MAX_CONDITION {
            r.note(key, format!("longer than {MAX_CONDITION} characters or not one line of text, not used"));
        } else {
            out.insert(option.into(), json!(said));
        }
    }
}

/// The flattener preset the file names, `high` when it names none.
fn flattener(r: &Reader) -> String {
    const KEY: &str = "FlattenerPreset";
    let Some(map) = r.typed(KEY, "a flattener preset", |v| if let Value::Dict(map) = v { Some(map) } else { None }) else {
        return "high".to_owned();
    };
    let said = |key: &str| map.get(key).map(|v| text(v).trim()).filter(|t| !t.is_empty());
    match said("PresetSelector") {
        Some("LowResolution") => "low".to_owned(),
        Some("MediumResolution") => "medium".to_owned(),
        Some("HighResolution") | None => "high".to_owned(),
        Some("UseName") => match said("PresetName").filter(|name| is_name(name)) {
            Some(name) => name.to_owned(),
            None => {
                r.note(KEY, "it has no usable name, High Resolution is used");
                "high".to_owned()
            }
        },
        Some(other) => {
            r.note(KEY, format!("`{}` is not known, High Resolution is used", shown(other)));
            "high".to_owned()
        }
    }
}

/// Printer's marks and the bleed.
fn marks_and_bleed(r: &Reader, params: &mut Map<String, Json>) {
    let mut marks = Map::new();
    for (key, option) in [("AddCropMarks", "crop"), ("AddBleedMarks", "bleed"), ("AddPageInfo", "pageInfo")] {
        if let Some(on) = r.flag(key) {
            marks.insert(option.into(), json!(on));
        }
    }
    for (key, option, range) in [("MarksWeight", "weight", MARK_WEIGHT), ("MarksOffset", "offset", MARK_OFFSET)] {
        if let Some(points) = r.number(key, range, " points") {
            marks.insert(option.into(), json!(points));
        }
    }
    if !marks.is_empty() {
        params.insert("marks".into(), Json::Object(marks));
    }
    if let Some(kind) = r.word("PageMarksFile").filter(|kind| *kind != "RomanDefault") {
        r.note("PageMarksFile", format!("`{}` marks are not available, the standard marks are used", shown(kind)));
    }

    const OFFSET: &str = "BleedOffset";
    let own = r.typed(OFFSET, "four numbers", |v| match v {
        Value::Array(items) if items.len() == 4 => {
            items.iter().map(|v| if let Value::Num(n) = v { Some(*n) } else { None }).collect::<Option<Vec<f64>>>()
        }
        _ => None,
    });
    let own = own.is_some_and(|sides| sides.iter().any(|side| *side != 0.0));
    let bleed = match (r.flag("UseDocumentBleed"), own) {
        (Some(true), _) => Some(true),
        (_, true) => {
            r.note(OFFSET, "an export has no bleed of its own, the document's is used");
            Some(true)
        }
        (given, false) => given,
    };
    if let Some(bleed) = bleed {
        params.insert("bleed".into(), json!(bleed));
    }
}

/// Fonts: how much of one is embedded.
fn fonts(r: &Reader, params: &mut Map<String, Json>) {
    let percent = r.number("MaxSubsetPct", (0.0, 100.0), "%");
    let percent = match r.flag("SubsetFonts") {
        Some(false) => Some(0.0),
        Some(true) => Some(percent.unwrap_or(100.0)),
        None => percent,
    };
    if let Some(percent) = percent {
        params.insert("fontSubsetPercent".into(), json!(percent));
    }
    if r.flag("EmbedAllFonts") == Some(false) {
        r.note("EmbedAllFonts", "every font is embedded");
    }
    for key in ["AlwaysEmbed", "NeverEmbed"] {
        // The list may start with whether it adds to the program's own.
        let is_item = |v: &Value| as_text(v).is_some() || matches!(v, Value::Bool(_));
        let names = r.typed(key, "a list of fonts", |v| match v {
            Value::Array(items) if items.iter().all(is_item) => Some(items),
            _ => None,
        });
        let names: Vec<String> = names.into_iter().flatten().map(text).filter(|n| !n.trim().is_empty()).map(shown).collect();
        if !names.is_empty() {
            r.note(key, format!("every font is embedded, also {}", listed(&names)));
        }
    }
}

/// `names` in a row, the first [`MAX_LISTED`] of them.
fn listed(names: &[String]) -> String {
    let mut out = names.iter().take(MAX_LISTED).map(String::as_str).collect::<Vec<_>>().join(", ");
    if names.len() > MAX_LISTED {
        out.push_str(&format!(" and {} more", names.len() - MAX_LISTED));
    }
    out
}

/// Notes for what no step above read: other applications' settings, passwords, and the rest by name.
fn leftovers(r: &Reader, jo: &JobOptions) {
    let mut foreign: Vec<String> = jo.foreign_blocks().into_iter().map(shown).collect();
    foreign.sort();
    foreign.dedup();
    if !foreign.is_empty() {
        r.note("OtherNamespaces", format!("settings of other applications are not used ({})", listed(&foreign)));
    }
    for key in r.doubled.borrow().iter().filter(|key| !ABOUT_THE_FILE.contains(&key.as_str())) {
        r.note(key, "the file sets it twice with different values, the first is used");
    }
    let mut security = false;
    let mut rest = BTreeSet::new();
    for (key, value) in r.blocks.iter().copied().flatten() {
        if is_security(key) {
            security = true;
        } else if !r.read.borrow().contains(key) && !ABOUT_THE_FILE.contains(&key.as_str()) && !asks_nothing(value) {
            rest.insert(key.as_str());
        }
    }
    if security {
        r.note("Security", "passwords and permission settings are never imported");
    }
    if !rest.is_empty() {
        let names: Vec<String> = rest.into_iter().map(shown).collect();
        r.note("Other settings", format!("not used by this version ({})", listed(&names)));
    }
}

/// The options of a PDF export preset that `jo` asks for. The result is one `file.exportPdf`
/// takes, apart from the names of profiles and flattener presets that aren't on this computer.
pub fn to_preset(jo: &JobOptions) -> Imported {
    let r = &Reader { blocks: jo.blocks(), read: RefCell::default(), doubled: RefCell::default(), notes: RefCell::default() };
    let mut params = Map::new();

    let asked = standard(r);
    if let Some(standard) = asked {
        let id = match standard {
            Standard::None => "none",
            Standard::PdfX1a => "x1a",
            Standard::PdfX3 => "x3",
            Standard::PdfX4 => "x4",
            Standard::PdfA2b => "a2b",
        };
        params.insert("standard".into(), json!(id));
    }
    let standard = asked.unwrap_or_default();
    let (version, old) = version(r, standard);
    if let Some(version) = version {
        params.insert("compatibility".into(), json!(version.id()));
    }

    let mut compression = Map::new();
    for class in ["Color", "Gray", "Mono"] {
        let settings = images(r, class);
        if !settings.is_empty() {
            compression.insert(class.to_lowercase(), Json::Object(settings));
        }
    }
    for (key, option) in [("CompressPages", "compressText"), ("CropImagesToFrames", "cropToFrames")] {
        if let Some(on) = r.flag(key) {
            compression.insert(option.into(), json!(on));
        }
    }
    if !compression.is_empty() {
        params.insert("compression".into(), Json::Object(compression));
    }

    let mut output = colours(r);
    output_intent(r, standard, &mut output);
    if !output.is_empty() {
        params.insert("output".into(), Json::Object(output));
    }

    if standard.flattens() || (old && standard == Standard::None) {
        params.insert("flatten".into(), json!(flattener(r)));
    } else {
        // A file with live transparency keeps the flattener it isn't using. One that says neither version nor standard may
        // have meant it.
        let given = r.value("FlattenerPreset").is_some_and(|v| !asks_nothing(v));
        if version.is_some() || standard != Standard::None {
            params.insert("flatten".into(), json!(false));
        } else if given {
            r.note("FlattenerPreset", "the file names no PDF version or standard that needs one, not used");
        }
    }

    for (key, option) in SAME {
        if let Some(on) = r.flag(key) {
            params.insert(option.into(), json!(on));
        }
    }
    if let Some(on) = r.flag("IncludeLayers") {
        let version = version.unwrap_or_else(|| standard.default_version());
        let can = version.has_layers() && !standard.flattens();
        if on && !can {
            r.note("IncludeLayers", format!("PDF {} files of standard {} have no layers", version.id(), standard.label()));
        }
        params.insert("createLayers".into(), json!(on && can));
    }
    if let Some(layers) = r.choice("ExportLayers", &[("ExportVisiblePrintableLayers", "visibleAndPrintable")]) {
        params.insert("exportLayers".into(), json!(layers));
    }
    marks_and_bleed(r, &mut params);
    fonts(r, &mut params);

    for (key, what) in NOT_DONE {
        if r.flag(key) == Some(true) {
            r.note(key, what);
        }
    }
    if let Some(intent) = r.word("DefaultRenderingIntent").filter(|intent| !intent.is_empty() && *intent != "Default") {
        r.note("DefaultRenderingIntent", format!("{} is not set, the color settings decide", shown(intent)));
    }
    if r.choice("SimulateOverprint", &[("Legacy", false), ("SimulatePress", true)]) == Some(true) {
        r.note("SimulateOverprint", "overprinting is not simulated");
    }
    if r.choice("PDFXTrapped", &[("Unknown", false), ("False", false), ("True", true)]) == Some(true) {
        r.note("PDFXTrapped", "files are not marked as trapped");
    }
    leftovers(r, jo);
    Imported { params: OutputParams(params), notes: r.notes.take() }
}
