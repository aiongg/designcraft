//! Snippets in the window: saved, waiting in the place cursor, and dragged out.

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

use designcraft_doc::ItemId;
use egui::{Key, Modifiers, PointerButton};
use egui_kittest::Harness;

use super::*;
use crate::Services;

/// What a file drag was given: the file, its bytes then, and the call that ends it.
type Carried = Option<(PathBuf, Vec<u8>, Box<dyn FnOnce()>)>;

fn window(app: DesignApp) -> Harness<'static, DesignApp> {
    let mut h = crate::test_window::builder::<DesignApp>().with_size(vec2(1440.0, 900.0)).with_step_dt(0.25).build_ui_state(
        |ui, app: &mut DesignApp| {
            let ctx = ui.ctx().clone();
            app.logic(&ctx);
            app.ui(ui);
        },
        app,
    );
    h.run_steps(4);
    h
}

/// A document of two filled rectangles, both selected.
fn two_objects() -> DesignApp {
    let mut app = DesignApp::new(designcraft_engine::Session::new(), Services::default());
    app.run("file.new", json!({})).unwrap();
    for rect in [[100, 100, 200, 180], [220, 150, 260, 200]] {
        app.run("frame.create", json!({"rect": rect})).unwrap();
        app.run("object.fill", json!({"swatch": "[Black]"})).unwrap();
    }
    app.run("edit.selectAll", json!({})).unwrap();
    app
}

fn screen_of(app: &DesignApp, x: f64, y: f64) -> Pos2 {
    let layout = app.session.active().unwrap().canvas_layout();
    Xf::new(app.canvas_rect.unwrap(), app.view().unwrap()).to_screen(layout.to_canvas(SpreadRef::Doc(0), Point::new(x, y)))
}

/// The box around the selected objects.
fn selected(app: &DesignApp) -> DRect {
    let st = app.session.active().unwrap();
    st.selection.items.iter().map(|id| st.doc.item(*id).unwrap().bounds()).reduce(|a, b| a.union(b)).unwrap()
}

fn near(a: Point, b: Point) -> bool {
    (a - b).hypot() < 1.0
}

/// A click and Enter place the waiting snippets, Alt the other way for that one, and the status line says before each
/// what it will do, with the key too. The preference stays.
#[test]
fn alt_places_one_snippet_the_other_way() {
    let mut app = two_objects();
    let home = selected(&app).origin();
    let file = json!({"base64": app.run("snippet.export", json!({})).unwrap()["base64"], "name": "part.idms"});
    app.run("place.load", json!({"files": [file.clone(), file.clone(), file.clone(), file]})).unwrap();
    let mut h = window(app);
    let click = |h: &mut Harness<'_, DesignApp>, at: Pos2, modifiers: Modifiers| {
        for pressed in [true, false] {
            h.event(egui::Event::PointerButton { pos: at, button: PointerButton::Primary, pressed, modifiers });
            h.step();
        }
    };
    let at = screen_of(h.state(), 300.0, 320.0);
    h.hover_at(at);
    h.step();
    assert!(h.state().ui.status.contains("place at cursor"), "{}", h.state().ui.status);
    h.event(egui::Event::ModifiersChanged(Modifiers::ALT));
    h.step();
    assert!(h.state().ui.status.contains("original location"), "{}", h.state().ui.status);
    click(&mut h, at, Modifiers::ALT);
    assert!(near(selected(h.state()).origin(), home));
    assert!(h.state().ui.status.contains("part.idms: 2 "), "{}", h.state().ui.status);
    h.event(egui::Event::ModifiersChanged(Modifiers::NONE));
    h.step();
    click(&mut h, at, Modifiers::NONE);
    assert!(near(selected(h.state()).origin(), Point::new(300.0, 320.0)));

    let corner = drop_point(h.state(), h.state().canvas_rect.map(|r| r.min)).unwrap().1;
    h.key_press_modifiers(Modifiers::ALT, Key::Enter);
    h.step();
    assert!(near(selected(h.state()).origin(), home));
    h.key_press(Key::Enter);
    h.step();
    assert!(near(selected(h.state()).origin(), corner), "{:?} is not {corner:?}", selected(h.state()));
    let app = h.state();
    assert!(app.session.loaded.is_none() && app.session.tool_id() == "selection" && !app.session.prefs.snippet_import_original_location);
}

/// Export Selection as Snippet saves the file under the first object's name, with the extension after a name with a dot.
#[test]
fn the_menu_saves_the_selection_as_a_snippet_file() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = two_objects();
    app.services.write = Some(Box::new(|path, bytes| std::fs::write(path, bytes).map_err(|e| e.to_string())));
    let first = app.session.active().unwrap().selection.items[0];
    app.session
        .edit(|d, _| {
            d.item_mut(first).unwrap().name = "Logo 1/2".into();
            Ok(())
        })
        .unwrap();
    let before = app.session.active().unwrap().doc.clone();
    let suggested = Rc::new(RefCell::new(String::new()));
    let (seen, answer) = (suggested.clone(), dir.path().join("Logo v1.2"));
    app.answer_dialogs(move |request| {
        if let craft_dialogs::Request::File(dialog) = request {
            *seen.borrow_mut() = dialog.file_name.clone().unwrap_or_default();
        }
        craft_dialogs::Answer::Saved { path: answer.clone(), filter: None }
    });
    crate::menus::activate(&mut app, "snippet.export", &serde_json::Value::Null);
    app.settle_dialogs();
    assert_eq!(*suggested.borrow(), "Logo 1-2.idms");
    let r = app.run("snippet.place", json!({"path": dir.path().join("Logo v1.2.idms")})).unwrap();
    assert_eq!(r["items"], 2);
    app.run("edit.undo", json!({})).unwrap();
    assert_eq!(before.spreads, app.session.active().unwrap().doc.spreads, "saving isn't an edit");
    app.run("edit.deselectAll", json!({})).unwrap();
    assert!(!crate::menus::enabled(&app, "snippet.export"));
}

/// Presses on the first object and drags it to `to`, which may lie outside the window.
fn drag(h: &mut Harness<'_, DesignApp>, to: Pos2) {
    let from = screen_of(h.state(), 150.0, 140.0);
    h.hover_at(from);
    h.step();
    h.event(egui::Event::PointerButton { pos: from, button: PointerButton::Primary, pressed: true, modifiers: Modifiers::NONE });
    h.step();
    for at in [from + vec2(-20.0, 0.0), to] {
        h.event(egui::Event::PointerMoved(at));
        h.step();
    }
}

/// Past the window's edge the objects go back and the system's drag gets a snippet file of them, which is gone when the
/// drag is over. A drag that can't begin leaves no file and says why.
#[test]
fn objects_dragged_out_become_a_snippet_file() {
    for fails in [false, true] {
        let mut app = two_objects();
        let got: Rc<RefCell<Carried>> = Rc::default();
        let sink = got.clone();
        app.services.begin_file_drag = Some(Box::new(move |path, done| {
            *sink.borrow_mut() = Some((path.to_path_buf(), std::fs::read(path).unwrap(), done));
            if fails { Err("no drag today".into()) } else { Ok(()) }
        }));
        let (before, steps) = (selected(&app), app.session.active().unwrap().history.undo.len());
        let mut h = window(app);
        drag(&mut h, pos2(-40.0, 300.0));
        let (path, bytes, done) = got.borrow_mut().take().expect("the drag began");
        assert_eq!((path.extension().and_then(|e| e.to_str()), path.exists()), (Some("idms"), !fails));
        let app = h.state_mut();
        assert!(near(selected(app).origin(), before.origin()) && app.session.active().unwrap().interaction.is_none());
        assert_eq!(app.session.active().unwrap().history.undo.len(), steps);
        assert_eq!(app.ui.status.contains("no drag today"), fails, "{}", app.ui.status);
        done();
        assert!(!path.exists());
        let placed = app.run("snippet.place", json!({"base64": designcraft_engine::cmd::base64_encode(&bytes), "position": "original"})).unwrap();
        assert_eq!(placed["items"], 2);
        assert!(near(selected(app).origin(), before.origin()));
    }
}

/// Without a file drag of the system the objects go on moving, and the status line says what to use.
#[test]
fn objects_stay_in_the_window_where_the_system_has_no_file_drag() {
    let mut h = window(two_objects());
    let first = h.state().session.active().unwrap().selection.items[0];
    let left = |app: &DesignApp, id: ItemId| app.session.active().unwrap().doc.item(id).unwrap().bounds().x0;
    let before = left(h.state(), first);
    drag(&mut h, pos2(-40.0, 300.0));
    assert!(h.state().ui.status.contains("Export Selection as Snippet"), "{}", h.state().ui.status);
    assert!(h.state().session.active().unwrap().interaction.is_some() && left(h.state(), first) < before);
}
