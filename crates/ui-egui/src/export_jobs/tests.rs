use designcraft_engine::cmd::{ExportStep, export_gate::Gate};
use serde_json::json;

use super::*;
use crate::Services;

fn app() -> DesignApp {
    let mut app = DesignApp::new(designcraft_engine::Session::new(), Services::default());
    app.run("file.new", json!({"pages": 2, "facingPages": false})).unwrap();
    app
}

fn request(params: Value) -> ExportRequest {
    let dialog = Dialog::new("pdfExport", json!({"openPassword": "sesame", "title": "Report"}));
    ExportRequest { command: "file.exportPdf", params, extension: "pdf", dialog: Some(dialog), files: None, done: None }
}

fn uid(app: &DesignApp) -> u64 {
    app.session.active().unwrap().uid
}

/// Quit with an export running waits for it once the user says so, and only then closes; the answer Don't Quit leaves
/// the export running.
#[test]
fn a_quit_waits_for_the_exports() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.pdf").to_string_lossy().into_owned();
    let ctx = egui::Context::default();
    let mut app = app();
    let gate = Gate::hold(&path, ExportStep::Preparing);
    let doc = uid(&app);
    app.start_export(request(json!({})), path.clone(), doc).unwrap();
    gate.reached();
    app.poll_exports(&ctx);

    assert!(app.hold_quit_for_exports(&ctx));
    crate::dialogs::cancel(&mut app);
    app.poll_exports(&ctx);
    assert!(!app.exports.holds_quit() && app.session.exporting(None), "Don't Quit");

    assert!(app.hold_quit_for_exports(&ctx));
    crate::dialogs::confirm(&mut app).unwrap();
    app.poll_exports(&ctx);
    assert!(app.exports.holds_quit() && !app.quit_requested, "still exporting");
    drop(gate);
    app.session.wait_for_exports();
    app.poll_exports(&ctx);
    assert!(app.quit_requested && !app.exports.holds_quit());
    assert!(!app.hold_quit_for_exports(&ctx), "nothing holds the quit now");
    assert!(std::path::Path::new(&path).exists());
}

/// A quit that waited for the files doesn't go on when one failed: it stops and shows why. After Cancel Exports and Quit
/// nobody waits for a file.
#[test]
fn a_quit_that_waited_stops_for_a_failed_export() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("missing").join("a.pdf").to_string_lossy().into_owned();
    let ctx = egui::Context::default();
    for cancel in [false, true] {
        let mut app = app();
        let gate = Gate::hold(&path, ExportStep::Preparing);
        let doc = uid(&app);
        app.start_export(request(json!({})), path.clone(), doc).unwrap();
        gate.reached();
        assert!(app.hold_quit_for_exports(&ctx));
        app.ui.dialog.as_mut().unwrap().fields.insert("cancelExports".into(), json!(cancel));
        crate::dialogs::confirm(&mut app).unwrap();
        drop(gate);
        app.session.wait_for_exports();
        assert!(cancel || app.hold_quit_for_exports(&ctx), "closing the window again doesn't get past it");
        app.poll_exports(&ctx);
        assert_eq!(app.quit_requested, cancel);
        assert!(!app.exports.holds_quit());
        assert_eq!(app.ui.dialog.as_ref().is_some_and(|d| d.id == crate::dialogs::export::DETAILS), !cancel);
    }
}

/// Closing a document asks when it is the one exported, not when another is.
#[test]
fn closing_an_exporting_document_asks_first() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.pdf").to_string_lossy().into_owned();
    let mut app = app();
    let exporting = uid(&app);
    let gate = Gate::hold(&path, ExportStep::Preparing);
    app.start_export(request(json!({})), path.clone(), exporting).unwrap();
    gate.reached();
    app.run("file.new", json!({})).unwrap();
    crate::menus::close_document(&mut app, None);
    assert!(app.ui.dialog.is_none() && app.session.documents().len() == 1, "another document closes unasked");

    crate::menus::close_document(&mut app, None);
    assert_eq!(app.session.documents().len(), 1, "it asks");
    app.ui.dialog.as_mut().unwrap().fields.insert("cancelExport".into(), json!(true));
    crate::dialogs::confirm(&mut app).unwrap();
    assert!(app.session.documents().is_empty());
    drop(gate);
    app.session.wait_for_exports();
    assert!(!std::path::Path::new(&path).exists());
}

/// A failed export can be run again. Its passwords are gone with the job: it opens its options instead, without them.
#[test]
fn a_failed_export_keeps_its_options_but_no_password() {
    let ctx = egui::Context::default();
    let mut app = app();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("missing").join("a.pdf").to_string_lossy().into_owned();
    let doc = uid(&app);
    // The folder doesn't exist: the export fails when it writes.
    let run = |app: &mut DesignApp, params: Value| {
        let job = app.start_export(request(params), path.clone(), doc).unwrap()["job"].as_u64().unwrap();
        app.session.wait_for_exports();
        app.poll_exports(&ctx);
        let info = app.session.export_job(job).unwrap();
        assert!(info.state == JobState::Failed && info.hints == ["folder"], "{info:?}");
        job
    };
    let plain = run(&mut app, json!({}));
    std::fs::create_dir(dir.path().join("missing")).unwrap();
    command(&mut app, "app.exportRetry", &json!({"id": plain})).unwrap();
    app.session.wait_for_exports();
    assert!(std::path::Path::new(&path).exists());
    assert!(app.session.export_job(plain).is_none(), "the failed row makes way for the new one");

    app.exports.failed.push(FailedRun::of(&Run {
        id: 99,
        request: request(json!({"openPassword": "sesame"})),
        path,
        document: doc,
        files: Vec::new(),
    }));
    let kept = &app.exports.failed[0];
    assert!(kept.locked && !kept.request.params.to_string().contains("sesame"));
    let dialog = kept.request.dialog.as_ref().unwrap();
    assert!(!dialog.fields.contains_key("openPassword") && dialog.fields["title"] == "Report");
}

/// Try Again of a failed PDF export asks about preflight errors first; not going on leaves the failed export as it was.
#[test]
fn trying_a_failed_pdf_export_again_is_preflighted() {
    let ctx = egui::Context::default();
    let mut app = app();
    let text = "Words that do not fit the frame. ".repeat(40);
    app.run("frame.create", json!({"rect": [72, 72, 200, 100], "content": "text", "text": text})).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("missing").join("a.pdf").to_string_lossy().into_owned();
    let doc = uid(&app);
    let failed = app.start_export(request(json!({})), path.clone(), doc).unwrap()["job"].as_u64().unwrap();
    app.session.wait_for_exports();
    app.poll_exports(&ctx);
    app.ui.dialog = None;
    std::fs::create_dir(dir.path().join("missing")).unwrap();
    let asked = |app: &DesignApp| app.ui.dialog.as_ref().is_some_and(|d| d.id == crate::preflight_output::ALERT);

    command(&mut app, "app.exportRetry", &json!({"id": failed})).unwrap();
    assert!(asked(&app) && !std::path::Path::new(&path).exists());
    crate::dialogs::cancel(&mut app);
    app.poll_link_open(&ctx);
    assert!(app.ui.dialog.is_none() && app.session.export_job(failed).is_some());

    command(&mut app, "app.exportRetry", &json!({"id": failed})).unwrap();
    assert!(asked(&app));
    app.ui.dialog.as_mut().unwrap().fields.insert("action".into(), json!("continue"));
    crate::dialogs::confirm(&mut app).unwrap();
    app.settle_dialogs();
    app.session.wait_for_exports();
    assert!(std::path::Path::new(&path).exists() && app.session.export_job(failed).is_none());
}

/// A failed export run again after its flattener preset was renamed asks for it by the new name, in its options too.
#[test]
fn a_failed_export_follows_a_renamed_flattener_preset() {
    let mut app = app();
    app.run("preset.save", json!({"kind": "flattener", "name": "Client A", "settings": {}})).unwrap();
    let mut request = request(json!({"flatten": "Client A"}));
    request.dialog = Some(Dialog::new("pdfExport", json!({"flatten": "Client A"})));
    let document = uid(&app);
    app.exports.failed.push(FailedRun::of(&Run { id: 99, request, path: "a.pdf".into(), document, files: Vec::new() }));
    app.run("preset.rename", json!({"kind": "flattener", "name": "Client A", "newName": "Client B"})).unwrap();
    let kept = &app.exports.failed[0].request;
    assert_eq!((&kept.params["flatten"], kept.dialog.as_ref().unwrap().s("flatten").as_str()), (&json!("Client B"), "Client B"));
}

/// The remembered name is one for all formats: a PDF takes it as it was given, but not another format's file.
#[test]
fn a_pdf_is_not_proposed_under_the_name_of_another_formats_file() {
    let mut app = app();
    app.ui.export_use_doc_name = false;
    for (given, proposed) in [("Draft.idml", "Draft.pdf"), ("Draft.JPG", "Draft.pdf"), ("Report v1.2", "Report v1.2"), ("Final.pdf", "Final.pdf")] {
        app.remember_pdf_export_name(given);
        assert_eq!(app.export_file_name("pdf").as_deref(), Some(proposed), "{given}");
    }
}

/// The dialog that started an export learns how it ended also when a script dismissed the job before the next frame.
#[test]
fn a_dismissed_export_still_tells_its_dialog() {
    fn done(app: &mut DesignApp, ended: ExportDone) {
        let end = match ended.end {
            ExportEnd::Written(result) => format!("written {}", result["path"].as_str().unwrap_or_default()),
            ExportEnd::Failed(_) => "failed".into(),
            _ => "other".into(),
        };
        app.ui.dialog = Some(Dialog::new("alert", json!({"end": end})));
    }
    let ctx = egui::Context::default();
    let dir = tempfile::tempdir().unwrap();
    let mut app = app();
    let doc = uid(&app);
    for (path, expected) in [(dir.path().join("a.pdf"), "written"), (dir.path().join("missing").join("a.pdf"), "failed")] {
        let path = path.to_string_lossy().into_owned();
        let request = ExportRequest { done: Some(done), ..request(json!({})) };
        let job = app.start_export(request, path.clone(), doc).unwrap()["job"].clone();
        app.session.wait_for_exports();
        app.session.execute("file.export.dismiss", &json!({"id": job})).unwrap();
        app.poll_exports(&ctx);
        let end = app.ui.dialog.take().expect("`done` ran").s("end");
        assert!(end.starts_with(expected) && (expected == "failed" || end.contains(&path)), "{end}");
        assert!(app.exports.failed.is_empty(), "a row that is gone can't be tried again");
        app.poll_exports(&ctx);
        assert!(app.ui.dialog.is_none(), "it ran once");
    }
}

/// Choose Another Folder asks about each file of an image export that is there already: its save dialog asked about the
/// name typed only, which is none of them. The failed row stays while the answer is No.
#[test]
fn choosing_another_folder_asks_before_replacing() {
    use craft_dialogs::{Answer, MessageResult, Request};
    let ctx = egui::Context::default();
    let dir = tempfile::tempdir().unwrap();
    let mut app = app();
    let doc = uid(&app);
    let request = ExportRequest {
        command: "file.exportPng",
        params: json!({"pages": "1-2", "ppi": 72}),
        extension: "png",
        dialog: None,
        files: Some(|app, p| designcraft_engine::cmd::image_files(&app.session, "file.exportPng", p).unwrap()),
        done: None,
    };
    let to = dir.path().join("missing").join("page.png").to_string_lossy().into_owned();
    let failed = app.start_export(request, to, doc).unwrap()["job"].as_u64().unwrap();
    app.session.wait_for_exports();
    app.poll_exports(&ctx);
    assert_eq!(app.session.export_job(failed).unwrap().state, JobState::Failed);

    let chosen = dir.path().join("page.png");
    let params = json!({"pages": "1-2", "ppi": 72, "path": chosen});
    let first = designcraft_engine::cmd::image_files(&app.session, "file.exportPng", &params).unwrap().remove(0);
    assert_ne!(std::path::Path::new(&first), chosen, "the files have numbers");
    std::fs::write(&first, b"mine").unwrap();
    for (answer, replaced) in [(MessageResult::No, false), (MessageResult::Yes, true)] {
        let path = chosen.clone();
        app.answer_dialogs(move |asked| match asked {
            Request::Message(_) => Answer::Message(answer.clone()),
            Request::File(_) => Answer::Saved { path: path.clone(), filter: None },
        });
        command(&mut app, "app.exportElsewhere", &json!({"id": failed})).unwrap();
        app.settle_dialogs();
        app.session.wait_for_exports();
        assert_eq!(std::fs::read(&first).unwrap() != b"mine", replaced);
        assert_eq!(app.session.export_job(failed).is_none(), replaced);
    }
}

/// Nobody was asked about a file that came to the export's place after it had started: it stays.
#[test]
fn an_export_from_the_window_leaves_a_file_it_did_not_ask_about() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.pdf").to_string_lossy().into_owned();
    let mut app = app();
    let gate = Gate::hold(&path, ExportStep::Preparing);
    let id = app.export_to(request(json!({})), path.clone()).unwrap()["job"].as_u64().unwrap();
    gate.reached();
    std::fs::write(&path, b"mine").unwrap();
    drop(gate);
    app.session.wait_for_exports();
    assert_eq!(app.session.export_job(id).unwrap().state, JobState::Failed);
    assert_eq!(std::fs::read(&path).unwrap(), b"mine");
}

/// A foreground export goes on under any dialog that takes the place of its progress, which comes back afterwards;
/// closing the progress dialog itself cancels.
#[test]
fn only_closing_its_progress_cancels_a_foreground_export() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.pdf").to_string_lossy().into_owned();
    let ctx = egui::Context::default();
    let mut app = app();
    app.session.prefs.export_in_background = false;
    let gate = Gate::hold(&path, ExportStep::Preparing);
    let doc = uid(&app);
    // A dialog that shows a choice before OK.
    let opened = std::mem::replace(&mut app.ui.language, "de".into());
    app.ui.dialog = Some(Dialog::new("preferences", json!({"openedLanguage": opened})));
    let id = app.start_export(request(json!({})), path.clone(), doc).unwrap()["job"].as_u64().unwrap();
    assert_eq!(app.ui.language, opened, "the dialog in its way was cancelled, not dropped");
    gate.reached();
    let cancelling = |app: &DesignApp| app.session.export_job(id).unwrap().cancelling;
    let shown = |app: &DesignApp| app.ui.dialog.as_ref().unwrap().id.clone();

    assert!(app.hold_quit_for_exports(&ctx));
    let question = shown(&app);
    app.poll_exports(&ctx);
    assert!(!cancelling(&app) && shown(&app) == question, "nothing was answered yet");
    crate::dialogs::cancel(&mut app);
    app.poll_exports(&ctx);
    assert!(!cancelling(&app) && shown(&app) == crate::dialogs::export::PROGRESS, "Don't Quit");
    app.run("app.keyboardShortcuts", json!({})).unwrap();
    app.poll_exports(&ctx);
    assert!(!cancelling(&app), "another dialog");
    crate::dialogs::cancel(&mut app);
    app.poll_exports(&ctx);

    crate::dialogs::cancel(&mut app);
    assert!(cancelling(&app));
    drop(gate);
    app.session.wait_for_exports();
    app.poll_exports(&ctx);
    assert!(app.ui.dialog.is_none() && !std::path::Path::new(&path).exists());
}
