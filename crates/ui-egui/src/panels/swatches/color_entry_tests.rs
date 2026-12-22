use designcraft_color::Color;
use egui::accesskit::Role;
use egui::{Event, Key, Modifiers, PointerButton};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT as _, Queryable as _};
use serde_json::json;

use super::color_panel;
use super::framework_panel_tests::{Panel, State, app_with_frame, calls, click_at, event, fill, harness, key, pick, rect_of, steps, undo_len};

/// The Color panel over a frame filled with `color`, in its CMYK mode unless `mode` says otherwise.
fn panel(color: Color, mode: &str) -> Harness<'static, State> {
    let mut app = app_with_frame();
    app.run("object.color", json!({"color": color})).unwrap();
    app.run("app.colorEntryMode", json!({"mode": mode})).unwrap();
    harness(app, vec![color_panel as Panel])
}

/// The modifiers held from now on.
fn hold(h: &mut Harness<'_, State>, modifiers: Modifiers) {
    h.input_mut().modifiers = modifiers;
    event(h, Event::ModifiersChanged(modifiers));
}

fn button(h: &mut Harness<'_, State>, pos: egui::Pos2, pressed: bool, modifiers: Modifiers) {
    event(h, Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers });
}

fn click_holding(h: &mut Harness<'_, State>, pos: egui::Pos2, modifiers: Modifiers) {
    hold(h, modifiers);
    event(h, Event::PointerMoved(pos));
    button(h, pos, true, modifiers);
    button(h, pos, false, modifiers);
    hold(h, Modifiers::NONE);
    steps(h, 2);
}

/// A third of the way along the colour bar: a green.
fn on_bar(h: &Harness<'_, State>) -> egui::Pos2 {
    let bar = h.query_all_by_label("Color spectrum").map(|n| n.rect()).min_by(|a, b| a.width().total_cmp(&b.width())).unwrap();
    egui::pos2(bar.left() + bar.width() / 3.0, bar.center().y)
}

fn mode(h: &Harness<'_, State>) -> String {
    h.state().app.ui.color_panel_mode.clone()
}

fn stroke(h: &Harness<'_, State>) -> String {
    let st = h.state().app.session.active().unwrap();
    st.doc.item(st.selection.items[0]).unwrap().stroke.swatch.clone()
}

/// Types `text` over the field named `label` and leaves it with Enter.
fn type_in(h: &mut Harness<'_, State>, label: &str, text: &str) {
    let at = rect_of(h, Role::SpinButton, label).center();
    click_at(h, at);
    key(h, Key::A, Modifiers::COMMAND);
    event(h, Event::Text(text.into()));
    steps(h, 1);
    key(h, Key::Enter, Modifiers::NONE);
}

#[test]
fn a_shift_click_on_the_colour_bar_changes_the_model_and_nothing_else() {
    let mut h = panel(Color::cmyk(0.2, 0.4, 0.6, 0.1), "cmyk");
    let (journal, undo) = (h.state().app.session.journal.len(), undo_len(&h));
    for (held, next) in [(Modifiers::SHIFT, "rgb"), (Modifiers::SHIFT, "lab"), (Modifiers::SHIFT, "cmyk"), (Modifiers::SHIFT | Modifiers::ALT, "rgb")]
    {
        let at = on_bar(&h);
        click_holding(&mut h, at, held);
        assert_eq!(mode(&h), next);
    }
    assert!(calls(&h, journal, "object.color").is_empty());
    assert_eq!(undo_len(&h), undo);
}

#[test]
fn an_alt_click_on_the_colour_bar_colours_the_box_that_is_not_in_front() {
    let mut h = panel(Color::cmyk(0.2, 0.4, 0.6, 0.1), "cmyk");
    let (filled, stroked) = (fill(&h), stroke(&h));
    let at = on_bar(&h);
    click_holding(&mut h, at, Modifiers::ALT);
    assert_ne!(stroke(&h), stroked);
    assert_eq!(fill(&h), filled);
    assert!(!h.state().app.ui.stroke_front, "Fill stays in front");
    h.state_mut().app.run("edit.undo", json!({})).unwrap();
    steps(&mut h, 2);
    assert_eq!(stroke(&h), stroked, "one undo step");
    let at = on_bar(&h);
    click_at(&mut h, at);
    assert!(matches!(fill(&h), Color::Cmyk { .. }) && fill(&h) != filled, "in CMYK mode the bar gives inks: {:?}", fill(&h));
    assert_eq!(stroke(&h), stroked);
}

#[test]
fn a_shift_drag_moves_the_inks_in_proportion_as_one_undo_step() {
    let mut h = panel(Color::cmyk(0.2, 0.4, 0.6, 0.1), "cmyk");
    let undo = undo_len(&h);
    let track = rect_of(&h, Role::Slider, "Cyan CMYK");
    let at = |x: f32| egui::pos2(track.left() + track.width() * x, track.center().y);
    hold(&mut h, Modifiers::SHIFT);
    event(&mut h, Event::PointerMoved(at(0.2)));
    button(&mut h, at(0.2), true, Modifiers::SHIFT);
    for i in 1..=8 {
        event(&mut h, Event::PointerMoved(at(0.2 + 0.2 * i as f32 / 8.0)));
        assert_eq!(undo_len(&h), undo, "nothing applies during the drag");
    }
    button(&mut h, at(0.4), false, Modifiers::SHIFT);
    hold(&mut h, Modifiers::NONE);
    steps(&mut h, 3);
    let Color::Cmyk { c, m, y, k } = fill(&h) else { panic!("not CMYK: {:?}", fill(&h)) };
    assert!(c > 0.25, "cyan follows the pointer: {c}");
    let near = |a: f32, b: f32| (a - b).abs() < 1e-3;
    assert!(near(m, (2.0 * c).min(1.0)) && near(y, (3.0 * c).min(1.0)) && near(k, 0.5 * c), "{c} {m} {y} {k}");
    assert_eq!(undo_len(&h), undo + 1);
}

/// Typed Lab values are the ones stored; one outside its range is held to it and the status line gives the range, and
/// text that is no number changes nothing.
#[test]
fn typed_lab_values_are_stored_and_held_to_their_ranges() {
    let mut h = panel(Color::BLACK, "cmyk");
    pick(&mut h, "Color Mode", "Lab");
    for (label, text) in [("L", "60"), ("a", "40"), ("b", "30")] {
        type_in(&mut h, label, text);
    }
    assert_eq!(fill(&h), Color::lab(60.0, 40.0, 30.0));
    type_in(&mut h, "a", "-200");
    assert_eq!(fill(&h), Color::lab(60.0, -128.0, 30.0));
    let status = h.state().app.ui.status.clone();
    assert!(status.contains("-128") && status.contains("127"), "{status}");
    type_in(&mut h, "b", "abc");
    assert_eq!(fill(&h), Color::lab(60.0, -128.0, 30.0));
}

#[test]
fn the_gamut_alert_takes_the_closest_printable_colour() {
    let _settings = designcraft_engine::colormgmt::lock_settings();
    let green = Color::rgb(0.0, 1.0, 0.0);
    let mut h = panel(green, "rgb");
    let alert = |h: &Harness<'_, State>| {
        h.query_by(|n| n.role() == Role::Button && n.label().is_some_and(|l| l.starts_with("Out of gamut"))).map(|n| n.rect())
    };
    let at = alert(&h).expect("pure green can't be printed").center();
    let nearest = h.state_mut().app.run("color.gamut", json!({"color": green})).unwrap()["nearest"].clone();
    click_at(&mut h, at);
    assert_eq!(json!(fill(&h)), nearest);
    assert_eq!(mode(&h), "cmyk");
    assert!(alert(&h).is_none(), "the printable colour raises no alert");
    h.state_mut().app.run("edit.undo", json!({})).unwrap();
    steps(&mut h, 2);
    assert_eq!(fill(&h), green);
    assert!(alert(&h).is_some());
}

/// Text sends the panel's colours to a selected frame's text, Container back to the frame; with a range of text selected
/// there is nothing to choose.
#[test]
fn the_container_and_text_buttons_choose_what_the_panel_colours() {
    let mut app = app_with_frame();
    let made = app.run("frame.create", json!({"rect": [320, 72, 500, 300], "content": "text", "text": "One"})).unwrap();
    app.run("selection.set", json!({"ids": [made["id"]]})).unwrap();
    app.run("app.colorEntryMode", json!({"mode": "cmyk"})).unwrap();
    let mut h = harness(app, vec![color_panel as Panel]);
    let (container, text) = ("Formatting affects container (J)", "Formatting affects text (J)");
    let frame_fill = |h: &Harness<'_, State>| {
        let st = h.state().app.session.active().unwrap();
        st.doc.item(st.selection.items[0]).unwrap().fill.swatch.clone()
    };
    let before = frame_fill(&h);
    let press = |h: &mut Harness<'_, State>, label: &str| {
        let at = h.get_by_label(label).rect().center();
        click_at(h, at);
    };
    press(&mut h, text);
    type_in(&mut h, "M", "70");
    assert_eq!(frame_fill(&h), before, "the text took the colour");
    let text_fill = crate::panels::color_target(&mut h.state_mut().app).unwrap().0;
    assert_ne!(text_fill, before);
    press(&mut h, container);
    let at = on_bar(&h);
    click_at(&mut h, at);
    assert_ne!(frame_fill(&h), before, "the frame took the colour");

    h.state_mut().app.run("text.select", json!({"story": made["story"], "anchor": 0, "focus": 2})).unwrap();
    steps(&mut h, 2);
    for label in [container, text] {
        assert!(h.get_by_label(label).accesskit_node().is_disabled(), "{label}");
    }
    assert_eq!(crate::panels::color_target(&mut h.state_mut().app).unwrap().0, text_fill, "Container left the text alone");
}
