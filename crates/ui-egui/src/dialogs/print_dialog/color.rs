//! The Print dialog's colour settings: the Color and Text As Black rows of Output, and the Color
//! Management section.
//!
//! The dialog's fields: `colorMode`, `textAsBlack`, `colorHandling` (`app` or `printer`),
//! `printerProfile` (empty: Same as Source), `preserveRgb`, `preserveCmyk`, `printSource` (`document` or
//! `proof`), `proofCondition` and `proofResolution`. A profile stays in its field while the chosen mode
//! has no use for it, and comes back with the mode; the job's parameters carry it only where it applies.
//! So does the proof's condition while the document prints.

use craft_ui::patterns::form_dialogs::{Param, ParamKind};
use craft_ui::runtime::env::Label;
use designcraft_color::cms::{self, ProfileKind};
use designcraft_engine::cmd::{
    DEFAULT_PRINT_PROOF_RESOLUTION, DOCUMENT_CMYK, PRINT_DOUBLE_CONVERSION, PRINT_PROOF_CMYK_NUMBERS, PRINT_PROOF_PICTURES, PRINT_PROOF_RESOLUTIONS,
    PRINT_PROOF_RGB_NUMBERS, PROOF_NEEDS_COLOR_MANAGEMENT, PrintPageColors, PrintPictures, PrintSentColors, check_print_colors, print_sent_colors,
};
use serde_json::{Map, Value, json};

use super::host::choice;
use super::{SectionSpec, pass_through, print_choice, seed_field, separations};
use crate::DesignApp;
use crate::dialogs::{Dialog, proof_form};
use crate::i18n::tr;
use crate::soft_proof;

pub(super) const SECTION: SectionSpec = SectionSpec {
    keys: &["colorManagement", "proofResolution"],
    seed,
    params,
    check,
    action,
    announcement,
    ..SectionSpec::new("colorManagement", "Color Management", rows)
};

/// The draft field with the condition a proof prints with, as the job's `colorManagement.proof` takes it.
pub(super) const CONDITION: &str = "proofCondition";
/// The action of the Customize… button.
const CUSTOMIZE: &str = "customizeProof";

pub(super) const MODES: [(&str, &str); 5] = [
    ("unchanged", "Composite Leave Unchanged"),
    ("gray", "Composite Gray"),
    ("rgb", "Composite RGB"),
    ("cmyk", "Composite CMYK"),
    ("separations", "Separations"),
];
const SOURCES: [(&str, &str); 2] = [("document", "Document"), ("proof", "Proof")];

/// Why a proof takes no grey or CMYK pages, no plates and no PDF standard.
const NO_GRAY_OR_CMYK: &str =
    "Composite Gray and Composite CMYK are unavailable: a proof prints as RGB pictures. Use Composite RGB or Composite Leave Unchanged.";
const NO_PLATES: &str = "Separations are unavailable with a proof. To proof the plates, set Print to Document and Output to Proof of the plates.";
pub(super) const NO_STANDARD: &str = "A proof prints only with Standard set to None: its pages are pictures.";

/// Said when Print changes, as the rows of other sections change with it.
const PROOF_CHOSEN: &str =
    "Unavailable with a proof: Composite Gray and CMYK, Separations, Simulate Overprint, PDF standards, Print as Bitmap, the job's Preserve Numbers";
const DOCUMENT_CHOSEN: &str = "Available again: Composite Gray and CMYK, Separations, PDF standards, Print as Bitmap";

const HANDLING: [(&str, &str); 2] = [("app", "Let DesignCraft Determine Colors"), ("printer", "Let Printer Determine Colors")];

/// Why the printer can't determine the colours while the PDF standard or the stored output settings convert them.
const SETTINGS_CONVERT: &str =
    "These PDF settings convert the colors, so the printer can't determine them. Pick Composite RGB or Composite CMYK instead.";

fn line(lang: &str, key: &str, text: &str) -> Param {
    Param::content_line(key, tr(lang, text).to_owned())
}

/// The field `key` of a choice, `default` when it is unset or no text.
fn chosen(d: &Dialog, key: &str, default: &'static str) -> String {
    d.fields.get(key).and_then(Value::as_str).filter(|v| !v.is_empty()).unwrap_or(default).to_owned()
}

/// Whether the job prints a proof instead of the document.
pub(super) fn proof(d: &Dialog) -> bool {
    d.s("printSource") == "proof"
}

/// The device the job `params` proofs, by its name; `None` when it prints the document.
pub(super) fn proofed_device(lang: &str, params: &Value) -> Option<String> {
    let management = &params["colorManagement"];
    (management["source"] == "proof").then(|| soft_proof::device_name(lang, &proof_form::condition(&management["proof"]).target))
}

pub(super) fn mode(d: &Dialog) -> String {
    chosen(d, "colorMode", "unchanged")
}

/// The older `grayscale: true` a draft was given through the control channel becomes Composite Gray, so the
/// Color row shows it and can change it.
pub(super) fn adopt_grayscale(d: &mut Dialog) {
    if d.b("grayscale") {
        d.fields.insert("colorMode".into(), json!("gray"));
    }
    d.fields.remove("grayscale");
}

/// The modes that a proof, or else the PDF standard, rules out, each with the reason as the pane says it.
fn ruled_out(d: &Dialog) -> &'static [(&'static str, &'static str)] {
    if proof(d) {
        return &[("gray", NO_GRAY_OR_CMYK), ("cmyk", NO_GRAY_OR_CMYK), ("separations", NO_PLATES)];
    }
    match d.s("standard").as_str() {
        "a2b" => &[("cmyk", "Composite CMYK is unavailable: PDF/A files are RGB.")],
        "x4" | "x1a" => &[("rgb", "Composite RGB is unavailable: PDF/X files are CMYK.")],
        _ => &[],
    }
}

/// The colour rows of the Output section.
pub(super) fn output_rows(app: &DesignApp, d: &Dialog) -> Vec<Param> {
    let lang = &app.ui.language;
    let mut color = Param::new("colorMode", tr(lang, "Color:").to_owned(), choice(lang, &MODES, ParamKind::choice));
    let ruled_out = ruled_out(d);
    for (id, why) in ruled_out {
        color = color.disabled_option(*id, tr(lang, why).to_owned());
    }
    let mut rows = vec![color];
    let mut whys: Vec<&str> = ruled_out.iter().map(|(_, why)| *why).collect();
    whys.dedup();
    rows.extend(whys.into_iter().enumerate().map(|(at, why)| line(lang, &format!("colorModeNote{at}"), why)));
    let sent = sent(d);
    if sent.rules_printer_out() && sent.pictures.is_none() {
        let profile = match &sent.pages {
            PrintPageColors::Cmyk(name) if name != DOCUMENT_CMYK => name.as_str(),
            PrintPageColors::Cmyk(_) => tr(lang, "the document's CMYK"),
            _ => cms::SRGB,
        };
        let said = tr(lang, "With these PDF settings, the colors are written in {profile}.").replace("{profile}", profile);
        rows.push(Param::content_line("outputNote", said));
    }
    rows.push(Param::new("textAsBlack", tr(lang, "Text As Black").to_owned(), ParamKind::bool(false)));
    rows
}

/// The colour fields of the Output section from stored `params`. Settings stored with the older
/// `grayscale` open as Composite Gray.
pub(super) fn output_seed(d: &mut Dialog, params: &Value) {
    let old_gray = params.get("grayscale").and_then(Value::as_bool) == Some(true);
    if let Some(mode) = params.get("colorMode").and_then(Value::as_str).or(old_gray.then_some("gray")) {
        d.fields.insert("colorMode".into(), json!(mode));
    }
    if let Some(on) = params.get("textAsBlack").and_then(Value::as_bool) {
        d.fields.insert("textAsBlack".into(), json!(on));
    }
}

pub(super) fn output_params(d: &Dialog, params: &mut Value) {
    params["colorMode"] = if d.b("grayscale") { json!("gray") } else { print_choice(d, "colorMode", json!("unchanged")) };
    params["textAsBlack"] = json!(d.b("textAsBlack"));
    // A conversion stored with the document gives way to a mode or a proof that converts: they are one choice. One
    // into RGB also gives way to pages made from plates, which need the document's inks.
    let to_rgb = params["output"]["destination"].as_str().is_some_and(|name| name.trim() == cms::SRGB);
    if (converts(d) || proof(d) || (to_rgb && separations::from_plates(d)))
        && let Some(output) = params.get_mut("output").and_then(Value::as_object_mut)
    {
        output.remove("conversion");
        output.remove("destination");
        if output.is_empty()
            && let Some(params) = params.as_object_mut()
        {
            params.remove("output");
        }
    }
}

/// Why the mode and the standard can't print together, or with a proof.
pub(super) fn output_check(d: &Dialog) -> Option<String> {
    let mode = mode(d);
    let ruled_out = ruled_out(d).iter().find(|(id, _)| *id == mode).map(|(_, why)| *why);
    let why = ruled_out.or_else(|| (proof(d) && chosen(d, "standard", "none") != "none").then_some(NO_STANDARD));
    why.map(str::to_owned)
}

/// What the job's file holds, with the settings stored with the document that have no control here.
fn sent(d: &Dialog) -> PrintSentColors {
    print_sent_colors(&super::print_params(d))
}

/// Whether the PDF settings convert the colours, so the printer can't be left to determine them. A PDF sent as is goes to the
/// printer in whatever colours it has.
fn rules_printer_out(d: &Dialog) -> bool {
    !pass_through::on(d) && sent(d).rules_printer_out()
}

/// Whether the mode writes every colour as RGB or as CMYK.
fn converts(d: &Dialog) -> bool {
    matches!(mode(d).as_str(), "rgb" | "cmyk")
}

/// Whether DesignCraft, not the printer, converts the colours.
fn by_app(d: &Dialog) -> bool {
    chosen(d, "colorHandling", "app") == "app"
}

/// Whether the printer profile has a use: DesignCraft converts, into RGB or CMYK.
fn takes_profile(d: &Dialog) -> bool {
    unavailable(d).is_none()
}

/// The chosen printer profile; empty for Same as Source, which the document's CMYK named as a profile is too.
fn profile(d: &Dialog) -> String {
    Some(chosen(d, "printerProfile", "")).filter(|name| name != DOCUMENT_CMYK).unwrap_or_default()
}

/// What the note says when the printer handles the colours: what the pages it gets are written as.
fn printer_note(sent: &PrintSentColors) -> &'static str {
    match (sent.pictures, &sent.pages) {
        (Some(PrintPictures::Gray | PrintPictures::Plates), _) => "DesignCraft sends the pages as gray pictures. The printer handles the rest.",
        (Some(PrintPictures::Rgb | PrintPictures::Proof), _) => "DesignCraft sends the pages as RGB pictures. The printer handles the rest.",
        (Some(PrintPictures::Cmyk), _) => "DesignCraft sends the pages as CMYK pictures. The printer handles the rest.",
        (None, PrintPageColors::Srgb) => "DesignCraft writes the pages in sRGB. The printer handles the rest.",
        (None, PrintPageColors::Cmyk(_)) => "DesignCraft writes the pages in the document's CMYK. The printer handles the rest.",
        (None, PrintPageColors::Document) => "The printer converts the colors; DesignCraft sends them unchanged.",
    }
}

/// Same as Source, sRGB and the CMYK profiles the colour settings know. Those the mode can't print
/// into are disabled; a chosen profile that is no longer loaded stays listed, so the row shows what
/// the job is refused for.
fn profile_row(lang: &str, d: &Dialog) -> Param {
    let picked = profile(d);
    let cmyk: Vec<String> = cms::profiles().into_iter().filter(|p| p.kind == ProfileKind::Cmyk).map(|p| p.name).collect();
    let mut options = vec![(String::new(), Label::from(tr(lang, "Same as Source").to_owned()))];
    let known = picked.is_empty() || picked == cms::SRGB || cmyk.contains(&picked);
    options.extend(std::iter::once(cms::SRGB.to_owned()).chain(cmyk.iter().cloned()).map(|n| (n.clone(), Label::from(n))));
    if !known {
        options.push((picked.clone(), Label::from(tr(lang, "{name} (not loaded)").replace("{name}", &picked))));
    }
    let mut row = Param::new("printerProfile", tr(lang, "Printer Profile:").to_owned(), ParamKind::choice(options, Some(String::new())));
    if !takes_profile(d) {
        return row.disabled();
    }
    if mode(d) == "cmyk" {
        return row.disabled_option(cms::SRGB, tr(lang, "Composite CMYK needs a CMYK profile.").to_owned());
    }
    for name in cmyk {
        row = row.disabled_option(name, tr(lang, "Composite RGB prints into sRGB.").to_owned());
    }
    row
}

fn rows(app: &mut DesignApp, d: &Dialog) -> Vec<Param> {
    let lang = &app.ui.language;
    let (sent, by_app) = (sent(d), by_app(d));
    let mut handling = Param::new("colorHandling", tr(lang, "Color Handling:").to_owned(), choice(lang, &HANDLING, ParamKind::choice));
    if rules_printer_out(d) {
        handling = handling.disabled_option("printer", tr(lang, SETTINGS_CONVERT).to_owned());
    }
    let mut rows = source_rows(lang, d);
    rows.extend([handling, profile_row(lang, d)]);
    if let Some(why) = unavailable(d) {
        rows.push(line(lang, "printerProfileNote", why));
    }
    rows.extend(preserve_rows(lang, d));
    if !by_app {
        rows.push(line(lang, "colorNote", if rules_printer_out(d) { SETTINGS_CONVERT } else { printer_note(&sent) }));
    } else if sent.converted() && !proof(d) {
        rows.push(line(lang, "colorNote", PRINT_DOUBLE_CONVERSION));
    }
    rows.extend(printer_color_rows(lang, d));
    rows
}

/// Print: Document or Proof, and for a proof its condition, its resolution and what the job warns of.
fn source_rows(lang: &str, d: &Dialog) -> Vec<Param> {
    let mut source = Param::new("printSource", tr(lang, "Print:").to_owned(), choice(lang, &SOURCES, ParamKind::radio));
    let managed = soft_proof::available();
    if !managed {
        source = source.disabled_option("proof", tr(lang, PROOF_NEEDS_COLOR_MANAGEMENT).to_owned());
    }
    let mut rows = vec![source];
    if !managed {
        rows.push(line(lang, "printSourceNote", PROOF_NEEDS_COLOR_MANAGEMENT));
    }
    if !proof(d) {
        return rows;
    }
    let condition = proof_form::condition(d.fields.get(CONDITION).unwrap_or(&Value::Null));
    let (least, most) = (*PRINT_PROOF_RESOLUTIONS.start(), *PRINT_PROOF_RESOLUTIONS.end());
    let resolution = ParamKind::number(Some(least), Some(most), DEFAULT_PRINT_PROOF_RESOLUTION, 1.0, 0);
    rows.extend([
        Param::content_line("proofLine", soft_proof::condition_line(lang, &condition)).action(CUSTOMIZE, tr(lang, "Customize…").to_owned()),
        Param::new("proofResolution", tr(lang, "Resolution (dpi):").to_owned(), resolution),
    ]);
    let notes = [
        (true, "proofNote", PRINT_PROOF_PICTURES),
        (condition.preserve_cmyk, "proofCmykNote", PRINT_PROOF_CMYK_NUMBERS),
        (condition.preserve_rgb, "proofRgbNote", PRINT_PROOF_RGB_NUMBERS),
    ];
    rows.extend(notes.into_iter().filter(|(applies, ..)| *applies).map(|(_, key, text)| line(lang, key, text)));
    rows
}

/// The job's own preserve choices, each for its mode; a proof's are in its condition.
fn preserve_rows(lang: &str, d: &Dialog) -> Vec<Param> {
    let (mode, usable) = (mode(d), by_app(d) && !proof(d));
    let mut rows = Vec::new();
    for (key, label, of) in [("preserveRgb", "Preserve RGB Numbers", "rgb"), ("preserveCmyk", "Preserve CMYK Numbers", "cmyk")] {
        let row = Param::new(key, tr(lang, label).to_owned(), ParamKind::bool(false));
        rows.push(if usable && mode == of { row } else { row.disabled() });
    }
    let why = match mode.as_str() {
        _ if proof(d) => Some("The proof's condition has Preserve Numbers of its own: choose Customize…"),
        "rgb" if usable => Some("Preserve CMYK Numbers applies to Composite CMYK."),
        "cmyk" if usable => Some("Preserve RGB Numbers applies to Composite RGB."),
        _ => None,
    };
    rows.extend(why.map(|why| line(lang, "preserveNote", why)));
    rows
}

/// Customize…: the proof's condition opens in a dialog that takes this one's place and gives it back when it closes.
fn action(app: &mut DesignApp, d: &mut Dialog, id: &str) {
    if id != CUSTOMIZE {
        return;
    }
    let condition = proof_form::condition(d.fields.get(CONDITION).unwrap_or(&Value::Null));
    if let Err(why) = proof_form::open_from_print(app, d.clone(), &condition) {
        super::say(d, why);
    }
}

/// The colour options of the printer's own driver, under a heading; none without such options. Advanced lists them among
/// the driver's others.
#[cfg(unix)]
fn printer_color_rows(lang: &str, d: &Dialog) -> Vec<Param> {
    const ABOUT_COLOR: [&str; 5] = ["colormatching", "colorsync", "colormanagement", "iccprofile", "colormodel"];
    let about_color = |option: &&craft_print::PrinterOption| {
        let keyword = option.key.to_ascii_lowercase();
        ABOUT_COLOR.iter().any(|part| keyword.contains(part))
    };
    let mut rows: Vec<Param> = d.print_queue.options().iter().filter(about_color).map(|option| super::advanced::option_row(lang, option)).collect();
    if !rows.is_empty() {
        rows.insert(0, Param::section(tr(lang, "Printer Color Options").to_owned()));
    }
    rows
}

#[cfg(not(unix))]
fn printer_color_rows(_: &str, _: &Dialog) -> Vec<Param> {
    Vec::new()
}

/// Why the printer profile, and without a proof both preserve choices, are disabled.
fn unavailable(d: &Dialog) -> Option<&'static str> {
    if !by_app(d) {
        Some("The printer determines the colors, so a printer profile and preserved numbers don't apply.")
    } else if !converts(d) && !(proof(d) && mode(d) == "unchanged") {
        Some("Pick Composite RGB or Composite CMYK to use a printer profile.")
    } else {
        None
    }
}

/// What to say through the polite live region when an edit turned `before` into `after`: what a proof
/// takes away or gives back, or that the printer profile became available or stopped being so, away from
/// the control that changed.
fn announcement(lang: &str, before: &Dialog, after: &Dialog) -> Option<String> {
    if proof(before) != proof(after) {
        return Some(tr(lang, if proof(after) { PROOF_CHOSEN } else { DOCUMENT_CHOSEN }).to_owned());
    }
    if unavailable(before) == unavailable(after) {
        return None;
    }
    let Some(why) = unavailable(after) else { return Some(tr(lang, "Printer Profile available").to_owned()) };
    if by_app(after) {
        let mode = mode(after);
        let label = MODES.iter().find(|(id, _)| *id == mode).map_or(mode.as_str(), |(_, label)| tr(lang, label));
        return Some(tr(lang, "Printer Profile unavailable: color is {mode}").replace("{mode}", label));
    }
    Some(tr(lang, why).to_owned())
}

fn seed(d: &mut Dialog, params: &Value) {
    seed_field(d, params, "proofResolution");
    let Some(management) = params.get("colorManagement").and_then(Value::as_object) else { return };
    // The object says it all: a member it leaves out is at its default.
    for (key, field, default) in [
        ("source", "printSource", json!("document")),
        ("handling", "colorHandling", json!("app")),
        ("profile", "printerProfile", json!("")),
        ("preserveRgb", "preserveRgb", json!(false)),
        ("preserveCmyk", "preserveCmyk", json!(false)),
    ] {
        let value = management.get(key).filter(|v| !v.is_null()).cloned().unwrap_or(default);
        // Same as Source, left blank or by the name the engine gives it.
        let source = |name: &str| name.trim().is_empty() || name == DOCUMENT_CMYK;
        let value = if key == "profile" && value.as_str().is_some_and(source) { json!("") } else { value };
        d.fields.insert(field.into(), value);
    }
    if let Some(condition) = management.get("proof").filter(|condition| proof(d) && condition.is_object()) {
        d.fields.insert(CONDITION.into(), condition.clone());
    }
}

/// The handling, and what applies with it: a profile only in the modes that print into one. A job that prints the document
/// has no key of the proof, so storing its settings takes a stored proof away.
fn params(d: &Dialog, params: &mut Value) {
    let handling = print_choice(d, "colorHandling", json!("app"));
    let mut management = Map::new();
    if handling == "app" {
        let profile = print_choice(d, "printerProfile", Value::Null);
        if takes_profile(d) && !profile.is_null() && profile != DOCUMENT_CMYK {
            management.insert("profile".into(), profile);
        }
        for key in ["preserveRgb", "preserveCmyk"] {
            if d.b(key) {
                management.insert(key.into(), json!(true));
            }
        }
    }
    management.insert("handling".into(), handling);
    if proof(d) {
        management.insert("source".into(), json!("proof"));
        if let Some(condition) = d.fields.get(CONDITION).filter(|condition| !condition.is_null()) {
            management.insert("proof".into(), condition.clone());
        }
        params["proofResolution"] = print_choice(d, "proofResolution", json!(DEFAULT_PRINT_PROOF_RESOLUTION));
    }
    params["colorManagement"] = Value::Object(management);
}

/// The engine's refusal of the job's colours, with the settings it carries without a control. Output's check comes first
/// and says what the standard rules out.
fn check(d: &Dialog) -> Option<String> {
    if rules_printer_out(d) && !by_app(d) {
        return Some(SETTINGS_CONVERT.to_owned());
    }
    let mut job = super::print_params(d);
    // Advanced says that a proof takes no Print as Bitmap.
    if proof(d)
        && let Some(job) = job.as_object_mut()
    {
        job.remove("asBitmap");
    }
    check_print_colors(&job).err().map(|e| e.to_string())
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::dialogs::print_controls::QueueDraft;
    use crate::dialogs::print_dialog::advanced::row_key;

    /// The driver's colour options stand beside the warning about converting twice, which shows without them too.
    #[test]
    fn the_printers_color_options_are_listed_with_the_note() {
        let option = |key: &str| craft_print::PrinterOption {
            key: key.into(),
            label: key.into(),
            group: String::new(),
            choices: vec![("Off".into(), "Off".into()), ("Vendor".into(), "Vendor".into())],
            default: "Vendor".into(),
        };
        let mut app = DesignApp::new_for_panel_tests(designcraft_engine::Session::new(), crate::Services::default());
        let mut keys = |options: &[&str]| -> Vec<String> {
            let mut d = Dialog::new("print", json!({"printer": "Office", "colorMode": "cmyk"}));
            d.print_queue = QueueDraft::answered("Office", options.iter().map(|key| option(key)).collect());
            rows(&mut app, &d).into_iter().map(|row| row.key).collect()
        };
        let with = keys(&["APColorMatching", "OutputMode"]);
        assert!(with.contains(&row_key("APColorMatching")) && !with.contains(&row_key("OutputMode")), "{with:?}");
        assert_eq!(with.len(), keys(&["OutputMode"]).len() + 2, "a heading and the option");
        assert!(keys(&["OutputMode"]).contains(&"colorNote".to_owned()));
    }
}
