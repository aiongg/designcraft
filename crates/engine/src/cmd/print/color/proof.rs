//! Print: Proof. `colorManagement.source` `proof` prints each page as a picture of how another device
//! would show it, under the condition in `colorManagement.proof`.

use std::ops::RangeInclusive;

use designcraft_color::cms::{self, ProofSetup, ProofTarget};
use designcraft_pdf::{ColorConversion, DOCUMENT_CMYK, OutputSettings, Standard};
#[cfg(not(target_arch = "wasm32"))]
use serde_json::json;
use serde_json::{Map, Value};

use super::super::bool_opt;
use super::super::graphics::number;
use super::{ColorMode, Conversion, choice};
use crate::Result;
use crate::cmd::{PROOF_KEYS, PROOF_NEEDS_COLOR_MANAGEMENT, bad, proof_condition, str_param};

/// `proofResolution`'s range, in dpi.
pub const PROOF_RESOLUTIONS: RangeInclusive<f64> = 72.0..=1200.0;
/// `proofResolution` when it isn't given.
pub const DEFAULT_PROOF_RESOLUTION: f64 = 300.0;

/// What a job that prints a proof warns of, and the Print dialog says beside it.
pub const PICTURES: &str = "Proof: pages are printed as pictures.";
pub const CMYK_NUMBERS: &str = "Preserve CMYK Numbers: the proof uses the exact inks of the document's CMYK colors.";
pub const RGB_NUMBERS: &str = "Preserve RGB Numbers: the proof reads the numbers back from the displayed colors.";

/// The proof a job prints.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct PrintProof {
    pub(crate) setup: ProofSetup,
    /// The resolution its pages are drawn at.
    pub(crate) dpi: f64,
}

/// Whether `management`, a `colorManagement` object, asks for a proof.
fn asked(id: &str, management: &Map<String, Value>) -> Result<bool> {
    match management.get("source") {
        None | Some(Value::Null) => Ok(false),
        Some(v) => match v.as_str() {
            Some("document") => Ok(false),
            Some("proof") => Ok(true),
            _ => Err(bad(id, format!("`colorManagement.source` is one of document, proof, not {v}"))),
        },
    }
}

/// Whether the job `p` prints a proof.
pub(crate) fn prints_proof(p: &Value) -> bool {
    p.get("colorManagement").and_then(|m| m.get("source")).and_then(Value::as_str) == Some("proof")
}

/// Whether pages of `mode` can be the pictures a proof is.
fn takes_proof(mode: Option<ColorMode>) -> bool {
    matches!(mode, Some(ColorMode::Unchanged | ColorMode::Rgb))
}

/// Whether `p` names a PDF standard, which pictures don't keep.
fn names_standard(p: Option<&Value>) -> bool {
    p.and_then(Value::as_str).and_then(Standard::parse).is_some_and(|s| s != Standard::None)
}

impl PrintProof {
    /// The proof the job `p` prints in `mode`, `None` when it prints the document. The resolution is
    /// checked also where it has no effect; a condition the job doesn't use isn't.
    pub(super) fn parse(id: &str, p: &Value, management: &Map<String, Value>, mode: ColorMode) -> Result<Option<Self>> {
        let dpi = number(id, p, "proofResolution", PROOF_RESOLUTIONS)?.unwrap_or(DEFAULT_PROOF_RESOLUTION);
        if !asked(id, management)? {
            return Ok(None);
        }
        let output = Conversion::of(p);
        let refusals = [
            (mode == ColorMode::Separations, "a proof of separations is a separations hard proof; use `separationsOutput`"),
            (!takes_proof(Some(mode)), "`source` proof prints RGB pictures: use Composite RGB or Leave Unchanged"),
            (bool_opt(id, p, "simulateOverprint", false)?, "`source` proof can't combine with `simulateOverprint`"),
            (bool_opt(id, p, "asBitmap", false)?, "`asBitmap` can't be used with `source` proof: pages are already pictures"),
            (names_standard(p.get("standard")), "`standard` can't be used with `source` proof: pages are pictures"),
            (
                output.converts || output.destination,
                "`output.conversion` and `output.destination` can't be used with `source` proof: the proof converts the colours",
            ),
            (!cms::working().enabled, PROOF_NEEDS_COLOR_MANAGEMENT),
        ];
        if let Some((_, why)) = refusals.into_iter().find(|(refused, _)| *refused) {
            return Err(bad(id, why));
        }
        let condition = match management.get("proof") {
            None | Some(Value::Null) => return Err(bad(id, "`colorManagement.proof` is required with `source` proof")),
            Some(Value::Object(m)) => m,
            Some(v) => return Err(bad(id, format!("bad `colorManagement.proof`: {v} (an object with {})", PROOF_KEYS.join(", ")))),
        };
        if let Some(k) = condition.keys().find(|k| !PROOF_KEYS.contains(&k.as_str())) {
            return Err(bad(id, format!("unknown `colorManagement.proof.{k}` (one of {})", PROOF_KEYS.join(", "))));
        }
        let setup = proof_condition(&ProofSetup::default(), condition).map_err(|e| bad(id, format!("`colorManagement.proof`: {e}")))?;
        Ok(Some(Self { setup, dpi }))
    }

    /// Whether the pages are drawn from the inks the press gets, which keeps the document's CMYK
    /// numbers, rather than from the colours of the screen.
    pub(crate) fn keeps_inks(&self) -> bool {
        self.setup.preserve_cmyk
    }

    /// The Output conversion of the PDF the pages are drawn from.
    pub(super) fn output(&self) -> OutputSettings {
        let (conversion, destination) = match &self.setup.target {
            _ if !self.keeps_inks() => (ColorConversion::Destination, cms::SRGB),
            ProofTarget::Cmyk(name) => (ColorConversion::PreserveNumbers, name.as_str()),
            _ => (ColorConversion::PreserveNumbers, DOCUMENT_CMYK),
        };
        OutputSettings { conversion, destination: destination.to_owned(), ..Default::default() }
    }

    pub(super) fn warnings(&self) -> impl Iterator<Item = &'static str> {
        let notes = [(true, PICTURES), (self.setup.preserve_cmyk, CMYK_NUMBERS), (self.setup.preserve_rgb, RGB_NUMBERS)];
        notes.into_iter().filter(|(on, _)| *on).map(|(_, text)| text)
    }

    /// What `file.print` reports of it.
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn describe(&self) -> Value {
        json!({
            "source": "proof",
            "target": self.setup.target.id(),
            "effectiveIntent": self.setup.effective_intent().id(),
            "resolution": self.dpi,
        })
    }
}

/// Makes stored settings `base` ready for the job's own keys `given`, as
/// [`super::settle_stored`] says: a condition is replaced whole, and of a stored proof and a stored
/// setting it can't be printed with, the one the job doesn't ask for goes. As `output.destination`
/// chooses no conversion, a stored proof stays beside a given one, for the command to refuse.
pub(super) fn settle_stored(base: &mut Map<String, Value>, given: &Map<String, Value>) {
    let management = given.get("colorManagement").and_then(Value::as_object);
    if management.is_some_and(|m| m.get("proof").is_some_and(Value::is_object))
        && let Some(Value::Object(m)) = base.get_mut("colorManagement")
    {
        m.remove("proof");
    }
    let stored = base.get("colorManagement").and_then(|m| m.get("source")).and_then(Value::as_str) == Some("proof");
    let source = management.and_then(|m| m.get("source")).filter(|v| !v.is_null());
    if source.and_then(Value::as_str) == Some("proof") {
        if !takes_proof(choice(base)) {
            base.remove("colorMode");
            base.remove("grayscale");
            if let Some(Value::Object(m)) = base.get_mut("colorManagement") {
                m.remove("profile");
            }
        }
        for key in ["simulateOverprint", "asBitmap", "standard"] {
            base.remove(key);
        }
        if let Some(Value::Object(output)) = base.get_mut("output") {
            output.remove("conversion");
            output.remove("destination");
        }
        return;
    }
    let on = |key: &str| given.get(key) == Some(&Value::Bool(true));
    let another = !takes_proof(choice(given))
        || names_standard(given.get("standard"))
        || on("simulateOverprint")
        || on("asBitmap")
        || Conversion::of(&Value::Object(given.clone())).given;
    if stored && (source.is_some() || another) {
        // The document's unchanged colours take no printer profile, as a proof does.
        let unchanged = choice(base) == Some(ColorMode::Unchanged);
        if let Some(Value::Object(m)) = base.get_mut("colorManagement") {
            m.remove("source");
            m.remove("proof");
            if unchanged {
                m.remove("profile");
            }
        }
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests;
