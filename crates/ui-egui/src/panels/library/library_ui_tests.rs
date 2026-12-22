//! The Library panel in a window of its own: the real panel and its dialogs, pointer and keys.

use egui::accesskit::Role;
use egui::{Event, Id, Key, Modifiers, PointerButton, Ui, UiBuilder, pos2, vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use serde_json::{Value, json};

use super::*;
use crate::app::file_dialogs::testing::answer_with;
use crate::dialogs::table_layout_kit::{self as kit, drag_with, key, panel_harness, steps};

const BUTTON: &[Role] = &[Role::Button];

type Window = Harness<'static, DesignApp>;

/// A document with a text frame "Logo" and a rectangle, nothing selected, and the ids of both.
fn app() -> (DesignApp, [Value; 2]) {
    let mut app = DesignApp::new_for_panel_tests(designcraft_engine::Session::new(), crate::Services::default());
    app.ui.language = "en".to_owned();
    app.run("file.new", json!({"pages": 2, "facingPages": false})).unwrap();
    app.canvas_rect = Some(egui::Rect::from_min_size(egui::Pos2::ZERO, vec2(1400.0, 900.0)));
    app.answer_dialogs(answer_with(None));
    let text = app.run("frame.create", json!({"rect": [72, 72, 172, 122], "content": "text", "text": "Logo", "caret": false})).unwrap()["id"].clone();
    let shape = app.run("frame.create", json!({"rect": [200, 72, 240, 122]})).unwrap()["id"].clone();
    app.run("selection.set", json!({"ids": []})).unwrap();
    (app, [text, shape])
}

/// A library in memory with an item for each name: the text frame and the rectangle in turn.
fn library(app: &mut DesignApp, objects: &[Value; 2], names: &[&str]) -> u32 {
    let library = app.run("library.new", json!({})).unwrap()["library"].as_u64().unwrap() as u32;
    for (i, name) in names.iter().enumerate() {
        app.run("selection.set", json!({"ids": [objects[i % 2]]})).unwrap();
        app.run("library.add", json!({"name": name})).unwrap();
    }
    app.run("selection.set", json!({"ids": []})).unwrap();
    library
}

fn window(app: DesignApp) -> Window {
    panel_harness(app, vec2(460.0, 700.0), |app, ui| {
        show(app, ui);
        crate::dialogs::show(app, ui.ctx());
    })
}

/// How a window draws the panel: as usual, in a disabled scope, or only in a sizing pass of egui.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Scope {
    #[default]
    Live,
    Disabled,
    Sizing,
}

/// Draws `panel` in the scope [`set_scope`] chose.
fn scoped(ui: &mut Ui, panel: impl FnOnce(&mut Ui)) {
    let scope = ui.data(|d| d.get_temp::<Scope>(Id::unique("library-test-scope"))).unwrap_or_default();
    let builder = if scope == Scope::Sizing { UiBuilder::new().sizing_pass() } else { UiBuilder::new() };
    ui.scope_builder(builder, |ui| ui.add_enabled_ui(scope != Scope::Disabled, panel));
}

fn set_scope(h: &mut Window, scope: Scope) {
    h.ctx.data_mut(|d| d.insert_temp(Id::unique("library-test-scope"), scope));
    steps(h, 2);
}

/// [`window`] with the panel in a scope of its own.
fn scoped_window(app: DesignApp) -> Window {
    panel_harness(app, vec2(460.0, 700.0), |app, ui| {
        scoped(ui, |ui| show(app, ui));
        crate::dialogs::show(app, ui.ctx());
    })
}

/// The dock with the Library panel in front, whose header has the Library Panel Menu.
fn dock_window(mut app: DesignApp) -> Window {
    app.run("window.panel.activate", json!({"panel": "library"})).unwrap();
    let mut h = panel_harness(app, vec2(1280.0, 800.0), |app, ui| scoped(ui, |ui| crate::panel_docking::show(app, ui)));
    steps(&mut h, 6);
    h
}

/// The middle of the button called `name`.
fn button(h: &Window, name: &str) -> egui::Pos2 {
    h.get_by_role_and_label(Role::Button, name).rect().center()
}

/// Presses Tab until the button called `name` has the focus.
fn tab_to(h: &mut Window, name: &str) {
    for _ in 0..60 {
        if h.get_by_role_and_label(Role::Button, name).accesskit_node().is_focused() {
            return;
        }
        key(h, Key::Tab, Modifiers::NONE);
    }
    panic!("Tab doesn't reach {name}");
}

fn names(app: &DesignApp, library: u32) -> Vec<String> {
    app.session.libraries.get(library).unwrap().items.iter().map(|item| item.name.clone()).collect()
}

fn selected(app: &DesignApp, library: u32) -> Vec<String> {
    let ids = app.ui.lists.library.keys_of(Some(super::key(library)));
    let items = &app.session.libraries.get(library).unwrap().items;
    ids.iter().filter_map(|id| items.iter().find(|item| item.id == *id)).map(|item| item.name.clone()).collect()
}

/// The middle of the item, tab or button whose name starts with `name`.
fn at(h: &Window, name: &str) -> egui::Pos2 {
    h.query_all_by_label_contains(name).next().unwrap_or_else(|| panic!("nothing is called {name}")).rect().center()
}

fn click(h: &mut Window, name: &str) {
    let at = at(h, name);
    kit::click_at(h, at);
    steps(h, 2);
}

/// Presses the button called `name`, disabled or not.
fn press(h: &mut Window, name: &str) {
    let at = h.get_by_role_and_label(Role::Button, name).rect().center();
    kit::click_at(h, at);
    steps(h, 2);
}

fn disabled(h: &Window, name: &str) -> bool {
    h.get_by_role_and_label(Role::Button, name).accesskit_node().is_disabled()
}

/// The commands run since `from`.
fn ran(h: &Window, from: usize) -> Vec<String> {
    h.state().session.journal[from..].iter().map(|(id, _)| id.clone()).collect()
}

/// Two items of one name are two items: Enter places the one that is selected, once, and a double click asks about it.
#[test]
fn enter_places_the_selected_item_once_and_a_double_click_opens_its_information() {
    let (mut app, objects) = app();
    let lib = library(&mut app, &objects, &["Same", "Same"]);
    let mut h = window(app);
    let second = h.query_all_by_label_contains("Same, Geometry").next().unwrap().rect().center();
    let id = h.state().session.libraries.get(lib).unwrap().items[1].id.clone();
    let document = std::sync::Arc::clone(&h.state().session.active().unwrap().doc);
    let undo = h.state().session.active().unwrap().history.undo.len();
    let before = h.state().session.journal.len();
    kit::click_at(&mut h, second);
    steps(&mut h, 2);
    assert_eq!(selected(h.state(), lib).len(), 1);
    assert!(ran(&h, before).is_empty(), "a click only selects");
    key(&mut h, Key::Enter, Modifiers::NONE);
    steps(&mut h, 4);
    assert_eq!(ran(&h, before), ["library.place"], "and idle frames place no second copy");
    assert_eq!(h.state().session.journal[before].1["items"], json!([id]));
    let st = h.state().session.active().unwrap();
    assert_eq!(st.history.undo.len(), undo + 1);
    assert_eq!(st.doc.spreads[0].items.len(), document.spreads[0].items.len() + 1);
    assert_eq!(st.doc.item(st.selection.items[0]).unwrap().bounds().x0, 200.0, "where the rectangle was");
    h.state_mut().run("edit.undo", json!({})).unwrap();
    assert_eq!(h.state().session.active().unwrap().doc.as_ref(), document.as_ref());

    kit::click_at(&mut h, second);
    kit::click_at(&mut h, second);
    steps(&mut h, 2);
    let d = h.state().ui.dialog.as_ref().expect("the information opens");
    assert_eq!((d.id.as_str(), d.s("type").as_str()), (crate::dialogs::library_forms::INFORMATION, "geometry"));
}

/// New Library Item needs a document and objects. The keyboard reaches it and the conveyor's Clear, and each runs once.
#[test]
fn the_footer_adds_the_selection_once_and_only_when_there_is_one() {
    for document in [false, true] {
        let mut app = DesignApp::new_for_panel_tests(designcraft_engine::Session::new(), crate::Services::default());
        app.ui.language = "en".to_owned();
        if document {
            app.run("file.new", json!({})).unwrap();
        }
        app.run("library.new", json!({})).unwrap();
        let mut h = window(app);
        assert!(disabled(&h, "New Library Item"), "document: {document}");
        let before = h.state().session.journal.len();
        press(&mut h, "New Library Item");
        assert!(ran(&h, before).is_empty(), "document: {document}");
        assert!(h.state().session.libraries.front().unwrap().items.is_empty());
    }
    let (mut app, objects) = app();
    let lib = library(&mut app, &objects, &["First"]);
    app.run("conveyor.collect", json!({"ids": [objects[0]]})).unwrap();
    app.run("selection.set", json!({"ids": []})).unwrap();
    let mut h = window(app);
    let before = h.state().session.journal.len();
    tab_to(&mut h, "Clear");
    assert!(ran(&h, before).is_empty(), "Tab only moves the focus");
    key(&mut h, Key::Space, Modifiers::NONE);
    steps(&mut h, 4);
    assert_eq!(ran(&h, before), ["conveyor.clear"]);
    assert!(h.state().session.conveyor.is_empty());

    h.state_mut().run("selection.set", json!({"ids": [objects[1]]})).unwrap();
    steps(&mut h, 2);
    assert!(!disabled(&h, "New Library Item"));
    let before = h.state().session.journal.len();
    tab_to(&mut h, "New Library Item");
    key(&mut h, Key::Enter, Modifiers::NONE);
    steps(&mut h, 5);
    assert_eq!(ran(&h, before), ["library.add"]);
    assert_eq!(names(h.state(), lib).len(), 2);
    assert_eq!(selected(h.state(), lib), names(h.state(), lib)[1..]);
}

/// What was removed is the item selected, not another of its name; it is no edit of the document and happens once.
#[test]
fn deleting_takes_the_selected_one_of_two_items_of_a_name() {
    let (mut app, objects) = app();
    let lib = library(&mut app, &objects, &["Same", "Same"]);
    let mut h = window(app);
    let first = h.state().session.libraries.get(lib).unwrap().items[0].id.clone();
    let undo = h.state().session.active().unwrap().history.undo.len();
    let before = h.state().session.journal.len();
    click(&mut h, "Same, Geometry");
    press(&mut h, "Delete Library Item");
    steps(&mut h, 2);
    assert!(ran(&h, before).is_empty(), "it asks first");
    kit::click(&mut h, BUTTON, "Delete", 0);
    steps(&mut h, 5);
    assert_eq!(ran(&h, before), ["library.remove"]);
    let library = h.state().session.libraries.get(lib).unwrap();
    assert_eq!(library.items.iter().map(|item| &item.id).collect::<Vec<_>>(), [&first]);
    assert!(library.path.is_none(), "nothing gave it a file");
    assert_eq!(h.state().session.active().unwrap().history.undo.len(), undo);
}

/// In a disabled panel and in a sizing pass of egui no button and no key of the items runs anything. Drawn as usual again,
/// the panel hasn't kept a press for later, and one press adds one item.
#[test]
fn a_disabled_panel_and_a_sizing_pass_run_nothing() {
    let (mut app, objects) = app();
    let lib = library(&mut app, &objects, &["Logo", "Box"]);
    app.run("conveyor.collect", json!({"ids": [objects[0]]})).unwrap();
    app.run("selection.set", json!({"ids": [objects[1]]})).unwrap();
    let mut h = scoped_window(app);
    click(&mut h, "Box, ");
    let before = h.state().session.journal.len();
    let buttons = ["Clear", "Library Item Information", "Show Library Subset", "New Library Item", "Delete Library Item"];
    for scope in [Scope::Disabled, Scope::Sizing] {
        for name in buttons {
            assert!(!disabled(&h, name), "{name} can run");
            let at = button(&h, name);
            tab_to(&mut h, name);
            set_scope(&mut h, scope);
            if scope == Scope::Disabled {
                assert!(disabled(&h, name), "{name} is disabled with its panel");
            }
            key(&mut h, Key::Enter, Modifiers::NONE);
            kit::click_at(&mut h, at);
            set_scope(&mut h, Scope::Live);
            steps(&mut h, 2);
            assert!(ran(&h, before).is_empty() && h.state().ui.dialog.is_none(), "{name}, {scope:?}: {:?}", ran(&h, before));
        }
        for pressed in [Key::Enter, Key::Delete] {
            click(&mut h, "Box, ");
            set_scope(&mut h, scope);
            key(&mut h, pressed, Modifiers::NONE);
            set_scope(&mut h, Scope::Live);
            steps(&mut h, 2);
            assert!(ran(&h, before).is_empty() && h.state().ui.dialog.is_none(), "{pressed:?}, {scope:?}: {:?}", ran(&h, before));
        }
    }
    assert_eq!((names(h.state(), lib).len(), h.state().session.conveyor.len()), (2, 1));
    press(&mut h, "New Library Item");
    steps(&mut h, 4);
    assert_eq!(ran(&h, before), ["library.add"]);
}

/// Items let go over a tab once the panel is disabled stay where they are.
#[test]
fn a_disabled_panel_takes_no_drop() {
    let (mut app, objects) = app();
    let dir = tempfile::tempdir().unwrap();
    let other = dir.path().join("extra.dclib").to_string_lossy().into_owned();
    let other = app.run("library.new", json!({"path": other})).unwrap()["library"].as_u64().unwrap() as u32;
    library(&mut app, &objects, &["One", "Two"]);
    let mut h = scoped_window(app);
    let (from, to) = (at(&h, "Two, "), at(&h, "extra"));
    let press = |pos, pressed| Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
    kit::event(&mut h, Event::PointerMoved(from));
    kit::event(&mut h, press(from, true));
    for step in 1..=8 {
        kit::event(&mut h, Event::PointerMoved(from.lerp(to, step as f32 / 8.0)));
    }
    set_scope(&mut h, Scope::Disabled);
    kit::event(&mut h, press(to, false));
    steps(&mut h, 2);
    set_scope(&mut h, Scope::Live);
    assert!(names(h.state(), other).is_empty());
}

/// The rows of the Library Panel Menu that ask for a file ask once and change nothing when no file is chosen or the dialog
/// can't be shown. The menu's button opens nothing in a disabled dock or a sizing pass, and neither runs a row.
#[test]
fn the_panel_menu_asks_for_files_once_and_runs_nothing_when_it_is_disabled() {
    const MENU: &str = "Library Panel Menu";
    let (mut app, objects) = app();
    library(&mut app, &objects, &["Logo"]);
    let library = app.session.execute("library.json", &json!({})).unwrap();
    let document = std::sync::Arc::clone(&app.session.active().unwrap().doc);
    let mut h = dock_window(app);
    let before = h.state().session.journal.len();
    let opener = button(&h, MENU);
    let row = |h: &Window, name: &str| h.query_by_role_and_label(Role::MenuItem, name).map(|row| row.rect().center());
    for scope in [Scope::Disabled, Scope::Sizing] {
        set_scope(&mut h, scope);
        kit::click_at(&mut h, opener);
        set_scope(&mut h, Scope::Live);
        steps(&mut h, 4);
        assert!(row(&h, "New Library…").is_none(), "{scope:?}: the menu stays closed");

        kit::click_at(&mut h, opener);
        steps(&mut h, 6);
        let at = row(&h, "New Library…").expect("the menu is open");
        set_scope(&mut h, scope);
        kit::click_at(&mut h, at);
        assert_eq!(h.state().file_dialogs.queued(), 0, "{scope:?}: no file is asked for");
        set_scope(&mut h, Scope::Live);
        steps(&mut h, 4);
        assert_eq!(h.state().file_dialogs.queued(), 0, "{scope:?}: nor afterwards");
        if row(&h, "New Library…").is_some() {
            key(&mut h, Key::Escape, Modifiers::NONE);
            steps(&mut h, 10);
        }
    }
    for shown in [true, false] {
        if !shown {
            h.state_mut().answer_dialogs(|_| craft_dialogs::Answer::Unavailable("fixture unavailable".to_owned()));
        }
        for name in ["New Library…", "Open Library…"] {
            kit::click_at(&mut h, opener);
            steps(&mut h, 6);
            let at = row(&h, name).unwrap_or_else(|| panic!("no row {name}"));
            kit::click_at(&mut h, at);
            assert_eq!(h.state().file_dialogs.queued(), 1, "{name} asks once");
            h.state_mut().settle_dialogs();
            assert!(!h.state().file_dialogs_pending());
            assert_eq!(h.state().ui.status.contains("fixture unavailable"), !shown, "{name}: {}", h.state().ui.status);
            h.state_mut().ui.status.clear();
            steps(&mut h, 10);
        }
    }
    assert!(ran(&h, before).is_empty());
    assert_eq!(h.state_mut().session.execute("library.json", &json!({})).unwrap(), library);
    assert_eq!(h.state().session.active().unwrap().doc.as_ref(), document.as_ref());
}

/// Deleting can't be undone: the question has the focus on Cancel, and Enter, the key most likely pressed, keeps the items.
#[test]
fn the_delete_key_asks_first_and_enter_keeps_the_items() {
    let (mut app, objects) = app();
    let lib = library(&mut app, &objects, &["One", "Two", "Three"]);
    let mut h = window(app);
    click(&mut h, "Two, ");
    key(&mut h, Key::Delete, Modifiers::NONE);
    steps(&mut h, 3);
    assert!(h.query_by_label("Delete 1 item from Untitled Library?").is_some());
    assert!(h.get_by_role_and_label(Role::Button, "Cancel").accesskit_node().is_focused());
    key(&mut h, Key::Enter, Modifiers::NONE);
    steps(&mut h, 2);
    assert!(h.state().ui.dialog.is_none());
    assert_eq!(names(h.state(), lib).len(), 3);
    h.state_mut().run("library.confirmDelete", json!({})).unwrap();
    steps(&mut h, 3);
    kit::click(&mut h, BUTTON, "Delete", 0);
    steps(&mut h, 2);
    assert_eq!(names(h.state(), lib), ["One", "Three"]);
    assert!(selected(h.state(), lib).is_empty());
}

/// A drag onto another tab copies; with Alt it moves. The library in front stays in front.
#[test]
fn items_dropped_on_a_tab_are_copied_and_with_alt_moved() {
    for alt in [false, true] {
        let (mut app, objects) = app();
        let dir = tempfile::tempdir().unwrap();
        let other = dir.path().join("extra.dclib").to_string_lossy().into_owned();
        let other = app.run("library.new", json!({"path": other})).unwrap()["library"].as_u64().unwrap() as u32;
        let lib = library(&mut app, &objects, &["One", "Two"]);
        let mut h = window(app);
        let (from, to) = (at(&h, "Two, "), at(&h, "extra"));
        drag_with(&mut h, from, to, if alt { Modifiers::ALT } else { Modifiers::NONE });
        steps(&mut h, 4);
        assert_eq!(names(h.state(), other), ["Two"], "alt: {alt}");
        assert_eq!(names(h.state(), lib).len(), if alt { 1 } else { 2 }, "alt: {alt}");
        assert_eq!(h.state().session.libraries.front().unwrap().handle, lib);
    }
}

/// One library has a selection at a time, and an item a search hides isn't selected any more.
#[test]
fn a_selection_is_in_one_library_and_only_in_what_shows() {
    let (mut app, objects) = app();
    let first = library(&mut app, &objects, &["Logo", "Box", "Logo 2"]);
    let second = library(&mut app, &objects, &["Other"]);
    let mut h = window(app);
    h.state_mut().run("library.activate", json!({"library": first})).unwrap();
    steps(&mut h, 2);
    click(&mut h, "Logo, ");
    key(&mut h, Key::A, Modifiers::COMMAND);
    steps(&mut h, 2);
    assert_eq!(selected(h.state(), first).len(), 3);
    let filter = json!({"rows": [{"category": "name", "value": "logo"}]});
    let shown = h.state_mut().run("library.showSubset", json!({"filter": filter})).unwrap();
    assert_eq!((&shown["shown"], &shown["total"]), (&json!(2), &json!(3)));
    steps(&mut h, 2);
    assert!(h.query_by_label("2 of 3 items").is_some());
    assert_eq!(selected(h.state(), first), ["Logo", "Logo 2"]);
    h.state_mut().run("library.setView", json!({"view": "list"})).unwrap();
    h.state_mut().run("library.setSort", json!({"sort": "newest"})).unwrap();
    steps(&mut h, 2);
    assert_eq!(selected(h.state(), first).len(), 2, "a view and an order keep the selection");
    h.state_mut().run("library.activate", json!({"library": second})).unwrap();
    steps(&mut h, 2);
    click(&mut h, "Other, ");
    assert!(selected(h.state(), first).is_empty());
    let report = ui_commands::report(h.state());
    assert_eq!(report["libraries"][0]["subset"], json!({"shown": 2, "total": 3}));
    assert_eq!(report["libraries"][1]["selected"].as_array().unwrap().len(), 1);
}

/// A date that can't be read keeps the search from being run and says why; the dialog applies what was entered.
#[test]
fn a_subset_with_a_bad_date_cant_be_applied() {
    let (mut app, objects) = app();
    let lib = library(&mut app, &objects, &["Logo", "Box"]);
    app.run("library.showSubset", json!({})).unwrap();
    assert_eq!(app.ui.dialog.as_ref().map(|d| d.id.as_str()), Some(crate::dialogs::library_forms::SUBSET));
    let row = |category: &str, value: &str| json!({"category": category, "include": true, "value": value, "type": "geometry"});
    let mut h = window(app);
    for (value, bad) in [("2026-13-40", true), ("1970-01-01", false)] {
        h.state_mut().ui.dialog.as_mut().unwrap().fields.insert("rows".into(), json!([row("created", value)]));
        steps(&mut h, 2);
        assert_eq!(disabled(&h, "OK"), bad, "{value}");
    }
    h.state_mut().ui.dialog.as_mut().unwrap().fields.insert("rows".into(), json!([row("type", "")]));
    steps(&mut h, 2);
    kit::click(&mut h, BUTTON, "OK", 0);
    steps(&mut h, 3);
    let library = h.state().session.libraries.get(lib).unwrap();
    let filters = &h.state().ui.library_tabs.get(lib).unwrap().filters;
    let shown = library.shown(filters, Default::default());
    assert_eq!(shown, [1], "the rectangle");
}

/// With Alt the information comes first: OK adds what was entered, and nothing is added once other objects are selected.
#[test]
fn a_new_items_information_is_asked_for_and_belongs_to_the_objects_it_was_asked_for() {
    let (mut app, objects) = app();
    let lib = library(&mut app, &objects, &[]);
    app.run("selection.set", json!({"ids": objects})).unwrap();
    for other in [false, true] {
        run::add_selection(&mut app, lib, true).unwrap();
        let d = app.ui.dialog.as_mut().unwrap();
        assert_eq!((d.s("name"), d.s("type")), ("2 objects".to_owned(), "mixed".to_owned()));
        d.fields.insert("name".into(), json!("Pair"));
        if other {
            app.run("selection.set", json!({"ids": [objects[0]]})).unwrap();
        }
        assert_eq!(crate::dialogs::confirm(&mut app).is_err(), other);
        assert_eq!(names(&app, lib), ["Pair"]);
    }
}

/// Objects let go over the panel become an item, and the document is as if they had never been moved.
#[test]
fn moved_objects_let_go_over_the_panel_are_added_and_go_back() {
    use designcraft_tools::{Mods, PointerEvent, PointerKind};
    let (mut app, objects) = app();
    let lib = library(&mut app, &objects, &[]);
    app.run("window.panel.activate", json!({"panel": "library"})).unwrap();
    app.run("selection.set", json!({"ids": [objects[0]]})).unwrap();
    app.run("tool.select", json!({"tool": "selection"})).unwrap();
    let ctx = egui::Context::default();
    let panel = egui::Rect::from_min_size(pos2(1000.0, 0.0), vec2(300.0, 600.0));
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, vec2(1400.0, 900.0));
    ctx.run_ui(egui::RawInput { screen_rect: Some(screen), ..Default::default() }, |ui| {
        targets::remember(ui.ctx(), ui.layer_id(), panel, Vec::new());
    })
    .drop_without_applying_deltas();
    let before = std::sync::Arc::clone(&app.session.active().unwrap().doc);
    let steps = app.session.active().unwrap().history.undo.len();
    let view = app.view_info();
    let canvas = app.session.active().unwrap().canvas_layout().slots[0].xf;
    for (kind, x) in [(PointerKind::Down, 120.0), (PointerKind::Drag, 160.0), (PointerKind::Drag, 200.0)] {
        let pos = canvas * designcraft_geom::Point::new(x, 100.0);
        app.session.pointer(&PointerEvent { kind, pos, mods: Mods::default(), clicks: 1 }, view).unwrap();
    }
    assert!(crate::canvas::moving_objects(&app), "the frame is being moved");
    assert!(!targets::add_moved(&mut app, &ctx, pos2(500.0, 100.0)), "off the panel the move goes on");
    assert!(targets::add_moved(&mut app, &ctx, pos2(1100.0, 100.0)));
    assert_eq!(names(&app, lib).len(), 1);
    let st = app.session.active().unwrap();
    let frame = designcraft_doc::ItemId(objects[0].as_u64().unwrap());
    assert_eq!(st.history.undo.len(), steps);
    assert_eq!(st.doc.item(frame), before.item(frame));
}

/// What is dropped on the canvas lands with its middle where it was let go, on the spread under the pointer.
#[test]
fn a_dropped_item_lands_in_the_middle_of_the_pointer() {
    let (mut app, objects) = app();
    let lib = library(&mut app, &objects, &["Logo", "Box"]);
    let items: Vec<String> = app.session.libraries.get(lib).unwrap().items.iter().map(|item| item.id.clone()).collect();
    let bounds = app.run("library.bounds", json!({"items": items})).unwrap();
    let size = (bounds["width"].as_f64().unwrap(), bounds["height"].as_f64().unwrap());
    run::place_dropped(&mut app, &LibraryDrag { library: lib, items }, &json!(1), (300.0, 400.0), size);
    let st = app.session.active().unwrap();
    let all = st.selection.items.iter().map(|id| st.doc.item(*id).unwrap().bounds()).reduce(|a, b| a.union(b)).unwrap();
    assert_eq!((all.center().x.round(), all.center().y.round()), (300.0, 400.0));
    assert_eq!(st.doc.find(st.selection.items[0]).unwrap().spread, designcraft_doc::SpreadRef::Doc(1));
}

/// Every way to open a file leads a library to the Library panel; a second time its tab comes to the front.
#[test]
fn a_library_file_opens_in_the_library_panel_however_it_is_opened() {
    type Open = fn(&mut DesignApp, &str);
    let ways: [(&str, Open); 4] = [
        ("File › Open", |app, path| {
            let _ = app.run("app.openDialog", json!({"path": path}));
        }),
        ("drop", |app, path| {
            let _ = app.open_dropped(path);
        }),
        ("Open With", |app, path| {
            app.open_documents_later([path.to_string()]);
            app.open_os_documents();
        }),
        ("delivered", |app, path| {
            let request = crate::ImportRequest { purpose: "drop".into(), ..Default::default() };
            let file = crate::ImportedFile { request, name: "Brand.DCLIB".into(), bytes: std::fs::read(path).unwrap() };
            assert!(take_delivered(app, &file));
        }),
    ];
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("Brand.DCLIB").to_string_lossy().into_owned();
    for (way, open) in ways {
        let mut app = DesignApp::new(designcraft_engine::Session::new(), crate::Services::default());
        app.run("library.new", json!({"path": path})).unwrap();
        app.run("library.close", json!({})).unwrap();
        open(&mut app, &path);
        assert!(app.ui.dialog.is_none(), "{way}: no alert");
        assert_eq!(app.session.libraries.front().map(|library| library.name()).as_deref(), Some("Brand"), "{way}");
        assert!(app.session.documents().is_empty(), "{way}: no document opened");
        assert!(app.ui.docking.as_ref().is_some_and(|layout| layout.contains(&"library".into())), "{way}: the panel shows");
        assert_eq!(ui_commands::window_items(&app).len(), 2, "{way}: a separator and its row in the Window menu");
    }
}

/// A library of another application gets the reason, not an attempt to read it as a document.
#[test]
fn a_foreign_library_is_refused_with_its_reason() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("Old.indl");
    std::fs::write(&path, b"any bytes").unwrap();
    let mut app = DesignApp::new(designcraft_engine::Session::new(), crate::Services::default());
    assert!(app.open_path(&path.to_string_lossy()).is_err());
    let alert = app.ui.dialog.as_ref().unwrap();
    assert!(alert.s("message").contains("another application"), "{}", alert.s("message"));
    assert!(app.session.libraries.front().is_none());
}

/// Without a library the panel offers both ways to one. Each asks once, not while the panel is disabled or only measured,
/// and changes nothing when no file is chosen; a dialog that can't be shown is said in the status line.
#[test]
fn choosers_ask_once_and_change_nothing_without_a_file() {
    let (app, _) = app();
    let mut h = scoped_window(app);
    let before = h.state().session.journal.len();
    for name in ["New Library…", "Open Library…"] {
        for scope in [Scope::Disabled, Scope::Sizing] {
            let at = button(&h, name);
            tab_to(&mut h, name);
            set_scope(&mut h, scope);
            assert!(scope != Scope::Disabled || disabled(&h, name));
            key(&mut h, Key::Enter, Modifiers::NONE);
            kit::click_at(&mut h, at);
            assert_eq!(h.state().file_dialogs.queued(), 0, "{name}, {scope:?}");
            assert!(!h.state().file_dialogs_pending());
            set_scope(&mut h, Scope::Live);
            assert_eq!(h.state().file_dialogs.queued(), 0, "{name} after {scope:?}");
        }
        press(&mut h, name);
        assert_eq!(h.state().file_dialogs.queued(), 1, "{name} asks once");
        h.state_mut().settle_dialogs();
        assert!(!h.state().file_dialogs_pending());
        steps(&mut h, 2);
    }
    h.state_mut().answer_dialogs(|_| craft_dialogs::Answer::Unavailable("fixture unavailable".to_owned()));
    press(&mut h, "Open Library…");
    h.state_mut().settle_dialogs();
    assert!(h.state().ui.status.contains("fixture unavailable"));
    assert!(!h.state().file_dialogs_pending());
    assert!(ran(&h, before).is_empty());
    assert!(h.state().session.libraries.front().is_none());
}

/// A library that is in no file is closed only after a question; one with a file, or an empty one, at once.
#[test]
fn closing_asks_only_when_items_would_be_lost() {
    let (mut app, objects) = app();
    let lib = library(&mut app, &objects, &["Logo"]);
    let empty = library(&mut app, &objects, &[]);
    run::close(&mut app, empty).unwrap();
    assert!(app.ui.dialog.is_none() && app.session.libraries.get(empty).is_none());
    run::close(&mut app, lib).unwrap();
    assert!(app.session.libraries.get(lib).is_some());
    let d = app.ui.dialog.as_mut().expect("it asks");
    assert_eq!(d.id, crate::dialogs::library_forms::CLOSE);
    d.fields.insert("discard".into(), json!(true));
    crate::dialogs::confirm(&mut app).unwrap();
    assert!(app.session.libraries.get(lib).is_none());
}

/// The commands of the window name what is wrong and change nothing then.
#[test]
fn window_commands_refuse_what_they_dont_know() {
    let (mut app, objects) = app();
    assert!(!crate::menus::enabled(&app, "library.setView"), "without a library there is nothing to show");
    let lib = library(&mut app, &objects, &["Logo"]);
    let before = ui_commands::report(&app);
    for (id, params, named) in [
        ("library.setView", json!({"view": "huge"}), "`view`"),
        ("library.setSort", json!({"sort": 3}), "`sort`"),
        ("library.setView", json!({"view": "list", "size": 3}), "`size`"),
        ("library.setView", json!({"view": "list", "library": 99}), "99"),
        ("library.showSubset", json!({"filter": {"rows": [{"category": "size", "value": "3"}]}}), "`category`"),
        ("library.confirmDelete", json!({"items": ["nothing"]}), "nothing"),
    ] {
        let error = app.run(id, params.clone()).expect_err(&params.to_string());
        assert!(error.contains(named), "{id} {params}: {error}");
    }
    assert_eq!(ui_commands::report(&app), before);
    assert!(app.ui.dialog.is_none());
    assert_eq!(app.run("library.setView", json!({"library": lib, "view": "large"})).unwrap()["view"], "large");
}
