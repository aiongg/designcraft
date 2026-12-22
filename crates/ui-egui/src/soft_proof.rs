//! View › Proof Colors and View › Proof Setup: the window's soft proof. The condition and its rules are
//! `designcraft_color::cms::ProofSetup` and `designcraft_engine::cmd::proof_condition`.

use designcraft_color::cms::{self, ProofSetup, ProofTarget};
use designcraft_engine::cmd::{PROOF_NEEDS_COLOR_MANAGEMENT, proof_condition, proof_json};
use serde_json::{Map, Value, json};

use crate::DesignApp;

/// Whether colour management is on: a proof needs its profiles.
pub(crate) fn available() -> bool {
    cms::working().enabled
}

fn tr(app: &DesignApp, text: &str) -> String {
    crate::i18n::tr(&app.ui.language, text).to_owned()
}

/// Runs one of the proof's commands. A refusal is on the status line too: a menu row or a shortcut shows none.
pub(crate) fn command(app: &mut DesignApp, id: &str, p: &Value) -> Result<Value, String> {
    let done = match id {
        "view.proofColors" => set_colors(app, p),
        "app.proofSetupDialog" => crate::dialogs::proof_form::open(app),
        _ => set_up(app, p),
    };
    if let Err(e) = &done {
        let said = tr(app, e);
        app.status_announced(said);
    }
    done
}

/// `view.proofColors`.
fn set_colors(app: &mut DesignApp, p: &Value) -> Result<Value, String> {
    let on = p.get("on").and_then(Value::as_bool).unwrap_or(!app.ui.proof_colors);
    if on && !available() {
        return Err(PROOF_NEEDS_COLOR_MANAGEMENT.into());
    }
    turn(app, on);
    Ok(json!(on))
}

/// `view.proofSetup`: the condition with the members `p` gives. A target turns the proof on.
fn set_up(app: &mut DesignApp, p: &Value) -> Result<Value, String> {
    let on = app.ui.proof_colors || names_target(p);
    set_condition(app, p, on)
}

/// Whether `p` gives the condition a target, which needs colour management.
fn names_target(p: &Value) -> bool {
    p.get("target").is_some_and(|t| !t.is_null())
}

/// Changes the members of the condition that `p` gives, and turns the proof on the canvas `on` or off.
pub(crate) fn set_condition(app: &mut DesignApp, p: &Value, on: bool) -> Result<Value, String> {
    if names_target(p) && !available() {
        return Err(PROOF_NEEDS_COLOR_MANAGEMENT.into());
    }
    let mut p: Map<String, Value> = p.as_object().cloned().unwrap_or_default();
    if p.get("simulatePaper").and_then(Value::as_str) == Some("toggle") {
        p.insert("simulatePaper".into(), json!(!app.ui.proof_setup.simulate_paper));
    }
    app.ui.proof_setup = proof_condition(&app.ui.proof_setup, &p)?;
    turn(app, on);
    let mut out = proof_json(&app.ui.proof_setup);
    out["on"] = json!(on);
    Ok(out)
}

/// Redraws the canvas with the proof `on` or off, and says so when that changed.
fn turn(app: &mut DesignApp, on: bool) {
    app.canvas.shown = None;
    if app.ui.proof_colors == on {
        return;
    }
    app.ui.proof_colors = on;
    let said = tr(app, if on { "Proof Colors on" } else { "Proof Colors off" });
    let missing = if on { missing_profile(app) } else { None };
    app.status_announced(missing.map_or(said.clone(), |missing| format!("{said}. {missing}")));
}

/// Turns the proof off once colour management is off. It is checked every frame because the setting changes through
/// the Color Settings dialog, its command, a preset and the control channel.
pub(crate) fn follow_color_management(app: &mut DesignApp) {
    if app.ui.proof_colors && !available() {
        turn(app, false);
        let said = format!("{}. {}", app.ui.status, tr(app, PROOF_NEEDS_COLOR_MANAGEMENT));
        app.status_announced(said);
    }
}

/// Says that the profile the proof simulates isn't there, for a window that starts with the proof on.
pub(crate) fn announce_missing_profile(app: &mut DesignApp) {
    if app.ui.proof_colors
        && available()
        && let Some(missing) = missing_profile(app)
    {
        app.status_announced(missing);
    }
}

fn missing_profile(app: &DesignApp) -> Option<String> {
    let target = &app.ui.proof_setup.target;
    let name = target.profile().filter(|_| !target.available())?;
    Some(tr(app, "\"{name}\" isn't available; proofing Document CMYK").replace("{name}", name))
}

/// The device `target` simulates, by the profile's own name or in the language `lang`; a profile that isn't loaded is
/// marked.
pub(crate) fn device_name(lang: &str, target: &ProofTarget) -> String {
    let tr = |s: &str| crate::i18n::tr(lang, s).to_owned();
    match target.profile() {
        Some(name) if target.available() => name.to_owned(),
        Some(name) => tr("{name} (not available)").replace("{name}", name),
        None => tr(target.label()),
    }
}

/// `proof` in one line: "Proof: <device>, <intent>, <options that are on>".
pub(crate) fn condition_line(lang: &str, proof: &ProofSetup) -> String {
    let settings = proof.parts().into_iter().skip(1).map(|part| crate::i18n::tr(lang, part).to_owned());
    let parts: Vec<String> = std::iter::once(device_name(lang, &proof.target)).chain(settings).collect();
    crate::i18n::tr(lang, "Proof: {device}").replace("{device}", &parts.join(", "))
}

/// "Proof: <device>" while the proof is on, the device the one the canvas shows.
pub(crate) fn status_label(app: &DesignApp) -> Option<String> {
    if !app.ui.proof_colors {
        return None;
    }
    let target = &app.ui.proof_setup.target;
    let device = match target.profile() {
        Some(name) if target.available() => name.to_owned(),
        Some(_) => tr(app, ProofTarget::WorkingCmyk.label()),
        None => tr(app, target.label()),
    };
    Some(tr(app, "Proof: {device}").replace("{device}", &device))
}

/// Whether a row of View › Proof Setup shows the whole condition: a target the menu lists, with no option on that no
/// row sets. Customize… is checked otherwise.
pub(crate) fn in_a_menu_row(app: &DesignApp) -> bool {
    let proof = &app.ui.proof_setup;
    let listed = proof.target.profile().is_none() && proof.target != ProofTarget::Tritanopia;
    listed && !proof.simulate_black && !proof.preserve_cmyk && !proof.preserve_rgb
}

/// Why a row of the View menu with the command `id` can't be chosen, for the proof's rows.
pub(crate) fn row_refusal(app: &DesignApp, id: &str, params: &Value) -> Option<&'static str> {
    let needs_management = match id {
        "view.proofColors" | "app.proofSetupDialog" => true,
        "view.proofSetup" => params.get("target").is_some(),
        _ => return None,
    };
    if needs_management && !available() {
        return Some(PROOF_NEEDS_COLOR_MANAGEMENT);
    }
    let paper = id == "view.proofSetup" && params.get("simulatePaper").is_some();
    (paper && !app.ui.proof_setup.target.has_paper()).then_some("The device being proofed has no paper to simulate")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Without colour management no proof can start, one that runs stops, and turning one off still works.
    #[test]
    fn color_management_off_refuses_a_proof_and_stops_a_running_one() {
        let _settings = designcraft_engine::colormgmt::lock_settings();
        let mut app = DesignApp::new(designcraft_engine::Session::new(), crate::Services::default());
        app.color_applied = true;
        let ctx = crate::test_window::context();
        app.run("view.proofSetup", json!({"target": "srgb"})).unwrap();
        app.run("color.settings", json!({"enabled": false})).unwrap();
        let before = app.ui.proof_setup.clone();
        app.logic(&ctx);
        assert!(!app.ui.proof_colors, "the running proof stops");
        assert!(app.ui.status_announce.as_deref().is_some_and(|said| said.contains(PROOF_NEEDS_COLOR_MANAGEMENT)), "and says why");
        for (id, p) in [
            ("view.proofColors", json!({"on": true})),
            ("view.proofColors", json!({})),
            ("view.proofSetup", json!({"target": "workingCmyk"})),
            ("app.proofSetupDialog", json!({})),
        ] {
            assert_eq!(app.run(id, p.clone()), Err(PROOF_NEEDS_COLOR_MANAGEMENT.to_owned()), "{id} {p}");
        }
        assert!(!app.ui.proof_colors && app.ui.dialog.is_none());
        assert_eq!(app.ui.proof_setup, before, "a refusal changes nothing");
        app.run("view.proofColors", json!({"on": false})).unwrap();
        app.run("view.proofSetup", json!({"intent": "perceptual"})).unwrap();
        assert_ne!(app.ui.proof_setup.intent, before.intent);
        assert!(!app.ui.proof_colors, "a condition without a target starts no proof");
    }
}
