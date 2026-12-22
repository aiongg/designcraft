//! Simulate Overprint in Export PDF.

use designcraft_color::cms::SRGB;
use designcraft_engine::Session;
use designcraft_engine::cmd::base64_decode;
use serde_json::{Value, json};

const PAGE: (f64, f64) = (180.0, 120.0);
/// Where only the lower square, both, and only the upper one lie.
const LOWER: (f64, f64) = (30.0, 60.0);
const BOTH: (f64, f64) = (85.0, 60.0);
const UPPER: (f64, f64) = (150.0, 60.0);

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

/// Two pages; on the first a cyan square under one in the spot "Gold", which overprints it.
fn document() -> Session {
    let mut s = Session::new();
    run(&mut s, "file.new", json!({"width": PAGE.0, "height": PAGE.1, "pages": 2, "facingPages": false}));
    run(&mut s, "swatch.create", json!({"name": "C", "color": {"c": 100, "m": 0, "y": 0, "k": 0}}));
    run(&mut s, "swatch.create", json!({"name": "Gold", "color": {"c": 0, "m": 20, "y": 80, "k": 10}, "spot": true}));
    for (rect, swatch) in [([10, 10, 110, 110], "C"), ([60, 10, 170, 110], "Gold")] {
        let id = run(&mut s, "frame.create", json!({"rect": rect}))["id"].clone();
        run(&mut s, "object.fill", json!({"swatch": swatch, "ids": [id]}));
        run(&mut s, "object.attributes", json!({"overprintFill": true, "ids": [id]}));
    }
    s
}

/// A page at two pixels a point.
struct Seen(Vec<u8>);

impl Seen {
    /// The sum of the red, green and blue at a point: less is darker.
    fn at(&self, (x, y): (f64, f64)) -> i32 {
        let at = ((y * 2.0) as usize * (PAGE.0 as usize * 2) + (x * 2.0) as usize) * 3;
        self.0[at..at + 3].iter().map(|v| i32::from(*v)).sum()
    }
}

/// Page 1 of an export with `p`, and the export's warnings.
fn exported(s: &mut Session, p: Value) -> (Seen, Vec<String>) {
    let result = run(s, "file.exportPdf", p);
    let pages = designcraft_render::PrintPages::open(&base64_decode(result["base64"].as_str().unwrap())).unwrap();
    assert_eq!((pages.sizes(), &result["pages"]), (vec![PAGE; 2], &json!(2)));
    let pixels = pages.render_rgb(0, (PAGE.0 as u32 * 2, PAGE.1 as u32 * 2)).unwrap();
    let warnings = result["warnings"].as_array().unwrap().iter().map(|w| w.as_str().unwrap().to_owned()).collect();
    (Seen(pixels), warnings)
}

#[test]
fn overprinting_inks_mix_in_the_exported_pages() {
    let mut s = document();
    let srgb = json!({"conversion": "destination", "destination": SRGB});
    let told = |warnings: &[String]| warnings.iter().any(|w| w.starts_with("Simulate Overprint: pages are written as pictures."));

    let (plain, warnings) = exported(&mut s, json!({"output": srgb}));
    assert!(!told(&warnings) && (plain.at(BOTH) - plain.at(UPPER)).abs() < 15, "an RGB file knocks out what lies below");
    let (mixed, warnings) = exported(&mut s, json!({"output": srgb, "simulateOverprint": true}));
    assert!(told(&warnings), "{warnings:?}");
    let [lower, both, upper] = [LOWER, BOTH, UPPER].map(|at| mixed.at(at));
    assert!(both + 60 < upper.min(lower), "{lower} {both} {upper}");

    // Stored with the document, it applies as given.
    run(&mut s, "document.outputSettings", json!({"kind": "pdfExport", "settings": {"output": srgb, "simulateOverprint": true}}));
    assert!(told(&exported(&mut s, json!({"useDocumentSettings": true})).1), "a stored setting is used");
}

#[test]
fn it_is_refused_where_the_pages_cannot_be_rgb_pictures() {
    let mut s = document();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("out.pdf");
    let before = (s.doc().unwrap().doc.clone(), s.doc().unwrap().history.undo.len());
    let srgb = json!({"conversion": "destination", "destination": SRGB});
    for (key, value, why) in [
        ("standard", json!("x1a"), "can't be combined with a PDF/X standard"),
        ("standard", json!("x4"), "can't be combined with a PDF/X standard"),
        ("standard", json!("a2b"), "can't be combined with PDF/A-2b"),
        ("output", json!({"conversion": "destination"}), "use an sRGB output destination"),
        ("output", json!({"conversion": "none", "destination": SRGB}), "use an sRGB output destination"),
        ("output", json!(null), "use an sRGB output destination"),
        ("simulateOverprint", json!("yes"), "`simulateOverprint` must be true or false"),
    ] {
        let mut settings = json!({"output": srgb, "simulateOverprint": true});
        settings[key] = value;
        let refused = s.execute("document.outputSettings", &json!({"kind": "pdfExport", "settings": settings.clone()})).unwrap_err().to_string();
        assert!(refused.contains(why), "stored {settings}: {refused}");
        settings["path"] = json!(path);
        let refused = s.execute("file.exportPdf", &settings).unwrap_err().to_string();
        assert!(refused.contains(why), "{settings}: {refused}");
    }
    assert!(!path.exists(), "nothing is written");
    assert!(before == (s.doc().unwrap().doc.clone(), s.doc().unwrap().history.undo.len()), "nothing changes");
}

/// The file has the version asked for, live transparency or not, and a password protects the pictures.
#[test]
fn the_pictures_come_in_the_version_asked_for_and_can_be_protected() {
    let mut s = document();
    let export = |s: &mut Session, more: Value| {
        let mut p = json!({"output": {"conversion": "destination", "destination": SRGB}, "simulateOverprint": true});
        p.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        let result = run(s, "file.exportPdf", p);
        let bytes = base64_decode(result["base64"].as_str().unwrap());
        (bytes, result)
    };
    for version in ["1.3", "1.4", "1.5", "1.6", "1.7"] {
        let (bytes, _) = export(&mut s, json!({"compatibility": version}));
        assert!(bytes.starts_with(format!("%PDF-{version}").as_bytes()), "{version}");
        assert_eq!(designcraft_render::pdf_page_count(&bytes), Some(2), "{version}");
    }
    let (bytes, result) = export(&mut s, json!({"compatibility": "1.6", "security": {"openPassword": "open"}}));
    assert_eq!(result["encrypted"], true, "{result}");
    assert!(designcraft_render::PrintPages::open(&bytes).is_err(), "it doesn't open without the password");
}

/// A layer that starts hidden in the PDF isn't in the pictures, which can't show it later.
#[test]
fn a_layer_that_starts_hidden_is_not_in_the_pictures() {
    let mut s = document();
    let blank = (175.0, 115.0);
    let p =
        json!({"output": {"conversion": "destination", "destination": SRGB}, "simulateOverprint": true, "createLayers": true, "exportLayers": "all"});
    let before = exported(&mut s, p.clone()).0.at(blank);
    let id = run(&mut s, "layer.new", json!({"name": "Draft"}))["id"].clone();
    run(&mut s, "layer.activate", json!({"id": id}));
    let item = run(&mut s, "frame.create", json!({"rect": [171, 111, 180, 120]}))["id"].clone();
    run(&mut s, "object.fill", json!({"swatch": "[Black]", "ids": [item]}));
    assert!(exported(&mut s, p.clone()).0.at(blank) + 300 < before, "shown, it is there");
    run(&mut s, "layer.set", json!({"id": id, "visible": false}));
    assert_eq!(exported(&mut s, p).0.at(blank), before);
}

mod images {
    use super::*;

    /// The first image of an export, two pixels a point, laid over white.
    struct Image(image::RgbaImage);

    impl Image {
        fn sum(&self, (x, y): (f64, f64)) -> i32 {
            self.0.get_pixel((x * 2.0) as u32, (y * 2.0) as u32).0[..3].iter().map(|v| i32::from(*v)).sum()
        }
    }

    fn image(s: &mut Session, id: &str, p: Value) -> (Image, Value) {
        let mut p = p;
        p["ppi"] = json!(144);
        let result = run(s, id, p);
        let bytes = base64_decode(result["images"][0]["base64"].as_str().unwrap());
        (Image(designcraft_images::decode_rgba(&bytes).unwrap()), result)
    }

    /// Whether the overlap of the squares is darker than either, by more than JPEG or a conversion to CMYK changes.
    fn mixes(image: &Image, (dx, dy): (f64, f64)) -> bool {
        let [lower, both, upper] = [LOWER, BOTH, UPPER].map(|(x, y)| image.sum((x + dx, y + dy)));
        both + 60 < upper.min(lower)
    }

    /// Pages in every format and color space, spreads and an area, each at the size it has without the option.
    #[test]
    fn overprinting_inks_mix_in_every_kind_of_image() {
        let mut s = document();
        let area = [-20.0, -10.0, PAGE.0 + 5.0, PAGE.1 + 15.0];
        for (id, p, by) in [
            ("file.exportPng", json!({"pages": "1"}), (0.0, 0.0)),
            ("file.exportPng", json!({"pages": "1", "colorSpace": "gray"}), (0.0, 0.0)),
            ("file.exportJpeg", json!({"pages": "1", "quality": 100}), (0.0, 0.0)),
            ("file.exportTiff", json!({"pages": "1", "spreads": true}), (0.0, 0.0)),
            ("file.exportTiff", json!({"area": area, "spread": 0}), (20.0, 10.0)),
            ("file.exportTiff", json!({"area": [20, 20, 160, 100], "spread": 0}), (-20.0, -20.0)),
        ] {
            let (plain, _) = image(&mut s, id, p.clone());
            let mut p = p;
            p["simulateOverprint"] = json!(true);
            let (mixed, _) = image(&mut s, id, p.clone());
            assert_eq!(plain.0.dimensions(), mixed.0.dimensions(), "{id} {p}");
            assert!(!mixes(&plain, by) && mixes(&mixed, by), "{id} {p}");
        }
        let cmyk = run(&mut s, "file.exportTiff", json!({"pages": "1", "colorSpace": "cmyk", "simulateOverprint": true}));
        assert_eq!(cmyk["images"][0]["colorSpace"], "cmyk");
    }

    /// Selected objects mix with each other, are drawn on white, and nothing else is drawn, also when they are in a group.
    #[test]
    fn selected_objects_are_simulated_on_their_own() {
        let mut s = document();
        let doc = |s: &Session| s.doc().unwrap().doc.clone();
        let ids: Vec<u64> = doc(&s).spreads[0].items.iter().map(|it| it.id.0).collect();
        let over = run(&mut s, "frame.create", json!({"rect": [0, 0, PAGE.0, PAGE.1]}))["id"].clone();
        run(&mut s, "object.fill", json!({"swatch": "[Black]", "ids": [over]}));
        let sent = |ids: &[u64]| json!({"items": ids, "simulateOverprint": true});

        let (both, result) = image(&mut s, "file.exportPng", sent(&ids));
        let rect: Vec<f64> = result["images"][0]["rect"].as_array().unwrap().iter().map(|v| v.as_f64().unwrap()).collect();
        assert!(mixes(&both, (-rect[0], -rect[1])));
        assert!(both.0.pixels().all(|px| px.0[3] == 255), "on white paper");

        let (gold, _) = image(&mut s, "file.exportPng", sent(&ids[1..]));
        let across = |x: f64| gold.sum((x, 50.0));
        assert!((across(25.0) - across(90.0)).abs() < 6, "the square below isn't drawn");

        run(&mut s, "selection.set", json!({"ids": ids}));
        run(&mut s, "object.group", json!({}));
        let (inside, _) = image(&mut s, "file.exportPng", sent(&ids[1..]));
        assert!(inside.0 == gold.0, "an object of a group is what it is outside one");
    }

    #[test]
    fn it_is_refused_where_inks_cannot_be_shown_on_paper() {
        let mut s = document();
        for (p, says) in [
            (json!({"transparent": true}), "transparent"),
            (json!({"antiAlias": false}), "antiAlias"),
            (json!({"area": [0, 0, 50, 50], "spread": {"kind": "parent", "index": 0}}), "parent page"),
        ] {
            let mut p = p;
            p["simulateOverprint"] = json!(true);
            let e = s.execute("file.exportPng", &p).unwrap_err().to_string();
            assert!(e.contains("simulateOverprint") && e.contains(says), "{p}: {e}");
        }
    }

    /// An image wider than plates can be is still the size asked for, and the export says that it was enlarged.
    #[test]
    fn a_large_image_keeps_its_size_and_says_it_was_enlarged() {
        let mut s = document();
        let result = run(&mut s, "file.exportJpeg", json!({"area": [0, 0, PAGE.0, 2], "spread": 0, "width": 9000, "simulateOverprint": true}));
        assert_eq!(result["images"][0]["width"], 9000);
        assert!(result["warnings"].as_array().unwrap().iter().any(|w| w.as_str().unwrap().contains("enlarges it")), "{}", result["warnings"]);
    }
}
