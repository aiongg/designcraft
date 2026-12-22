//! Pages on a hidden spread are left out of what an export writes, and the result says how many.

use std::io::Read;
use std::sync::Arc;

use designcraft_doc::{ParaFormat, SpreadRef};
use designcraft_engine::Session;
use designcraft_engine::cmd::base64_decode;
use designcraft_geom::Rect;
use serde_json::{Value, json};

/// Pages 1, 2-3 and 4-5 with a word on each spread; the middle spread is hidden.
fn middle_hidden() -> Session {
    let mut s = Session::new();
    s.execute("file.new", &json!({"pages": 5, "facingPages": true})).unwrap();
    let d = Arc::make_mut(&mut s.doc_mut().unwrap().doc);
    let layer = d.default_layer();
    for (spread, word) in ["Alder", "Birch", "Cedar"].into_iter().enumerate() {
        let left = d.spreads[spread].pages[0].bounds().x0 + 72.0;
        d.add_text_frame(SpreadRef::Doc(spread), Rect::new(left, 72.0, left + 200.0, 200.0), layer, word, ParaFormat::default()).unwrap();
    }
    assert_eq!(d.spreads.len(), 3);
    Arc::make_mut(&mut d.spreads[1]).hidden = true;
    s
}

fn bytes(r: &Value) -> Vec<u8> {
    base64_decode(r["base64"].as_str().unwrap())
}

/// Every text file of an EPUB, one after the other.
fn epub_text(r: &Value) -> String {
    let mut z = zip::ZipArchive::new(std::io::Cursor::new(bytes(r))).unwrap();
    let mut out = String::new();
    for i in 0..z.len() {
        let mut part = Vec::new();
        z.by_index(i).unwrap().read_to_end(&mut part).unwrap();
        out.push_str(&String::from_utf8(part).unwrap_or_default());
    }
    out
}

#[test]
fn epub_and_html_hold_nothing_of_a_hidden_spread() {
    let mut s = middle_hidden();
    let html = s.execute("file.exportHtml", &json!({})).unwrap();
    let epub = s.execute("file.exportEpub", &json!({})).unwrap();
    let fixed = s.execute("file.exportFixedEpub", &json!({})).unwrap();
    for (r, text) in [(&html, html["text"].as_str().unwrap().to_string()), (&epub, epub_text(&epub)), (&fixed, epub_text(&fixed))] {
        assert!(text.contains("Alder") && text.contains("Cedar"), "{text}");
        assert!(!text.contains("Birch"), "{text}");
        assert_eq!(r["skippedHidden"], 2);
    }
    assert_eq!(fixed["pages"], 3);
    assert!(epub_text(&fixed).contains("page4.xhtml"), "a page keeps its number");

    for sp in &mut Arc::make_mut(&mut s.doc_mut().unwrap().doc).spreads {
        Arc::make_mut(sp).hidden = false;
    }
    let shown = s.execute("file.exportHtml", &json!({})).unwrap();
    assert!(shown["text"].as_str().unwrap().contains("Birch"));
    assert!(shown.get("skippedHidden").is_none());
}
