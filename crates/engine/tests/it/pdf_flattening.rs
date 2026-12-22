//! Compatibility and transparency flattening of `file.exportPdf`, read back from the file.

use designcraft_engine::{Session, cmd::base64_decode};
use serde_json::{Value, json};

fn page() -> Session {
    let mut s = Session::new();
    s.execute("file.new", &json!({"pages": 1, "facingPages": false, "width": 240, "height": 240})).unwrap();
    s
}

fn frame(s: &mut Session, rect: [f64; 4]) -> u64 {
    s.execute("frame.create", &json!({"rect": rect, "content": "unassigned"})).unwrap()["id"].as_u64().unwrap()
}

/// The exported file and its warnings.
fn export(s: &mut Session, params: Value) -> Result<(Vec<u8>, String), String> {
    let r = s.execute("file.exportPdf", &params).map_err(|e| e.to_string())?;
    Ok((base64_decode(r["base64"].as_str().unwrap()), r["warnings"].to_string()))
}

/// The version the header gives and the one the XMP metadata gives.
fn versions(pdf: &[u8]) -> (String, String) {
    let text = String::from_utf8_lossy(pdf);
    let xmp = text.split("<pdf:PDFVersion>").nth(1).unwrap_or_default();
    (text.chars().skip(5).take(3).collect(), xmp.chars().take(3).collect())
}

/// COL-205: each standard writes the versions it can be and refuses the others by name; without
/// `compatibility` it writes its own.
#[test]
fn a_file_is_the_pdf_version_asked_for_or_the_export_is_refused() {
    let mut s = page();
    let id = frame(&mut s, [40.0, 40.0, 120.0, 120.0]);
    s.execute("object.fill", &json!({"swatch": "[Black]", "ids": [id]})).unwrap();
    let standards: [(&str, &str, &[&str]); 4] = [
        ("none", "1.7", &["1.4", "1.5", "1.6", "1.7"]),
        ("x4", "1.6", &["1.4", "1.5", "1.6"]),
        ("x1a", "1.4", &["1.3", "1.4"]),
        ("a2b", "1.7", &["1.4", "1.5", "1.6", "1.7"]),
    ];
    for (standard, default, allowed) in standards {
        let (pdf, _) = export(&mut s, json!({"standard": standard})).unwrap();
        assert_eq!(versions(&pdf), (default.to_owned(), default.to_owned()), "{standard}");
        for version in ["1.3", "1.4", "1.5", "1.6", "1.7"] {
            let r = export(&mut s, json!({"standard": standard, "compatibility": version}));
            if allowed.contains(&version) {
                assert_eq!(versions(&r.unwrap().0), (version.to_owned(), version.to_owned()), "{standard}");
            } else if standard != "none" {
                let e = r.unwrap_err();
                assert!(e.contains(allowed[0]) && e.contains(allowed[allowed.len() - 1]), "{standard} {version}: {e}");
            }
        }
    }
    let x1a = export(&mut s, json!({"standard": "x1a", "compatibility": "1.3"})).unwrap().0;
    assert_eq!(designcraft_pdf::check_pdfx1a(&x1a), Vec::<String>::new());
    for bad in [json!("1.2"), json!("2.0"), json!(1.4), json!(true), json!({})] {
        assert!(export(&mut s, json!({"compatibility": bad})).unwrap_err().contains("`compatibility`"), "{bad}");
    }
}

/// Showing and hiding objects needs PDF 1.5: below it an interactive export leaves the actions
/// out and says so, rather than failing.
#[test]
fn an_interactive_pdf_below_1_5_leaves_button_actions_out_with_a_warning() {
    let mut s = page();
    let (shower, target) = (frame(&mut s, [20.0, 20.0, 80.0, 60.0]), frame(&mut s, [100.0, 20.0, 160.0, 60.0]));
    s.execute("button.set", &json!({"ids": [target], "action": "firstPage"})).unwrap();
    s.execute("button.set", &json!({"ids": [shower], "action": "showHide", "targets": [{"id": target, "show": true}]})).unwrap();
    let (_, warned) = export(&mut s, json!({"media": true, "compatibility": "1.4"})).unwrap();
    assert!(warned.contains("button actions were left out"), "{warned}");
    let (_, warned) = export(&mut s, json!({"media": true, "compatibility": "1.5"})).unwrap();
    assert!(!warned.contains("button actions were left out"), "{warned}");
}
