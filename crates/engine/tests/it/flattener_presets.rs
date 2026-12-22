//! Transparency flattener presets: what a `flatten` value asks for, the names user presets may
//! take, and the ranges their settings keep to.

use designcraft_engine::Session;
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, params: Value) -> Value {
    s.execute(id, &params).unwrap_or_else(|e| panic!("{id} {params}: {e}"))
}

fn save(s: &mut Session, name: &str, settings: Value) {
    run(s, "preset.save", json!({"kind": "flattener", "name": name, "settings": settings}));
}

fn listed(s: &mut Session) -> Value {
    run(s, "preset.list", json!({"kind": "flattener", "settings": true}))
}

fn resolve(s: &mut Session, flatten: Value) -> Value {
    run(s, "flattener.resolve", json!({"flatten": flatten}))
}

/// The ids and names of a built-in, in any case, mean that built-in and nothing else; a user
/// preset is found by its name in any case and reported as it is stored; a number is both
/// resolutions; an object fills in the defaults. Anything else is refused.
#[test]
fn a_flatten_value_means_one_preset_one_ppi_or_one_set_of_settings() {
    let mut s = Session::new();
    save(&mut s, "Client A press", json!({"rasterVectorBalance": 80, "lineArtPpi": 900, "gradientPpi": 250, "outlineText": true}));
    let default = run(&mut s, "flattener.resolve", json!({"flatten": {}}))["settings"].clone();

    let builtins = listed(&mut s).as_array().unwrap().iter().filter(|l| l["source"] == "builtIn").cloned().collect::<Vec<_>>();
    for (id, preset) in ["low", "medium", "high"].iter().zip(&builtins) {
        let name = preset["name"].as_str().unwrap();
        assert!(name.to_lowercase().contains(id), "{id} is {name}");
        for spelled in [id.to_string(), id.to_uppercase(), name.to_owned(), name.to_lowercase()] {
            let r = resolve(&mut s, json!(spelled));
            assert_eq!((&r["preset"], &r["source"], &r["settings"]), (&preset["name"], &json!("builtIn"), &preset["settings"]), "{spelled}");
        }
    }

    let user = resolve(&mut s, json!("client a PRESS"));
    assert_eq!((&user["preset"], &user["source"]), (&json!("Client A press"), &json!("user")));
    assert_eq!((&user["settings"]["gradientPpi"], &user["settings"]["outlineText"]), (&json!(250), &json!(true)));

    for (value, ppi) in [(json!(true), 300), (json!(300), 300), (json!(72), 72), (json!(36), 36), (json!(1200), 1200)] {
        let r = resolve(&mut s, value.clone());
        assert_eq!(r["source"], "ppi", "{value}");
        let mut expected = default.clone();
        expected["lineArtPpi"] = json!(ppi);
        expected["gradientPpi"] = json!(ppi);
        assert_eq!(r["settings"], expected, "{value}: both resolutions, the rest at the defaults");
    }

    let inline = resolve(&mut s, json!({"gradientPpi": 100}));
    let mut expected = default;
    expected["gradientPpi"] = json!(100);
    assert_eq!((&inline["source"], &inline["settings"]), (&json!("inline"), &expected));

    for live in [json!(null), json!(false)] {
        assert_eq!(resolve(&mut s, live)["settings"], Value::Null);
    }
    for (bad, says) in [
        (json!("nope"), "[High Resolution]"),
        (json!(""), "unknown flattener preset"),
        (json!("High Resolution"), "unknown flattener preset"),
        (json!(35), "36 to 1200"),
        (json!(1201), "36 to 1200"),
        (json!([1]), "settings object"),
        (json!({"rasterVectorBalance": 300}), "`rasterVectorBalance`: 0 to 100"),
        (json!({"gradientPpi": 150.5}), "flatten"),
        (json!({"gradiantPpi": 150}), "gradiantPpi"),
    ] {
        let e = s.execute("flattener.resolve", &json!({"flatten": bad})).unwrap_err().to_string();
        assert!(e.contains(says), "{bad}: {e}");
    }
}

/// No command makes a user preset whose name a `flatten` value would read as a built-in, or that
/// looks like one: such a preset could never be chosen.
#[test]
fn a_user_preset_never_takes_a_name_that_means_a_built_in() {
    let mut s = Session::new();
    save(&mut s, "Mine", json!({"gradientPpi": 200}));
    let file = run(&mut s, "preset.export", json!({"kind": "flattener", "name": "Mine"}))["base64"].clone();
    let before = listed(&mut s);
    for name in ["high", "LOW", " medium ", "High Resolution", "low resolution", "[Medium Resolution]", "[Mine]"] {
        for (id, params) in [
            ("preset.save", json!({"kind": "flattener", "name": name, "settings": {}})),
            ("preset.rename", json!({"kind": "flattener", "name": "Mine", "newName": name})),
            ("preset.duplicate", json!({"kind": "flattener", "name": "Mine", "newName": name})),
        ] {
            assert!(s.execute(id, &params).is_err(), "{id} {name}");
        }
        assert_eq!(listed(&mut s), before, "{name}");
    }

    let r = run(&mut s, "preset.import", json!({"base64": file, "name": "high.json", "onConflict": "replace"}));
    let to = r["renamed"][0]["to"].as_str().expect("an import under a reserved name takes another").to_owned();
    assert_eq!(resolve(&mut s, json!(to))["source"], "user");

    let copy = run(&mut s, "preset.duplicate", json!({"kind": "flattener", "name": "[High Resolution]"}))["name"].as_str().unwrap().to_owned();
    assert!(!copy.contains('['), "a copy of a built-in drops the brackets: {copy}");
    assert_eq!(resolve(&mut s, json!(copy))["settings"], resolve(&mut s, json!("high"))["settings"]);
}

/// Settings at the ends of their ranges are saved, one past them is refused, by `preset.save` and
/// from a file, and changes nothing.
#[test]
fn settings_out_of_range_are_refused_not_clamped() {
    let mut s = Session::new();
    save(&mut s, "Keep", json!({}));
    let file = run(&mut s, "preset.export", json!({"kind": "flattener", "name": "Keep"}));
    let file: Value = serde_json::from_slice(&designcraft_engine::cmd::base64_decode(file["base64"].as_str().unwrap())).unwrap();
    for (key, least, most) in [("rasterVectorBalance", 0, 100), ("lineArtPpi", 36, 2400), ("gradientPpi", 36, 2400)] {
        for value in [least, most] {
            save(&mut s, "Edge", json!({key: value}));
            assert_eq!(resolve(&mut s, json!("Edge"))["settings"][key], json!(value));
        }
        let before = listed(&mut s);
        for value in [json!(least - 1), json!(most + 1), json!(50.5), json!("50")] {
            assert!(s.execute("preset.save", &json!({"kind": "flattener", "name": "Edge", "settings": {key: value}})).is_err(), "{key} {value}");
            let mut damaged = file.clone();
            damaged[key] = value.clone();
            let base64 = designcraft_engine::cmd::base64_encode(&serde_json::to_vec(&damaged).unwrap());
            assert!(s.execute("preset.import", &json!({"base64": base64, "name": "Damaged.json"})).is_err(), "{key} {value} from a file");
        }
        assert_eq!(listed(&mut s), before, "{key}");
    }
}

/// An export takes a user preset by name, and is refused once the preset is gone.
#[test]
fn an_export_takes_a_user_preset_by_name() {
    let mut s = Session::new();
    run(&mut s, "file.new", json!({}));
    save(&mut s, "Mine", json!({"gradientPpi": 72}));
    run(&mut s, "file.exportPdf", json!({"flatten": "mine"}));
    run(&mut s, "preset.delete", json!({"kind": "flattener", "names": ["Mine"]}));
    let e = s.execute("file.exportPdf", &json!({"flatten": "Mine"})).unwrap_err().to_string();
    assert!(e.contains("Mine"), "{e}");
}
