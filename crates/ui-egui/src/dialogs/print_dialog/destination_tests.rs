//! Save as PDF, Send PDF as is, Image Quality and PDF Preset in the Print dialog.

use egui::accesskit::Role;
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT as _, Queryable as _};
use serde_json::{Value, json};

use super::super::table_layout_kit as kit;
use super::tests::{spooler, two_printers};
use super::{image_quality, print_params, refusal, settings_params};
use crate::DesignApp;
use crate::app::file_dialogs::testing::answer_with;
use crate::dialogs::Dialog;

const BUTTON: &[Role] = &[Role::Button];
const CHECK: &[Role] = &[Role::CheckBox];
const ROW: &[Role] = &[Role::ListItem, Role::ListBoxOption, Role::Row, Role::TreeItem];
const SAVE_AS: &str = "Save as PDF\u{2026}";
const PRINT_TO: &str = "Print to PDF\u{2026}";
const WHY: &str = "Not used when saving a PDF";

/// The dialog open over a document of `pages` pages, with the queues Office, which is chosen, and Press.
fn open(pages: u64) -> DesignApp {
    let mut app = kit::app(pages, false);
    app.print_dialog.spooler = spooler(two_printers);
    crate::dialogs::open_print(&mut app);
    choose(app.ui.dialog.as_mut().unwrap(), "Office", None);
    app
}

/// Chooses the queue `name`, which has answered whether it takes PDF. Nothing asks the system about it.
fn choose(d: &mut Dialog, name: &str, pdf: Option<bool>) {
    d.set_field("printer", json!(name));
    #[cfg(unix)]
    {
        d.print_queue = crate::dialogs::print_controls::QueueDraft::answered(name, Vec::new()).with_pdf(pdf);
    }
    #[cfg(not(unix))]
    let _ = pdf;
}

fn go(h: &mut Harness<'_, DesignApp>, section: &str) {
    kit::click(h, ROW, section, 0);
}

/// Whether the first control of `roles` whose name contains `part` takes no input.
fn off(h: &Harness<'_, DesignApp>, roles: &[Role], part: &str) -> bool {
    let mut found = h.query_all_by_label_contains(part).filter(|node| roles.contains(&node.accesskit_node().role()));
    found.next().unwrap_or_else(|| panic!("no {roles:?} named like {part:?}")).accesskit_node().is_disabled()
}

fn says(h: &Harness<'_, DesignApp>, text: &str) -> bool {
    h.query_all(egui_kittest::kittest::By::new()).any(|node| {
        let node = node.accesskit_node();
        node.label().is_some_and(|name| name.contains(text)) || node.value().is_some_and(|value| value.contains(text))
    })
}

fn stored(app: &mut DesignApp) -> Value {
    app.session.execute("document.outputSettings", &json!({"kind": "print"})).unwrap()["settings"].clone()
}

/// The printer's settings stand disabled with the reason while the job goes to a file, and come back as they were.
#[test]
fn save_as_pdf_sets_the_printers_settings_aside() {
    let mut app = open(2);
    let d = app.ui.dialog.as_mut().unwrap();
    d.fields.insert("copies".into(), json!(3));
    d.fields.insert("duplex".into(), json!("longEdge"));
    let mut h = kit::harness(app);
    assert!(!kit::shows(&h, PRINT_TO) && !says(&h, WHY));

    kit::pick_named_like(&mut h, "Printer", 0, SAVE_AS);
    kit::steps(&mut h, 2);
    assert!(kit::shows(&h, PRINT_TO) && says(&h, WHY));
    assert!(kit::picker_shows(&h, "Printer", SAVE_AS));
    assert!(off(&h, kit::FIELD, "Copies") && off(&h, CHECK, "Collate"));
    go(&mut h, "Setup");
    assert!(off(&h, kit::FIELD, "Two-sided") && says(&h, WHY));
    go(&mut h, "Output");
    assert!(kit::picker_shows(&h, "PDF Preset", "Custom"));
    go(&mut h, "Summary");
    assert!(says(&h, "Save as PDF") && !says(&h, "Two-sided"));
    let d = kit::draft(&h);
    let job = print_params(d);
    for key in designcraft_engine::cmd::PRINT_PRINTER_KEYS {
        assert!(job.get(key).is_none(), "{key} is in the job of a file: {job}");
    }
    assert!(job.get("path").is_none(), "the file is chosen when the job is saved");
    assert_eq!(settings_params(d)["copies"], 3, "the document keeps them");
    assert_eq!(h.state().ui.print_destination, "pdf");

    kit::pick_named_like(&mut h, "Printer", 0, "Office (default)");
    kit::steps(&mut h, 2);
    let job = print_params(kit::draft(&h));
    assert_eq!((&job["printer"], &job["copies"], &job["duplex"]), (&json!("Office"), &json!(3), &json!("longEdge")));
    assert!(!kit::shows(&h, PRINT_TO));
    assert!(h.state().ui.print_destination.is_empty());
}

/// A file has the pages at their own size, or on sheets once a paper or a scale is chosen; then Scaling counts for it too.
#[test]
fn a_file_keeps_the_paper_and_the_scale() {
    let mut app = open(2);
    let d = app.ui.dialog.as_mut().unwrap();
    d.fields.insert("destination".into(), json!("pdf"));
    for (key, value) in [("copies", json!(3)), ("scaling", json!("exact"))] {
        d.set_field(key, value);
    }
    let job = print_params(d);
    assert_eq!((job.get("scaling"), job.get("copies")), (None, None), "{job}");
    d.set_field("paperSize", json!("paper:a5"));
    d.set_field("tile", json!("auto"));
    let mut job = print_params(d);
    assert_eq!((&job["scaling"], &job["paper"], job.get("copies")), (&json!("exact"), &json!({"size": "a5"}), None), "{job}");
    job["path"] = json!("unwritten.pdf");
    job["dryRun"] = json!(true);
    let result = app.session.execute("file.print", &job).unwrap();
    assert!(result["sheets"].as_u64() > result["pages"].as_u64(), "{result}");
    assert_eq!(result["warnings"], json!([]));
    let mut h = kit::harness(app);
    go(&mut h, "Setup");
    assert!(off(&h, kit::FIELD, "Two-sided") && !off(&h, kit::FIELD, "Paper Size") && !off(&h, kit::FIELD, "Tile"));
}

/// Settings of the printer can't keep a file from being saved; settings of the pages can.
#[test]
fn only_what_shapes_the_pages_holds_a_file_back() {
    let mut d = Dialog::new("print", json!({"destination": "pdf", "copies": 5000, "splitJobs": true}));
    assert!(refusal(&d).is_none());
    d.fields.insert("downsample".into(), json!("bicubic"));
    for (ppi, fits) in [(json!(5), false), (json!(9), true), (json!("150"), true), (json!(3000), false), (json!("many"), false)] {
        d.fields.insert("downsamplePpi".into(), ppi.clone());
        assert_eq!(refusal(&d).map(|(section, _)| section.id), (!fits).then_some("output"), "{ppi}");
    }
    d.fields.insert("downsample".into(), json!("none"));
    assert!(refusal(&d).is_none(), "a resolution without a use is not looked at");
}

/// A resolution out of range stays as it was typed, is told so at its field and keeps the button off, until it is corrected or has
/// no use.
#[test]
fn a_resolution_out_of_range_is_told_at_its_field() {
    const RANGE: &str = "Enter a resolution from 9 to 2400 ppi.";
    let mut app = open(1);
    let d = app.ui.dialog.as_mut().unwrap();
    for (key, value) in [("destination", "pdf"), ("downsample", "bicubic"), ("section", "output")] {
        d.fields.insert(key.into(), json!(value));
    }
    let mut h = kit::harness(app);
    let refused = |h: &Harness<'_, DesignApp>| {
        let refused = says(h, RANGE);
        assert_eq!(kit::disabled(h, BUTTON, PRINT_TO, 0), refused, "the button follows the field");
        refused
    };
    assert!(!refused(&h));
    for (field, key) in [("to (ppi)", "downsamplePpi"), ("if above (ppi)", "downsampleAbove")] {
        for (typed, wrong) in [("5", true), ("9", false), ("3000", true), ("2400", false)] {
            kit::type_and_commit_named_like(&mut h, field, 0, typed);
            kit::steps(&mut h, 2);
            assert_eq!(kit::draft(&h).n(key), typed.parse().ok(), "{field} keeps {typed}");
            assert_eq!(refused(&h), wrong, "{field}: {typed}");
        }
    }
    kit::type_and_commit_named_like(&mut h, "to (ppi)", 0, "3000");
    kit::steps(&mut h, 2);
    assert!(crate::dialogs::confirm(h.state_mut()).is_err() && kit::draft(&h).s("section") == "output");
    kit::pick_named_like(&mut h, "Downsample Images", 0, "Don't Downsample");
    kit::steps(&mut h, 2);
    assert!(!refused(&h));
}

/// Print to PDF asks for the file with the dialog still open: Cancel changes nothing, and a name writes the job, keeps the
/// settings as one undo step and closes the dialog.
#[test]
fn print_to_pdf_writes_the_file_that_was_named() {
    let dir = std::env::temp_dir().join(format!("dc-print-to-pdf-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("job.pdf");
    let mut app = open(5);
    let d = app.ui.dialog.as_mut().unwrap();
    for (key, value) in [("destination", "pdf"), ("range", "range"), ("pages", "2-4")] {
        d.fields.insert(key.into(), json!(value));
    }
    d.fields.insert("marksCrop".into(), json!(true));
    d.fields.insert("copies".into(), json!(4));
    let mut h = kit::harness(app);
    let before = kit::undo_steps(&h);
    let press = |h: &mut Harness<'_, DesignApp>, answer: Option<String>| {
        h.state_mut().answer_dialogs(answer_with(answer));
        kit::click(h, BUTTON, PRINT_TO, 0);
        h.state_mut().settle_dialogs();
        kit::steps(h, 3);
    };
    press(&mut h, None);
    assert_eq!(kit::draft(&h).s("pages"), "2-4", "Cancel returns to the dialog");
    assert!(kit::draft(&h).s("status").is_empty() && kit::shows(&h, PRINT_TO));
    assert!(stored(h.state_mut()).is_null() && std::fs::read_dir(&dir).unwrap().next().is_none());

    // A folder that isn't there: the reason stays with the open dialog.
    press(&mut h, Some(dir.join("gone/job.pdf").to_string_lossy().into_owned()));
    assert!(!kit::draft(&h).s("status").is_empty());
    assert!(stored(h.state_mut()).is_null());

    press(&mut h, Some(path.to_string_lossy().into_owned()));
    assert!(h.state().ui.dialog.is_none());
    let pdf = std::fs::read(&path).unwrap();
    assert_eq!(designcraft_render::pdf_page_sizes(&pdf).unwrap().len(), 3);
    assert!(h.state().ui.status.contains("Saved 3 page(s) to job.pdf"), "{}", h.state().ui.status);
    let kept = stored(h.state_mut());
    assert_eq!((&kept["marks"]["crop"], &kept["copies"]), (&json!(true), &json!(4)));
    for per_job in ["path", "passThrough", "printer", "destination", "pages"] {
        assert!(kept.get(per_job).is_none(), "{per_job} is chosen per job");
    }
    assert_eq!(kit::undo_steps(&h), before + 1);
    let _ = std::fs::remove_dir_all(dir);
}

/// The box shows only for a printer that says it takes PDF. While it is ticked the colours are the printer's, and the draft's own
/// come back without it.
#[cfg(unix)]
#[test]
fn send_as_is_leaves_the_colors_to_a_printer_that_takes_pdf() {
    const AS_IS: &str = "Send PDF as is (the printer decides colors)";
    let mut app = open(1);
    app.ui.dialog.as_mut().unwrap().fields.insert("colorMode".into(), json!("cmyk"));
    let mut h = kit::harness(app);
    go(&mut h, "Output");
    assert!(!kit::shows(&h, AS_IS) && !off(&h, kit::FIELD, "Color"));

    let switch = |h: &mut Harness<'_, DesignApp>, name: &str, pdf: Option<bool>| {
        choose(h.state_mut().ui.dialog.as_mut().unwrap(), name, pdf);
        kit::steps(h, 3);
    };
    switch(&mut h, "Press", Some(true));
    assert!(kit::draft(&h).b("passThrough") && says(&h, "This printer takes PDF directly."));
    assert!(off(&h, kit::FIELD, "Color") && kit::picker_shows(&h, "Color", "Composite Leave Unchanged"));
    let job = print_params(kit::draft(&h));
    assert_eq!(job["passThrough"], true);
    for key in designcraft_engine::cmd::print_app_page_keys() {
        assert!(job.get(key).is_none(), "{key}: {job}");
    }
    assert_eq!(settings_params(kit::draft(&h))["colorMode"], "cmyk", "the document keeps the colour chosen");
    let mut dry = job;
    dry["dryRun"] = json!(true);
    assert_eq!(h.state_mut().session.execute("file.print", &dry).unwrap()["passThrough"], true);
    go(&mut h, "Color Management");
    assert!(off(&h, kit::FIELD, "Color Handling") && kit::picker_shows(&h, "Color Handling", "Let Printer Determine Colors"));
    go(&mut h, "Advanced");
    assert!(off(&h, CHECK, "Print as Bitmap") && !off(&h, CHECK, "Split into jobs"));

    go(&mut h, "Output");
    kit::click(&mut h, CHECK, AS_IS, 0);
    assert!(!off(&h, kit::FIELD, "Color") && kit::picker_shows(&h, "Color", "Composite CMYK"));
    let job = print_params(kit::draft(&h));
    assert_eq!((&job["colorMode"], job.get("passThrough")), (&json!("cmyk"), None));

    // No other printer has the box; this one stays as it was left.
    for unable in [Some(false), None] {
        switch(&mut h, "Office", unable);
        assert!(!kit::shows(&h, AS_IS) && !says(&h, "This printer takes PDF"));
    }
    switch(&mut h, "Press", Some(true));
    assert!(kit::shows(&h, AS_IS) && !kit::draft(&h).b("passThrough"));
}

/// The object a document or preset gives comes back as it was, and a change in the rows sets colour and grey images and nothing
/// else.
#[test]
fn image_quality_changes_only_what_was_changed() {
    let jpeg = |quality: &str| json!({"compression": "jpeg", "quality": quality});
    let mono = json!({"downsample": "average", "ppi": 600});
    let given = [
        Value::Null,
        json!({}),
        json!({"mono": mono}),
        json!({"color": {"ppi": 150, "downsample": "bicubic"}}),
        json!({"color": {"ppi": 150, "downsample": "bicubic"}, "gray": {"ppi": 150, "abovePpi": 225, "downsample": "bicubic"}, "mono": mono}),
        json!({"color": jpeg("low"), "gray": jpeg("low")}),
        json!({"color": jpeg("low"), "gray": jpeg("high"), "compressText": false}),
        json!({"color": {"compression": "zip"}, "gray": {"compression": "zip"}}),
        designcraft_engine::cmd::pdf_preset("Screen and Email").unwrap().0["compression"].clone(),
    ];
    let job = |d: &Dialog| {
        let mut p = json!({});
        image_quality::params(d, &mut p);
        p["compression"].clone()
    };
    for given in given {
        let mut d = Dialog::new("print", json!({}));
        image_quality::seed(&mut d, &json!({"compression": given}));
        let kept = if given == json!({}) { Value::Null } else { given.clone() };
        assert_eq!(job(&d), kept);
        assert_eq!(image_quality::check(&d), None);

        for quality in ["", "maximum", "low", "minimum"] {
            for (method, ppi, above) in [("none", 300.0, 450.0), ("average", 100.0, 150.0), ("subsample", 9.0, 2400.0)] {
                let mut d = d.clone();
                d.fields.insert("imageQuality".into(), json!(quality));
                d.fields.insert("downsample".into(), json!(method));
                d.fields.insert("downsamplePpi".into(), json!(ppi));
                d.fields.insert("downsampleAbove".into(), json!(above));
                let changed = job(&d);
                assert_eq!(image_quality::check(&d), None, "{changed}");
                for other in ["mono", "compressText"] {
                    assert_eq!(changed.get(other), given.get(other), "{given} -> {changed}");
                }
                // Read back, the rows say what they were set to.
                let mut again = Dialog::new("print", json!({}));
                image_quality::seed(&mut again, &json!({"compression": changed}));
                assert_eq!((again.s("imageQuality"), again.s("downsample")), (quality.to_owned(), method.to_owned()), "{given} -> {changed}");
                if method != "none" {
                    assert_eq!((again.n("downsamplePpi"), again.n("downsampleAbove")), (Some(ppi), Some(above)), "{changed}");
                }
                assert_eq!(job(&again), changed);
            }
        }
    }
}

/// A preset fills the settings once and leaves the printer's and the page range alone; an edit makes them the dialog's own, and
/// no job names the preset.
#[test]
fn a_pdf_preset_fills_the_dialog_once() {
    let mut app = open(3);
    let d = app.ui.dialog.as_mut().unwrap();
    for (key, value) in [("destination", json!("pdf")), ("copies", json!(4)), ("range", json!("range")), ("pages", json!("2"))] {
        d.fields.insert(key.into(), value);
    }
    let mut h = kit::harness(app);
    go(&mut h, "Output");
    kit::pick_named_like(&mut h, "PDF Preset", 0, "Screen and Email");
    kit::steps(&mut h, 2);
    let d = kit::draft(&h);
    assert_eq!((d.s("pdfPreset"), d.s("imageQuality"), d.s("downsample")), ("Screen and Email".to_owned(), "low".to_owned(), "bicubic".to_owned()));
    let job = print_params(d);
    let preset = designcraft_engine::cmd::pdf_preset("Screen and Email").unwrap().0;
    for key in ["compression", "output", "standard", "marks", "bleed", "spreads", "flatten", "tagged"] {
        assert_eq!(job[key], preset[key], "{key}");
    }
    assert_eq!((&job["pages"], &settings_params(d)["copies"]), (&json!("2"), &json!(4)));
    assert!(job.get("preset").is_none() && job.get("pdfPreset").is_none());

    kit::pick_named_like(&mut h, "Image Quality", 0, "High");
    kit::steps(&mut h, 2);
    assert_eq!(kit::draft(&h).s("pdfPreset"), "Custom");
    assert_eq!(print_params(kit::draft(&h))["compression"]["gray"]["quality"], "high");

    // The conversion into sRGB was the preset's.
    kit::pick_named_like(&mut h, "PDF Preset", 0, "PDF/A-2b");
    kit::steps(&mut h, 2);
    let job = print_params(kit::draft(&h));
    assert_eq!((&job["standard"], job.get("output")), (&json!("a2b"), None));
}
