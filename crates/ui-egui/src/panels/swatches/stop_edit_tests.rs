//! An edit in the Gradient panel belongs to the stop it began on, whatever happens before it ends.

use designcraft_color::swatch::resolve_gradient;
use designcraft_color::{Color, Gradient};
use designcraft_doc::ItemId;
use egui::accesskit::Role;
use egui::{Event, Key, Modifiers, PointerButton, Pos2};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use serde_json::{Value, json};

use super::framework_panel_tests::{Panel, State, app_with_frame, click_at, event, harness, key, press, rect_of, steps};
use super::gradient_panel;
use crate::gradient_stop::{self, RampSel};
use crate::widgets::gradient_edit::NEEDS_TWO_STOPS;

/// What is under way on the first stop of three.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Begun {
    Colour,
    Opacity,
    /// Past the second stop.
    Location,
    /// The midpoint after the stop.
    Midpoint,
    Drag,
    /// The button is held down.
    Delete,
}

/// What happens before it is complete.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Then {
    Nothing,
    ClickAnotherStop,
    Reverse,
    Undo,
    Command,
    SelectAnotherObject,
}

/// Stops told apart by their yellow.
fn stops(yellow: &[(u32, u32)]) -> Value {
    yellow.iter().map(|(at, y)| json!({"location": at, "color": {"c": 0, "m": 0, "y": y, "k": 0}})).collect()
}

fn yellow(color: Color) -> f32 {
    let Color::Cmyk { y, .. } = color else { panic!("not CMYK: {color:?}") };
    y
}

fn fill_of(h: &Harness<'_, State>, id: ItemId) -> Gradient {
    let doc = &h.state().app.session.active().unwrap().doc;
    resolve_gradient(&doc.swatches, &doc.item(id).unwrap().fill.swatch).expect("a gradient").clone()
}

/// The panel on the first of two frames with gradients, which had two stops before it got three.
fn panel() -> (Harness<'static, State>, ItemId, ItemId) {
    let mut app = app_with_frame();
    let selected = |app: &crate::DesignApp| app.session.active().unwrap().selection.items[0];
    let frame = selected(&app);
    app.run("frame.create", json!({"rect": [320, 72, 500, 300], "content": "unassigned"})).unwrap();
    let other = selected(&app);
    app.run("object.gradient", json!({"stops": stops(&[(0, 80), (40, 70), (100, 60)])})).unwrap();
    app.run("selection.set", json!({"ids": [frame.0]})).unwrap();
    app.run("object.gradient", json!({"stops": stops(&[(20, 50), (80, 40)])})).unwrap();
    app.run("object.gradient", json!({"stops": stops(&[(0, 10), (50, 20), (100, 30)])})).unwrap();
    (harness(app, vec![gradient_panel as Panel]), frame, other)
}

fn marker(h: &Harness<'_, State>, label: &str) -> Pos2 {
    h.get_by_label(label).rect().center()
}

fn hold(h: &mut Harness<'_, State>, at: Pos2) {
    event(h, Event::PointerMoved(at));
    press(h, at, PointerButton::Primary, true);
}

fn type_uncommitted(h: &mut Harness<'_, State>, label: &str, text: &str) {
    let at = rect_of(h, Role::SpinButton, label).center();
    click_at(h, at);
    key(h, Key::A, Modifiers::COMMAND);
    event(h, Event::Text(text.into()));
}

/// Begins `edit`; where the pointer holds something then.
fn begin(h: &mut Harness<'_, State>, edit: Begun) -> Option<Pos2> {
    h.state_mut().app.run("app.gradientStop", json!({"index": 0, "midpoint": edit == Begun::Midpoint})).unwrap();
    steps(h, 2);
    match edit {
        Begun::Colour => type_uncommitted(h, "M", "50"),
        Begun::Opacity => type_uncommitted(h, "Opacity", "40"),
        Begun::Location => type_uncommitted(h, "Location", "70"),
        Begun::Midpoint => type_uncommitted(h, "Location", "30"),
        Begun::Drag => {
            let from = marker(h, "Color stop 1 of 3");
            let to = from + egui::vec2(rect_of(h, Role::Group, "Gradient ramp").width() * 0.7, 0.0);
            hold(h, from);
            for i in 1..=5 {
                event(h, Event::PointerMoved(from + (to - from) * (i as f32 / 5.0)));
            }
            return Some(to);
        }
        Begun::Delete => {
            let at = rect_of(h, Role::Button, "Delete Stop").center();
            hold(h, at);
            return Some(at);
        }
    }
    None
}

/// `g` with `edit` made on its first stop.
fn edited(mut g: Gradient, edit: Begun) -> Gradient {
    let stop = &mut g.stops[0];
    match edit {
        Begun::Colour => stop.color = Color::cmyk(0.0, 0.5, yellow(stop.color), 0.0),
        Begun::Opacity => stop.opacity = 0.4,
        Begun::Location => stop.offset = 0.7,
        Begun::Midpoint => stop.midpoint = 0.3,
        Begun::Drag => panic!("where it ends depends on the ramp's width"),
        Begun::Delete => {
            g.stops.remove(0);
        }
    }
    g.sort();
    g
}

fn assert_same(got: &Gradient, want: &Gradient, case: &str) {
    assert_eq!(got.stops.len(), want.stops.len(), "{case}: {got:?}");
    for (got, want) in got.stops.iter().zip(&want.stops) {
        let near = |a: f32, b: f32| (a - b).abs() < 1e-4;
        assert_eq!(got.color, want.color, "{case}");
        let same = near(got.offset, want.offset) && near(got.opacity, want.opacity) && near(got.midpoint, want.midpoint);
        assert!(same, "{case}: {got:?} for {want:?}");
    }
}

/// Every edit by everything that can happen before it ends: it reaches its own stop when the panel itself went on, and is
/// dropped when the gradient or the selection was changed elsewhere. The stop clicked meanwhile is the one selected.
#[test]
fn an_edit_reaches_the_stop_it_began_on_or_is_dropped() {
    let _settings = designcraft_engine::colormgmt::lock_settings();
    let begun = [Begun::Colour, Begun::Opacity, Begun::Location, Begun::Midpoint, Begun::Drag, Begun::Delete];
    let then = [Then::Nothing, Then::ClickAnotherStop, Then::Reverse, Then::Undo, Then::Command, Then::SelectAnotherObject];
    for (edit, then) in begun.into_iter().flat_map(|edit| then.map(|then| (edit, then))) {
        let (mut h, frame, other) = panel();
        let (before, others) = (fill_of(&h, frame), fill_of(&h, other));
        let case = format!("{edit:?}, then {then:?}");
        let held = matches!(edit, Begun::Drag | Begun::Delete);
        if held && matches!(then, Then::ClickAnotherStop | Then::Reverse) {
            // The pointer is taken.
            continue;
        }
        let at = begin(&mut h, edit);
        // Once the panel's own click has ended the edit, or somebody else has changed the gradient under it.
        let mut after = None;
        match then {
            Then::Nothing => {}
            Then::ClickAnotherStop => {
                let second = marker(&h, "Color stop 2 of 3");
                click_at(&mut h, second);
            }
            Then::Reverse => {
                let button = rect_of(&h, Role::Button, "Reverse the gradient").center();
                click_at(&mut h, button);
            }
            Then::Undo => {
                h.state_mut().app.run("edit.undo", json!({})).unwrap();
                after = Some(fill_of(&h, frame));
            }
            Then::Command => {
                let turned = stops(&[(10, 30), (60, 10), (90, 20)]);
                h.state_mut().app.run("object.gradient", json!({"stops": turned})).unwrap();
                after = Some(fill_of(&h, frame));
            }
            Then::SelectAnotherObject => {
                h.state_mut().app.run("selection.set", json!({"ids": [other.0]})).unwrap();
                after = Some(before.clone());
            }
        }
        steps(&mut h, 2);
        match at {
            Some(at) => press(&mut h, at, PointerButton::Primary, false),
            None => key(&mut h, Key::Enter, Modifiers::NONE),
        }
        steps(&mut h, 2);

        let got = fill_of(&h, frame);
        let armed = gradient_stop::armed(&h.state().app).map(|(i, _)| i);
        assert_same(&fill_of(&h, other), &others, &case);
        match (after, then) {
            (Some(after), _) => {
                assert_same(&got, &after, &case);
                assert_eq!(armed, None, "{case}: nothing is armed on a gradient changed elsewhere");
            }
            (None, _) if edit == Begun::Drag => {
                let moved = got.stops.iter().find(|s| s.color == before.stops[0].color).expect("the stop dragged").offset;
                assert!(moved > 0.5, "{case}: {moved}");
                let mut want = before.clone();
                want.stops[0].offset = moved;
                want.sort();
                assert_same(&got, &want, &case);
            }
            (None, Then::Reverse) => {
                let mut want = edited(before, edit);
                want.reverse();
                assert_same(&got, &want, &case);
            }
            (None, _) => {
                let second = before.stops[1].color;
                assert_same(&got, &edited(before, edit), &case);
                if then == Then::ClickAnotherStop {
                    let RampSel::Stop(at) = h.state().app.ui.gradient_stop.marker else { panic!("{case}: a midpoint is selected") };
                    assert_eq!(got.stops[at].color, second, "{case}: the stop clicked is selected");
                    assert_eq!(armed, Some(at), "{case}: and takes the next swatch");
                }
            }
        }
    }
}

/// The press that begins a drag also ends the typing: where the typed location puts the stops in another order, the drag
/// moves the stop pressed or none.
#[test]
fn a_drag_whose_press_moves_the_stops_moves_no_other_stop() {
    let _settings = designcraft_engine::colormgmt::lock_settings();
    let (mut h, frame, _) = panel();
    let before = fill_of(&h, frame);
    begin(&mut h, Begun::Location);
    let from = marker(&h, "Color stop 2 of 3");
    hold(&mut h, from);
    for i in 1..=5 {
        event(&mut h, Event::PointerMoved(from - egui::vec2(10.0 * i as f32, 0.0)));
    }
    press(&mut h, from - egui::vec2(50.0, 0.0), PointerButton::Primary, false);
    steps(&mut h, 2);
    let got = fill_of(&h, frame);
    let mut want = edited(before.clone(), Begun::Location);
    let pressed = before.stops[1].color;
    let at = got.stops.iter().find(|s| s.color == pressed).expect("the stop pressed").offset;
    want.stops.iter_mut().find(|s| s.color == pressed).unwrap().offset = at;
    want.sort();
    assert_same(&got, &want, "typed location, then a drag");
}

/// Delete and Backspace on a focused stop remove it down to two stops; then the panel says why it stays. On a midpoint they
/// say nothing.
#[test]
fn delete_on_one_of_the_last_two_stops_says_why_it_stays() {
    let _settings = designcraft_engine::colormgmt::lock_settings();
    for erase in [Key::Delete, Key::Backspace] {
        let (mut h, frame, _) = panel();
        let mut erased = |label: &str| {
            let at = marker(&h, label);
            click_at(&mut h, at);
            h.state_mut().app.ui.status.clear();
            key(&mut h, erase, Modifiers::NONE);
            (fill_of(&h, frame).stops.len(), h.state().app.ui.status.contains(NEEDS_TWO_STOPS))
        };
        assert_eq!(erased("Color stop 2 of 3"), (2, false), "{erase:?} on one of three");
        assert_eq!(erased("Midpoint 1"), (2, false), "{erase:?} on a midpoint");
        assert_eq!(erased("Color stop 2 of 2"), (2, true), "{erase:?} on one of two");
    }
}

/// In a print document the ramp blends a Lab stop as inks, and a stop added beside it takes the inks it shows there.
#[test]
fn a_stop_added_beside_lab_in_a_print_document_is_ink() {
    let mut app = app_with_frame();
    let lab = json!({"location": 0, "color": {"model": "lab", "l": 45, "a": 40, "b": -60}});
    app.run("object.gradient", json!({"stops": [lab, {"location": 100, "color": {"c": 0, "m": 0, "y": 100, "k": 0}}]})).unwrap();
    let frame = app.session.active().unwrap().selection.items[0];
    let mut h = harness(app, vec![gradient_panel as Panel]);
    let ramp = rect_of(&h, Role::Group, "Gradient ramp");
    click_at(&mut h, egui::pos2(ramp.center().x, ramp.bottom() - 4.0));
    let g = fill_of(&h, frame);
    assert_eq!(g.stops.len(), 3);
    assert!(matches!(g.stops[1].color, Color::Cmyk { .. }), "{:?}", g.stops[1].color);
}
