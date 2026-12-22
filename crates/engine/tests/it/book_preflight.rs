//! Preflight Book: what it finds in open and closed documents, which profile each one is checked
//! with, when a result stops holding, and the `preflight` key of the book's output.

use std::path::{Path, PathBuf};

use designcraft_engine::Session;
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

fn text(s: &mut Session, text: &str) {
    run(s, "frame.create", json!({"rect": [72, 72, 200, 100], "content": "text", "text": text}));
}

fn overset(s: &mut Session) {
    text(s, &"more words than fit ".repeat(20));
}

/// Saves a document that `fill` makes as `name` in `dir`, closed.
fn write(s: &mut Session, dir: &Path, name: &str, fill: impl FnOnce(&mut Session)) -> PathBuf {
    let path = dir.join(name);
    run(s, "file.new", json!({"pages": 1}));
    fill(s);
    run(s, "file.saveAs", json!({"path": path}));
    run(s, "file.close", json!({}));
    path
}

/// A book of a clean document, one with an error and one with a warning.
fn book() -> (tempfile::TempDir, Session, [PathBuf; 3]) {
    let dir = tempfile::Builder::new().prefix("dc-book-preflight-").tempdir().unwrap();
    let mut s = Session::new();
    let paths = [
        write(&mut s, dir.path(), "clean.designcraft", |s| text(s, "Fits")),
        write(&mut s, dir.path(), "error.designcraft", overset),
        write(&mut s, dir.path(), "warning.designcraft", |s| text(s, "")),
    ];
    run(&mut s, "book.new", json!({"path": dir.path().join("book.dcbook")}));
    run(&mut s, "book.add", json!({"paths": paths}));
    (dir, s, paths)
}

/// Each document's status, errors and warnings, by file name, in book order.
fn found(r: &Value) -> Vec<(String, String, Value, Value)> {
    let name = |m: &Value| Path::new(m["file"].as_str().unwrap()).file_stem().unwrap().to_string_lossy().into_owned();
    let row = |m: &Value| (name(m), m["status"].as_str().unwrap().to_owned(), m["errors"].clone(), m["warnings"].clone());
    r["members"].as_array().unwrap().iter().map(row).collect()
}

fn status(s: &mut Session, name: &str) -> String {
    let r = run(s, "book.preflightResult", json!({}));
    found(&r).into_iter().find(|m| m.0 == name).unwrap_or_else(|| panic!("{name}: {r}")).1
}

fn is_dirty(s: &Session) -> bool {
    s.documents().iter().any(designcraft_engine::DocState::is_dirty)
}

#[test]
fn a_document_that_cannot_be_checked_does_not_stop_the_others_and_none_is_changed() {
    let (dir, mut s, paths) = book();
    let broken = dir.path().join("broken.designcraft");
    std::fs::copy(&paths[0], &broken).unwrap();
    let gone = dir.path().join("gone.designcraft");
    std::fs::copy(&paths[0], &gone).unwrap();
    run(&mut s, "book.add", json!({"paths": [broken, gone], "at": 0}));
    std::fs::write(&broken, "not a document").unwrap();
    std::fs::remove_file(&gone).unwrap();
    run(&mut s, "book.save", json!({}));
    let bytes = || {
        std::fs::read_dir(dir.path())
            .unwrap()
            .map(|e| e.unwrap().path())
            .map(|p| (p.clone(), std::fs::read(p).unwrap()))
            .collect::<std::collections::BTreeMap<_, _>>()
    };
    let before = bytes();

    let r = run(&mut s, "book.preflight", json!({}));
    let expected = [
        ("broken", "unknown", Value::Null, Value::Null),
        ("gone", "unknown", Value::Null, Value::Null),
        ("clean", "clean", json!(0), json!(0)),
        ("error", "errors", json!(1), json!(0)),
        ("warning", "clean", json!(0), json!(1)),
    ];
    assert_eq!(found(&r), expected.map(|(n, s, e, w)| (n.to_owned(), s.to_owned(), e, w)), "{r}");
    assert_eq!([&r["checked"], &r["unknown"], &r["errors"], &r["warnings"]], [3, 2, 1, 1], "{r}");
    assert!(r["members"][1]["error"].as_str().unwrap().contains("gone.designcraft"), "{r}");
    assert_eq!(run(&mut s, "book.preflightResult", json!({})), r);
    assert_eq!(run(&mut s, "book.list", json!({}))["documents"][3]["preflight"]["status"], "errors");

    assert!(s.documents().is_empty(), "no document was opened");
    assert_eq!(bytes(), before);
    assert!(!s.book.as_ref().unwrap().modified);
}

#[test]
fn a_document_is_checked_with_the_profile_asked_for_or_its_own() {
    let (dir, mut s, _) = book();
    // In "Strict" an empty text frame is an error; [Basic] makes it a warning.
    let strict = |severity: &str| json!({"kind": "preflight", "name": "Strict", "settings": {"text": {"emptyFrames": {"on": true, "severity": severity}}}, "replace": true});
    run(&mut s, "preset.save", strict("error"));
    let own = write(&mut s, dir.path(), "own.designcraft", |s| {
        text(s, "");
        run(s, "preflight.embed", json!({"name": "Strict"}));
    });
    // The user's profile of that name is another one by now: the document goes by its copy.
    run(&mut s, "preset.save", strict("warning"));
    run(&mut s, "book.add", json!({"path": own}));
    let documents = json!([2, 3]);

    let r = run(&mut s, "book.preflight", json!({"documents": documents, "useEmbedded": true}));
    let (plain, kept) = (&r["members"][0], &r["members"][1]);
    assert_eq!([&plain["profile"]["name"], &kept["profile"]["name"]], ["[Basic]", "Strict"], "{r}");
    assert_eq!([&plain["errors"], &kept["errors"]], [0, 1], "{r}");
    assert!(r["members"].as_array().unwrap().iter().all(|m| m["profileDiffers"] == false), "{r}");

    let r = run(&mut s, "book.preflight", json!({"documents": documents}));
    let (plain, kept) = (&r["members"][0], &r["members"][1]);
    assert_eq!([&plain["errors"], &kept["errors"]], [0, 0], "{r}");
    assert_eq!([&plain["profileDiffers"], &kept["profileDiffers"]], [false, true], "{r}");
    assert_eq!(kept["opensWith"]["name"], "Strict", "{r}");
}

#[test]
fn a_result_holds_until_its_document_changes() {
    let (dir, mut s, paths) = book();
    run(&mut s, "book.preflight", json!({}));

    // Opening a document or moving it in the book changes nothing in it.
    run(&mut s, "book.openDocument", json!({"index": 1}));
    run(&mut s, "book.move", json!({"from": 1, "to": 2}));
    assert_eq!([status(&mut s, "clean"), status(&mut s, "error"), status(&mut s, "warning")], ["clean", "errors", "clean"]);

    // An edit does, saved or not.
    overset(&mut s);
    assert_eq!(status(&mut s, "error"), "unknown");
    let r = run(&mut s, "book.preflight", json!({}));
    let live = r["members"].as_array().unwrap().iter().find(|m| m["usedOpenDocument"] == true).unwrap();
    assert_eq!([&live["index"], &live["errors"]], [2, 2], "checked with its unsaved change: {r}");
    assert!(is_dirty(&s) && !s.documents()[0].doc.presets.0.contains_key("preflight"));
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(status(&mut s, "error"), "unknown");

    // So does another program that writes the file.
    write(&mut s, dir.path(), "clean.designcraft", |s| {
        text(s, "");
        text(s, "Another text");
    });
    assert_eq!([status(&mut s, "clean"), status(&mut s, "warning")], ["unknown", "clean"]);
    std::fs::remove_file(&paths[2]).unwrap();
    assert_eq!(status(&mut s, "warning"), "unknown");

    // Closing the book forgets the results.
    let book = dir.path().join("book.dcbook");
    run(&mut s, "book.save", json!({}));
    run(&mut s, "book.close", json!({}));
    run(&mut s, "book.open", json!({"path": book}));
    assert_eq!(run(&mut s, "book.preflightResult", json!({})), Value::Null);
}

#[test]
fn a_refused_preflight_leaves_the_last_result() {
    let (_dir, mut s, _) = book();
    let before = run(&mut s, "book.preflight", json!({"documents": [1]}));
    for (p, why) in [
        (json!({"documents": []}), "`documents` is empty"),
        (json!({"documents": [7]}), "no document 7"),
        (json!({"profile": "Nope"}), "no preflight profile `Nope`"),
        (json!({"layers": "some"}), "all, visible or visiblePrintable"),
    ] {
        let e = s.execute("book.preflight", &p).unwrap_err().to_string();
        assert!(e.contains(why), "{p}: {e}");
    }
    assert_eq!(run(&mut s, "book.preflightResult", json!({})), before);
}

/// A run that goes on elsewhere (the window's) ends early, and its results are dropped once its
/// book is gone or another run began.
#[test]
fn a_stopped_or_outdated_run_leaves_no_wrong_result() {
    use designcraft_engine::cmd::book::preflight::{begin, finish, store};
    let (_dir, mut s, _) = book();
    let mut first = begin(&mut s, &json!({})).unwrap();
    let checked = first.check_next().unwrap();
    assert!(store(&mut s, first.id(), checked));
    assert_eq!(run(&mut s, "book.preflightResult", json!({}))["running"], true);
    // A document taken out of the book while the run goes on.
    let gone = first.check_next().unwrap();
    run(&mut s, "book.remove", json!({"index": 1}));
    assert!(store(&mut s, first.id(), gone));
    finish(&mut s, first.id());
    let r = run(&mut s, "book.preflightResult", json!({}));
    assert_eq!(
        [&r["running"], &r["stopped"], &r["checked"], &r["unknown"], &r["errors"]],
        [&json!(false), &json!(true), &json!(1), &json!(1), &json!(0)],
        "{r}"
    );

    let mut second = begin(&mut s, &json!({})).unwrap();
    let late = second.check_next().unwrap();
    let r = run(&mut s, "book.preflight", json!({}));
    assert!(!store(&mut s, second.id(), late));
    finish(&mut s, second.id());
    assert_eq!(run(&mut s, "book.preflightResult", json!({})), r);
}

#[test]
fn the_preflight_key_stops_the_export_of_a_book_with_errors() {
    let (dir, mut s, _) = book();
    let pdf = dir.path().join("out.pdf");
    let export = |s: &mut Session, gate: &str, pages: &str| s.execute("book.exportPdf", &json!({"path": pdf, "preflight": gate, "pages": pages}));
    let e = export(&mut s, "block", "1-3").unwrap_err().to_string();
    assert!(e.contains("error.designcraft") && !e.contains("warning.designcraft"), "{e}");
    assert!(!pdf.exists());
    let warned = |r: &Value| r["warnings"].as_array().unwrap().iter().filter(|w| w.as_str().unwrap().starts_with("Preflight:")).count();
    assert_eq!(warned(&export(&mut s, "warn", "1-3").unwrap()), 1);
    // Only the documents whose pages are exported count.
    export(&mut s, "block", "1").unwrap();
    // The export reads the files, so a fix that is not saved doesn't count.
    run(&mut s, "book.openDocument", json!({"index": 1}));
    run(&mut s, "edit.selectAll", json!({}));
    run(&mut s, "edit.clear", json!({}));
    assert!(export(&mut s, "block", "1-3").is_err());
    run(&mut s, "file.save", json!({}));
    export(&mut s, "block", "1-3").unwrap();
}

/// The report names every document in book order, with why one was not checked, and is never written over the book.
#[test]
fn a_report_covers_every_document_and_replaces_none() {
    let (dir, mut s, paths) = book();
    std::fs::remove_file(&paths[0]).unwrap();
    let e = s.execute("book.preflight", &json!({"report": {"path": paths[1]}})).unwrap_err().to_string();
    assert!(e.contains("belongs to the book"), "{e}");
    assert_eq!(run(&mut s, "book.preflightResult", json!({})), Value::Null, "refused before anything is checked");

    let path = dir.path().join("check.txt");
    let r = run(&mut s, "book.preflight", json!({"report": {"path": path}}));
    assert_eq!(r["report"]["path"], json!(path));
    let text = std::fs::read_to_string(&path).unwrap();
    let at = |what: &str| text.find(what).unwrap_or_else(|| panic!("{what}: {text}"));
    assert!(at("clean.designcraft\n") < at("error.designcraft\n") && at("error.designcraft\n") < at("Overset text"), "{text}");
    assert!(at("Overset text") < at("warning.designcraft\n") && at("warning.designcraft\n") < at("Empty text frame"), "{text}");
    at("Documents not checked: 1");

    let r = run(&mut s, "book.preflight", json!({"report": {"format": "pdf"}}));
    let pdf = designcraft_engine::cmd::base64_decode(r["report"]["base64"].as_str().unwrap());
    assert!(designcraft_render::pdf_page_count(&pdf).is_some_and(|n| n > 0));
}
