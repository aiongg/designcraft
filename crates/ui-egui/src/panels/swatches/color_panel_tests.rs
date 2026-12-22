use egui::vec2;
use egui_kittest::kittest::Queryable;
use serde_json::json;

use crate::DesignApp;

fn fill(app: &DesignApp, id: u64) -> designcraft_color::Color {
    let d = &app.session.active().unwrap().doc;
    d.resolve_color(&d.item(designcraft_doc::ItemId(id)).unwrap().fill.swatch, 1.0).unwrap()
}

/// Wheel, chosen under the channels, shows the colour wheel instead of the spectrum, and a press on its hue ring
/// turns the fill to the hue there.
#[test]
fn the_color_wheel_picks_a_hue_for_the_fill() {
    let mut app = DesignApp::new(designcraft_engine::Session::new(), crate::Services::default());
    app.run("file.new", json!({})).unwrap();
    let id = app.run("frame.create", json!({"rect": [36, 36, 200, 200]})).unwrap()["id"].as_u64().unwrap();
    app.run("selection.set", json!({"ids": [id]})).unwrap();
    app.run("object.color", json!({"color": "#ff0000"})).unwrap();
    let mut h =
        crate::test_window::builder().with_size(vec2(320.0, 560.0)).build_ui_state(|ui, app: &mut DesignApp| super::color_panel(app, ui), app);
    h.run_steps(3);
    assert!(h.query_by_label("Color wheel").is_none(), "the spectrum shows at first");
    h.get_by_label("Wheel").click();
    h.run_steps(3);
    assert!(h.state().ui.color_panel_wheel, "the choice is kept");
    assert!(h.query_by_label("Color spectrum").is_none(), "the wheel replaces the spectrum");
    let wheel = h.get_by_label("Color wheel").rect();
    // The ring's left side: hue 180, cyan, opposite the red the fill starts with.
    let at = egui::pos2(wheel.center().x - wheel.width().min(wheel.height()) / 2.0 * 0.93, wheel.center().y);
    h.hover_at(at);
    h.drag_at(at);
    h.drop_at(at);
    h.run_steps(3);
    let [r, g, b] = fill(h.state(), id).to_rgb();
    assert!(g > r && b > r, "the fill turns towards cyan: {r} {g} {b}");
}

/// A number typed into the M field stays while typing and applies as a percent on Enter:
/// M 1 is 1 %, not 100 %.
#[test]
fn a_typed_channel_value_is_kept_and_applied_as_a_percent() {
    let mut app = DesignApp::new(designcraft_engine::Session::new(), crate::Services::default());
    app.run("file.new", json!({})).unwrap();
    let id = app.run("frame.create", json!({"rect": [36, 36, 200, 200]})).unwrap()["id"].as_u64().unwrap();
    app.run("selection.set", json!({"ids": [id]})).unwrap();
    app.run("object.color", json!({"color": {"c": 0, "m": 50, "y": 100, "k": 0}})).unwrap();
    let mut h =
        crate::test_window::builder().with_size(vec2(320.0, 300.0)).build_ui_state(|ui, app: &mut DesignApp| super::color_panel(app, ui), app);
    h.run_steps(3);
    let fields: Vec<egui::Rect> = h.query_all_by(|n| n.role() == egui::accesskit::Role::SpinButton).map(|n| n.rect()).collect();
    assert_eq!(fields.len(), 4, "C, M, Y and K fields");
    let m = fields[1].center();
    h.hover_at(m);
    h.drag_at(m);
    h.drop_at(m);
    h.run_steps(2);
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    h.event(egui::Event::Text("1".into()));
    h.run_steps(4);
    // The field writes its unit after the number ("1 %"): the number is what stays.
    let typed = h
        .query_by(|n| n.role() == egui::accesskit::Role::SpinButton && n.is_focused())
        .and_then(|n| n.value())
        .map(|v| v.trim_end_matches('%').trim_end().to_owned());
    assert_eq!(typed.as_deref(), Some("1"), "the typed text stays while the field has focus");
    let designcraft_color::Color::Cmyk { m, .. } = fill(h.state(), id) else { panic!("not CMYK") };
    assert!((m - 0.5).abs() < 1e-6, "nothing is applied while typing: {m}");
    h.key_press(egui::Key::Enter);
    h.run_steps(2);
    let designcraft_color::Color::Cmyk { c, m, y, k } = fill(h.state(), id) else { panic!("not CMYK") };
    assert!(c == 0.0 && (m - 0.01).abs() < 1e-6 && (y - 1.0).abs() < 1e-6 && k == 0.0, "{c} {m} {y} {k}");
}

/// A gradient swatch on a cell stroke shows no stops: cells have no gradient strokes, and a stop edit would go to
/// the cells' fill.
#[test]
fn a_gradient_cell_stroke_offers_no_stop_to_edit() {
    let mut app = DesignApp::new(designcraft_engine::Session::new(), crate::Services::default());
    app.run("file.new", json!({})).unwrap();
    app.run("frame.create", json!({"rect": [72, 72, 400, 400], "content": "text", "caret": true})).unwrap();
    let made = app.run("table.insert", json!({"rows": 2, "cols": 2})).unwrap();
    app.run("table.select", json!({"story": made["story"], "table": made["table"], "rows": [0, 0], "cols": [0, 1]})).unwrap();
    let stops = json!([{"location": 0, "color": "#ff0000"}, {"location": 100, "color": "#0000ff"}]);
    let g = app.run("object.gradient", json!({"stops": stops, "target": "fill", "cells": true})).unwrap()["swatch"].clone();
    app.run("table.setCell", json!({"fill": "C=0 M=100 Y=0 K=0", "stroke": {"color": g}})).unwrap();
    app.ui.stroke_front = true;
    let spin_buttons = |h: &egui_kittest::Harness<'_, DesignApp>| h.query_all_by(|n| n.role() == egui::accesskit::Role::SpinButton).count();
    let mut h =
        crate::test_window::builder().with_size(vec2(320.0, 560.0)).build_ui_state(|ui, app: &mut DesignApp| super::color_panel(app, ui), app);
    h.run_steps(3);
    assert_eq!(spin_buttons(&h), 0, "no stop channels for the stroke");
    assert!(h.query_by_label_contains("Cell strokes can't be gradients").is_some());
    h.state_mut().ui.stroke_front = false;
    h.run_steps(3);
    assert!(spin_buttons(&h) > 0, "the fill's channels show");
}
