use egui::vec2;
use egui_kittest::kittest::Queryable;
use serde_json::json;

use super::show;
use crate::DesignApp;

/// The spectrum's bar: the ramp and its bar part both carry the label, the bar being the narrower of the two.
fn spectrum_bar<S>(h: &egui_kittest::Harness<'_, S>) -> egui::Rect {
    h.query_all_by_label("Color spectrum").map(|n| n.rect()).min_by(|a, b| a.width().total_cmp(&b.width())).unwrap()
}

#[test]
fn color_panel_with_no_selection_edits_future_shapes_without_recoloring_existing_ones() {
    let mut app = DesignApp::new(designcraft_engine::Session::new(), crate::Services::default());
    app.run("file.new", json!({})).unwrap();
    let old =
        designcraft_doc::ItemId(app.run("frame.create", json!({"rect":[72,72,200,200],"content":"unassigned"})).unwrap()["id"].as_u64().unwrap());
    let original = app.session.active().unwrap().doc.item(old).unwrap().stroke.clone();
    app.run("selection.set", json!({"ids":[]})).unwrap();
    app.ui.stroke_front = true;
    app.run("window.panel", json!({"panel":"color"})).unwrap();
    let mut h = crate::test_window::open(app, vec2(1440.0, 900.0));
    assert!(h.query_by_label("Select an object or text to color its fill or stroke.").is_none());
    let ramp = spectrum_bar(&h);
    crate::test_window::click_at(&mut h, egui::pos2(ramp.left() + ramp.width() / 3.0, ramp.center().y));
    let defaults = h.state().app.session.active().unwrap().doc.settings.new_object.clone();
    assert_ne!(defaults.stroke, original.swatch);
    assert_eq!(h.state().app.session.active().unwrap().doc.item(old).unwrap().stroke, original);
    h.state_mut().app.run("selection.set", json!({"ids":[old.0]})).unwrap();
    assert_eq!(crate::panels::color_target(&mut h.state_mut().app).unwrap().2, original.swatch);
    h.state_mut().app.run("selection.set", json!({"ids":[]})).unwrap();
    let new = designcraft_doc::ItemId(
        h.state_mut().app.run("frame.create", json!({"rect":[240,72,368,200],"content":"unassigned"})).unwrap()["id"].as_u64().unwrap(),
    );
    assert_eq!(h.state().app.session.active().unwrap().doc.item(new).unwrap().stroke.swatch, defaults.stroke);
    // Two undo steps: the new frame, then the spectrum click's default stroke.
    h.state_mut().app.run("edit.undo", json!({})).unwrap();
    h.state_mut().app.run("edit.undo", json!({})).unwrap();
    assert_eq!(h.state().app.session.active().unwrap().doc.settings.new_object.stroke, original.swatch);
    assert_eq!(h.state().app.session.active().unwrap().doc.item(old).unwrap().stroke, original);
    // With the Fill box in front, the ramp sets the default fill instead.
    let original_fill = h.state().app.session.active().unwrap().doc.item(old).unwrap().fill.clone();
    h.state_mut().app.ui.stroke_front = false;
    h.run_steps(2);
    let ramp = spectrum_bar(&h);
    crate::test_window::click_at(&mut h, egui::pos2(ramp.left() + ramp.width() * 2.0 / 3.0, ramp.center().y));
    let defaults = h.state().app.session.active().unwrap().doc.settings.new_object.clone();
    assert_ne!(defaults.fill, original_fill.swatch);
    assert_eq!(defaults.stroke, original.swatch, "the stroke default is left alone");
    assert_eq!(h.state().app.session.active().unwrap().doc.item(old).unwrap().fill, original_fill);
}

/// The Swatches panel shows the same defaults: its Tint field reads the default fill's tint,
/// and a click on a swatch row sets the default fill, not an existing frame's.
#[test]
fn swatches_panel_with_no_selection_shows_and_edits_future_shape_colors() {
    use egui::accesskit::Role;
    let mut app = DesignApp::new(designcraft_engine::Session::new(), crate::Services::default());
    app.run("file.new", json!({})).unwrap();
    let old =
        designcraft_doc::ItemId(app.run("frame.create", json!({"rect":[72,72,200,200],"content":"unassigned"})).unwrap()["id"].as_u64().unwrap());
    let original = app.session.active().unwrap().doc.item(old).unwrap().fill.clone();
    app.run("selection.set", json!({"ids":[]})).unwrap();
    app.run("object.fill", json!({"swatch": "[Black]", "tint": 0.4})).unwrap();
    app.ui.stroke_front = false;
    let mut h = crate::test_window::builder().with_size(vec2(320.0, 480.0)).build_ui_state(
        |ui, app: &mut DesignApp| {
            // The panel's fonts are installed on the first frame and used from the next.
            let id = egui::Id::unique("test_fonts");
            if ui.data(|d| d.get_temp::<bool>(id)).is_none() {
                crate::theme::install_fonts(ui.ctx(), "");
                ui.data_mut(|d| d.insert_temp(id, true));
                return;
            }
            show(app, ui);
        },
        app,
    );
    h.run_steps(3);
    let fields = h.query_all_by(|n| matches!(n.role(), Role::SpinButton | Role::TextInput)).filter_map(|n| n.value()).collect::<Vec<_>>();
    assert!(fields.iter().any(|v| v.starts_with("40")), "the Tint field shows the default fill's 40 %: {fields:?}");
    let row = h.get_by_label("[Paper]").rect().center();
    h.hover_at(row);
    h.drag_at(row);
    h.drop_at(row);
    h.run_steps(3);
    let defaults = h.state().session.active().unwrap().doc.settings.new_object.clone();
    assert_eq!((defaults.fill.as_str(), defaults.fill_tint), ("[Paper]", 1.0));
    assert_eq!(h.state().session.active().unwrap().doc.item(old).unwrap().fill, original);
}
