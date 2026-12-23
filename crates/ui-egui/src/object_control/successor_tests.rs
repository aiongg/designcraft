//! Successors, on the framework Control bar, of the three native object Control panel tests the wave 4 cleanup removed: the second row's
//! height spinner edits the selection, the numeric controls stay inactive with nothing selected, and in a narrow window the
//! alignment controls are reached by scrolling the bar. They run the shipping window (the Advanced workspace), with the craft UI runtime.

use egui::accesskit::Role;
use egui::vec2;
use egui_kittest::kittest::{NodeT as _, Queryable as _};
use serde_json::json;

use crate::test_window::{self, wheel};

fn window(selected: bool, size: egui::Vec2) -> egui_kittest::Harness<'static, test_window::Window> {
    let mut app = crate::DesignApp::new(designcraft_engine::Session::new(), crate::Services::default());
    app.ui.language = "en".into();
    app.run("file.new", json!({})).unwrap();
    app.run("window.workspace", json!({"name": "Advanced"})).unwrap();
    assert!(app.ui.control_bar);
    if selected {
        app.run("frame.create", json!({"rect": [20, 30, 80, 90]})).unwrap();
        app.run("edit.selectAll", json!({})).unwrap();
    }
    test_window::open_stepped(app, size, 1.0, 0.05)
}

/// The Control bar: the shipping window's top panel.
fn bar(h: &egui_kittest::Harness<'static, test_window::Window>) -> egui::Rect {
    test_window::panel_rect(h, "control_bar")
}

/// The Control bar's number field named `name` (the object Control bar names its fields X, Y, W and H, after their
/// captions): the spin button or text field of that name inside the bar. Fields named like "Height" are other panels'.
fn field<'a>(h: &'a egui_kittest::Harness<'static, test_window::Window>, name: &'a str) -> egui_kittest::Node<'a> {
    let bar = bar(h);
    h.query_all_by_label(name)
        .filter(|n| matches!(n.accesskit_node().role(), Role::SpinButton | Role::TextInput) && bar.contains(n.rect().center()))
        .min_by(|a, b| a.rect().min.y.total_cmp(&b.rect().min.y))
        .unwrap_or_else(|| panic!("no field named {name:?} in the Control bar"))
}

/// Successor of `bottom_row_spinner_edits_height_inside_the_control_panel`: the Height field of the Control bar's second row is inside
/// the bar and one step up on it changes the selection's height by 1 through `transform.set`.
#[test]
fn control_bar_height_field_steps_the_selection_height() {
    let mut h = window(true, vec2(1440.0, 900.0));
    let before = crate::panels::sel_info(&h.state().app).unwrap().page_rect.height();
    let height = field(&h, "H");
    let rect = height.rect();
    let bar = bar(&h);
    assert!(bar.contains_rect(rect), "the field is inside the Control bar: {rect:?} in {bar:?}");
    test_window::click_at(&mut h, rect.center());
    h.key_press(egui::Key::ArrowUp);
    h.run_steps(4);
    let after = crate::panels::sel_info(&h.state().app).unwrap().page_rect.height();
    assert!((after - before - 1.0).abs() < 1e-6, "the height spinner reaches transform.set: {before} -> {after}");
}

/// Successor of `empty_selection_keeps_numeric_controls_inactive`: with nothing selected the Control bar's number fields are disabled,
/// and a click on one does not attempt a transform.
#[test]
fn control_bar_numeric_fields_are_inactive_without_a_selection() {
    let mut h = window(false, vec2(1440.0, 900.0));
    let status = h.state().app.ui.status.clone();
    let height = field(&h, "H");
    assert!(height.accesskit_node().is_disabled(), "the Height field is disabled");
    let at = height.rect().center();
    test_window::click_at(&mut h, at);
    h.key_press(egui::Key::ArrowUp);
    h.run_steps(3);
    assert_eq!(h.state().app.ui.status, status, "disabled spinners do not attempt transforms");
    assert!(crate::panels::sel_info(&h.state().app).is_none());
}

/// Successor of `narrow_windows_can_scroll_to_the_alignment_controls`: at the minimum width the Control bar overflows, and scrolling it
/// sideways brings its last group (the alignment buttons) into the window.
#[test]
fn a_narrow_window_scrolls_the_control_bar_to_the_alignment_controls() {
    let mut h = window(true, vec2(900.0, 700.0));
    let window = h.ctx.content_rect();
    let align = |h: &egui_kittest::Harness<'static, test_window::Window>| {
        let bar = bar(h);
        h.query_all_by_label_contains("Align")
            .filter(|n| n.accesskit_node().role() == Role::Button && bar.y_range().contains(n.rect().center().y))
            .map(|n| n.rect())
            .max_by(|a, b| a.right().total_cmp(&b.right()))
    };
    let align_group = |h: &egui_kittest::Harness<'static, test_window::Window>| {
        h.ctx.read_response(egui::Id::unique(("object_control", "align"))).expect("the align group").rect
    };
    // The layout, not the accessibility tree: AccessKit clips off-screen bounds to the bar.
    let before = align_group(&h);
    assert!(before.right() > window.right(), "the bar overflows at the minimum width: {before:?}");
    // The wheel over the bar, between its two rows (the window's menu and tab bars are above the Control bar).
    let over = egui::pos2(700.0, bar(&h).center().y);
    wheel(&mut h, over, vec2(-500.0, 0.0));
    h.run_steps(6);
    let after_group = align_group(&h);
    let after = align(&h).expect("the alignment buttons are in the Control bar");
    assert!(
        after.width() > 0.0 && after_group.left() < before.left() && after.right() <= window.right() + 1.0 && bar(&h).contains_rect(after),
        "scrolling reaches the last group: {before:?} -> {after_group:?} (button {after:?})"
    );
}

const VJUST_LABELS: [(designcraft_doc::VerticalJustification, &str); 4] = [
    (designcraft_doc::VerticalJustification::Top, "Align Top"),
    (designcraft_doc::VerticalJustification::Center, "Align Center"),
    (designcraft_doc::VerticalJustification::Bottom, "Align Bottom"),
    (designcraft_doc::VerticalJustification::Justify, "Justify Vertically"),
];

fn vjust_button<'a>(h: &'a egui_kittest::Harness<'static, test_window::Window>, label: &'a str) -> Option<egui_kittest::Node<'a>> {
    let bar = bar(h);
    h.query_all_by_label(label).find(|n| n.accesskit_node().role() == Role::Button && bar.contains(n.rect().center()))
}

fn frame_vj(h: &egui_kittest::Harness<'static, test_window::Window>, id: u64) -> designcraft_doc::VerticalJustification {
    h.state().app.session.active().unwrap().doc.item(designcraft_doc::ItemId(id)).unwrap().text_frame().unwrap().options.vertical_justification
}

fn undo_steps(h: &egui_kittest::Harness<'static, test_window::Window>) -> usize {
    h.state().app.session.active().unwrap().history.undo.len()
}

fn assert_vjust_states(h: &egui_kittest::Harness<'static, test_window::Window>, active: Option<designcraft_doc::VerticalJustification>) {
    use egui::accesskit::Toggled;
    for (vj, label) in VJUST_LABELS {
        let btn = vjust_button(h, label).unwrap_or_else(|| panic!("missing {label:?} button in Control bar"));
        let expected = if active == Some(vj) { Toggled::True } else { Toggled::False };
        assert_eq!(btn.accesskit_node().toggled(), Some(expected), "{label} toggled state for {active:?}");
    }
}

/// Selecting a text frame in Essentials Classic shows the four Vertical Justification toggle buttons
/// in the Control bar, exposes their AccessKit toggled state, applies each option via click and
/// keyboard in one undo step without duplicating steps on re-click, and reflects undo.
#[test]
fn control_bar_vertical_justification_sets_frame_and_exposes_state() {
    use designcraft_doc::VerticalJustification;

    let mut app = crate::DesignApp::new(designcraft_engine::Session::new(), crate::Services::default());
    app.ui.language = "en".into();
    app.run("file.new", json!({})).unwrap();
    app.run("window.workspace", json!({"name": "Essentials Classic"})).unwrap();
    assert!(app.ui.control_bar);
    let id = app.run("frame.create", json!({"rect": [72, 72, 300, 300], "content": "text", "text": "Hello", "caret": false})).unwrap()["id"]
        .as_u64()
        .unwrap();
    app.run("selection.set", json!({"ids": [id]})).unwrap();

    let mut h = test_window::open_stepped(app, vec2(1440.0, 900.0), 1.0, 0.05);
    let bar_rect = bar(&h);
    let window_rect = h.ctx.content_rect();
    let rects: Vec<_> = VJUST_LABELS
        .iter()
        .map(|(_, label)| {
            let r = vjust_button(&h, label).unwrap_or_else(|| panic!("missing {label:?} in Control bar")).rect();
            assert!(bar_rect.contains_rect(r), "{label} rect {r:?} outside Control bar {bar_rect:?}");
            assert!(window_rect.contains_rect(r), "{label} rect {r:?} outside window {window_rect:?}");
            r
        })
        .collect();
    assert!(rects[0].right() <= rects[1].left(), "Top left of Center: {:?} vs {:?}", rects[0], rects[1]);
    assert!(rects[2].right() <= rects[3].left(), "Bottom left of Justify: {:?} vs {:?}", rects[2], rects[3]);
    assert!(rects[0].bottom() <= rects[2].top(), "row 0 above row 1 (left): {:?} vs {:?}", rects[0], rects[2]);
    assert!(rects[1].bottom() <= rects[3].top(), "row 0 above row 1 (right): {:?} vs {:?}", rects[1], rects[3]);

    assert_vjust_states(&h, Some(VerticalJustification::Top));

    for (label, expected) in [
        ("Align Bottom", VerticalJustification::Bottom),
        ("Align Center", VerticalJustification::Center),
        ("Justify Vertically", VerticalJustification::Justify),
    ] {
        let before = undo_steps(&h);
        let center = vjust_button(&h, label).unwrap().rect().center();
        test_window::click_at(&mut h, center);
        assert_eq!(frame_vj(&h, id), expected, "{label}");
        assert_vjust_states(&h, Some(expected));
        assert_eq!(undo_steps(&h), before + 1, "{label} adds one undo step");
    }

    let before = undo_steps(&h);
    vjust_button(&h, "Align Top").unwrap().focus();
    h.run_steps(2);
    h.key_press(egui::Key::Space);
    h.run_steps(4);
    assert_eq!(frame_vj(&h, id), VerticalJustification::Top, "keyboard Space activates Align Top");
    assert_vjust_states(&h, Some(VerticalJustification::Top));
    assert_eq!(undo_steps(&h), before + 1, "keyboard activation adds one undo step");

    let before = undo_steps(&h);
    let top_center = vjust_button(&h, "Align Top").unwrap().rect().center();
    test_window::click_at(&mut h, top_center);
    assert_eq!(undo_steps(&h), before, "clicking the already-active button adds no undo step");

    h.state_mut().app.run("edit.undo", json!({})).unwrap();
    h.run_steps(3);
    assert_eq!(frame_vj(&h, id), VerticalJustification::Justify);
    assert_vjust_states(&h, Some(VerticalJustification::Justify));
}

/// Multi-selecting text frames with differing vertical justification shows all four buttons
/// untoggled (mixed) and applies a click to every selected frame in one undo step; plain frames,
/// mixed object selections in any order, and type-on-a-path frames hide the group.
#[test]
fn control_bar_vertical_justification_handles_multi_select_and_hides_when_inapplicable() {
    use designcraft_doc::VerticalJustification;

    let mut app = crate::DesignApp::new(designcraft_engine::Session::new(), crate::Services::default());
    app.ui.language = "en".into();
    app.run("file.new", json!({})).unwrap();
    app.run("window.workspace", json!({"name": "Essentials Classic"})).unwrap();
    let a =
        app.run("frame.create", json!({"rect": [72, 72, 200, 200], "content": "text", "text": "A", "caret": false})).unwrap()["id"].as_u64().unwrap();
    let b = app.run("frame.create", json!({"rect": [220, 72, 350, 200], "content": "text", "text": "B", "caret": false})).unwrap()["id"]
        .as_u64()
        .unwrap();
    app.run("object.textFrameOptions", json!({"ids": [b], "verticalJustification": "bottom"})).unwrap();
    let plain = app.run("frame.create", json!({"rect": [72, 220, 200, 320]})).unwrap()["id"].as_u64().unwrap();
    let path_id = app.run("frame.create", json!({"rect": [220, 220, 350, 320], "shape": "ellipse"})).unwrap()["id"].as_u64().unwrap();
    app.run("type.onPath", json!({"id": path_id, "text": "Around"})).unwrap();

    app.run("selection.set", json!({"ids": [a, b]})).unwrap();
    let mut h = test_window::open_stepped(app, vec2(1440.0, 900.0), 1.0, 0.05);
    assert_vjust_states(&h, None);

    let before = undo_steps(&h);
    let top_center = vjust_button(&h, "Align Top").unwrap().rect().center();
    test_window::click_at(&mut h, top_center);
    assert_eq!(frame_vj(&h, a), VerticalJustification::Top);
    assert_eq!(frame_vj(&h, b), VerticalJustification::Top);
    assert_vjust_states(&h, Some(VerticalJustification::Top));
    assert_eq!(undo_steps(&h), before + 1);

    for ids in [vec![plain], vec![a, plain], vec![plain, a], vec![path_id]] {
        h.state_mut().app.run("selection.set", json!({"ids": ids})).unwrap();
        h.run_steps(3);
        for (_, label) in VJUST_LABELS {
            assert!(vjust_button(&h, label).is_none(), "{label} should be hidden for selection {ids:?}");
        }
    }
}

/// Types `text` over what the Control bar field named `name` holds, then Tab to commit it.
fn type_into_field(h: &mut egui_kittest::Harness<'static, test_window::Window>, name: &str, text: &str) {
    let at = field(h, name).rect().center();
    test_window::click_at(h, at);
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    h.input_mut().events.push(egui::Event::Text(text.into()));
    h.run_steps(2);
    h.key_press(egui::Key::Tab);
    h.run_steps(4);
}

fn frame_options(h: &egui_kittest::Harness<'static, test_window::Window>, id: u64) -> designcraft_doc::TextFrameOptions {
    h.state().app.session.active().unwrap().doc.item(designcraft_doc::ItemId(id)).unwrap().text_frame().unwrap().options.clone()
}

/// With a text frame selected the Control bar sets its gutter, its inset on all four sides and its auto-size, each in
/// one undo step; with a plain frame selected the inset and auto-size controls are gone.
#[test]
fn control_bar_sets_gutter_inset_and_auto_size_of_a_text_frame() {
    let mut app = crate::DesignApp::new(designcraft_engine::Session::new(), crate::Services::default());
    app.ui.language = "en".into();
    app.run("file.new", json!({})).unwrap();
    app.run("window.workspace", json!({"name": "Essentials Classic"})).unwrap();
    let id = app.run("frame.create", json!({"rect": [72, 72, 300, 300], "content": "text", "text": "Hello", "caret": false})).unwrap()["id"]
        .as_u64()
        .unwrap();
    app.run("object.textFrameOptions", json!({"ids": [id], "columns": 2})).unwrap();
    app.run("selection.set", json!({"ids": [id]})).unwrap();
    // Wide enough that the bar shows its last group without scrolling.
    let mut h = test_window::open_stepped(app, vec2(1800.0, 900.0), 1.0, 0.05);
    let before = frame_options(&h, id);

    let steps = undo_steps(&h);
    type_into_field(&mut h, "Gutter", "30pt");
    let after = frame_options(&h, id);
    assert!(
        (after.gutter - 30.0).abs() < 1e-6 && after.gutter != before.gutter,
        "the gutter field sets the gutter: {} -> {}",
        before.gutter,
        after.gutter
    );
    assert_eq!(undo_steps(&h), steps + 1, "the gutter is one undo step");

    let steps = undo_steps(&h);
    type_into_field(&mut h, "Inset Spacing", "9pt");
    let inset = frame_options(&h, id).inset;
    assert!(inset.iter().all(|side| (side - 9.0).abs() < 1e-6), "the inset field sets all four sides: {inset:?}");
    assert_eq!(undo_steps(&h), steps + 1, "the inset is one undo step");

    // Uneven sides show no single inset value.
    h.state_mut().app.run("object.textFrameOptions", json!({"ids": [id], "inset": [1, 2, 3, 4]})).unwrap();
    h.run_steps(3);
    let shown = field(&h, "Inset Spacing").accesskit_node().value().unwrap_or_default().to_owned();
    assert!(!shown.chars().any(|c| c.is_ascii_digit()), "uneven insets show no value: {shown:?}");

    let steps = undo_steps(&h);
    let bar_rect = bar(&h);
    let select = h
        .query_all_by_label("Auto-Sizing")
        .find(|n| n.accesskit_node().role() == Role::ComboBox && bar_rect.contains(n.rect().center()))
        .expect("the Auto-Sizing select is in the Control bar")
        .rect()
        .center();
    test_window::click_at(&mut h, select);
    h.run_steps(2);
    let option = h.query_all_by_label("Height Only").last().expect("Height Only is listed").rect().center();
    test_window::click_at(&mut h, option);
    h.run_steps(3);
    assert_eq!(frame_options(&h, id).auto_size, designcraft_doc::AutoSize::HeightOnly);
    assert_eq!(undo_steps(&h), steps + 1, "auto-size is one undo step");

    let plain = h.state_mut().app.run("frame.create", json!({"rect": [400, 72, 500, 200]})).unwrap()["id"].as_u64().unwrap();
    h.state_mut().app.run("selection.set", json!({"ids": [plain]})).unwrap();
    h.run_steps(3);
    let bar_rect = bar(&h);
    let in_bar = |label: &str| h.query_all_by_label(label).any(|n| bar_rect.contains(n.rect().center()));
    assert!(!in_bar("Inset Spacing") && !in_bar("Auto-Sizing"), "a plain frame shows no inset or auto-size controls");
}

type Bar = egui_kittest::Harness<'static, test_window::Window>;

/// The shipping window with the Control bar and a text frame selected, wide enough to show every group.
fn window_with_a_text_frame() -> (Bar, u64) {
    let mut app = crate::DesignApp::new(designcraft_engine::Session::new(), crate::Services::default());
    app.ui.language = "en".into();
    app.run("file.new", json!({})).unwrap();
    app.run("window.workspace", json!({"name": "Advanced"})).unwrap();
    let id = app.run("frame.create", json!({"rect": [72, 72, 300, 300], "content": "text", "text": "Hello", "caret": false})).unwrap()["id"]
        .as_u64()
        .unwrap();
    app.run("selection.set", json!({"ids": [id]})).unwrap();
    (test_window::open_stepped(app, vec2(1800.0, 900.0), 1.0, 0.05), id)
}

/// The Control bar's button whose name starts with `name`: its whole name, its centre and whether it is disabled.
fn bar_button(h: &Bar, name: &str) -> (String, egui::Pos2, bool) {
    let bar = bar(h);
    h.query_all_by_label_contains(name)
        .filter(|n| n.accesskit_node().role() == Role::Button && bar.contains(n.rect().center()))
        .filter_map(|n| {
            let node = n.accesskit_node();
            node.label().map(|l| (l.to_string(), n.rect().center(), node.is_disabled()))
        })
        .find(|(label, ..)| label.starts_with(name))
        .unwrap_or_else(|| panic!("no button named {name:?} in the Control bar"))
}

/// Opens the menu of the Control bar's button `name`: its rows of `role` and whether each is checked.
fn open_bar_menu(h: &mut Bar, name: &str, role: Role) -> Vec<(String, bool)> {
    let at = bar_button(h, name).1;
    test_window::click_at(h, at);
    h.run_steps(3);
    h.query_all_by_role(role)
        .filter_map(|n| {
            let node = n.accesskit_node();
            node.label().map(|l| (l.to_string(), node.toggled() == Some(egui::accesskit::Toggled::True)))
        })
        .collect()
}

fn checked(rows: &[(String, bool)]) -> Vec<&str> {
    rows.iter().filter(|(_, on)| *on).map(|(label, _)| label.as_str()).collect()
}

fn choose_row(h: &mut Bar, role: Role, label: &str) {
    let at = h
        .query_all_by_label(label)
        .find(|n| n.accesskit_node().role() == role)
        .unwrap_or_else(|| panic!("no {role:?} named {label:?}"))
        .rect()
        .center();
    test_window::click_at(h, at);
    h.run_steps(3);
}

fn level(h: &Bar, id: u64, level: designcraft_doc::Level) -> designcraft_doc::Transparency {
    h.state().app.session.active().unwrap().doc.item(designcraft_doc::ItemId(id)).unwrap().transparency(level).unwrap()
}

/// The level button of the Control bar chooses the level its Opacity, its Drop Shadow button and its fx menu act on, the
/// one the Effects panel shows. Drop Shadow goes on and off without the dialog; each effect of the menu opens it. Each
/// change is one undo step.
#[test]
fn control_bar_effects_act_on_the_level_chosen_there() {
    use designcraft_doc::Level;
    let (mut h, id) = window_with_a_text_frame();
    let rows = open_bar_menu(&mut h, "Apply Effects To", Role::MenuItemRadio);
    assert_eq!(rows.iter().map(|(label, _)| label.as_str()).collect::<Vec<_>>(), ["Object", "Stroke", "Fill", "Text"]);
    assert_eq!(checked(&rows), ["Object"]);
    choose_row(&mut h, Role::MenuItemRadio, "Fill");
    assert_eq!(h.state().app.ui.effects_level, Level::Fill, "the panel's level too");
    assert!(bar_button(&h, "Apply Effects To").0.contains("Fill"));

    let steps = undo_steps(&h);
    type_into_field(&mut h, "Opacity", "30");
    assert!(level(&h, id, Level::Fill).opacity < 0.5 && level(&h, id, Level::Object).opacity > 0.9, "the fill alone is lighter");
    assert_eq!(undo_steps(&h), steps + 1);

    for (count, on) in [(2, true), (3, false)] {
        let at = bar_button(&h, "Drop Shadow").1;
        test_window::click_at(&mut h, at);
        h.run_steps(3);
        assert_eq!(level(&h, id, Level::Fill).effects.drop_shadow.on, on);
        assert!(!level(&h, id, Level::Object).effects.drop_shadow.on && h.state().app.ui.dialog.is_none(), "at once, on the fill alone");
        assert_eq!(undo_steps(&h), steps + count);
    }

    for (at, (page, row)) in [("innerGlow", "Inner Glow…"), ("dropShadow", "Drop Shadow…")].into_iter().enumerate() {
        let rows = open_bar_menu(&mut h, "Effects", Role::MenuItem);
        let effects = rows.iter().filter(|(label, _)| label.ends_with('…')).count();
        assert_eq!((effects, checked(&rows).len()), (crate::effects_dialog::PAGES.len() - 1, 0), "{rows:?}");
        choose_row(&mut h, Role::MenuItem, row);
        let d = h.state().app.ui.dialog.as_ref().expect("the Effects dialog");
        assert_eq!((&d.fields["page"], &d.fields["level"], &d.fields["fx"][page]["on"]), (&json!(page), &json!("fill"), &json!(true)));
        let ok = h.get_by_role_and_label(Role::Button, "OK").rect().center();
        test_window::click_at(&mut h, ok);
        h.run_steps(3);
        assert_eq!(undo_steps(&h), steps + 4 + at);
    }
    let fill = level(&h, id, Level::Fill).effects;
    assert!(fill.inner_glow.on && fill.drop_shadow.on);
    assert_eq!(bar_button(&h, "Effects").0, "Effects", "one name, whatever the level has");

    h.state_mut().app.run("edit.deselectAll", json!({})).unwrap();
    h.run_steps(3);
    for name in ["Apply Effects To", "Drop Shadow", "Effects", "Opacity"] {
        assert!(bar_button(&h, name).2, "{name}: nothing selected");
    }
    assert!(field(&h, "Opacity").accesskit_node().is_disabled());
}

/// The arrow beside the Control bar's Opacity opens a slider for the level chosen there: the page follows the drag, and the
/// whole drag is one undo step, with the Opacity slider of the Properties panel on screen too.
#[test]
fn control_bar_opacity_slider_drags_the_chosen_level() {
    use designcraft_doc::Level;
    let (mut h, id) = window_with_a_text_frame();
    h.state_mut().app.run("window.panel", json!({"panel": "properties"})).unwrap();
    h.state_mut().app.ui.select_effects_level(Level::Fill);
    h.run_steps(3);
    let steps = undo_steps(&h);
    let at = bar_button(&h, "Opacity").1;
    test_window::click_at(&mut h, at);
    h.run_steps(3);
    let track = h.get_by_role_and_label(Role::Slider, "Opacity").rect();
    let on_track = |part: f32| egui::pos2(track.left() + track.width() * part, track.center().y);
    h.hover_at(on_track(0.99));
    h.run_steps(1);
    h.drag_at(on_track(0.99));
    h.run_steps(1);
    for part in [0.9, 0.8, 0.7] {
        h.hover_at(on_track(part));
        h.run_steps(2);
    }
    assert!(level(&h, id, Level::Fill).opacity < 0.9, "the page follows the drag");
    assert_eq!(undo_steps(&h), steps, "a drag in progress is no undo step");
    h.drop_at(on_track(0.5));
    h.run_steps(3);
    let (fill, object) = (level(&h, id, Level::Fill).opacity, level(&h, id, Level::Object).opacity);
    assert!((0.3..0.7).contains(&fill) && object > 0.9, "fill {fill}, object {object}");
    assert_eq!(undo_steps(&h), steps + 1);
}

/// A selection without the current level moves the Control bar to its Object level and says so, also with the Effects
/// panel closed; the level stays there when the first object is selected again.
#[test]
fn control_bar_level_follows_the_selection() {
    use designcraft_doc::Level;
    let (mut h, text) = window_with_a_text_frame();
    let app = &mut h.state_mut().app;
    let mut frame = |rect: [i32; 4]| app.run("frame.create", json!({"rect": rect})).unwrap()["id"].as_u64().unwrap();
    let (a, b) = (frame([320, 72, 360, 100]), frame([380, 72, 420, 100]));
    let group = app.run("object.group", json!({"ids": [a, b]})).unwrap()["id"].as_u64().unwrap();
    app.run("selection.set", json!({"ids": [text]})).unwrap();
    h.run_steps(3);
    let _ = open_bar_menu(&mut h, "Apply Effects To", Role::MenuItemRadio);
    choose_row(&mut h, Role::MenuItemRadio, "Text");
    assert_eq!(h.state().app.ui.effects_level, Level::Text);

    h.state_mut().app.run("selection.set", json!({"ids": [group]})).unwrap();
    let mut said = Vec::new();
    for _ in 0..4 {
        h.run_steps(1);
        said.extend(craft_ui::runtime::frame::take_output(&h.ctx).announcements);
    }
    assert_eq!(said.iter().filter(|s| s.contains("Effects level: Group")).count(), 1, "{said:?}");
    assert!(bar_button(&h, "Apply Effects To").0.contains("Group"));
    type_into_field(&mut h, "Opacity", "40");
    assert!(level(&h, group, Level::Object).opacity < 0.5 && level(&h, text, Level::Text).opacity > 0.9);

    h.state_mut().app.run("selection.set", json!({"ids": [text]})).unwrap();
    h.run_steps(3);
    assert_eq!(h.state().app.ui.effects_level, Level::Object);
}

/// Clear Effects chosen as a text selection starts, before anything shows the level it moves to: the level is said aloud,
/// then what was cleared there.
#[test]
fn clear_effects_says_the_level_a_text_selection_moved_it_to() {
    let (mut h, id) = window_with_a_text_frame();
    let app = &mut h.state_mut().app;
    app.run("object.dropShadow", json!({"level": "text", "on": true})).unwrap();
    let story = app.session.active().unwrap().doc.item(designcraft_doc::ItemId(id)).unwrap().text_frame().unwrap().story.0;
    app.run("text.select", json!({"story": story, "anchor": 0, "focus": 3})).unwrap();
    app.run("effects.clearEffects", json!({})).unwrap();
    let mut said = Vec::new();
    for _ in 0..4 {
        h.run_steps(1);
        said.extend(craft_ui::runtime::frame::take_output(&h.ctx).announcements);
    }
    let at = |part: &str| said.iter().position(|s| s.contains(part));
    let (level, cleared) = (at("Effects level: Text"), at("Effects removed from Text"));
    assert!(level.is_some() && level < cleared, "{said:?}");
}

/// Across objects whose opacities at the level differ, the Control bar's Opacity reads as mixed, and a typed value sets
/// them all at that level.
#[test]
fn control_bar_opacity_is_mixed_where_the_objects_differ() {
    use designcraft_doc::Level;
    let (mut h, text) = window_with_a_text_frame();
    let app = &mut h.state_mut().app;
    let other = app.run("frame.create", json!({"rect": [320, 72, 400, 200]})).unwrap()["id"].as_u64().unwrap();
    app.run("object.opacity", json!({"ids": [other], "level": "stroke", "opacity": 0.2})).unwrap();
    app.run("selection.set", json!({"ids": [text, other]})).unwrap();
    h.run_steps(3);
    let mixed = |h: &Bar| field(h, "Opacity").accesskit_node().toggled() == Some(egui::accesskit::Toggled::Mixed);
    assert!(!mixed(&h), "both objects are at 100 %");
    let _ = open_bar_menu(&mut h, "Apply Effects To", Role::MenuItemRadio);
    choose_row(&mut h, Role::MenuItemRadio, "Stroke");
    assert!(mixed(&h), "their strokes differ");
    type_into_field(&mut h, "Opacity", "60");
    for id in [text, other] {
        let (stroke, object) = (level(&h, id, Level::Stroke).opacity, level(&h, id, Level::Object).opacity);
        assert!((0.5..0.7).contains(&stroke) && object > 0.9, "{id}: stroke {stroke}, object {object}");
    }
}
