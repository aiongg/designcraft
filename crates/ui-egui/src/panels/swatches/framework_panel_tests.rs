use designcraft_color::SwatchValue;
use egui::accesskit::Role;
use egui::vec2;
use egui::{Event, Key, Modifiers, PointerButton};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use serde_json::Value;
use serde_json::json;

use super::list::selected_swatches;
use super::{color_panel, gradient_panel, names_swatch, show};
use crate::DesignApp;

pub(super) type Panel = fn(&mut DesignApp, &mut egui::Ui);

pub(super) struct State {
    pub(super) app: DesignApp,
    panels: Vec<Panel>,
}

/// A frame with its fill set, and the Swatches panel's own swatches.
pub(super) fn app_with_frame() -> DesignApp {
    let mut app = DesignApp::new(designcraft_engine::Session::new(), crate::Services::default());
    app.run("file.new", json!({})).unwrap();
    app.run("frame.create", json!({"rect": [72, 72, 300, 300], "content": "unassigned"})).unwrap();
    app.run("swatch.create", json!({"name": "Port Fill", "color": "#108080"})).unwrap();
    app
}

/// `panels` side by side, on the installed framework.
pub(super) fn harness(mut app: DesignApp, panels: Vec<Panel>) -> Harness<'static, State> {
    let ctx = egui::Context::default();
    crate::theme::install_fonts(&ctx, "");
    app.install_framework(&ctx);
    // As the app's first frame does.
    app.egui_ctx = Some(ctx.clone());
    app.raw_input_hook(&ctx, &mut egui::RawInput::default());
    // Frames 50 ms apart: a double click's two presses fall within the double-click time.
    let mut h = Harness::builder().with_context(ctx).with_size(vec2(760.0, 900.0)).with_step_dt(0.05).build_ui_state(
        |ui, state: &mut State| {
            let panels = state.panels.clone();
            ui.horizontal_top(|ui| {
                for (k, panel) in panels.into_iter().enumerate() {
                    ui.push_id(k, |ui| {
                        ui.vertical(|ui| {
                            ui.set_width(360.0);
                            panel(&mut state.app, ui);
                        });
                    });
                }
            });
        },
        State { app, panels },
    );
    h.input_mut().max_texture_side = Some(8192);
    steps(&mut h, 3);
    h
}

pub(super) fn steps(h: &mut Harness<'_, State>, count: usize) {
    for _ in 0..count {
        let mut raw = std::mem::take(h.input_mut());
        let ctx = h.ctx.clone();
        h.state_mut().app.raw_input_hook(&ctx, &mut raw);
        *h.input_mut() = raw;
        h.step();
    }
}

pub(super) fn event(h: &mut Harness<'_, State>, event: Event) {
    h.input_mut().events.push(event);
    steps(h, 1);
}

pub(super) fn press(h: &mut Harness<'_, State>, pos: egui::Pos2, button: PointerButton, pressed: bool) {
    event(h, Event::PointerButton { pos, button, pressed, modifiers: Modifiers::NONE });
}

fn click_with(h: &mut Harness<'_, State>, pos: egui::Pos2, button: PointerButton) {
    event(h, Event::PointerMoved(pos));
    press(h, pos, button, true);
    press(h, pos, button, false);
    steps(h, 2);
}

pub(super) fn click_at(h: &mut Harness<'_, State>, pos: egui::Pos2) {
    click_with(h, pos, PointerButton::Primary);
}

/// Longer than the double-click time, so the next click is a click of its own.
pub(super) fn wait(h: &mut Harness<'_, State>) {
    steps(h, 40);
}

pub(super) fn key(h: &mut Harness<'_, State>, key: Key, modifiers: Modifiers) {
    for pressed in [true, false] {
        event(h, Event::Key { key, physical_key: None, pressed, repeat: false, modifiers });
    }
    steps(h, 2);
}

/// A press at `from`, a drag in steps to `to` and the release there.
pub(super) fn drag(h: &mut Harness<'_, State>, from: egui::Pos2, to: egui::Pos2) {
    event(h, Event::PointerMoved(from));
    press(h, from, PointerButton::Primary, true);
    for i in 1..=10 {
        event(h, Event::PointerMoved(from + (to - from) * (i as f32 / 10.0)));
    }
    press(h, to, PointerButton::Primary, false);
    steps(h, 4);
}

pub(super) fn rect_of(h: &Harness<'_, State>, role: Role, label: &str) -> egui::Rect {
    h.get_by_role_and_label(role, label).rect()
}

pub(super) fn row(h: &Harness<'_, State>, name: &str) -> Option<egui::Rect> {
    h.query_by(|node| node.role() == Role::TreeItem && node.label().is_some_and(|label| names_swatch(&label, name))).map(|node| node.rect())
}

/// Picks `option` from the `Select` named `label`.
pub(super) fn pick(h: &mut Harness<'_, State>, label: &str, option: &str) {
    let at = rect_of(h, Role::ComboBox, label).center();
    click_at(h, at);
    let at = rect_of(h, Role::ListBoxOption, option).center();
    click_at(h, at);
}

pub(super) fn calls(h: &Harness<'_, State>, from: usize, command: &str) -> Vec<Value> {
    h.state().app.session.journal[from..].iter().filter(|(id, _)| id == command).map(|(_, params)| params.clone()).collect()
}

pub(super) fn undo_len(h: &Harness<'_, State>) -> usize {
    h.state().app.session.active().unwrap().history.undo.len()
}

pub(super) fn gradient(h: &Harness<'_, State>) -> Option<designcraft_color::Gradient> {
    let st = h.state().app.session.active().unwrap();
    let id = st.selection.items[0];
    designcraft_color::swatch::resolve_gradient(&st.doc.swatches, &st.doc.item(id).unwrap().fill.swatch).cloned()
}

pub(super) fn fill(h: &Harness<'_, State>) -> designcraft_color::Color {
    let st = h.state().app.session.active().unwrap();
    let id = st.selection.items[0];
    st.doc.resolve_color(&st.doc.item(id).unwrap().fill.swatch, 1.0).unwrap()
}

fn spin_buttons(h: &Harness<'_, State>, label: &str) -> usize {
    h.query_all_by(|node| node.role() == Role::SpinButton && node.label().as_deref() == Some(label)).count()
}

/// The Color panel's mode is a framework Select: picking a model shows that model's channels, and the mode is
/// kept for the next pass.
#[test]
fn installed_colour_mode_select_shows_the_picked_models_channels() {
    let mut app = app_with_frame();
    app.run("object.color", json!({"color": {"c": 0, "m": 50, "y": 100, "k": 0}})).unwrap();
    let mut h = harness(app, vec![color_panel as Panel]);
    pick(&mut h, "Color Mode", "RGB");
    assert!(["R", "G", "B"].iter().all(|channel| spin_buttons(&h, channel) == 1), "the RGB channels");
    assert_eq!(spin_buttons(&h, "M"), 0);
    pick(&mut h, "Color Mode", "CMYK");
    assert!(["C", "M", "Y", "K"].iter().all(|channel| spin_buttons(&h, channel) == 1), "the CMYK channels");
    assert_eq!(h.state().app.ui.color_panel_mode, "cmyk");
}

/// A typed channel value applies as a percent on Enter, as one `object.color` and one undo step: M 1 is 1 %.
#[test]
fn installed_typed_channel_value_applies_once_as_a_percent() {
    let mut app = app_with_frame();
    app.run("object.color", json!({"color": {"c": 0, "m": 50, "y": 100, "k": 0}})).unwrap();
    let mut h = harness(app, vec![color_panel as Panel]);
    pick(&mut h, "Color Mode", "CMYK");
    let journal = h.state().app.session.journal.len();
    let undo = undo_len(&h);
    let field = h.get_by(|node| node.role() == Role::SpinButton && node.label().as_deref() == Some("M")).rect().center();
    click_at(&mut h, field);
    key(&mut h, Key::A, Modifiers::COMMAND);
    event(&mut h, Event::Text("1".into()));
    steps(&mut h, 2);
    let designcraft_color::Color::Cmyk { m, .. } = fill(&h) else { panic!("not CMYK") };
    assert!((m - 0.5).abs() < 1e-6, "nothing applies while typing: {m}");
    key(&mut h, Key::Enter, Modifiers::NONE);
    let designcraft_color::Color::Cmyk { c, m, y, k } = fill(&h) else { panic!("not CMYK") };
    assert!(c == 0.0 && (m - 0.01).abs() < 1e-6 && (y - 1.0).abs() < 1e-6 && k == 0.0, "{c} {m} {y} {k}");
    assert_eq!(calls(&h, journal, "object.color").len(), 1);
    assert_eq!(undo_len(&h), undo + 1);
}

/// A row's menu moves its swatch into a colour group: one `swatch.moveToGroup`, one undo step, and the row then
/// stands under the group's folder.
#[test]
fn installed_row_menu_moves_the_swatch_into_a_colour_group() {
    let mut app = app_with_frame();
    let group = app.run("swatch.newColorGroup", json!({})).unwrap()["name"].as_str().unwrap().to_string();
    let mut h = harness(app, vec![show as Panel]);
    let before = row(&h, "Port Fill").expect("the swatch's row");
    let journal = h.state().app.session.journal.len();
    let undo = undo_len(&h);
    click_with(&mut h, before.center(), PointerButton::Secondary);
    let at = rect_of(&h, Role::MenuItem, "Move to Color Group").center();
    click_at(&mut h, at);
    let at = rect_of(&h, Role::MenuItem, &group).center();
    click_at(&mut h, at);
    assert_eq!(calls(&h, journal, "swatch.moveToGroup"), [json!({"swatches": ["Port Fill"], "group": group})]);
    assert_eq!(undo_len(&h), undo + 1);
    let doc = &h.state().app.session.active().unwrap().doc;
    assert!(doc.color_groups.iter().any(|g| g.name == group && g.swatches.iter().any(|n| n == "Port Fill")));
    let folder = row(&h, &group).expect("the group's folder");
    let after = row(&h, "Port Fill").expect("the swatch's row in its group");
    assert!(after.top() >= folder.bottom(), "the row stands under its folder");
}

/// A click on a folder folds it and the next unfolds it; a double click opens its name for editing and leaves it as it was.
#[test]
fn installed_folder_click_folds_and_double_click_renames_in_place() {
    let mut app = app_with_frame();
    let group = app.run("swatch.newColorGroup", json!({"swatches": ["Port Fill"]})).unwrap()["name"].as_str().unwrap().to_string();
    let mut h = harness(app, vec![show as Panel]);
    assert!(row(&h, "Port Fill").is_some());
    let folder = row(&h, &group).expect("the group's folder").center();
    click_at(&mut h, folder);
    assert!(row(&h, "Port Fill").is_none(), "folded");
    wait(&mut h);
    click_at(&mut h, folder);
    assert!(row(&h, "Port Fill").is_some(), "unfolded");
    wait(&mut h);
    event(&mut h, Event::PointerMoved(folder));
    for _ in 0..2 {
        press(&mut h, folder, PointerButton::Primary, true);
        press(&mut h, folder, PointerButton::Primary, false);
    }
    steps(&mut h, 3);
    assert!(h.state().app.ui.dialog.is_none());
    assert!(row(&h, "Port Fill").is_some(), "the double click's first click folded nothing");
    event(&mut h, Event::Text("Kit".into()));
    key(&mut h, Key::Enter, Modifiers::NONE);
    let groups = &h.state().app.session.active().unwrap().doc.color_groups;
    assert_eq!(groups.iter().map(|g| g.name.as_str()).collect::<Vec<_>>(), ["Kit"], "the name was selected, so typing replaced it");
}

/// A click at `pos` with `mods` held from before the press until after the release.
pub(super) fn click_holding(h: &mut Harness<'_, State>, pos: egui::Pos2, mods: Modifiers) {
    event(h, Event::ModifiersChanged(mods));
    event(h, Event::PointerMoved(pos));
    for pressed in [true, false] {
        event(h, Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: mods });
    }
    event(h, Event::ModifiersChanged(Modifiers::NONE));
    steps(h, 2);
}

/// A plain click applies its swatch; Cmd- and Shift-clicks only select, so the object's fill stays. The footer's
/// Delete then removes every selected swatch in one `swatch.delete` and one undo step, which Undo restores. With a
/// colour group row also picked, Delete is disabled.
#[test]
fn installed_modified_clicks_only_select_and_delete_takes_every_selected_swatch_in_one_undo() {
    let mut app = app_with_frame();
    app.run("swatch.create", json!({"name": "Port Two", "color": "#c03060"})).unwrap();
    app.run("swatch.create", json!({"name": "Port Three", "color": "#3060c0"})).unwrap();
    let mut h = harness(app, vec![show as Panel]);
    // The chip: a click there never starts the name's slow-click rename.
    let chip = |h: &Harness<'_, State>, name: &str| {
        let rect = row(h, name).expect("the swatch's row");
        egui::pos2(rect.left() + 10.0, rect.center().y)
    };
    let fill_swatch = |h: &Harness<'_, State>| {
        let st = h.state().app.session.active().unwrap();
        st.doc.item(st.selection.items[0]).unwrap().fill.swatch.clone()
    };
    let at = chip(&h, "Port Fill");
    click_at(&mut h, at);
    assert_eq!(fill_swatch(&h), "Port Fill", "a plain click applies");
    wait(&mut h);
    let at = chip(&h, "Port Two");
    click_holding(&mut h, at, Modifiers::COMMAND);
    wait(&mut h);
    let at = chip(&h, "Port Three");
    click_holding(&mut h, at, Modifiers::SHIFT);
    assert_eq!(fill_swatch(&h), "Port Fill", "modified clicks only select");
    let selected = selected_swatches(&h.state().app);
    assert!(["Port Two", "Port Three"].iter().all(|name| selected.iter().any(|s| s == name)), "both picked: {selected:?}");
    // Nothing uses the picked swatches, so Delete asks for no replacement.
    h.state_mut().app.run("object.fill", json!({"swatch": "[None]"})).unwrap();
    steps(&mut h, 2);

    let before = h.state().app.session.active().unwrap().doc.swatches.clone();
    let journal = h.state().app.session.journal.len();
    let undo = undo_len(&h);
    let delete = h.get_by(|node| node.role() == Role::Button && node.label().is_some_and(|label| label.starts_with("Delete"))).rect().center();
    click_at(&mut h, delete);
    let doc = &h.state().app.session.active().unwrap().doc;
    assert!(selected.iter().all(|name| doc.swatch(name).is_none()), "every selected swatch goes");
    assert!(before.iter().filter(|w| !selected.contains(&w.name)).all(|w| doc.swatch(&w.name).is_some()), "the others stay");
    assert_eq!(calls(&h, journal, "swatch.delete").len(), 1, "one command");
    assert_eq!(undo_len(&h), undo + 1, "one undo step");
    h.state_mut().app.run("edit.undo", json!({})).unwrap();
    steps(&mut h, 2);
    assert_eq!(h.state().app.session.active().unwrap().doc.swatches, before);

    // A colour group row picked with a swatch row: Delete refuses, says why, and deletes nothing.
    use egui_kittest::kittest::NodeT as _;
    h.state_mut().app.run("swatch.newColorGroup", json!({"name": "Kit"})).unwrap();
    steps(&mut h, 2);
    wait(&mut h);
    let at = chip(&h, "Port Two");
    click_holding(&mut h, at, Modifiers::COMMAND);
    wait(&mut h);
    let at = row(&h, "Kit").expect("the group's row").center();
    click_holding(&mut h, at, Modifiers::COMMAND);
    let delete = h.get_by(|node| node.role() == Role::Button && node.label().is_some_and(|label| label.starts_with("Delete")));
    assert!(delete.accesskit_node().is_disabled(), "a mixed selection disables Delete");
    let reason = "Select swatches or color groups, not both";
    assert!(delete.accesskit_node().description().is_some_and(|d| d.contains(reason)), "and says why");
    let groups = h.state().app.session.active().unwrap().doc.color_groups.len();
    let at = delete.rect().center();
    click_at(&mut h, at);
    let doc = &h.state().app.session.active().unwrap().doc;
    assert!(doc.swatch("Port Two").is_some() && doc.color_groups.len() == groups, "nothing goes");
}

/// The Gradient panel's Type is a framework Select: Radial makes the selection's gradient radial.
#[test]
fn installed_gradient_type_select_sets_the_kind() {
    let mut app = app_with_frame();
    app.run("object.gradient", json!({})).unwrap();
    let mut h = harness(app, vec![gradient_panel as Panel]);
    let journal = h.state().app.session.journal.len();
    pick(&mut h, "Type", "Radial");
    assert_eq!(gradient(&h).unwrap().kind, designcraft_color::GradientKind::Radial);
    assert_eq!(calls(&h, journal, "object.gradient"), [json!({"kind": "radial", "target": "fill"})]);
}

/// A click under the ramp, away from the stops, adds a stop there; before the fill is a gradient that gives it the
/// default one with the new stop.
#[test]
fn installed_click_under_the_ramp_adds_a_stop() {
    let mut h = harness(app_with_frame(), vec![gradient_panel as Panel]);
    assert!(gradient(&h).is_none());
    let ramp = rect_of(&h, Role::Group, "Gradient ramp");
    click_at(&mut h, egui::pos2(ramp.center().x, ramp.bottom() - 4.0));
    let g = gradient(&h).expect("the click gives the fill a gradient");
    assert_eq!(g.stops.len(), 3, "White, the new stop, Black");
    assert!(g.stops[0].offset < g.stops[1].offset && g.stops[1].offset < g.stops[2].offset);
}

/// A swatch row dragged from the Swatches list onto the middle of the Gradient panel's ramp is a new stop there.
#[test]
fn installed_swatch_dragged_onto_the_ramp_is_a_new_stop() {
    let mut h = harness(app_with_frame(), vec![gradient_panel as Panel, show as Panel]);
    let from = row(&h, "C=100 M=0 Y=0 K=0").expect("cyan's row");
    let ramp = rect_of(&h, Role::Group, "Gradient ramp");
    drag(&mut h, egui::pos2(from.left() + 10.0, from.center().y), egui::pos2(ramp.center().x, ramp.top() + 17.0));
    let g = gradient(&h).expect("the drop gives the fill a gradient");
    assert_eq!(g.stops.len(), 3, "White, cyan, Black");
    assert_eq!(g.stops[1].color, designcraft_color::Color::cmyk(1.0, 0.0, 0.0, 0.0));
    assert!((g.stops[1].offset - 0.5).abs() < 0.05, "{}", g.stops[1].offset);
}

/// The Gradient panel's Gradient Fill box dragged onto the Swatches list keeps the selection's gradient as a swatch, which
/// the object then uses by name.
#[test]
fn installed_gradient_thumbnail_dropped_on_the_list_becomes_a_swatch() {
    let mut app = app_with_frame();
    app.run("object.gradient", json!({})).unwrap();
    let mut h = harness(app, vec![gradient_panel as Panel, show as Panel]);
    let named = |h: &Harness<'_, State>| h.state().app.session.active().unwrap().doc.swatches.iter().filter(|w| !w.hidden).count();
    let before = named(&h);
    let thumb = rect_of(&h, Role::Button, "Gradient Fill").center();
    let to = row(&h, "[Black]").expect("a row of the list").center();
    drag(&mut h, thumb, to);
    assert_eq!(named(&h), before + 1);
    let st = h.state().app.session.active().unwrap();
    assert!(matches!(st.doc.swatch("New Gradient Swatch").map(|w| &w.value), Some(SwatchValue::Gradient { .. })));
    assert_eq!(st.doc.item(st.selection.items[0]).unwrap().fill.swatch, "New Gradient Swatch");
}

/// The chip of a swatch's row: a click or drag there never starts the name's slow-click rename.
pub(super) fn chip(h: &Harness<'_, State>, name: &str) -> egui::Pos2 {
    let rect = row(h, name).expect("the swatch's row");
    egui::pos2(rect.left() + 10.0, rect.center().y)
}

/// The modifiers that select a row alone and apply nothing.
pub(super) fn options_only() -> Modifiers {
    Modifiers::COMMAND | Modifiers::SHIFT | Modifiers::ALT
}

/// The type filter hides the rows of the other class and a colour group none of whose swatches it shows; [None] stays. A
/// selected swatch it hides leaves the selection.
#[test]
fn installed_filter_hides_a_group_with_no_shown_swatch_and_drops_hidden_picks() {
    let mut app = app_with_frame();
    let stops = json!([{"location": 0, "color": "#ffffff"}, {"location": 100, "color": "#000000"}]);
    app.run("swatch.create", json!({"name": "Sky", "gradient": {"stops": stops}})).unwrap();
    app.run("swatch.newColorGroup", json!({"name": "Kit", "swatches": ["Sky"]})).unwrap();
    let mut h = harness(app, vec![show as Panel]);
    let at = chip(&h, "Sky");
    click_holding(&mut h, at, options_only());
    assert_eq!(selected_swatches(&h.state().app), ["Sky"]);
    let undo = undo_len(&h);
    let at = rect_of(&h, Role::RadioButton, "Show Color Swatches").center();
    click_at(&mut h, at);
    assert!(row(&h, "Port Fill").is_some() && row(&h, "[None]").is_some());
    assert!(row(&h, "Sky").is_none() && row(&h, "Kit").is_none(), "the group goes with its last shown swatch");
    assert!(selected_swatches(&h.state().app).is_empty(), "a hidden swatch is not selected");
    let at = rect_of(&h, Role::RadioButton, "Show Gradient Swatches").center();
    click_at(&mut h, at);
    assert!(row(&h, "Sky").is_some() && row(&h, "Kit").is_some() && row(&h, "[None]").is_some());
    assert!(row(&h, "Port Fill").is_none());
    assert_eq!(undo_len(&h), undo, "a view is no undo step");
}

/// Shift+Alt+Cmd: a press selects its row alone, applies nothing and does not arm select-by-name; a double click opens
/// Swatch Options, also without applying.
#[test]
fn installed_three_modifier_press_selects_alone_and_double_click_opens_options_without_applying() {
    let mut app = app_with_frame();
    app.run("swatch.create", json!({"name": "Port Two", "color": "#c03060"})).unwrap();
    let mut h = harness(app, vec![show as Panel]);
    let at = chip(&h, "Port Two");
    click_holding(&mut h, at, Modifiers::COMMAND);
    wait(&mut h);
    let journal = h.state().app.session.journal.len();
    let undo = undo_len(&h);
    let mods = options_only();
    let at = chip(&h, "Port Fill");
    click_holding(&mut h, at, mods);
    assert_eq!(selected_swatches(&h.state().app), ["Port Fill"]);
    assert!(!crate::list_select::naming(&h.ctx), "select-by-name is not armed");
    assert!(h.state().app.ui.dialog.is_none());
    wait(&mut h);
    event(&mut h, Event::ModifiersChanged(mods));
    for pressed in [true, false, true, false] {
        event(&mut h, Event::PointerButton { pos: at, button: PointerButton::Primary, pressed, modifiers: mods });
    }
    event(&mut h, Event::ModifiersChanged(Modifiers::NONE));
    steps(&mut h, 2);
    assert_eq!(h.state().app.ui.dialog.as_ref().map(|d| d.id.as_str()), Some("swatchOptions"));
    assert!(calls(&h, journal, "object.fill").is_empty(), "neither gesture applies");
    assert_eq!(undo_len(&h), undo);
}

/// The commands of a drag from `from` to `to` that change the swatch list.
fn list_changes(h: &mut Harness<'_, State>, from: egui::Pos2, to: egui::Pos2) -> Vec<(String, Value)> {
    let journal = h.state().app.session.journal.len();
    drag(h, from, to);
    let changes = ["swatch.move", "swatch.new", "swatch.create", "swatch.duplicate"];
    h.state().app.session.journal[journal..].iter().filter(|(id, _)| changes.contains(&id.as_str())).cloned().collect()
}

/// A row dropped between or onto rows of its own list moves there in one `swatch.move` and is not taken as a dropped
/// colour. Nothing goes ahead of a special swatch, and a special swatch stays.
#[test]
fn installed_row_dragged_in_its_own_list_only_moves() {
    let mut h = harness(app_with_frame(), vec![show as Panel]);
    let undo = undo_len(&h);
    let (cyan, magenta) = ("C=100 M=0 Y=0 K=0", "C=0 M=100 Y=0 K=0");
    let head = |h: &Harness<'_, State>, name: &str| {
        let rect = row(h, name).expect("the row");
        egui::pos2(rect.left() + 10.0, rect.top() + rect.height() * 0.2)
    };
    let (from, to) = (chip(&h, "Port Fill"), head(&h, cyan));
    assert_eq!(list_changes(&mut h, from, to), [("swatch.move".to_owned(), json!({"names": ["Port Fill"], "before": cyan, "group": null}))]);
    assert_eq!(undo_len(&h), undo + 1);
    assert!(row(&h, "Port Fill").unwrap().top() < row(&h, cyan).unwrap().top());
    // The middle of a row is no other target.
    let (from, to) = (chip(&h, "Port Fill"), chip(&h, magenta));
    let changes = list_changes(&mut h, from, to);
    assert!(matches!(changes.as_slice(), [(id, _)] if id == "swatch.move"), "{changes:?}");
    let (from, to) = (chip(&h, "Port Fill"), head(&h, "[Black]"));
    assert!(list_changes(&mut h, from, to).is_empty(), "nothing goes ahead of a special swatch");
    let (from, to) = (chip(&h, "[Black]"), head(&h, "Port Fill"));
    assert!(list_changes(&mut h, from, to).is_empty(), "a special swatch stays");
}

/// A selected row dragged onto New Swatch copies the whole selection in one step; the drop moves nothing.
#[test]
fn installed_rows_dropped_on_new_swatch_are_copied() {
    let mut app = app_with_frame();
    app.run("swatch.create", json!({"name": "Port Two", "color": "#c03060"})).unwrap();
    let mut h = harness(app, vec![show as Panel]);
    for (name, mods) in [("Port Fill", options_only()), ("Port Two", Modifiers::COMMAND)] {
        let at = chip(&h, name);
        click_holding(&mut h, at, mods);
        wait(&mut h);
    }
    let undo = undo_len(&h);
    let (from, to) = (chip(&h, "Port Two"), rect_of(&h, Role::Button, "New Swatch").center());
    assert_eq!(list_changes(&mut h, from, to), [("swatch.duplicate".to_owned(), json!({"names": ["Port Fill", "Port Two"]}))]);
    assert_eq!(undo_len(&h), undo + 1);
    assert_eq!(selected_swatches(&h.state().app), ["Port Fill copy", "Port Two copy"]);
}

/// In the chip sizes a tile applies on a click, and a tile dragged to the start edge of another lands before it.
#[test]
fn installed_tiles_apply_and_reorder() {
    let mut app = app_with_frame();
    app.run("swatches.view", json!({"size": "largeSwatch"})).unwrap();
    let mut h = harness(app, vec![show as Panel]);
    let tile = |h: &Harness<'_, State>, name: &str| {
        h.get_by(|node| matches!(node.role(), Role::ListItem | Role::ListBoxOption) && node.label().is_some_and(|label| names_swatch(&label, name)))
            .rect()
    };
    let cyan = "C=100 M=0 Y=0 K=0";
    let at = tile(&h, "Port Fill").center();
    click_at(&mut h, at);
    let st = h.state().app.session.active().unwrap();
    assert_eq!(st.doc.item(st.selection.items[0]).unwrap().fill.swatch, "Port Fill");
    wait(&mut h);
    let (from, to) = (tile(&h, "Port Fill").center(), tile(&h, cyan));
    let to = egui::pos2(to.left() + to.width() * 0.2, to.center().y);
    assert_eq!(list_changes(&mut h, from, to), [("swatch.move".to_owned(), json!({"names": ["Port Fill"], "before": cyan, "group": null}))]);
}
