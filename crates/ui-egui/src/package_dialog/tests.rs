use std::path::Path;
use std::sync::mpsc::{Sender, channel};
use std::time::{Duration, Instant};

use designcraft_engine::cmd::PACKAGE_CANCELLED;

use super::*;
use crate::app::file_dialogs::testing::answer_with;

/// A small picture, whose size tells it from others.
fn png(width: usize) -> Vec<u8> {
    let pixels = [30, 90, 180, 255].repeat(width * 3);
    designcraft_render::Rendered { width: width as u32, height: 3, pixels }.to_png()
}

/// An unsaved document with a text frame and an image whose file has gone, in a temporary folder.
fn app_with_missing_link(dir: &Path) -> DesignApp {
    let mut app = DesignApp::new(designcraft_engine::Session::new(), crate::Services::default());
    app.run("file.new", json!({"title": "Packed"})).unwrap();
    app.run("frame.create", json!({"rect": [36, 36, 300, 200], "content": "text", "text": "Hello"})).unwrap();
    let img = dir.join("gone.png");
    std::fs::write(&img, png(4)).unwrap();
    app.run("file.place", json!({"path": img.to_string_lossy(), "x": 40, "y": 260, "width": 40})).unwrap();
    std::fs::remove_file(&img).unwrap();
    app
}

/// The document `Annual`, saved in a folder of its own in `dir`.
fn saved_app(dir: &Path) -> DesignApp {
    let mut app = DesignApp::new(designcraft_engine::Session::new(), crate::Services::default());
    app.run("file.new", json!({"title": "Yearly report"})).unwrap();
    app.run("frame.create", json!({"rect": [36, 36, 300, 200], "content": "text", "text": "Hello"})).unwrap();
    std::fs::create_dir(dir.join("work")).unwrap();
    app.run("file.saveAs", json!({"path": dir.join("work/Annual.designcraft")})).unwrap();
    app
}

/// Goes from the Package dialog to Package Publication, with `location` for where the package goes.
fn to_publication(app: &mut DesignApp, location: &Path) {
    open(app).unwrap();
    crate::dialogs::confirm(app).unwrap();
    let d = app.ui.dialog.as_mut().unwrap();
    assert_eq!(d.id, PUBLICATION);
    d.fields.insert("location".into(), json!(location));
}

/// The open dialog's id and message.
fn shown(app: &DesignApp) -> (String, String) {
    app.ui.dialog.as_ref().map(|d| (d.id.clone(), d.s("status"))).unwrap_or_default()
}

fn names(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
    names.sort();
    names
}

/// Presses Package on Package Publication, and holds the package on its thread until the sender answers or goes.
fn package_held(app: &mut DesignApp) -> Sender<()> {
    let (go, gate) = channel();
    app.package.gate = Some(gate);
    crate::dialogs::confirm(app).unwrap();
    poll(app);
    assert_eq!(shown(app).0, PROGRESS);
    go
}

/// Runs the frames until the package has ended.
fn wait(app: &mut DesignApp) {
    let start = Instant::now();
    while running(app) {
        assert!(start.elapsed() < Duration::from_secs(60), "the package ends");
        std::thread::sleep(Duration::from_millis(2));
        poll(app);
    }
}

/// The Package dialog is there before its lists are read. They go to the dialog that asked for them, for its own document
/// only, and a dialog that is closed stops its reading.
#[test]
fn the_lists_are_read_beside_the_dialog() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = saved_app(dir.path());
    let open_held = |app: &mut DesignApp| -> Sender<()> {
        let (go, gate) = channel();
        app.package.read_gate = Some(gate);
        open(app).unwrap();
        poll(app);
        let d = app.ui.dialog.as_ref().unwrap();
        assert!(d.id == ID && !lists::is_read(d) && reading_words(app, d).is_some());
        go
    };
    let read = |app: &mut DesignApp, go: Sender<()>| {
        drop(go);
        let start = Instant::now();
        while app.package.reading.is_some() {
            assert!(start.elapsed() < Duration::from_secs(60), "the lists are read");
            std::thread::sleep(Duration::from_millis(2));
            poll(app);
        }
    };
    let go = open_held(&mut app);
    read(&mut app, go);
    let d = app.ui.dialog.as_ref().unwrap();
    assert!(lists::is_read(d) && !lists::rows(d, "fonts").is_empty() && reading_words(&app, d).is_none());

    // Another document is active by the time the lists are there.
    let go = open_held(&mut app);
    app.run("file.new", json!({"title": "Other"})).unwrap();
    read(&mut app, go);
    let d = app.ui.dialog.as_ref().unwrap();
    assert!(!lists::is_read(d) && !d.s("status").is_empty());

    // A second dialog doesn't get what the first one asked for.
    let first = open_held(&mut app);
    let second = open_held(&mut app);
    drop(first);
    read(&mut app, second);
    let d = app.ui.dialog.as_ref().unwrap();
    assert_eq!(lists::rows(d, "documents")[0]["title"], app.session.active().unwrap().title().as_str());

    let go = open_held(&mut app);
    crate::dialogs::cancel(&mut app);
    poll(&mut app);
    assert!(app.ui.dialog.is_none() && app.package.reading.is_none());
    drop(go);
}

/// What can't be packaged keeps the dialog open with its fields and says why: here a location that is a file. Without
/// a document there's nothing to open.
#[test]
fn a_refused_package_keeps_the_dialog_open() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = app_with_missing_link(dir.path());
    let blocker = dir.path().join("blocker");
    std::fs::write(&blocker, b"a file, not a folder").unwrap();
    to_publication(&mut app, &blocker);
    app.ui.dialog.as_mut().unwrap().fields.insert("pdf".into(), json!(true));
    assert!(crate::dialogs::confirm(&mut app).is_err());
    let d = app.ui.dialog.as_ref().expect("the dialog stays open");
    assert_eq!((d.id.as_str(), d.b("pdf")), (PUBLICATION, true), "with its options");
    assert!(!d.s("status").is_empty());
    assert_eq!(app.ui.status, d.s("status"));
    app.run("file.close", json!({})).unwrap();
    app.ui.dialog = None;
    assert!(app.run("app.packageDialog", json!({})).is_err());
    assert!(app.ui.dialog.is_none());
}

/// Text in a style its family lacks is drawn in another: the Fonts page says Substituted with a warning mark, Show
/// Problems Only keeps the row, and the Summary counts the font as unavailable.
#[test]
fn a_missing_font_style_is_a_problem_of_the_fonts_page() {
    let mut app = DesignApp::new(designcraft_engine::Session::new(), crate::Services::default());
    app.run("file.new", json!({})).unwrap();
    let frame = app.run("frame.create", json!({"rect": [36, 36, 300, 200], "content": "text", "text": "Fine Odd"})).unwrap();
    app.run("text.select", json!({"story": frame["story"], "anchor": 5, "focus": 8})).unwrap();
    app.run("type.char", json!({"attrs": {"fontFamily": "Source Serif 4 Semibold", "fontStyle": "Regular"}})).unwrap();
    open(&mut app).unwrap();
    let d = app.ui.dialog.as_mut().unwrap();
    let all = lists::page_table("en", d, "fonts").unwrap().rows.len();
    d.fields.insert("problemsOnly".into(), json!(true));
    let problems = lists::page_table("en", d, "fonts").unwrap().rows;
    assert!(problems.len() < all);
    assert_eq!(problems.len(), 1);
    let cells = &problems[0].cells;
    assert!(cells[0].contains("Source Serif 4 Semibold") && cells.last().unwrap().contains("\u{26A0} Substituted"), "{cells:?}");
    assert!(problems[0].spoken.ends_with("Substituted") && !problems[0].spoken.contains('\u{26A0}'), "{}", problems[0].spoken);
    let (line, warns) = lists::summary_lines("en", d).swap_remove(0);
    assert!(warns && line.contains("1 unavailable"), "{line}");
}

/// The package is of the document the dialog summarised: when another document became active meanwhile, every stage
/// refuses and says why in its dialog, and nothing is written.
#[test]
fn package_refuses_when_the_active_document_changed() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = app_with_missing_link(dir.path());
    let before = names(dir.path());
    to_publication(&mut app, dir.path());
    let publication = app.ui.dialog.take().unwrap();
    app.run("file.new", json!({"title": "Other"})).unwrap();
    for d in [next(ID, &publication), next(INSTRUCTIONS, &publication), publication] {
        let stage = d.id.clone();
        app.ui.dialog = Some(d);
        let why = crate::dialogs::confirm(&mut app).unwrap_err();
        assert_eq!(shown(&app), (stage.clone(), why), "the dialog stays open and says why");
        assert!(app.ui.dialog.as_ref().is_some_and(|d| d.announce_status), "{stage}: and it is read out");
    }
    assert_eq!(names(dir.path()), before, "nothing packaged");
}

/// A folder with something in it is replaced only when the user agrees to that folder.
#[test]
fn a_folder_in_the_way_is_replaced_only_when_agreed() {
    use craft_dialogs::{Answer, MessageResult, Request};
    let dir = tempfile::tempdir().unwrap();
    let mut app = saved_app(dir.path());
    let old = dir.path().join("Annual Folder");
    std::fs::create_dir(&old).unwrap();
    std::fs::write(old.join("note.txt"), "keep").unwrap();
    app.answer_dialogs(|request| match request {
        Request::Message(question) if question.description.contains("Annual Folder") => Answer::Message(MessageResult::Cancel),
        other => panic!("the question names the folder: {other:?}"),
    });
    to_publication(&mut app, dir.path());
    crate::dialogs::confirm(&mut app).unwrap();
    app.settle_dialogs();
    assert_eq!(names(&old), ["note.txt"]);
    assert_eq!(shown(&app).0, PUBLICATION, "Cancel leaves the dialog to choose another name");

    app.answer_dialogs(answer_with(None));
    crate::dialogs::confirm(&mut app).unwrap();
    app.settle_dialogs();
    let packed = names(&old);
    assert!(packed.iter().any(|n| n == "Annual.designcraft") && !packed.iter().any(|n| n == "note.txt"), "{packed:?}");
    assert!(app.ui.dialog.is_none());
    assert!(app.ui.status.contains(&*old.to_string_lossy()), "{}", app.ui.status);
}

/// A document that comes to use a file of the folder while the package is made keeps that folder.
#[test]
fn a_file_that_comes_into_use_meanwhile_keeps_its_folder() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = saved_app(dir.path());
    let old = dir.path().join("Annual Folder");
    std::fs::create_dir(&old).unwrap();
    std::fs::write(old.join("logo.png"), png(4)).unwrap();
    app.answer_dialogs(answer_with(None));
    to_publication(&mut app, dir.path());
    let (go, gate) = channel();
    app.package.gate = Some(gate);
    crate::dialogs::confirm(&mut app).unwrap();
    app.settle_dialogs();
    assert!(running(&app));
    app.run("file.new", json!({"title": "Other"})).unwrap();
    app.run("file.place", json!({"path": old.join("logo.png"), "x": 40, "y": 40, "width": 40})).unwrap();
    drop(go);
    wait(&mut app);
    assert_eq!(names(&old), ["logo.png"]);
    let (id, why) = shown(&app);
    assert!(id == PUBLICATION && why.contains("in use"), "{id}: {why}");
}

/// Cancel in the progress and a package that fails on the way both lead back to Package Publication with its fields
/// and the reason, and leave nothing in the location; packaging again from there works.
#[test]
fn a_cancelled_or_failed_package_goes_back_to_its_fields() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = saved_app(dir.path());
    let out = dir.path().join("out");
    std::fs::create_dir(&out).unwrap();
    to_publication(&mut app, &out);
    let d = app.ui.dialog.as_mut().unwrap();
    d.fields.insert("folder".into(), json!("Press"));
    d.fields.insert("idml".into(), json!(false));

    let go = package_held(&mut app);
    crate::dialogs::cancel(&mut app);
    assert_eq!(shown(&app).0, PROGRESS, "the progress stays until the package has ended");
    drop(go);
    wait(&mut app);
    assert_eq!(shown(&app), (PUBLICATION.to_owned(), PACKAGE_CANCELLED.to_owned()));
    assert!(names(&out).is_empty(), "{:?}", names(&out));

    // The location goes while the package is made.
    let go = package_held(&mut app);
    std::fs::remove_dir(&out).unwrap();
    std::fs::write(&out, "in the way").unwrap();
    drop(go);
    wait(&mut app);
    let (id, why) = shown(&app);
    assert_eq!(id, PUBLICATION);
    assert!(!why.is_empty() && why != PACKAGE_CANCELLED, "{why}");
    let d = app.ui.dialog.as_ref().unwrap();
    assert_eq!((d.s("folder").as_str(), d.b("idml")), ("Press", false));

    std::fs::remove_file(&out).unwrap();
    std::fs::create_dir(&out).unwrap();
    crate::dialogs::confirm(&mut app).unwrap();
    assert!(app.ui.dialog.is_none(), "{:?}", shown(&app));
    assert_eq!(names(&out), ["Press"]);
}

/// How a package ended is said also when another dialog is open by then: once that one is closed, the warnings show, or
/// Package Publication with the reason.
#[test]
fn the_end_of_a_package_waits_for_an_open_dialog() {
    fn end_behind_another(app: &mut DesignApp, go: Sender<()>) {
        app.ui.dialog = Some(Dialog::new("alert", json!({"title": "Another"})));
        drop(go);
        wait(app);
        assert_eq!(app.ui.dialog.take().map(|d| d.s("title")).as_deref(), Some("Another"));
        app.show_queued_open_dialog();
    }

    let dir = tempfile::tempdir().unwrap();
    let mut app = saved_app(dir.path());
    // Preflight would ask about the missing link first.
    app.session.prefs.preflight.check_before_output = false;
    let img = dir.path().join("gone.png");
    std::fs::write(&img, crate::tests::past_auto_embed(&png(4))).unwrap();
    app.run("file.place", json!({"path": img, "x": 40, "y": 260, "width": 40})).unwrap();
    std::fs::remove_file(&img).unwrap();
    let out = dir.path().join("out");
    std::fs::create_dir(&out).unwrap();

    to_publication(&mut app, &out);
    let go = package_held(&mut app);
    end_behind_another(&mut app, go);
    let alert = app.ui.dialog.take().expect("the warnings are shown");
    assert_eq!((alert.id.as_str(), alert.s("title").as_str()), ("alert", "Package Warnings"));
    assert!(alert.s("message").contains("gone.png"), "{}", alert.s("message"));

    to_publication(&mut app, &out);
    app.ui.dialog.as_mut().unwrap().fields.insert("folder".into(), json!("Press"));
    let go = package_held(&mut app);
    std::fs::remove_dir_all(&out).unwrap();
    std::fs::write(&out, "in the way").unwrap();
    end_behind_another(&mut app, go);
    let d = app.ui.dialog.as_ref().expect("the dialog comes back");
    assert_eq!((d.id.as_str(), d.s("folder").as_str()), (PUBLICATION, "Press"));
    assert!(!d.s("status").is_empty());
}

/// A package is of the document it was started for, whichever is active meanwhile, and one is made at a time. Closing
/// that document cancels it, and so does closing the app, which closes once the package has ended.
#[test]
fn a_running_package_keeps_to_its_document_and_ends_with_it() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = saved_app(dir.path());
    let out = dir.path().join("out");
    std::fs::create_dir(&out).unwrap();
    to_publication(&mut app, &out);
    let go = package_held(&mut app);
    app.run("file.new", json!({"title": "Other"})).unwrap();
    assert!(open(&mut app).is_err(), "a second package waits for the first");
    drop(go);
    wait(&mut app);
    assert!(names(&out.join("Annual Folder")).contains(&"Annual.designcraft".to_owned()));
    std::fs::remove_dir_all(out.join("Annual Folder")).unwrap();

    app.run("file.activate", json!({"index": 0})).unwrap();
    to_publication(&mut app, &out);
    let go = package_held(&mut app);
    app.run("file.close", json!({"index": 0})).unwrap();
    poll(&mut app);
    drop(go);
    wait(&mut app);
    assert!(app.ui.dialog.is_none(), "no dialog about a closed document");
    assert_eq!(app.ui.status, PACKAGE_CANCELLED);
    assert!(names(&out).is_empty());

    assert!(!hold_quit(&mut app), "nothing holds the app's closing");
    to_publication(&mut app, &out);
    let go = package_held(&mut app);
    assert!(hold_quit(&mut app));
    assert!(!app.quit_requested);
    drop(go);
    wait(&mut app);
    assert!(app.quit_requested, "the app closes after the package");
    assert!(names(&out).is_empty() && app.ui.dialog.is_none());
}

/// Update and Relink… act on the selected links and Repair All on every one, each repair its own undo step, and the
/// lists follow.
#[test]
fn links_are_repaired_from_the_dialog() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = DesignApp::new(designcraft_engine::Session::new(), crate::Services::default());
    app.run("file.new", json!({})).unwrap();
    for (at, name) in ["changed.png", "moved.png", "changed too.png", "gone.png"].into_iter().enumerate() {
        std::fs::write(dir.path().join(name), png(4 + at)).unwrap();
        app.run("file.place", json!({"path": dir.path().join(name), "x": 40, "y": 40 + 60 * at, "width": 40})).unwrap();
    }
    let new = dir.path().join("elsewhere");
    std::fs::create_dir(&new).unwrap();
    for name in ["changed.png", "changed too.png"] {
        std::fs::write(dir.path().join(name), png(40)).unwrap();
    }
    std::fs::rename(dir.path().join("moved.png"), new.join("moved.png")).unwrap();
    // No search finds this one: it has another name.
    std::fs::rename(dir.path().join("gone.png"), dir.path().join("renamed.png")).unwrap();

    open(&mut app).unwrap();
    let status = |app: &DesignApp, name: &str| {
        let d = app.ui.dialog.as_ref().unwrap();
        lists::rows(d, "links").iter().find(|r| r["name"] == name).unwrap()["status"].as_str().unwrap().to_owned()
    };
    let pick = |app: &mut DesignApp, names: &[&str]| {
        let d = app.ui.dialog.as_mut().unwrap();
        let keys: Vec<String> =
            lists::rows(d, "links").iter().filter(|r| names.contains(&r["name"].as_str().unwrap())).map(lists::link_key).collect();
        d.fields.insert(repair::PICKED.into(), json!({"items": keys}));
    };
    let steps = |app: &DesignApp| app.session.doc().unwrap().history.undo.len();
    let before = steps(&app);
    assert_eq!((status(&app, "changed.png"), status(&app, "moved.png")), ("modified".to_owned(), "missing".to_owned()));

    // Update reads only the modified one of the selection.
    pick(&mut app, &["changed.png", "moved.png"]);
    repair::run(&mut app, repair::Repair::Update);
    assert_ne!(status(&app, "changed.png"), "modified");
    assert_eq!((status(&app, "changed too.png"), status(&app, "moved.png")), ("modified".to_owned(), "missing".to_owned()));
    assert_eq!(steps(&app), before + 1);

    // Cancelling the picker changes nothing.
    app.answer_dialogs(answer_with(None));
    repair::run(&mut app, repair::Repair::Relink);
    app.settle_dialogs();
    assert_eq!((status(&app, "moved.png"), steps(&app)), ("missing".to_owned(), before + 1));
    app.answer_dialogs(answer_with(Some(new.join("moved.png").to_string_lossy().into_owned())));
    repair::run(&mut app, repair::Repair::Relink);
    app.settle_dialogs();
    assert_ne!(status(&app, "moved.png"), "missing");
    assert_eq!(steps(&app), before + 2);

    // Repair All: the other modified link, then the picker for the missing one.
    app.answer_dialogs(answer_with(Some(dir.path().join("renamed.png").to_string_lossy().into_owned())));
    repair::run(&mut app, repair::Repair::All);
    app.settle_dialogs();
    let d = app.ui.dialog.as_ref().unwrap();
    assert!(!lists::rows(d, "links").iter().any(lists::needs_repair));
    assert!(!repair::enabled(d, repair::Repair::All));
    assert_eq!(steps(&app), before + 4);
}

/// `app.packageBook {documents}` lists and packages those documents of the book only. The links of a document that is
/// not the active one can't be repaired until Open makes it so.
#[test]
fn a_book_is_packaged_by_its_selected_documents() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = DesignApp::new(designcraft_engine::Session::new(), crate::Services::default());
    let mut documents = Vec::new();
    for (at, name) in ["one", "two", "three"].into_iter().enumerate() {
        app.run("file.new", json!({})).unwrap();
        let img = dir.path().join(format!("{name}.png"));
        // Too large to be kept in the document, so the file is missing once it goes.
        std::fs::write(&img, crate::tests::past_auto_embed(&png(4 + at))).unwrap();
        app.run("file.place", json!({"path": img, "x": 40, "y": 40, "width": 40})).unwrap();
        documents.push(dir.path().join(format!("{name}.designcraft")));
        app.run("file.saveAs", json!({"path": documents[at]})).unwrap();
        app.run("file.close", json!({})).unwrap();
    }
    app.run("book.new", json!({"path": dir.path().join("Guide.dcbook")})).unwrap();
    app.run("book.add", json!({"paths": documents})).unwrap();
    std::fs::remove_file(dir.path().join("two.png")).unwrap();

    app.run("app.packageBook", json!({"documents": [1, 2]})).unwrap();
    let d = app.ui.dialog.as_mut().unwrap();
    let rows = lists::page_table("en", d, "links").unwrap().rows;
    assert_eq!(rows.len(), 2);
    let missing = rows.iter().find(|row| row.spoken.contains("two.png")).unwrap();
    assert!(missing.note.is_some() && missing.spoken.contains("Missing"), "{}", missing.spoken);
    d.fields.insert(repair::PICKED.into(), json!({"items": [missing.key]}));
    assert!(!repair::enabled(d, repair::Repair::Relink));
    repair::run(&mut app, repair::Repair::Open);
    let active = app.session.active().and_then(|st| st.path.clone()).unwrap();
    assert!(active.ends_with("two.designcraft"), "{active}");
    let d = app.ui.dialog.as_ref().unwrap();
    assert!(repair::enabled(d, repair::Repair::Relink), "the document is open and active");

    crate::dialogs::confirm(&mut app).unwrap();
    let out = dir.path().join("out");
    std::fs::create_dir(&out).unwrap();
    app.ui.dialog.as_mut().unwrap().fields.insert("location".into(), json!(out));
    crate::dialogs::confirm(&mut app).unwrap();
    let alert = app.ui.dialog.take().expect("the warnings are shown");
    assert_eq!((alert.id.as_str(), alert.s("title").as_str()), ("alert", "Package Warnings"));
    assert!(alert.s("message").contains("two.png"), "{}", alert.s("message"));
    let packed = names(&out.join("Guide Folder"));
    assert!(["Guide.dcbook", "two.designcraft", "three.designcraft"].iter().all(|n| packed.iter().any(|p| p == n)), "{packed:?}");
    assert!(!packed.iter().any(|n| n.starts_with("one.")), "{packed:?}");
}
