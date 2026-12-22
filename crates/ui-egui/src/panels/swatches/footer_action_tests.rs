use craft_ui_widgets::runtime::inspect::{Element, Recorded};
use egui::vec2;
use egui::{Event, Key, Modifiers, PointerButton};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use serde_json::Value;
use serde_json::json;
use std::sync::Arc;

use super::list::picked_swatch;
use super::{names_swatch, show};
use crate::DesignApp;

struct State {
    app: DesignApp,
    recorded: Option<Arc<Recorded>>,
}

fn app_with_swatches() -> DesignApp {
    let mut app = DesignApp::new(designcraft_engine::Session::new(), crate::Services::default());
    app.run("file.new", json!({})).unwrap();
    app.run("frame.create", json!({"rect": [72, 72, 300, 300], "content": "unassigned"})).unwrap();
    app.run("swatch.create", json!({"name": "Port Fill", "color": "#108080"})).unwrap();
    app.run("swatch.create", json!({"name": "Port Stroke", "color": "#c03060"})).unwrap();
    app
}

fn harness(mut app: DesignApp) -> Harness<'static, State> {
    let ctx = egui::Context::default();
    crate::theme::install_fonts(&ctx, "");
    app.install_framework(&ctx);
    app.raw_input_hook(&ctx, &mut egui::RawInput::default());
    let mut h = Harness::builder().with_context(ctx).with_size(vec2(360.0, 900.0)).build_ui_state(
        |ui, state: &mut State| {
            let region = ui.scope_id();
            let (_, recorded) = craft_ui_widgets::runtime::inspect::record(ui, region, |ui| show(&mut state.app, ui));
            if recorded.is_some() {
                state.recorded = recorded;
            }
        },
        State { app, recorded: None },
    );
    h.input_mut().max_texture_side = Some(8192);
    steps(&mut h, 3);
    h
}

fn steps(h: &mut Harness<'_, State>, count: usize) {
    for _ in 0..count {
        let mut raw = std::mem::take(h.input_mut());
        let ctx = h.ctx.clone();
        h.state_mut().app.raw_input_hook(&ctx, &mut raw);
        *h.input_mut() = raw;
        h.step();
    }
}

fn event(h: &mut Harness<'_, State>, event: Event) {
    h.input_mut().events.push(event);
    steps(h, 1);
}

fn key(h: &mut Harness<'_, State>, key: Key) {
    for pressed in [true, false] {
        event(h, Event::Key { key, physical_key: None, pressed, repeat: false, modifiers: Modifiers::NONE });
    }
    steps(h, 2);
}

fn click_at(h: &mut Harness<'_, State>, pos: egui::Pos2) {
    event(h, Event::PointerMoved(pos));
    for pressed in [true, false] {
        event(h, Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE });
    }
    steps(h, 2);
}

fn toolbar(h: &Harness<'_, State>, label: &str) -> Element {
    let name = crate::i18n::tr(&h.state().app.ui.language, label);
    let found: Vec<_> = h
        .state()
        .recorded
        .as_ref()
        .unwrap()
        .elements
        .iter()
        .filter(|element| element.component == "IconButton" && element.facts.as_ref().is_some_and(|facts| facts.name.as_deref() == Some(name)))
        .cloned()
        .collect();
    assert_eq!(found.len(), 1, "one actual compact IconButton named {name}");
    found[0].clone()
}

fn click_toolbar(h: &mut Harness<'_, State>, label: &str) {
    let target = toolbar(h, label);
    let rect = h.state().recorded.as_ref().unwrap().hits.iter().find(|hit| hit.owner == target.id).map_or(target.rect, |hit| hit.rect);
    click_at(h, rect.center());
}

fn pick_row(h: &mut Harness<'_, State>, name: &str) {
    let rect = h.get_by(|node| node.label().is_some_and(|label| names_swatch(&label, name))).rect();
    // The chip is part of the real row; choosing it cannot start the name's slow-click rename.
    click_at(h, egui::pos2(rect.left() + 10.0, rect.center().y));
    assert_eq!(picked(h).as_deref(), Some(name));
}

/// Selects a row alone (Shift+Alt+Cmd) or beside those selected (Cmd), without applying its swatch, so nothing uses it.
fn select_row(h: &mut Harness<'_, State>, name: &str, add: bool) {
    let rect = h.get_by(|node| node.label().is_some_and(|label| names_swatch(&label, name))).rect();
    let pos = egui::pos2(rect.left() + 10.0, rect.center().y);
    let modifiers = if add { Modifiers::COMMAND } else { Modifiers::COMMAND | Modifiers::SHIFT | Modifiers::ALT };
    event(h, Event::ModifiersChanged(modifiers));
    event(h, Event::PointerMoved(pos));
    for pressed in [true, false] {
        event(h, Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers });
    }
    event(h, Event::ModifiersChanged(Modifiers::NONE));
    steps(h, 2);
    assert_eq!(picked(h).as_deref(), Some(name));
}

fn picked(h: &Harness<'_, State>) -> Option<String> {
    picked_swatch(&h.state().app)
}

fn tab_to(h: &mut Harness<'_, State>, label: &str) {
    let name = crate::i18n::tr(&h.state().app.ui.language, label).to_owned();
    let native = h.state().recorded.as_ref().unwrap().elements.iter().filter(|element| element.stop.is_some()).count();
    let fields = h.query_all_by(|node| matches!(node.role(), egui::accesskit::Role::TextInput | egui::accesskit::Role::ComboBox)).count();
    for _ in 0..=native + fields {
        if h.query_by(|node| node.role() == egui::accesskit::Role::Button && node.label().as_deref() == Some(name.as_str()))
            .is_some_and(|node| node.is_focused())
        {
            return;
        }
        key(h, Key::Tab);
    }
    panic!("natural Tab did not reach {name} in one current control cycle");
}

fn calls(h: &Harness<'_, State>, from: usize, command: &str) -> Vec<Value> {
    h.state().app.session.journal[from..].iter().filter(|(id, _)| id == command).map(|(_, params)| params.clone()).collect()
}

fn undo_len(h: &Harness<'_, State>) -> usize {
    h.state().app.session.active().unwrap().history.undo.len()
}

fn undo_once(h: &mut Harness<'_, State>) {
    h.state_mut().app.run("edit.undo", json!({})).unwrap();
    steps(h, 2);
}

#[test]
fn installed_new_swatch_with_no_row_selected_uses_the_fill_or_stroke_in_one_undo_without_replay() {
    let mut app = app_with_swatches();
    app.run("object.fill", json!({"swatch": "Port Fill"})).unwrap();
    app.run("object.stroke", json!({"swatch": "Port Stroke"})).unwrap();
    let mut h = harness(app);
    assert!(picked(&h).is_none());
    let before = h.state().app.session.active().unwrap().doc.swatches.clone();
    let undo = undo_len(&h);
    let journal = h.state().app.session.journal.len();
    click_toolbar(&mut h, "New Swatch");
    let doc = &h.state().app.session.active().unwrap().doc;
    assert_eq!(doc.swatch("Port Fill copy").unwrap().value, doc.swatch("Port Fill").unwrap().value);
    assert_eq!(calls(&h, journal, "swatch.new"), [json!({"target": "fill"})]);
    assert_eq!(undo_len(&h), undo + 1);
    assert_eq!(picked(&h).as_deref(), Some("Port Fill copy"), "the new swatch is the selection");
    steps(&mut h, 3);
    assert_eq!(calls(&h, journal, "swatch.new").len(), 1);
    undo_once(&mut h);
    assert_eq!(h.state().app.session.active().unwrap().doc.swatches, before);
    let stroke = h.get_by_label("Stroke").rect();
    click_at(&mut h, stroke.center());
    assert!(h.state().app.ui.stroke_front);
    assert!(picked(&h).is_none(), "Undo took the new swatch and with it the selection");
    let before = h.state().app.session.active().unwrap().doc.swatches.clone();
    let undo = undo_len(&h);
    let journal = h.state().app.session.journal.len();
    tab_to(&mut h, "New Swatch");
    key(&mut h, Key::Enter);
    let doc = &h.state().app.session.active().unwrap().doc;
    assert_eq!(doc.swatch("Port Stroke copy").unwrap().value, doc.swatch("Port Stroke").unwrap().value);
    assert_eq!(calls(&h, journal, "swatch.new"), [json!({"target": "stroke"})]);
    assert_eq!(undo_len(&h), undo + 1);
    undo_once(&mut h);
    assert_eq!(h.state().app.session.active().unwrap().doc.swatches, before);
}

/// With swatch rows selected New Swatch copies them, each after its source, in one undo step; the copies are then the
/// selection. With Alt and Ctrl (Option+Command on macOS) the copy is a spot colour.
#[test]
fn installed_new_swatch_copies_the_selected_rows_and_as_spot_with_alt_and_command() {
    let mut h = harness(app_with_swatches());
    select_row(&mut h, "Port Fill", false);
    select_row(&mut h, "Port Stroke", true);
    let before = h.state().app.session.active().unwrap().doc.swatches.clone();
    let undo = undo_len(&h);
    let journal = h.state().app.session.journal.len();
    click_toolbar(&mut h, "New Swatch");
    assert_eq!(calls(&h, journal, "swatch.duplicate"), [json!({"names": ["Port Fill", "Port Stroke"]})]);
    assert!(calls(&h, journal, "swatch.new").is_empty());
    assert_eq!(undo_len(&h), undo + 1);
    assert_eq!(super::list::selected_swatches(&h.state().app), ["Port Fill copy", "Port Stroke copy"]);
    undo_once(&mut h);
    assert_eq!(h.state().app.session.active().unwrap().doc.swatches, before);
    select_row(&mut h, "Port Fill", false);
    let pos = toolbar(&h, "New Swatch").rect.center();
    let modifiers = Modifiers::COMMAND | Modifiers::ALT;
    event(&mut h, Event::ModifiersChanged(modifiers));
    event(&mut h, Event::PointerMoved(pos));
    for pressed in [true, false] {
        event(&mut h, Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers });
    }
    event(&mut h, Event::ModifiersChanged(Modifiers::NONE));
    let kind = |name: &str| h.state().app.session.active().unwrap().doc.swatch(name).map(|w| w.kind());
    assert_eq!(kind("Port Fill copy"), Some(designcraft_color::SwatchKind::Spot));
    assert_eq!(kind("Port Fill"), Some(designcraft_color::SwatchKind::Process), "the source stays process");
}

/// With no swatch selected, Alt and Ctrl (Option+Command on macOS) on New Swatch open the dialog for a spot colour, which
/// has no name yet.
#[test]
fn installed_new_swatch_with_alt_and_command_and_no_row_selected_asks_for_a_spot_swatch() {
    let mut h = harness(app_with_swatches());
    let undo = undo_len(&h);
    let pos = toolbar(&h, "New Swatch").rect.center();
    let modifiers = Modifiers::COMMAND | Modifiers::ALT;
    event(&mut h, Event::ModifiersChanged(modifiers));
    event(&mut h, Event::PointerMoved(pos));
    for pressed in [true, false] {
        event(&mut h, Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers });
    }
    event(&mut h, Event::ModifiersChanged(Modifiers::NONE));
    let dialog = h.state().app.ui.dialog.as_ref().expect("the dialog opens");
    assert_eq!((dialog.s("colorType").as_str(), dialog.s("swatchName").as_str(), dialog.b("nameWithValue")), ("spot", "", false));
    assert_eq!(undo_len(&h), undo);
}

/// The swatch in front, selected in the panel and used at a tint, becomes a tint swatch instead of a copy.
#[test]
fn installed_new_swatch_with_the_swatch_in_front_selected_at_a_tint_makes_a_tint_swatch() {
    let mut h = harness(app_with_swatches());
    h.state_mut().app.ui.stroke_front = false;
    pick_row(&mut h, "Port Fill");
    super::list::set_tint(&mut h.state_mut().app, 40.0).unwrap();
    steps(&mut h, 3);
    click_toolbar(&mut h, "New Swatch");
    let doc = h.state().app.session.active().unwrap().doc.clone();
    assert!(doc.swatch("Port Fill copy").is_none());
    let made = picked(&h).expect("the new swatch is selected");
    assert_eq!(doc.swatch(&made).unwrap().references(), ["Port Fill"]);
}

#[test]
fn installed_group_is_compact_localized_and_keyboard_creation_is_one_undo() {
    let mut app = app_with_swatches();
    app.ui.language = "de".into();
    let mut h = harness(app);
    let controls: Vec<_> = ["New Color Group", "New Swatch", "Delete Swatch"].iter().map(|label| toolbar(&h, label)).collect();
    for control in &controls {
        assert!(control.rect.width() <= control.rect.height() * 2.0, "localized accessible text is not painted as a wide toolbar label");
        assert!((control.rect.width() - controls[0].rect.width()).abs() < 1.0, "all three remain icon-sized controls");
    }
    let before = h.state().app.session.active().unwrap().doc.color_groups.clone();
    let swatches = h.state().app.session.active().unwrap().doc.swatches.clone();
    let undo = undo_len(&h);
    let journal = h.state().app.session.journal.len();
    tab_to(&mut h, "New Color Group");
    key(&mut h, Key::Space);
    assert_eq!(calls(&h, journal, "swatch.newColorGroup"), [json!({"fromItems": true})], "no row is selected, an object is");
    assert_eq!(h.state().app.session.active().unwrap().doc.color_groups.len(), before.len() + 1);
    assert_eq!(h.state().app.session.active().unwrap().doc.swatches, swatches);
    assert_eq!(undo_len(&h), undo + 1);
    steps(&mut h, 3);
    assert_eq!(calls(&h, journal, "swatch.newColorGroup").len(), 1);
    undo_once(&mut h);
    assert_eq!(h.state().app.session.active().unwrap().doc.color_groups, before);
}

#[test]
fn installed_delete_uses_the_picked_row_and_only_success_clears_it() {
    let mut h = harness(app_with_swatches());
    assert!(toolbar(&h, "Delete Swatch").facts.as_ref().unwrap().disabled);
    let journal = h.state().app.session.journal.len();
    let undo = undo_len(&h);
    click_toolbar(&mut h, "Delete Swatch");
    assert!(calls(&h, journal, "swatch.delete").is_empty());
    assert_eq!(undo_len(&h), undo);
    assert!(picked(&h).is_none());
    select_row(&mut h, "Port Stroke", false);
    let before = h.state().app.session.active().unwrap().doc.swatches.clone();
    let undo = undo_len(&h);
    let journal = h.state().app.session.journal.len();
    assert!(!toolbar(&h, "Delete Swatch").facts.as_ref().unwrap().disabled);
    tab_to(&mut h, "Delete Swatch");
    key(&mut h, Key::Space);
    assert_eq!(calls(&h, journal, "swatch.delete"), [json!({"names": ["Port Stroke"]})]);
    assert!(h.state().app.session.active().unwrap().doc.swatch("Port Stroke").is_none());
    assert!(h.state().app.session.active().unwrap().doc.swatch("Port Fill").is_some());
    assert!(picked(&h).is_none());
    assert!(toolbar(&h, "Delete Swatch").facts.as_ref().unwrap().disabled);
    assert_eq!(undo_len(&h), undo + 1);
    steps(&mut h, 3);
    assert_eq!(calls(&h, journal, "swatch.delete").len(), 1);
    undo_once(&mut h);
    assert_eq!(h.state().app.session.active().unwrap().doc.swatches, before);
    assert!(picked(&h).is_none(), "Undo restores the swatch, not a new Delete intent");
}

#[test]
fn installed_locked_and_absent_picks_stay_gated_and_new_swatch_refusal_is_inert() {
    let mut h = harness(app_with_swatches());
    pick_row(&mut h, "[Black]");
    let doc = h.state().app.session.active().unwrap().doc.clone();
    let undo = undo_len(&h);
    let journal = h.state().app.session.journal.len();
    assert!(toolbar(&h, "Delete Swatch").facts.as_ref().unwrap().disabled);
    click_toolbar(&mut h, "Delete Swatch");
    assert_eq!(picked(&h).as_deref(), Some("[Black]"));
    assert!(calls(&h, journal, "swatch.delete").is_empty());
    assert_eq!(undo_len(&h), undo);
    assert!(Arc::ptr_eq(&h.state().app.session.active().unwrap().doc, &doc));
    pick_row(&mut h, "[None]");
    let doc = h.state().app.session.active().unwrap().doc.clone();
    let undo = undo_len(&h);
    let status = h.state().app.ui.status.clone();
    click_toolbar(&mut h, "New Swatch");
    assert!(calls(&h, journal, "swatch.duplicate").is_empty(), "the real engine refuses copying [None]");
    assert!(Arc::ptr_eq(&h.state().app.session.active().unwrap().doc, &doc));
    assert_eq!(undo_len(&h), undo);
    assert_ne!(h.state().app.ui.status, status, "the original app.run error still reaches the status bar");
    assert!(h.state().app.ui.status.contains("[None]"));
    assert_eq!(picked(&h).as_deref(), Some("[None]"));
    pick_row(&mut h, "Port Fill");
    h.state_mut().app.run("swatch.delete", json!({"name": "Port Fill", "unnamed": true})).unwrap();
    steps(&mut h, 2);
    let journal = h.state().app.session.journal.len();
    let undo = undo_len(&h);
    assert!(toolbar(&h, "Delete Swatch").facts.as_ref().unwrap().disabled);
    click_toolbar(&mut h, "Delete Swatch");
    assert!(calls(&h, journal, "swatch.delete").is_empty());
    assert_eq!(undo_len(&h), undo);
    assert!(picked(&h).is_none(), "a swatch deleted elsewhere leaves the selection");
}

#[test]
fn installed_held_footer_actions_cannot_cross_documents_with_identically_named_swatches() {
    let mut app = app_with_swatches();
    app.run("file.new", json!({})).unwrap();
    app.run("frame.create", json!({"rect": [72, 72, 300, 300], "content": "unassigned"})).unwrap();
    app.run("swatch.create", json!({"name": "Port Fill", "color": "#cc0088"})).unwrap();
    app.session.set_active(0);
    let mut h = harness(app);
    pick_row(&mut h, "Port Fill");
    for (label, command) in [("Delete Swatch", "swatch.delete"), ("New Swatch", "swatch.duplicate"), ("New Color Group", "swatch.newColorGroup")] {
        h.state_mut().app.session.set_active(0);
        steps(&mut h, 2);
        let journal = h.state().app.session.journal.len();
        let original = h.state().app.session.documents()[0].doc.clone();
        let target = toolbar(&h, label);
        let pos = target.rect.center();
        event(&mut h, Event::PointerMoved(pos));
        event(&mut h, Event::PointerButton { pos, button: PointerButton::Primary, pressed: true, modifiers: Modifiers::NONE });
        h.state_mut().app.session.set_active(1);
        steps(&mut h, 2);
        assert_ne!(toolbar(&h, label).id, target.id);
        let next = h.state().app.session.active().unwrap().doc.clone();
        let undo = undo_len(&h);
        event(&mut h, Event::PointerButton { pos, button: PointerButton::Primary, pressed: false, modifiers: Modifiers::NONE });
        steps(&mut h, 2);
        assert!(calls(&h, journal, command).is_empty(), "a previous document's press cannot invoke {command}");
        assert!(Arc::ptr_eq(&h.state().app.session.documents()[0].doc, &original));
        assert!(Arc::ptr_eq(&h.state().app.session.active().unwrap().doc, &next));
        assert_eq!(undo_len(&h), undo);
    }
    // The pick belongs to document one: document two's same-named swatch is not selected, so Delete Swatch there
    // deletes nothing in either document.
    let original = h.state().app.session.documents()[0].doc.clone();
    let next = h.state().app.session.active().unwrap().doc.clone();
    let journal = h.state().app.session.journal.len();
    assert!(picked(&h).is_none());
    assert!(toolbar(&h, "Delete Swatch").facts.as_ref().unwrap().disabled);
    click_toolbar(&mut h, "Delete Swatch");
    assert!(calls(&h, journal, "swatch.delete").is_empty());
    assert!(Arc::ptr_eq(&h.state().app.session.active().unwrap().doc, &next));
    assert!(Arc::ptr_eq(&h.state().app.session.documents()[0].doc, &original));
}

#[test]
fn installed_delete_press_cannot_retarget_to_a_different_picked_swatch() {
    let mut h = harness(app_with_swatches());
    pick_row(&mut h, "Port Fill");
    let target = toolbar(&h, "Delete Swatch");
    let pos = target.rect.center();
    event(&mut h, Event::PointerMoved(pos));
    event(&mut h, Event::PointerButton { pos, button: PointerButton::Primary, pressed: true, modifiers: Modifiers::NONE });
    // A legal external command changes the picked swatch's name while the real pointer is held.
    h.state_mut().app.run("swatch.options", json!({"name": "Port Fill", "to": "Renamed Fill"})).unwrap();
    steps(&mut h, 2);
    assert!(toolbar(&h, "Delete Swatch").facts.as_ref().unwrap().disabled);
    let journal = h.state().app.session.journal.len();
    let undo = undo_len(&h);
    event(&mut h, Event::PointerButton { pos, button: PointerButton::Primary, pressed: false, modifiers: Modifiers::NONE });
    steps(&mut h, 2);
    assert!(calls(&h, journal, "swatch.delete").is_empty());
    assert_eq!(undo_len(&h), undo);
    assert!(picked(&h).is_none(), "a row renamed elsewhere leaves the selection");
    assert!(h.state().app.session.active().unwrap().doc.swatch("Renamed Fill").is_some());
    assert!(h.state().app.session.active().unwrap().doc.swatch("Port Stroke").is_some());
}

/// With no document open a default swatch picked in the list stays picked from frame to frame, so the footer acts on it.
#[test]
fn a_default_swatch_picked_with_no_document_open_is_deleted_by_the_footer() {
    let mut h = harness(DesignApp::new(designcraft_engine::Session::new(), crate::Services::default()));
    let defaults = |h: &Harness<'_, State>| h.state().app.session.prefs.new_document_swatches().into_iter().map(|w| w.name).collect::<Vec<_>>();
    let before = defaults(&h);
    let name = before.last().unwrap().clone();
    let rect = h.get_by(|node| node.label().is_some_and(|label| names_swatch(&label, &name))).rect();
    click_at(&mut h, egui::pos2(rect.left() + 10.0, rect.center().y));
    // What every frame of the app starts with.
    let ctx = h.ctx.clone();
    h.state_mut().app.logic(&ctx);
    steps(&mut h, 2);
    click_toolbar(&mut h, "Delete Swatch");
    assert_eq!(defaults(&h), before[..before.len() - 1]);
}
