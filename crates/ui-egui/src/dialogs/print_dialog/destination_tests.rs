//! PDF File in the Print dialog's Printer menu.

use egui::accesskit::Role;
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT as _, Queryable as _};
use serde_json::{Value, json};

use super::super::table_layout_kit as kit;
use super::tests::{spooler, two_printers};
use super::{print_params, refusal, settings_params};
use crate::DesignApp;
use crate::app::file_dialogs::testing::answer_with;
use crate::dialogs::Dialog;

const BUTTON: &[Role] = &[Role::Button];
const CHECK: &[Role] = &[Role::CheckBox];
const ROW: &[Role] = &[Role::ListItem, Role::ListBoxOption, Role::Row, Role::TreeItem];
const PDF_FILE: &str = "PDF File";
const WHY: &str = "Not used when saving a PDF";

/// The dialog open over a document of `pages` pages, with the queues Office, which is chosen, and Press.
fn open(pages: u64) -> DesignApp {
    let mut app = kit::app(pages, false);
    app.print_dialog.spooler = spooler(two_printers);
    crate::dialogs::open_print(&mut app);
    choose(app.ui.dialog.as_mut().unwrap(), "Office");
    app
}

/// Chooses the queue `name`, which has answered. Nothing asks the system about it.
fn choose(d: &mut Dialog, name: &str) {
    d.set_field("printer", json!(name));
    #[cfg(unix)]
    {
        d.print_queue = crate::dialogs::print_controls::QueueDraft::answered(name, Vec::new());
    }
}

fn go(h: &mut Harness<'_, DesignApp>, section: &str) {
    kit::click(h, ROW, section, 0);
}

/// Whether the first control of `roles` whose name contains `part` takes no input.
fn off(h: &Harness<'_, DesignApp>, roles: &[Role], part: &str) -> bool {
    let mut found = h.query_all_by_label_contains(part).filter(|node| roles.contains(&node.accesskit_node().role()));
    found.next().unwrap_or_else(|| panic!("no {roles:?} named like {part:?}")).accesskit_node().is_disabled()
}

/// Whether the main button saves a file instead of printing. The button that keeps the settings is Done either way.
fn saves(h: &Harness<'_, DesignApp>) -> bool {
    let has = |name: &str| h.query_all_by_label(name).any(|node| node.accesskit_node().role() == Role::Button);
    assert!(has("Done") && has("Save") != has("Print"));
    has("Save")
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
fn a_pdf_file_sets_the_printers_settings_aside() {
    let mut app = open(2);
    let d = app.ui.dialog.as_mut().unwrap();
    d.fields.insert("copies".into(), json!(3));
    d.fields.insert("duplex".into(), json!("longEdge"));
    let mut h = kit::harness(app);
    assert!(!saves(&h) && !says(&h, WHY));

    kit::pick_named_like(&mut h, "Printer", 0, PDF_FILE);
    kit::steps(&mut h, 2);
    assert!(saves(&h) && says(&h, WHY));
    assert!(kit::picker_shows(&h, "Printer", PDF_FILE));
    assert!(off(&h, kit::FIELD, "Copies") && off(&h, CHECK, "Collate"));
    go(&mut h, "Setup");
    assert!(off(&h, kit::FIELD, "Two-sided") && says(&h, WHY));
    go(&mut h, "Summary");
    assert!(says(&h, "Printer") && !says(&h, "Two-sided"));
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
    assert!(!saves(&h));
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
    d.fields.insert("asBitmap".into(), json!(true));
    for (dpi, fits) in [(json!(150), true), (json!(1), false), (json!("many"), false)] {
        d.fields.insert("bitmapResolution".into(), dpi.clone());
        assert_eq!(refusal(&d).map(|(section, _)| section.id), (!fits).then_some("advanced"), "{dpi}");
    }
}

/// Save asks for the file with the dialog still open: Cancel changes nothing, and a name writes the job, keeps the
/// settings as one undo step and closes the dialog.
#[test]
fn save_writes_the_file_that_was_named() {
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
        kit::click(h, BUTTON, "Save", 0);
        h.state_mut().settle_dialogs();
        kit::steps(h, 3);
    };
    press(&mut h, None);
    assert_eq!(kit::draft(&h).s("pages"), "2-4", "Cancel returns to the dialog");
    assert!(kit::draft(&h).s("status").is_empty() && saves(&h));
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

/// The dialog has no control for `compression`: what is stored prints, is named in the Summary and stays stored.
#[test]
fn stored_compression_prints_and_stays() {
    let compression = json!({"color": {"compression": "jpeg", "quality": "low"}, "mono": {"downsample": "average", "ppi": 600}});
    let mut app = kit::app(1, false);
    app.run("document.outputSettings", json!({"kind": "print", "settings": {"compression": compression}})).unwrap();
    crate::dialogs::open_print(&mut app);
    choose(app.ui.dialog.as_mut().unwrap(), "Office");
    app.ui.dialog.as_mut().unwrap().set_field("copies", json!(2));
    let mut h = kit::harness(app);
    assert_eq!(print_params(kit::draft(&h))["compression"], compression);
    go(&mut h, "Summary");
    assert!(says(&h, "Monochrome images"));
    kit::click(&mut h, BUTTON, "Done", 0);
    let kept = stored(h.state_mut());
    assert_eq!((&kept["compression"], &kept["copies"]), (&compression, &json!(2)));
}

/// The name given in a save dialog is for the job it was opened for: the Print dialog that asked may be closed by then, and
/// another one open with other settings, which stays open.
#[test]
fn a_late_answer_saves_the_job_that_asked() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("job.pdf");
    let mut app = open(5);
    for (key, value) in [("destination", "pdf"), ("range", "range"), ("pages", "2-4")] {
        app.ui.dialog.as_mut().unwrap().fields.insert(key.into(), json!(value));
    }
    app.answer_dialogs(answer_with(Some(path.to_string_lossy().into_owned())));
    crate::dialogs::confirm(&mut app).unwrap();
    assert!(!path.exists(), "the save dialog has not been answered");
    crate::dialogs::cancel(&mut app);
    crate::dialogs::open_print(&mut app);
    app.ui.dialog.as_mut().unwrap().fields.insert("destination".into(), json!("pdf"));
    app.settle_dialogs();
    assert_eq!(designcraft_render::pdf_page_sizes(&std::fs::read(&path).unwrap()).unwrap().len(), 3);
    assert_eq!(app.ui.dialog.as_ref().expect("the dialog opened since").s("range"), "all");
}
