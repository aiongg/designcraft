use designcraft_color::Color;
use egui::accesskit::Role;
use egui::{Event, Key, Modifiers};
use egui_kittest::kittest::Queryable;
use serde_json::json;

use super::framework_panel_tests::{Panel, app_with_frame, click_at, event, gradient, harness, key, pick, rect_of, undo_len};
use super::gradient_panel;
use crate::gradient_stop::RampSel;

/// Stop Color colours the stop selected on the ramp: with a swatch of its list, which the stop then names, or with a
/// typed value, which gives it a colour of its own in place of the swatch. Picking a mode alone changes nothing.
#[test]
fn the_stop_color_list_colours_the_selected_stop() {
    const CYAN: &str = "C=100 M=0 Y=0 K=0";
    let mut app = app_with_frame();
    let stops = json!([{"location": 0, "swatch": "Port Fill"}, {"location": 100, "color": {"c": 0, "m": 0, "y": 0, "k": 100}}]);
    app.run("object.gradient", json!({"stops": stops})).unwrap();
    let mut h = harness(app, vec![gradient_panel as Panel]);
    let at = h.get_by_label("Color stop 2 of 2").rect().center();
    click_at(&mut h, at);
    assert_eq!(h.state().app.ui.gradient_stop.marker, RampSel::Stop(1));
    let (before, undo) = (gradient(&h).unwrap(), undo_len(&h));

    pick(&mut h, "Stop Color", "Swatches");
    assert_eq!((gradient(&h).as_ref(), undo_len(&h)), (Some(&before), undo), "a mode alone");
    pick(&mut h, "Stop Color Swatch", CYAN);
    let g = gradient(&h).unwrap();
    assert_eq!(g.stops[0], before.stops[0], "the other stop stays");
    assert_eq!((g.stops[1].swatch.as_deref(), g.stops[1].color), (Some(CYAN), Color::cmyk(1.0, 0.0, 0.0, 0.0)));
    assert_eq!(undo_len(&h), undo + 1);

    pick(&mut h, "Stop Color", "CMYK");
    assert_eq!(gradient(&h).as_ref(), Some(&g), "a mode alone");
    let magenta = rect_of(&h, Role::SpinButton, "M").center();
    click_at(&mut h, magenta);
    key(&mut h, Key::A, Modifiers::COMMAND);
    event(&mut h, Event::Text("50".into()));
    key(&mut h, Key::Enter, Modifiers::NONE);
    let g = gradient(&h).unwrap();
    assert_eq!((g.stops[1].swatch.as_deref(), g.stops[1].color), (None, Color::cmyk(1.0, 0.5, 0.0, 0.0)));
    assert_eq!(g.stops[0], before.stops[0]);
}
