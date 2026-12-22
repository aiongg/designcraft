//! The Library panel in a window of its own: the real panel and its dialogs, pointer and keys.

use egui::accesskit::Role;
use egui::{Key, Modifiers, pos2, vec2};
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
    let before = h.state().session.journal.len();
    kit::click_at(&mut h, second);
    steps(&mut h, 2);
    assert_eq!(selected(h.state(), lib).len(), 1);
    assert!(ran(&h, before).is_empty(), "a click only selects");
    key(&mut h, Key::Enter, Modifiers::NONE);
    steps(&mut h, 4);
    assert_eq!(ran(&h, before), ["library.place"]);
    let st = h.state().session.active().unwrap();
    assert_eq!(st.doc.item(st.selection.items[0]).unwrap().bounds().x0, 200.0, "where the rectangle was");

    kit::click_at(&mut h, second);
    kit::click_at(&mut h, second);
    steps(&mut h, 2);
    let d = h.state().ui.dialog.as_ref().expect("the information opens");
    assert_eq!((d.id.as_str(), d.s("type").as_str()), (crate::dialogs::library_forms::INFORMATION, "geometry"));
}

/// New Library Item needs objects, adds them once and selects the new item; the conveyor's Clear still works beside it.
#[test]
fn the_footer_adds_the_selection_once_and_says_why_when_it_cant() {
    let (mut app, objects) = app();
    let lib = library(&mut app, &objects, &[]);
    app.run("conveyor.collect", json!({"ids": [objects[0]]})).unwrap();
    app.run("selection.set", json!({"ids": []})).unwrap();
    let mut h = window(app);
    assert!(disabled(&h, "New Library Item"));
    press(&mut h, "New Library Item");
    assert!(names(h.state(), lib).is_empty());
    h.state_mut().run("selection.set", json!({"ids": [objects[1]]})).unwrap();
    steps(&mut h, 2);
    assert!(!disabled(&h, "New Library Item"));
    let before = h.state().session.journal.len();
    press(&mut h, "New Library Item");
    steps(&mut h, 4);
    assert_eq!(ran(&h, before), ["library.add"]);
    assert_eq!(selected(h.state(), lib), names(h.state(), lib));
    press(&mut h, "Clear");
    assert!(h.state().session.conveyor.is_empty());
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
    assert!(h.query_by_label("Delete 1 items from Untitled Library?").is_some());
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

/// Choosing no file changes nothing; without a library the panel offers both ways to one.
#[test]
fn cancelled_choosers_run_nothing() {
    let (app, _) = app();
    let mut h = window(app);
    let before = h.state().session.journal.len();
    for name in ["New Library…", "Open Library…"] {
        press(&mut h, name);
        assert_eq!(h.state().file_dialogs.queued(), 1, "{name} asks once");
        h.state_mut().settle_dialogs();
        steps(&mut h, 2);
    }
    assert_eq!(h.state().session.journal.len(), before);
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
