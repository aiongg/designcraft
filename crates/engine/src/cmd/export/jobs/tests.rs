//! Based on the tests of #2990; jobs are held at a step with [`gate`], never by timing.

use std::path::Path;

use serde_json::{Value, json};

use super::*;

fn session_with_pages(pages: u32) -> Session {
    let mut s = Session::new();
    s.execute("file.new", &json!({"pages": pages, "facingPages": false, "width": 200, "height": 200})).unwrap();
    s
}

fn file(dir: &tempfile::TempDir, name: &str) -> String {
    dir.path().join(name).to_string_lossy().into_owned()
}

fn names(dir: &tempfile::TempDir) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
    names.sort();
    names
}

fn queue(s: &mut Session, format: &str, path: &str) -> u64 {
    s.execute("file.export", &json!({"format": format, "path": path, "background": true})).unwrap()["job"].as_u64().unwrap()
}

/// Queues `run` in place of an export command.
fn queue_run(s: &mut Session, path: &str, run: crate::cmd::Run) -> u64 {
    let html = crate::cmd::find_command("file.exportHtml").unwrap();
    let spec = CommandSpec { run, ..*html };
    start(s, &spec, &json!({"path": path, "background": true})).unwrap()["job"].as_u64().unwrap()
}

fn state(s: &Session, id: u64) -> JobState {
    s.export_job(id).unwrap().state
}

/// A cancelled job leaves the file that was there and no other, whether it was running or still
/// queued, and the queue goes on in order.
#[test]
fn a_cancelled_export_writes_nothing_and_the_next_one_runs() {
    let dir = tempfile::tempdir().unwrap();
    let (old, never, next) = (file(&dir, "old.pdf"), file(&dir, "never.pdf"), file(&dir, "next.pdf"));
    std::fs::write(&old, b"as it was").unwrap();
    let mut s = session_with_pages(3);
    let gate = gate::Gate::hold(&old, Step::Page { number: 2, of: 3 });
    let running = queue(&mut s, "pdf", &old);
    let queued = queue(&mut s, "pdf", &never);
    let last = queue(&mut s, "pdf", &next);
    gate.reached();
    assert_eq!((state(&s, running), state(&s, queued), state(&s, last)), (JobState::Running, JobState::Queued, JobState::Queued));
    assert_eq!(s.export_job(running).unwrap().progress.done, 1, "one page is written, the second is next");
    assert!(s.execute("file.export.dismiss", &json!({"id": running})).is_err());
    for id in [running, queued] {
        s.execute("file.export.cancel", &json!({"id": id})).unwrap();
    }
    assert_eq!(state(&s, queued), JobState::Cancelled, "a queued job ends at once");
    drop(gate);
    s.wait_for_exports();
    assert_eq!((state(&s, running), state(&s, last)), (JobState::Cancelled, JobState::Done));
    assert_eq!(std::fs::read(&old).unwrap(), b"as it was");
    assert_eq!(names(&dir), ["next.pdf", "old.pdf"], "no temporary file either");
    let e = s.execute("file.export.cancel", &json!({"id": last})).unwrap_err().to_string();
    assert!(e.contains("is finished"), "{e}");
    s.execute("file.export.dismiss", &json!({"ids": [running, queued, last]})).unwrap();
    assert!(s.export_jobs().is_empty());
}

/// Once files are being put in place a cancel is refused; one that was accepted before prevents it.
#[test]
fn a_cancel_and_the_start_of_saving_cannot_both_win() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = session_with_pages(1);
    let id = queue(&mut s, "pdf", &file(&dir, "a.pdf"));
    s.wait_for_exports();
    let shared = s.export_jobs.find(id).unwrap().clone();
    shared.lock().state = JobState::Running;
    assert!(shared.start_saving());
    assert!(!s.export_jobs.cancel_shared(&shared));
    shared.lock().state = JobState::Running;
    assert!(s.export_jobs.cancel_shared(&shared));
    assert!(!shared.start_saving());
}

/// A cancel that was accepted is how the job ends, also when the export had a question or an error to come back with.
#[test]
fn an_accepted_cancel_is_how_the_job_ends() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = session_with_pages(1);
    let path = file(&dir, "a.html");
    let ends: [crate::cmd::Run; 2] = [
        |_, _| {
            let _ = step(Step::Finishing);
            Ok(json!({"needsDecision": true}))
        },
        |_, _| {
            let _ = step(Step::Finishing);
            Err(EngineError::Other("unreadable image".into()))
        },
    ];
    for run in ends {
        let gate = gate::Gate::hold(&path, Step::Finishing);
        let id = queue_run(&mut s, &path, run);
        gate.reached();
        s.execute("file.export.cancel", &json!({"id": id})).unwrap();
        drop(gate);
        s.wait_for_exports();
        let job = s.export_job(id).unwrap();
        assert_eq!((job.state, job.needs_decision, job.error), (JobState::Cancelled, false, None));
    }
}

/// The file holds the document as it was when the export started: later edits, and closing the
/// document, don't reach it, and the export changes nothing in the document.
#[test]
fn an_export_is_of_the_document_as_it_was() {
    let dir = tempfile::tempdir().unwrap();
    let path = file(&dir, "a.pdf");
    let mut s = session_with_pages(3);
    let gate = gate::Gate::hold(&path, Step::Preparing);
    let id = queue(&mut s, "pdf", &path);
    gate.reached();
    let doc = s.doc().unwrap().doc.clone();
    s.execute("layout.pages.delete", &json!({"pages": [1]})).unwrap();
    assert!(s.doc().unwrap().doc.page_count() < doc.page_count(), "the document can be edited meanwhile");
    s.execute("edit.undo", &json!({})).unwrap();
    s.execute("layout.pages.delete", &json!({"pages": [1]})).unwrap();
    s.execute("file.close", &json!({})).unwrap();
    drop(gate);
    s.wait_for_exports();
    let job = s.export_job(id).unwrap();
    assert_eq!((job.state, job.result.unwrap()["pages"].as_u64()), (JobState::Done, Some(3)));
}

/// An export and an open document never share a file: a job doesn't replace the file of a document
/// opened or saved there while it runs, and once it is to write a file, none is opened or saved
/// there.
#[test]
fn an_export_never_replaces_an_open_documents_file() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = session_with_pages(1);
    let hold = file(&dir, "hold.pdf");
    let gate = gate::Gate::hold(&hold, Step::Preparing);
    queue(&mut s, "pdf", &hold);
    // Its path is known from the start, though it is still queued.
    let waiting = file(&dir, "waiting.idml");
    queue(&mut s, "idml", &waiting);
    let e = s.execute("file.saveAs", &json!({"path": waiting, "allowLoss": true})).unwrap_err().to_string();
    assert!(e.contains("an export is writing this file"), "{e}");
    // The second file of a job is known only when it is made; by then a document is there.
    let late = queue_run(&mut s, &file(&dir, "first.html"), |_, p| {
        let first = Path::new(p["path"].as_str().unwrap());
        for name in ["first.html", "second.designcraft"] {
            crate::io::write_file(first.with_file_name(name), b"export").map_err(EngineError::Other)?;
        }
        Ok(json!({}))
    });
    let own = file(&dir, "second.designcraft");
    s.execute("file.saveAs", &json!({"path": own})).unwrap();
    let saved = std::fs::read(&own).unwrap();
    drop(gate);
    s.wait_for_exports();
    let job = s.export_job(late).unwrap();
    assert!(job.state == JobState::Failed && job.error.as_deref().is_some_and(|e| e.contains("is open")), "{job:?}");
    assert!(std::fs::read(&own).unwrap() == saved);
    assert!(!Path::new(&file(&dir, "first.html")).exists());
    // Finished jobs hold no file.
    s.execute("file.saveAs", &json!({"path": waiting, "allowLoss": true})).unwrap();
}

/// Every way to open a document asks: Open Recent names its file by a number. The refusal leaves the undo steps of the
/// commands after it whole.
#[test]
fn no_command_opens_a_file_an_export_is_to_write() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = session_with_pages(1);
    s.prefs.save_format = crate::SaveFormat::Idml;
    let shared = file(&dir, "shared.idml");
    s.execute("file.saveACopy", &json!({"path": shared, "allowLoss": true})).unwrap();
    s.prefs.recent_files = vec![shared.clone()];
    let hold = file(&dir, "hold.pdf");
    let gate = gate::Gate::hold(&hold, Step::Preparing);
    queue(&mut s, "pdf", &hold);
    gate.reached();
    queue(&mut s, "idml", &shared);
    for (id, params) in [("file.open", json!({"path": shared})), ("file.openIdml", json!({"path": shared})), ("file.openRecent", json!({"index": 0}))]
    {
        let e = s.execute(id, &params).unwrap_err().to_string();
        assert!(e.contains("an export is writing this file"), "{id}: {e}");
    }
    let undo = |s: &Session| s.doc().unwrap().history.undo.len();
    let before = undo(&s);
    s.execute("frame.create", &json!({"rect": [20, 20, 180, 180]})).unwrap();
    assert_eq!(undo(&s), before + 1);
    drop(gate);
    s.wait_for_exports();
}

/// However many exports follow, one that failed is there to be found; the others make way.
#[test]
fn a_failure_is_remembered_until_it_is_dismissed() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = session_with_pages(1);
    let path = file(&dir, "a.html");
    let failed = queue_run(&mut s, &path, |_, _| Err(EngineError::Other("unreadable image".into())));
    let fine = queue_run(&mut s, &path, |_, _| Ok(json!({})));
    for _ in 0..=MAX_FINISHED {
        s.wait_for_exports();
        queue_run(&mut s, &path, |_, _| Ok(json!({})));
    }
    assert!(s.export_job(failed).is_some() && s.export_job(fine).is_none());
    s.wait_for_exports();
    s.execute("file.export.dismiss", &json!({"id": failed})).unwrap();
}

/// A user preset named in a queued export is read when the export starts, not when its turn comes.
#[test]
fn a_waiting_export_keeps_the_presets_it_started_with() {
    use crate::presets::{Source, kind};
    let dir = tempfile::tempdir().unwrap();
    let mut s = session_with_pages(1);
    let presets = kind("document").unwrap();
    let settings = presets.list(&s, true).into_iter().find_map(|p| p.settings).unwrap();
    presets.save(&mut s, "test", "Mine", &settings, false, Default::default()).unwrap();
    // As stored: saving names the document after its preset.
    let settings = presets.get(&s, "test", "Mine", Some(Source::User)).unwrap().settings.unwrap();
    let hold = file(&dir, "hold.pdf");
    let gate = gate::Gate::hold(&hold, Step::Preparing);
    queue(&mut s, "pdf", &hold);
    let waiting = queue_run(&mut s, &file(&dir, "a.html"), |s, _| {
        kind("document").unwrap().get(s, "test", "Mine", Some(Source::User)).map(|p| json!({"preset": p.settings}))
    });
    presets.delete(&mut s, "test", &["Mine".into()], Source::User).unwrap();
    drop(gate);
    s.wait_for_exports();
    let job = s.export_job(waiting).unwrap();
    assert_eq!((job.state, &job.result.unwrap()["preset"]), (JobState::Done, &settings), "{:?}", job.error);
}

/// Files appear together, once the whole export has succeeded. A failure or a panic leaves none, also one while they are
/// put in place, and the queue goes on.
#[test]
fn a_failed_export_leaves_no_files() {
    fn two(_: &mut Session, p: &Value) -> Result<Value> {
        let path = Path::new(p["path"].as_str().unwrap());
        for name in ["one.html", "two.html"] {
            let file = path.with_file_name(name);
            let before = std::fs::read(&file).ok();
            crate::io::write_file(&file, b"new").map_err(EngineError::Other)?;
            assert_eq!(std::fs::read(&file).ok(), before, "kept aside while the export runs");
        }
        Ok(json!({"files": [{"bytes": 3}, {"bytes": 3}]}))
    }
    let dir = tempfile::tempdir().unwrap();
    let path = file(&dir, "x.html");
    let mut s = session_with_pages(1);
    let failing = queue_run(&mut s, &path, |s, p| {
        step_named(Step::Page { number: 7, of: 9 }, "xi")?;
        two(s, p)?;
        blame(ExportErrorKind::Image, Some("photo.jpg"));
        Err(EngineError::Other("unreadable image".into()))
    });
    let after_the_pages = queue_run(&mut s, &path, |_, _| {
        step(Step::Page { number: 9, of: 9 })?;
        step(Step::Finishing)?;
        Err(EngineError::Other("a check of the whole file".into()))
    });
    let panicking = queue_run(&mut s, &path, |s, p| {
        two(s, p)?;
        panic!("a bug in a writer")
    });
    s.wait_for_exports();
    let job = s.export_job(failing).unwrap();
    assert_eq!((job.state, job.failed_page, job.failed_item.as_deref()), (JobState::Failed, Some(7), Some("photo.jpg")));
    assert_eq!(job.failed_page_name.as_deref(), Some("xi"));
    assert!(job.hints.contains(&"images"), "{:?}", job.hints);
    let job = s.export_job(after_the_pages).unwrap();
    assert_eq!((job.state, job.failed_page), (JobState::Failed, None), "the last page is not to blame");
    let job = s.export_job(panicking).unwrap();
    assert!(job.state == JobState::Failed && job.error.as_deref().is_some_and(|e| e.contains("a bug in a writer")), "{job:?}");
    assert!(names(&dir).is_empty(), "{:?}", names(&dir));

    let fine = queue_run(&mut s, &path, two);
    s.wait_for_exports();
    assert_eq!((state(&s, fine), s.export_job(fine).unwrap().bytes), (JobState::Done, Some(6)));
    assert_eq!(names(&dir), ["one.html", "two.html"]);

    // A folder in the second file's place: the first one stays as it was too.
    std::fs::write(dir.path().join("one.html"), b"as it was").unwrap();
    std::fs::remove_file(dir.path().join("two.html")).unwrap();
    std::fs::create_dir(dir.path().join("two.html")).unwrap();
    let blocked = queue_run(&mut s, &path, two);
    s.wait_for_exports();
    let job = s.export_job(blocked).unwrap();
    assert!(job.state == JobState::Failed && job.error.as_deref().is_some_and(|e| e.contains("two.html")), "{job:?}");
    assert_eq!(job.hints, ["folder"]);
    assert_eq!(std::fs::read(dir.path().join("one.html")).unwrap(), b"as it was");
    assert_eq!(names(&dir), ["one.html", "two.html"], "nothing else is left");
}

/// An export told which files it may replace leaves one that came there while it ran, and all others with it.
#[test]
fn a_file_that_appears_during_the_export_is_not_replaced_unasked() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = session_with_pages(2);
    let path = file(&dir, "page.png");
    let export = json!({"format": "png", "path": path, "options": {"ppi": 72}});
    s.execute("file.export", &export).unwrap();
    let written = names(&dir);
    let [first, second] = written.as_slice() else { panic!("{written:?}") };
    let (first, second) = (file(&dir, first), file(&dir, second));
    for (overwrite, done) in [(json!([first]), false), (json!(false), false), (json!([first, second]), true), (Value::Null, true)] {
        std::fs::write(&first, b"old").unwrap();
        std::fs::remove_file(&second).unwrap();
        let gate = gate::Gate::hold(&path, Step::Preparing);
        let mut params = export.clone();
        params["background"] = json!(true);
        params["overwrite"] = overwrite.clone();
        let id = s.execute("file.export", &params).unwrap()["job"].as_u64().unwrap();
        gate.reached();
        std::fs::write(&second, b"mine").unwrap();
        drop(gate);
        s.wait_for_exports();
        assert_eq!(state(&s, id) == JobState::Done, done, "{overwrite}");
        assert_eq!(std::fs::read(&first).unwrap() == b"old", !done, "{overwrite}");
        assert_eq!(std::fs::read(&second).unwrap() == b"mine", !done, "{overwrite}");
    }
}

/// Switching the window's colours while an export runs changes neither the file nor, the other way
/// round, the window's colours. Flattened content is drawn with the colours of the thread it is on.
#[test]
fn an_export_keeps_the_colours_it_started_with() {
    use designcraft_color::cms;
    let _lock = crate::colormgmt::lock_settings();
    cms::set_working(&cms::ColorSettings::default()).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let mut s = session_with_pages(1);
    s.execute("frame.create", &json!({"rect": [20, 20, 180, 180]})).unwrap();
    s.execute("object.fill", &json!({"swatch": "C=100 M=0 Y=0 K=0"})).unwrap();
    s.execute("object.opacity", &json!({"opacity": 0.5})).unwrap();
    let options = json!({"flatten": "low", "created": 0});
    let written = |s: &mut Session, name: &str| {
        let path = file(&dir, name);
        s.execute("file.export", &json!({"format": "pdf", "path": path, "options": options})).unwrap();
        std::fs::read(path).unwrap()
    };
    let before = written(&mut s, "before.pdf");

    let path = file(&dir, "job.pdf");
    let gate = gate::Gate::hold(&path, Step::Preparing);
    s.execute("file.export", &json!({"format": "pdf", "path": path, "options": options, "background": true})).unwrap();
    gate.reached();
    cms::set_working(&cms::ColorSettings { rgb: cms::ADOBE_RGB.into(), cmyk: cms::DEVICE_CMYK.into(), ..Default::default() }).unwrap();
    s.sync_color();
    let window = cms::active_settings();
    drop(gate);
    s.wait_for_exports();
    assert!(std::fs::read(&path).unwrap() == before, "the job wrote the colours of the settings it started with");
    assert_eq!(cms::active_settings(), window, "the job left the window's settings alone");
    assert!(written(&mut s, "after.pdf") != before, "the new settings do change this document's export");
}

#[test]
fn exports_that_cannot_run_are_refused_before_they_are_queued() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = session_with_pages(1);
    let refused = |s: &mut Session, params: Value, why: &str| {
        let e = s.execute("file.export", &params).unwrap_err().to_string();
        assert!(e.contains(why), "{params}: {e}");
    };
    refused(&mut s, json!({"format": "xyz"}), "formats are pdf, pdfInteractive");
    refused(&mut s, json!({"format": "pdf", "path": file(&dir, "a.png")}), ".pdf");
    refused(&mut s, json!({"format": "pdf", "background": true}), "needs a `path`");
    refused(&mut s, json!({"format": "pdf", "options": {"path": "a.pdf"}}), "beside `options`");
    let own = file(&dir, "own.idml");
    s.execute("file.saveAs", &json!({"path": own, "allowLoss": true})).unwrap();
    refused(&mut s, json!({"format": "idml", "path": own, "background": true}), "is open");
    s.begin_interaction("Drag").unwrap();
    refused(&mut s, json!({"format": "pdf", "path": file(&dir, "a.pdf"), "background": true}), "finish the gesture");
    s.cancel_interaction();
    assert!(s.export_jobs().is_empty());
    assert_eq!(names(&dir), ["own.idml"]);
}
