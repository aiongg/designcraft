//! The proof condition as commands take it: `view.proofSetup` in the window, `file.print`'s
//! `colorManagement.proof`, and `color.proofDevices`, the devices they know.

use designcraft_color::cms::{self, Intent, ProofSetup, ProofTarget};
use serde_json::{Map, Value, json};

use super::{CommandSpec, always, cmd};

/// Why nothing can be proofed: without colour management there are no profiles to proof through.
pub const PROOF_NEEDS_COLOR_MANAGEMENT: &str = "Color management is off in Color Settings";

/// The members of a condition.
pub const PROOF_KEYS: [&str; 6] = ["target", "intent", "simulatePaper", "simulateBlack", "preserveCmyk", "preserveRgb"];

pub fn specs() -> Vec<CommandSpec> {
    vec![cmd!(
        query "color.proofDevices",
        "Proof Devices",
        [],
        None,
        "{} → {document: [ids], cmyk: [profile names], rgb: [profile names], vision: [ids]} — the devices a proof can simulate: an id is a proof target as it is, a CMYK profile is the target `cmyk:<name>` and an RGB one `rgb:<name>`",
        always,
        |_, _| Ok(devices())
    )]
}

fn devices() -> Value {
    let (cmyk, rgb) = cms::proof_profiles();
    let ids = |targets: &[ProofTarget]| targets.iter().map(ProofTarget::id).collect::<Vec<_>>();
    json!({
        "document": ids(&[ProofTarget::WorkingCmyk, ProofTarget::Srgb, ProofTarget::MonitorRgb, ProofTarget::LegacyMacRgb]),
        "cmyk": cmyk,
        "rgb": rgb,
        "vision": ids(&[ProofTarget::Protanopia, ProofTarget::Deuteranopia, ProofTarget::Tritanopia]),
    })
}

/// The condition `base` with the members of [`PROOF_KEYS`] that `p` gives; other members of `p` are
/// the caller's. A new target first turns off the options it doesn't have, and Simulate Paper Color
/// turns Simulate Black Ink off unless `p` asks for both.
pub fn proof_condition(base: &ProofSetup, p: &Map<String, Value>) -> Result<ProofSetup, String> {
    let given = |key: &str| p.get(key).filter(|v| !v.is_null());
    let text = |key: &str| given(key).map(|v| v.as_str().ok_or_else(|| format!("`{key}` must be text, not {v}"))).transpose();
    let flag = |key: &str| given(key).map(|v| v.as_bool().ok_or_else(|| format!("`{key}` must be a boolean, not {v}"))).transpose();
    let mut proof = base.clone();
    if let Some(id) = text("target")? {
        let target = ProofTarget::parse(id).ok_or_else(|| format!("unknown proof target `{id}`"))?;
        if let Some(name) = target.profile().filter(|_| !target.available()) {
            return Err(format!("`target`: no profile named `{name}`"));
        }
        proof.set_target(target);
    }
    if let Some(id) = text("intent")? {
        proof.intent = Intent::parse(id).ok_or_else(|| format!("unknown intent `{id}`"))?;
    }
    if let Some(on) = flag("simulatePaper")? {
        proof.set_simulate_paper(on);
    }
    for (key, field) in [
        ("simulateBlack", &mut proof.simulate_black),
        ("preserveCmyk", &mut proof.preserve_cmyk),
        ("preserveRgb", &mut proof.preserve_rgb),
    ] {
        if let Some(on) = flag(key)? {
            *field = on;
        }
    }
    proof.check()?;
    Ok(proof)
}

/// `proof` as [`proof_condition`] reads it.
pub fn proof_json(proof: &ProofSetup) -> Value {
    json!({
        "target": proof.target.id(),
        "intent": proof.intent.id(),
        "simulatePaper": proof.simulate_paper,
        "simulateBlack": proof.simulate_black,
        "preserveCmyk": proof.preserve_cmyk,
        "preserveRgb": proof.preserve_rgb,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn with(base: &ProofSetup, p: Value) -> Result<ProofSetup, String> {
        proof_condition(base, p.as_object().unwrap())
    }

    /// A device drops the options it doesn't have, and an option asked for that the device doesn't
    /// have, or that excludes another one asked for, is refused.
    #[test]
    fn a_condition_keeps_only_options_its_device_has() {
        let press = with(&ProofSetup::default(), json!({"intent": "perceptual", "simulateBlack": true, "preserveCmyk": true})).unwrap();
        // The paper shows the press black itself.
        let paper = with(&press, json!({"simulatePaper": true})).unwrap();
        assert!(paper.simulate_paper && !paper.simulate_black && paper.preserve_cmyk);
        assert!(with(&paper, json!({"simulateBlack": true})).unwrap_err().contains("simulatePaper"));
        let rgb = with(&paper, json!({"target": "srgb", "preserveRgb": true})).unwrap();
        assert!(!rgb.simulate_paper && !rgb.preserve_cmyk && rgb.preserve_rgb);
        assert_eq!(rgb.intent, press.intent);
        let eyes = with(&rgb, json!({"target": "tritanopia"})).unwrap();
        assert_eq!(eyes, ProofSetup { target: ProofTarget::Tritanopia, intent: press.intent, ..Default::default() });
        assert_eq!(with(&ProofSetup::default(), proof_json(&paper)).unwrap(), paper);
        for (p, why) in [
            (json!({"target": "srgb", "preserveCmyk": true}), "CMYK device"),
            (json!({"preserveRgb": true, "target": "protanopia"}), "RGB device"),
            (json!({"target": "srgb", "simulatePaper": true}), "profile device"),
            (json!({"target": "cmyk:Nope"}), "no profile named `Nope`"),
            (json!({"target": format!("rgb:{}", cms::COATED_FOGRA39)}), "no profile named"),
            (json!({"target": 3}), "must be text"),
            (json!({"simulatePaper": "yes"}), "must be a boolean"),
            (json!({"intent": "x"}), "unknown intent `x`"),
        ] {
            let e = with(&press, p.clone()).unwrap_err();
            assert!(e.contains(why), "{p}: {e}");
        }
    }
}
