use super::model::{self, CONFIRMED, PASSWORDS, apply_pdf_preset, fill, pdf_export_params, pdf_preset_params, pdf_presets, settings, write};
use super::{ID, MERGE_LIFTED, MERGE_NOTE, PASSWORDS_ID, STANDARD_ID};
use crate::DesignApp;
use crate::dialogs::table_layout_kit as kit;
use crate::dialogs::{Dialog, cancel, confirm, open_pdf_export};
use craft_pdf::settings::{ColorConversion, Compatibility, CompressionSettings, Downsample, ImageCodec};
use egui::accesskit::Role;
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use serde_json::{Value, json};
use std::path::PathBuf;

const BUTTON: &[Role] = &[Role::Button];
const CHECK: &[Role] = &[Role::CheckBox];
const COMBO: &[Role] = &[Role::ComboBox];
const RADIO: &[Role] = &[Role::RadioButton];

/// An app with a document whose file dialogs answer the path given back, in a folder of its own.
fn app_with_folder() -> (tempfile::TempDir, DesignApp, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let pdf = dir.path().join("out.pdf");
    let mut app = kit::app(1, false);
    app.answer_dialogs(crate::app::file_dialogs::testing::answer_with(Some(pdf.to_string_lossy().into_owned())));
    (dir, app, pdf)
}

fn draft(app: &DesignApp) -> &Dialog {
    app.ui.dialog.as_ref().expect("a dialog is open")
}

fn set(app: &mut DesignApp, key: &str, value: Value) {
    app.ui.dialog.as_mut().expect("a dialog is open").fields.insert(key.into(), value);
}

/// Answers the file dialogs and lets the export run to its end.
fn finish(app: &mut DesignApp) {
    app.settle_dialogs();
    app.session.wait_for_exports();
    app.poll_exports(&egui::Context::default());
}

fn show_section(h: &mut Harness<'_, DesignApp>, section: &str) {
    set(h.state_mut(), "section", json!(section));
    kit::steps(h, 3);
}

/// Turns the pages row to Range, so that its field takes text.
fn choose_range(h: &mut Harness<'_, DesignApp>) {
    if kit::draft(h).s("pages") == "all" {
        kit::click(h, RADIO, "Range", 0);
    }
}

// The parameters

/// Each preset reads into the fields, the shared dialog's settings and back without losing anything: a preset picked in
/// the dialog and one exported by name ask for the same file.
#[test]
fn every_preset_survives_the_way_through_the_dialog() {
    let shown_before: Vec<_> = pdf_presets().collect();
    assert!(!shown_before.is_empty());
    for name in shown_before {
        // From a draft that differs in every group, so that nothing of it may be left.
        let mut d = every_option();
        apply_pdf_preset(&mut d, name);
        assert_eq!(d.s("preset"), name);
        assert!(!model::modified(&d), "{name}: a preset just picked isn't modified");
        let mut job = pdf_export_params(&d);
        // What belongs to the job stays as it was.
        for key in ["separateFiles", "overwrite", "fileSuffix"] {
            job.as_object_mut().unwrap().remove(key).unwrap_or_else(|| panic!("{key} is the job's"));
        }
        assert_eq!(job, pdf_preset_params(name), "{name}");
        // Through the shared dialog's settings: its rows bring another draft to the same values.
        let mut other = every_option();
        for (key, _, _) in model::HOST_KEYS {
            other.fields.insert(key.into(), d.fields[key].clone());
        }
        let before = settings(&other);
        write(&mut other, &before, &settings(&d));
        assert_eq!(settings(&other), settings(&d), "{name}");
    }
}

/// A new draft with the options `params`.
fn filled(params: &Value) -> Dialog {
    let mut d = Dialog::new(ID, json!({}));
    fill(&mut d, params.as_object().unwrap());
    d
}

/// A draft with every option away from its default that the options allow together.
fn every_option() -> Dialog {
    let params = json!({
        "standard": "none", "compatibility": "1.6",
        "compression": {
            "color": {"downsample": "average", "ppi": 200.0, "abovePpi": 250.5, "compression": "jpeg", "quality": "low"},
            "gray": {"downsample": "subsample", "ppi": 150.0, "abovePpi": 225.0, "compression": "auto", "quality": "medium"},
            "mono": {"downsample": "average", "ppi": 600.0, "abovePpi": 900.0, "compression": "ccittG4"},
            "compressText": false,
        },
        "spreads": true, "bleed": [9.0, 9.0, 4.5, 18.0], "slug": [0.0, 36.0, 0.0, 0.0], "tagged": false,
        "marks": {"crop": true, "bleed": false, "registration": true, "colorBars": true, "pageInfo": true, "type": "japanese",
            "weight": 0.5, "offset": 9.0},
        "flatten": "medium", "ignoreSpreadOverrides": true, "spotOverlapsToProcess": true,
        "view": "fitWidth", "pageLayout": "twoUp", "layers": "visible", "fullScreen": true, "thumbnails": true, "fastWebView": true,
        "createLayers": true, "bookmarks": false, "hyperlinks": false, "guides": true, "includeNonPrinting": true, "includeHiddenSpreads": true,
        "fontSubsetPercent": 35.0,
        "output": {"conversion": "preserveNumbers", "destination": designcraft_color::cms::GENERIC_CMYK, "profiles": "destination"},
        "security": {"openPassword": "open", "permissionsPassword": "owner", "printing": "low", "changes": "forms", "copy": false,
            "screenReader": false, "plaintextMetadata": false},
        "separateFiles": true, "overwrite": true, "fileSuffix": "-p",
    });
    filled(&params)
}

/// Every option the command takes is sent as the fields hold it, and the command takes what is sent.
#[test]
fn every_option_reaches_the_command_and_comes_back() {
    let d = every_option();
    let params = pdf_export_params(&d);
    let again = filled(&params);
    assert_eq!(pdf_export_params(&again), params);
    let shown = settings(&d);
    assert_eq!((shown.compatibility, shown.compression.color.compression), (Compatibility::Pdf16, ImageCodec::Jpeg));
    let sent = (params["compression"]["mono"]["compression"].as_str(), params["output"]["profiles"].as_str());
    assert_eq!(sent, (Some("ccittG4"), Some("destination")));
    assert_eq!((shown.security.open_password.as_str(), params["security"]["changes"].as_str()), ("open", Some("forms")));
    let (_dir, app, _) = app_with_folder();
    designcraft_engine::cmd::check_export_pdf(&app.session, &params).unwrap();
}

/// An option at its default isn't sent, one whose row is greyed isn't either, and a password always is, so that the
/// command refuses it rather than writing an unprotected file.
#[test]
fn only_what_was_chosen_is_sent() {
    let sent = pdf_export_params(&Dialog::new(ID, json!({})));
    for key in ["compatibility", "output", "security", "view", "createLayers", "bookmarks", "fontSubsetPercent", "separateFiles"] {
        assert!(sent.get(key).is_none(), "{key} is at its default");
    }
    let greyed = json!({"standard": "x1a", "view": "fitPage", "createLayers": true, "openPassword": "secret"});
    let sent = pdf_export_params(&Dialog::new(ID, greyed));
    assert!(sent.get("view").is_none() && sent.get("createLayers").is_none());
    assert_eq!(sent["security"]["openPassword"], "secret");
}

/// The version a standard brings is the engine's, and a standard drops what its files can't have, whether its row or
/// automation set it.
#[test]
fn a_standard_brings_the_engines_version_and_clears_the_passwords() {
    let (_dir, mut app, _) = app_with_folder();
    open_pdf_export(&mut app);
    for (key, value) in [("openPassword", json!("secret")), ("createLayers", json!(true)), ("compatibility", json!("1.6"))] {
        set(&mut app, key, value);
    }
    let mut h = kit::harness(app);
    kit::pick(&mut h, "Standard", "PDF/X-1a:2003");
    kit::steps(&mut h, 3);
    let d = kit::draft(&h);
    let engine = designcraft_engine::separations::Standard::parse("x1a").unwrap().default_version();
    assert_eq!((settings(d).compatibility, d.s("standard")), (engine, "x1a".to_owned()));
    assert!(!model::protected(d) && !d.b("createLayers") && !d.b("tagged"));
    let ask = "Ask when a file doesn't meet the standard";
    assert!(kit::disabled(&h, CHECK, "Hyperlinks", 0) && !kit::disabled(&h, CHECK, ask, 0));
    kit::pick(&mut h, "Standard", "PDF/A-2b");
    assert!(!kit::disabled(&h, CHECK, "Hyperlinks", 0) && kit::disabled(&h, CHECK, ask, 0), "PDF/A is written only when it is met");

    // Set by automation, with a version it doesn't take.
    let mut d = Dialog::new(ID, json!({"compatibility": "1.3", "permissionsPassword": "secret", "profiles": "destination"}));
    d.set_field("standard", json!("x4"));
    assert_eq!(settings(&d).compatibility, designcraft_engine::separations::Standard::parse("x4").unwrap().default_version());
    assert!(!model::protected(&d));
    assert_eq!((settings(&d).output.conversion, d.s("profiles")), (ColorConversion::None, String::new()), "the policy needs a conversion");
}

/// With no pass drawn in between, automation gets the engine's version for each standard too, and a version it picks
/// afterwards stays.
#[test]
fn automation_gets_the_engines_version_for_a_standard() {
    for id in ["x1a", "x3"] {
        let standard = designcraft_engine::separations::Standard::parse(id).unwrap();
        let mut d = Dialog::new(ID, json!({"compatibility": "1.7"}));
        d.set_field("standard", json!(id));
        assert_eq!(settings(&d).compatibility, standard.default_version(), "{id}");
        assert!(pdf_export_params(&d).get("compatibility").is_none(), "{id}: left to the command");
        d.set_field("compatibility", json!("1.3"));
        assert_eq!(pdf_export_params(&d)["compatibility"], "1.3", "{id}");
    }
}

/// A value the dialog doesn't offer, from older settings or automation, is sent as it is: the command refuses it by
/// name rather than something else being exported.
#[test]
fn a_value_the_writer_does_not_have_is_refused_not_replaced() {
    let (_dir, app, _) = app_with_folder();
    for (key, value, option) in [
        ("colorCompression", "jpeg2000", "compression.color"),
        ("compatibility", "2.0", "`compatibility`"),
        ("profiles", "destination", "`output.profiles`"),
    ] {
        let mut d = Dialog::new(ID, json!({}));
        d.fields.insert(key.into(), json!(value));
        let e = designcraft_engine::cmd::check_export_pdf(&app.session, &pdf_export_params(&d)).unwrap_err().to_string();
        assert!(e.contains(option), "{key}: {e}");
    }
}

// Passwords

/// A password typed differently the second time exports nothing, keeps what was chosen, and is said; typed the same, the
/// file is written once and is protected.
#[test]
fn a_password_is_typed_twice_before_anything_is_written() {
    let (_dir, mut app, pdf) = app_with_folder();
    open_pdf_export(&mut app);
    set(&mut app, "openPassword", json!("secret"));
    set(&mut app, "thumbnails", json!(true));
    confirm(&mut app).unwrap();
    assert_eq!(draft(&app).id, PASSWORDS_ID, "the password is asked for again");

    set(&mut app, "openPasswordAgain", json!("Secret"));
    let e = confirm(&mut app).unwrap_err();
    let d = draft(&app);
    assert_eq!((d.id.as_str(), d.s("status")), (PASSWORDS_ID, e));
    assert_eq!(d.s("openPasswordAgain"), "", "it is typed from the start");
    assert_eq!(app.file_dialogs.queued(), 0, "no file is asked for");
    assert_eq!(app.session.last_export_job(), 0);

    cancel(&mut app);
    let d = draft(&app);
    assert_eq!((d.id.as_str(), d.s("openPassword"), d.b("thumbnails")), (ID, "secret".to_owned(), true), "the options come back");

    confirm(&mut app).unwrap();
    set(&mut app, "openPasswordAgain", json!("secret"));
    confirm(&mut app).unwrap();
    finish(&mut app);
    assert_eq!(app.session.last_export_job(), 1);
    let bytes = std::fs::read(pdf).unwrap();
    assert!(String::from_utf8_lossy(&bytes).contains("/Encrypt"), "the file is protected");
}

/// A mismatch puts the focus back in the first field and says so at once.
#[test]
fn a_password_mismatch_is_announced_and_starts_again_in_the_first_field() {
    let (_dir, mut app, _) = app_with_folder();
    open_pdf_export(&mut app);
    set(&mut app, "openPassword", json!("one"));
    set(&mut app, "permissionsPassword", json!("two"));
    confirm(&mut app).unwrap();
    let mut h = kit::harness(app);
    kit::type_into(&mut h, "Document Open Password:", 0, "one");
    kit::type_into(&mut h, "Permissions Password:", 0, "other");
    let _ = craft_ui::runtime::frame::take_output(&h.ctx);
    confirm(h.state_mut()).unwrap_err();
    let mut said = Vec::new();
    for _ in 0..4 {
        kit::steps(&mut h, 1);
        said.extend(craft_ui::runtime::frame::take_output(&h.ctx).announcements);
    }
    assert_eq!(said, ["The passwords don't match."]);
    kit::type_text(&mut h, "x");
    assert_eq!(kit::draft(&h).s("openPasswordAgain"), "x", "typing goes to the first field");
}

/// A password asked for and not typed is refused: the file isn't written open instead.
#[test]
fn a_password_that_is_asked_for_has_to_be_typed() {
    let (_dir, mut app, pdf) = app_with_folder();
    open_pdf_export(&mut app);
    set(&mut app, "permissionsPasswordOn", json!(true));
    confirm(&mut app).unwrap_err();
    let d = draft(&app);
    assert_eq!((d.id.as_str(), d.s("section").as_str()), (ID, "security"));
    assert!(!d.s("status").is_empty() && !pdf.exists());
}

/// The passwords are in the open dialog and the export's own parameters only: not in what automation reads of the
/// dialog, the saved settings or the dialog a failed export brings back, which still asks for them.
#[test]
fn passwords_are_kept_nowhere() {
    const SECRET: &str = "hunter2-hunter2";
    let (dir, mut app, _) = app_with_folder();
    // In a folder that isn't there: the write fails.
    let blocked = dir.path().join("none").join("blocked.pdf");
    open_pdf_export(&mut app);
    for key in PASSWORDS.iter().take(1) {
        set(&mut app, key, json!(SECRET));
    }
    set(&mut app, "thumbnails", json!(true));
    let typed = model::typed_passwords(draft(&app)).unwrap();
    set(&mut app, CONFIRMED, typed);
    let read = designcraft_engine::without_passwords(&serde_json::to_value(draft(&app)).unwrap());
    assert!(!read.to_string().contains(SECRET), "what automation reads of the open dialog");
    set(&mut app, crate::export_jobs::EXPORT_PATH, json!(blocked.to_string_lossy()));
    let _ = confirm(&mut app);
    finish(&mut app);
    assert!(app.ui.pdf_export.thumbnails, "the settings were kept");
    assert!(!serde_json::to_string(&app.ui).unwrap().contains(SECRET), "ui.json");
    // Export Options… of the failed export.
    let job = app.session.last_export_job();
    app.run("app.exportOptions", json!({"id": job})).unwrap();
    let back = draft(&app);
    assert_eq!(back.id, ID);
    assert!(!serde_json::to_string(back).unwrap().contains(SECRET));
    assert!(back.s("status").contains("passwords were not kept"), "{}", back.s("status"));
    confirm(&mut app).unwrap_err();
    assert_eq!(draft(&app).s("section"), "security", "it doesn't go on without the password");
}

// Settings, summary and the standard

/// Save Summary writes the text of `file.pdfSummary` for what the dialog shows.
#[test]
fn the_saved_summary_is_the_commands() {
    let (dir, mut app, _) = app_with_folder();
    open_pdf_export(&mut app);
    set(&mut app, "thumbnails", json!(true));
    set(&mut app, "createLayers", json!(true));
    set(&mut app, "compatibility", json!("1.4"));
    set(&mut app, "openPassword", json!("secret"));
    let file = dir.path().join("summary.txt");
    let params = super::summary_params(&app, draft(&app));
    app.run("app.saveExportSummary", json!({"path": file.to_string_lossy()})).unwrap();
    let text = std::fs::read_to_string(file).unwrap();
    assert_eq!(json!(text), app.session.execute("file.pdfSummary", &params).unwrap()["text"]);
    assert!(!text.contains("secret"));
    assert!(text.contains("Warning: Layers need PDF 1.5"), "what the version rules out: {text}");
    assert!(super::job_params(&app, draft(&app)).get("createLayers").is_none(), "the export doesn't ask for it");
    assert_eq!(draft(&app).id, ID, "the dialog stays open");
}

/// The question about a file that misses its standard: Cancel writes nothing, Create writes the file with the problems
/// as warnings. A dialog opened meanwhile comes back.
#[test]
fn a_missed_standard_is_asked_about() {
    for create in [false, true] {
        let (_dir, mut app, pdf) = app_with_folder();
        let document = app.session.active().unwrap().uid;
        let params = json!({"standard": "x4", "onStandardFailure": "ask"});
        let request = crate::export_jobs::ExportRequest {
            command: "file.exportPdf",
            params,
            extension: "pdf",
            dialog: Some(Dialog::new(ID, json!({}))),
            files: None,
            done: Some(super::exported),
        };
        app.run("app.exportImages", json!({})).unwrap();
        let meanwhile = draft(&app).id.clone();
        let end = crate::export_jobs::ExportEnd::NeedsDecision(json!({"needsDecision": true, "standard": "x4", "standardIssues": ["No trim box."]}));
        super::exported(&mut app, crate::export_jobs::ExportDone { request, path: pdf.to_string_lossy().into_owned(), document, end });
        assert_eq!(draft(&app).id, STANDARD_ID);
        let mut h = kit::harness(app);
        assert!(kit::shows(&h, "No trim box."), "the problems are listed");
        kit::click(&mut h, BUTTON, if create { "Create Non-Compliant File" } else { "Cancel Export" }, 0);
        finish(h.state_mut());
        assert_eq!(pdf.exists(), create);
        assert_eq!(kit::draft(&h).id, meanwhile);
    }
}

/// Visible Guides and Grids asks for those the layout shows, each by its name, and the export takes them.
#[test]
fn guides_and_grids_are_those_the_layout_shows() {
    let (_dir, mut app, pdf) = app_with_folder();
    (app.ui.guides, app.ui.baseline_grid, app.ui.document_grid) = (true, false, true);
    open_pdf_export(&mut app);
    set(&mut app, "guides", json!(true));
    assert_eq!(super::job_params(&app, draft(&app))["guides"], json!({"rulers": true, "baselineGrid": false, "documentGrid": true}));
    confirm(&mut app).unwrap();
    finish(&mut app);
    assert!(pdf.exists());
}

/// The settings are remembered with the preset they started from. File › Package and older versions read the preset by
/// name, so a changed one is named to them as Custom.
#[test]
fn a_changed_preset_is_remembered_as_that_preset_modified() {
    let (_dir, mut app, _) = app_with_folder();
    open_pdf_export(&mut app);
    let d = app.ui.dialog.as_mut().unwrap();
    d.set_field("preset", json!("Commercial Printing"));
    d.fields.insert("fastWebView".into(), json!(true));
    d.fields.insert("layers".into(), json!("all"));
    d.fields.insert("pages".into(), json!("1"));
    confirm(&mut app).unwrap();
    finish(&mut app);
    let kept = &app.ui.pdf_export;
    assert_eq!((kept.preset.as_str(), kept.preset_held.as_str()), ("Custom", "Commercial Printing"));
    assert!(kept.fast_web_view && kept.layers == "all");
    open_pdf_export(&mut app);
    let d = draft(&app);
    assert_eq!((d.s("preset").as_str(), d.b("fastWebView"), d.s("pages").as_str()), ("Commercial Printing", true, "all"));
    assert!(model::modified(d));
}

// The dialog

/// The held preset applied again is a reset, and is called one, also when some of its settings can't be used.
#[test]
fn going_back_to_the_held_preset_is_said_as_a_reset() {
    let mut app = kit::app(1, false);
    save_preset(&mut app, "Shop", json!({"spreads": true}));
    save_preset(&mut app, "Lost", json!({"flatten": "No such flattener"}));
    open_pdf_export(&mut app);
    for name in ["Shop", "Lost"] {
        let d = app.ui.dialog.as_mut().unwrap();
        apply_pdf_preset(d, name);
        let said = |held: &str| super::presets::applied("en", d, name, held).unwrap_or_else(|said| said);
        assert!(said(name).starts_with(&format!("Options reset to {name}.")), "{}", said(name));
        assert!(said("Desktop Printing").starts_with(&format!("Preset {name} applied.")), "{}", said("Desktop Printing"));
    }
}

/// Picking a preset fills its settings, editing one marks the preset as modified, editing it back clears that, and
/// Export writes the file and keeps the settings.
#[test]
fn an_edit_marks_the_preset_as_modified_until_it_is_undone() {
    let (_dir, mut app, pdf) = app_with_folder();
    open_pdf_export(&mut app);
    let mut h = kit::harness(app);
    let _ = h.get_by_role_and_label(Role::Dialog, "Export PDF");
    kit::pick(&mut h, "Preset", "PDF/X-4");
    let d = kit::draft(&h);
    assert_eq!((d.s("preset"), d.s("standard"), d.b("marksCrop")), ("PDF/X-4".to_owned(), "x4".to_owned(), true));
    let modified = |h: &Harness<'_, DesignApp>| h.query_all_by_value("PDF/X-4 (modified)").next().is_some();
    assert!(!modified(&h));
    kit::click(&mut h, CHECK, "Tagged PDF", 0);
    assert!(modified(&h), "an edit of a row of the app's");
    assert_eq!(kit::draft(&h).s("preset"), "PDF/X-4", "the preset is still held");
    kit::click(&mut h, CHECK, "Tagged PDF", 0);
    assert!(!modified(&h));
    kit::click(&mut h, CHECK, "Embed page thumbnails", 0);
    assert!(modified(&h), "an edit of a row of the shared dialog's");
    kit::click(&mut h, CHECK, "Embed page thumbnails", 0);
    assert!(!modified(&h));
    kit::click(&mut h, CHECK, "Tagged PDF", 0);
    kit::click(&mut h, BUTTON, "Export", 0);
    finish(h.state_mut());
    assert!(std::fs::read(pdf).unwrap().starts_with(b"%PDF"));
    let kept = &h.state().ui.pdf_export;
    assert_eq!((kept.standard.as_str(), kept.tagged), ("x4", false));
}

/// Cancel leaves the saved settings and the choice of the file's name as they were.
#[test]
fn cancel_changes_nothing() {
    let (_dir, mut app, pdf) = app_with_folder();
    let before = (app.ui.pdf_export.clone(), app.ui.export_use_doc_name);
    open_pdf_export(&mut app);
    let mut h = kit::harness(app);
    kit::pick(&mut h, "Preset", "Screen and Email");
    kit::click(&mut h, CHECK, "Use Document Name as Output Filename", 0);
    kit::click(&mut h, BUTTON, "Cancel", 0);
    assert!(h.state().ui.dialog.is_none() && !pdf.exists());
    assert_eq!((h.state().ui.pdf_export.clone(), h.state().ui.export_use_doc_name), before);
}

/// The Compression rows edit their own class. Quality goes with a JPEG codec and the resolutions with downsampling.
#[test]
fn the_compression_rows_edit_their_class() {
    let (_dir, mut app, _) = app_with_folder();
    open_pdf_export(&mut app);
    let mut h = kit::harness_sized(app, egui::vec2(1000.0, 1600.0));
    show_section(&mut h, "compression");
    // The classes in their order: color, grayscale, monochrome.
    kit::pick(&mut h, "Compression, Grayscale Images", "ZIP");
    assert_eq!((kit::draft(&h).s("colorCompression"), kit::draft(&h).s("grayCompression")), ("auto".to_owned(), "zip".to_owned()));
    assert!(!kit::disabled(&h, COMBO, "Quality, Color Images", 0) && kit::disabled(&h, COMBO, "Quality, Grayscale Images", 0));
    // Each class's fields are told apart by name, and keep what is typed.
    for (class, caption) in model::PDF_IMAGE_CLASSES {
        kit::type_and_commit(&mut h, &format!("Resolution (ppi), {caption}"), 0, "200");
        assert_eq!(kit::draft(&h).s(&format!("{class}Ppi")), "200");
    }
    kit::type_and_commit(&mut h, "Resolution (ppi), Color Images", 0, "fine");
    assert_eq!(kit::draft(&h).s("colorPpi"), "fine", "not replaced by a number");
    confirm(h.state_mut()).unwrap_err();
    assert_eq!(kit::draft(&h).id, ID, "the dialog stays open");
    kit::pick(&mut h, "Downsampling, Color Images", "No downsampling");
    assert!(
        kit::disabled(&h, kit::FIELD, "Resolution (ppi), Color Images", 0) && !kit::disabled(&h, kit::FIELD, "Resolution (ppi), Grayscale Images", 0)
    );
}

/// The note about a destination that isn't loaded stays while the working CMYK stands in for it, whatever else is
/// refused or edited, and goes without a conversion.
#[test]
fn the_destination_note_outlasts_other_edits() {
    let (_dir, mut app, _) = app_with_folder();
    app.ui.pdf_export.destination = "Gone CMYK".into();
    app.ui.pdf_export.color_conversion = "destination".into();
    open_pdf_export(&mut app);
    let note = draft(&app).s("destinationNote");
    assert!(note.contains("Gone CMYK"), "{note}");
    set(&mut app, "section", json!("output"));
    let mut h = kit::harness(app);
    assert!(kit::shows(&h, &note));
    show_section(&mut h, "general");
    kit::click(&mut h, CHECK, "Bookmarks", 0);
    show_section(&mut h, "output");
    assert!(kit::shows(&h, &note), "another edit leaves it");
    kit::pick(&mut h, "Color conversion", "No conversion");
    kit::steps(&mut h, 3);
    assert!(!kit::shows(&h, &note));
}

/// Where the standard decides which profiles a file holds, their row is greyed and shows that, and what was chosen comes
/// back with the standard that takes it.
#[test]
fn a_standard_that_decides_the_profiles_greys_their_row() {
    const POLICY: &str = "Profile Inclusion Policy";
    let (_dir, mut app, _) = app_with_folder();
    open_pdf_export(&mut app);
    set(&mut app, "section", json!("output"));
    set(&mut app, "profiles", json!("all"));
    let mut h = kit::harness(app);
    for (standard, greyed, shown) in [
        ("x1a", true, "Don't Include Profiles"),
        ("x3", true, "Don't Include Profiles"),
        ("a2b", true, "Default"),
        ("x4", false, "Include All Profiles"),
        ("none", false, "Include All Profiles"),
    ] {
        set(h.state_mut(), "standard", json!(standard));
        kit::steps(&mut h, 3);
        assert_eq!(kit::disabled(&h, COMBO, POLICY, 0), greyed, "{standard}");
        assert!(kit::picker_shows(&h, POLICY, shown), "{standard}");
        assert_eq!(pdf_export_params(kit::draft(&h))["output"]["profiles"].is_null(), greyed, "{standard}");
    }
}

/// Lowering the version below what encrypts a file takes a typed password away, and says so.
#[test]
fn a_version_without_encryption_removes_the_password_aloud() {
    let (_dir, mut app, _) = app_with_folder();
    open_pdf_export(&mut app);
    set(&mut app, "openPassword", json!("secret"));
    let mut h = kit::harness(app);
    let _ = craft_ui::runtime::frame::take_output(&h.ctx);
    kit::click(&mut h, COMBO, "Compatibility", 0);
    kit::steps(&mut h, 3);
    let at = h.query_all_by_label("PDF 1.5").last().expect("the version is listed").rect().center();
    let mut said = Vec::new();
    kit::event(&mut h, egui::Event::PointerMoved(at));
    for pressed in [true, false] {
        kit::event(&mut h, egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE });
        said.extend(craft_ui::runtime::frame::take_output(&h.ctx).announcements);
    }
    for _ in 0..4 {
        kit::steps(&mut h, 1);
        said.extend(craft_ui::runtime::frame::take_output(&h.ctx).announcements);
    }
    assert_eq!(kit::draft(&h).s("compatibility"), "1.5");
    assert!(!model::protected(kit::draft(&h)));
    assert!(said.iter().any(|text| text.contains("Passwords were removed")), "{said:?}");
}

/// Ignore Spread Overrides is offered where a spread has a flattening of its own, and is sent and remembered as ticked.
/// Elsewhere it is greyed, and what was remembered stays.
#[test]
fn spread_overrides_are_ignored_only_where_there_are_any() {
    const IGNORE: &str = "Ignore Spread Overrides";
    let (_dir, mut app, _) = app_with_folder();
    app.ui.pdf_export.ignore_spread_overrides = true;
    open_pdf_export(&mut app);
    set(&mut app, "section", json!("advanced"));
    let mut h = kit::harness(app);
    assert!(kit::disabled(&h, CHECK, IGNORE, 0));
    kit::click(&mut h, BUTTON, "Export", 0);
    finish(h.state_mut());
    let mut app = h.into_state();
    assert!(app.ui.pdf_export.ignore_spread_overrides, "the stored value is kept");

    app.ui.pdf_export.ignore_spread_overrides = false;
    app.run("layout.spreadFlattening", json!({"spreads": [0], "mode": "none"})).unwrap();
    open_pdf_export(&mut app);
    set(&mut app, "section", json!("advanced"));
    let mut h = kit::harness(app);
    kit::click(&mut h, CHECK, IGNORE, 0);
    assert!(model::modified(kit::draft(&h)), "it is a setting of the preset");
    assert_eq!(pdf_export_params(kit::draft(&h))["ignoreSpreadOverrides"], true);
    kit::click(&mut h, BUTTON, "Export", 0);
    finish(h.state_mut());
    assert!(h.state().ui.pdf_export.ignore_spread_overrides);
}

/// Include Hidden Spreads is offered only for a document that has some, and for a book, whose documents aren't looked
/// into.
#[test]
fn hidden_spreads_are_included_only_where_there_are_any() {
    const INCLUDE: &str = "Include Hidden Spreads";
    let (_dir, mut app, _) = app_with_folder();
    app.run("file.new", json!({"pages": 3, "facingPages": false})).unwrap();
    open_pdf_export(&mut app);
    let h = kit::harness(app);
    assert!(kit::disabled(&h, CHECK, INCLUDE, 0));

    let mut app = h.into_state();
    let st = app.session.active_mut().unwrap();
    let doc = std::sync::Arc::make_mut(&mut st.doc);
    std::sync::Arc::make_mut(&mut doc.spreads[1]).hidden = true;
    open_pdf_export(&mut app);
    let mut h = kit::harness(app);
    kit::click(&mut h, CHECK, INCLUDE, 0);
    assert_eq!(pdf_export_params(kit::draft(&h))["includeHiddenSpreads"], true);

    let (_dir, mut app, _) = app_with_book(1);
    crate::dialogs::open_book_pdf_export(&mut app);
    assert!(!kit::disabled(&kit::harness(app), CHECK, INCLUDE, 0));
}

/// The spot overlap check box is a setting of the preset, and is sent and remembered as ticked.
#[test]
fn spot_overlaps_to_process_reaches_the_export() {
    let (_dir, mut app, _) = app_with_folder();
    open_pdf_export(&mut app);
    set(&mut app, "section", json!("advanced"));
    let mut h = kit::harness(app);
    assert_eq!(pdf_export_params(kit::draft(&h)).get("spotOverlapsToProcess"), None);
    kit::click(&mut h, CHECK, "Convert spot color overlaps to process", 0);
    assert!(model::modified(kit::draft(&h)));
    assert_eq!(pdf_export_params(kit::draft(&h))["spotOverlapsToProcess"], true);
    kit::click(&mut h, BUTTON, "Export", 0);
    finish(h.state_mut());
    assert!(h.state().ui.pdf_export.spot_overlaps_to_process);
}

/// Flattener settings made for this export leave the PDF preset held, as modified, and the remembered flattener as it was.
#[test]
fn flattener_settings_of_one_export_modify_the_preset_it_holds() {
    let (_dir, mut app, _) = app_with_folder();
    app.ui.pdf_export.flatten = "low".into();
    app.ui.pdf_export.flatten_chosen = true;
    open_pdf_export(&mut app);
    let held = draft(&app).s("preset");
    app.run("app.flattenerPresetOptions", json!({"custom": {"gradientPpi": 100}})).unwrap();
    confirm(&mut app).unwrap();
    assert_eq!(draft(&app).s("preset"), held);
    assert!(model::modified(draft(&app)));
    assert_eq!(pdf_export_params(draft(&app))["flatten"]["gradientPpi"], 100);
    confirm(&mut app).unwrap();
    finish(&mut app);
    assert_eq!((app.ui.pdf_export.flatten.as_str(), app.ui.pdf_export.flatten_chosen), ("low", true));
}

/// The Ink Manager opens over the dialog and gives it back.
#[test]
fn the_ink_manager_gives_the_dialog_back() {
    let (_dir, mut app, _) = app_with_folder();
    for close in [cancel as fn(&mut DesignApp), |app| drop(confirm(app))] {
        open_pdf_export(&mut app);
        set(&mut app, "thumbnails", json!(true));
        app.run("app.inkManager", json!({})).unwrap();
        assert_ne!(draft(&app).id, ID);
        close(&mut app);
        assert_eq!((draft(&app).id.as_str(), draft(&app).b("thumbnails")), (ID, true));
        cancel(&mut app);
    }
}

/// Confirms the dialog, which refuses, and gives what is announced and the names that then have the focus.
fn refused(h: &mut Harness<'_, DesignApp>) -> (String, Vec<String>, Vec<String>) {
    let _ = craft_ui::runtime::frame::take_output(&h.ctx);
    let why = confirm(h.state_mut()).unwrap_err();
    let mut said = Vec::new();
    for _ in 0..4 {
        kit::steps(h, 1);
        said.extend(craft_ui::runtime::frame::take_output(&h.ctx).announcements);
    }
    let focused = h.query_all_by(|node| node.is_focused()).filter_map(|node| node.accesskit_node().label()).collect();
    (why, said, focused)
}

/// A refusal puts the focus in the field to correct, in the section where it is, and is announced. The dialog shows
/// another section before; the rows above the sections leave it.
#[test]
fn a_refusal_puts_the_focus_in_the_field_it_is_about() {
    let cases = [
        (json!({"colorPpi": "1"}), "compression", "Resolution (ppi), Color Images"),
        (json!({"grayAbove": "9999"}), "compression", "For images above (ppi), Grayscale Images"),
        (json!({"monoPpi": "fine"}), "compression", "Resolution (ppi), Monochrome Images"),
        (json!({"pages": "nowhere"}), "general", "Page Range:"),
        (json!({"separateFiles": true, "fileSuffix": "a/b"}), "general", "Custom Suffix:"),
        (json!({"profiles": "destination"}), "output", "Profile Inclusion Policy"),
        (json!({"compatibility": "2.0"}), "security", "Compatibility"),
        // Where two fields are wrong, the focus goes to the one the reason is about.
        (json!({"grayPpi": "1", "pages": "nowhere"}), "compression", "Resolution (ppi), Grayscale Images"),
    ];
    for (fields, section, name) in cases {
        let (_dir, mut app, _) = app_with_folder();
        open_pdf_export(&mut app);
        let mut h = kit::harness(app);
        show_section(&mut h, "security");
        for (key, value) in fields.as_object().unwrap() {
            set(h.state_mut(), key, value.clone());
        }
        let (why, said, focused) = refused(&mut h);
        assert_eq!(kit::draft(&h).s("section"), section, "{fields}");
        assert!(focused.iter().any(|label| label.starts_with(name)), "{fields}: {focused:?} has the focus");
        assert!(said.contains(&why), "{fields}: {said:?} was announced");
    }
}

/// The focus is moved once: the field left again, it isn't taken back.
#[test]
fn a_refusal_moves_the_focus_once() {
    let (_dir, mut app, _) = app_with_folder();
    open_pdf_export(&mut app);
    let mut h = kit::harness(app);
    set(h.state_mut(), "colorPpi", json!("1"));
    refused(&mut h);
    kit::key(&mut h, egui::Key::Tab, egui::Modifiers::NONE);
    kit::steps(&mut h, 3);
    let held = h.query_all_by(|node| node.is_focused()).filter_map(|node| node.accesskit_node().label()).collect::<Vec<_>>();
    assert!(!held.is_empty() && !held.iter().any(|label| label.starts_with("Resolution (ppi), Color")), "{held:?}");
}

/// With every spread hidden no other range helps, so the focus goes to the check box that does. A book range the engine
/// rejects is corrected in the range too.
#[test]
fn a_refused_range_leads_to_what_lifts_it() {
    let (_dir, mut app, _) = app_with_folder();
    let doc = std::sync::Arc::make_mut(&mut app.session.active_mut().unwrap().doc);
    std::sync::Arc::make_mut(&mut doc.spreads[0]).hidden = true;
    open_pdf_export(&mut app);
    let (.., focused) = refused(&mut kit::harness(app));
    assert_eq!(focused, ["Include Hidden Spreads"]);

    let (_dir, mut app, _) = app_with_book(2);
    crate::dialogs::open_book_pdf_export(&mut app);
    let mut h = kit::harness(app);
    show_section(&mut h, "compression");
    set(h.state_mut(), "pages", json!("7-9"));
    let (.., focused) = refused(&mut h);
    assert_eq!(kit::draft(&h).s("section"), "general");
    assert!(focused.iter().any(|label| label.starts_with("Page Range:")), "{focused:?}");
}

// The Book panel's export

fn app_with_book(documents: usize) -> (tempfile::TempDir, DesignApp, std::path::PathBuf) {
    app_with_chapters(&vec![1; documents])
}

/// A book of documents of `pages` pages each, as `app_with_book`.
fn app_with_chapters(pages: &[usize]) -> (tempfile::TempDir, DesignApp, std::path::PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let mut app = kit::app(1, false);
    let run = |app: &mut DesignApp, id: &str, p: Value| app.session.execute(id, &p).unwrap();
    run(&mut app, "book.new", json!({"path": dir.path().join("b.dcbook").to_string_lossy()}));
    for (i, n) in pages.iter().enumerate() {
        let path = dir.path().join(format!("{i}.designcraft")).to_string_lossy().into_owned();
        run(&mut app, "file.new", json!({"pages": n}));
        run(&mut app, "file.saveAs", json!({"path": path}));
        run(&mut app, "file.close", json!({}));
        run(&mut app, "book.add", json!({"path": path}));
    }
    let pdf = dir.path().join("Book.pdf");
    app.answer_dialogs(crate::app::file_dialogs::testing::answer_with(Some(pdf.to_string_lossy().into_owned())));
    (dir, app, pdf)
}

/// The options a merge of documents can't keep are off and say why, and the book export leaves the document
/// export's preset and standard as they were.
#[test]
fn book_export_of_several_documents_disables_what_a_merge_cannot_keep() {
    let (_dir, mut app, pdf) = app_with_book(2);
    app.ui.pdf_export.preset = "PDF/X-4".to_owned();
    app.ui.pdf_export.standard = "x4".to_owned();
    crate::dialogs::open_book_pdf_export(&mut app);
    let mut h = kit::harness(app);
    let _ = h.get_by_label(MERGE_NOTE);
    assert!(!kit::disabled(&h, COMBO, "Preset", 0), "the presets that set no standard are still offered");
    assert!(kit::disabled(&h, COMBO, "Standard", 0));
    assert!(kit::disabled(&h, CHECK, "Tagged PDF", 0));
    show_section(&mut h, "advanced");
    assert!(!kit::disabled(&h, COMBO, "Transparency Flattener", 0), "the flattener preset still works");
    kit::click(&mut h, BUTTON, "Export", 0);
    h.state_mut().settle_dialogs();
    assert!(std::fs::read(pdf).unwrap().starts_with(b"%PDF"));
    let kept = &h.state().ui.pdf_export;
    assert_eq!((kept.preset.as_str(), kept.standard.as_str()), ("PDF/X-4", "x4"));
}

/// A preset that sets no standard is exported with a merge of documents: the whole book of several documents takes
/// it, with the marks and compression it sets, and one that sets a standard is put off to Custom.
#[test]
fn book_export_of_several_documents_takes_a_preset_without_a_standard() {
    let (_dir, mut app, pdf) = app_with_book(2);
    crate::dialogs::open_book_pdf_export(&mut app);
    let mut h = kit::harness(app);
    let _ = h.get_by_label(MERGE_NOTE);
    kit::pick(&mut h, "Preset", "Commercial Printing");
    let d = kit::draft(&h);
    assert_eq!((d.s("preset"), d.s("standard"), d.b("marksCrop")), ("Commercial Printing".to_owned(), "none".to_owned(), true));
    let mut standard_preset = d.clone();
    standard_preset.fields.insert("preset".into(), json!("PDF/X-4"));
    assert!(super::keep_merge_options_off(&mut standard_preset));
    assert_eq!(standard_preset.s("preset"), "Custom");
    // Hidden layers asked for as PDF layers don't become visible ones; asked for as they are, they stay.
    for (layers, exported) in [(true, "visibleAndPrintable"), (false, "all")] {
        let mut d = d.clone();
        d.fields.insert("createLayers".into(), json!(layers));
        d.fields.insert("layers".into(), json!("all"));
        super::keep_merge_options_off(&mut d);
        assert_eq!((d.b("createLayers"), d.s("layers")), (false, exported.to_owned()));
    }
    kit::click(&mut h, BUTTON, "Export", 0);
    h.state_mut().settle_dialogs();
    assert!(pdf.exists(), "the merge was exported");
    let sent = sent(&h);
    assert_eq!((sent["standard"].as_str(), sent["marks"]["crop"].as_bool()), (Some("none"), Some(true)));
}

/// Types `pages` into the dialog's page range, leaves the field, and collects what the live region announced
/// meanwhile (taken after every step, as `click_announcements` does).
fn range_announcements(h: &mut Harness<'_, DesignApp>, pages: &str) -> Vec<String> {
    choose_range(h);
    let _ = craft_ui::runtime::frame::take_output(&h.ctx);
    let mut out = Vec::new();
    let mut collect = |h: &Harness<'_, DesignApp>| out.extend(craft_ui::runtime::frame::take_output(&h.ctx).announcements);
    let at = h.get_by_role_and_label(Role::TextInput, "Page Range:").rect().center();
    for pressed in [true, false] {
        kit::event(h, egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE });
        collect(h);
    }
    kit::key(h, egui::Key::A, egui::Modifiers::COMMAND);
    collect(h);
    kit::event(h, egui::Event::Text(pages.to_owned()));
    collect(h);
    kit::key(h, egui::Key::Tab, egui::Modifiers::NONE);
    collect(h);
    for _ in 0..3 {
        kit::steps(h, 1);
        collect(h);
    }
    out
}

/// A change of the range that switches the options a merge can't keep off or on is announced, once, away from where
/// the focus is; a change that leaves the answer as it was is not.
#[test]
fn book_export_announces_when_the_range_changes_what_can_be_kept() {
    let (_dir, mut app, _pdf) = app_with_chapters(&[2, 2]);
    crate::dialogs::open_book_pdf_export(&mut app);
    let mut h = kit::harness(app);
    let merged = vec![MERGE_NOTE.to_owned()];
    let lifted = vec![MERGE_LIFTED.to_owned()];
    // The dialog opens on the whole book, already merging: nothing to announce yet.
    assert!(range_announcements(&mut h, "all").is_empty(), "no change, no announcement");
    assert_eq!(range_announcements(&mut h, "3-4"), lifted, "one document's pages: the options are back");
    assert!(range_announcements(&mut h, "1-2").is_empty(), "still one document");
    assert_eq!(range_announcements(&mut h, "2-3"), merged, "across documents: the options go off");
    assert!(range_announcements(&mut h, "1-4").is_empty(), "still across documents");
    assert_eq!(range_announcements(&mut h, ""), Vec::<String>::new(), "the whole book is still a merge");
    assert_eq!(range_announcements(&mut h, "1-2"), lifted);
}

/// Types `pages` into the dialog's page range and leaves the field.
fn range(h: &mut Harness<'_, DesignApp>, pages: &str) {
    choose_range(h);
    kit::type_and_commit(h, "Page Range:", 0, pages);
}

/// What the engine took for the last book export, as the dialog sent it.
fn sent(h: &Harness<'_, DesignApp>) -> Value {
    h.state().session.journal.iter().rev().find(|c| c.0 == "book.exportPdf").expect("the export ran").1.clone()
}

/// The reviewed case: a two-document book exported over pages of only one document is that document's own export,
/// so the standard and tagging the engine takes for it are choosable, and are sent. Before, the dialog counted the
/// book's documents, not the pages asked for, and had both off before a range could be typed.
#[test]
fn book_export_of_a_range_inside_one_document_takes_a_standard_and_tagging() {
    let (_dir, mut app, pdf) = app_with_chapters(&[2, 2]);
    crate::dialogs::open_book_pdf_export(&mut app);
    let mut h = kit::harness_sized(app, egui::vec2(1000.0, 2400.0));
    // The whole book merges: off, with the reason.
    let _ = h.get_by_label(MERGE_NOTE);
    assert!(kit::disabled(&h, COMBO, "Standard", 0) && kit::disabled(&h, CHECK, "Tagged PDF", 0));
    range(&mut h, "3-4");
    assert!(h.query_by_label(MERGE_NOTE).is_none(), "the range is one document's");
    assert!(!kit::disabled(&h, COMBO, "Preset", 0) && !kit::disabled(&h, COMBO, "Standard", 0) && !kit::disabled(&h, CHECK, "Tagged PDF", 0));
    kit::pick(&mut h, "Standard", "PDF/X-4");
    kit::click(&mut h, CHECK, "Tagged PDF", 0);
    kit::click(&mut h, BUTTON, "Export", 0);
    h.state_mut().settle_dialogs();
    let sent = sent(&h);
    assert_eq!((sent["standard"].as_str(), sent["tagged"].as_bool(), sent["pages"].as_str()), (Some("x4"), Some(true), Some("3-4")));
    assert!(String::from_utf8_lossy(&std::fs::read(pdf).unwrap()).contains("/OutputIntents"));
}

/// The choice follows the range as it is edited, in both directions: a range across documents puts the options off
/// and says so, and one inside a document gives them back.
#[test]
fn book_export_follows_the_page_range_as_it_is_edited() {
    let (_dir, mut app, _pdf) = app_with_chapters(&[2, 2]);
    crate::dialogs::open_book_pdf_export(&mut app);
    let mut h = kit::harness_sized(app, egui::vec2(1000.0, 2400.0));
    range(&mut h, "1-2");
    kit::pick(&mut h, "Standard", "PDF/A-2b");
    kit::click(&mut h, CHECK, "Tagged PDF", 0);
    assert_eq!((kit::draft(&h).s("standard"), kit::draft(&h).b("tagged")), ("a2b".to_owned(), true));
    range(&mut h, "2-3");
    let _ = h.get_by_label(MERGE_NOTE);
    let d = kit::draft(&h);
    assert_eq!((d.s("standard"), d.b("tagged")), ("none".to_owned(), false), "a merge keeps neither");
    assert!(d.s("preset") == "Desktop Printing" && model::modified(d), "the preset sets no standard: it is held, as modified");
    assert!(!kit::disabled(&h, COMBO, "Preset", 0), "a merge still takes the presets that set no standard");
    assert!(kit::disabled(&h, COMBO, "Standard", 0) && kit::disabled(&h, CHECK, "Tagged PDF", 0));
    for merging in ["1-4", "all", "", "1,3"] {
        range(&mut h, merging);
        assert!(kit::disabled(&h, COMBO, "Standard", 0), "{merging:?} spans both documents");
    }
    range(&mut h, "3-4");
    assert!(h.query_by_label(MERGE_NOTE).is_none());
    assert!(!kit::disabled(&h, COMBO, "Standard", 0) && !kit::disabled(&h, CHECK, "Tagged PDF", 0));
}

/// A range across documents is refused before the Save dialog, with the engine's reason in the dialog, not after
/// the path is chosen; so is the whole book. Nothing is asked of the engine and no file dialog is queued.
#[test]
fn book_export_across_documents_with_a_standard_is_refused_before_the_save_dialog() {
    for pages in ["2-3", "all", "1-4"] {
        let (_dir, mut app, pdf) = app_with_chapters(&[2, 2]);
        crate::dialogs::open_book_pdf_export(&mut app);
        // As a draft the form never offers: the chosen options kept while the range merges.
        let d = app.ui.dialog.as_mut().unwrap();
        for (k, v) in [("pages", json!(pages)), ("standard", json!("x4")), ("tagged", json!(true))] {
            d.fields.insert(k.into(), v);
        }
        let start = app.session.journal.len();
        let e = crate::dialogs::confirm(&mut app).unwrap_err();
        assert_eq!(e, MERGE_NOTE, "{pages}: the dialog's own words");
        assert_eq!(app.file_dialogs.queued(), 0, "{pages}: no Save dialog");
        assert_eq!(app.session.journal.len(), start, "{pages}: the engine was not asked");
        assert!(!pdf.exists());
        let d = app.ui.dialog.as_ref().expect("the dialog stays open");
        assert_eq!(d.s("status"), e);
        // And it is shown, so the user sees why.
        let h = kit::harness(app);
        let _ = h.get_by_label(MERGE_NOTE);
    }
}

/// The document `i` of the book as another process saves it with `pages` pages, after the dialog was opened.
fn resave_chapter(app: &mut DesignApp, dir: &std::path::Path, i: usize, pages: usize) {
    let path = dir.join(format!("{i}.designcraft")).to_string_lossy().into_owned();
    let run = |app: &mut DesignApp, id: &str, p: Value| app.session.execute(id, &p).unwrap();
    run(app, "file.new", json!({"pages": pages}));
    run(app, "file.saveAs", json!({"path": path}));
    run(app, "file.close", json!({}));
}

/// The pages are counted as the files are when OK is pressed, not as they were when the dialog opened: a range that
/// was inside one document and now crosses two is refused before the Save dialog, and the form shows why.
#[test]
fn book_export_counts_the_documents_as_they_are_when_ok_is_pressed() {
    let (dir, mut app, pdf) = app_with_chapters(&[3, 2]);
    crate::dialogs::open_book_pdf_export(&mut app);
    let d = app.ui.dialog.as_mut().unwrap();
    for (k, v) in [("pages", json!("2-3")), ("standard", json!("x4")), ("tagged", json!(true))] {
        d.fields.insert(k.into(), v);
    }
    // The first document is saved with two pages: pages 2-3 of the book are now one in each.
    resave_chapter(&mut app, dir.path(), 0, 2);
    let start = app.session.journal.len();
    let e = crate::dialogs::confirm(&mut app).unwrap_err();
    assert_eq!(e, MERGE_NOTE);
    assert_eq!(app.file_dialogs.queued(), 0, "no Save dialog");
    assert_eq!(app.session.journal.len(), start, "the engine was not asked to export");
    assert!(!pdf.exists());
    let d = app.ui.dialog.as_ref().expect("the dialog stays open");
    assert_eq!((d.s("standard"), d.b("tagged")), ("none".to_owned(), false), "what a merge can't keep is off, as for an edited range");
    let h = kit::harness(app);
    let _ = h.get_by_label(MERGE_NOTE);
    assert!(kit::disabled(&h, COMBO, "Standard", 0) && kit::disabled(&h, CHECK, "Tagged PDF", 0));
}

/// A book that can't be listed when OK is pressed leaves the counts the dialog has: a merge it knew is still refused
/// before the Save dialog, as it was.
#[test]
fn book_export_keeps_its_counts_when_the_book_cannot_be_listed() {
    let (_dir, mut app, _pdf) = app_with_chapters(&[2, 2]);
    crate::dialogs::open_book_pdf_export(&mut app);
    let d = app.ui.dialog.as_mut().unwrap();
    for (k, v) in [("pages", json!("2-3")), ("standard", json!("x4"))] {
        d.fields.insert(k.into(), v);
    }
    app.session.book = None;
    assert_eq!(crate::dialogs::confirm(&mut app).unwrap_err(), MERGE_NOTE);
    assert_eq!(app.file_dialogs.queued(), 0, "no Save dialog");
}

/// A range the engine rejects is not one document's pages: nothing is announced or offered for it, and OK says why in the
/// dialog before any Save dialog, in the engine's words.
#[test]
fn book_export_with_a_range_the_engine_rejects_offers_nothing_and_is_refused_at_ok() {
    for pages in ["1-9", "4,1", "abc"] {
        let (_dir, mut app, pdf) = app_with_chapters(&[2, 2]);
        crate::dialogs::open_book_pdf_export(&mut app);
        let mut h = kit::harness(app);
        // From the whole book (merging) to a range the engine rejects: the options stay off, nothing is announced.
        assert!(range_announcements(&mut h, pages).is_empty(), "{pages}: nothing to announce");
        assert!(h.query_by_label(MERGE_NOTE).is_none(), "{pages}: not a merge");
        assert!(h.query_by_label(MERGE_LIFTED).is_none(), "{pages}: not one document");
        assert!(kit::disabled(&h, COMBO, "Standard", 0) && kit::disabled(&h, CHECK, "Tagged PDF", 0), "{pages}");
        // And back to one document's pages, which is announced as it was before the detour.
        assert_eq!(range_announcements(&mut h, "3-4"), vec![MERGE_LIFTED.to_owned()], "{pages}");
        range(&mut h, pages);
        assert!(kit::disabled(&h, COMBO, "Standard", 0), "{pages}: a rejected range does not give the options back");
        let mut app = h.into_state();
        let start = app.session.journal.len();
        let e = crate::dialogs::confirm(&mut app).unwrap_err();
        assert!(e.contains("book.exportPdf"), "{pages}: {e}");
        assert_eq!(app.file_dialogs.queued(), 0, "{pages}: no Save dialog");
        assert_eq!(app.session.journal.len(), start, "{pages}: the engine was not asked");
        assert!(!pdf.exists());
        let d = app.ui.dialog.as_ref().expect("the dialog stays open");
        assert_eq!(d.s("status"), e);
        let h = kit::harness(app);
        let _ = h.get_by_label(&e);
    }
}

/// Tagging alone is refused the same way.
#[test]
fn book_export_across_documents_with_tagging_is_refused_before_the_save_dialog() {
    let (_dir, mut app, _pdf) = app_with_chapters(&[2, 2]);
    crate::dialogs::open_book_pdf_export(&mut app);
    app.ui.dialog.as_mut().unwrap().fields.insert("tagged".into(), json!(true));
    let e = crate::dialogs::confirm(&mut app).unwrap_err();
    assert_eq!(e, MERGE_NOTE);
    assert_eq!(app.file_dialogs.queued(), 0);
}

/// File > Export PDF is its own: with a book open, its dialog keeps what it remembered, offers every option and has no
/// book note.
#[test]
fn document_export_defaults_do_not_follow_the_open_book() {
    let (_dir, mut app, _pdf) = app_with_chapters(&[2, 2]);
    app.ui.pdf_export.preset = "PDF/X-4".to_owned();
    app.ui.pdf_export.standard = "x4".to_owned();
    app.ui.pdf_export.tagged = true;
    crate::dialogs::open_pdf_export(&mut app);
    let d = app.ui.dialog.as_ref().unwrap();
    assert_eq!(
        (d.s("preset"), d.s("standard"), d.b("tagged"), d.s("pages"), d.b("book")),
        ("PDF/X-4".to_owned(), "x4".to_owned(), true, "all".to_owned(), false)
    );
    let mut h = kit::harness(app);
    assert!(h.query_by_label(MERGE_NOTE).is_none());
    assert!(!kit::disabled(&h, COMBO, "Preset", 0) && !kit::disabled(&h, COMBO, "Standard", 0) && !kit::disabled(&h, CHECK, "Tagged PDF", 0));
    range(&mut h, "1-4");
    assert!(!kit::disabled(&h, COMBO, "Standard", 0), "a document's own page range is not a book's");
    assert_eq!(kit::draft(&h).s("standard"), "x4");
}

/// The engine takes a preset and a standard for a book of one document, so the dialog does too, without keeping
/// them for the document export.
#[test]
fn book_export_of_one_document_takes_a_preset_without_keeping_it() {
    let (_dir, mut app, pdf) = app_with_book(1);
    let before = (app.ui.pdf_export.preset.clone(), app.ui.pdf_export.standard.clone());
    crate::dialogs::open_book_pdf_export(&mut app);
    let mut h = kit::harness(app);
    assert!(h.query_by_label(MERGE_NOTE).is_none());
    assert!(!kit::disabled(&h, CHECK, "Tagged PDF", 0));
    kit::pick(&mut h, "Preset", "PDF/X-4");
    assert_eq!(kit::draft(&h).s("standard"), "x4");
    kit::click(&mut h, BUTTON, "Export", 0);
    h.state_mut().settle_dialogs();
    assert!(String::from_utf8_lossy(&std::fs::read(pdf).unwrap()).contains("/OutputIntents"));
    let kept = &h.state().ui.pdf_export;
    assert_eq!((kept.preset.clone(), kept.standard.clone()), before);
}

/// The standard File > Export PDF remembers is not carried into a book export, whether or not its range merges: a book
/// of one document starts with none, and sends none.
#[test]
fn book_export_of_one_document_starts_without_the_remembered_standard() {
    let (_dir, mut app, pdf) = app_with_book(1);
    app.ui.pdf_export.preset = "PDF/X-4".to_owned();
    app.ui.pdf_export.standard = "x4".to_owned();
    app.ui.pdf_export.tagged = true;
    crate::dialogs::open_book_pdf_export(&mut app);
    let d = app.ui.dialog.as_ref().unwrap();
    assert_eq!((d.s("preset"), d.s("standard"), d.b("tagged")), ("Custom".to_owned(), "none".to_owned(), false));
    let mut h = kit::harness(app);
    assert!(!kit::disabled(&h, COMBO, "Standard", 0), "it can still be chosen");
    kit::click(&mut h, BUTTON, "Export", 0);
    h.state_mut().settle_dialogs();
    assert!(pdf.exists());
    let sent = sent(&h);
    assert_eq!((sent["standard"].as_str(), sent["tagged"].as_bool()), (Some("none"), Some(false)));
    let kept = &h.state().ui.pdf_export;
    assert_eq!((kept.preset.as_str(), kept.standard.as_str()), ("PDF/X-4", "x4"), "the document export keeps its own");
}

/// A book export keeps its own settings: what the document export remembers, preset and the settings the preset
/// sets together, is untouched however the book dialog was changed.
#[test]
fn book_export_leaves_every_remembered_document_setting_alone() {
    let (_dir, mut app, pdf) = app_with_book(1);
    let kept = &mut app.ui.pdf_export;
    (kept.preset, kept.marks_crop, kept.marks_bleed, kept.compress_images) = ("Commercial Printing".to_owned(), true, true, true);
    let before = app.ui.pdf_export.clone();
    crate::dialogs::open_book_pdf_export(&mut app);
    let mut h = kit::harness(app);
    kit::pick(&mut h, "Preset", "Screen and Email");
    assert!(!kit::draft(&h).b("marksCrop"), "the book dialog took the preset's settings");
    kit::click(&mut h, BUTTON, "Export", 0);
    h.state_mut().settle_dialogs();
    assert!(std::fs::read(pdf).unwrap().starts_with(b"%PDF"));
    assert_eq!(h.state().ui.pdf_export, before);
}

/// The Layout picker lists the active document's layouts, which a book's page range does not count by: the book
/// dialog has none, and the page range stays.
#[test]
fn book_export_offers_no_layouts_of_the_open_document() {
    let (_dir, mut app, _pdf) = app_with_book(1);
    app.run("layout.alternate.duplicate", json!({"layout": 0})).unwrap();
    assert_eq!(app.session.active().unwrap().doc.layouts().len(), 2);
    use egui_kittest::kittest::NodeT;
    let layout_picker =
        |h: &Harness<'_, DesignApp>| h.query_all_by_label_contains("Layout\u{2026}").any(|n| n.accesskit_node().role() == Role::ComboBox);
    crate::dialogs::open_pdf_export(&mut app);
    let h = kit::harness(app);
    assert!(layout_picker(&h), "the document export offers its layouts");
    let mut app = h.into_state();
    crate::dialogs::open_book_pdf_export(&mut app);
    let h = kit::harness(app);
    assert!(!layout_picker(&h), "the book export offered a layout of the open document");
    assert!(h.query_all_by_label_contains("Page Range").next().is_some(), "the page range stays");
}

// Saved presets

fn save_preset(app: &mut DesignApp, name: &str, settings: Value) {
    app.run("preset.save", json!({"kind": "pdfExport", "name": name, "settings": settings})).unwrap();
}

/// A preset gives the same file picked in the dialog as exported by name, whatever it leaves out and in whichever form
/// it has an option: what it doesn't name is the command's default, and an option without a row comes along.
#[test]
fn a_saved_preset_is_the_same_file_from_the_dialog_as_by_name() {
    let mut app = kit::app(1, false);
    app.run("frame.create", json!({"rect": [72, 72, 300, 200], "content": "text", "text": "Preset"})).unwrap();
    for (i, settings) in [
        json!({}),
        json!({"marks": true, "bleed": true}),
        json!({"marks": {"crop": true}, "standard": "x4", "compatibility": "1.5"}),
        json!({"compression": {"color": {"downsample": "bicubic", "ppi": 150}, "compressText": false}}),
        json!({"marks": {"bleed": true, "offset": 9.0}, "compression": {"mono": {"ppi": 600}, "cropToFrames": true}}),
        json!({"flatten": 150, "tagged": true, "ignoreSpreadOverrides": true, "spotOverlapsToProcess": true}),
        json!({"flatten": true, "output": {"conversion": "preserveNumbers", "profiles": "destination"}}),
        json!({"media": true, "bookmarksPanel": true, "pageLayout": "twoUp", "bookmarks": false}),
    ]
    .into_iter()
    .enumerate()
    {
        let name = format!("Preset {i}");
        save_preset(&mut app, &name, settings.clone());
        open_pdf_export(&mut app);
        app.ui.dialog.as_mut().unwrap().set_field("preset", json!(name));
        let d = app.ui.dialog.take().unwrap();
        assert!(d.s("preset") == name && !model::modified(&d), "{settings}");
        let mut export = |mut params: Value| {
            params["created"] = json!(1_700_000_000);
            app.session.execute("file.exportPdf", &params).unwrap()["base64"].clone()
        };
        assert_eq!(export(pdf_export_params(&d)), export(json!({"preset": name})), "{settings}");
    }
}

/// Whichever options of an image class a preset names, the dialog asks for the images the command makes of the preset: an
/// option left out is the command's default. What has no effect isn't compared: the resolutions without downsampling, and
/// the quality of ZIP.
#[test]
fn a_preset_may_leave_out_any_option_of_an_image_class() {
    // Every value differs from the default. The threshold derived from the second resolution is past what a preset can name.
    let class_options = |ppi: f64, codec: &str| {
        [("downsample", json!("average")), ("ppi", json!(ppi)), ("abovePpi", json!(1700)), ("compression", json!(codec)), ("quality", json!("low"))]
    };
    let images = |compression: &Value| {
        let mut read: CompressionSettings = serde_json::from_value(compression.clone()).unwrap_or_else(|e| panic!("{compression}: {e}"));
        let derived = |class: &str, ppi: f64| {
            let c = &compression[class];
            (!c["ppi"].is_null() && c["abovePpi"].is_null()).then_some(ppi * 1.5)
        };
        for (class, c) in [("color", &mut read.color), ("gray", &mut read.gray)] {
            c.above_ppi = derived(class, c.ppi).unwrap_or(c.above_ppi);
            if c.downsample == Downsample::None {
                (c.ppi, c.above_ppi) = (0.0, 0.0);
            }
            if c.compression == ImageCodec::Zip {
                c.quality = Default::default();
            }
        }
        let mono = &mut read.mono;
        mono.above_ppi = derived("mono", mono.ppi).unwrap_or(mono.above_ppi);
        if mono.downsample == Downsample::None {
            (mono.ppi, mono.above_ppi) = (0.0, 0.0);
        }
        read
    };
    for (class, codecs) in [("color", ["jpeg", "zip"]), ("gray", ["jpeg", "zip"]), ("mono", ["ccittG4", "none"])] {
        for (ppi, codec) in [(150.0, codecs[0]), (1650.0, codecs[1])] {
            let options = class_options(ppi, codec);
            let options = &options[..if class == "mono" { 4 } else { 5 }];
            for named in 0..1_u32 << options.len() {
                // Left out, and null, which the command reads alike.
                for null in [false, true] {
                    let mut given = serde_json::Map::new();
                    for (i, (key, value)) in options.iter().enumerate() {
                        if named & (1 << i) != 0 {
                            given.insert((*key).to_owned(), value.clone());
                        } else if null {
                            given.insert((*key).to_owned(), Value::Null);
                        }
                    }
                    let preset = json!({"compression": {class: given}});
                    let d = model::filled_with(&designcraft_doc::OutputParams(preset.as_object().unwrap().clone()), &Dialog::new(ID, json!({})));
                    given.retain(|_, v| !v.is_null());
                    assert_eq!(images(&pdf_export_params(&d)["compression"]), images(&json!({class: given})), "{preset}");
                    assert_eq!(model::pdf_images_error(&d, ""), None, "{preset}");
                }
            }
        }
    }
}

/// New… in the preset row saves the dialog's options without the page range and the passwords, and the dialog then
/// holds the new preset. A name the store refuses is said, and the preset held stays.
#[test]
fn the_preset_row_saves_what_a_preset_keeps() {
    use craft_pdf::settings::PdfPreset;
    use craft_ui_patterns::patterns::form_dialogs::PdfPresetEvent;
    let mut app = kit::app(3, false);
    open_pdf_export(&mut app);
    let d = app.ui.dialog.as_mut().unwrap();
    d.set_field("preset", json!("Commercial Printing"));
    for (key, value) in [("fastWebView", json!(true)), ("pages", json!("2")), ("openPassword", json!("tiger")), ("separateFiles", json!(true))] {
        d.fields.insert(key.into(), value);
    }
    let created =
        |name: &str| vec![PdfPresetEvent::Saved(Box::new(PdfPreset { name: name.into(), description: String::new(), settings: Default::default() }))];
    super::presets::carry_out(&mut app, created("Custom"), "Commercial Printing");
    let d = draft(&app);
    assert!(d.s("preset") == "Commercial Printing" && d.s("status").contains("Custom"), "{}", d.s("status"));

    super::presets::carry_out(&mut app, created("Shop"), "Commercial Printing");
    let kept = app.session.execute("preset.get", &json!({"kind": "pdfExport", "name": "Shop"})).unwrap()["settings"].clone();
    assert_eq!((&kept["fastWebView"], &kept["marks"]["crop"]), (&json!(true), &json!(true)));
    assert!(["pages", "security", "separateFiles"].iter().all(|key| kept.get(*key).is_none()), "{kept}");
    let d = draft(&app);
    assert!(d.s("preset") == "Shop" && !model::modified(d) && d.s("pages") == "2");
    assert_eq!(d.s("openPassword"), "tiger", "saving takes nothing from the dialog");
}

/// Saving a preset leaves all that protects the file as it is: the passwords, their boxes and the permissions.
#[test]
fn saving_a_preset_leaves_the_protection_in_the_dialog() {
    let mut app = kit::app(1, false);
    open_pdf_export(&mut app);
    let protection = [
        ("openPassword", json!("tiger")),
        ("openPasswordOn", json!(true)),
        ("permissionsPassword", json!("lion")),
        ("permissionsPasswordOn", json!(true)),
        ("printing", json!("low")),
        ("copy", json!(false)),
    ];
    for (key, value) in &protection {
        set(&mut app, key, value.clone());
    }
    save_shown(&mut app, "Shop");
    let mut h = kit::harness(app);
    kit::steps(&mut h, 3);
    for (key, value) in &protection {
        assert_eq!(kit::draft(&h).fields.get(*key), Some(value), "{key}");
    }
    assert_eq!(pdf_export_params(kit::draft(&h))["security"]["printing"], "low");
}

/// New… in the preset row, with `name`.
fn save_shown(app: &mut DesignApp, name: &str) {
    use craft_pdf::settings::PdfPreset;
    use craft_ui_patterns::patterns::form_dialogs::PdfPresetEvent;
    let held = draft(app).s("preset");
    let preset = PdfPreset { name: name.into(), description: String::new(), settings: Default::default() };
    super::presets::carry_out(app, vec![PdfPresetEvent::Saved(Box::new(preset))], &held);
}

/// Whatever fills the open dialog again, a typed password is still there or the dialog says that it is gone, in its status
/// and to a screen reader; and an export confirmed before it could say so isn't made.
#[test]
fn a_password_never_goes_unsaid() {
    use craft_ui_patterns::patterns::form_dialogs::PdfPresetEvent;
    const GONE: &str = "Passwords were removed";
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("Provider.json");
    std::fs::write(&file, r#"{"format":"pdfExport","version":1,"fastWebView":true}"#).unwrap();
    let import = json!({"kind": "pdfExport", "path": file.to_string_lossy()});
    let field = |app: &mut DesignApp, key: &str, value: &str| {
        app.ui.dialog.as_mut().unwrap().set_field(key, json!(value));
    };
    type Way<'a> = (&'a str, bool, Box<dyn Fn(&mut DesignApp) + 'a>);
    let ways: Vec<Way<'_>> = vec![
        ("save", true, Box::new(|app| save_shown(app, "Shop"))),
        ("delete", true, Box::new(|app| super::presets::carry_out(app, vec![PdfPresetEvent::Deleted("Mine".into())], "Mine"))),
        (
            "manager",
            true,
            Box::new(|app| {
                app.run("app.managePresets", json!({"kind": "pdfExport"})).unwrap();
                cancel(app);
            }),
        ),
        ("preset", false, Box::new(|app| field(app, "preset", "Commercial Printing"))),
        ("standard", false, Box::new(|app| field(app, "standard", "x4"))),
        ("version", false, Box::new(|app| field(app, "compatibility", "1.5"))),
        ("import", false, Box::new(|app| drop(app.run("app.importPresets", import.clone()).unwrap()))),
        ("review", false, Box::new(|app| drop(app.run("app.exportWithPreset", json!({"name": "Mine", "review": true})).unwrap()))),
    ];
    let opened = || {
        let mut app = kit::app(1, false);
        save_preset(&mut app, "Mine", json!({"spreads": true}));
        open_pdf_export(&mut app);
        field(&mut app, "preset", "Mine");
        set(&mut app, "openPassword", json!("tiger"));
        app
    };
    for (way, stays, go) in &ways {
        let mut h = kit::harness(opened());
        let _ = craft_ui::runtime::frame::take_output(&h.ctx);
        go(h.state_mut());
        let mut said = Vec::new();
        for _ in 0..4 {
            kit::steps(&mut h, 1);
            said.extend(craft_ui::runtime::frame::take_output(&h.ctx).announcements);
        }
        let d = kit::draft(&h);
        assert_eq!((d.id.as_str(), d.s("openPassword") == "tiger"), (ID, *stays), "{way}");
        assert_eq!(d.s("status").contains(GONE), !stays, "{way}: {}", d.s("status"));
        assert_eq!(said.iter().any(|text| text.contains(GONE)), !stays, "{way}: {said:?}");

        let mut app = opened();
        go(&mut app);
        let confirmed = confirm(&mut app);
        let expected = if *stays { PASSWORDS_ID } else { ID };
        assert_eq!((draft(&app).id.as_str(), confirmed.is_err()), (expected, !stays), "{way}");
    }
}

/// The manager opened from the dialog leaves it as it was. A held preset renamed there is followed; one deleted there
/// is no longer held, and the settings stay.
#[test]
fn a_held_preset_changed_in_the_manager_is_followed_or_let_go() {
    let mut app = kit::app(1, false);
    save_preset(&mut app, "Mine", json!({"standard": "x4"}));
    open_pdf_export(&mut app);
    app.ui.dialog.as_mut().unwrap().set_field("preset", json!("Mine"));
    set(&mut app, "pages", json!("1"));
    let mut h = kit::harness(app);
    for (command, params, held) in [
        ("preset.rename", json!({"kind": "pdfExport", "name": "Mine", "newName": "Ours"}), "Ours"),
        ("preset.delete", json!({"kind": "pdfExport", "names": ["Ours"]}), "Custom"),
    ] {
        let app = h.state_mut();
        app.run("app.managePresets", json!({"kind": "pdfExport"})).unwrap();
        assert_ne!(draft(app).id, ID);
        app.run(command, params).unwrap();
        cancel(app);
        kit::steps(&mut h, 3);
        let d = kit::draft(&h);
        assert_eq!((d.id.as_str(), d.s("preset"), d.s("standard"), d.s("pages")), (ID, held.to_owned(), "x4".to_owned(), "1".to_owned()));
    }
}

/// Edit… in the manager changes a preset in place, over the settings it has; a new name leaves the old one. The editor
/// is no export: it opens without a document.
#[test]
fn the_editor_saves_a_preset_and_returns_to_the_manager() {
    let mut app = DesignApp::new(designcraft_engine::Session::new(), crate::Services::default());
    save_preset(&mut app, "Mine", json!({"bleed": true, "description": "Old"}));
    let mine =
        |app: &mut DesignApp, name: &str| app.session.execute("preset.get", &json!({"kind": "pdfExport", "name": name})).unwrap()["settings"].clone();
    let before = mine(&mut app, "Mine");
    for name in ["Mine", "Other"] {
        app.run("app.managePresets", json!({"kind": "pdfExport"})).unwrap();
        super::open_preset_edit(&mut app, "Mine").unwrap();
        set(&mut app, "fastWebView", json!(true));
        set(&mut app, super::editor::DESCRIPTION, json!("New"));
        set(&mut app, super::editor::NAME, json!(name));
        if name == "Other" {
            app.run("preset.save", json!({"kind": "pdfExport", "name": "Mine", "settings": before})).unwrap();
        }
        confirm(&mut app).unwrap();
        assert_eq!(draft(&app).id, crate::presets_dialog::ID);
        let saved = mine(&mut app, name);
        assert_eq!((&saved["fastWebView"], &saved["bleed"], &saved["description"]), (&json!(true), &json!(true), &json!("New")));
    }
    assert_eq!(mine(&mut app, "Mine"), before);
}

/// "Keep these settings with the document" stores them once the file is written, one undo step and no password; Export
/// PDF then opens on them.
#[test]
fn settings_kept_with_the_document_open_with_it() {
    let (_dir, mut app, pdf) = app_with_folder();
    open_pdf_export(&mut app);
    app.ui.dialog.as_mut().unwrap().set_field("preset", json!("PDF/X-4"));
    set(&mut app, super::KEEP, json!(true));
    let stored = |app: &DesignApp| app.session.active().unwrap().doc.settings.output.pdf_export.is_some();
    confirm(&mut app).unwrap();
    assert!(!stored(&app), "not before the file is written");
    finish(&mut app);
    assert!(pdf.exists() && stored(&app));
    app.ui.pdf_export = Default::default();
    open_pdf_export(&mut app);
    let d = draft(&app);
    assert_eq!((d.s("preset").as_str(), d.s("standard").as_str()), (super::table::DOCUMENT_SETTINGS, "x4"));
    assert!(!d.b(super::KEEP), "off again");
    app.ui.dialog = None;
    app.run("edit.undo", json!({})).unwrap();
    assert!(!stored(&app));
}

/// The default preset is where a dialog never used before starts, and no later one.
#[test]
fn the_default_preset_starts_a_dialog_never_used() {
    let (_dir, mut app, _) = app_with_folder();
    save_preset(&mut app, "House", json!({"standard": "x4"}));
    app.run("preset.setDefault", json!({"kind": "pdfExport", "name": "House"})).unwrap();
    open_pdf_export(&mut app);
    assert_eq!(draft(&app).s("preset"), "House");
    app.ui.dialog.as_mut().unwrap().set_field("preset", json!("Commercial Printing"));
    confirm(&mut app).unwrap();
    finish(&mut app);
    open_pdf_export(&mut app);
    assert_eq!(draft(&app).s("preset"), "Commercial Printing");
}

// Check Before Export

/// What the check finds for the open dialog, once its thread has answered.
fn checked(app: &mut DesignApp) -> super::check::Found {
    let ctx = egui::Context::default();
    app.export_check = None;
    for _ in 0..3000 {
        let d = draft(app).clone();
        if let Some(found) = super::check::update(app, &ctx, &d).and_then(|shown| shown.found) {
            return found;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    panic!("the check has not ended");
}

/// A button that opens another dialog leaves Export PDF under it, as it was; one that changes options changes only those.
#[test]
fn the_buttons_of_the_check_fix_what_they_are_about() {
    let (dir, mut app, _) = app_with_folder();
    let image = dir.path().join("photo.png");
    let photo = designcraft_render::Rendered { width: 400, height: 300, pixels: vec![90; 480_000] }.to_png();
    std::fs::write(&image, photo).unwrap();
    app.run("file.place", json!({"path": image.to_string_lossy(), "x": 36, "y": 36, "width": 72})).unwrap();
    app.run("layout.documentSetup", json!({"bleed": 0})).unwrap();
    open_pdf_export(&mut app);

    apply_pdf_preset(app.ui.dialog.as_mut().unwrap(), "Commercial Printing");
    assert!(checked(&mut app).items.iter().any(|item| item.id == "bleed.none"));
    for close in [confirm as fn(&mut DesignApp) -> Result<Value, String>, |app| {
        cancel(app);
        Ok(Value::Null)
    }] {
        let before = draft(&app).fields.clone();
        app.run("app.exportCheckAction", json!({"id": "bleed.none"})).unwrap();
        assert_eq!(draft(&app).id, "documentSetup");
        close(&mut app).unwrap();
        assert_eq!((draft(&app).id.as_str(), &draft(&app).fields), (ID, &before));
    }

    apply_pdf_preset(app.ui.dialog.as_mut().unwrap(), "Screen and Email");
    let preset = draft(&app).fields.clone();
    for (key, value) in [("colorDownsample", json!("none")), ("bookmarks", json!(false))] {
        assert!(preset.contains_key(key), "{key}");
        set(&mut app, key, value);
    }
    set(&mut app, super::check::WORKFLOW, json!("screen"));
    assert!(checked(&mut app).items.iter().any(|item| item.id == "images.ppi"));
    app.run("app.exportCheckAction", json!({"id": "images.ppi"})).unwrap();
    assert_eq!(draft(&app).fields["colorDownsample"], preset["colorDownsample"]);
    assert!(!draft(&app).b("bookmarks") && model::modified(draft(&app)));
    assert!(!checked(&mut app).items.iter().any(|item| item.id == "images.ppi"));
    app.run("app.exportCheckAction", json!({"id": "images.ppi"})).unwrap_err();
}

/// The workflow follows the preset, also once it was changed, and a choice in the group; neither is remembered.
#[test]
fn the_check_is_for_what_the_file_is_for() {
    let (_dir, mut app, _) = app_with_folder();
    let small = json!({"downsample": "average", "ppi": 96});
    save_preset(&mut app, "Web", json!({"compression": {"color": small, "gray": small}}));
    open_pdf_export(&mut app);
    for (preset, workflow) in [("Screen and Email", "screen"), ("PDF/X-4", "print"), ("Web", "screen"), ("Review Copy", "review")] {
        apply_pdf_preset(app.ui.dialog.as_mut().unwrap(), preset);
        assert_eq!(checked(&mut app).workflow, workflow, "{preset}");
        // One change after the other, each of which would make another preset's file one for print.
        for (field, value) in [("colorDownsample", json!("none")), ("marksCrop", json!(true))] {
            set(&mut app, field, value);
            assert_eq!(checked(&mut app).workflow, workflow, "{preset}, with another {field}");
        }
    }
    set(&mut app, super::check::WORKFLOW, json!("print"));
    assert_eq!(checked(&mut app).workflow, "print");
    cancel(&mut app);
    open_pdf_export(&mut app);
    assert!(draft(&app).s(super::check::WORKFLOW).is_empty());
}

/// The Summary's name counts what is to be fixed, and the group stands in it.
#[test]
fn the_summary_says_how_much_is_to_be_fixed() {
    let (_dir, mut app, _) = app_with_folder();
    app.run("layout.documentSetup", json!({"bleed": 0})).unwrap();
    open_pdf_export(&mut app);
    apply_pdf_preset(app.ui.dialog.as_mut().unwrap(), "Commercial Printing");
    set(&mut app, "section", json!("summary"));
    // The section's heading has the same name as its entry in the list.
    let counted = |h: &Harness<'_, DesignApp>| h.query_by_role_and_label(Role::ListItem, "Summary (1 to fix)").is_some();
    let mut h = kit::harness(app);
    for _ in 0..500 {
        kit::steps(&mut h, 1);
        if counted(&h) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(counted(&h));
    kit::click(&mut h, BUTTON, "Document Setup\u{2026}", 0);
    kit::steps(&mut h, 2);
    assert_eq!(kit::draft(&h).id, "documentSetup");
}

/// Export PDF sends the marks, a bleed and a slug of its own and keeps them for the next export; a side that is no measure is
/// refused in Marks and Bleeds; a preset takes them all back.
#[test]
fn a_bleed_and_marks_of_its_own_are_sent_and_remembered() {
    let (_dir, mut app, _) = app_with_folder();
    open_pdf_export(&mut app);
    for (key, value) in [("bleed", json!(false)), ("bleedTop", json!("9 pt")), ("slug", json!(true)), ("marksColorBars", json!(true))] {
        set(&mut app, key, value);
    }
    let sent = pdf_export_params(draft(&app));
    assert_eq!(sent["bleed"], json!([9.0, 0.0, 0.0, 0.0]));
    assert_eq!((&sent["slug"], &sent["marks"]["colorBars"]), (&json!(true), &json!(true)));
    assert!(model::modified(draft(&app)));

    set(&mut app, "bleedInside", json!("wide"));
    assert!(confirm(&mut app).is_err());
    assert_eq!(draft(&app).s("section"), "marks");
    set(&mut app, "bleedInside", json!("0 pt"));
    confirm(&mut app).unwrap();
    finish(&mut app);
    open_pdf_export(&mut app);
    assert_eq!(pdf_export_params(draft(&app))["bleed"], sent["bleed"]);
    assert_eq!(pdf_export_params(draft(&app))["marks"], sent["marks"]);

    let d = app.ui.dialog.as_mut().unwrap();
    apply_pdf_preset(d, "PDF/X-4");
    assert!(!model::modified(d) && pdf_export_params(d)["bleed"].is_boolean() && pdf_export_params(d)["slug"].is_null());
}
