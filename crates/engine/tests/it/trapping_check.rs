//! The trapping checklist and the memory estimate: what they say follows the document and the plate resolution.

use designcraft_engine::Session;
use designcraft_engine::trapping::NO_TRAP;
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, params: Value) -> Value {
    s.execute(id, &params).unwrap_or_else(|e| panic!("{id} {params}: {e}"))
}

fn document(new: Value) -> Session {
    let mut s = Session::new();
    run(&mut s, "file.new", new);
    s
}

/// The state and the text of the checklist's line `id`.
fn line(s: &mut Session, id: &str, dpi: u32) -> (String, String) {
    let list = run(s, "trap.check", json!({"plateResolution": dpi}));
    let item = list["items"].as_array().unwrap().iter().find(|item| item["id"] == id).unwrap_or_else(|| panic!("no {id} in {list}"));
    (item["state"].as_str().unwrap().into(), item["text"].as_str().unwrap().into())
}

fn spot(s: &mut Session, name: &str) {
    run(s, "swatch.create", json!({"name": name, "spot": true, "color": {"c": 0, "m": 20, "y": 80, "k": 10}}));
}

#[test]
fn the_checklist_names_what_to_look_at() {
    let mut s = document(json!({"pages": 2, "facingPages": false}));
    assert_eq!(line(&mut s, "resolution", 600).0, "ready");
    let (state, text) = line(&mut s, "resolution", 150);
    assert!(state == "check" && text.contains("at least 288 dpi"), "{text}");

    assert_eq!(line(&mut s, "inks", 600).0, "ready");
    spot(&mut s, "Gold");
    let (state, text) = line(&mut s, "inks", 600);
    assert!(state == "check" && text.contains("Gold"), "{text}");
    run(&mut s, "ink.options", json!({"ink": "Gold", "neutralDensity": 0.5}));
    assert_eq!(line(&mut s, "inks", 600).0, "ready", "a Normal ink stores no type");
    spot(&mut s, "Gloss");
    let (state, text) = line(&mut s, "inks", 600);
    assert!(state == "check" && text.contains("Gloss") && !text.contains("Gold"), "{text}");
    run(&mut s, "ink.options", json!({"ink": "Gloss", "varnish": true}));
    assert_eq!(line(&mut s, "inks", 600).0, "ready", "a varnish traps by no density");
    run(&mut s, "ink.options", json!({"ink": "Gloss", "type": "opaque"}));
    assert_eq!(line(&mut s, "inks", 600).0, "check", "unless another type is chosen for it");

    let color = |s: &mut Session, params: Value| {
        let list = run(s, "trap.check", params);
        list["items"].as_array().unwrap().iter().find(|item| item["id"] == "colorMode").unwrap()["state"].as_str().unwrap().to_owned()
    };
    assert_eq!(color(&mut s, json!({})), "notReady");
    assert_eq!(color(&mut s, json!({"colorMode": "separations"})), "ready");
    run(&mut s, "document.outputSettings", json!({"kind": "print", "settings": {"colorMode": "separations"}}));
    assert_eq!(color(&mut s, json!({})), "ready", "the document's print settings count");

    let used = |s: &mut Session| {
        let list = run(s, "trap.check", json!({}));
        list["items"].as_array().unwrap().iter().filter(|item| item["id"] == "preset").count()
    };
    assert_eq!(used(&mut s), 1);
    run(&mut s, "trap.presetSave", json!({"name": "Coated"}));
    run(&mut s, "trap.assign", json!({"preset": "Coated", "pages": "2"}));
    assert_eq!(used(&mut s), 2, "one for each preset in use");
}

#[test]
fn the_estimate_follows_the_resolution_and_refuses_a_page_over_the_budget() {
    let mut s = document(json!({"width": 240, "height": 300, "facingPages": false}));
    let memory = |s: &mut Session, dpi: u32| run(s, "trap.estimate", json!({"plateResolution": dpi}))["memoryBytes"].as_u64().unwrap();
    assert!(memory(&mut s, 600) > memory(&mut s, 300));

    // The widest traps at the highest resolution, on many plates.
    run(&mut s, "trap.presetSave", json!({"name": "[Default]", "settings": {"widthDefault": 4, "widthBlack": 4}}));
    (0..28).for_each(|n| spot(&mut s, &format!("Spot {n}")));
    let e = s.execute("trap.estimate", &json!({"plateResolution": 2400})).unwrap_err().to_string();
    assert!(e.contains("lower the plate resolution"), "{e}");
    assert_eq!(line(&mut s, "memory", 2400).0, "notReady");
    assert!(memory(&mut s, 600) > 0, "a lower resolution fits");

    run(&mut s, "trap.assign", json!({"preset": NO_TRAP}));
    assert_eq!(run(&mut s, "trap.estimate", json!({"plateResolution": 2400}))["page"], Value::Null);
}
