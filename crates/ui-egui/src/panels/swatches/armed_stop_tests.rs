use designcraft_color::swatch::resolve_gradient;
use designcraft_doc::ItemId;
use egui::accesskit::Role;
use egui::{Event, Modifiers, PointerButton};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use serde_json::json;

use super::framework_panel_tests::{Panel, State, app_with_frame, event, harness, steps, undo_len};
use super::{names_swatch, show};

/// The Swatches panel over a selected frame with a gradient of two plain stops.
fn panel() -> Harness<'static, State> {
    let mut app = app_with_frame();
    app.run("object.gradient", json!({"stops": [{"location": 0, "color": "#ffffff"}, {"location": 100, "color": "#c03060"}]})).unwrap();
    harness(app, vec![show as Panel])
}

/// Clicks the chip of `name` with `modifiers` held, then waits until the next click can't be the second of a double click.
fn click_swatch(h: &mut Harness<'_, State>, name: &str, modifiers: Modifiers) {
    let row = h.get_by(|node| node.role() == Role::TreeItem && node.label().is_some_and(|label| names_swatch(&label, name))).rect();
    let pos = egui::pos2(row.left() + 10.0, row.center().y);
    event(h, Event::ModifiersChanged(modifiers));
    event(h, Event::PointerMoved(pos));
    for pressed in [true, false] {
        event(h, Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers });
    }
    event(h, Event::ModifiersChanged(Modifiers::NONE));
    steps(h, 40);
}

fn selected(h: &Harness<'_, State>) -> ItemId {
    h.state().app.session.active().unwrap().selection.items[0]
}

fn fill_swatch(h: &Harness<'_, State>, id: ItemId) -> String {
    h.state().app.session.active().unwrap().doc.item(id).unwrap().fill.swatch.clone()
}

/// The swatches of the stops of `id`'s fill, which must be a gradient.
fn stop_swatches(h: &Harness<'_, State>, id: ItemId) -> Vec<Option<String>> {
    let doc = &h.state().app.session.active().unwrap().doc;
    let gradient = resolve_gradient(&doc.swatches, &doc.item(id).unwrap().fill.swatch).expect("the fill is a gradient");
    gradient.stops.iter().map(|stop| stop.swatch.clone()).collect()
}

/// While a stop is armed a click on a swatch colours it, in one undo step, and the fill stays a gradient. Once another
/// object is selected a click fills that object, and the gradient keeps its stops.
#[test]
fn an_armed_stop_takes_the_clicked_swatch_until_the_selection_changes() {
    let mut h = panel();
    h.state_mut().app.run("app.gradientStop", json!({"index": 1})).unwrap();
    steps(&mut h, 2);
    let (object, undo) = (selected(&h), undo_len(&h));
    click_swatch(&mut h, "Port Fill", Modifiers::NONE);
    assert_eq!(stop_swatches(&h, object), [None, Some("Port Fill".to_owned())]);
    assert_eq!(undo_len(&h), undo + 1);

    h.state_mut().app.run("frame.create", json!({"rect": [320, 72, 500, 300], "content": "unassigned"})).unwrap();
    steps(&mut h, 2);
    let other = selected(&h);
    assert_ne!(other, object);
    click_swatch(&mut h, "[Black]", Modifiers::NONE);
    assert_eq!(fill_swatch(&h, other), "[Black]");
    assert_eq!(stop_swatches(&h, object), [None, Some("Port Fill".to_owned())]);
}

/// An Alt-click colours the selected stop though none is armed. On an object with a solid fill it changes nothing and the
/// status bar says why.
#[test]
fn an_alt_click_colours_the_selected_stop_and_never_the_fill() {
    let mut h = panel();
    h.state_mut().app.run("app.gradientStop", json!({"index": 1, "done": true})).unwrap();
    steps(&mut h, 2);
    let object = selected(&h);
    click_swatch(&mut h, "Port Fill", Modifiers::ALT);
    assert_eq!(stop_swatches(&h, object), [None, Some("Port Fill".to_owned())]);

    h.state_mut().app.run("object.fill", json!({"swatch": "[Black]"})).unwrap();
    steps(&mut h, 2);
    let undo = undo_len(&h);
    click_swatch(&mut h, "Port Fill", Modifiers::ALT);
    assert_eq!(fill_swatch(&h, object), "[Black]");
    assert_eq!(undo_len(&h), undo, "nothing changed");
    assert_eq!(h.state().app.ui.status, "Select an object with a gradient first");
}

/// The same place on a gradient changed elsewhere is another stop: a click after an undo fills the object.
#[test]
fn undoing_the_armed_stop_disarms_it() {
    let mut h = panel();
    let object = selected(&h);
    let before = stop_swatches(&h, object);
    let stops = json!([{"location": 0, "color": "#ffffff"}, {"location": 50, "color": "#808080"}, {"location": 100, "color": "#c03060"}]);
    h.state_mut().app.run("object.gradient", json!({"stops": stops})).unwrap();
    h.state_mut().app.run("app.gradientStop", json!({"index": 1})).unwrap();
    steps(&mut h, 2);
    h.state_mut().app.run("edit.undo", json!({})).unwrap();
    steps(&mut h, 2);
    assert_eq!(stop_swatches(&h, object), before);
    click_swatch(&mut h, "Port Fill", Modifiers::NONE);
    assert_eq!(fill_swatch(&h, object), "Port Fill", "the click fills the object");
}
