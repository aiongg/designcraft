//! Type on a Path Options through the real dialog host, driven with pointer and keyboard.

use designcraft_doc::{ItemId, PathAlign, PathEffect, PathType};
use egui::accesskit::Role;
use egui::{Key, Modifiers};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable as _;
use serde_json::{Value, json};

use super::super::table_layout_kit as kit;
use crate::DesignApp;

/// A line 400 pt long with type on it that has `options`; its id.
fn type_on_line(app: &mut DesignApp, y: f64, options: Value) -> u64 {
    let id = app.run("line.create", json!({"a": [100, y], "b": [500, y]})).unwrap()["id"].as_u64().unwrap();
    app.run("type.onPath", json!({"id": id, "text": "Sixteen letters!"})).unwrap();
    let mut params = options;
    params["id"] = json!(id);
    app.run("type.pathOptions", params).unwrap();
    app.run("selection.set", json!({"ids": [id]})).unwrap();
    id
}

/// The dialog over the selected type of [`type_on_line`].
fn dialog_over(options: Value) -> (Harness<'static, DesignApp>, u64) {
    let mut app = kit::app(1, false);
    let id = type_on_line(&mut app, 300.0, options);
    kit::open(&mut app, "type.pathOptions");
    (kit::harness(app), id)
}

fn options(h: &Harness<'_, DesignApp>, id: u64) -> PathType {
    h.state().session.doc().unwrap().doc.item(ItemId(id)).unwrap().text_frame().unwrap().options.path.clone().unwrap()
}

fn brackets(h: &Harness<'_, DesignApp>) -> (String, String) {
    (kit::draft(h).s("start"), kit::draft(h).s("end"))
}

fn texts(start: &str, end: &str) -> (String, String) {
    (start.to_owned(), end.to_owned())
}

fn focused(h: &Harness<'_, DesignApp>, name: &str) -> bool {
    h.query_all_by_label(name).any(|node| node.is_focused())
}

/// The form opens with the options as they are. Each edit shows on the page without an undo step; Cancel takes them away;
/// OK makes them once, as one step.
#[test]
fn the_form_previews_the_edited_options_and_ok_is_one_step() {
    let (mut h, id) = dialog_over(json!({"start": 40.123, "end": 300, "align": "center", "effect": "skew", "spacing": 3}));
    let (before, steps) = (options(&h, id), kit::undo_steps(&h));
    let d = kit::draft(&h);
    assert_eq!(
        (d.s("effect"), d.s("align"), d.s("toPath"), d.s("spacing"), d.b("flip")),
        ("skew".into(), "center".into(), "center".into(), "3".into(), false)
    );
    assert_eq!(brackets(&h), texts("40.12", "300"));
    assert!(!kit::shows(&h, "Id"));
    for reopened in [false, true] {
        kit::pick(&mut h, "Effect:", "Stair Step");
        kit::type_and_commit(&mut h, "Spacing (pt):", 0, "8");
        let shown = options(&h, id);
        assert_eq!(shown, PathType { effect: PathEffect::StairStep, spacing: 8.0, ..before.clone() }, "only what was edited changes");
        assert_eq!(kit::undo_steps(&h), steps);
        if !reopened {
            kit::click(&mut h, &[Role::Button], "Cancel", 0);
            assert!(h.state().ui.dialog.is_none());
            assert_eq!((options(&h, id), kit::undo_steps(&h)), (before.clone(), steps));
            kit::reopen(&mut h, "type.pathOptions");
            continue;
        }
        kit::click(&mut h, &[Role::Button], "OK", 0);
        assert!(h.state().ui.dialog.is_none());
        assert_eq!((options(&h, id), kit::undo_steps(&h)), (shown.clone(), steps + 1));
        h.state_mut().run("edit.undo", json!({})).unwrap();
        assert_eq!(options(&h, id), before);
        h.state_mut().run("edit.redo", json!({})).unwrap();
        assert_eq!(options(&h, id), shown);
    }
    // Nothing edited, or edited and put back: no step, and the digits the field doesn't show stay.
    kit::reopen(&mut h, "type.pathOptions");
    let (kept, steps) = (options(&h, id), kit::undo_steps(&h));
    kit::click(&mut h, &[Role::CheckBox], "Flip", 0);
    kit::click(&mut h, &[Role::CheckBox], "Flip", 0);
    assert_eq!(options(&h, id), kept);
    kit::click(&mut h, &[Role::Button], "OK", 0);
    assert_eq!((options(&h, id), kit::undo_steps(&h)), (kept, steps));
}

/// Flip shows the brackets measured from the path's other end, an edited one too, and OK gives the type what the fields
/// show, with Preview on or off.
#[test]
fn flip_turns_the_brackets_in_the_fields() {
    for preview in [true, false] {
        let (mut h, id) = dialog_over(json!({"start": 50, "end": 200}));
        if !preview {
            kit::click(&mut h, &[Role::CheckBox], "Preview", 0);
        }
        kit::click(&mut h, &[Role::CheckBox], "Flip", 0);
        assert_eq!(brackets(&h), texts("200", "350"));
        assert_eq!(options(&h, id).flip, preview);
        kit::click(&mut h, &[Role::CheckBox], "Flip", 0);
        assert_eq!(brackets(&h), texts("50", "200"));
        kit::type_and_commit(&mut h, "End (pt):", 0, "250");
        kit::click(&mut h, &[Role::CheckBox], "Flip", 0);
        assert_eq!(brackets(&h), texts("150", "350"));
        kit::click(&mut h, &[Role::Button], "OK", 0);
        let now = options(&h, id);
        assert!(now.flip && (now.start - 150.0).abs() < 0.01 && (now.end.unwrap() - 350.0).abs() < 0.01, "{now:?}");
    }
}

/// A field in which the selected objects differ is blank. One set to what the first object has already goes to the others
/// too; each keeps its own value of those left alone.
#[test]
fn fields_in_which_the_objects_differ_stay_each_objects_own() {
    let mut app = kit::app(1, false);
    let a = type_on_line(&mut app, 300.0, json!({"start": 50, "end": 200, "align": "center", "spacing": 4}));
    let b = type_on_line(&mut app, 400.0, json!({"start": 10, "flip": true, "align": "descender", "spacing": 4}));
    app.run("selection.set", json!({"ids": [a, b]})).unwrap();
    kit::open(&mut app, "type.pathOptions");
    let mut h = kit::harness(app);
    assert!(kit::shows(&h, "Type on a Path Options (2 objects)"));
    let d = kit::draft(&h);
    assert_eq!((d.s("align"), d.s("start"), d.s("spacing")), (String::new(), String::new(), "4".to_owned()));
    assert!(d.fields["flip"].is_null(), "neither on nor off");
    let (first, second, steps) = (options(&h, a), options(&h, b), kit::undo_steps(&h));
    let after = |was: &PathType| PathType { align: PathAlign::Center, ..was.clone() };
    kit::pick(&mut h, "Align:", "Center");
    assert_eq!((options(&h, a), options(&h, b), kit::undo_steps(&h)), (after(&first), after(&second), steps), "the preview");
    kit::click(&mut h, &[Role::Button], "OK", 0);
    assert_eq!((options(&h, a), options(&h, b), kit::undo_steps(&h)), (after(&first), after(&second), steps + 1));
}

/// With the caret in the path of a threaded story the form shows that path's options, not those of the story's first
/// frame.
#[test]
fn the_form_opens_on_the_frame_with_the_caret() {
    let mut app = kit::app(1, false);
    let frame = json!({"rect": [100, 100, 220, 130], "content": "text", "text": "Words flow on. ".repeat(20)});
    let first = app.run("frame.create", frame).unwrap()["id"].as_u64().unwrap();
    let path = app.run("line.create", json!({"a": [100, 300], "b": [500, 300]})).unwrap()["id"].as_u64().unwrap();
    app.run("text.thread", json!({"from": first, "to": path})).unwrap();
    app.run("type.pathOptions", json!({"id": path, "start": 25, "end": 330})).unwrap();
    let at = app.run("type.pathMarks", json!({"id": path})).unwrap()["centrePoint"].clone();
    app.run("text.placeCaret", json!({"frame": path, "point": at})).unwrap();
    kit::open(&mut app, "type.pathOptions");
    let mut h = kit::harness(app);
    assert_eq!(brackets(&h), texts("25", "330"));
    kit::type_and_commit(&mut h, "Start (pt):", 0, "60");
    kit::click(&mut h, &[Role::Button], "OK", 0);
    assert!((options(&h, path).start - 60.0).abs() < 0.01);
}

/// Tab goes through the fields in their order. A field that holds no number, and a refusal, keep the dialog open with the
/// reason; the field has the focus again.
#[test]
fn the_keyboard_goes_through_the_form_and_back_to_a_wrong_field() {
    let (mut h, id) = dialog_over(json!({"start": 50, "end": 200}));
    let before = options(&h, id);
    for name in ["Effect:", "Flip", "Align:", "To Path:", "Spacing (pt):", "Start (pt):", "End (pt):", "Preview"] {
        assert!(focused(&h, name), "{name}");
        kit::key(&mut h, Key::Tab, Modifiers::NONE);
    }
    kit::type_into(&mut h, "Spacing (pt):", 0, "q");
    kit::key(&mut h, Key::Enter, Modifiers::NONE);
    assert!(kit::draft(&h).s("status").contains("Spacing (pt)"), "{}", kit::draft(&h).s("status"));
    assert!(focused(&h, "Spacing (pt):"));
    kit::type_and_commit(&mut h, "Spacing (pt):", 0, "500");
    assert_eq!((kit::draft(&h).s("spacing"), kit::draft(&h).s("status")), ("100".into(), String::new()));
    kit::type_and_commit(&mut h, "Start (pt):", 0, "300");
    assert_eq!(brackets(&h), texts("200", "200"), "the start stops at the end");
    kit::key(&mut h, Key::Escape, Modifiers::NONE);
    assert!(h.state().ui.dialog.is_none());
    assert_eq!(options(&h, id), before);

    h.state_mut().run("object.lock", json!({})).unwrap();
    h.state_mut().run("selection.set", json!({"ids": [id]})).unwrap();
    kit::reopen(&mut h, "type.pathOptions");
    let steps = kit::undo_steps(&h);
    for button in ["Delete Type from Path", "OK"] {
        kit::click(&mut h, &[Role::CheckBox], "Flip", 0);
        kit::click(&mut h, &[Role::Button], button, 0);
        assert_eq!(kit::draft(&h).s("status"), "This object is locked.", "{button}");
        assert_eq!((options(&h, id), kit::undo_steps(&h)), (before.clone(), steps));
        kit::click(&mut h, &[Role::CheckBox], "Flip", 0);
    }
    // Everything is put back, and the refused Delete is not tried again.
    kit::click(&mut h, &[Role::Button], "OK", 0);
    assert!(h.state().ui.dialog.is_none());
}
