//! What the Preflight panel shows and the output commands ask of a preflight: the help for each
//! kind of issue, the page range, the row limit, the reports and the `preflight` key.

use designcraft_engine::Session;
use designcraft_engine::cmd::preflight::info::info_of;
use designcraft_engine::preflight_profile::RULES;
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id}: {e}"))
}

/// A frame of text; `rect` too small for `text` leaves some of it overset.
fn text_frame(s: &mut Session, rect: Value, text: &str) -> Value {
    run(s, "frame.create", json!({"rect": rect, "content": "text", "text": text}))["id"].clone()
}

/// A document with one error (overset text) and one warning (an empty text frame). Returns the
/// overset frame.
fn one_error_one_warning(s: &mut Session) -> Value {
    run(s, "file.new", json!({"pages": 1}));
    text_frame(s, json!([72, 400, 200, 500]), "");
    text_frame(s, json!([72, 72, 200, 100]), &"more words than fit ".repeat(20))
}

/// A folder for one test's files, emptied first.
fn folder(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("dc-preflight-panel-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn every_kind_of_issue_has_its_help() {
    for kind in RULES.iter().flat_map(|r| r.kinds) {
        assert!(info_of(kind).is_some_and(|i| !i.why.is_empty() && !i.fix.is_empty()), "{kind}");
    }
}

#[test]
fn the_preflight_key_warns_about_errors_or_stops_the_output() {
    let mut s = Session::new();
    let overset = one_error_one_warning(&mut s);
    let dir = folder("gate");
    let (pdf, package) = (dir.join("out.pdf"), dir.join("package"));
    let preflight_warnings = |r: &Value| r["warnings"].as_array().unwrap().iter().filter(|w| w.as_str().unwrap().starts_with("Preflight")).count();
    let export = |s: &mut Session, gate: Value| s.execute("file.exportPdf", &json!({"path": pdf.to_string_lossy(), "preflight": gate}));

    assert!(export(&mut s, json!("maybe")).unwrap_err().to_string().contains("off, warn or block"));
    let refused = export(&mut s, json!("block")).unwrap_err().to_string();
    assert!(refused.contains("1 errors") && refused.contains("[Basic]"), "{refused}");
    let packed = s.execute("file.package", &json!({"dir": package.to_string_lossy(), "preflight": "block"}));
    assert!(packed.is_err());
    assert!(s.execute("file.print", &json!({"dryRun": true, "preflight": "block"})).is_err());
    assert!(std::fs::read_dir(&dir).unwrap().next().is_none(), "a refused output writes nothing");

    assert_eq!(preflight_warnings(&export(&mut s, json!("warn")).unwrap()), 1);
    assert_eq!(preflight_warnings(&export(&mut s, Value::Null).unwrap()), 0, "no check without the key");

    // Only the warning is left.
    run(&mut s, "selection.set", json!({"ids": [overset]}));
    run(&mut s, "edit.clear", json!({}));
    export(&mut s, json!("block")).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}
