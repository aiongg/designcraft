//! View › Proof Setup › Customize…: the proof condition as a form. The draft holds the members of
//! `view.proofSetup`, each edit goes through the same parser, so the rules about which options a device has are its own,
//! and OK hands them to that command.

use super::Dialog;
use super::frame_forms::{field, message};
use super::framework::Form;
use super::print_dialog;
use crate::DesignApp;
use craft_ui_widgets::choice::Checkbox;
use craft_ui_widgets::contract::{Bind, Entry, Politeness, Props as _, Show as _, ShowContainer as _, announce};
use craft_ui_widgets::layout_components::Stack;
use craft_ui_widgets::pickers::Select;
use craft_ui_widgets::runtime::focus::{FocusRequest, Initial};
use designcraft_color::cms::{self, Intent, ProofSetup, ProofTarget};
use designcraft_engine::cmd::{PROOF_KEYS, PROOF_NEEDS_COLOR_MANAGEMENT, proof_condition, proof_json};
use egui::Ui;
use serde_json::{Map, Value, json};

pub(crate) const ID: &str = "proofCondition";
/// The draft field Reset sets.
const RESET: &str = "reset";
/// The draft field that names the member a refused OK was about, whose control takes the focus.
const FOCUS: &str = "focus";

pub(crate) const FORM: Form = Form::new(show).width(480.0).initial_focus(Initial::First).actions(&[("Reset", RESET)]).blocked(blocked);

/// The colour-vision targets under their group's heading.
const VISION: [(ProofTarget, &str); 3] =
    [(ProofTarget::Protanopia, "Protanopia"), (ProofTarget::Deuteranopia, "Deuteranopia"), (ProofTarget::Tritanopia, "Tritanopia")];

const NEEDS_CMYK: &str = "Needs a CMYK device";

/// Opens the dialog on the window's condition.
pub(crate) fn open(app: &mut DesignApp) -> Result<Value, String> {
    if !crate::soft_proof::available() {
        return Err(PROOF_NEEDS_COLOR_MANAGEMENT.into());
    }
    app.ui.dialog = Some(dialog(app, &Value::Null));
    Ok(Value::Null)
}

/// Opens the dialog on `condition`, the one the Print draft `print` has. It takes Print's place and gives the draft back when
/// it closes.
pub(super) fn open_from_print(app: &mut DesignApp, print: Dialog, condition: &ProofSetup) -> Result<(), String> {
    if !crate::soft_proof::available() {
        return Err(PROOF_NEEDS_COLOR_MANAGEMENT.into());
    }
    let mut d = Dialog::new(ID, proof_json(condition));
    d.held = Some(Box::new(print));
    app.ui.dialog = Some(d);
    Ok(())
}

/// The dialog over the window's condition, with the members `fields` gives over it.
pub(crate) fn dialog(app: &DesignApp, fields: &Value) -> Dialog {
    let mut d = Dialog::new(ID, proof_json(&app.ui.proof_setup));
    for (key, value) in fields.as_object().into_iter().flatten() {
        edit(&mut d, key, value.clone());
    }
    d
}

/// The condition `members` stand for, read as [`drafted`] reads the draft's.
pub(super) fn condition(members: &Value) -> ProofSetup {
    drafted(&Dialog::new(ID, members.clone()))
}

/// The condition the draft holds; a member that doesn't read keeps its default, and OK refuses it.
fn drafted(d: &Dialog) -> ProofSetup {
    ProofSetup {
        target: ProofTarget::parse(&d.s("target")).unwrap_or_default(),
        intent: Intent::parse(&d.s("intent")).unwrap_or_default(),
        simulate_paper: d.b("simulatePaper"),
        simulate_black: d.b("simulateBlack"),
        preserve_cmyk: d.b("preserveCmyk"),
        preserve_rgb: d.b("preserveRgb"),
        separations: None,
    }
}

/// Sets a member of the draft, and what the condition's rules change with it. A value they refuse stays as given: OK
/// says why.
pub(super) fn edit(d: &mut Dialog, key: &str, value: Value) {
    if PROOF_KEYS.contains(&key) {
        d.fields.remove("status");
        let before = drafted(d);
        let change: Map<String, Value> = std::iter::once((key.to_owned(), value.clone())).collect();
        if let Ok(after) = proof_condition(&before, &change) {
            let (before, after) = (proof_json(&before), proof_json(&after));
            for member in PROOF_KEYS.into_iter().filter(|member| *member == key || before[*member] != after[*member]) {
                d.fields.insert(member.into(), after[member].clone());
            }
            return;
        }
    }
    d.fields.insert(key.into(), value);
}

/// OK: `view.proofSetup` with every member. Opened from Print, it leaves Proof Colors as they are and gives the draft back
/// with the new condition. A refusal keeps the dialog open with the reason, on the control it is about.
pub(super) fn confirm(app: &mut DesignApp, mut d: Dialog) -> Result<Value, String> {
    let condition: Map<String, Value> = PROOF_KEYS.iter().filter_map(|key| Some(((*key).to_owned(), d.fields.get(*key)?.clone()))).collect();
    let on = app.ui.proof_colors || d.held.is_none();
    let done = crate::soft_proof::set_condition(app, &Value::Object(condition), on);
    if let Err(e) = &done {
        let about = PROOF_KEYS.into_iter().find(|key| e.contains(&format!("`{key}`")) || e.starts_with(&format!("unknown {key}")));
        d.fields.insert(FOCUS.into(), json!(about.unwrap_or("target")));
        d.fields.insert("status".into(), json!(e));
        d.announce_status = true;
        app.ui.dialog = Some(d);
    } else if let Some(mut print) = d.held.take() {
        print_dialog::set_proof(&mut print, proof_json(&app.ui.proof_setup));
        print_dialog::give_back(app, *print);
    }
    done
}

/// The name of the draft's device when it can't be simulated: a profile that isn't loaded.
fn unavailable(d: &Dialog) -> Option<String> {
    let id = d.s("target");
    match ProofTarget::parse(&id) {
        Some(target) if target.available() => None,
        Some(target) => Some(target.label().to_owned()),
        None => Some(id),
    }
}

/// Why OK is disabled.
fn blocked(app: &DesignApp, d: &Dialog) -> Option<String> {
    let name = unavailable(d)?;
    Some(crate::i18n::tr(&app.ui.language, "\"{name}\" isn't available. Choose another device.").replace("{name}", &name))
}

/// The member whose control takes the focus in this pass. A measuring run of the body leaves it for the run that shows.
fn taken_focus(ui: &Ui, d: &mut Dialog) -> String {
    let key = d.s(FOCUS);
    if !ui.is_sizing_pass() && !craft_ui_widgets::runtime::measure::active(ui.ctx()) {
        d.fields.remove(FOCUS);
    }
    key
}

/// An edit of a member that a control reported in this pass.
type Edited = Option<(&'static str, Value)>;

fn show(app: &mut DesignApp, ui: &mut Ui, d: &mut Dialog) -> Option<bool> {
    if d.fields.remove(RESET).is_some() {
        if let Value::Object(defaults) = proof_json(&ProofSetup::default()) {
            d.fields.extend(defaults);
        }
        // The controls change away from the focus, which stays on the button.
        d.fields.insert("status".into(), json!("Default options restored"));
        d.announce_status = true;
        ui.ctx().request_repaint();
    }
    let lang = app.ui.language.clone();
    let focus = taken_focus(ui, d);
    let proof = drafted(d);
    let missing = blocked(app, d);
    let status = d.s("status");
    let mut edited: Edited = None;
    Stack::new().id_salt("proof_condition").fill_width().show(ui, |ui, _| {
        let edits = [
            device(ui, &lang, d, missing.as_deref(), focus == "target"),
            preserve(ui, &lang, &proof, &focus),
            intent(ui, &lang, &proof, focus == "intent"),
            simulate(ui, &lang, &proof, &focus),
        ];
        // The body can run more than once in a pass, and only one of the runs reports the edit.
        edited = edits.into_iter().flatten().next().or(edited.take());
        if !status.is_empty() {
            message(ui, crate::i18n::tr(&lang, &status));
        }
    });
    if let Some((key, value)) = edited {
        edit(d, key, value);
        let said = automatic_changes(&lang, key, &proof, &drafted(d));
        if !said.is_empty() {
            announce(ui.ctx(), said.join(". "), Politeness::Polite);
        }
    }
    None
}

/// What an edit of `key` changed besides it, as announced.
fn automatic_changes(lang: &str, key: &str, before: &ProofSetup, after: &ProofSetup) -> Vec<String> {
    let tr = |s: &str| crate::i18n::tr(lang, s).to_owned();
    let mut said = Vec::new();
    if key != "intent" && before.effective_intent() != after.effective_intent() {
        said.push(tr("Rendering Intent set to {}").replace("{}", &tr(after.effective_intent().label())));
    }
    for (option, label, was, is) in [
        ("simulatePaper", "Simulate Paper Color", before.simulate_paper, after.simulate_paper),
        ("simulateBlack", "Simulate Black Ink", before.simulate_black, after.simulate_black),
        ("preserveCmyk", "Preserve CMYK Numbers", before.preserve_cmyk, after.preserve_cmyk),
        ("preserveRgb", "Preserve RGB Numbers", before.preserve_rgb, after.preserve_rgb),
    ] {
        if option != key && was && !is {
            said.push(tr("{} turned off").replace("{}", &tr(label)));
        }
    }
    said
}

/// The devices by group: the document's and the monitor's, the CMYK and RGB profiles, the colour-vision simulations.
fn devices(lang: &str) -> Vec<Entry<String>> {
    let tr = |s: &str| crate::i18n::tr(lang, s).to_owned();
    let mut entries = vec![Entry::heading(tr("Document and monitor"))];
    let is_vision = |target: &ProofTarget| VISION.iter().any(|(vision, _)| vision == target);
    entries.extend(ProofTarget::FIXED.iter().filter(|target| !is_vision(target)).map(|target| Entry::new(target.id(), tr(target.label()))));
    let (cmyk, rgb) = cms::proof_profiles();
    let groups: [(&str, Vec<String>, fn(String) -> ProofTarget); 2] =
        [("CMYK profiles", cmyk, ProofTarget::Cmyk), ("RGB profiles", rgb, ProofTarget::Rgb)];
    for (heading, names, target) in groups {
        if !names.is_empty() {
            entries.push(Entry::heading(tr(heading)));
            entries.extend(names.into_iter().map(|name| Entry::new(target(name.clone()).id(), name)));
        }
    }
    entries.push(Entry::heading(tr("Color blindness")));
    entries.extend(VISION.iter().map(|(target, name)| Entry::new(target.id(), tr(name)).closed_label(tr(target.label()))));
    entries
}

fn device(ui: &mut Ui, lang: &str, d: &Dialog, missing: Option<&str>, focus: bool) -> Edited {
    let tr = |s: &str| crate::i18n::tr(lang, s).to_owned();
    let entries = devices(lang);
    let current = d.s("target");
    let label = tr("Device to Simulate:");
    let mut picked = None;
    field(ui, &label, "proof_device", |ui| {
        let mut picker = Select::new(label.clone(), Bind::given(current.clone()), &entries)
            .keeps_name(true)
            .enter_submits(true)
            .id_salt("proof_device_picker");
        if let Some(why) = missing {
            let name = unavailable(d).unwrap_or_default();
            picker = picker.unlisted_label(tr("{name} (not available)").replace("{name}", &name)).description(why.to_owned());
        } else if !entries.iter().any(|entry| entry.value() == Some(&current)) {
            // A profile known by another of its names.
            picker = picker.unlisted_label(ProofTarget::parse(&current).map_or_else(|| current.clone(), |target| target.label().to_owned()));
        }
        if focus {
            picker = picker.request_focus(FocusRequest::Take);
        }
        let next = picker.show(ui).events.committed().cloned().filter(|next| *next != current);
        picked = next.map(|next| ("target", json!(next))).or(picked.take());
    });
    if let Some(why) = missing {
        message(ui, why);
    }
    picked
}

/// An option's box, with the reason under it while it can't be chosen.
fn option_box(ui: &mut Ui, lang: &str, key: &'static str, label: &str, on: bool, unmet: Option<&str>, focus: &str) -> Edited {
    let tr = |s: &str| crate::i18n::tr(lang, s).to_owned();
    let mut check = Checkbox::new(Bind::given(on)).label(tr(label)).id_salt(("proof_option", key)).enabled(unmet.is_none());
    if let Some(why) = unmet {
        check = check.description(tr(why));
    }
    if focus == key {
        check = check.request_focus(FocusRequest::Take);
    }
    let next = check.show(ui).events.committed().copied().filter(|next| *next != on);
    if let Some(why) = unmet {
        message(ui, &tr(why));
    }
    next.map(|next| (key, json!(next)))
}

fn preserve(ui: &mut Ui, lang: &str, proof: &ProofSetup, focus: &str) -> Edited {
    let target = &proof.target;
    let no_cmyk = (!target.is_cmyk()).then_some(NEEDS_CMYK);
    let no_rgb = (!target.is_rgb_device()).then_some("Needs an RGB device: sRGB or an RGB profile");
    let cmyk = option_box(ui, lang, "preserveCmyk", "Preserve CMYK Numbers", proof.preserve_cmyk, no_cmyk, focus);
    let rgb = option_box(ui, lang, "preserveRgb", "Preserve RGB Numbers", proof.preserve_rgb, no_rgb, focus);
    let note = if proof.preserve_cmyk {
        Some("On screen, preserved numbers are recovered from the displayed colors. A printed proof uses the exact numbers.")
    } else {
        proof.preserve_rgb.then_some("Preserved numbers are recovered from the displayed colors, on screen and in a printed proof.")
    };
    if let Some(note) = note {
        message(ui, crate::i18n::tr(lang, note));
    }
    cmyk.or(rgb)
}

fn intent(ui: &mut Ui, lang: &str, proof: &ProofSetup, focus: bool) -> Edited {
    let tr = |s: &str| crate::i18n::tr(lang, s).to_owned();
    let entries: Vec<Entry<String>> = Intent::ALL.iter().map(|intent| Entry::new(intent.id().to_owned(), tr(intent.label()))).collect();
    let current = proof.effective_intent().id().to_owned();
    let forced = proof.simulate_paper.then(|| tr("Simulate Paper Color uses Absolute Colorimetric"));
    let label = tr("Rendering Intent:");
    let mut picked = None;
    field(ui, &label, "proof_intent", |ui| {
        let mut picker = Select::new(label.clone(), Bind::given(current.clone()), &entries)
            .keeps_name(true)
            .enter_submits(true)
            .id_salt("proof_intent_picker")
            .enabled(forced.is_none());
        if let Some(why) = &forced {
            picker = picker.description(why.clone());
        }
        if focus {
            picker = picker.request_focus(FocusRequest::Take);
        }
        let next = picker.show(ui).events.committed().cloned().filter(|next| *next != current);
        picked = next.map(|next| ("intent", json!(next))).or(picked.take());
    });
    if let Some(why) = &forced {
        message(ui, why);
    }
    picked
}

fn simulate(ui: &mut Ui, lang: &str, proof: &ProofSetup, focus: &str) -> Edited {
    let target = &proof.target;
    let no_paper = (!target.has_paper()).then_some("Needs a CMYK device or an RGB profile");
    let no_black = if target.is_cmyk() {
        proof.simulate_paper.then_some("Simulate Paper Color shows the printed black too")
    } else {
        Some(NEEDS_CMYK)
    };
    let paper = option_box(ui, lang, "simulatePaper", "Simulate Paper Color", proof.simulate_paper, no_paper, focus);
    let black = option_box(ui, lang, "simulateBlack", "Simulate Black Ink", proof.simulate_black, no_black, focus);
    if let Some(note) = ink_note(target) {
        message(ui, crate::i18n::tr(lang, note));
    }
    paper.or(black)
}

/// What Simulate Black Ink can't change with the uncalibrated devices.
fn ink_note(target: &ProofTarget) -> Option<&'static str> {
    let document = || cms::active_settings().cmyk;
    let profile = match target {
        ProofTarget::WorkingCmyk => document(),
        ProofTarget::Cmyk(name) if target.available() => name.clone(),
        ProofTarget::Cmyk(_) => document(),
        _ => return None,
    };
    match profile.as_str() {
        cms::GENERIC_CMYK => Some("Generic CMYK always shows its black ink as it prints."),
        cms::DEVICE_CMYK => Some("Device CMYK is uncalibrated: it has no paper or ink color to simulate."),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::super::table_layout_kit as kit;
    use super::*;
    use egui::accesskit::Role;

    const CHECK: &[Role] = &[Role::CheckBox];
    const BUTTON: &[Role] = &[Role::Button];

    /// A device takes away the options it doesn't have, Simulate Paper Color takes the intent and the black ink with it,
    /// and nothing reaches the window before OK.
    #[test]
    fn a_device_and_the_paper_disable_what_they_exclude_and_only_ok_applies() {
        let _settings = designcraft_engine::colormgmt::lock_settings();
        let mut app = kit::app(1, false);
        app.run("view.proofSetup", json!({"intent": "perceptual"})).unwrap();
        kit::open(&mut app, "app.proofSetupDialog");
        let mut h = kit::harness(app);
        let opened = h.state().ui.proof_setup.clone();

        assert!(kit::disabled(&h, CHECK, "Preserve RGB Numbers", 0));
        kit::click(&mut h, CHECK, "Preserve CMYK Numbers", 0);
        kit::click(&mut h, CHECK, "Simulate Black Ink", 0);
        kit::click(&mut h, CHECK, "Simulate Paper Color", 0);
        assert!(kit::disabled(&h, &[Role::ComboBox], "Rendering Intent:", 0) && kit::disabled(&h, CHECK, "Simulate Black Ink", 0));
        assert!(kit::picker_shows(&h, "Rendering Intent:", "Absolute Colorimetric"));
        assert!(kit::draft(&h).b("preserveCmyk") && !kit::draft(&h).b("simulateBlack"));

        kit::pick(&mut h, "Device to Simulate:", ProofTarget::Srgb.label());
        kit::steps(&mut h, 2);
        assert!(kit::disabled(&h, CHECK, "Preserve CMYK Numbers", 0) && !kit::disabled(&h, CHECK, "Preserve RGB Numbers", 0));
        assert!(!kit::draft(&h).b("preserveCmyk") && !kit::draft(&h).b("simulatePaper"), "the RGB device clears them");
        assert!(kit::picker_shows(&h, "Rendering Intent:", "Perceptual"), "the chosen intent comes back");

        kit::click(&mut h, BUTTON, "Cancel", 0);
        assert!(h.state().ui.dialog.is_none());
        assert_eq!((&h.state().ui.proof_setup, h.state().ui.proof_colors), (&opened, false), "Cancel changes nothing");

        kit::reopen(&mut h, "app.proofSetupDialog");
        kit::pick(&mut h, "Device to Simulate:", ProofTarget::Srgb.label());
        kit::steps(&mut h, 2);
        kit::click(&mut h, BUTTON, "OK", 0);
        assert!(h.state().ui.dialog.is_none() && h.state().ui.proof_colors, "OK turns the proof on");
        assert_eq!(h.state().ui.proof_setup, ProofSetup { target: ProofTarget::Srgb, ..opened });
    }

    /// The device of a condition whose profile isn't loaded can't be accepted, with the button or with Enter, until
    /// another one is chosen.
    #[test]
    fn a_missing_profile_blocks_ok_until_another_device_is_chosen() {
        let _settings = designcraft_engine::colormgmt::lock_settings();
        let mut app = kit::app(1, false);
        app.ui.proof_setup.target = ProofTarget::Cmyk("Gone Press".into());
        kit::open(&mut app, "app.proofSetupDialog");
        let mut h = kit::harness(app);
        assert!(kit::disabled(&h, BUTTON, "OK", 0));
        kit::key(&mut h, egui::Key::Enter, egui::Modifiers::NONE);
        kit::steps(&mut h, 2);
        assert_eq!(kit::draft(&h).s("target"), "cmyk:Gone Press", "Enter neither applies nor closes");
        kit::pick(&mut h, "Device to Simulate:", "Document CMYK");
        kit::steps(&mut h, 2);
        kit::click(&mut h, BUTTON, "OK", 0);
        assert_eq!((&h.state().ui.proof_setup.target, h.state().ui.proof_colors), (&ProofTarget::WorkingCmyk, true));
    }
}
