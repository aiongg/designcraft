//! The mixed ink dialogs in the real dialog host, driven with pointer and key events.

use super::super::mixed_ink_groups::{LIMIT_ID, NEW_ID, OPTIONS_ID};
use super::super::table_layout_kit::{self as kit, FIELD};
use crate::DesignApp;
use designcraft_color::{InkRef, ProcessInk};
use designcraft_doc::Document;
use egui::accesskit::Role;
use egui_kittest::Harness;
use serde_json::{Value, json};

const BUTTON: &[Role] = &[Role::Button];
const CHECK: &[Role] = &[Role::CheckBox];
const CYAN: InkRef = InkRef::Process(ProcessInk::Cyan);

/// The dialog `command` opens, in a document with the spot swatches "Gold" and "Navy".
fn dialog(command: &str, params: Value) -> Harness<'static, DesignApp> {
    let mut app = kit::app(1, false);
    for (name, c, y) in [("Gold", 0, 80), ("Navy", 100, 0)] {
        app.run("swatch.create", json!({"name": name, "color": {"c": c, "m": 60, "y": y, "k": 10}, "spot": true})).unwrap();
    }
    app.run(command, params).unwrap();
    kit::harness(app)
}

fn doc<'a>(h: &'a Harness<'_, DesignApp>) -> &'a Document {
    &h.state().session.doc().unwrap().doc
}

fn spot(name: &str) -> InkRef {
    InkRef::Spot(name.to_owned())
}

/// The percentage of `ink` in mixed ink `name`; `None` when the mix doesn't hold it.
fn share(h: &Harness<'_, DesignApp>, name: &str, ink: &InkRef) -> Option<f32> {
    let swatch = doc(h).swatch(name).unwrap_or_else(|| panic!("no swatch {name}"));
    let mix = swatch.mixed.as_ref().unwrap_or_else(|| panic!("{name} is no mixed ink"));
    mix.parts.iter().find(|p| p.ink == *ink && p.included).map(|p| p.percent)
}

fn open_id<'a>(h: &'a Harness<'_, DesignApp>) -> Option<&'a str> {
    h.state().ui.dialog.as_ref().map(|d| d.id.as_str())
}

/// OK and Add wait for two inks, one of them a spot ink, and say so; Add keeps the inks for a variation.
#[test]
fn a_mixed_ink_needs_a_spot_ink_and_add_keeps_the_mix() {
    let mut h = dialog("app.mixedInkDialog", json!({"name": "Mix"}));
    let steps = kit::undo_steps(&h);
    kit::click(&mut h, CHECK, "Include Gold", 0);
    assert!(kit::shows(&h, "Include at least two inks"));
    kit::click(&mut h, CHECK, "Include Gold", 0);
    for ink in ["Include Cyan", "Include Magenta"] {
        kit::click(&mut h, CHECK, ink, 0);
    }
    assert!(kit::shows(&h, "Include at least one spot ink"));
    assert!(kit::disabled(&h, BUTTON, "OK", 0) && kit::disabled(&h, BUTTON, "Add", 0));

    kit::click(&mut h, CHECK, "Include Magenta", 0);
    kit::click(&mut h, CHECK, "Include Gold", 0);
    kit::type_and_commit(&mut h, "Cyan percent", 0, "20");
    kit::type_and_commit(&mut h, "Gold percent", 0, "30.5");
    kit::click(&mut h, BUTTON, "Add", 0);
    kit::type_and_commit(&mut h, "Gold percent", 0, "60");
    kit::click(&mut h, BUTTON, "OK", 0);
    assert!(open_id(&h).is_none(), "{}", kit::draft(&h).s("status"));
    for (name, gold) in [("Mix", 30.5), ("Mix 2", 60.0)] {
        let shares = [CYAN, spot("Gold"), InkRef::Process(ProcessInk::Magenta)].map(|ink| share(&h, name, &ink));
        assert_eq!(shares, [Some(20.0), Some(gold), None], "{name}");
    }
    assert_eq!(kit::undo_steps(&h), steps + 2);
}

/// Previewing makes nothing. Percentages over 100 are asked about: Cancel goes back to the dialog as it was, Continue
/// limits them.
#[test]
fn a_group_over_100_percent_is_made_only_after_asking() {
    let mut h = dialog("app.mixedInkGroupDialog", json!({"name": "Tints"}));
    let (steps, before) = (kit::undo_steps(&h), doc(&h).clone());
    for ink in ["Include Cyan", "Include Gold"] {
        kit::click(&mut h, CHECK, ink, 0);
    }
    for (field, value) in [("Initial Cyan", "80"), ("Repeat Cyan", "3"), ("Increment Cyan", "20"), ("Initial Gold", "10")] {
        kit::type_and_commit(&mut h, field, 0, value);
    }
    kit::click(&mut h, BUTTON, "Preview Swatches", 0);
    assert!(kit::draft(&h).mixed_group.is_some(), "{}", kit::draft(&h).s("status"));
    kit::type_and_commit(&mut h, "Initial Gold", 0, "15");
    assert!(kit::draft(&h).mixed_group.is_none(), "the preview was of other values");

    kit::click(&mut h, BUTTON, "OK", 0);
    assert_eq!(open_id(&h), Some(LIMIT_ID));
    kit::click(&mut h, BUTTON, "Cancel", 0);
    assert_eq!(open_id(&h), Some(NEW_ID));
    assert_eq!((kit::undo_steps(&h), doc(&h)), (steps, &before));

    kit::click(&mut h, BUTTON, "OK", 0);
    kit::click(&mut h, BUTTON, "Continue", 0);
    assert!(open_id(&h).is_none());
    let children = doc(&h).mixed_ink_children("Tints");
    let shares = |ink: &InkRef| children.iter().map(|name| share(&h, name, ink).unwrap()).collect::<Vec<_>>();
    assert_eq!((shares(&CYAN), shares(&spot("Gold"))), (vec![80.0, 100.0, 100.0, 100.0], vec![15.0; 4]));
    assert_eq!(kit::undo_steps(&h), steps + 1);
}

/// Another ink takes the place of a group's in all its swatches with their percentages, in one step. The group keeps a
/// spot ink, and its swatches become process colours together.
#[test]
fn group_options_replace_an_ink_and_convert_the_group() {
    let inks = json!([{"process": "cyan", "initial": 20}, {"ink": "Gold", "initial": 10, "repeat": 2, "increment": 30}]);
    let mut h = dialog("swatch.createMixedInkGroup", json!({"name": "Tints", "inks": inks}));
    h.state_mut().run("app.mixedInkGroupOptions", json!({"name": "Tints"})).unwrap();
    kit::steps(&mut h, 3);
    let children = doc(&h).mixed_ink_children("Tints");
    let shares = |h: &Harness<'_, DesignApp>, ink: &str| children.iter().map(|name| share(h, name, &spot(ink))).collect::<Vec<_>>();
    let (steps, gold) = (kit::undo_steps(&h), shares(&h, "Gold"));
    assert!(kit::disabled(&h, FIELD, "Repeat Gold", 0));
    kit::pick(&mut h, "Replace Gold", "Navy");
    kit::click(&mut h, BUTTON, "OK", 0);
    assert!(open_id(&h).is_none(), "{}", kit::draft(&h).s("status"));
    assert_eq!((shares(&h, "Navy"), kit::undo_steps(&h)), (gold, steps + 1));

    h.state_mut().run("app.mixedInkGroupOptions", json!({"name": "Tints"})).unwrap();
    kit::steps(&mut h, 3);
    kit::click(&mut h, CHECK, "Include Navy", 0);
    assert_eq!(open_id(&h), Some(OPTIONS_ID));
    assert!(kit::disabled(&h, BUTTON, "OK", 0));
    kit::click(&mut h, BUTTON, "Convert Mixed Ink Swatches to Process", 0);
    assert!(open_id(&h).is_none());
    assert!(doc(&h).mixed_ink_groups.is_empty());
    assert!(children.iter().all(|name| doc(&h).swatch(name).is_some_and(|w| w.mixed.is_none())));
    assert!(h.state().ui.status.contains("Navy"), "the plate that went is named: {}", h.state().ui.status);
}
