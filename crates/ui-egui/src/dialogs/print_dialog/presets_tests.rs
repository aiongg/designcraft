//! Print presets in the Print dialog, in their own dialog and from the File menu.

use egui::accesskit::Role;
use egui::{Key, Modifiers};
use egui_kittest::kittest::Queryable as _;
use serde_json::{Map, Value, json};

use super::super::table_layout_kit as kit;
use super::presets::{self, TAKEN};
use super::tests::says;
use super::{PRINT_SECTIONS, SectionSpec, host, preset_editor, print_params, separations};
use crate::DesignApp;
use crate::dialogs::{self, Dialog};
use designcraft_engine::cmd::{DOCUMENT_PRINT_SETTINGS, print_stored_keys};

const BUTTON: &[Role] = &[Role::Button];

/// Saves `settings` as another version wrote them, checked by nobody.
fn save(app: &mut DesignApp, name: &str, settings: &Value) {
    let keys: Vec<&String> = settings.as_object().unwrap().keys().collect();
    app.run("preset.save", json!({"kind": "print", "name": name, "settings": {}, "keep": keys, "from": settings})).unwrap();
}

fn preset(app: &mut DesignApp, name: &str) -> Value {
    app.run("preset.get", json!({"kind": "print", "name": name})).unwrap()["settings"].clone()
}

fn document(app: &mut DesignApp) -> Value {
    app.session.execute("document.outputSettings", &json!({"kind": "print"})).unwrap()["settings"].clone()
}

/// The entry the Print Preset menu shows; none for `[Custom]`.
fn held(app: &DesignApp, d: &Dialog) -> Option<String> {
    presets::rows(app, d).1
}

/// What drawing the dialog does to its draft.
fn draw(app: &mut DesignApp, d: &mut Dialog) {
    host::settle_fields(d);
    let _ = separations::settle(app, d);
    let specs: Vec<&'static SectionSpec> = PRINT_SECTIONS.iter().collect();
    let _ = host::sections(app, d, &specs, |_| true);
}

/// A value of each setting that isn't its default.
fn samples() -> Map<String, Value> {
    let mut samples = json!({
        "spreads": true, "bleed": [9.0, 9.0, 0.0, 4.5], "slug": true, "marks": {"crop": true, "type": "japanese"}, "standard": "x4",
        "compressImages": true, "compression": {"color": {"downsample": "bicubic", "ppi": 150.0}}, "output": {"conversion": "destination"},
        "flatten": "high", "tagged": true, "copies": 3, "collate": false, "duplex": "longEdge", "scaling": "exact", "colorMode": "gray",
        "textAsBlack": true, "colorManagement": {"handling": "printer"}, "grayscale": true, "sequence": "odd", "reverseOrder": true,
        "sendData": "optimized", "outputResolution": 300.0, "fonts": "complete", "asBitmap": true, "bitmapResolution": 150.0, "pagesPerJob": 2,
    });
    let more = json!({
        "layers": "all", "nonPrinting": true, "printBlankPages": false, "guides": {"rulers": true}, "inks": [{"ink": "Cyan", "print": false}],
        "allSpotsToProcess": true, "flip": "horizontal", "negative": true, "plateResolution": 300.0, "separationsOutput": "proof",
        "simulateOverprint": true, "paper": {"size": "a4"}, "orientation": "landscape", "position": "topLeft",
        "scale": {"width": 50.0, "height": 40.0}, "tile": {"mode": "auto", "overlap": 9.0}, "thumbnails": {"perSheet": 4},
    });
    let samples = samples.as_object_mut().unwrap();
    samples.extend(more.as_object().unwrap().clone());
    samples.clone()
}

/// Each setting, with a value of this version, a value it refuses and one with a member it doesn't know, and a setting it
/// doesn't know: drawn, and saved again after another setting changed, the preset holds it as it was written. A changed
/// setting is written from the dialog.
#[test]
fn a_preset_saved_from_the_dialog_loses_nothing_the_user_left_alone() {
    let mut app = kit::app(2, false);
    let samples = samples();
    for key in print_stored_keys().iter().copied().chain(["fromLater"]) {
        let sample = samples.get(key).cloned();
        assert!(sample.is_some() || key == "fromLater", "a sample for `{key}`");
        for value in sample.into_iter().chain([json!("fromLater"), json!({"fromLater": [1.5, {"a": true}]})]) {
            save(&mut app, "One", &json!({key: value}));
            let mut d = super::draft(&mut app, json!({"preset": "One"}));
            assert_eq!(held(&app, &d).as_deref(), Some("One"), "{key}: {value}");
            draw(&mut app, &mut d);
            assert_eq!(held(&app, &d).as_deref(), Some("One"), "{key}: {value}, drawn");

            let (field, other, changed) = if key == "copies" { ("collate", "collate", json!(false)) } else { ("copies", "copies", json!(7)) };
            d.set_field(field, changed.clone());
            draw(&mut app, &mut d);
            assert_eq!(held(&app, &d), None, "a changed setting makes the settings custom");
            presets::save(&mut app, &mut d, "One", true).unwrap();
            assert_eq!(held(&app, &d).as_deref(), Some("One"));
            let kept = preset(&mut app, "One");
            assert_eq!((&kept[key], &kept[other]), (&value, &changed));
        }
    }
    // Changed itself, a value of a later version gives way.
    save(&mut app, "One", &json!({"duplex": "sideways", "fromLater": 1}));
    let mut d = super::draft(&mut app, json!({"preset": "One"}));
    d.set_field("duplex", json!("shortEdge"));
    presets::save(&mut app, &mut d, "One", true).unwrap();
    let kept = preset(&mut app, "One");
    assert_eq!((&kept["duplex"], &kept["fromLater"]), (&json!("shortEdge"), &json!(1)));
}

/// Choosing a preset replaces every setting and nothing that is chosen for the job, and leaves the document alone.
#[test]
fn choosing_a_preset_fills_the_settings_and_keeps_the_job() {
    let mut app = kit::app(4, false);
    app.session.execute("document.outputSettings", &json!({"kind": "print", "settings": {"copies": 2, "reverseOrder": true}})).unwrap();
    save(&mut app, "Proof copy", &json!({"copies": 3, "collate": false, "marks": {"crop": true}, "scaling": "exact"}));
    save(&mut app, "Client set", &json!({"copies": 4, "futureOption": true}));
    let before = document(&mut app);
    dialogs::open_print(&mut app);
    let job = json!({"range": "range", "pages": "2-3", "separateSizes": true, "driverOptions": {"Tray": "2"}});
    app.ui.dialog.as_mut().unwrap().set_field("printer", json!("Press"));
    for (key, value) in job.as_object().unwrap() {
        app.ui.dialog.as_mut().unwrap().set_field(key, value.clone());
    }
    let mut h = kit::harness(app);
    let d = kit::draft(&h);
    assert_eq!(held(h.state(), d).as_deref(), Some(DOCUMENT_PRINT_SETTINGS));
    let listed: Vec<String> = presets::rows(h.state(), d).0.into_iter().map(|row| row.key).collect();
    assert_eq!(listed, [DOCUMENT_PRINT_SETTINGS, "[Default]", "Client set", "Proof copy"]);

    kit::pick_named_like(&mut h, "Print Preset", 0, "Proof copy");
    kit::steps(&mut h, 2);
    let d = kit::draft(&h);
    let p = print_params(d);
    assert_eq!((&p["copies"], &p["collate"], &p["scaling"], &p["marks"]["crop"]), (&json!(3), &json!(false), &json!("exact"), &json!(true)));
    assert_eq!(p["reverseOrder"], false, "a setting the preset leaves out is at its default");
    for (key, value) in job.as_object().unwrap() {
        assert_eq!(d.fields.get(key), Some(value), "`{key}` is the job's");
    }
    assert_eq!(d.s("printer"), "Press");
    assert!(d.s(host::NOTICE).contains("Proof copy"));

    // A script chooses as the menu does; an option of a later version is named.
    h.state_mut().ui.dialog.as_mut().unwrap().set_field("preset", json!("client SET"));
    kit::steps(&mut h, 2);
    let d = kit::draft(&h);
    assert_eq!((held(h.state(), d).as_deref(), d.n("copies")), (Some("Client set"), Some(4.0)));
    assert!(d.s(host::NOTICE).contains("futureOption"), "{}", d.s(host::NOTICE));
    h.state_mut().ui.dialog.as_mut().unwrap().set_field("preset", json!(DOCUMENT_PRINT_SETTINGS));
    kit::steps(&mut h, 2);
    let p = print_params(kit::draft(&h));
    assert_eq!((&p["copies"], &p["reverseOrder"]), (&json!(2), &json!(true)));
    let steps = kit::undo_steps(&h);
    dialogs::cancel(h.state_mut());
    assert_eq!((document(h.state_mut()), kit::undo_steps(&h)), (before, steps));
}

/// Save Preset over a preset asks, replaces it with what the dialog shows and leaves out what is chosen for the job.
#[test]
fn saving_over_a_preset_asks_and_replaces_it() {
    let mut app = kit::app(4, false);
    save(&mut app, "Proof copy", &json!({"copies": 3, "marks": {"crop": true}}));
    dialogs::open_print(&mut app);
    let d = app.ui.dialog.as_mut().unwrap();
    for (key, value) in [("preset", json!("Proof copy")), ("printer", json!("Press"))] {
        d.set_field(key, value);
    }
    let mut h = kit::harness(app);
    for (key, value) in [("copies", json!(5)), ("range", json!("range")), ("pages", json!("2-3"))] {
        h.state_mut().ui.dialog.as_mut().unwrap().set_field(key, value);
    }
    kit::steps(&mut h, 2);
    assert_eq!(held(h.state(), kit::draft(&h)), None);
    for (button, copies) in [("Cancel", 3), ("Replace", 5)] {
        kit::click(&mut h, BUTTON, "New…", 0);
        kit::steps(&mut h, 2);
        kit::type_text(&mut h, "proof COPY");
        kit::key(&mut h, Key::Enter, Modifiers::NONE);
        kit::steps(&mut h, 3);
        assert!(kit::shows(&h, "Replace Preset"), "the question is open");
        // The dialog under the question has a Cancel of its own.
        let nth = usize::from(button == "Cancel");
        kit::click(&mut h, BUTTON, button, nth);
        kit::steps(&mut h, 3);
        assert_eq!(preset(h.state_mut(), "Proof copy")["copies"], copies, "{button}");
    }
    let kept = preset(h.state_mut(), "Proof copy");
    assert_eq!(kept["marks"]["crop"], true);
    assert!(kept.as_object().unwrap().keys().all(|key| print_stored_keys().contains(&key.as_str())), "{kept}");
    assert_eq!(held(h.state(), kit::draft(&h)).map(|name| name.to_lowercase()).as_deref(), Some("proof copy"));
}

/// The user's default preset is what a document without print settings opens on, until the preset is deleted.
#[test]
fn an_edited_default_is_what_new_documents_open_on() {
    let mut app = kit::app(2, false);
    let copies = |app: &mut DesignApp| super::draft(app, Value::Null).n("copies");
    save(&mut app, "[Default]", &json!({"copies": 2}));
    assert_eq!(copies(&mut app), Some(2.0));
    app.session.execute("document.outputSettings", &json!({"kind": "print", "settings": {"copies": 5}})).unwrap();
    assert_eq!(copies(&mut app), Some(5.0));
    app.session.execute("document.outputSettings", &json!({"kind": "print", "clear": true})).unwrap();
    app.run("preset.delete", json!({"kind": "print", "names": ["[Default]"]})).unwrap();
    assert_eq!(copies(&mut app), Some(1.0));
}

/// File › Print Presets: a preset the command refuses opens the dialog with the preset and the reason, and one that prints
/// leaves the document's settings alone.
#[test]
fn printing_with_a_preset_at_once_opens_the_dialog_only_for_a_refusal() {
    let mut app = kit::app(4, false);
    save(&mut app, "scale", &json!({"copies": 3, "sequence": "odd", "spreads": true}));
    app.ui.print_printer = "Press".into();
    app.ui.print_destination = "pdf".into();
    let why = app.run("file.printWithPreset", json!({"name": "scale"})).unwrap_err();
    let d = app.ui.dialog.clone().unwrap();
    assert_eq!((d.id.as_str(), d.s("status"), d.n("copies"), d.s("section")), (super::ID, why, Some(3.0), "general".to_owned()));
    assert!(presets::direct(&d).is_none(), "the next Print prints what the dialog shows");
    dialogs::cancel(&mut app);
    assert!(document(&mut app).is_null());

    assert!(app.run("file.printWithPreset", json!({"name": "PDF/X-4"})).is_err() && app.ui.dialog.is_none(), "no print preset");

    save(&mut app, "Proof copy", &json!({"copies": 3}));
    let mut d = super::draft(&mut app, json!({"preset": "Proof copy"}));
    d.fields.insert(presets::DIRECT.into(), json!("Proof copy"));
    let params = presets::direct_params(&app, &d, "Proof copy");
    app.ui.dialog = Some(d.clone());
    let mut h = kit::harness(app);
    kit::steps(&mut h, 2);
    assert!(presets::direct(kit::draft(&h)).is_none(), "a dialog that is shown prints what it shows");
    let app = h.state_mut();
    app.ui.dialog = None;
    assert_eq!((&params["printer"], &params["preset"]), (&json!("Press"), &json!("Proof copy")));
    let result = json!({"printer": "Press", "pages": 4, "warnings": [], "skippedHidden": 0});
    super::finish(app, d, &params, Ok(result)).unwrap();
    assert!(app.ui.dialog.is_none() && document(app).is_null());
    assert!(app.ui.status.contains("Proof copy"), "{}", app.ui.status);
}

/// Define… keeps the dialog as it is behind the manager, whose Done brings it back; a preset deleted there is named.
#[test]
fn the_manager_gives_the_dialog_back() {
    let mut app = kit::app(4, false);
    save(&mut app, "Proof copy", &json!({"copies": 3}));
    save(&mut app, "Other", &json!({"copies": 9}));
    dialogs::open_print(&mut app);
    let d = app.ui.dialog.as_mut().unwrap();
    d.set_field("preset", json!("Proof copy"));
    let mut h = kit::harness(app);
    h.state_mut().ui.dialog.as_mut().unwrap().set_field("copies", json!(4));
    kit::steps(&mut h, 2);
    kit::click(&mut h, BUTTON, "Define…", 0);
    kit::steps(&mut h, 2);
    assert_eq!(kit::draft(&h).id, crate::presets_dialog::ID);
    h.state_mut().run("preset.delete", json!({"kind": "print", "names": ["Proof copy"]})).unwrap();
    dialogs::confirm(h.state_mut()).unwrap();
    kit::steps(&mut h, 2);
    let d = kit::draft(&h);
    assert_eq!((d.id.as_str(), d.n("copies"), held(h.state(), d)), (super::ID, Some(4.0), None));
    assert!(d.s(host::NOTICE).contains("Proof copy") && !presets::rows(h.state(), d).0.iter().any(|row| row.key == "Proof copy"));
}

/// The Summary names a preset's option that this version doesn't know, also once a setting was changed, which it shows as
/// changed. Settings of the document are no preset's.
#[test]
fn the_summary_names_a_presets_unknown_option() {
    const WARNING: &str = "Warning: preset option `futureOption` isn't available in this version";
    let mut app = kit::app(2, false);
    save(&mut app, "Later", &json!({"copies": 2, "futureOption": true}));
    app.ui.dialog = Some(super::draft(&mut app, json!({"preset": "Later", "section": "summary"})));
    let mut h = kit::harness(app);
    assert!(says(&h, WARNING));
    // The row's caption is a node of its own, with its text as its value.
    let copies = |h: &egui_kittest::Harness<'_, DesignApp>| {
        let mut values = h.query_all_by_label_contains("Copies").filter_map(|node| node.value());
        values.find(|value| value != "Copies").unwrap_or_default()
    };
    assert_eq!(copies(&h), "2");
    h.state_mut().ui.dialog.as_mut().unwrap().set_field("copies", json!(4));
    kit::steps(&mut h, 2);
    assert!(says(&h, WARNING) && held(h.state(), kit::draft(&h)).is_none());
    assert_eq!(copies(&h), "4", "the draft's own settings count");
    h.state_mut().ui.dialog.as_mut().unwrap().set_field("preset", json!(DOCUMENT_PRINT_SETTINGS));
    kit::steps(&mut h, 2);
    assert!(!says(&h, WARNING));
}

/// New… and Edit… of the manager: the sections without the job's rows, a name with its rules, and the options this version
/// doesn't know kept.
#[test]
fn a_preset_is_made_and_edited_in_its_own_dialog() {
    let mut app = kit::app(4, false);
    save(&mut app, "Taken", &json!({"copies": 8}));
    app.run("app.managePresets", json!({"kind": "print"})).unwrap();
    preset_editor::new(&mut app);
    let mut h = kit::harness(app);
    let steps = kit::undo_steps(&h);
    let named = |part: &str| h.query_all_by_label_contains(part).next().is_some();
    assert!(named("New Print Preset") && named("Copies") && named("Preset name"));
    assert!(!named("Print Parent Pages") && !named("Printer"), "nothing of one job");
    let confirm = |h: &mut egui_kittest::Harness<'_, DesignApp>, name: &str| {
        let d = h.state_mut().ui.dialog.as_mut().unwrap();
        d.set_field("name", json!(name));
        d.set_field("copies", json!(4));
        dialogs::confirm(h.state_mut())
    };
    for name in ["", "[Mine]", "Desktop Printing", DOCUMENT_PRINT_SETTINGS] {
        assert!(confirm(&mut h, name).is_err(), "`{name}`");
        assert_eq!(kit::draft(&h).id, preset_editor::ID);
    }
    assert!(confirm(&mut h, "Taken").is_err(), "asks first");
    assert_eq!(preset(h.state_mut(), "Taken")["copies"], 8);
    confirm(&mut h, "Taken").unwrap();
    assert_eq!((preset(h.state_mut(), "Taken")["copies"].clone(), kit::draft(&h).id.as_str()), (json!(4), crate::presets_dialog::ID));

    save(h.state_mut(), "Later", &json!({"copies": 2, "futureOption": {"a": [1]}}));
    preset_editor::edit(h.state_mut(), "Later");
    kit::steps(&mut h, 2);
    let d = kit::draft(&h);
    assert!(d.s(host::NOTICE).contains("futureOption") && d.fields[TAKEN]["settings"]["copies"] == 2);
    confirm(&mut h, "Later").unwrap();
    let later = preset(h.state_mut(), "Later");
    assert_eq!((&later["copies"], &later["futureOption"]), (&json!(4), &json!({"a": [1]})));
    assert_eq!(kit::undo_steps(&h), steps, "presets are no part of the document");

    // Cancel goes back to the manager too, which still has the dialog it was opened from.
    preset_editor::edit(h.state_mut(), "Later");
    dialogs::cancel(h.state_mut());
    assert_eq!(kit::draft(&h).id, crate::presets_dialog::ID);
}

/// Edited with no document open, where nothing says what the document's inks do, a preset holds what it held but for the
/// setting changed.
#[test]
fn a_preset_edited_without_a_document_keeps_its_settings() {
    let mut app = kit::app(2, false);
    let plates = json!({"colorMode": "separations", "inks": [{"ink": "Cyan", "frequency": 60, "fromLater": 1}], "plateResolution": 600});
    save(&mut app, "Plates", &plates);
    app.run("file.close", json!({})).unwrap();
    assert!(app.session.active().is_none());
    app.run("app.managePresets", json!({"kind": "print"})).unwrap();
    preset_editor::edit(&mut app, "Plates");
    app.ui.dialog.as_mut().unwrap().set_field("section", json!("output"));
    let mut h = kit::harness(app);
    kit::steps(&mut h, 2);
    h.state_mut().ui.dialog.as_mut().unwrap().set_field("copies", json!(4));
    kit::steps(&mut h, 2);
    dialogs::confirm(h.state_mut()).unwrap();
    let mut expected = plates;
    expected["copies"] = json!(4);
    let mut kept = preset(h.state_mut(), "Plates");
    kept.as_object_mut().unwrap().retain(|key, _| expected.get(key).is_some());
    assert_eq!(kept, expected);
    assert!(preset(h.state_mut(), "Plates").get("allSpotsToProcess").is_none(), "nobody chose it");
}
