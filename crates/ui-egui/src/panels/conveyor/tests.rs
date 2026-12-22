//! The Content Conveyor panel in the window, with the pointer and with the keyboard.

use egui::accesskit::Role;
use egui::vec2;
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT as _, Queryable as _};
use serde_json::json;

use super::*;
use crate::test_window::{self, Window};

/// A window with `count` items on the conveyor and the panel open.
fn window(count: usize) -> Harness<'static, Window> {
    let mut app = DesignApp::new(designcraft_engine::Session::new(), crate::Services::default());
    app.ui.language = "en".to_owned();
    app.run("file.new", json!({})).unwrap();
    for at in 0..count {
        let id = app.run("frame.create", json!({"rect": [10 + 60 * at, 10, 60 + 60 * at, 40]})).unwrap()["id"].as_u64().unwrap();
        app.run("object.label", json!({"ids": [id], "label": format!("Item {at}")})).unwrap();
        app.run("conveyor.collect", json!({"ids": [id]})).unwrap();
    }
    app.run("app.contentConveyor", json!({})).unwrap();
    test_window::open(app, vec2(1400.0, 900.0))
}

fn click(h: &mut Harness<'static, Window>, role: Role, label: &str) {
    let at = h.get_by_role_and_label(role, label).rect().center();
    test_window::click_at(h, at);
}

fn disabled(h: &Harness<'static, Window>, label: &str) -> bool {
    h.get_by_role_and_label(Role::Button, label).accesskit_node().is_disabled()
}

/// The names of what says it is current, as a screen reader reads them.
fn current(h: &Harness<'static, Window>) -> Vec<String> {
    let names = h.query_all_by(|node| node.label().is_some_and(|label| label.ends_with(", Current")));
    let mut names: Vec<String> = names.filter_map(|node| node.accesskit_node().label()).collect();
    names.dedup();
    names
}

#[test]
fn browsing_stops_at_the_ends_and_the_current_item_says_so() {
    let mut h = window(3);
    assert_eq!(current(&h), ["Item 0, Current"]);
    assert!(disabled(&h, "Previous Item"));
    click(&mut h, Role::Button, "Next Item");
    click(&mut h, Role::Button, "Next Item");
    assert_eq!(current(&h), ["Item 2, Current"]);
    assert!(h.query_by_label("3 of 3").is_some() && disabled(&h, "Next Item"));
    let steps = h.state().app.session.active().unwrap().history.undo.len();
    click(&mut h, Role::Button, "Place Current Item");
    let app = &h.state().app;
    assert_eq!((app.session.conveyor.entries().len(), app.session.active().unwrap().history.undo.len()), (2, steps + 1));
    assert_eq!(current(&h), ["Item 1, Current"], "the last item takes its place");
}

/// The panel that opens with a tool leaves the keyboard to the page: the arrows browse the items at once, and nothing is
/// placed.
#[test]
fn the_arrows_browse_right_after_the_placer_is_chosen() {
    let mut h = window(3);
    h.state_mut().app.run("window.panel.close", json!({"panel": PANEL})).unwrap();
    h.run_steps(4);
    h.state_mut().app.run("tool.select", json!({"tool": PLACER})).unwrap();
    h.run_steps(6);
    assert!(crate::panel_docking::showing(&h.state().app, PANEL));
    for (key, current) in [(egui::Key::ArrowRight, 1), (egui::Key::ArrowRight, 2), (egui::Key::ArrowLeft, 1)] {
        for pressed in [true, false] {
            h.event(egui::Event::Key { key, physical_key: None, pressed, repeat: false, modifiers: egui::Modifiers::NONE });
            h.run_steps(2);
        }
        assert_eq!(h.state().app.session.conveyor.current(), current, "{key:?}");
    }
    assert_eq!(h.state().app.session.conveyor.entries().len(), 3);
}

/// Choosing one of the tools brings the panel up once, and it stays closed when the user closes it. The options come back
/// with the app's preferences.
#[test]
fn a_tool_opens_the_panel_and_the_options_are_kept_with_the_app() {
    let mut app = DesignApp::new(designcraft_engine::Session::new(), crate::Services::default());
    app.run("file.new", json!({})).unwrap();
    app.run("tool.select", json!({"tool": COLLECTOR})).unwrap();
    assert!(crate::panel_docking::showing(&app, PANEL));
    app.run("window.panel.close", json!({"panel": PANEL})).unwrap();
    app.run("tool.select", json!({"tool": PLACER})).unwrap();
    assert!(!crate::panel_docking::showing(&app, PANEL), "it was closed while the other tool was chosen");
    app.run("conveyor.options", json!({"createLink": true, "place": "next"})).unwrap();

    let saved = serde_json::to_vec(&app.ui).unwrap();
    let mut next = DesignApp::new(designcraft_engine::Session::new(), crate::Services::default());
    next.ui = crate::UiState::from_preferences_json(&saved).unwrap();
    let options = next.run("conveyor.options", json!({"mapStyles": false})).unwrap();
    assert_eq!((&options["createLink"], &options["place"], &options["mapStyles"]), (&json!(true), &json!("next"), &json!(false)));
}
