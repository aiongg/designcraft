//! One name per option in the PDF, print and preflight commands: a name or value that means one of them is refused with the
//! right one, wherever it is given.

use std::sync::Arc;

use craft_host::{MemorySections, SectionStore};
use craft_settings::presets::PRESETS_SECTION;
use designcraft_engine::presets::Place;
use designcraft_engine::{Session, check_params};
use serde_json::{Value, json};

/// A wrong option, and what its refusal says.
type Wrong = (Value, &'static str);

fn wrong_names() -> Vec<Wrong> {
    vec![
        (json!({"exportLayers": "all"}), "unknown option `exportLayers`: use `layers`"),
        (json!({"nonPrinting": true}), "unknown option `nonPrinting`: use `includeNonPrinting`"),
    ]
}

fn wrong_in_exports() -> Vec<Wrong> {
    let own = [
        (json!({"fonts": "complete"}), "unknown option `fonts`: use `fontSubsetPercent`"),
        (json!({"layers": "visiblePrintable"}), "`layers` must be visibleAndPrintable, visible or all"),
        (json!({"guides": {"guides": true}}), "unknown `guides.guides`: use `guides.rulers`"),
    ];
    wrong_names().into_iter().chain(own).collect()
}

fn wrong_in_prints() -> Vec<Wrong> {
    let own = [
        (json!({"layers": "visiblePrintable"}), "`layers` must be visibleAndPrintable, visible or all"),
        (json!({"guides": {"guides": true}}), "unknown `guides.guides`: use `guides.rulers`"),
        (json!({"guides": {"documentGrid": true}}), "printing can't draw the document grid yet"),
    ];
    wrong_names().into_iter().chain(own).collect()
}

fn wrong_in_checks() -> Vec<Wrong> {
    wrong_names().into_iter().chain([(json!({"layers": "visiblePrintable"}), "all, visible or visibleAndPrintable")]).collect()
}

/// `base` with the options `more`, inside its member `within` when there is one.
fn with(base: &Value, within: Option<&str>, more: &Value) -> Value {
    let mut p = base.clone();
    let target = match within {
        Some(key) => &mut p[key],
        None => &mut p,
    };
    for (key, value) in more.as_object().unwrap() {
        target[key] = value.clone();
    }
    p
}

/// A document in a book of one chapter, open.
fn session(dir: &std::path::Path) -> Session {
    let mut s = Session::new();
    let chapter = dir.join("chapter.designcraft");
    s.execute("book.new", &json!({"path": dir.join("book.dcbook")})).unwrap();
    s.execute("file.new", &json!({"pages": 1})).unwrap();
    s.execute("file.saveAs", &json!({"path": chapter})).unwrap();
    s.execute("book.add", &json!({"path": chapter})).unwrap();
    s
}

#[test]
fn a_wrong_name_or_value_is_refused_with_the_right_one() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = session(dir.path());
    let package = dir.path().join("package");
    let none = json!({});
    let dry = json!({"printer": "Office", "dryRun": true});
    let commands: [(&str, Value, Option<&str>, Vec<Wrong>); 16] = [
        ("file.exportPdf", none.clone(), None, wrong_in_exports()),
        ("file.export", json!({"format": "pdf", "options": {}}), Some("options"), wrong_in_exports()),
        ("file.package", json!({"dir": package, "pdf": {}}), Some("pdf"), wrong_in_exports()),
        ("book.exportPdf", none.clone(), None, wrong_in_exports()),
        ("file.pdfSummary", none.clone(), None, wrong_in_exports()),
        ("document.outputSettings", json!({"kind": "pdfExport", "settings": {}}), Some("settings"), wrong_in_exports()),
        ("preset.save", json!({"kind": "pdfExport", "name": "Wrong", "settings": {}}), Some("settings"), wrong_in_exports()),
        ("file.print", dry, None, wrong_in_prints()),
        ("file.printSummary", none.clone(), None, wrong_in_prints()),
        ("file.printBooklet", none.clone(), None, wrong_in_prints()),
        ("file.bookletPlan", none.clone(), None, wrong_in_prints()),
        ("document.outputSettings", json!({"kind": "print", "settings": {}}), Some("settings"), wrong_in_prints()),
        ("preflight.run", none.clone(), None, wrong_in_checks()),
        ("preflight.report", none.clone(), None, wrong_in_checks()),
        ("preflight.options", none.clone(), None, wrong_in_checks()),
        ("book.preflight", none.clone(), None, wrong_in_checks()),
    ];
    for (id, base, within, wrong) in commands {
        for (options, says) in wrong {
            let p = with(&base, within, &options);
            let why = match s.execute(id, &p) {
                Ok(r) => panic!("{id} takes {p}: {r}"),
                Err(e) => e.to_string(),
            };
            assert!(why.contains(says), "{id} {p}: {why}");
            // Callers from outside have the names checked before the command runs.
            if within.is_none() && says.starts_with("unknown option") {
                let why = check_params(id, &p).unwrap_err().to_string();
                assert!(why.contains(says), "{id} {p}, from outside: {why}");
            }
        }
    }
    assert!(!package.exists());

    // The check lists a value it can't read, as anything else that stops the export.
    for (options, says) in wrong_in_exports() {
        let answer = match s.execute("file.exportCheck", &options) {
            Ok(found) => {
                assert_eq!(found["ready"], false, "{options}");
                found["items"].to_string()
            }
            Err(e) => e.to_string(),
        };
        assert!(answer.contains(says), "{options}: {answer}");
    }

    let e = s.execute("prefs.set", &json!({"preflight": {"nonPrinting": true}})).unwrap_err().to_string();
    assert!(e.contains("use preflight.includeNonPrinting"), "{e}");
}

/// `fonts` is an option of its own in a print, and what an export refuses as a wrong name.
#[test]
fn a_print_takes_fonts() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = session(dir.path());
    for fonts in ["subset", "complete"] {
        s.execute("file.printSummary", &json!({"fonts": fonts})).unwrap();
        s.execute("document.outputSettings", &json!({"kind": "print", "settings": {"fonts": fonts}})).unwrap();
        assert_eq!(s.execute("document.outputSettings", &json!({"kind": "print"})).unwrap()["settings"]["fonts"], fonts);
    }
}

/// A preset file with a wrong name in it is used without that option, which is named and stays in the file, as any option
/// this version doesn't have.
#[test]
fn a_preset_keeps_a_wrong_name_and_says_so() {
    let store = Arc::new(MemorySections::default());
    let old = json!({"format": "pdfExport", "version": 1, "bleed": true, "exportLayers": "all"});
    store.write(PRESETS_SECTION, serde_json::from_value(json!({"pdfExport": {"Old": old.to_string()}})).unwrap());
    let dir = tempfile::tempdir().unwrap();
    let mut s = session(dir.path());
    s.set_preset_place(Place::Sections(store));

    let r = s.execute("file.exportPdf", &json!({"preset": "Old"})).unwrap();
    assert_eq!(r["preset"]["ignored"], json!(["exportLayers"]));
    assert!(r["warnings"].to_string().contains("exportLayers"), "{r}");
    let kept = s.execute("preset.get", &json!({"kind": "pdfExport", "name": "Old"})).unwrap();
    assert_eq!(kept["settings"]["exportLayers"], "all");
}
