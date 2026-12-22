//! Gradient swatches and gradient stops as a script edits them: the swatch for every use, or one
//! object's gradient.

use designcraft_color::swatch::resolve_gradient;
use designcraft_color::{Gradient, GradientKind};
use designcraft_engine::Session;
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

/// A document with the spot "Gold", the gradient "Fade" from it to `[Paper]`, and two boxes that
/// "Fade" fills.
fn document() -> (Session, [u64; 2]) {
    let mut s = Session::new();
    run(&mut s, "file.new", json!({}));
    run(&mut s, "swatch.create", json!({"name": "Gold", "color": {"c": 0, "m": 30, "y": 90, "k": 10}, "spot": true}));
    let stops = json!([{"location": 0, "swatch": "Gold", "midpoint": 30}, {"location": 100, "swatch": "[Paper]"}]);
    run(&mut s, "swatch.create", json!({"name": "Fade", "gradient": {"stops": stops}}));
    let boxes = [10, 100].map(|x| {
        let id = run(&mut s, "frame.create", json!({"rect": [x, 10, x + 50, 60]}))["id"].as_u64().unwrap();
        run(&mut s, "object.fill", json!({"swatch": "Fade", "ids": [id]}));
        id
    });
    (s, boxes)
}

fn fill(s: &Session, id: u64) -> String {
    s.doc().unwrap().doc.item(designcraft_doc::ItemId(id)).unwrap().fill.swatch.clone()
}

fn gradient(s: &Session, name: &str) -> Gradient {
    resolve_gradient(&s.doc().unwrap().doc.swatches, name).unwrap_or_else(|| panic!("{name} is a gradient")).clone()
}

fn undo_len(s: &Session) -> usize {
    s.doc().unwrap().history.undo.len()
}

/// Editing the swatch changes every object on it; editing an object's gradient leaves the swatch
/// and its other objects alone.
#[test]
fn a_gradient_is_edited_for_every_use_or_for_one_object() {
    let (mut s, [a, b]) = document();
    let before = undo_len(&s);
    run(&mut s, "swatch.options", json!({"name": "Fade", "to": "Glow", "gradient": {"kind": "radial"}}));
    assert_eq!(undo_len(&s), before + 1);
    assert_eq!([fill(&s, a), fill(&s, b)], ["Glow", "Glow"]);
    let glow = gradient(&s, "Glow");
    assert_eq!(glow.kind, GradientKind::Radial);
    let names: Vec<_> = glow.stops.iter().map(|s| s.swatch.as_deref()).collect();
    assert_eq!(names, [Some("Gold"), Some("[Paper]")], "the stops, not given, stay");

    run(&mut s, "object.gradient", json!({"ids": [a], "reverse": true}));
    assert_eq!(gradient(&s, "Glow"), glow);
    assert_eq!(fill(&s, b), "Glow");
    let mut reversed = glow.clone();
    reversed.reverse();
    assert_eq!(gradient(&s, &fill(&s, a)), reversed);
}

#[test]
fn a_stop_takes_a_colour_a_tint_or_paper_and_nothing_else() {
    let (mut s, [a, _]) = document();
    let (doc, steps) = (s.doc().unwrap().doc.clone(), undo_len(&s));
    let black = json!({"location": 100, "color": "#000000"});
    for (stops, why) in [
        (json!([black]), "at least two stops"),
        (json!([black, {"swatch": "[None]"}]), "`[None]` can't be a gradient stop"),
        (json!([black, {"swatch": "[Registration]", "color": "#000000"}]), "`[Registration]` can't be a gradient stop"),
        (json!([black, {"swatch": "Fade"}]), "`Fade` is a gradient"),
        (json!([black, {"swatch": "Gone"}]), "no swatch named `Gone`"),
    ] {
        for (id, p) in [
            ("swatch.create", json!({"gradient": {"stops": stops}})),
            ("swatch.options", json!({"name": "Fade", "gradient": {"stops": stops}})),
            ("object.gradient", json!({"ids": [a], "stops": stops})),
        ] {
            let e = s.execute(id, &p).unwrap_err().to_string();
            assert!(e.contains(why), "{id} {p}: {e}");
        }
    }
    let e = s.execute("swatch.options", &json!({"name": "Gold", "gradient": {"kind": "radial"}})).unwrap_err().to_string();
    assert!(e.contains("`Gold` isn't a gradient"), "{e}");
    assert_eq!((&s.doc().unwrap().doc, undo_len(&s)), (&doc, steps), "a refusal changes nothing");

    // A document made before stops refused [Registration]: its other stops can still be edited.
    s.edit(|d, _| {
        for w in &mut d.swatches {
            if let designcraft_color::SwatchValue::Gradient { gradient } = &mut w.value {
                gradient.stops[1].swatch = Some("[Registration]".into());
            }
        }
        Ok(())
    })
    .unwrap();
    run(&mut s, "object.gradient", json!({"ids": [a], "stops": [black, {"location": 20, "swatch": "[Registration]"}]}));
    assert_eq!(gradient(&s, &fill(&s, a)).stops[0].swatch.as_deref(), Some("[Registration]"));
}

/// The Gradient panel sends every stop back to change one, in percentages: the others must not
/// drift, and stops sent back unchanged leave the object on its swatch.
#[test]
fn stops_sent_back_as_percentages_are_unchanged() {
    let (mut s, [a, _]) = document();
    let share = |i: u32| i as f32 / 997.0;
    let stop = |i: u32| json!({"location": f64::from(share(i)) * 100.0, "opacity": f64::from(share(997 - i)) * 100.0, "midpoint": f64::from(share(i).clamp(0.13, 0.87)) * 100.0, "color": "#336699"});
    let stops: Vec<Value> = (0..=997).map(stop).collect();
    run(&mut s, "object.gradient", json!({"ids": [a], "stops": stops}));
    for (i, st) in gradient(&s, &fill(&s, a)).stops.iter().enumerate() {
        let i = i as u32;
        assert_eq!((st.offset, st.opacity, st.midpoint), (share(i), share(997 - i), share(i).clamp(0.13, 0.87)), "stop {i}");
    }
}

/// Every field of a gradient is its type, null or left out, in every command that takes one.
#[test]
fn a_gradient_field_of_the_wrong_type_is_refused_and_null_is_left_out() {
    let (mut s, [a, _]) = document();
    let with = |key: &str, v: &Value| {
        let mut g = json!({"kind": "radial", "stops": [{"location": 10, "color": "#ffffff"}, {"location": 90, "color": "#000000"}]});
        let part = if ["kind", "stops", "angle"].contains(&key) { &mut g } else { &mut g["stops"][0] };
        part[key] = v.clone();
        g
    };
    let commands = |g: Value| {
        let mut object = g.clone();
        object["ids"] = json!([a]);
        [
            ("object.gradient", object),
            ("object.applyPaint", json!({"to": a, "slot": "fill", "paint": {"gradient": g}})),
            ("object.applyPaint", json!({"to": a, "slot": "fill", "paint": {"swatch": "Gold", "gradient": g}})),
            ("swatch.create", json!({"gradient": g})),
            ("swatch.options", json!({"name": "Fade", "gradient": g})),
        ]
    };
    let mut wrong = vec![
        ("reverse", "object.gradient", json!({"ids": [a], "reverse": "yes"})),
        ("cells", "object.gradient", json!({"ids": [a], "cells": 1})),
        ("target", "object.gradient", json!({"ids": [a], "target": 5})),
        ("from", "object.gradient", json!({"ids": [a], "from": "left", "to": [60, 10]})),
        ("swatch", "object.applyPaint", json!({"to": a, "slot": "fill", "paint": {"swatch": 5, "gradient": with("kind", &Value::Null)}})),
        ("gradient", "object.applyPaint", json!({"to": a, "slot": "fill", "paint": {"swatch": "Gold", "gradient": "Fade"}})),
        ("gradient", "swatch.create", json!({"gradient": "Fade"})),
        ("gradient", "swatch.options", json!({"name": "Fade", "gradient": 5})),
        ("name", "swatch.create", json!({"name": 5, "gradient": with("kind", &Value::Null)})),
        ("to", "swatch.options", json!({"name": "Fade", "to": 5})),
    ];
    for (key, v) in [
        ("kind", json!(5)),
        ("stops", json!({})),
        ("angle", json!("90")),
        ("location", json!("50")),
        ("opacity", json!("50")),
        ("midpoint", json!(true)),
        ("swatch", json!(5)),
    ] {
        wrong.extend(commands(with(key, &v)).map(|(id, p)| (key, id, p)));
    }
    let (doc, steps) = (s.doc().unwrap().doc.clone(), undo_len(&s));
    for (key, id, p) in &wrong {
        let e = s.execute(id, p).unwrap_err().to_string();
        assert!(e.contains(&format!("{key} must be")), "{id} {p}: {e}");
    }
    assert_eq!((&s.doc().unwrap().doc, undo_len(&s)), (&doc, steps), "a refusal changes nothing");

    for key in ["kind", "angle", "location", "opacity", "midpoint", "swatch"] {
        for (id, p) in commands(with(key, &Value::Null)) {
            run(&mut s, id, p);
        }
    }
    run(&mut s, "swatch.create", json!({"name": "Rust", "color": "#a04010", "gradient": null}));
    run(&mut s, "swatch.options", json!({"name": "Rust", "to": "Ochre", "gradient": null}));
}

/// An edit that leaves every object as it was records no undo step and doesn't touch the document; its
/// result is that of an edit that did.
#[test]
fn a_gradient_the_objects_already_have_is_no_edit() {
    let (mut s, [a, b]) = document();
    run(&mut s, "object.fill", json!({"swatch": "Fade", "tint": 0.5, "ids": [b]}));
    let stops = json!([{"location": 0, "swatch": "Gold"}, {"location": 100, "color": "#336699"}]);
    for edit in [json!({}), json!({"angle": 30}), json!({"from": [12, 12], "to": [40, 50]}), json!({"kind": "radial"}), json!({"stops": stops})] {
        let mut p = edit;
        p["ids"] = json!([a, b]);
        let steps = undo_len(&s);
        let first = run(&mut s, "object.gradient", p.clone());
        assert_eq!(undo_len(&s), steps + 1, "{p}: changes at least one object");
        let doc = s.doc().unwrap().doc.clone();
        assert_eq!(run(&mut s, "object.gradient", p.clone()), first, "{p}");
        assert_eq!(undo_len(&s), steps + 1, "{p}");
        assert!(std::sync::Arc::ptr_eq(&doc, &s.doc().unwrap().doc), "{p}: the document isn't changed");
    }
}

/// The gradient an object without one starts from prints on the black plate alone in a print document, and
/// is RGB in one for screens.
#[test]
fn a_new_gradient_is_in_the_colours_of_the_documents_intent() {
    use designcraft_color::Color;
    for intent in ["print", "web"] {
        let mut s = Session::new();
        run(&mut s, "file.new", json!({"intent": intent}));
        let id = run(&mut s, "frame.create", json!({"rect": [10, 10, 60, 60]}))["id"].as_u64().unwrap();
        run(&mut s, "object.gradient", json!({"ids": [id], "kind": "radial"}));
        let g = gradient(&s, &fill(&s, id));
        let black_only = |c: Color| matches!(c, Color::Cmyk { c, m, y, .. } if [c, m, y] == [0.0; 3]);
        let fits = |c: Color| if intent == "print" { black_only(c) } else { matches!(c, Color::Rgb { .. }) };
        assert!(g.stops.iter().all(|s| fits(s.color)), "{intent}: {g:?}");
    }
}

/// An unnamed colour gives up its name to a gradient swatch: a stop on that colour stays on it, not on the
/// gradient itself.
#[test]
fn a_gradient_swatch_named_as_its_stops_unnamed_colour_keeps_the_colour() {
    let (mut s, [a, _]) = document();
    run(&mut s, "object.color", json!({"ids": [a], "color": {"c": 13, "m": 27, "y": 0, "k": 5}}));
    let (name, stop) = (fill(&s, a), json!({"location": 0, "swatch": fill(&s, a)}));
    run(&mut s, "swatch.create", json!({"name": name, "gradient": {"stops": [stop, {"location": 100, "swatch": "Gold"}]}}));
    assert_eq!(gradient(&s, &name).stops[0].swatch, Some(fill(&s, a)));
    assert_ne!(fill(&s, a), name);
}
