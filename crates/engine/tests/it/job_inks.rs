//! `allSpotsToProcess`: one job converts its spot inks or keeps them, whatever the document's Ink
//! Manager says, and the document stays as it is.

use designcraft_engine::Session;
use designcraft_engine::cmd::base64_decode;
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

/// The spot "Brand Gold" on a box and in a gradient to `[Paper]`, and the varnish "Gloss" on a box.
fn document() -> Session {
    let mut s = Session::new();
    run(&mut s, "file.new", json!({}));
    run(&mut s, "swatch.create", json!({"name": "Brand Gold", "color": {"c": 0, "m": 20, "y": 60, "k": 10}, "spot": true}));
    run(&mut s, "swatch.create", json!({"name": "Gloss", "color": {"c": 0, "m": 0, "y": 0, "k": 10}, "spot": true}));
    run(&mut s, "ink.options", json!({"ink": "Gloss", "varnish": true}));
    let stops = json!([{"location": 0, "swatch": "Brand Gold"}, {"location": 100, "swatch": "[Paper]"}]);
    run(&mut s, "swatch.create", json!({"name": "Fade", "gradient": {"stops": stops}}));
    for (x, swatch) in [(10, "Brand Gold"), (100, "Fade"), (200, "Gloss")] {
        let id = run(&mut s, "frame.create", json!({"rect": [x, 10, x + 50, 60]}))["id"].clone();
        run(&mut s, "object.fill", json!({"swatch": swatch, "ids": [id]}));
    }
    s
}

#[test]
fn a_job_converts_or_keeps_spots_without_changing_the_document() {
    let dir = tempfile::tempdir().unwrap();
    for in_document in [false, true] {
        let mut s = document();
        run(&mut s, "ink.options", json!({"allToProcess": in_document}));
        run(&mut s, "file.saveAs", json!({"path": dir.path().join(format!("{in_document}.designcraft"))}));
        let state = |s: &Session| {
            let st = s.doc().unwrap();
            (st.doc.clone(), st.is_dirty(), st.history.undo.len())
        };
        let before = state(&s);
        assert!(!before.1, "saved");
        for key in [None, Some(true), Some(false)] {
            let mut params = json!({"created": 1_700_000_000});
            if let Some(all) = key {
                params["allSpotsToProcess"] = json!(all);
            }
            let exported = run(&mut s, "file.exportPdf", params.clone());
            let pdf = base64_decode(exported["base64"].as_str().unwrap());
            let names = |ink: &str| String::from_utf8_lossy(&pdf).contains(ink);
            let case = format!("document {in_document}, job {key:?}");
            assert_eq!(names("/Brand#20Gold"), !key.unwrap_or(in_document), "{case}");
            assert!(names("/Gloss"), "the varnish keeps its plate: {case}");
            params["dryRun"] = json!(true);
            assert_eq!(run(&mut s, "file.print", params)["bytes"], exported["bytes"], "print writes the same PDF: {case}");
        }
        assert!(state(&s) == before, "the document, its modified flag and undo are unchanged");
    }
}

/// Composite CMYK has no spot plates: it converts the spots, also of a job that says to keep them.
#[test]
fn composite_cmyk_converts_the_spots_whatever_the_job_says() {
    let mut s = document();
    let mut size = |all: bool| {
        let params = json!({"created": 1_700_000_000, "colorMode": "cmyk", "allSpotsToProcess": all, "dryRun": true});
        run(&mut s, "file.print", params)["bytes"].clone()
    };
    assert_eq!(size(true), size(false));
}

#[test]
fn a_value_that_is_not_true_or_false_is_refused() {
    let mut s = Session::new();
    run(&mut s, "file.new", json!({}));
    let settings = json!({"allSpotsToProcess": "yes"});
    for (id, params) in [
        ("file.exportPdf", settings.clone()),
        ("file.print", json!({"allSpotsToProcess": "yes", "dryRun": true})),
        ("document.outputSettings", json!({"kind": "pdfExport", "settings": settings.clone()})),
        ("document.outputSettings", json!({"kind": "print", "settings": settings})),
    ] {
        let e = s.execute(id, &params).unwrap_err().to_string();
        assert!(e.contains("`allSpotsToProcess` must be true or false"), "{id} {params}: {e}");
    }
}
