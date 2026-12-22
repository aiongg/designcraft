use designcraft_color::{Color, SwatchValue};
use egui::vec2;
use egui_kittest::kittest::Queryable;
use serde_json::json;

use super::gradient_panel::live_drag;
use super::shared::{RampSel, set_stop, stops_json};
use crate::DesignApp;

fn app_with_frame() -> DesignApp {
    let mut app = DesignApp::new(designcraft_engine::Session::new(), crate::Services::default());
    app.run("file.new", json!({})).unwrap();
    app.run("frame.create", json!({"rect": [100, 100, 300, 300], "content": "unassigned"})).unwrap();
    app
}

fn gradient(app: &DesignApp) -> Option<designcraft_color::Gradient> {
    let d = &app.session.doc().unwrap().doc;
    let id = app.session.doc().unwrap().selection.items[0];
    designcraft_color::swatch::resolve_gradient(&d.swatches, &d.item(id).unwrap().fill.swatch).cloned()
}

#[test]
fn panel_edits_keep_cmyk_and_grey_stops() {
    let mut app = app_with_frame();
    app.run(
        "object.gradient",
        json!({"stops": [{"location": 0, "swatch": "C=0 M=100 Y=0 K=0"}, {"location": 50, "color": {"gray": 60}}, {"location": 100, "color": {"model": "gray", "k": 0.01}}]}),
    )
    .unwrap();
    let g = gradient(&app).unwrap();
    // What the panel sends when a stop moves: the colours come back exactly.
    let mut stops = stops_json(&g);
    stops[1]["location"] = json!(80.0);
    app.run("object.gradient", json!({"stops": stops})).unwrap();
    let g = gradient(&app).unwrap();
    assert_eq!(g.stops[0].color, Color::cmyk(0.0, 1.0, 0.0, 0.0));
    assert_eq!(g.stops[1].color, Color::gray(0.6));
    assert!((g.stops[1].offset - 0.8).abs() < 1e-6);
    assert_eq!(g.stops[2].color, Color::gray(0.01), "a 1 % grey stays 1 %");
    assert_eq!(g.stops[0].swatch.as_deref(), Some("C=0 M=100 Y=0 K=0"), "a stop keeps its swatch");
    assert_eq!(g.stops[1].swatch, None);
}

#[test]
fn a_drag_kept_from_a_longer_gradient_is_dropped() {
    let d = |h| Some((h, 0.5, false));
    assert_eq!(live_drag(d(RampSel::Stop(1)), 2), d(RampSel::Stop(1)));
    assert_eq!(live_drag(d(RampSel::Stop(2)), 2), None);
    assert_eq!(live_drag(d(RampSel::Mid(0)), 2), d(RampSel::Mid(0)));
    assert_eq!(live_drag(d(RampSel::Mid(1)), 2), None);
    assert_eq!(live_drag(d(RampSel::Mid(usize::MAX)), 2), None);
    let mut stops = vec![json!({"location": 0})];
    set_stop(&mut stops, 3, "location", json!(50));
    assert_eq!(stops, vec![json!({"location": 0})]);
}

/// The Gradient panel's thumbnail drags the selection's gradient onto the Swatches panel,
/// which keeps it as a gradient swatch.
#[test]
fn a_gradient_dragged_onto_the_swatches_becomes_a_swatch() {
    let mut app = app_with_frame();
    app.run("object.gradient", json!({})).unwrap();
    app.run("window.panel.float", json!({"panel": "gradient", "x": 300, "y": 120})).unwrap();
    app.run("window.panel.float", json!({"panel": "swatches", "x": 620, "y": 120})).unwrap();
    let named = |app: &DesignApp| app.session.doc().unwrap().doc.swatches.iter().filter(|w| !w.hidden).map(|w| w.name.clone()).collect::<Vec<_>>();
    let before = named(&app);
    let mut h = crate::test_window::open(app, vec2(1400.0, 900.0));
    h.run_steps(6);
    drag_gradient_to(&mut h, "[Black]");
    let after = named(&h.state().app);
    assert_eq!(after.len(), before.len() + 1);
    assert_eq!(after.last().map(String::as_str), Some("New Gradient Swatch"));
    let d = &h.state().app.session.doc().unwrap().doc;
    assert!(matches!(d.swatch("New Gradient Swatch").map(|w| &w.value), Some(SwatchValue::Gradient { .. })));
    let id = h.state().app.session.doc().unwrap().selection.items[0];
    assert_eq!(d.item(id).unwrap().fill.swatch, "New Gradient Swatch", "the object keeps it, now by name");
}

/// Drag the Gradient panel's thumbnail onto the Swatches panel row labelled `label`.
fn drag_gradient_to(h: &mut egui_kittest::Harness<'static, crate::test_window::Window>, label: &str) {
    use egui::{Event, Modifiers, PointerButton};
    // The thumbnail: the framework's button named Gradient.
    let from = h.get_by_role_and_label(egui::accesskit::Role::Button, "Gradient").rect().center();
    let to = h.get_by(|n| n.label().is_some_and(|l| crate::panels::swatches::names_swatch(&l, label))).rect().center();
    h.event(Event::PointerMoved(from));
    h.step();
    h.event(Event::PointerButton { pos: from, button: PointerButton::Primary, pressed: true, modifiers: Modifiers::NONE });
    h.step();
    for i in 1..=10 {
        h.event(Event::PointerMoved(from + (to - from) * (i as f32 / 10.0)));
        h.step();
    }
    h.event(Event::PointerButton { pos: to, button: PointerButton::Primary, pressed: false, modifiers: Modifiers::NONE });
    h.run_steps(4);
}

/// A colour group's row is part of the list too: a gradient dropped on it becomes a swatch.
#[test]
fn a_gradient_dropped_on_a_colour_group_becomes_a_swatch() {
    let mut app = app_with_frame();
    app.run("object.gradient", json!({})).unwrap();
    let group = app.run("swatch.newColorGroup", json!({})).unwrap()["name"].as_str().unwrap().to_string();
    app.run("window.panel.float", json!({"panel": "gradient", "x": 300, "y": 120})).unwrap();
    // Tall enough to show the group's row below the swatches.
    app.run("window.panel.float", json!({"panel": "swatches", "x": 620, "y": 120, "height": 700})).unwrap();
    let mut h = crate::test_window::open(app, vec2(1400.0, 900.0));
    h.run_steps(6);
    drag_gradient_to(&mut h, &group);
    let d = &h.state().app.session.doc().unwrap().doc;
    assert!(matches!(d.swatch("New Gradient Swatch").map(|w| &w.value), Some(SwatchValue::Gradient { .. })), "dropped on the group's row");
}
