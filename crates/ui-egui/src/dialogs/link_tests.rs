//! The warnings about missing or modified links: once when a document opens, and before output.

use super::*;
use crate::DesignApp;
use crate::app::link_open::LinkProblems;
use designcraft_engine::FindMissingLinks;
use egui_kittest::kittest::Queryable as _;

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
    let rows = app.session.execute("links.list", &json!({})).unwrap();
    assert_eq!(rows[0]["status"], "ok", "Update and Continue updates the link: {rows:?}");
    assert!(pdf.exists(), "and goes on to the save step and the export: {:?}", app.ui.status);
}

/// What an update warns about would vanish under the output's own status: Update and Continue stops at the output dialog
/// with it, and the next OK outputs.
#[test]
fn an_update_that_warns_is_read_before_anything_is_output() {
    let page = |width: u32| {
        let mut s = designcraft_engine::Session::new();
        s.execute("file.new", &json!({"width": width, "height": 100, "facingPages": false})).unwrap();
        let r = s.execute("file.exportPdf", &json!({})).unwrap();
        designcraft_engine::cmd::base64_decode(r["base64"].as_str().unwrap())
    };
    let dir = tempfile::tempdir().unwrap();
    let art = dir.path().join("page.pdf");
    std::fs::write(&art, page(200)).unwrap();
    let mut app = DesignApp::new(designcraft_engine::Session::new(), crate::Services::default());
    app.services.write = Some(Box::new(|path: &str, bytes: &[u8]| std::fs::write(path, bytes).map_err(|e| e.to_string())));
    let out = dir.path().join("out.pdf");
    let answer = out.clone();
    app.answer_dialogs(move |request| match request {
        craft_dialogs::Request::File(_) => craft_dialogs::Answer::Paths(vec![answer.clone()]),
        craft_dialogs::Request::Message(_) => craft_dialogs::Answer::Cancelled,
    });
    app.run("file.new", json!({})).unwrap();
    let placed = app.run("file.place", json!({"path": art.to_string_lossy()})).unwrap();
    // A choice of layers that the new version, which has none, can't keep.
    let item = designcraft_doc::ItemId(placed["id"].as_u64().unwrap());
    let doc = std::sync::Arc::make_mut(&mut app.session.doc_mut().unwrap().doc);
    doc.item_mut(item).unwrap().pdf_hidden_layers = vec!["Red".into()];
    std::fs::write(&art, page(1000)).unwrap();

    open_pdf_export(&mut app);
    confirm(&mut app).unwrap();
    let asked = app.ui.dialog.as_mut().unwrap();
    assert_eq!(asked.id, link_forms::OUTPUT);
    asked.fields.insert("action".into(), json!("update"));
    let told = confirm(&mut app).unwrap_err();
    app.settle_dialogs();
    assert!(told.contains("page.pdf") && told.contains("layers"), "{told}");
    assert_eq!((app.ui.status.as_str(), app.ui.dialog.as_ref().map(|d| d.id.as_str())), (told.as_str(), Some("pdfExport")));
    assert!(!out.exists());

    confirm(&mut app).unwrap();
    app.settle_dialogs();
    assert!(out.exists(), "{:?}", app.ui.status);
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

/// File Information of a linked file that isn't in memory opens at once and reads it away from the window's thread; a
/// file that has gone is answered with the engine's reason, and a dialog closed meanwhile gets nothing.
#[test]
fn file_information_reads_a_file_that_is_not_in_memory_after_it_opened() {
    let dir = tempfile::tempdir().unwrap();
    let (doc, image) = linked_document(dir.path());
    let app = opened(&doc, false);
    let asset = app.session.active().unwrap().doc.assets.values().find(|a| a.link.is_some()).unwrap().clone();
    let mut h = table_layout_kit::harness(app);
    let open = |h: &mut egui_kittest::Harness<'_, DesignApp>| {
        asset.data.evict();
        h.state_mut().run("links.fileInfo", json!({"asset": asset.id.0})).unwrap();
        let d = h.state().ui.dialog.as_ref().unwrap();
        assert!(d.id == link_file_info::ID && !d.fields.contains_key("groups") && !d.fields.contains_key("error"), "still reading");
    };
    let answered = |h: &mut egui_kittest::Harness<'_, DesignApp>| {
        for _ in 0..400 {
            table_layout_kit::steps(h, 1);
            let d = h.state().ui.dialog.as_ref().unwrap();
            if d.fields.contains_key("groups") || d.fields.contains_key("error") {
                table_layout_kit::steps(h, 2);
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        panic!("the file was never read");
    };
    open(&mut h);
    answered(&mut h);
    assert!(h.query_by_label("This file has no metadata.").is_some());

    open(&mut h);
    cancel(h.state_mut());
    table_layout_kit::steps(&mut h, 3);
    assert!(h.state().ui.dialog.is_none(), "closing it drops the read");

    std::fs::remove_file(&image).unwrap();
    open(&mut h);
    answered(&mut h);
    let d = h.state().ui.dialog.as_ref().unwrap();
    assert!(d.s("error").contains("the graphic has no data to read"), "{:?}", d.fields);
}

/// File Information's Copy acts a pass after its button is pressed: what control pressed or set goes to the control
/// clipboard, and what a person pressed to the system's, whatever input the pass that copies has.
#[test]
fn file_information_copies_to_the_clipboard_of_whoever_pressed_copy() {
    use egui_kittest::kittest::NodeT as _;
    type Window = egui_kittest::Harness<'static, DesignApp>;
    fn copy_button(h: &Window) -> egui::Pos2 {
        let button = h.query_all_by_label("Copy").find(|node| node.accesskit_node().role() == egui::accesskit::Role::Button);
        button.expect("the Copy button").rect().center()
    }
    fn control(h: &mut Window, method: &str, params: Value) {
        let (request, _reply) = crate::control::ControlRequest::new(method, params);
        let ctx = h.ctx.clone();
        let crate::control::Outcome::Done(reply) = crate::control::handle(h.state_mut(), &ctx, &request) else { panic!("{method} answers at once") };
        assert_eq!(reply["ok"], true, "{reply}");
    }
    /// The control clipboard's text, after which it holds a mark only.
    fn control_copy(h: &mut Window) -> Option<String> {
        let text = h.state().control_clipboard.text();
        control(h, "ui.clipboard.set", json!({"text": "untouched"}));
        text
    }
    fn press(h: &mut Window) {
        let pos = copy_button(h);
        table_layout_kit::event(h, egui::Event::PointerMoved(pos));
        for pressed in [true, false] {
            let button = egui::PointerButton::Primary;
            table_layout_kit::event(h, egui::Event::PointerButton { pos, button, pressed, modifiers: egui::Modifiers::NONE });
        }
    }

    let (clip, services) = crate::test_clipboard::fake_clipboard(Some("the person's copy"), None);
    let mut app = DesignApp::new(designcraft_engine::Session::new(), services);
    let groups = json!([{"title": "Description", "rows": [{"field": "Creator", "value": "Ana Ruiz"}]}]);
    app.ui.dialog = Some(Dialog::new(link_file_info::ID, json!({"name": "art.png", "groups": groups})));
    let mut h = table_layout_kit::harness(app);
    control_copy(&mut h);

    let at = copy_button(&h);
    control(&mut h, "ui.click", json!({"x": at.x, "y": at.y}));
    table_layout_kit::steps(&mut h, 8);
    assert!(control_copy(&mut h).is_some_and(|text| text.contains("Ana Ruiz")), "control's click copies to its own clipboard");
    control(&mut h, "ui.dialog.set", json!({"field": "copy", "value": true}));
    table_layout_kit::steps(&mut h, 3);
    assert!(control_copy(&mut h).is_some_and(|text| text.contains("Ana Ruiz")), "so does the field control sets");
    assert!(clip.borrow().written.is_empty(), "the system clipboard is untouched");

    press(&mut h);
    // Control moves the pointer in the pass that copies.
    control(&mut h, "ui.move", json!({"x": 5, "y": 5}));
    table_layout_kit::steps(&mut h, 4);
    assert_eq!(control_copy(&mut h).as_deref(), Some("untouched"), "a person's press leaves control's clipboard alone");
    assert_eq!(clip.borrow().written.len(), 1);
    assert!(clip.borrow().text.as_deref().is_some_and(|text| text.contains("Ana Ruiz")), "and copies to the system clipboard");

    control(&mut h, "ui.dialog.set", json!({"field": "copy", "value": true}));
    table_layout_kit::steps(&mut h, 3);
    assert_eq!(clip.borrow().written.len(), 1, "the person's press covers one copy, not control's next one");
}
