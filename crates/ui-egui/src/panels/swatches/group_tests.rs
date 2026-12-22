//! Colour groups in the Swatches panel, driven by real pointer and key events: drags onto and among them, the view that
//! shows only them, and the name edited in place.

use egui::{Key, Modifiers, Pos2, pos2};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use serde_json::json;

use super::framework_panel_tests::{
    Panel, State, app_with_frame, chip, click_at, click_holding, drag, harness, key, options_only, row, undo_len, wait,
};
use super::rows::group_open;
use super::show;
use crate::DesignApp;

/// Top level "Port Fill", "Port Two" and "Port Three"; group "Kit" with "In One" and "In Two"; empty group "Spare".
fn app() -> DesignApp {
    let mut app = app_with_frame();
    for (name, color) in [("Port Two", "#c03060"), ("Port Three", "#3060c0"), ("In One", "#408020"), ("In Two", "#804020")] {
        app.run("swatch.create", json!({"name": name, "color": color})).unwrap();
    }
    app.run("swatch.newColorGroup", json!({"name": "Kit", "swatches": ["In One", "In Two"]})).unwrap();
    app.run("swatch.newColorGroup", json!({"name": "Spare"})).unwrap();
    app
}

fn members(h: &Harness<'_, State>, group: &str) -> Vec<String> {
    let groups = &h.state().app.session.active().unwrap().doc.color_groups;
    groups.iter().find(|g| g.name == group).unwrap().swatches.clone()
}

/// The top edge of the row `name`, where a drop lands ahead of it.
fn head(h: &Harness<'_, State>, name: &str) -> Pos2 {
    let rect = row(h, name).expect("the row");
    pos2(rect.left() + 10.0, rect.top() + rect.height() * 0.2)
}

/// Dropped onto a folder, open or folded, swatches go to the end of its group; dropped between its rows, to that place;
/// between top-level rows, out of it. Each drop is one undo step, one that changes nothing is none, and a special swatch
/// goes nowhere.
#[test]
fn installed_swatches_are_dragged_into_a_group_within_it_and_out() {
    let mut h = harness(app(), vec![show as Panel]);
    let undo = undo_len(&h);
    let (from, to) = (chip(&h, "Port Fill"), chip(&h, "Kit"));
    drag(&mut h, from, to);
    assert_eq!(members(&h, "Kit"), ["In One", "In Two", "Port Fill"], "onto an open folder");
    let (from, to) = (chip(&h, "Port Fill"), chip(&h, "Kit"));
    drag(&mut h, from, to);
    assert_eq!(undo_len(&h), undo + 1, "it is the last already");
    let (from, to) = (chip(&h, "Port Fill"), head(&h, "In One"));
    drag(&mut h, from, to);
    assert_eq!(members(&h, "Kit"), ["Port Fill", "In One", "In Two"], "ahead of the first");

    wait(&mut h);
    for (name, mods) in [("Port Two", options_only()), ("Port Three", Modifiers::COMMAND)] {
        let at = chip(&h, name);
        click_holding(&mut h, at, mods);
        wait(&mut h);
    }
    let (from, to) = (chip(&h, "Port Three"), head(&h, "In Two"));
    drag(&mut h, from, to);
    assert_eq!(members(&h, "Kit"), ["Port Fill", "In One", "Port Two", "Port Three", "In Two"]);
    assert_eq!(undo_len(&h), undo + 3);

    let (from, to) = (chip(&h, "In One"), head(&h, "C=100 M=0 Y=0 K=0"));
    drag(&mut h, from, to);
    assert!(!members(&h, "Kit").contains(&"In One".to_owned()));
    assert!(row(&h, "In One").unwrap().top() < row(&h, "C=100 M=0 Y=0 K=0").unwrap().top());
    assert!(h.state().app.ui.status.contains("out of Kit"), "{}", h.state().app.ui.status);
    let undo = undo_len(&h);
    let (from, to) = (chip(&h, "[Black]"), chip(&h, "Spare"));
    drag(&mut h, from, to);
    assert_eq!((members(&h, "Spare").len(), undo_len(&h)), (0, undo));

    let kit = chip(&h, "Kit");
    click_at(&mut h, kit);
    assert!(row(&h, "In Two").is_none(), "folded");
    wait(&mut h);
    let (from, to) = (chip(&h, "In One"), chip(&h, "Kit"));
    drag(&mut h, from, to);
    assert_eq!(members(&h, "Kit").last().map(String::as_str), Some("In One"));
}

/// Show Color Groups lists every group, empty ones too, with its colours alone: no top level, no [None], no gradients.
/// The view changes no group.
#[test]
fn installed_groups_view_shows_only_groups_and_their_colours() {
    let mut app = app();
    let stops = json!([{"location": 0, "color": "#ffffff"}, {"location": 100, "color": "#000000"}]);
    app.run("swatch.create", json!({"name": "Dusk", "gradient": {"stops": stops}})).unwrap();
    app.run("swatch.moveToGroup", json!({"swatches": ["Dusk"], "group": "Kit"})).unwrap();
    app.run("swatches.view", json!({"filter": "groups"})).unwrap();
    let mut h = harness(app, vec![show as Panel]);
    for name in ["Kit", "In One", "In Two", "Spare"] {
        assert!(row(&h, name).is_some(), "{name}");
    }
    for name in ["Port Fill", "[None]", "[Black]", "Dusk"] {
        assert!(row(&h, name).is_none(), "{name}");
    }
    assert_eq!(members(&h, "Kit"), ["In One", "In Two", "Dusk"]);
    // There is no top level to drop at above the first group.
    let (from, to) = (chip(&h, "In One"), head(&h, "Kit"));
    drag(&mut h, from, to);
    assert!(members(&h, "Kit").contains(&"In One".to_owned()));

    h.state_mut().app.run("swatch.deleteColorGroup", json!({"names": ["Kit", "Spare"]})).unwrap();
    wait(&mut h);
    assert!(h.query_by_label("This document has no color groups.").is_some());
}

/// F2 on a folder edits its name: a folded group stays folded and selected under the new one, and a name another group
/// has changes nothing.
#[test]
fn installed_group_renamed_in_place_stays_folded_and_a_taken_name_is_refused() {
    let mut h = harness(app(), vec![show as Panel]);
    let kit = chip(&h, "Kit");
    click_at(&mut h, kit);
    wait(&mut h);
    let undo = undo_len(&h);
    let rename = |h: &mut Harness<'_, State>, to: &str| {
        key(h, Key::F2, Modifiers::NONE);
        h.input_mut().events.push(egui::Event::Text(to.to_owned()));
        super::framework_panel_tests::steps(h, 1);
        key(h, Key::Enter, Modifiers::NONE);
    };
    rename(&mut h, "Brand");
    assert_eq!(members(&h, "Brand"), ["In One", "In Two"]);
    assert!(!group_open(&h.ctx, "Brand") && row(&h, "In One").is_none(), "still folded");
    assert_eq!(undo_len(&h), undo + 1);
    rename(&mut h, "Spare");
    assert_eq!(members(&h, "Brand").len(), 2, "the selected folder kept its name");
    assert_eq!(undo_len(&h), undo + 1);
    assert!(h.state().app.ui.status.contains("a group named `Spare` exists"), "{}", h.state().app.ui.status);
}
