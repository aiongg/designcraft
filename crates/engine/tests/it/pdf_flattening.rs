//! Compatibility and transparency flattening of `file.exportPdf`, read back from the file.

use std::sync::atomic::AtomicBool;

use designcraft_doc::FlattenerSettings;
use designcraft_engine::flattener::{RasterReason, RegionKind, SpreadFlattening, report_spread};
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

fn filled(s: &mut Session, rect: [f64; 4], swatch: &str) -> u64 {
    let id = frame(s, rect);
    s.execute("object.fill", &json!({"swatch": swatch, "ids": [id]})).unwrap();
    id
}

fn report(s: &Session, settings: &FlattenerSettings) -> SpreadFlattening {
    report_spread(&s.doc().unwrap().doc, &s.cache, 0, settings, &AtomicBool::new(false)).unwrap().expect("not cancelled")
}

/// The report lists the transparent object and what lies under it, not what is above it or away
/// from it, and says which text is outlined and why a region is a picture.
#[test]
fn the_report_names_the_objects_flattening_changes_and_why() {
    let mut s = page();
    let settings = FlattenerSettings::default();
    let below = filled(&mut s, [20.0, 20.0, 100.0, 100.0], "[Black]");
    let away = filled(&mut s, [180.0, 180.0, 220.0, 220.0], "[Black]");
    assert!(!report(&s, &settings).flattened, "nothing is transparent yet");
    let glass = filled(&mut s, [60.0, 60.0, 140.0, 140.0], "[Black]");
    s.execute("object.opacity", &json!({"ids": [glass], "opacity": 0.5})).unwrap();
    let above = filled(&mut s, [80.0, 80.0, 90.0, 90.0], "[Black]");

    let r = report(&s, &settings);
    let listed = |r: &SpreadFlattening| r.affected.iter().map(|a| (a.id.0, a.transparent)).collect::<Vec<_>>();
    assert_eq!(listed(&r), [(below, false), (glass, true)], "bottom to top, without {away} and {above}");
    assert!(r.flattened && r.rasterized().count() == 0 && r.vector_pieces() >= 2, "{r:?}");
    let all = FlattenerSettings { raster_vector_balance: 0, ..settings };
    assert_eq!(report(&s, &all).regions.iter().map(|r| r.reason).collect::<Vec<_>>(), [Some(RasterReason::Balance)]);

    // A soft effect is a picture, and text under it is outlined.
    let text = s.execute("frame.create", &json!({"rect": [20, 150, 100, 200], "content": "text", "text": "Hello"})).unwrap()["id"].as_u64().unwrap();
    let soft = filled(&mut s, [40.0, 160.0, 120.0, 190.0], "[Black]");
    s.execute("object.feather", &json!({"ids": [soft], "width": 6})).unwrap();
    let r = report(&s, &settings);
    assert!(r.regions.iter().any(|r| r.kind == RegionKind::Raster && r.reason == Some(RasterReason::Effect)), "{r:?}");
    let outlined: Vec<u64> = r.affected.iter().filter(|a| a.outlined_text).map(|a| a.id.0).collect();
    assert_eq!(outlined, [text]);

    let cancelled = report_spread(&s.doc().unwrap().doc, &s.cache, 0, &settings, &AtomicBool::new(true)).unwrap();
    assert!(cancelled.is_none());
}

/// A yellow rectangle, a cyan one over it at 50 % and a text frame above both.
fn glass(s: &mut Session) -> [u64; 3] {
    let yellow = filled(s, [20.0, 20.0, 120.0, 120.0], "C=0 M=0 Y=100 K=0");
    let cyan = filled(s, [70.0, 70.0, 170.0, 170.0], "C=100 M=0 Y=0 K=0");
    s.execute("object.opacity", &json!({"ids": [cyan], "opacity": 0.5})).unwrap();
    let text = s.execute("frame.create", &json!({"rect": [30, 30, 110, 60], "content": "text", "text": "Above", "caret": false})).unwrap();
    [yellow, cyan, text["id"].as_u64().unwrap()]
}

fn flattening(s: &mut Session, params: Value) -> (Vec<u8>, Value) {
    let r = s.execute("file.exportPdf", &params).unwrap();
    (base64_decode(r["base64"].as_str().unwrap()), r["flattening"].clone())
}

/// COL-T07-S01, S02, S03, S06: PDF 1.3 flattens by itself, into vector pieces, and leaves what is
/// above the transparency alone; 1.4 and later keep it live unless a preset is chosen.
#[test]
fn pdf_1_3_flattens_by_itself_and_later_versions_when_asked() {
    let mut s = page();
    glass(&mut s);
    let saved = serde_json::to_value(&s.doc().unwrap().doc).unwrap();
    let (pdf, r) = flattening(&mut s, json!({"compatibility": "1.3"}));
    assert_eq!(versions(&pdf), ("1.3".to_owned(), "1.3".to_owned()));
    let text = String::from_utf8_lossy(&pdf);
    assert!(!designcraft_pdf::has_transparency(&pdf) && !text.contains("/Transparency"));
    assert!(text.contains("/FontFile"), "the text above stays text");
    assert_eq!((&r["reason"], &r["exact"]), (&json!("compatibility"), &json!(true)));
    assert_eq!(
        (&r["totals"]["regionsRaster"], &r["totals"]["regionsVector"], &r["totals"]["outlinedText"]),
        (&json!(0), &json!(3), &json!(0)),
        "{r}"
    );
    assert_eq!(serde_json::to_value(&s.doc().unwrap().doc).unwrap(), saved);

    for version in ["1.4", "1.7"] {
        let (pdf, r) = flattening(&mut s, json!({"compatibility": version}));
        assert!(designcraft_pdf::has_transparency(&pdf), "{version}");
        assert_eq!((&r["reason"], &r["spreads"][0]["flattened"]), (&json!("none"), &json!(false)));
    }
    for flatten in [json!("low"), json!(72)] {
        let (pdf, r) = flattening(&mut s, json!({"flatten": flatten}));
        assert!(!designcraft_pdf::has_transparency(&pdf), "{flatten}");
        assert_eq!((&r["reason"], &r["preset"]["name"].is_string()), (&json!("preset"), &true), "{r}");
    }
}

/// COL-T07-S16: the preview reports what the export does, in both blend spaces.
#[test]
fn the_preview_reports_what_the_export_does() {
    for blend in ["cmyk", "rgb"] {
        let mut s = page();
        let [yellow, cyan, text] = glass(&mut s);
        s.execute("edit.transparencyBlendSpace", &json!({"space": blend})).unwrap();
        let preview = s.execute("file.flattenerPreview", &json!({"flatten": "medium"})).unwrap();
        let (pdf, export) = flattening(&mut s, json!({"flatten": "medium"}));
        for key in ["regions", "transparent", "affected", "picturesOnly"] {
            assert_eq!(preview["spreads"][0][key], export["spreads"][0][key], "{blend} {key}");
        }
        assert_eq!((&preview["exact"], &export["exact"]), (&json!(false), &json!(true)));
        let affected = export["spreads"][0]["affected"].as_array().unwrap();
        assert!(affected.contains(&json!(yellow)) && affected.contains(&json!(cyan)) && !affected.contains(&json!(text)), "{blend}: {affected:?}");
        assert_eq!(export["spreads"][0]["regions"][0]["kind"], json!(if blend == "rgb" { "raster" } else { "vector" }));
        assert!(!designcraft_pdf::has_transparency(&pdf), "{blend}");
    }
}

/// COL-T07-S18: at PDF 1.3 nothing is left transparent in an RGB document either, a picture's own
/// alpha channel and a threaded frame's included, and flattening adds no CMYK.
#[test]
fn an_rgb_document_flattens_to_rgb_pictures() {
    let mut s = page();
    s.execute("edit.transparencyBlendSpace", &json!({"space": "rgb"})).unwrap();
    s.execute("swatch.create", &json!({"name": "Gold", "spot": true, "color": {"c": 0, "m": 20, "y": 80, "k": 10}})).unwrap();
    filled(&mut s, [20.0, 20.0, 100.0, 100.0], "Gold");
    let frame = s.execute("frame.create", &json!({"rect": [30, 30, 90, 60], "content": "text", "text": "Under", "caret": false})).unwrap();
    let shade = filled(&mut s, [50.0, 40.0, 140.0, 140.0], "[Black]");
    s.execute("object.opacity", &json!({"ids": [shade], "opacity": 0.5})).unwrap();
    let mut png = Vec::new();
    let half = image::RgbaImage::from_pixel(4, 4, image::Rgba([200, 30, 30, 128]));
    half.write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png).unwrap();
    let png = designcraft_engine::cmd::base64_encode(&png);
    s.execute("file.place", &json!({"base64": png, "name": "half.png", "x": 170, "y": 170, "width": 40})).unwrap();
    let r = s.execute("file.exportPdf", &json!({"compatibility": "1.3"})).unwrap();
    let pdf = base64_decode(r["base64"].as_str().unwrap());
    assert!(pdf.starts_with(b"%PDF-1.3") && !designcraft_pdf::has_transparency(&pdf));
    assert_eq!(r["flattening"]["totals"]["regionsVector"], json!(0));
    let warnings = r["warnings"].to_string();
    assert!(warnings.contains("Gold") && warnings.contains(&format!("ids {}", frame["id"])), "{warnings}");
}
