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
fn a_fractional_lab_value_reads_back_as_typed() {
    let mut h = panel(Color::lab(50.0, 0.0, 0.0), "lab");
    type_in(&mut h, "L", "60.5");
    assert_eq!(fill(&h), Color::lab(60.5, 0.0, 0.0));
    assert_eq!(h.get_by_role_and_label(Role::SpinButton, "L").accesskit_node().numeric_value(), Some(60.5));
    type_in(&mut h, "L", "61");
    assert_eq!(fill(&h), Color::lab(61.0, 0.0, 0.0));
}

/// A stop edited in a document whose RGB isn't sRGB holds the document's numbers as typed, and no other stop moves.
#[test]
fn a_gradient_stop_keeps_the_rgb_values_typed_in_a_wide_gamut_document() {
    let _settings = designcraft_engine::colormgmt::lock_settings();
    let mut app = app_with_frame();
    app.run("color.assignProfiles", json!({"rgb": designcraft_color::cms::ADOBE_RGB})).unwrap();
    let last = Color::rgb(0.2, 0.6, 0.3);
    let stops = json!([{"location": 0, "color": Color::rgb(0.8, 0.4, 0.2)}, {"location": 100, "color": last}]);
    app.run("object.gradient", json!({"stops": stops})).unwrap();
    app.run("app.colorEntryMode", json!({"mode": "rgb"})).unwrap();
    let mut h = harness(app, vec![color_panel as Panel]);
    type_in(&mut h, "R", "58");
    let st = h.state().app.session.active().unwrap();
    let name = &st.doc.item(st.selection.items[0]).unwrap().fill.swatch;
    let g = designcraft_color::swatch::resolve_gradient(&st.doc.swatches, name).unwrap();
    let near = |got: Color, want: [f32; 3]| matches!(got, Color::Rgb { r, g, b } if [r, g, b].iter().zip(want).all(|(a, b)| (a - b).abs() < 1e-3));
    assert!(near(g.stops[0].color, [58.0 / 255.0, 0.4, 0.2]), "the stop typed: {:?}", g.stops[0].color);
    assert!(near(g.stops[1].color, [0.2, 0.6, 0.3]), "the other stop: {:?}", g.stops[1].color);
}

/// A drag ends without applying when the selection becomes another object, even one that shows the same number on the
/// slider dragged, and when the colour under it changes.
#[test]
fn a_drag_applies_nothing_to_a_colour_it_did_not_begin_on() {
    let mut h = panel(Color::cmyk(0.2, 0.4, 0.6, 0.0), "cmyk");
    let app = &mut h.state_mut().app;
    let a = app.session.active().unwrap().selection.items[0].0;
    let b = app.run("frame.create", json!({"rect": [320, 72, 500, 300], "content": "unassigned"})).unwrap()["id"].clone();
    app.run("selection.set", json!({"ids": [b]})).unwrap();
    app.run("object.color", json!({"color": Color::cmyk(0.9, 0.1, 0.0, 0.0)})).unwrap();
    for (command, params) in [("selection.set", json!({"ids": [b]})), ("object.color", json!({"color": Color::cmyk(0.5, 0.5, 0.0, 0.0), "ids": [a]}))]
    {
        h.state_mut().app.run("selection.set", json!({"ids": [a]})).unwrap();
        steps(&mut h, 2);
        let track = rect_of(&h, Role::Slider, "Black CMYK");
        let at = |x: f32| egui::pos2(track.left() + track.width() * x, track.center().y);
        event(&mut h, Event::PointerMoved(at(0.02)));
        button(&mut h, at(0.02), true, Modifiers::NONE);
        event(&mut h, Event::PointerMoved(at(0.3)));
        h.state_mut().app.run(command, params).unwrap();
        let (now, undo) = (fill(&h), undo_len(&h));
        event(&mut h, Event::PointerMoved(at(0.4)));
        button(&mut h, at(0.4), false, Modifiers::NONE);
        steps(&mut h, 3);
        assert_eq!((fill(&h), undo_len(&h)), (now, undo), "after {command}");
    }
    // The colour bar's drag too.
    h.state_mut().app.run("selection.set", json!({"ids": [a]})).unwrap();
    steps(&mut h, 2);
    let at = on_bar(&h);
    event(&mut h, Event::PointerMoved(at));
    button(&mut h, at, true, Modifiers::NONE);
    event(&mut h, Event::PointerMoved(at + egui::vec2(20.0, 0.0)));
    h.state_mut().app.run("selection.set", json!({"ids": [b]})).unwrap();
    let (now, undo) = (fill(&h), undo_len(&h));
    event(&mut h, Event::PointerMoved(at + egui::vec2(30.0, 0.0)));
    button(&mut h, at + egui::vec2(30.0, 0.0), false, Modifiers::NONE);
    steps(&mut h, 3);
    assert_eq!((fill(&h), undo_len(&h)), (now, undo), "the colour bar");
}

/// The tint slider's drag ends the same way when the selection changes to an object with the same swatch and tint.
#[test]
fn a_tint_drag_does_not_finish_on_another_object() {
    let mut app = app_with_frame();
    let a = app.session.active().unwrap().selection.items[0].0;
    let b = app.run("frame.create", json!({"rect": [320, 72, 500, 300], "content": "unassigned"})).unwrap()["id"].as_u64().unwrap();
    app.run("object.fill", json!({"ids": [a, b], "swatch": "Port Fill"})).unwrap();
    app.run("selection.set", json!({"ids": [a]})).unwrap();
    let mut h = harness(app, vec![color_panel as Panel]);
    let tints = |h: &Harness<'_, State>| {
        let d = &h.state().app.session.active().unwrap().doc;
        [a, b].map(|id| d.item(designcraft_doc::ItemId(id)).unwrap().fill.tint)
    };
    for (goes, want) in [(true, [1.0, 1.0]), (false, [0.5, 1.0])] {
        let track = rect_of(&h, Role::Slider, "Tint");
        let at = |x: f32| egui::pos2(track.left() + track.width() * x, track.center().y);
        event(&mut h, Event::PointerMoved(at(0.98)));
        button(&mut h, at(0.98), true, Modifiers::NONE);
        event(&mut h, Event::PointerMoved(at(0.7)));
        if goes {
            h.state_mut().app.run("selection.set", json!({"ids": [b]})).unwrap();
        }
        event(&mut h, Event::PointerMoved(at(0.5)));
        button(&mut h, at(0.5), false, Modifiers::NONE);
        steps(&mut h, 3);
        let got = tints(&h);
        assert!(got.iter().zip(want).all(|(a, b): (&f32, f32)| (a - b).abs() < 0.1), "{got:?}");
        h.state_mut().app.run("selection.set", json!({"ids": [a]})).unwrap();
        steps(&mut h, 2);
    }
}

/// Escape gives up a slider drag, and an HSB colour taken to grey keeps its hue for the way back.
#[test]
fn escape_ends_a_drag_and_a_grey_keeps_its_hue() {
    let mut h = panel(Color::from_hsb(200.0, 0.8, 0.7), "hsb");
    let (before, undo) = (fill(&h), undo_len(&h));
    let track = rect_of(&h, Role::Slider, "Saturation HSB");
    let at = |x: f32| egui::pos2(track.left() + track.width() * x, track.center().y);
    event(&mut h, Event::PointerMoved(at(0.8)));
    button(&mut h, at(0.8), true, Modifiers::NONE);
    event(&mut h, Event::PointerMoved(at(0.3)));
    key(&mut h, Key::Escape, Modifiers::NONE);
    button(&mut h, at(0.3), false, Modifiers::NONE);
    steps(&mut h, 3);
    assert_eq!((fill(&h), undo_len(&h)), (before, undo));
    type_in(&mut h, "S", "0");
    let [r, g, b] = fill(&h).to_rgb();
    assert!(r == g && g == b, "a grey: {r} {g} {b}");
    type_in(&mut h, "S", "50");
    assert!((fill(&h).to_hsb()[0] - 200.0).abs() < 1.0, "{:?}", fill(&h).to_hsb());
}

/// With table cells selected the panel colours their fill.
#[test]
fn a_typed_value_colours_the_selected_cells() {
    let mut app = app_with_frame();
    app.run("frame.create", json!({"rect": [72, 320, 400, 600], "content": "text", "caret": true})).unwrap();
    let made = app.run("table.insert", json!({"rows": 2, "cols": 2})).unwrap();
    app.run("table.select", json!({"story": made["story"], "table": made["table"], "rows": [0, 0], "cols": [0, 1]})).unwrap();
    app.run("object.color", json!({"color": Color::cmyk(0.2, 0.0, 0.0, 0.0), "cells": true})).unwrap();
    app.run("app.colorEntryMode", json!({"mode": "cmyk"})).unwrap();
    let mut h = harness(app, vec![color_panel as Panel]);
    type_in(&mut h, "M", "70");
    let app = &mut h.state_mut().app;
    let name = crate::panels::color_target(app).unwrap().0;
    let got = app.session.active().unwrap().doc.resolve_color(&name, 1.0);
    assert!(matches!(got, Some(Color::Cmyk { c, m, .. }) if (c - 0.2).abs() < 1e-3 && (m - 0.7).abs() < 1e-3), "{got:?}");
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
    // What assistive technology is told: the alert when it appears, the new colour once the alert is used.
    let said = |h: &mut Harness<'_, State>| h.state_mut().app.ui.status_announce.take().unwrap_or_default();
    assert!(said(&mut h).contains("printable gamut"));
    let nearest = h.state_mut().app.run("color.gamut", json!({"color": green})).unwrap()["nearest"].clone();
    click_at(&mut h, at);
    assert_eq!(json!(fill(&h)), nearest);
    assert!(said(&mut h).starts_with("Fill colour changed to C="));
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
