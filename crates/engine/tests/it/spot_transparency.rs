//! Transparency over spot colours and the Paper swatch: what `ink.spotTransparency` lists, and what Export PDF and Print
//! say of a job.

use std::sync::Arc;

use designcraft_color::BlendMode;
use designcraft_doc::{Document, Item, ItemId, Layer, LayerId};
use designcraft_engine::Session;
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

/// A document with the spot "Brand Gold", its tint, the varnish "Gloss", the process colour "Sky" and a gradient from the
/// spot to `[Paper]`.
fn document() -> Session {
    let mut s = Session::new();
    run(&mut s, "file.new", json!({}));
    let color = |c: u8| json!({"c": c, "m": 20, "y": 60, "k": 10});
    run(&mut s, "swatch.create", json!({"name": "Brand Gold", "color": color(0), "spot": true}));
    run(&mut s, "swatch.create", json!({"name": "Gold 40", "base": "Brand Gold", "tint": 0.4}));
    run(&mut s, "swatch.create", json!({"name": "Gloss", "color": color(0), "spot": true}));
    run(&mut s, "ink.options", json!({"ink": "Gloss", "varnish": true}));
    run(&mut s, "swatch.create", json!({"name": "Sky", "color": color(80)}));
    let stops = json!([{"location": 0, "swatch": "Brand Gold"}, {"location": 100, "swatch": "[Paper]"}]);
    run(&mut s, "swatch.create", json!({"name": "Fade", "gradient": {"stops": stops}}));
    s
}

/// A rectangle filled with `swatch` at `x`.
fn rect(s: &mut Session, x: f64, swatch: &str) -> ItemId {
    let id = run(s, "frame.create", json!({"rect": [x, 50, x + 50.0, 100]}))["id"].as_u64().unwrap();
    run(s, "object.fill", json!({"swatch": swatch, "ids": [id]}));
    ItemId(id)
}

fn change(s: &mut Session, id: ItemId, f: impl FnOnce(&mut Item)) {
    s.edit(|doc, _| {
        f(doc.item_mut(id).unwrap());
        Ok(())
    })
    .unwrap();
}

/// What `ink.spotTransparency` lists, as (item, spots, effects).
fn listed(s: &mut Session) -> Vec<(u64, Value, Value)> {
    let found = run(s, "ink.spotTransparency", json!({}));
    let objects = found["objects"].as_array().unwrap();
    assert_eq!(found["count"], objects.len(), "{found}");
    objects.iter().map(|o| (o["item"].as_u64().unwrap(), o["spots"].clone(), o["effects"].clone())).collect()
}

type Change = fn(&mut Item);

/// One object at a time, in every way transparency and a spot can meet on it, or not.
#[test]
fn an_object_is_listed_when_its_transparency_applies_to_a_spot() {
    let shadow: Change = |it| it.effects.drop_shadow.on = true;
    let gold = Some(json!(["Brand Gold"]));
    let cases: [(&str, &str, Change, Option<Value>, &[&str]); 15] = [
        ("a spot with a shadow", "Brand Gold", shadow, gold.clone(), &["dropShadow"]),
        ("a process colour with a shadow", "Sky", shadow, None, &[]),
        ("an opaque spot", "Brand Gold", |_| {}, None, &[]),
        ("a tint of the spot", "Gold 40", |it| it.opacity = 0.5, gold.clone(), &["opacity"]),
        ("a gradient from the spot", "Fade", |it| it.blend = BlendMode::Multiply, gold.clone(), &["blend"]),
        (
            "two at once",
            "Brand Gold",
            |it| {
                it.opacity = 0.5;
                it.effects.gradient_feather.on = true;
            },
            gold.clone(),
            &["opacity", "gradientFeather"],
        ),
        (
            "a spot stroke",
            "Sky",
            |it| {
                it.stroke.swatch = "Brand Gold".into();
                it.stroke.weight = 2.0;
                it.opacity = 0.5;
            },
            gold.clone(),
            &["opacity"],
        ),
        (
            "a shadow in the spot",
            "Sky",
            |it| {
                it.effects.drop_shadow.on = true;
                it.effects.drop_shadow.color = "Brand Gold".into();
            },
            gold.clone(),
            &["dropShadow"],
        ),
        ("a varnish", "Gloss", shadow, None, &[]),
        (
            "a spot that overprints",
            "Brand Gold",
            |it| {
                it.opacity = 0.5;
                it.fill.overprint = true;
            },
            None,
            &[],
        ),
        (
            "a shadow in the spot under a fill that overprints",
            "Brand Gold",
            |it| {
                it.fill.overprint = true;
                it.effects.drop_shadow.on = true;
                it.effects.drop_shadow.color = "Brand Gold".into();
            },
            gold.clone(),
            &["dropShadow"],
        ),
        ("a transparent fill in the spot", "Brand Gold", |it| it.levels.fill.opacity = 0.5, gold.clone(), &["opacity"]),
        ("a transparent stroke beside a spot fill", "Brand Gold", |it| it.levels.stroke.opacity = 0.5, None, &[]),
        ("a nonprinting object", "Brand Gold", |it| (it.opacity, it.nonprinting) = (0.5, true), None, &[]),
        ("a locked object", "Brand Gold", |it| (it.opacity, it.locked) = (0.5, true), gold, &["opacity"]),
    ];
    for (what, swatch, make, spots, effects) in cases {
        let mut s = document();
        let id = rect(&mut s, 50.0, swatch);
        change(&mut s, id, make);
        let expected: Vec<_> = spots.map(|spots| (id.0, spots, json!(effects))).into_iter().collect();
        assert_eq!(listed(&mut s), expected, "{what}");
    }
}

/// Objects that don't print are left out, one in a group is found, a group's own transparency applies to all in it, and a
/// spot that prints as process colour is no spot.
#[test]
fn only_what_prints_in_a_spot_ink_counts() {
    let mut s = document();
    let [shown, hidden, beside] = [50.0, 150.0, -500.0].map(|x| {
        let id = rect(&mut s, x, "Brand Gold");
        change(&mut s, id, |it| it.opacity = 0.5);
        id
    });
    s.edit(|doc: &mut Document, _| {
        let layer = LayerId(9_000);
        let mut off: Layer = doc.layers[0].clone();
        (off.id, off.visible) = (layer, false);
        doc.layers.push(off);
        doc.item_mut(hidden).unwrap().layer = layer;
        Ok(())
    })
    .unwrap();
    let ids = |s: &mut Session| listed(s).into_iter().map(|(id, ..)| id).collect::<Vec<_>>();
    assert_eq!(ids(&mut s), [shown.0], "not {} or {}", hidden.0, beside.0);

    let plain = rect(&mut s, 250.0, "Brand Gold");
    let group = run(&mut s, "object.group", json!({"ids": [shown.0, plain.0]}))["id"].as_u64().unwrap();
    assert_eq!(ids(&mut s), [shown.0], "in a group");
    change(&mut s, ItemId(group), |it| it.effects.outer_glow.on = true);
    assert_eq!(ids(&mut s), [group, shown.0], "the group, whose glow is around both, and the object in it");

    run(&mut s, "ink.options", json!({"ink": "Brand Gold", "toProcess": true}));
    assert_eq!(ids(&mut s), [0; 0]);
}

/// The commands warn of the objects while spots reach the output, and Print of the Paper swatch while it sends vectors.
#[test]
fn jobs_warn_until_their_settings_protect_them() {
    let mut s = document();
    let gold = rect(&mut s, 50.0, "Brand Gold");
    change(&mut s, gold, |it| it.effects.drop_shadow.on = true);
    rect(&mut s, 150.0, "[Paper]");
    let before = s.doc().unwrap().doc.clone();
    let srgb = json!({"conversion": "destination", "destination": designcraft_color::cms::SRGB});
    let warned = |s: &mut Session, id: &str, p: &Value| {
        let result = run(s, id, p.clone());
        let warnings: Vec<&str> = result["warnings"].as_array().unwrap().iter().map(|w| w.as_str().unwrap()).collect();
        let white_box = warnings.iter().find(|w| w.contains("white box risk"));
        if let Some(text) = white_box {
            assert!(text.starts_with("1 object combines") && text.ends_with(&format!("item {}", gold.0)), "{text}");
        }
        (white_box.is_some(), warnings.iter().any(|w| w.contains("Paper swatch")))
    };
    for (p, expected) in [
        (json!({}), true),
        (json!({"standard": "x4"}), true),
        (json!({"allSpotsToProcess": true}), false),
        (json!({"output": srgb}), false),
        (json!({"output": srgb, "simulateOverprint": true}), false),
    ] {
        assert_eq!(warned(&mut s, "file.exportPdf", &p), (expected, false), "{p}");
    }
    for (p, expected) in [
        (json!({}), (true, true)),
        (json!({"allSpotsToProcess": true}), (false, true)),
        (json!({"colorMode": "cmyk"}), (false, true)),
        (json!({"colorMode": "rgb"}), (false, true)),
        (json!({"colorMode": "gray"}), (false, false)),
        (json!({"asBitmap": true, "bitmapResolution": 72}), (false, false)),
        (json!({"colorManagement": {"source": "proof", "proof": {}}, "proofResolution": 72}), (false, false)),
        (json!({"colorMode": "separations", "plateResolution": 150}), (false, false)),
    ] {
        let mut dry = p.clone();
        dry["dryRun"] = json!(true);
        assert_eq!(warned(&mut s, "file.print", &dry), expected, "{p}");
        assert_eq!(warned(&mut s, "file.printSummary", &p), expected, "the summary says what the job says: {p}");
    }
    assert!(Arc::ptr_eq(&before, &s.doc().unwrap().doc) || before == s.doc().unwrap().doc, "the document is unchanged");
}
