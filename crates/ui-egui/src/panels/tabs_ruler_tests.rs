//! The tab ruler by pointer and by keyboard, and the X field over what is selected on it.

use super::framework_actions_tests::{
    State, add_stops, calls, click_at, event, harness, pointer, positions, ruler_at, steps, tab_state, text_app, undo, undo_len,
};
use super::*;
use egui::{Event, Key, Modifiers, PointerButton, accesskit::Role, vec2};
use egui_kittest::{
    Harness,
    kittest::{NodeT, Queryable},
};

fn alt_click(h: &mut Harness<'_, State>, pos: Pos2) {
    event(h, Event::PointerMoved(pos));
    for pressed in [true, false] {
        event(h, Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::ALT });
    }
    event(h, Event::ModifiersChanged(Modifiers::NONE));
    steps(h, 2);
}

fn press(h: &mut Harness<'_, State>, key: Key, modifiers: Modifiers) {
    for pressed in [true, false] {
        event(h, Event::Key { key, physical_key: None, pressed, repeat: false, modifiers });
    }
    event(h, Event::ModifiersChanged(Modifiers::NONE));
    steps(h, 2);
}

/// The middle of the triangle of `marker`, on the ruler at the bottom of the panel.
fn marker_at(h: &mut Harness<'_, State>, marker: Marker) -> Pos2 {
    let v = tab_state(h);
    let number = |key: &str| v[key].as_f64().unwrap();
    let rtl = v["direction"] == "rtl";
    let indents = Indents::new(number("leftIndent"), number("firstLineIndent"), number("rightIndent"), number("width"), rtl);
    let parent = h.state().parent;
    let along = indents.position(marker) as f32 * (parent.width() - 2.0 * PAD) / indents.width as f32;
    let x = if rtl { parent.right() - PAD - along } else { parent.left() + PAD + along };
    pos2(x, if marker == Marker::First { parent.bottom() - H + STRIP + 3.0 } else { parent.bottom() - 3.0 })
}

fn focus_x(h: &mut Harness<'_, State>) {
    let at = h.get_by(|n| n.role() == Role::TextInput && n.label().as_deref() == Some("X:")).rect().center();
    click_at(h, at);
}

fn type_x(h: &mut Harness<'_, State>, text: &str) {
    focus_x(h);
    press(h, Key::A, Modifiers::COMMAND);
    event(h, Event::Text(text.to_owned()));
    press(h, Key::Enter, Modifiers::NONE);
}

fn focused(h: &Harness<'_, State>) -> String {
    let named: Vec<String> = h.query_all_by(|n| n.is_focused()).filter_map(|n| n.accesskit_node().label()).collect();
    named.last().cloned().unwrap_or_default()
}

/// An Alt-click gives a stop the next alignment, one undo step each, and adds no stop to the empty strip.
#[test]
fn an_alt_click_on_a_stop_changes_its_alignment() {
    let (mut app, _) = text_app();
    add_stops(&mut app, &[72.0]);
    let mut h = harness(app);
    let align = |h: &mut Harness<'_, State>| tab_state(h)["tabs"][0]["align"].clone();
    let (first, history) = (align(&mut h), undo_len(&h));
    let at = ruler_at(&mut h, 72.0);
    let mut seen = Vec::new();
    for _ in 0..4 {
        alt_click(&mut h, at);
        seen.push(align(&mut h));
        assert_eq!(h.state().app.ui.tabs_panel.picked(), Some(Picked::Stop(0)));
    }
    assert!(seen[..3].iter().all(|a| *a != first) && seen[3] == first, "{first}, then {seen:?}");
    assert_eq!(undo_len(&h), history + 4);
    undo(&mut h);
    assert_eq!(align(&mut h), seen[2]);
    let empty = ruler_at(&mut h, 150.0);
    alt_click(&mut h, empty);
    assert_eq!(positions(&mut h), [72.0]);
}

/// A click selects an indent marker without an edit, and the X field shows and takes its position from the edge the lines
/// start at: the right one in a right-to-left paragraph, whose ruler is mirrored. A position out of range takes the
/// nearest one, and text that is no measure changes nothing.
#[test]
fn a_selected_indent_marker_goes_to_the_position_typed() {
    for rtl in [false, true] {
        let (mut app, _) = text_app();
        let (start, end) = if rtl { ("rightIndent", "leftIndent") } else { ("leftIndent", "rightIndent") };
        app.run("type.para", json!({"attrs": {"direction": if rtl { "rightToLeft" } else { "leftToRight" }, start: 40, end: 20}})).unwrap();
        let mut h = harness(app);
        let history = undo_len(&h);
        let below = if rtl { Marker::Right } else { Marker::Left };
        for (marker, typed, key, expected) in [(Marker::First, "30pt", "firstLineIndent", Some(-10.0)), (below, "5000pt", start, None)] {
            let (at, before) = (marker_at(&mut h, marker), undo_len(&h));
            let journal = h.state().app.session.journal.len();
            click_at(&mut h, at);
            assert_eq!(h.state().app.ui.tabs_panel.picked(), Some(Picked::Marker(marker)), "rtl {rtl}");
            assert!(calls(&h, journal).is_empty(), "selecting is no edit");
            type_x(&mut h, typed);
            let v = tab_state(&mut h);
            let expected = expected.unwrap_or_else(|| v["width"].as_f64().unwrap() - 20.0);
            assert!((v[key].as_f64().unwrap() - expected).abs() < 1e-6, "rtl {rtl}, {marker:?}: {v}");
            assert_eq!(undo_len(&h), before + 1);
        }
        let shown = tab_state(&mut h);
        type_x(&mut h, "abc");
        assert_eq!((tab_state(&mut h), undo_len(&h)), (shown, history + 2), "no measure");
        // A click on the strip counts from the same edge.
        let parent = h.state().parent;
        let along = 72.0 * (parent.width() - 2.0 * PAD) / tab_state(&mut h)["width"].as_f64().unwrap() as f32;
        let x = if rtl { parent.right() - PAD - along } else { parent.left() + PAD + along };
        click_at(&mut h, pos2(x, parent.bottom() - H + STRIP * 0.5));
        assert_eq!(positions(&mut h), [72.0], "rtl {rtl}");
    }
}

/// Up and Down in the X field step the selected stop by a point, ten with Shift, whatever the ruler's unit. A held key is
/// one undo step; presses apart, or with another edit between them, are steps of their own. A step that can't move the
/// stop is no edit. Steps pass other stops and leave them, while a typed position replaces the stop that has it.
#[test]
fn arrow_keys_in_the_x_field_step_by_a_point() {
    let (mut app, _) = text_app();
    app.run("document.preferences", json!({"horizontalUnits": "millimeters"})).unwrap();
    add_stops(&mut app, &[72.0]);
    let mut h = harness(app);
    let at = ruler_at(&mut h, 72.0);
    click_at(&mut h, at);
    focus_x(&mut h);
    let history = undo_len(&h);
    press(&mut h, Key::ArrowUp, Modifiers::NONE);
    assert_eq!(positions(&mut h), [73.0]);
    press(&mut h, Key::ArrowDown, Modifiers::SHIFT);
    assert_eq!(positions(&mut h), [63.0]);
    assert_eq!(undo_len(&h), history + 2);
    let hold = |h: &mut Harness<'_, State>, count: usize| {
        for n in 0..count {
            event(h, Event::Key { key: Key::ArrowUp, physical_key: None, pressed: true, repeat: n > 0, modifiers: Modifiers::NONE });
        }
    };
    steps(&mut h, 4);
    hold(&mut h, 5);
    assert_eq!((positions(&mut h), undo_len(&h)), (vec![68.0], history + 3));
    add_stops(&mut h.state_mut().app, &[200.0]);
    hold(&mut h, 1);
    assert_eq!((positions(&mut h), undo_len(&h)), (vec![69.0, 200.0], history + 5), "another edit came between");
    for _ in 0..3 {
        undo(&mut h);
    }
    assert_eq!(positions(&mut h), [63.0], "the held key is undone at once");
    type_x(&mut h, "0");
    focus_x(&mut h);
    let history = undo_len(&h);
    press(&mut h, Key::ArrowDown, Modifiers::NONE);
    assert_eq!((positions(&mut h), undo_len(&h)), (vec![0.0], history));

    add_stops(&mut h.state_mut().app, &[2.0, 3.0]);
    for (key, modifiers, expected) in [
        (Key::ArrowUp, Modifiers::NONE, [1.0, 2.0, 3.0]),
        (Key::ArrowUp, Modifiers::NONE, [2.0, 3.0, 4.0]),
        (Key::ArrowDown, Modifiers::NONE, [1.0, 2.0, 3.0]),
        (Key::ArrowUp, Modifiers::SHIFT, [2.0, 3.0, 11.0]),
    ] {
        press(&mut h, key, modifiers);
        assert_eq!(positions(&mut h), expected);
    }
    // Every place down to 0 that the step could take is held.
    type_x(&mut h, "1pt");
    add_stops(&mut h.state_mut().app, &[0.0]);
    h.state_mut().app.ui.tabs_panel.pick(Some(Picked::Stop(1)));
    steps(&mut h, 2);
    focus_x(&mut h);
    let history = undo_len(&h);
    for modifiers in [Modifiers::NONE, Modifiers::SHIFT] {
        press(&mut h, Key::ArrowDown, modifiers);
        assert_eq!((positions(&mut h), undo_len(&h)), (vec![0.0, 1.0, 2.0, 3.0], history));
    }
    type_x(&mut h, "3pt");
    assert_eq!(positions(&mut h), [0.0, 2.0, 3.0]);
}

/// Without a pointer: the arrows go from item to item, Enter selects one, and the keys then edit it with the focus staying
/// on it. Tab leaves the ruler.
#[test]
fn the_ruler_is_worked_by_keyboard() {
    let (mut app, _) = text_app();
    add_stops(&mut app, &[72.0, 144.0]);
    app.run("type.para", json!({"attrs": {"leftIndent": 20, "firstLineIndent": 5, "rightIndent": 10}})).unwrap();
    let mut h = harness(app);
    let on_ruler =
        |h: &Harness<'_, State>| ["Tab stop", "First-line indent", "Left indent", "Right indent"].iter().any(|k| focused(h).starts_with(k));
    for _ in 0..40 {
        if on_ruler(&h) {
            break;
        }
        press(&mut h, Key::Tab, Modifiers::NONE);
    }
    let first = focused(&h);
    assert!(first.starts_with("Tab stop"), "{first}");
    press(&mut h, Key::ArrowRight, Modifiers::NONE);
    let second = focused(&h);
    assert!(second.starts_with("Tab stop") && second != first, "{second}");
    assert_eq!(h.state().app.ui.tabs_panel.picked(), None, "the focus alone selects nothing");
    press(&mut h, Key::Enter, Modifiers::NONE);
    assert_eq!(h.state().app.ui.tabs_panel.picked(), Some(Picked::Stop(1)));
    press(&mut h, Key::Enter, Modifiers::ALT);
    assert_eq!(tab_state(&mut h)["tabs"][1]["align"], "center");
    press(&mut h, Key::ArrowRight, Modifiers::SHIFT);
    press(&mut h, Key::ArrowLeft, Modifiers::NONE);
    assert_eq!(positions(&mut h), [72.0, 153.0]);
    assert!(focused(&h).starts_with("Tab stop") && focused(&h) != first, "{}", focused(&h));
    press(&mut h, Key::Delete, Modifiers::NONE);
    assert_eq!(positions(&mut h), [72.0]);
    assert_eq!(focused(&h), first, "the focus stays on the ruler");
    press(&mut h, Key::ArrowRight, Modifiers::NONE);
    assert!(focused(&h).starts_with("First-line indent"), "{}", focused(&h));
    press(&mut h, Key::Enter, Modifiers::NONE);
    press(&mut h, Key::ArrowRight, Modifiers::NONE);
    assert_eq!(tab_state(&mut h)["firstLineIndent"], 6.0);
    press(&mut h, Key::Tab, Modifiers::NONE);
    assert!(!on_ruler(&h), "Tab leaves the ruler: {}", focused(&h));
}

/// A drag that passes over a stop leaves it, and one whose stops change under it is dropped: it named its stop by its
/// place in the list.
#[test]
fn a_drag_leaves_the_stops_it_passes_and_ends_when_they_change() {
    for change in [false, true] {
        let (mut app, _) = text_app();
        add_stops(&mut app, &[72.0, 144.0]);
        let mut h = harness(app);
        let from = ruler_at(&mut h, 72.0);
        pointer(&mut h, from, true);
        for position in [100.0, 144.0, 200.0] {
            let over = ruler_at(&mut h, position);
            event(&mut h, Event::PointerMoved(over));
            steps(&mut h, 1);
        }
        if change {
            h.state_mut().app.run("type.tabs.remove", json!({"index": 0})).unwrap();
            steps(&mut h, 2);
        }
        let to = ruler_at(&mut h, 200.0);
        pointer(&mut h, to, false);
        steps(&mut h, 2);
        let expected: &[f64] = if change { &[144.0] } else { &[144.0, 200.0] };
        assert_eq!(positions(&mut h), expected);
    }
}

/// Over a horizontal frame the magnet puts position 0 of the ruler over the edge of the column the lines start at, at the
/// page's scale.
#[test]
fn the_magnet_lays_the_ruler_over_a_horizontal_column() {
    use crate::test_window;
    for direction in ["leftToRight", "rightToLeft"] {
        let mut app = DesignApp::new(designcraft_engine::Session::new(), crate::Services::default());
        app.run("file.new", json!({"pages": 1, "facingPages": false})).unwrap();
        let frame = app.run("frame.create", json!({"rect": [272, 350, 472, 450], "content": "text", "text": "One"})).unwrap();
        app.run("text.select", json!({"story": frame["story"], "anchor": 0, "focus": 0})).unwrap();
        app.run("type.para", json!({"attrs": {"direction": direction}})).unwrap();
        let mut h = test_window::open(app, vec2(1400.0, 900.0));
        h.state_mut().app.run("app.tabsPanel", json!({})).unwrap();
        h.run_steps(6);
        let magnet = h.get_by_label("Position panel above text frame").rect().center();
        test_window::click_at(&mut h, magnet);
        h.run_steps(6);
        let app = &mut h.state_mut().app;
        let v = app.session.execute("type.tabs.get", &json!({})).unwrap();
        let at = [0, 1, 2, 3].map(|i| v["column"][i].as_f64().unwrap());
        let Some(OnScreen::Straight(column)) = column_on_screen(app, v["frame"].as_u64().unwrap(), at, false) else {
            panic!("the column runs across the screen: {v}");
        };
        let marker = |name: &str| h.get_by(|n| n.role() == Role::Button && n.label().is_some_and(|l| l.starts_with(name))).rect().center().x;
        let (left, right) = (marker("Left indent"), marker("Right indent"));
        assert!((left - column.min.x).abs() < 0.6 && (right - column.max.x).abs() < 0.6, "{direction}: {left} to {right} over {column:?}");
    }
}

/// Beside a vertical frame the magnet puts the panel right of the column, its ruler running down from the column's top at
/// the page's scale, and a click on it adds a stop that far down.
#[test]
fn the_magnet_lays_the_ruler_along_a_vertical_column() {
    use crate::test_window;
    let mut app = DesignApp::new(designcraft_engine::Session::new(), crate::Services::default());
    app.run("file.new", json!({"pages": 1, "facingPages": false})).unwrap();
    let frame = json!({"rect": [72, 150, 172, 330], "content": "text", "text": "One\tTwo", "vertical": true});
    let frame = app.run("frame.create", frame).unwrap();
    app.run("text.select", json!({"story": frame["story"], "anchor": 0, "focus": 0})).unwrap();
    let mut h = test_window::open(app, vec2(1400.0, 900.0));
    h.state_mut().app.run("app.tabsPanel", json!({})).unwrap();
    h.run_steps(6);
    let magnet = h.get_by_label("Position panel above text frame").rect().center();
    test_window::click_at(&mut h, magnet);
    h.run_steps(6);
    let app = &mut h.state_mut().app;
    let v = app.session.execute("type.tabs.get", &json!({})).unwrap();
    let at = [0, 1, 2, 3].map(|i| v["column"][i].as_f64().unwrap());
    let Some(OnScreen::Straight(column)) = column_on_screen(app, v["frame"].as_u64().unwrap(), at, true) else {
        panic!("the column runs down the screen: {v}");
    };
    let ruler = h
        .query_all_by(|n| n.role() == Role::Group && n.label().as_deref() == Some("Tabs"))
        .map(|n| n.rect())
        .min_by(|a, b| a.area().total_cmp(&b.area()))
        .expect("the ruler");
    assert!(ruler.height() > ruler.width() && ruler.min.x > column.max.x, "{ruler:?} beside {column:?}");
    assert!((ruler.min.y + PAD - column.min.y).abs() < 2.0, "{ruler:?} beside {column:?}");
    let down = 36.0 * column.height() / v["width"].as_f64().unwrap() as f32;
    test_window::click_at(&mut h, pos2(ruler.max.x - STRIP * 0.5, column.min.y + down));
    let tabs = h.state_mut().app.session.execute("type.tabs.get", &json!({})).unwrap()["tabs"].clone();
    assert_eq!(tabs.as_array().map(Vec::len), Some(1), "{tabs}");
    assert!((tabs[0]["position"].as_f64().unwrap() - 36.0).abs() <= 2.5, "{tabs}");
}

/// The magnet is off over a frame turned in the view, and says why.
#[test]
fn the_magnet_is_off_over_a_turned_frame() {
    for angle in [0.0, 30.0, 90.0] {
        let (mut app, story) = text_app();
        let doc = app.session.doc().unwrap().doc.clone();
        let frame = doc.story(designcraft_doc::StoryId(story.as_u64().unwrap())).unwrap().frames[0];
        app.run("transform.rotate", json!({"ids": [frame.0], "angle": angle})).unwrap();
        app.run("text.select", json!({"story": story, "anchor": 0, "focus": 0})).unwrap();
        let h = harness(app);
        let magnet = h.get_by_label("Position panel above text frame");
        let magnet = magnet.accesskit_node();
        let says_why = magnet.description().is_some_and(|d| d.contains("the frame is rotated"));
        assert_eq!((magnet.is_disabled(), says_why), (angle != 0.0, angle != 0.0), "{angle}°");
    }
}
