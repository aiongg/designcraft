//! Linked content in the window: parents read off the window's thread, and the question before an update.

use egui::accesskit::Role;
use egui::{Event, Key, Modifiers, vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable as _;
use serde_json::{Value, json};

use super::update::Content;
use crate::DesignApp;
use crate::test_window::{self, Window};

fn app() -> DesignApp {
    let mut app = DesignApp::new(designcraft_engine::Session::new(), crate::Services::default());
    app.ui.language = "en".to_owned();
    app.run("file.new", json!({})).unwrap();
    app
}

/// A parent and `count` children linked to it, in one document.
fn linked(app: &mut DesignApp, count: usize) -> (u64, Vec<u64>) {
    let parent = app.run("frame.create", json!({"rect": [10, 10, 60, 40]})).unwrap()["id"].as_u64().unwrap();
    let place =
        |at: usize| app.run("content.placeAndLink", json!({"ids": [parent], "x": 100 + 60 * at, "y": 10})).unwrap()["ids"][0].as_u64().unwrap();
    let children = (0..count).map(place).collect();
    (parent, children)
}

fn opacity(app: &DesignApp, id: u64) -> f64 {
    f64::from(app.session.active().unwrap().doc.item(designcraft_doc::ItemId(id)).unwrap().opacity)
}

fn set_opacity(app: &mut DesignApp, id: u64, opacity: f64) {
    app.run("object.opacity", json!({"ids": [id], "opacity": opacity})).unwrap();
}

/// Steps until the first row's status is `status`; the reader answers from its thread.
fn wait_for(app: &mut DesignApp, ctx: &egui::Context, status: &str) {
    let mut last = Value::Null;
    for _ in 0..400 {
        last = super::rows(app, ctx, false)[0]["status"].clone();
        if last == status {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    panic!("the row stays {last}, not {status}");
}

/// The file of a closed parent is asked on a thread: until it has answered the row is being checked, and a file that isn't
/// there is an answer too.
#[test]
fn a_closed_parent_is_checked_off_the_windows_thread() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = app();
    let parent = app.run("frame.create", json!({"rect": [10, 10, 60, 40]})).unwrap()["id"].as_u64().unwrap();
    app.run("file.saveAs", json!({"path": dir.path().join("a.designcraft")})).unwrap();
    app.run("conveyor.collect", json!({"ids": [parent]})).unwrap();
    app.run("file.new", json!({})).unwrap();
    app.run("file.saveAs", json!({"path": dir.path().join("b.designcraft")})).unwrap();
    app.run("conveyor.place", json!({"x": 100, "y": 100, "link": true})).unwrap();
    app.session.execute("file.close", &json!({"index": 0, "force": true})).unwrap();
    let ctx = egui::Context::default();
    assert_eq!(super::rows(&mut app, &ctx, true)[0]["status"], "checking", "a measuring run starts nothing");
    wait_for(&mut app, &ctx, "ok");
    let shown = super::rows(&mut app, &ctx, false);
    assert!(std::sync::Arc::ptr_eq(&shown, &super::rows(&mut app, &ctx, false)), "the rows stay one allocation");
    std::fs::remove_file(dir.path().join("a.designcraft")).unwrap();
    app.content_links.reader.look_again();
    wait_for(&mut app, &ctx, "missing");
}

/// While the rows wait to be worked out again, as they do in a document that takes long, no link claims to be up to date:
/// the edit may have been to its parent.
#[test]
fn a_link_not_compared_since_the_last_edit_is_being_checked() {
    let mut app = app();
    let (parent, _) = linked(&mut app, 1);
    let ctx = egui::Context::default();
    wait_for(&mut app, &ctx, "ok");
    let slow = |app: &mut DesignApp, took: u64| app.content_links.kept.as_mut().unwrap().took = std::time::Duration::from_secs(took);
    slow(&mut app, 3600);
    set_opacity(&mut app, parent, 0.5);
    let shown = super::rows(&mut app, &ctx, false);
    assert_eq!(shown[0]["status"], "checking");
    assert!(std::sync::Arc::ptr_eq(&shown, &super::rows(&mut app, &ctx, false)), "one allocation while it waits");
    assert_eq!(super::known(&app)[0]["status"], "checking");
    slow(&mut app, 0);
    wait_for(&mut app, &ctx, "modified");
}

#[test]
fn the_question_comes_only_for_edits_that_would_be_lost_and_are_warned_about() {
    let mut app = app();
    let (parent, children) = linked(&mut app, 2);
    let [edited, plain] = children[..] else { panic!() };
    set_opacity(&mut app, edited, 0.25);
    set_opacity(&mut app, parent, 0.5);
    assert!(super::update::update(&mut app, None, &Content::These(vec![plain])).is_some());
    assert!(app.ui.dialog.is_none());

    assert!(super::update::update(&mut app, None, &Content::Changed).is_none(), "it asks");
    assert_eq!(app.ui.dialog.take().map(|d| (d.id, d.fields["count"].clone())), Some((super::update::ID.to_owned(), json!(1))));
    assert!((opacity(&app, edited) - 0.25).abs() < 1e-6, "nothing changes before the answer");

    for options in [json!({"preserve": {"appearance": true}}), json!({"preserve": {"appearance": false}, "warnOnOverwrite": false})] {
        let kept = options["preserve"]["appearance"] == true;
        app.run("content.setOptions", json!({"ids": [edited], "options": options})).unwrap();
        assert!(super::update::update(&mut app, None, &Content::These(vec![edited])).is_some(), "{options}");
        assert!(app.ui.dialog.is_none());
        assert!((opacity(&app, edited) - if kept { 0.25 } else { 0.5 }).abs() < 1e-6);
    }
}

fn press(h: &mut Harness<'static, Window>, key: Key) {
    for pressed in [true, false] {
        h.event(Event::Key { key, physical_key: None, pressed, repeat: false, modifiers: Modifiers::NONE });
        h.run_steps(2);
    }
}

/// Enter is Cancel in the question; Update takes a press of its own.
#[test]
fn enter_cancels_the_question_and_update_replaces_the_edits() {
    let mut app = app();
    let (parent, children) = linked(&mut app, 1);
    set_opacity(&mut app, children[0], 0.25);
    set_opacity(&mut app, parent, 0.5);
    let mut h = test_window::open(app, vec2(1200.0, 800.0));
    for (enter, expected) in [(true, 0.25), (false, 0.5)] {
        super::update::update(&mut h.state_mut().app, None, &Content::Changed);
        h.run_steps(4);
        if enter {
            press(&mut h, Key::Enter);
        } else {
            let at = h.get_by_role_and_label(Role::Button, "Update").rect().center();
            test_window::click_at(&mut h, at);
        }
        let app = &h.state().app;
        assert!(app.ui.dialog.is_none(), "enter: {enter}");
        assert!((opacity(app, children[0]) - expected).abs() < 1e-6, "enter: {enter}");
    }
}
