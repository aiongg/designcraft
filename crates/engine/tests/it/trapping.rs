//! Trap presets of a document: edits are one undo step each, the built-ins keep their names, and
//! loading takes the presets of another file without the damage a bad one could do.
use designcraft_engine::Session;
use designcraft_engine::cmd::{base64_encode, file_bytes};
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, params: Value) -> Value {
    s.execute(id, &params).unwrap_or_else(|e| panic!("{id} {params}: {e}"))
}

fn new_document() -> Session {
    let mut s = Session::new();
    run(&mut s, "file.new", json!({}));
    s
}

fn steps(s: &Session) -> usize {
    s.doc().unwrap().history.undo.len()
}

fn rows(s: &mut Session) -> Vec<Value> {
    run(s, "trap.presets", json!({})).as_array().unwrap().clone()
}

fn names(s: &mut Session) -> Vec<String> {
    rows(s).iter().map(|r| r["name"].as_str().unwrap().to_owned()).collect()
}

fn settings(s: &mut Session, name: &str) -> Value {
    rows(s).into_iter().find(|r| r["name"] == name).unwrap_or_else(|| panic!("no {name}"))["settings"].clone()
}

/// Every call fails, and leaves the presets and the undo history as they were.
fn refused(s: &mut Session, calls: &[(&str, Value)]) {
    let before = (rows(s), steps(s));
    for (id, params) in calls {
        assert!(s.execute(id, params).is_err(), "{id} {params}");
        assert_eq!((rows(s), steps(s)), before, "{id} {params}");
    }
}

/// The document as a file, for a load.
fn as_file(s: &Session) -> String {
    base64_encode(&file_bytes(&s.doc().unwrap().doc).unwrap())
}

/// Saving an existing preset changes the settings it names and no other, as one undo step, and
/// saving what it already holds is no step. A value out of range, of the wrong type or for no
/// setting changes nothing.
#[test]
fn a_save_changes_the_settings_it_names_in_one_step() {
    let mut s = new_document();
    run(&mut s, "trap.presetSave", json!({"name": "Coated", "settings": {"widthDefault": 0.3, "joinStyle": "round"}}));
    let before = settings(&mut s, "Coated");
    let at = steps(&s);
    run(&mut s, "trap.presetSave", json!({"name": "coated", "settings": {"step": 15}}));
    let mut expected = before.clone();
    expected["step"] = json!(15.0);
    assert_eq!(settings(&mut s, "Coated"), expected);
    assert_eq!(steps(&s), at + 1);
    run(&mut s, "trap.presetSave", json!({"name": "Coated", "settings": {"step": 15, "widthDefault": 0.3}}));
    assert_eq!(steps(&s), at + 1, "nothing changed");
    // A new name and new settings together are one step too.
    run(&mut s, "trap.presetSave", json!({"name": "Coated", "newName": "Gloss", "settings": {"step": 20}}));
    assert_eq!(steps(&s), at + 2);
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(settings(&mut s, "Coated"), expected);
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(settings(&mut s, "Coated"), before);

    let save = |settings: Value| ("trap.presetSave", json!({"name": "Coated", "settings": settings}));
    refused(
        &mut s,
        &[
            save(json!({"step": 0})),
            save(json!({"slidingTrap": -5})),
            save(json!({"blackDensity": 0})),
            save(json!({"widthDefault": 1e300})),
            save(json!({"widthBlack": null})),
            save(json!({"placement": "left"})),
            save(json!({"stepp": 15})),
            save(json!([])),
            ("trap.presetSave", json!({"name": "New", "settings": {"step": 0}})),
        ],
    );
}

/// A document may hold settings of its own for `[Default]`, which a new preset starts from, and
/// give them up again. No command renames or deletes a built-in, gives its name to another preset
/// or changes `[No Trap Preset]`.
#[test]
fn the_built_ins_keep_their_names() {
    let mut s = new_document();
    let built_in = settings(&mut s, "[Default]");
    run(&mut s, "trap.presetSave", json!({"name": "[Default]", "settings": {"widthDefault": 0.4}}));
    run(&mut s, "trap.presetSave", json!({"name": "Mine"}));
    assert_eq!(settings(&mut s, "Mine"), settings(&mut s, "[Default]"));
    assert_ne!(settings(&mut s, "[Default]"), built_in);

    refused(
        &mut s,
        &[
            ("trap.presetSave", json!({"name": "[Default]", "newName": "X"})),
            ("trap.presetSave", json!({"name": "[default]", "replace": false})),
            ("trap.presetSave", json!({"name": "mine", "replace": false})),
            ("trap.presetSave", json!({"name": "[Plates]"})),
            ("trap.presetSave", json!({"name": "[No Trap Preset]", "settings": {"step": 20}})),
            ("trap.presetSave", json!({"name": "Mine", "newName": "[no trap preset]"})),
            ("trap.presetDuplicate", json!({"name": "Mine", "newName": "[Default]"})),
            ("trap.presetDelete", json!({"names": ["Mine", "[Default]"]})),
            ("preset.rename", json!({"kind": "trap", "source": "document", "name": "[Default]", "newName": "X"})),
            ("preset.rename", json!({"kind": "trap", "source": "document", "name": "Mine", "newName": "[Default]"})),
            ("preset.save", json!({"kind": "trap", "into": "document", "name": "[No Trap Preset]", "settings": {}})),
        ],
    );

    let copy = run(&mut s, "trap.presetDuplicate", json!({"name": "[Default]"}));
    assert_eq!(settings(&mut s, copy["name"].as_str().unwrap()), settings(&mut s, "[Default]"));
    let at = steps(&s);
    run(&mut s, "trap.presetReset", json!({}));
    assert_eq!(settings(&mut s, "[Default]"), built_in);
    run(&mut s, "trap.presetReset", json!({}));
    assert_eq!(steps(&s), at + 1, "there is nothing left to reset");
}

/// Presets come out of another document by the conflict rule asked for, as one step and without
/// its `[Default]`, which the result names. A file with none, an IDML path and damaged files change
/// nothing.
#[test]
fn a_load_takes_the_presets_of_another_document() {
    let mut other = new_document();
    run(&mut other, "trap.presetSave", json!({"name": "Web", "settings": {"widthDefault": 1.5}}));
    run(&mut other, "trap.presetSave", json!({"name": "Offset"}));
    run(&mut other, "trap.presetSave", json!({"name": "[Default]", "settings": {"step": 20}}));
    let file = as_file(&other);

    let mut s = new_document();
    run(&mut s, "trap.presetSave", json!({"name": "Web", "settings": {"widthDefault": 0.1}}));
    let (own, at, before) = (settings(&mut s, "Web"), steps(&s), rows(&mut s));
    let r = run(&mut s, "trap.presetLoad", json!({"base64": file}));
    assert_eq!(settings(&mut s, "Web"), own, "both are kept");
    let renamed = r["renamed"][0]["to"].as_str().unwrap().to_owned();
    assert_eq!(settings(&mut s, &renamed), settings(&mut other, "Web"));
    assert!(names(&mut s).contains(&"Offset".to_owned()));
    assert_eq!(r["skipped"], json!(["[Default]"]));
    assert_eq!(settings(&mut s, "[Default]"), before[0]["settings"]);
    assert_eq!(steps(&s), at + 1);
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(rows(&mut s), before);
    run(&mut s, "trap.presetLoad", json!({"base64": file, "onConflict": "replace"}));
    assert_eq!(settings(&mut s, "Web"), settings(&mut other, "Web"));
    assert_eq!(names(&mut s).len(), before.len() + 1);

    let preset = |v: Value| base64_encode(&serde_json::to_vec(&v).unwrap());
    let huge = format!(r#"{{"format":"trap","version":1,"widthDefault":1{}}}"#, "0".repeat(5_000));
    let load = |name: &str, base64: String| ("trap.presetLoad", json!({"name": name, "base64": base64}));
    refused(
        &mut s,
        &[
            load("Empty.designcraft", as_file(&new_document())),
            load("Cut.designcraft", file[..file.len() / 2].to_owned()),
            load("Cut.json", base64_encode(br#"{"format":"trap","ver"#)),
            load("Foreign.json", preset(json!({"format": "document", "version": 1}))),
            load("Newer.json", preset(json!({"format": "trap", "version": 2}))),
            load("Range.json", preset(json!({"format": "trap", "version": 1, "step": 0}))),
            load("Huge.json", base64_encode(huge.as_bytes())),
            load("bad\u{7}name.json", preset(json!({"format": "trap", "version": 1}))),
            ("trap.presetLoad", json!({"path": "/nowhere/Plates.idml"})),
        ],
    );
}

/// An entry this build can't read, as a newer one may write, keeps its place: the document opens,
/// lists don't show it, and no save, copy or load writes over it. `[Default]` falls back to the
/// built-in settings.
#[test]
fn an_unreadable_preset_is_never_written_over() {
    let mut s = new_document();
    run(&mut s, "trap.presetSave", json!({"name": "Coated"}));
    run(&mut s, "trap.presetSave", json!({"name": "[Default]", "settings": {"step": 20}}));
    let mut doc = (*s.doc().unwrap().doc).clone();
    for entry in doc.presets.0.get_mut("trap").unwrap() {
        entry.settings["joinStyle"] = json!("fromTheFuture");
    }
    let held = doc.presets.clone();
    let file = base64_encode(&file_bytes(&doc).unwrap());
    run(&mut s, "file.openBytes", json!({"name": "Newer.designcraft", "base64": file}));

    let shown = rows(&mut s);
    assert!(shown.iter().all(|r| r["source"] == "builtIn"), "{shown:?}");
    assert_eq!(shown[0]["settings"], shown[1]["settings"]);
    assert_eq!((&shown[0]["unreadable"], shown[0].get("overridden")), (&json!(true), None));
    refused(
        &mut s,
        &[
            ("trap.presetSave", json!({"name": "coated", "settings": {"step": 20}})),
            ("trap.presetSave", json!({"name": "[Default]", "settings": {"step": 20}})),
            ("preset.save", json!({"kind": "trap", "into": "document", "name": "Coated", "settings": {}})),
        ],
    );
    let mut other = new_document();
    run(&mut other, "trap.presetSave", json!({"name": "Coated"}));
    run(&mut s, "trap.presetLoad", json!({"base64": as_file(&other), "onConflict": "replace"}));
    let now = &s.doc().unwrap().doc.presets;
    assert!(held.get("trap").iter().all(|e| now.get("trap").contains(e)));
}
