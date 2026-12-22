//! Lab colours through the commands: stored as entered, refused out of range, checked against the
//! press.

use designcraft_color::{Color, SwatchValue, cms};
use designcraft_engine::{Session, colormgmt};
use serde_json::{Value, json};

/// A document with a selected box.
fn boxed() -> (Session, u64) {
    let mut s = Session::new();
    s.execute("file.new", &json!({})).unwrap();
    let id = s.execute("frame.create", &json!({"rect": [0, 0, 50, 50]})).unwrap()["id"].as_u64().unwrap();
    s.execute("selection.set", &json!({"ids": [id]})).unwrap();
    (s, id)
}

fn fill(s: &Session, id: u64) -> Option<Color> {
    let d = &s.doc().unwrap().doc;
    d.resolve_color(&d.item(designcraft_doc::ItemId(id)).unwrap().fill.swatch, 1.0)
}

#[test]
fn a_lab_colour_is_stored_as_entered_and_survives_saving() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("lab.designcraft");
    let (mut s, id) = boxed();
    let entered = json!({"model": "lab", "l": 60, "a": 40, "b": -30.5});
    s.execute("object.color", &json!({"color": entered})).unwrap();
    let plum = Color::lab(60.0, 40.0, -30.5);
    assert_eq!(fill(&s, id), Some(plum));
    // The form a saved document holds.
    assert_eq!(json!(plum), json!({"model": "lab", "l": 60.0, "a": 40.0, "b": -30.5}));
    s.execute("swatch.create", &json!({"name": "Plum", "color": entered})).unwrap();
    s.execute("file.saveAs", &json!({"path": path})).unwrap();

    let mut back = Session::new();
    back.execute("file.open", &json!({"path": path})).unwrap();
    assert_eq!(fill(&back, id), Some(plum));
    let saved = back.doc().unwrap().doc.swatch("Plum").map(|w| w.value.clone());
    assert!(matches!(saved, Some(SwatchValue::Color { color, .. }) if color == plum), "{saved:?}");
}

/// The value name of a Lab colour shows whole units: colours it can't tell apart keep their own values and swatches, and
/// a rounding error away is the same colour.
#[test]
fn lab_colours_that_share_a_name_keep_their_own_values() {
    let (mut s, id) = boxed();
    let mut apply = |l: f64| {
        let r = s.execute("object.color", &json!({"color": {"model": "lab", "l": l, "a": 40, "b": -30}})).unwrap();
        (r["swatch"].as_str().unwrap().to_string(), fill(&s, id))
    };
    let (whole, _) = apply(60.0);
    let (finer, stored) = apply(60.4);
    assert_ne!(finer, whole);
    assert_eq!(stored, Some(Color::lab(60.4, 40.0, -30.0)));
    assert_eq!(apply(60.401).0, finer);
    assert_eq!(apply(60.0).0, whole);
}

/// Two RGB colours outside sRGB can look the same on screen; each keeps the document's own numbers.
#[test]
fn rgb_colours_that_look_alike_keep_their_own_numbers_in_a_wide_gamut_document() {
    let _settings = colormgmt::lock_settings();
    let (mut s, id) = boxed();
    s.execute("color.assignProfiles", &json!({"rgb": cms::ADOBE_RGB})).unwrap();
    let (first, second) = (Color::rgb(0.0, 1.0, 0.0), Color::rgb(0.1, 1.0, 0.0));
    s.execute("object.color", &json!({"color": first})).unwrap();
    assert_eq!(first.to_hex(), second.to_hex(), "alike on screen");
    s.execute("object.color", &json!({"color": second})).unwrap();
    assert_eq!(fill(&s, id), Some(second));
}

/// Halfway between two colours that share no numbers lies halfway between what the screen shows of them, whatever the
/// document's RGB profile.
#[test]
fn colours_of_two_models_blend_on_screen_in_a_wide_gamut_document() {
    let _settings = colormgmt::lock_settings();
    let (mut s, _) = boxed();
    s.execute("color.assignProfiles", &json!({"rgb": cms::ADOBE_RGB})).unwrap();
    assert!(!cms::active().rgb_is_srgb());
    let lab = Color::lab(55.0, 60.0, 40.0);
    for other in [lab, Color::cmyk(0.0, 0.2, 0.9, 0.0), Color::rgb(0.2, 0.6, 0.3), Color::gray(0.4)] {
        let (a, b, got) = (lab.to_rgb(), other.to_rgb(), lab.lerp(&other, 0.5).to_rgb());
        for i in 0..3 {
            assert!((got[i] - (a[i] + b[i]) / 2.0).abs() < 0.01, "{other:?}: {got:?} is not halfway between {a:?} and {b:?}");
        }
    }
}

#[test]
fn a_colour_with_a_bad_field_names_it_and_changes_nothing() {
    let (mut s, id) = boxed();
    let before = fill(&s, id);
    for (color, field) in [
        (json!({"model": "lab", "l": 150, "a": 0, "b": 0}), "lab: l"),
        (json!({"model": "lab", "l": 50, "a": -200, "b": 0}), "lab: a"),
        (json!({"model": "lab", "l": 50, "a": 0}), "lab: b"),
        (json!({"model": "lab", "l": 50, "a": 0, "b": "20"}), "lab: b"),
        (json!({"model": "hsb", "h": 400, "s": 0.5, "b": 0.5}), "hsb: h"),
        (json!({"model": "hsb", "h": 40, "s": 50, "b": 0.5}), "hsb: s"),
        (json!({"model": "cmyk", "c": 1.2, "m": 0, "y": 0, "k": 0}), "cmyk: c"),
        (json!({"model": "rgb", "r": 0, "g": 0}), "rgb: b"),
        (json!({"model": "gray", "k": -1}), "gray: k"),
        (json!({"model": "hsl", "h": 40, "s": 0.5, "l": 0.5}), "model is"),
        (json!({"c": 10, "m": 20, "y": 30}), "(k is"),
    ] {
        let stops = json!([{"location": 0, "color": color}, {"location": 100, "color": "#000000"}]);
        for (command, params) in [
            ("object.color", json!({"color": color})),
            ("swatch.create", json!({"color": color})),
            ("swatch.create", json!({"gradient": {"stops": stops}})),
            ("object.gradient", json!({"stops": stops})),
        ] {
            let e = s.execute(command, &params).unwrap_err().to_string();
            assert!(e.contains(field), "{command} {color}: {e}");
        }
        assert_eq!(fill(&s, id), before, "{color}");
    }
}

/// HSB numbers belong to the document's RGB, so they read back as entered under any RGB profile.
#[test]
fn an_hsb_colour_reads_back_as_entered_in_a_wide_gamut_document() {
    let _settings = colormgmt::lock_settings();
    let (mut s, id) = boxed();
    s.execute("color.assignProfiles", &json!({"rgb": cms::ADOBE_RGB})).unwrap();
    s.execute("object.color", &json!({"color": {"model": "hsb", "h": 200, "s": 0.8, "b": 0.7}})).unwrap();
    let back = s.execute("color.convert", &json!({"color": fill(&s, id), "to": "hsb"})).unwrap();
    let near = |key: &str, want: f64, within: f64| (back[key].as_f64().unwrap() - want).abs() < within;
    assert!(near("h", 200.0, 0.1) && near("s", 0.8, 1e-3) && near("b", 0.7, 1e-3), "{back}");
}

#[test]
fn the_gamut_query_offers_a_printable_colour_only_for_one_that_is_not() {
    let _settings = colormgmt::lock_settings();
    let mut s = Session::new();
    let gamut = |s: &mut Session, color: Value| s.execute("color.gamut", &json!({"color": color})).unwrap();
    let green = json!({"model": "rgb", "r": 0, "g": 1, "b": 0});
    let out = gamut(&mut s, green.clone());
    assert!(out["outOfGamut"] == true && out["nearest"]["model"] == "cmyk", "{out}");
    let vivid = gamut(&mut s, json!({"model": "lab", "l": 70, "a": 80, "b": 60}));
    assert_eq!(vivid["outOfGamut"], true, "{vivid}");
    for printable in [out["nearest"].clone(), json!({"c": 100, "m": 0, "y": 100, "k": 0}), json!({"model": "gray", "k": 0.5})] {
        let check = gamut(&mut s, printable);
        assert!(check["outOfGamut"] == false && check["nearest"].is_null(), "{check}");
    }
    let off = cms::ColorSettings { enabled: false, ..cms::working() };
    cms::set_working(&off).unwrap();
    let unmanaged = gamut(&mut s, green);
    assert!(unmanaged["outOfGamut"] == false && unmanaged["nearest"].is_null(), "colour management off: {unmanaged}");
}

/// A gradient between two equal Lab stops is flat, wherever its midpoint is and whatever it is written into.
#[test]
fn equal_lab_stops_stay_flat() {
    let _settings = colormgmt::lock_settings();
    let mut s = Session::new();
    s.execute("file.new", &json!({"width": 300, "height": 200, "facingPages": false})).unwrap();
    s.execute("color.assignProfiles", &json!({"rgb": cms::ADOBE_RGB})).unwrap();
    let lab = json!({"model": "lab", "l": 55, "a": 45, "b": 25});
    let stops = json!([{"location": 0, "color": lab, "midpoint": 30}, {"location": 100, "color": lab}]);
    s.execute("swatch.create", &json!({"name": "Flat", "gradient": {"stops": stops}})).unwrap();
    let id = s.execute("frame.create", &json!({"rect": [40, 40, 240, 140]})).unwrap()["id"].clone();
    s.execute("object.fill", &json!({"swatch": "Flat", "ids": [id]})).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("flat.pdf");
    let to = |destination: &str| json!({"conversion": "destination", "destination": destination});
    for output in [Value::Null, to(cms::SRGB), to(cms::COATED_FOGRA39)] {
        s.execute("file.exportPdf", &json!({"path": path, "output": output})).unwrap();
        let pages = designcraft_render::PrintPages::open(&std::fs::read(&path).unwrap()).unwrap();
        let seen = pages.render_rgb(0, (300, 200)).unwrap();
        // The frame runs from 40 to 240: its left end and its midpoint.
        let [end, middle] = [43, 100].map(|x: usize| [0, 1, 2].map(|c| i32::from(seen[(90 * 300 + x) * 3 + c])));
        assert!(end.iter().zip(middle).all(|(a, b)| (a - b).abs() <= 3), "{output}: {end:?} at the end, {middle:?} at the midpoint");
    }
}
