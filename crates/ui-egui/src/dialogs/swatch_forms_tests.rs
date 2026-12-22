//! The swatch dialogs in the real dialog host, driven with pointer and key events. A caption names the one control of its
//! field, colon included ("Swatch Name:"); controls that share a row keep their own names ("Tint", "Location").

use super::super::table_layout_kit::{self as kit, FIELD};
use super::NEW_ID;
use crate::DesignApp;
use crate::dialogs::Dialog;
use designcraft_color::{Color, ColorType, Swatch, SwatchValue};
use designcraft_doc::Document;
use egui::{Key, Modifiers, accesskit::Role};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use serde_json::{Value, json};

const BUTTON: &[Role] = &[Role::Button];
const CHECK: &[Role] = &[Role::CheckBox];

/// A document with the spot swatch "Brand" on a frame, selected, and the gradient swatch "Fade".
fn app() -> DesignApp {
    let mut app = kit::app(1, false);
    app.run("swatch.create", json!({"name": "Brand", "color": {"c": 0, "m": 80, "y": 100, "k": 0}, "spot": true})).unwrap();
    app.run(
        "swatch.create",
        json!({"name": "Fade", "gradient": {"stops": [{"location": 0, "swatch": "Brand"}, {"location": 100, "color": "#ffffff"}]}}),
    )
    .unwrap();
    app.run("frame.create", json!({"rect": [72, 72, 200, 200], "content": "unassigned"})).unwrap();
    app.run("object.fill", json!({"swatch": "Brand"})).unwrap();
    app
}

fn new_dialog(mut app: DesignApp, params: Value) -> Harness<'static, DesignApp> {
    app.run("app.newColorSwatchDialog", params).unwrap();
    kit::harness(app)
}

fn doc<'a>(h: &'a Harness<'_, DesignApp>) -> &'a Document {
    &h.state().session.doc().unwrap().doc
}

fn swatch(h: &Harness<'_, DesignApp>, name: &str) -> Swatch {
    doc(h).swatch(name).unwrap_or_else(|| panic!("no swatch {name}")).clone()
}

fn is_open(h: &Harness<'_, DesignApp>) -> bool {
    h.state().ui.dialog.is_some()
}

/// Add makes one swatch and one undo step each time and stays open, also from a field whose text isn't committed yet;
/// Done, and OK right after Add, add nothing more.
#[test]
fn add_makes_one_swatch_each_time_and_done_makes_none() {
    let _settings = designcraft_engine::colormgmt::lock_settings();
    for close in ["Done", "OK"] {
        let mut h = new_dialog(app(), json!({}));
        let (steps, before) = (kit::undo_steps(&h), doc(&h).clone());
        for (channel, value) in [("C", "10"), ("M", "20"), ("Y", "30"), ("K", "0")] {
            kit::type_and_commit(&mut h, channel, 0, value);
        }
        kit::click(&mut h, BUTTON, "Add", 0);
        assert!(is_open(&h));
        let first = swatch(&h, "C=10 M=20 Y=30 K=0");
        assert!(!first.named && !first.hidden, "the name goes on following the values");
        assert_eq!(kit::draft(&h).s("status"), "Added C=10 M=20 Y=30 K=0");

        kit::type_into(&mut h, "C", 0, "40");
        // Alt with the letter is a Windows and Linux shortcut.
        if crate::keys::platform().is_mac() {
            kit::click(&mut h, BUTTON, "Add", 0);
        } else {
            kit::key(&mut h, Key::A, Modifiers::ALT);
        }
        assert!(doc(&h).swatch("C=40 M=20 Y=30 K=0").is_some(), "the typed text counts");
        kit::click(&mut h, BUTTON, close, 0);
        assert!(!is_open(&h));
        assert_eq!(kit::undo_steps(&h), steps + 2);
        for _ in 0..2 {
            h.state_mut().run("edit.undo", json!({})).unwrap();
        }
        assert_eq!(doc(&h), &before, "the swatches were applied to nothing");
    }
}

/// A refused OK keeps the dialog and the document as they are. An unnamed colour, which the panel doesn't list, is not in
/// the way of a name.
#[test]
fn a_name_that_cant_be_used_is_refused_in_the_dialog() {
    let _settings = designcraft_engine::colormgmt::lock_settings();
    let mut app = app();
    app.run("object.color", json!({"color": {"c": 10, "m": 0, "y": 0, "k": 0}})).unwrap();
    let mut h = new_dialog(app, json!({}));
    let steps = kit::undo_steps(&h);
    kit::click(&mut h, BUTTON, "Add", 0);
    assert_eq!(kit::undo_steps(&h), steps + 1, "the colour in front, unnamed until now: {}", kit::draft(&h).s("status"));
    assert!(!swatch(&h, "C=10 M=0 Y=0 K=0").hidden);

    let before = doc(&h).clone();
    kit::click(&mut h, CHECK, "Name with Color Value", 0);
    for name in ["", "Brand"] {
        kit::type_into(&mut h, "Swatch Name:", 0, name);
        kit::click(&mut h, BUTTON, "OK", 0);
        assert!(is_open(&h) && !kit::draft(&h).s("status").is_empty(), "{name:?}");
        assert_eq!(doc(&h), &before, "{name:?}");
    }
    kit::type_into(&mut h, "Swatch Name:", 0, "Brand 2");
    kit::click(&mut h, BUTTON, "OK", 0);
    assert!(!is_open(&h) && swatch(&h, "Brand 2").named);
}

/// A spot ink needs a name that isn't its values.
#[test]
fn a_new_spot_swatch_asks_for_a_name() {
    let mut h = new_dialog(app(), json!({}));
    kit::pick(&mut h, "Color Type:", "Spot");
    let before = doc(&h).clone();
    kit::click(&mut h, BUTTON, "OK", 0);
    assert!(is_open(&h));
    assert_eq!(doc(&h), &before);
    kit::type_into(&mut h, "Swatch Name:", 0, "Gold");
    kit::click(&mut h, BUTTON, "OK", 0);
    assert!(matches!(swatch(&h, "Gold").value, SwatchValue::Color { color_type: ColorType::Spot, .. }));
}

/// The dialogs open on the first field the user can type in, which is not a name they can't change. With no such field it
/// is the control that can still be used.
#[test]
fn the_dialogs_open_on_a_control_that_takes_input() {
    let _settings = designcraft_engine::colormgmt::lock_settings();
    const NAME: (Role, &str) = (Role::TextInput, "Swatch Name:");
    const FIRST_INK: (Role, &str) = (Role::SpinButton, "C");
    let new = "app.newColorSwatchDialog";
    let options = "app.swatchOptionsDialog";
    for (command, params, (role, label)) in [
        (new, json!({}), FIRST_INK),
        (new, json!({"name": "Rust"}), NAME),
        (new, json!({"type": "spot"}), NAME),
        (new, json!({"kind": "tint", "base": "Brand"}), NAME),
        (new, json!({"kind": "gradient"}), NAME),
        ("app.mixedInkDialog", json!({}), NAME),
        ("app.mixedInkGroupDialog", json!({}), (Role::TextInput, "Name:")),
        (options, json!({"name": "Brand"}), NAME),
        (options, json!({"name": "Fade"}), NAME),
        // The name follows the values.
        (options, json!({"name": "C=10 M=20 Y=30 K=0"}), FIRST_INK),
        (options, json!({"name": "[Paper]"}), (Role::SpinButton, "R")),
        (options, json!({"name": "[Black]"}), (Role::Button, "Close")),
        // A placed graphic defines it.
        (options, json!({"name": "Gold"}), (Role::ComboBox, "Color Type:")),
    ] {
        let mut app = app();
        app.run("swatch.create", json!({"color": {"c": 10, "m": 20, "y": 30, "k": 0}, "nameWithValue": true})).unwrap();
        crate::panels::swatches::spot_tests::place_ink(&mut app, "Gold", [0.0, 0.3, 1.0, 0.0]);
        app.run(command, params.clone()).unwrap();
        let h = kit::harness(app);
        assert!(!kit::disabled(&h, &[role], label, 0), "{command} {params}: {label} takes no input");
        assert!(h.get_by_role_and_label(role, label).is_focused(), "{command} {params}: not on {label}");
    }
}

/// A new tint is named by its base and percentage until the user types a name.
#[test]
fn a_new_tint_swatch_is_named_after_its_base_until_a_name_is_typed() {
    let mut h = new_dialog(app(), json!({"kind": "tint", "base": "Brand"}));
    kit::type_and_commit(&mut h, "Tint", 0, "30");
    kit::click(&mut h, BUTTON, "Add", 0);
    kit::type_and_commit(&mut h, "Tint", 0, "60");
    kit::type_into(&mut h, "Swatch Name:", 0, "Soft Brand");
    kit::click(&mut h, BUTTON, "OK", 0);
    assert!(!is_open(&h));
    for (name, percent) in [("Brand 30%", 30.0), ("Soft Brand", 60.0)] {
        let SwatchValue::Tint { base, tint } = swatch(&h, name).value else { panic!("{name} is a tint") };
        assert!(base == "Brand" && (tint * 100.0 - percent).abs() < 1e-3, "{name}: {tint} of {base}");
    }
    let mut app = app();
    for refused in [json!({"kind": "tint", "base": "Fade"}), json!({"kind": 5}), json!({"type": true}), json!({"name": 5})] {
        assert!(app.run("app.newColorSwatchDialog", refused.clone()).is_err(), "{refused}");
        assert!(app.ui.dialog.is_none());
    }
}

/// OK sends what changed, in one step, and nothing when nothing did; trying another colour mode and coming back is no
/// change.
#[test]
fn swatch_options_changes_only_what_was_edited() {
    let _settings = designcraft_engine::colormgmt::lock_settings();
    let mut app = app();
    crate::dialogs::open_swatch_options(&mut app, "Brand").unwrap();
    let mut h = kit::harness(app);
    let (steps, before) = (kit::undo_steps(&h), doc(&h).clone());
    kit::pick(&mut h, "Color Mode", "RGB");
    kit::pick(&mut h, "Color Mode", "CMYK");
    kit::click(&mut h, BUTTON, "OK", 0);
    assert!(!is_open(&h));
    assert_eq!((kit::undo_steps(&h), doc(&h)), (steps, &before));

    crate::dialogs::open_swatch_options(h.state_mut(), "Brand").unwrap();
    kit::steps(&mut h, 3);
    kit::pick(&mut h, "Color Mode", "RGB");
    kit::type_and_commit(&mut h, "HEX", 0, "#e05010");
    kit::type_into(&mut h, "Swatch Name:", 0, "Brand Orange");
    kit::click(&mut h, BUTTON, "OK", 0);
    assert!(!is_open(&h));
    let edited = swatch(&h, "Brand Orange");
    let SwatchValue::Color { color: color @ Color::Rgb { .. }, color_type: ColorType::Spot } = edited.value else { panic!("{edited:?}") };
    assert_eq!(color.to_rgba8(1.0)[..3], [0xe0, 0x50, 0x10]);
    assert_eq!(kit::undo_steps(&h), steps + 1);
    h.state_mut().run("edit.undo", json!({})).unwrap();
    assert_eq!(doc(&h), &before);
}

/// A name that the dialog wouldn't take as typed, from an imported file, is no change either.
#[test]
fn swatch_options_leaves_a_name_nobody_edited() {
    let mut app = app();
    app.session
        .edit(|d, _| {
            d.swatches.push(Swatch::color("Brand ", Color::BLACK));
            Ok(())
        })
        .unwrap();
    crate::dialogs::open_swatch_options(&mut app, "Brand ").unwrap();
    let mut h = kit::harness(app);
    let (steps, before) = (kit::undo_steps(&h), doc(&h).clone());
    kit::click(&mut h, BUTTON, "OK", 0);
    assert!(!is_open(&h), "{}", kit::draft(&h).s("status"));
    assert_eq!((kit::undo_steps(&h), doc(&h)), (steps, &before));
}

/// A tint swatch takes another base and tint, and what uses it follows.
#[test]
fn swatch_options_gives_a_tint_another_base() {
    let mut app = app();
    app.run("swatch.create", json!({"name": "Slate", "color": {"c": 60, "m": 40, "y": 30, "k": 20}})).unwrap();
    app.run("swatch.create", json!({"base": "Brand", "tint": 0.4})).unwrap();
    crate::dialogs::open_swatch_options(&mut app, "Brand 40%").unwrap();
    let mut h = kit::harness(app);
    let steps = kit::undo_steps(&h);
    kit::pick(&mut h, "Base Color:", "Slate");
    kit::type_and_commit(&mut h, "Tint", 0, "70");
    kit::click(&mut h, BUTTON, "OK", 0);
    let SwatchValue::Tint { base, tint } = swatch(&h, "Brand 40%").value else { panic!("still a tint") };
    assert!(base == "Slate" && (tint - 0.7).abs() < 1e-5, "{tint} of {base}");
    assert_eq!(kit::undo_steps(&h), steps + 1);
}

/// A swatch a placed graphic defines takes another type and nothing else: OK sends the type alone, which the command
/// refuses with any other field.
#[test]
fn swatch_options_of_a_placed_swatch_sends_only_its_type() {
    let mut app = app();
    crate::panels::swatches::spot_tests::place_ink(&mut app, "Gold", [0.0, 0.3, 1.0, 0.0]);
    crate::dialogs::open_swatch_options(&mut app, "Gold").unwrap();
    let mut h = kit::harness(app);
    let before = swatch(&h, "Gold");
    assert!(kit::shows(&h, "This color comes from a placed graphic. Only its type and varnish setting can be changed."));
    assert!(kit::disabled(&h, FIELD, "Swatch Name:", 0) && kit::disabled(&h, FIELD, "C", 0));
    kit::pick(&mut h, "Color Type:", "Process");
    kit::click(&mut h, BUTTON, "OK", 0);
    assert!(!is_open(&h), "{}", kit::draft(&h).s("status"));
    let sent: Vec<Value> = kit::journal(&h, "swatch.options").into_iter().map(|(_, params)| params).collect();
    assert_eq!(sent, [json!({"name": "Gold", "spot": false})]);
    let SwatchValue::Color { color, .. } = before.value else { panic!("{before:?}") };
    assert_eq!(swatch(&h, "Gold").value, SwatchValue::Color { color, color_type: ColorType::Process });
}

/// A kind of swatch this build has no fields for is shown, not edited.
#[test]
fn a_kind_the_dialog_does_not_know_has_ok_off() {
    let mut app = app();
    app.ui.dialog = Some(Dialog::new(super::OPTIONS_ID, json!({"kind": "someday", "name": "Brand", "swatchName": "Brand"})));
    let mut h = kit::harness(app);
    let before = doc(&h).clone();
    assert!(kit::shows(&h, "This swatch can't be edited here."));
    assert!(kit::disabled(&h, BUTTON, "OK", 0) && kit::disabled(&h, FIELD, "Swatch Name:", 0));
    kit::click(&mut h, BUTTON, "Close", 0);
    assert!(!is_open(&h));
    assert_eq!(doc(&h), &before);
}

/// With no document open the dialogs change the swatches new documents start with.
#[test]
fn with_no_document_the_dialogs_edit_the_default_swatches() {
    let mut app = DesignApp::new_for_panel_tests(designcraft_engine::Session::new(), crate::Services::default());
    app.ui.language = "en".to_owned();
    let mut h = new_dialog(app, json!({"name": "House"}));
    assert_eq!(kit::draft(&h).id, NEW_ID);
    kit::click(&mut h, BUTTON, "OK", 0);
    assert!(!is_open(&h));
    crate::dialogs::open_swatch_options(h.state_mut(), "House").unwrap();
    kit::steps(&mut h, 3);
    kit::type_into(&mut h, "Swatch Name:", 0, "House Red");
    kit::click(&mut h, BUTTON, "OK", 0);
    assert!(!is_open(&h));
    h.state_mut().run("file.new", json!({})).unwrap();
    assert!(doc(&h).swatch("House Red").is_some() && doc(&h).swatch("House").is_none());
}

/// Add keeps the stops for a variation and numbers its name; Gradient Options changes the swatch itself, so what it fills
/// follows, and a stop on a swatch stays on it.
#[test]
fn gradient_swatches_are_added_as_variations_and_edited_for_every_use() {
    let _settings = designcraft_engine::colormgmt::lock_settings();
    let gradient = |h: &Harness<'_, DesignApp>, name: &str| match swatch(h, name).value {
        SwatchValue::Gradient { gradient } => gradient,
        other => panic!("{name}: {other:?}"),
    };
    let mut h = new_dialog(app(), json!({"kind": "gradient", "name": "Sky"}));
    let steps = kit::undo_steps(&h);
    kit::click(&mut h, BUTTON, "Add", 0);
    assert!(is_open(&h));
    kit::type_and_commit(&mut h, "Opacity:", 0, "40");
    kit::click(&mut h, BUTTON, "Add", 0);
    kit::click(&mut h, BUTTON, "Done", 0);
    assert!(!is_open(&h));
    assert_eq!(kit::undo_steps(&h), steps + 2);
    let (sky, varied) = (gradient(&h, "Sky"), gradient(&h, "Sky 2"));
    assert!(varied.stops[0].opacity < sky.stops[0].opacity);
    assert_eq!(varied.stops[1], sky.stops[1]);

    let mut app = app();
    app.run("object.fill", json!({"swatch": "Fade"})).unwrap();
    app.run("app.swatchOptionsDialog", json!({"name": "Fade"})).unwrap();
    let mut h = kit::harness(app);
    let before = gradient(&h, "Fade");
    kit::type_and_commit(&mut h, "Opacity:", 0, "40");
    kit::click(&mut h, BUTTON, "OK", 0);
    let after = gradient(&h, "Fade");
    assert!(after.stops[0].opacity < before.stops[0].opacity);
    assert_eq!((after.stops[0].swatch.as_deref(), &after.stops[1]), (Some("Brand"), &before.stops[1]));
    let id = h.state().session.doc().unwrap().selection.items[0];
    assert_eq!(doc(&h).item(id).unwrap().fill.swatch, "Fade");
}

/// A value typed for one stop reaches it when a click on another stop ends the typing, and the next value goes to the stop
/// clicked.
#[test]
fn a_typed_value_reaches_its_stop_when_another_is_clicked() {
    let _settings = designcraft_engine::colormgmt::lock_settings();
    for (field, text) in [("Opacity:", "40"), ("Location", "30"), ("M", "50")] {
        let mut h = new_dialog(app(), json!({"kind": "gradient", "name": "Sky"}));
        kit::type_into(&mut h, field, 0, text);
        let at = h.get_by_label("Color stop 2 of 2").rect().center();
        kit::click_at(&mut h, at);
        kit::type_and_commit(&mut h, "Opacity:", 0, "70");
        kit::click(&mut h, BUTTON, "Add", 0);
        let SwatchValue::Gradient { gradient } = swatch(&h, "Sky").value else { panic!("no gradient") };
        let mut want = doc(&h).default_gradient();
        want.stops[1].opacity = 0.7;
        match field {
            "Opacity:" => want.stops[0].opacity = 0.4,
            "Location" => want.stops[0].offset = 0.3,
            _ => want.stops[0].color = Color::cmyk(0.0, 0.5, 0.0, 0.0),
        }
        for (got, want) in gradient.stops.iter().zip(&want.stops) {
            assert_eq!(got.color, want.color, "{field}");
            assert!((got.offset - want.offset).abs() < 1e-4 && (got.opacity - want.opacity).abs() < 1e-4, "{field}: {got:?} for {want:?}");
        }
    }
}

/// Delete on one of the last two stops leaves it and says why, in New Gradient Swatch and in Gradient Options.
#[test]
fn delete_on_one_of_the_last_two_stops_says_why_it_stays() {
    let _settings = designcraft_engine::colormgmt::lock_settings();
    let options = || {
        let mut app = app();
        app.run("app.swatchOptionsDialog", json!({"name": "Fade"})).unwrap();
        kit::harness(app)
    };
    for mut h in [new_dialog(app(), json!({"kind": "gradient", "name": "Sky"})), options()] {
        let at = h.get_by_label("Color stop 2 of 2").rect().center();
        kit::click_at(&mut h, at);
        kit::key(&mut h, Key::Delete, Modifiers::NONE);
        let status = h.state().ui.dialog.as_ref().expect("the dialog stays open").s("status");
        assert_eq!(status, crate::widgets::gradient_edit::NEEDS_TWO_STOPS);
        assert!(h.query_by_label("Color stop 2 of 2").is_some());
    }
}

/// The name for a variation goes on from a number only where the number before it is a swatch too.
#[test]
fn a_variations_name_keeps_a_number_that_is_part_of_the_name() {
    for (have, next) in [(&["Dusk"][..], "Dusk 2"), (&["Dusk", "Dusk 2"], "Dusk 3"), (&["Dusk", "Dusk 2024"], "Dusk 2024 2")] {
        let mut app = kit::app(1, false);
        for name in have {
            app.run("swatch.create", json!({"name": name, "color": "#336699"})).unwrap();
        }
        let doc = &app.session.doc().unwrap().doc;
        assert_eq!(super::super::gradient_form::next_name(doc, have.last().unwrap()), next, "{have:?}");
    }
}
