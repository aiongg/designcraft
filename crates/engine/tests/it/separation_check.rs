//! Preparing a document for separation: the job check, the conversion of its RGB colours and the
//! screen rulings.

use designcraft_color::{Color, Swatch, SwatchValue};
use designcraft_engine::{Session, colormgmt};
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, params: Value) -> Value {
    s.execute(id, &params).unwrap_or_else(|e| panic!("{id} {params}: {e}"))
}

/// A frame of 100 pt filled with `fill`, the `n`th of a row.
fn frame(s: &mut Session, n: u32, fill: Value) -> Value {
    let x = 40 + 120 * n;
    let id = run(s, "frame.create", json!({"rect": [x, 72, x + 100, 172]}))["id"].clone();
    let mut params = fill;
    params["ids"] = json!([id]);
    run(s, if params.get("swatch").is_some() { "object.fill" } else { "object.color" }, params);
    id
}

/// A frame in the RGB swatch "Brand", one in an unnamed RGB colour, spots "Gold" and "METALLIC GOLD" of
/// one colour, "Silver" printing on Gold's plate, and an RGB swatch that is locked.
fn document() -> Session {
    let mut s = Session::new();
    run(&mut s, "file.new", json!({}));
    run(&mut s, "swatch.create", json!({"name": "Brand", "color": [200, 40, 30]}));
    let gold = json!({"c": 0, "m": 30, "y": 90, "k": 10});
    for (name, color) in [("Gold", gold.clone()), ("METALLIC GOLD", gold), ("Silver", json!({"c": 20, "m": 15, "y": 10, "k": 30}))] {
        run(&mut s, "swatch.create", json!({"name": name, "spot": true, "color": color}));
    }
    run(&mut s, "ink.options", json!({"ink": "Silver", "alias": "Gold"}));
    s.edit(|d, _| {
        d.swatches.push(Swatch { locked: true, ..Swatch::color("House", Color::rgb(0.1, 0.5, 0.2)) });
        Ok(())
    })
    .unwrap();
    frame(&mut s, 0, json!({"swatch": "Brand"}));
    frame(&mut s, 1, json!({"color": [10, 90, 220]}));
    for (n, spot) in ["Gold", "METALLIC GOLD", "Silver"].into_iter().enumerate() {
        let y = 500 + 60 * n;
        let id = run(&mut s, "frame.create", json!({"rect": [40, y, 90, y + 50]}))["id"].clone();
        run(&mut s, "object.fill", json!({"swatch": spot, "ids": [id]}));
    }
    s
}

fn notes(s: &mut Session, params: Value) -> Vec<Value> {
    run(s, "prepress.separationCheck", params)["notes"].as_array().unwrap().clone()
}

fn note(s: &mut Session, kind: &str) -> Option<Value> {
    notes(s, json!({})).into_iter().find(|n| n["kind"] == kind)
}

fn color(s: &Session, swatch: &str) -> Color {
    s.doc().unwrap().doc.resolve_color(swatch, 1.0).unwrap_or_else(|| panic!("no {swatch}"))
}

fn fill(s: &Session, id: &Value) -> Color {
    let doc = &s.doc().unwrap().doc;
    color(s, &doc.item(designcraft_doc::ItemId(id.as_u64().unwrap())).unwrap().fill.swatch)
}

#[test]
fn the_job_check_lists_each_thing_once_with_the_warnings_first_and_changes_nothing() {
    let mut s = document();
    // Only the first prints: the second is on the pasteboard, the third is nonprinting.
    for (rect, nonprinting) in [([280, 72, 380, 172], false), ([-300, 72, -200, 172], false), ([72, 300, 172, 400], true)] {
        let id = run(&mut s, "frame.create", json!({"rect": rect}))["id"].as_u64().unwrap();
        run(&mut s, "object.fill", json!({"swatch": "Gold", "ids": [id]}));
        s.edit(|d, _| {
            let it = d.item_mut(designcraft_doc::ItemId(id)).unwrap();
            (it.fill.overprint, it.nonprinting) = (true, nonprinting);
            Ok(())
        })
        .unwrap();
    }

    let before = s.doc().unwrap().doc.clone();
    let found = notes(&mut s, json!({}));
    let kinds: Vec<&str> = found.iter().map(|n| n["kind"].as_str().unwrap()).collect();
    assert_eq!(kinds, ["rgbColor", "spotDuplicate", "spotConverted", "overprint", "trapping", "flattener"]);
    let severities: Vec<&str> = found.iter().map(|n| n["severity"].as_str().unwrap()).collect();
    assert!(severities.is_sorted_by_key(|s| *s != "warning"), "{severities:?}");
    assert_eq!((&found[0]["swatches"], &found[0]["unnamed"], &found[0]["locked"]), (&json!(1), &json!(1), &json!(0)), "{}", found[0]);
    assert_eq!(found[0]["items"], json!([{"swatch": "Brand"}]));
    assert_eq!(found[1]["items"], json!([{"inks": ["Gold", "METALLIC GOLD"]}]));
    assert_eq!(found[2]["items"], json!([{"ink": "Silver", "target": "Gold"}]));
    assert_eq!(found[3]["count"], 1, "only what prints: {}", found[3]);
    assert!(std::sync::Arc::ptr_eq(&before, &s.doc().unwrap().doc), "a query");

    // A flattener loses inks, so it is a warning.
    let flat = notes(&mut s, json!({"flatten": "high"}));
    assert_eq!(flat.iter().filter(|n| n["kind"] == "flattener").map(|n| &n["severity"]).collect::<Vec<_>>(), ["warning"]);
}

#[test]
fn rgb_swatches_become_cmyk_in_place_and_the_note_goes() {
    let _settings = colormgmt::lock_settings();
    let mut s = document();
    run(&mut s, "swatch.create", json!({"name": "Leaf", "color": {"model": "lab", "l": 50, "a": -40, "b": 30}}));
    run(&mut s, "swatch.create", json!({"name": "Neon", "spot": true, "color": [255, 20, 120]}));
    s.edit(|d, _| {
        let tint = SwatchValue::Tint { base: "Brand".into(), tint: 0.5 };
        d.swatches.push(Swatch { value: tint, ..Swatch::color("Brand Half", Color::BLACK) });
        d.swatches.push(Swatch { named: false, ..Swatch::color("R=0 G=128 B=128", Color::rgb(0.0, 0.5, 0.5)) });
        Ok(())
    })
    .unwrap();
    let by_value = frame(&mut s, 2, json!({"swatch": "R=0 G=128 B=128"}));
    let half = frame(&mut s, 3, json!({"swatch": "Brand Half"}));
    let kept = ["Leaf", "Neon", "Gold", "House"].map(|name| (name, color(&s, name)));
    let is_cmyk = |c: Color| matches!(c, Color::Cmyk { .. });

    let r = run(&mut s, "prepress.convertRgbToCmyk", json!({}));
    assert_eq!((&r["swatches"], &r["unnamed"], &r["skippedLocked"]), (&json!(2), &json!(0), &json!(["House"])), "{r}");
    assert!(is_cmyk(color(&s, "Brand")), "under its own name");
    assert!(is_cmyk(fill(&s, &half)), "a tint follows its base");
    assert!(is_cmyk(fill(&s, &by_value)), "the frame follows the swatch to its new name");
    assert!(s.doc().unwrap().doc.swatch("R=0 G=128 B=128").is_none(), "the name says the colour's values");
    for (name, before) in kept {
        assert_eq!(color(&s, name), before, "{name}");
    }
    let left = note(&mut s, "rgbColor").unwrap();
    assert_eq!((&left["swatches"], &left["unnamed"]), (&json!(0), &json!(1)), "the unnamed colour is left: {left}");

    run(&mut s, "edit.undo", json!({}));
    assert!(!is_cmyk(color(&s, "Brand")) && !is_cmyk(fill(&s, &by_value)), "one undo step");
    run(&mut s, "edit.redo", json!({}));

    let r = run(&mut s, "prepress.convertRgbToCmyk", json!({"scope": "all"}));
    assert_eq!((&r["swatches"], &r["unnamed"]), (&json!(0), &json!(1)), "{r}");
    assert!(note(&mut s, "rgbColor").is_none());
    let done = s.doc().unwrap().doc.clone();
    let r = run(&mut s, "prepress.convertRgbToCmyk", json!({"scope": "all"}));
    assert!(r["message"].is_string() && std::sync::Arc::ptr_eq(&done, &s.doc().unwrap().doc), "nothing left to convert: {r}");

    for params in [json!({"scope": "images"}), json!({"scope": 1}), json!({"intent": "sideways"})] {
        assert!(s.execute("prepress.convertRgbToCmyk", &params).is_err(), "{params}");
    }
}

#[test]
fn unnamed_gradient_stops_convert_only_with_everything() {
    let _settings = colormgmt::lock_settings();
    let mut s = document();
    let stops = json!([{"location": 0, "color": [255, 0, 0]}, {"location": 100, "swatch": "Brand"}]);
    run(&mut s, "swatch.create", json!({"name": "Fade", "gradient": {"stops": stops}}));
    let rgb = |s: &Session| match &s.doc().unwrap().doc.swatch("Fade").unwrap().value {
        SwatchValue::Gradient { gradient } => gradient.stops.iter().map(|stop| matches!(stop.color, Color::Rgb { .. })).collect::<Vec<_>>(),
        other => panic!("{other:?}"),
    };
    run(&mut s, "prepress.convertRgbToCmyk", json!({}));
    assert_eq!(rgb(&s), [true, false], "the stop on the swatch follows it");
    run(&mut s, "prepress.convertRgbToCmyk", json!({"scope": "all"}));
    assert_eq!(rgb(&s), [false, false]);
}

#[test]
fn finer_screens_need_a_higher_resolution() {
    let mut s = Session::new();
    let mut fine = |dpi: u32| {
        let r = run(&mut s, "screen.rulings", json!({"plateResolution": dpi}));
        let rows = r["rulings"].as_array().unwrap().iter();
        let fine = rows.filter(|row| row["fit"] == "fine").map(|row| row["lpi"].as_f64().unwrap() as u32).collect::<Vec<_>>();
        (fine, r["lowResolution"]["applies"].as_bool().unwrap())
    };
    assert_eq!(fine(600), (vec![65], true));
    assert_eq!(fine(1200), (vec![65, 85, 133], false));
    assert_eq!(fine(2400), (vec![65, 85, 133, 177], false));
    assert!(run(&mut s, "screen.rulings", json!({}))["rulings"][0].get("fit").is_none());
    for dpi in [json!(149), json!(2401), json!("NaN"), json!(1e300)] {
        assert!(s.execute("screen.rulings", &json!({"plateResolution": dpi})).is_err(), "{dpi}");
    }
}

/// A swatch library nothing uses is no output.
#[test]
fn the_check_counts_what_the_document_uses() {
    let mut s = Session::new();
    run(&mut s, "file.new", json!({}));
    let gold = json!({"c": 0, "m": 30, "y": 90, "k": 10});
    for name in ["Gold", "Gilt", "Brass"] {
        run(&mut s, "swatch.create", json!({"name": name, "spot": true, "color": gold}));
    }
    run(&mut s, "ink.options", json!({"ink": "Brass", "toProcess": true}));
    frame(&mut s, 0, json!({"swatch": "Gold"}));
    assert!(note(&mut s, "spotDuplicate").is_none() && note(&mut s, "spotConverted").is_none(), "only Gold is used");
    frame(&mut s, 1, json!({"swatch": "Gilt"}));
    frame(&mut s, 2, json!({"swatch": "Brass"}));
    assert_eq!(note(&mut s, "spotDuplicate").unwrap()["items"], json!([{"inks": ["Gold", "Gilt"]}]));
    assert!(note(&mut s, "spotConverted").is_some());
    // Nothing is painted in Foil, but Silver prints on its plate.
    for (name, color) in [("Foil", &gold), ("Silver", &json!({"c": 0, "m": 0, "y": 0, "k": 40}))] {
        run(&mut s, "swatch.create", json!({"name": name, "spot": true, "color": color}));
    }
    frame(&mut s, 3, json!({"swatch": "Silver"}));
    assert_eq!(note(&mut s, "spotDuplicate").unwrap()["pairs"], 1);
    run(&mut s, "ink.options", json!({"ink": "Silver", "alias": "Foil"}));
    assert_eq!(note(&mut s, "spotDuplicate").unwrap()["pairs"], 3, "Gold, Gilt and Foil");
}

/// A 2 by 2 PNG of `pixels`.
fn png(pixels: image::DynamicImage) -> String {
    let mut out = std::io::Cursor::new(Vec::new());
    pixels.write_to(&mut out, image::ImageFormat::Png).unwrap();
    designcraft_engine::cmd::base64_encode(&out.into_inner())
}

#[test]
fn placed_rgb_graphics_are_named_and_left_as_they_are() {
    let mut s = document();
    let photo = png(image::DynamicImage::ImageRgb8(image::RgbImage::from_pixel(2, 2, image::Rgb([200, 30, 40]))));
    let scan = png(image::DynamicImage::ImageLuma8(image::GrayImage::from_pixel(2, 2, image::Luma([90]))));
    for (name, base64, y) in [("photo.png", &photo, 300), ("scan.png", &scan, 420)] {
        run(&mut s, "file.place", json!({"name": name, "base64": base64, "x": 72, "y": y, "width": 100}));
    }
    let on_page_1 = |name: &str| json!([{"name": name, "page": 1}]);
    let rgb = note(&mut s, "rgbImage").unwrap();
    assert_eq!((&rgb["severity"], &rgb["items"]), (&json!("warning"), &on_page_1("photo.png")));
    let gray = note(&mut s, "grayImage").unwrap();
    assert_eq!((&gray["severity"], &gray["items"]), (&json!("info"), &on_page_1("scan.png")));
    let r = run(&mut s, "prepress.convertRgbToCmyk", json!({"scope": "all"}));
    assert_eq!(r["images"], json!(["photo.png"]));
    assert_eq!(note(&mut s, "rgbImage").unwrap(), rgb);
}
