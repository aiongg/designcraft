//! PDF export presets: the built-in ones, and preset kind `pdfExport`, which keeps the user's.
//! `preset` of `file.exportPdf`, `book.exportPdf` and `file.package`'s `pdf` names either (see
//! [`find`]); `file.print` takes the built-in ones only.
//!
//! A preset holds the keys a document keeps of `file.exportPdf` ([`PDF_KEYS`]) and a
//! `description`. Never what is chosen for one job, and never a password.

use designcraft_color::cms::{SRGB, profiles};
use designcraft_doc::presets::same_name;
use designcraft_doc::{FlattenerSettings, OutputKind, OutputParams, PdfExportOutput};
use designcraft_pdf::joboptions;
use serde_json::{Map, Value, json};

use super::pdf::without_nulls;
use super::settings::{PDF_KEYS, Unknown, from_params, per_job};
use crate::presets::{self, Adapted, PresetKind, Source};
use crate::{EngineError, Session};

/// The key a preset keeps its description under. It is not an export option.
pub(super) const DESCRIPTION: &str = "description";
/// The longest description, in characters.
pub(super) const MAX_DESCRIPTION: usize = 2000;
/// The built-in preset with every option at its default. A user preset may take its place.
pub const DEFAULT_PRESET: &str = "[Default]";
/// The built-in preset for files to look at on a screen.
pub(super) const SCREEN: &str = "Screen and Email";
/// The built-in preset for files to comment on.
pub(super) const REVIEW_COPY: &str = "Review Copy";
/// Names that stand for a state of the Export PDF dialog.
const DIALOG_NAMES: [&str; 3] = ["Custom", "[Custom]", "Current Document Settings"];

/// One built-in preset: what sets it apart from the others.
struct Preset {
    name: &'static str,
    /// What it is for.
    description: &'static str,
    standard: &'static str,
    /// Crop and bleed marks.
    marks: bool,
    images: Images,
    /// The flattener preset, for PDF/X-1a; the others keep transparency live.
    flatten: Option<&'static str>,
}

/// How a built-in preset keeps images and colours.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Images {
    /// At print resolution, with the document's colours.
    Print,
    /// At screen resolution, JPEG at low quality, every colour converted to sRGB.
    Screen,
    /// Sharp enough to read and mark up, JPEG at medium quality, every colour converted to sRGB. The
    /// pages have the layout's size, without its bleed, so that comments find their pages again.
    Review,
}

const PRESETS: [Preset; 8] = [
    Preset {
        name: "Desktop Printing",
        description: "Proofs and office printers: images keep print resolution.",
        standard: "none",
        marks: false,
        images: Images::Print,
        flatten: None,
    },
    Preset {
        name: "Commercial Printing",
        description: "Press files: crop and bleed marks, the document's bleed.",
        standard: "none",
        marks: true,
        images: Images::Print,
        flatten: None,
    },
    Preset {
        name: SCREEN,
        description: "Small files for screens: images resampled to 100 ppi, converted to sRGB.",
        standard: "none",
        marks: false,
        images: Images::Screen,
        flatten: None,
    },
    Preset {
        name: "PDF/X-1a:2003",
        description: "Print exchange in CMYK and spot colors; transparency is flattened.",
        standard: "x1a",
        marks: true,
        images: Images::Print,
        flatten: Some("high"),
    },
    Preset {
        name: "PDF/X-4",
        description: "Print exchange that keeps live transparency.",
        standard: "x4",
        marks: true,
        images: Images::Print,
        flatten: None,
    },
    Preset { name: "PDF/A-2b", description: "Long-term archive.", standard: "a2b", marks: false, images: Images::Print, flatten: None },
    Preset {
        name: "PDF/X-3:2003",
        description: "Print exchange in CMYK and spot colors, identified as PDF/X-3; transparency is flattened.",
        standard: "x3",
        marks: true,
        images: Images::Print,
        flatten: Some("high"),
    },
    Preset {
        name: REVIEW_COPY,
        description: "For email or a shared review: small, with bookmarks and links.",
        standard: "none",
        marks: false,
        images: Images::Review,
        flatten: None,
    },
];

impl Preset {
    /// The preset's `file.exportPdf` parameters. Images are downsampled bicubic when they have more
    /// than one and a half times the resolution they are kept at. Numbers are floats, as the
    /// Export PDF dialog sends them.
    fn params(&self) -> OutputParams {
        let (ppi, mono_ppi, codec, quality) = match self.images {
            Images::Print => (300.0, 1200.0, "auto", "maximum"),
            Images::Screen => (100.0, 300.0, "jpeg", "low"),
            Images::Review => (150.0, 600.0, "jpeg", "medium"),
        };
        let class = json!({"downsample": "bicubic", "ppi": ppi, "abovePpi": ppi * 1.5, "compression": codec, "quality": quality});
        let mut params = json!({
            "standard": self.standard,
            "compression": {
                "color": class,
                "gray": class,
                "mono": {"downsample": "bicubic", "ppi": mono_ppi, "abovePpi": mono_ppi * 1.5, "compression": "zip"},
            },
            "spreads": false,
            "bleed": true,
            "tagged": true,
            "marks": {"crop": self.marks, "bleed": self.marks, "pageInfo": false, "weight": 0.25, "offset": 6.0},
            "flatten": self.flatten.map_or(json!(false), |f| json!(f)),
        });
        if self.images != Images::Print {
            params["output"] = json!({"conversion": "destination", "destination": SRGB});
        }
        if self.images == Images::Review {
            for (key, on) in [("bleed", false), ("bookmarks", true), ("hyperlinks", true), ("fastWebView", true), ("includeNonPrinting", false)] {
                params[key] = json!(on);
            }
            params["compatibility"] = json!("1.7");
        }
        OutputParams(params.as_object().cloned().unwrap_or_default())
    }
}

/// How many of [`PRESETS`] `file.pdfPresets` lists; `preset.list` lists every preset.
const LISTED: usize = 6;

/// The built-in PDF presets `file.pdfPresets` lists, with their parameters.
pub fn pdf_presets() -> Vec<(&'static str, OutputParams)> {
    PRESETS.iter().take(LISTED).map(|p| (p.name, p.params())).collect()
}

fn built_in(name: &str) -> Option<&'static Preset> {
    PRESETS.iter().find(|p| same_name(p.name, name.trim()))
}

/// The parameters of the built-in PDF preset `name`, matched without case.
pub fn pdf_preset(name: &str) -> Option<OutputParams> {
    built_in(name).map(Preset::params)
}

/// The parameters of the built-in preset `name`, [`DEFAULT_PRESET`] included, whatever the user saved under that name.
pub(super) fn built_in_settings(name: &str) -> Option<OutputParams> {
    pdf_preset(name).or_else(|| same_name(name.trim(), DEFAULT_PRESET).then(OutputParams::default))
}

/// The names of the built-in presets, for a refusal.
pub(super) fn preset_names() -> String {
    std::iter::once(DEFAULT_PRESET).chain(PRESETS.iter().map(|p| p.name)).collect::<Vec<_>>().join(", ")
}

/// `file.pdfPresets`: `{presets: [{name, settings}]}`.
pub(super) fn presets_value() -> Value {
    let presets: Vec<Value> = pdf_presets().into_iter().map(|(name, p)| json!({"name": name, "settings": Value::Object(p.0)})).collect();
    json!({"presets": presets})
}

/// What a built-in preset is for, in English.
pub fn pdf_preset_description(name: &str) -> Option<&'static str> {
    if same_name(name.trim(), DEFAULT_PRESET) { Some("Every option at its default.") } else { built_in(name).map(|p| p.description) }
}

/// PDF preset `name`, matched without case: its name, where it is kept and what it keeps, its
/// description included. A built-in, then the user's, then the built-in `[Default]`.
pub fn find(s: &Session, name: &str) -> Option<(String, Source, OutputParams)> {
    if let Some(p) = built_in(name) {
        return Some((p.name.to_owned(), Source::BuiltIn, p.params()));
    }
    if let Some((name, PdfExportOutput(settings))) = presets::user::<PdfExportOutput>(s, name) {
        return Some((name, Source::User, settings));
    }
    same_name(name.trim(), DEFAULT_PRESET).then(|| (DEFAULT_PRESET.to_owned(), Source::BuiltIn, OutputParams::default()))
}

/// The refusal of a name no PDF preset has.
pub(super) fn unknown_preset(s: &Session, name: &str) -> String {
    let saved: Vec<String> = presets::saved::<PdfExportOutput>(s).into_iter().map(|(name, _)| name).collect();
    let saved = if saved.is_empty() { String::new() } else { format!("; saved: {}", saved.join(", ")) };
    format!("unknown PDF preset `{name}` (built-in: {}{saved})", preset_names())
}

/// How many settings `m` has that this build knows: the values at the ends of its objects.
pub(super) fn count(m: &Map<String, Value>) -> usize {
    fn ends(v: &Value) -> usize {
        v.as_object().map_or(1, |m| m.values().map(ends).sum())
    }
    m.iter().filter(|(k, _)| PDF_KEYS.contains(&k.as_str())).map(|(_, v)| ends(v)).sum()
}

/// Where `m` first has a member about passwords or permissions ([`joboptions::is_security`]), at any depth, as
/// `output.openPassword` names it.
fn secret_in(m: &Map<String, Value>) -> Option<String> {
    fn inside(v: &Value) -> Option<String> {
        match v {
            Value::Object(m) => secret_in(m),
            Value::Array(a) => a.iter().find_map(inside),
            _ => None,
        }
    }
    m.iter()
        .filter(|(_, v)| !v.is_null())
        .find_map(|(k, v)| if joboptions::is_security(k) { Some(k.clone()) } else { inside(v).map(|inner| format!("{k}.{inner}")) })
}

/// Takes out of `v`, at any depth, every member about passwords or permissions. Whether there was one.
fn without_secrets(v: &mut Value) -> bool {
    match v {
        Value::Object(m) => {
            let before = m.len();
            m.retain(|k, _| !joboptions::is_security(k));
            let mut found = m.len() < before;
            for v in m.values_mut() {
                found |= without_secrets(v);
            }
            found
        }
        Value::Array(a) => a.iter_mut().fold(false, |found, v| without_secrets(v) | found),
        _ => false,
    }
}

/// Takes out of `m` what no preset keeps: what is chosen per job, passwords and permissions, and empty members.
/// Returns the keys it took something out of.
fn leave_out(m: &mut Map<String, Value>) -> Vec<String> {
    let mut out = Vec::new();
    let mut kept = Map::new();
    for (k, mut v) in std::mem::take(m) {
        let taken = per_job(OutputKind::PdfExport, &k) || joboptions::is_security(&k);
        if taken || without_secrets(&mut v) {
            out.push(k.clone());
        }
        if !taken && !v.is_null() {
            kept.insert(k, without_nulls(&v));
        }
    }
    *m = kept;
    out
}

/// The keys of `m` that this build has no setting for.
pub(super) fn not_available(m: &Map<String, Value>) -> Vec<String> {
    m.keys().filter(|k| *k != DESCRIPTION && !PDF_KEYS.contains(&k.as_str())).cloned().collect()
}

/// The names in `m` of things this computer may lack: `(object, key, name)`, for a colour profile
/// that isn't installed or a flattener preset that isn't saved here.
pub(super) fn missing(s: &Session, m: &Map<String, Value>) -> Vec<(Option<&'static str>, &'static str, String)> {
    let mut out = Vec::new();
    let installed =
        |name: &str| name.is_empty() || name == designcraft_pdf::DOCUMENT_CMYK || name == SRGB || profiles().iter().any(|p| p.name == name);
    for key in ["destination", "outputIntent"] {
        if let Some(name) = m.get("output").and_then(|o| o.get(key)).and_then(Value::as_str).map(str::trim).filter(|n| !installed(n)) {
            out.push((Some("output"), key, name.to_owned()));
        }
    }
    if let Some(Value::String(name)) = m.get("flatten")
        && !name.trim().is_empty()
        && crate::flattener::resolve(s, "file.exportPdf", m.get("flatten")).is_err()
    {
        out.push((None, "flatten", name.clone()));
    }
    out
}

/// A note for each name in [`missing`].
fn missing_notes(s: &Session, m: &Map<String, Value>) -> Vec<String> {
    let note = |(object, key, name): (Option<&str>, &str, String)| match object {
        Some(object) => format!("{object}.{key}: profile {name} is not installed here"),
        None => format!("{key}: flattener preset {name} is not saved here"),
    };
    missing(s, m).into_iter().map(note).collect()
}

/// The description of a preset made from file `file_name`, with what became of its settings.
fn origin(file_name: &str, notes: &[String]) -> String {
    let mut text = format!("Imported from {file_name}.");
    if !notes.is_empty() {
        text.push_str(&format!(" Not applied: {}.", notes.join("; ")));
    }
    if text.chars().count() > MAX_DESCRIPTION {
        text = text.chars().take(MAX_DESCRIPTION - 1).chain(['…']).collect();
    }
    text
}

/// Why `m` can't be a preset's settings: what `file.exportPdf` refuses in them, except the names
/// in [`missing`], which are kept as they are and looked up when the preset is used. A key this
/// build doesn't know is refused, or passed over, as `unknown` says.
pub(super) fn check_settings(s: &Session, m: &Map<String, Value>, unknown: Unknown) -> std::result::Result<(), String> {
    match m.get(DESCRIPTION) {
        None | Some(Value::Null) => {}
        Some(Value::String(text)) if text.trim().chars().count() <= MAX_DESCRIPTION => {}
        Some(_) => return Err(format!("`{DESCRIPTION}` is text of up to {MAX_DESCRIPTION} characters")),
    }
    let mut trial = m.clone();
    trial.remove(DESCRIPTION);
    for (object, key, _) in missing(s, m) {
        match object {
            Some(object) => trial.get_mut(object).and_then(Value::as_object_mut).and_then(|o| o.remove(key)),
            None => trial.remove(key),
        };
    }
    from_params(s, OutputKind::PdfExport, "file.exportPdf", &Value::Object(trial), unknown).map(drop).map_err(|e| match e {
        EngineError::BadParams { msg, .. } => msg,
        e => e.to_string(),
    })
}

/// The settings of a preset that can't be used here, as `settings` keeps them: the options this
/// version doesn't have, and the profiles and flattener presets this computer lacks, with their name.
pub fn unusable_settings(s: &Session, settings: &OutputParams) -> Vec<String> {
    let named = missing(s, &settings.0).into_iter().map(|(object, key, name)| match object {
        Some(object) => format!("{object}.{key} ({name})"),
        None => format!("{key} ({name})"),
    });
    not_available(&settings.0).into_iter().chain(named).collect()
}

/// Why `preset.save` would refuse `settings`. A password is refused by its key before anything reads the settings: no
/// message may repeat it.
pub fn check_preset(s: &Session, settings: &OutputParams) -> std::result::Result<(), String> {
    if let Some(key) = secret_in(&settings.0) {
        return Err(format!("`{key}`: a preset keeps no passwords and no permissions"));
    }
    check_settings(s, &settings.0, Unknown::Refuse)
}

/// PDF export presets: the settings of Export PDF, by name.
impl PresetKind for PdfExportOutput {
    const ID: &'static str = "pdfExport";
    const LABEL: &'static str = "PDF Export Presets";
    const MAX_USER: usize = 100;
    /// `[Default]` only: the other built-ins' names are reserved.
    const BUILTIN_OVERRIDE: bool = true;
    /// A file edited by hand may hold a password.
    const EXPORT_CHECKED: bool = true;

    fn builtins() -> Vec<(String, Self)> {
        std::iter::once((DEFAULT_PRESET.to_owned(), Self::default()))
            .chain(PRESETS.iter().map(|p| (p.name.to_owned(), PdfExportOutput(p.params()))))
            .collect()
    }

    fn reserved(name: &str) -> bool {
        built_in(name).is_some() || DIALOG_NAMES.iter().any(|n| same_name(n, name.trim()))
    }

    fn description(builtin: &str) -> Option<&'static str> {
        pdf_preset_description(builtin)
    }

    fn own_description(&self) -> Option<&str> {
        self.0.0.get(DESCRIPTION).and_then(Value::as_str)
    }

    fn check_new(&self, s: &Session) -> std::result::Result<(), String> {
        check_preset(s, &self.0)
    }

    fn adapt_import(&mut self, s: &Session) -> std::result::Result<Adapted, String> {
        let m = &mut self.0.0;
        let mut notes: Vec<String> = leave_out(m).iter().map(|k| format!("{k}: not kept in presets, left out")).collect();
        check_settings(s, m, Unknown::Keep)?;
        notes.extend(not_available(m).iter().map(|k| format!("{k}: not available in this version, not used")));
        notes.extend(missing_notes(s, m));
        Ok(Adapted { applied: count(m), notes })
    }

    const FOREIGN: Option<&'static str> = Some("joboptions");

    /// A print provider's job-options file. Its notes are in the preset's description too, so they
    /// stay with it.
    fn from_foreign(s: &Session, file_name: &str, bytes: &[u8]) -> std::result::Result<(Self, Adapted), String> {
        if file_name.to_lowercase().ends_with(".pdfs") {
            return Err(format!("`{file_name}` is a settings file of an older version and can't be read; export it as a job-options file"));
        }
        let file = joboptions::parse_bytes(bytes).map_err(|e| format!("`{file_name}`: {e}"))?;
        let joboptions::Imported { params: OutputParams(mut settings), mut notes } = joboptions::to_preset(&file);
        let applied = count(&settings);
        if applied == 0 {
            return Err(format!("`{file_name}` has no PDF export settings"));
        }
        // A flattener preset is looked up by the name it would have here.
        if let Some(Value::String(name)) = settings.get_mut("flatten")
            && crate::flattener::builtin(name).is_none()
            && let Some(kept) = presets::keepable_name::<FlattenerSettings>(name).filter(|kept| kept != name)
        {
            notes.push(format!("FlattenerPreset: no preset here can have the name it gives, {kept} is used"));
            *name = kept;
        }
        notes.extend(missing_notes(s, &settings));
        settings.insert(DESCRIPTION.to_owned(), json!(origin(file_name, &notes)));
        Ok((PdfExportOutput(OutputParams(settings)), Adapted { applied, notes }))
    }

    /// Never refuses: a stored preset with a value this build doesn't take is refused when it is
    /// used, by name, rather than missing from the lists.
    fn check(&mut self) -> std::result::Result<(), String> {
        let m = &mut self.0.0;
        leave_out(m);
        if let Some(text) = m.remove(DESCRIPTION)
            && let Some(text) = text.as_str().map(str::trim).filter(|t| !t.is_empty())
        {
            m.insert(DESCRIPTION.to_owned(), json!(text));
        }
        Ok(())
    }

    fn summary(&self) -> Vec<(&'static str, String)> {
        super::pdf_summary::brief(&self.0.0)
    }
}
