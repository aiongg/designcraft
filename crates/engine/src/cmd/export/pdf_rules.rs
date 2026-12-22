//! Which Export PDF options a standard, a PDF version or another option rules out: one table for
//! what `file.exportPdf` refuses, what the dialog disables and what `file.pdfOptions` lists.

use designcraft_pdf::{ColorConversion, Compatibility, OutputSettings, ProfilePolicy, Standard};

use super::pdf_options::{flag, text};
use super::simulate_overprint::overprint_ruled_out;
use super::{Result, Value, bad, json, str_param};

/// The choices the rules depend on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PdfState {
    pub standard: Standard,
    pub version: Compatibility,
    pub conversion: ColorConversion,
    pub tagged: bool,
    /// The output is in sRGB ([`srgb_output`]).
    pub srgb: bool,
}

/// Whether `conversion` into `destination` writes every colour in sRGB.
pub fn srgb_output(conversion: ColorConversion, destination: &str) -> bool {
    designcraft_pdf::srgb_destination(&OutputSettings { conversion, destination: destination.trim().to_owned(), ..Default::default() })
}

/// An option, or one value of it, that a [`PdfState`] rules out.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unavailable {
    /// The key of `file.exportPdf`, dotted inside an object (`output.profiles`).
    pub key: &'static str,
    /// The value that is ruled out; `None` for the whole option.
    pub value: Option<&'static str>,
    /// Why, as the dialog says it.
    pub reason: String,
    /// What the command says when it is asked for all the same. `None`: it has no effect there,
    /// or is harmless, and the command takes it.
    pub refusal: Option<String>,
}

/// The choices of export params `p`, refused as command `id` when a value is none the command knows.
pub(super) fn state(id: &str, p: &Value) -> Result<PdfState> {
    let standard = standard_of(id, p)?;
    let version = match text(id, p, "compatibility")? {
        Some(v) => Compatibility::from_id(v).ok_or_else(|| bad(id, "`compatibility` must be one of 1.3, 1.4, 1.5, 1.6, 1.7 (as text)"))?,
        None => standard.default_version(),
    };
    let conversion = match p.get("output").and_then(|o| o.get("conversion")).filter(|c| !c.is_null()) {
        Some(c) => conversion_of(id, "output.conversion", c)?,
        None => ColorConversion::None,
    };
    let destination = p.get("output").and_then(|o| str_param(o, "destination")).unwrap_or_default();
    Ok(PdfState { standard, version, conversion, tagged: flag(id, p, "tagged", false)?, srgb: srgb_output(conversion, destination) })
}

/// The `standard` of `p`; `false` is none, as for `flatten` and `marks`: documents can hold it among their print settings.
pub(super) fn standard_of(id: &str, p: &Value) -> Result<Standard> {
    if p.get("standard") == Some(&Value::Bool(false)) {
        return Ok(Standard::None);
    }
    let Some(name) = text(id, p, "standard")? else { return Ok(Standard::None) };
    Standard::parse(name).ok_or_else(|| bad(id, format!("`standard` must be one of {}", STANDARDS.map(|s| s.0).join(", "))))
}

fn conversion_of(id: &str, key: &str, value: &Value) -> Result<ColorConversion> {
    let known = value.as_str().and_then(ColorConversion::from_id);
    known.ok_or_else(|| bad(id, format!("`{key}` must be one of none, destination, preserveNumbers")))
}

/// PDF layers need PDF 1.5, and a standard that has them.
fn layers_allowed(standard: Standard, version: Compatibility) -> bool {
    version.has_layers() && !standard.flattens()
}

/// The PDF versions that encrypt with AES; the RC4 of earlier ones isn't offered.
pub(crate) fn passwords_allowed(version: Compatibility) -> bool {
    matches!(version, Compatibility::Pdf16 | Compatibility::Pdf17 | Compatibility::Pdf20)
}

/// Everything `s` rules out, in the order the command checks it.
pub fn unavailable(s: &PdfState) -> Vec<Unavailable> {
    let mut out = Vec::new();
    let mut rule = |key, value, reason: String, refusal: Option<String>| out.push(Unavailable { key, value, reason, refusal });
    let label = s.standard.label();
    if !layers_allowed(s.standard, s.version) {
        let reason = if s.standard.flattens() { format!("{label} files can't have PDF layers.") } else { "Layers need PDF 1.5 or later.".into() };
        rule("createLayers", None, reason, Some("`createLayers` needs PDF 1.5 or later and no PDF/X-1a or PDF/X-3 standard".into()));
    }
    if s.standard != Standard::None {
        rule(
            "security",
            None,
            "PDF/X and PDF/A files can't be password-protected.".into(),
            Some(format!("{label} files can't be password-protected: remove the passwords or choose no standard")),
        );
        rule("view", None, "View needs Standard None.".into(), Some("`view` needs standard none".into()));
    } else if !passwords_allowed(s.version) {
        rule(
            "security",
            None,
            "Passwords need PDF 1.6 or later (AES encryption).".into(),
            Some("`security` passwords need PDF 1.6 or later (AES encryption); RC4 isn't offered".into()),
        );
    }
    if s.tagged {
        rule(
            "security.screenReader",
            Some("false"),
            "Screen reader access stays on for a tagged PDF.".into(),
            Some("Screen reader access can't be turned off for a tagged PDF.".into()),
        );
    }
    if s.standard == Standard::PdfA2b {
        rule("onStandardFailure", None, "A PDF/A file is written only when it meets the standard.".into(), None);
    }
    // The viewer entry exists in every version, so the command writes it.
    if matches!(s.version, Compatibility::Pdf13 | Compatibility::Pdf14) {
        let reason = if s.standard.versions().contains(&Compatibility::Pdf15) {
            "Layout needs PDF 1.5 or later.".into()
        } else {
            format!("Layout needs PDF 1.5 or later, which {label} files can't have.")
        };
        rule("pageLayout", None, reason, None);
    }
    if s.standard.flattens() {
        rule("tagged", None, format!("{label} files aren't tagged."), None);
        rule("thumbnails", None, format!("{label} files have no page thumbnails, which are RGB pictures."), None);
    }
    if s.standard.is_pdfx() {
        rule("hyperlinks", None, "PDF/X files have no links.".into(), None);
    }
    let converts = s.conversion != ColorConversion::None;
    if !converts {
        rule("output.destination", None, "A destination needs a color conversion.".into(), None);
    }
    for policy in ProfilePolicy::ALL.into_iter().filter(|p| !p.fits(s.conversion)) {
        let id = policy.id();
        let needs = if converts { "conversion none" } else { "a conversion" };
        let reason = if converts { "Needs No Color Conversion." } else { "Needs a color conversion." };
        rule("output.profiles", Some(id), reason.into(), Some(format!("`output.profiles` `{id}` needs {needs}")));
    }
    // After the values, whose refusals come first.
    let fixed = match s.standard {
        Standard::PdfA2b => Some(format!("{label} files hold the profiles the standard asks for.")),
        standard if standard.flattens() => Some(format!("The colors of {label} files have no profiles.")),
        _ => None,
    };
    if let Some(reason) = fixed {
        rule("output.profiles", None, reason, None);
    }
    if !s.standard.is_pdfx() {
        for key in ["output.outputIntent", "output.outputCondition", "output.outputConditionId", "output.registry"] {
            rule(key, None, "Output intent applies to PDF/X files.".into(), None);
        }
    }
    if let Some(why) = overprint_ruled_out(s.standard, s.srgb) {
        rule("simulateOverprint", None, why.reason.into(), Some(why.refusal.into()));
    }
    out
}

/// Whether `p` asks for what `rule` rules out.
pub(super) fn asked(p: &Value, rule: &Unavailable) -> bool {
    let v = match rule.key.split_once('.') {
        Some((object, key)) => p.get(object).and_then(|o| o.get(key)),
        None => p.get(rule.key),
    };
    match (v, rule.value) {
        (None | Some(Value::Null), _) => false,
        (Some(Value::String(v)), Some(value)) => v == value,
        (Some(Value::Bool(v)), Some(value)) => *v == (value == "true"),
        (Some(_), Some(_)) => false,
        (Some(Value::Bool(on)), None) => *on,
        // A password is what the versions and standards rule out, not a limit without one.
        (Some(v), None) if rule.key == "security" => {
            ["openPassword", "permissionsPassword"].iter().any(|k| str_param(v, k).is_some_and(|s| !s.is_empty()))
        }
        // As in the export's own warning: asking for no profiles asks for nothing that could be left out.
        (Some(v), None) if rule.key == "output.profiles" => v.as_str() != Some(ProfilePolicy::None.id()),
        (Some(_), None) => true,
    }
}

/// Refuses what `p` asks for that `s` rules out, as command `id`.
pub(crate) fn check(id: &str, p: &Value, s: &PdfState) -> Result<()> {
    for rule in unavailable(s) {
        if let Some(refusal) = &rule.refusal
            && asked(p, &rule)
        {
            return Err(bad(id, refusal.clone()));
        }
    }
    Ok(())
}

const STANDARDS: [(&str, Standard); 5] =
    [("none", Standard::None), ("x1a", Standard::PdfX1a), ("x3", Standard::PdfX3), ("x4", Standard::PdfX4), ("a2b", Standard::PdfA2b)];

/// The id `standard` takes for `standard`.
pub(super) fn standard_id(standard: Standard) -> &'static str {
    STANDARDS.iter().find(|s| s.1 == standard).map_or("none", |s| s.0)
}

/// `file.pdfOptions`: the standards with their versions, the values each option takes, and what the
/// asked-for combination rules out.
pub(super) fn options_value(p: &Value) -> Result<Value> {
    const ID: &str = "file.pdfOptions";
    let standard = standard_of(ID, p)?;
    let version = match text(ID, p, "compatibility")? {
        Some(v) => Compatibility::from_id(v).filter(|v| standard.versions().contains(v)).ok_or_else(|| {
            bad(ID, {
                let fits: Vec<&str> = standard.versions().iter().map(|v| v.id()).collect();
                format!("`compatibility` must be one of {} for standard {}", fits.join(", "), standard.label())
            })
        })?,
        None => standard.default_version(),
    };
    let conversion = match p.get("conversion").filter(|c| !c.is_null()) {
        Some(c) => conversion_of(ID, "conversion", c)?,
        None => ColorConversion::None,
    };
    let tagged = flag(ID, p, "tagged", false)?;
    let srgb = srgb_output(conversion, text(ID, p, "destination")?.unwrap_or_default());
    let rules: Vec<Value> = unavailable(&PdfState { standard, version, conversion, tagged, srgb })
        .into_iter()
        .map(|r| json!({"key": r.key, "value": r.value, "reason": r.reason, "refused": r.refusal.is_some()}))
        .collect();
    let standards: Vec<Value> = STANDARDS
        .iter()
        .map(|(id, s)| {
            let versions: Vec<&str> = s.versions().iter().map(|v| v.id()).collect();
            json!({"id": id, "name": s.label(), "compatibility": versions, "default": s.default_version().id()})
        })
        .collect();
    Ok(json!({
        "standards": standards,
        "options": {
            "onStandardFailure": ["warn", "cancel", "ask"],
            "layers": crate::cmd::output_scope::LAYERS.map(|l| l.0),
            "pageLayout": ["single", "continuous", "twoUp", "twoUpCover", "twoUpContinuous"],
            "view": ["fitPage", "fitWidth", "actual"],
            "oversized": ["refuse", "crop"],
            "fileSuffix": {"values": ["pageNumber"], "maxLength": super::pdf_options::MAX_SUFFIX},
            "output.profiles": ProfilePolicy::ALL.map(ProfilePolicy::id),
            "compression.mono.compression": designcraft_pdf::MONO_CODECS.map(|c| c.id()),
            "fontSubsetPercent": {"min": 0, "max": 100},
            "security.printing": ["none", "low", "high"],
            "security.changes": ["none", "pages", "forms", "comments", "any"],
        },
        "unavailable": rules,
    }))
}
