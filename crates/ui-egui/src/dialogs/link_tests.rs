//! The warnings about missing or modified links: once when a document opens, and before output.

use super::*;
use crate::DesignApp;
use crate::app::link_open::LinkProblems;
use designcraft_engine::FindMissingLinks;

/// A saved document in `dir` that links `art.png` beside it (too large to be embedded on placing).
fn linked_document(dir: &std::path::Path) -> (std::path::PathBuf, std::path::PathBuf) {
    let image = dir.join("art.png");
    let png = designcraft_render::Rendered { width: 10, height: 10, pixels: vec![200; 400] }.to_png();
    std::fs::write(&image, crate::tests::past_auto_embed(&png)).unwrap();
    let doc = dir.join("doc.designcraft");
    let mut app = DesignApp::new(designcraft_engine::Session::new(), crate::Services::default());
    app.run("file.new", json!({})).unwrap();
    app.run("file.place", json!({"path": image.to_string_lossy()})).unwrap();
    app.run("file.saveAs", json!({"path": doc.to_string_lossy()})).unwrap();
    (doc, image)
}

/// An app that opens `doc` with the search on open off and the warning as `warn` says.
fn opened(doc: &std::path::Path, warn: bool) -> DesignApp {
    let mut app = DesignApp::new(designcraft_engine::Session::new(), crate::Services::default());
    app.session.prefs.find_missing_links = FindMissingLinks::Off;
    app.session.prefs.check_links_on_open = warn;
    app.run("file.open", json!({"path": doc.to_string_lossy()})).unwrap();
    app
}

/// Frames until the links worker's statuses for the active document are known and pass `done`
/// (two seconds at most).
fn settle(app: &mut DesignApp, ctx: &egui::Context, frame: impl Fn(&mut DesignApp, &egui::Context), done: impl Fn(&LinkProblems) -> bool) {
    let uid = app.session.active().unwrap().uid;
    for _ in 0..200 {
        frame(app, ctx);
        if app.link_problems(uid).is_some_and(|problems| done(&problems)) {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
}

#[test]
fn a_missing_link_is_warned_about_once_when_its_document_opens() {
    let dir = tempfile::tempdir().unwrap();
    let (doc, image) = linked_document(dir.path());
    std::fs::remove_file(&image).unwrap();
    let ctx = crate::test_window::context();

    let mut app = opened(&doc, true);
    settle(&mut app, &ctx, DesignApp::poll_link_open, |problems| !problems.missing.is_empty());
    let d = app.ui.dialog.as_ref().expect("the warning opens once the statuses are known");
    assert_eq!(d.id, link_forms::WARNING);
    assert!(d.fields["missing"].as_array().unwrap().iter().any(|name| name == "art.png"), "{:?}", d.fields);
    cancel(&mut app);
    for _ in 0..3 {
        app.poll_link_open(&ctx);
    }
    assert!(app.ui.dialog.is_none(), "the warning shows once per opened document");

    // The same missing link, known as missing, with the preference off.
    let mut app = opened(&doc, false);
    settle(&mut app, &ctx, DesignApp::poll_link_open, |problems| !problems.missing.is_empty());
    let uid = app.session.active().unwrap().uid;
    assert!(app.link_problems(uid).is_some_and(|problems| !problems.missing.is_empty()), "the link is known to be missing");
    app.poll_link_open(&ctx);
    assert!(app.ui.dialog.is_none(), "Check Links When Opening Documents off: no warning");
}

#[test]
fn pdf_export_asks_about_a_modified_link_before_the_file() {
    let dir = tempfile::tempdir().unwrap();
    let (doc, image) = linked_document(dir.path());
    std::fs::write(&image, designcraft_render::Rendered { width: 12, height: 12, pixels: vec![40; 576] }.to_png()).unwrap();
    let ctx = crate::test_window::context();
    let mut app = opened(&doc, false);
    app.services.write = Some(Box::new(|path: &str, bytes: &[u8]| std::fs::write(path, bytes).map_err(|e| e.to_string())));
    settle(&mut app, &ctx, DesignApp::link_rows, |problems| !problems.modified.is_empty());
    let pdf = dir.path().join("out.pdf");
    let answer = pdf.clone();
    app.answer_dialogs(move |request| match request {
        craft_dialogs::Request::File(_) => craft_dialogs::Answer::Paths(vec![answer.clone()]),
        craft_dialogs::Request::Message(_) => craft_dialogs::Answer::Cancelled,
    });

    open_pdf_export(&mut app);
    let export = app.ui.dialog.as_ref().unwrap().fields.clone();
    confirm(&mut app).unwrap();
    assert_eq!(app.ui.dialog.as_ref().map(|d| d.id.as_str()), Some(link_forms::OUTPUT), "asked before the file");
    // Cancel, the default button: back to the export dialog as it was, nothing written.
    confirm(&mut app).unwrap();
    app.settle_dialogs();
    let d = app.ui.dialog.as_ref().unwrap();
    assert_eq!((d.id.as_str(), &d.fields), ("pdfExport", &export));
    assert!(!pdf.exists());

    confirm(&mut app).unwrap();
    app.ui.dialog.as_mut().unwrap().fields.insert("action".into(), json!("update"));
    confirm(&mut app).unwrap();
    app.settle_dialogs();
    app.session.wait_for_exports();
    let rows = app.session.execute("links.list", &json!({})).unwrap();
    assert_eq!(rows[0]["status"], "ok", "Update and Continue updates the link: {rows:?}");
    assert!(pdf.exists(), "and goes on to the save step and the export: {:?}", app.ui.status);
}

/// The check before output looks at the files as they are when OK is pressed: a file changed
/// after the Links panel's rows were made still stops the export.
#[test]
fn pdf_export_asks_about_a_link_changed_after_its_row_was_shown() {
    let dir = tempfile::tempdir().unwrap();
    let (doc, image) = linked_document(dir.path());
    let ctx = crate::test_window::context();
    let mut app = opened(&doc, false);
    for _ in 0..1000 {
        if !app.session.active().unwrap().links.checking() {
            break;
        }
        app.poll_link_checks(&ctx);
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    settle(&mut app, &ctx, DesignApp::link_rows, LinkProblems::is_empty);
    let uid = app.session.active().unwrap().uid;
    assert!(app.link_problems(uid).is_some_and(|problems| problems.is_empty()), "the rows say the link is fine");
    std::fs::write(&image, designcraft_render::Rendered { width: 12, height: 12, pixels: vec![40; 576] }.to_png()).unwrap();

    open_pdf_export(&mut app);
    confirm(&mut app).unwrap();
    assert_eq!(app.ui.dialog.as_ref().map(|d| d.id.as_str()), Some(link_forms::OUTPUT), "asked before the file");
}

/// The one question about missing links also finds them: nothing is exported, and the export dialog shows again as it was.
#[test]
fn the_question_before_an_export_opens_find_missing_links() {
    let dir = tempfile::tempdir().unwrap();
    let (doc, image) = linked_document(dir.path());
    std::fs::remove_file(&image).unwrap();
    let ctx = crate::test_window::context();
    let mut app = opened(&doc, false);
    settle(&mut app, &ctx, DesignApp::link_rows, |problems| !problems.missing.is_empty());
    open_pdf_export(&mut app);
    let export = app.ui.dialog.as_ref().unwrap().fields.clone();
    confirm(&mut app).unwrap();
    assert_eq!(app.ui.dialog.as_ref().map(|d| d.id.as_str()), Some(link_forms::OUTPUT));
    app.ui.dialog.as_mut().unwrap().fields.insert("action".into(), json!("find"));
    confirm(&mut app).unwrap();
    assert_eq!(app.ui.dialog.as_ref().map(|d| d.id.as_str()), Some(super::find_missing::DIALOG_ID));
    super::cancel(&mut app);
    let d = app.ui.dialog.as_ref().unwrap();
    assert_eq!((d.id.as_str(), &d.fields), ("pdfExport", &export));
    assert!(app.find_missing.is_none() && app.session.last_export_job() == 0);
}

/// The question says of each missing graphic what the export does with it.
#[test]
fn the_question_before_an_export_counts_what_is_left_out() {
    use egui_kittest::kittest::Queryable as _;
    use std::sync::Arc;
    let dir = tempfile::tempdir().unwrap();
    let (doc, image) = linked_document(dir.path());
    let bytes = std::fs::read(&image).unwrap();
    std::fs::remove_file(&image).unwrap();
    let mut app = opened(&doc, false);
    app.ui.language = "en".into();
    // Beside the graphic with a preview: two without one, three whose bytes are in the document, and a PDF with layers chosen.
    app.session
        .edit(|d, _| {
            let item = d.spreads[0].items[0].clone();
            let asset = d.assets.values().next().unwrap().clone();
            assert!(asset.proxy.is_some());
            for case in ["none", "none", "kept", "kept", "kept", "layers"] {
                let (mut item, mut asset) = ((*item).clone(), (*asset).clone());
                item.id = designcraft_doc::ItemId(d.alloc());
                asset.id = designcraft_doc::AssetId(d.alloc());
                let designcraft_doc::Content::Graphic(g) = &mut item.content else { panic!("a placed graphic") };
                g.asset = asset.id;
                match case {
                    "none" => asset.proxy = None,
                    "kept" => {
                        asset.storage = designcraft_doc::Storage::Embedded;
                        asset.link_hash = None;
                        asset.data = designcraft_doc::AssetData::embedded(bytes.clone());
                    }
                    _ => {
                        asset.mime = "application/pdf".into();
                        item.pdf_layer_override = true;
                    }
                }
                d.assets.insert(asset.id, Arc::new(asset));
                Arc::make_mut(&mut d.spreads[0]).items.push(Arc::new(item));
            }
            Ok(())
        })
        .unwrap();
    let ctx = crate::test_window::context();
    settle(&mut app, &ctx, DesignApp::link_rows, |problems| problems.missing.len() == 7);

    let export = app.session.execute("file.exportPdf", &json!({})).unwrap();
    let used = |how: &str| export["missingLinks"].as_array().unwrap().iter().filter(|m| m["used"] == how).count();
    assert_eq!((used("preview"), used("skipped")), (1, 3), "{}", export["missingLinks"]);

    open_pdf_export(&mut app);
    confirm(&mut app).unwrap();
    assert_eq!(app.ui.dialog.as_ref().map(|d| d.id.as_str()), Some(link_forms::OUTPUT));
    let h = super::table_layout_kit::harness(app);
    for line in [
        "7 linked graphics are missing.",
        "1 will be output at preview resolution.",
        "1 will be output at preview resolution, but left out of PDF files and print where Object Layer Options are set.",
        "3 will be output from the image kept in the document",
        "2 will be left out of the output",
    ] {
        assert!(h.query_all_by_label_contains(line).next().is_some(), "{line}");
    }
}

/// Preflight errors are asked about before the file: Show Preflight, the default, writes nothing, and Continue goes
/// on. With the preference off nothing is asked.
#[test]
fn pdf_export_asks_about_preflight_errors_before_the_file() {
    use crate::preflight_output::ALERT;
    let dir = tempfile::tempdir().unwrap();
    let pdf = dir.path().join("out.pdf");
    let mut app = DesignApp::new(designcraft_engine::Session::new(), crate::Services::default());
    app.services.write = Some(Box::new(|path: &str, bytes: &[u8]| std::fs::write(path, bytes).map_err(|e| e.to_string())));
    app.run("file.new", json!({"pages": 1})).unwrap();
    let text = "Words that do not fit the frame. ".repeat(40);
    app.run("frame.create", json!({"rect": [72, 72, 200, 100], "content": "text", "text": text})).unwrap();
    let answer = pdf.clone();
    app.answer_dialogs(move |request| match request {
        craft_dialogs::Request::File(_) => craft_dialogs::Answer::Paths(vec![answer.clone()]),
        craft_dialogs::Request::Message(_) => craft_dialogs::Answer::Cancelled,
    });
    let asked = |app: &DesignApp| app.ui.dialog.as_ref().is_some_and(|d| d.id == ALERT);

    open_pdf_export(&mut app);
    confirm(&mut app).unwrap();
    assert!(asked(&app));
    confirm(&mut app).unwrap();
    app.settle_dialogs();
    assert!(app.ui.dialog.is_none() && !pdf.exists(), "Show Preflight exports nothing");

    open_pdf_export(&mut app);
    confirm(&mut app).unwrap();
    app.ui.dialog.as_mut().unwrap().fields.insert("action".into(), json!("continue"));
    confirm(&mut app).unwrap();
    app.settle_dialogs();
    assert!(!asked(&app) && pdf.exists(), "Continue exports: {:?}", app.ui.status);

    app.run("preflight.options", json!({"checkBeforeOutput": false})).unwrap();
    open_pdf_export(&mut app);
    confirm(&mut app).unwrap();
    assert!(!asked(&app), "the preference is off");
}

/// A missing link is also a preflight error: the question about links is the only one asked about it.
#[test]
fn a_missing_link_is_asked_about_once_before_an_export() {
    let dir = tempfile::tempdir().unwrap();
    let (doc, image) = linked_document(dir.path());
    std::fs::remove_file(&image).unwrap();
    let ctx = crate::test_window::context();
    let mut app = opened(&doc, false);
    app.services.write = Some(Box::new(|path: &str, bytes: &[u8]| std::fs::write(path, bytes).map_err(|e| e.to_string())));
    settle(&mut app, &ctx, DesignApp::link_rows, |problems| !problems.missing.is_empty());
    let pdf = dir.path().join("out.pdf");
    let answer = pdf.clone();
    app.answer_dialogs(move |request| match request {
        craft_dialogs::Request::File(_) => craft_dialogs::Answer::Paths(vec![answer.clone()]),
        craft_dialogs::Request::Message(_) => craft_dialogs::Answer::Cancelled,
    });
    open_pdf_export(&mut app);
    confirm(&mut app).unwrap();
    assert_eq!(app.ui.dialog.as_ref().map(|d| d.id.as_str()), Some(link_forms::OUTPUT));
    app.ui.dialog.as_mut().unwrap().fields.insert("action".into(), json!("continue"));
    confirm(&mut app).unwrap();
    app.settle_dialogs();
    app.session.wait_for_exports();
    assert!(pdf.exists(), "no second question: {:?}", app.ui.dialog.as_ref().map(|d| d.id.clone()));
}

/// The passwords are typed again once, before the preflight question, which keeps them out of what automation reads.
#[test]
fn a_protected_pdf_with_preflight_errors_asks_for_its_passwords_once() {
    use crate::preflight_output::ALERT;
    let dir = tempfile::tempdir().unwrap();
    let pdf = dir.path().join("out.pdf");
    let mut app = overset_app(&pdf);
    let id = |app: &DesignApp| app.ui.dialog.as_ref().map(|d| d.id.clone()).unwrap_or_default();

    open_pdf_export(&mut app);
    let fields = &mut app.ui.dialog.as_mut().unwrap().fields;
    fields.insert("openPasswordOn".into(), json!(true));
    fields.insert("openPassword".into(), json!("sesame"));
    confirm(&mut app).unwrap();
    app.ui.dialog.as_mut().unwrap().fields.insert("openPasswordAgain".into(), json!("sesame"));
    confirm(&mut app).unwrap();
    assert_eq!(id(&app), ALERT);
    assert!(!serde_json::to_string(&app.ui.dialog).unwrap().contains("sesame"));

    // Cancel: the dialog as it was, and no second question about the passwords.
    super::cancel(&mut app);
    app.poll_link_open(&crate::test_window::context());
    assert_eq!((id(&app), app.ui.dialog.as_ref().unwrap().s("openPassword")), ("pdfExport".to_owned(), "sesame".to_owned()));
    confirm(&mut app).unwrap();
    assert_eq!(id(&app), ALERT);
    app.ui.dialog.as_mut().unwrap().fields.insert("action".into(), json!("continue"));
    confirm(&mut app).unwrap();
    app.settle_dialogs();
    app.session.wait_for_exports();
    let written = std::fs::read(&pdf).unwrap();
    assert!(written.windows(8).any(|w| w == b"/Encrypt"), "protected");
}

#[test]
fn a_pdf_preset_chosen_from_the_menu_asks_about_preflight_errors() {
    let dir = tempfile::tempdir().unwrap();
    let pdf = dir.path().join("out.pdf");
    let mut app = overset_app(&pdf);
    app.run("app.exportWithPreset", json!({"name": "Desktop Printing"})).unwrap();
    app.settle_dialogs();
    assert_eq!(app.ui.dialog.as_ref().map(|d| d.id.as_str()), Some(crate::preflight_output::ALERT));
    assert!(!pdf.exists());
}

/// A document with an overset frame, in an app whose save dialog answers `pdf`.
fn overset_app(pdf: &std::path::Path) -> DesignApp {
    let mut app = DesignApp::new(designcraft_engine::Session::new(), crate::Services::default());
    app.services.write = Some(Box::new(|path: &str, bytes: &[u8]| std::fs::write(path, bytes).map_err(|e| e.to_string())));
    app.run("file.new", json!({"pages": 1})).unwrap();
    let text = "Words that do not fit the frame. ".repeat(40);
    app.run("frame.create", json!({"rect": [72, 72, 200, 100], "content": "text", "text": text})).unwrap();
    let answer = pdf.to_path_buf();
    app.answer_dialogs(move |request| match request {
        craft_dialogs::Request::File(_) => craft_dialogs::Answer::Paths(vec![answer.clone()]),
        craft_dialogs::Request::Message(_) => craft_dialogs::Answer::Cancelled,
    });
    app
}
