//! The notes about inks in Export PDF and Print, driven as a user drives the dialogs.

use designcraft_color::cms::SRGB;
use egui::accesskit::Role;
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT as _, Queryable as _};
use serde_json::{Value, json};

use super::super::table_layout_kit as kit;
use crate::DesignApp;

const CHECK: &[Role] = &[Role::CheckBox];
const SIMULATE: &str = "Simulate Overprint";

/// A document whose only object is a rectangle in `swatch` with a drop shadow, and the object's id. "Brand Gold" is a
/// spot color.
fn app(swatch: &str) -> (DesignApp, Value) {
    let mut app = kit::app(1, false);
    app.run("swatch.create", json!({"name": "Brand Gold", "color": {"c": 0, "m": 20, "y": 60, "k": 10}, "spot": true})).unwrap();
    let id = app.run("frame.create", json!({"rect": [50, 50, 150, 150]})).unwrap()["id"].clone();
    app.run("object.fill", json!({"swatch": swatch, "ids": [id]})).unwrap();
    app.run("object.effects", json!({"ids": [id], "effects": {"dropShadow": {"on": true}}})).unwrap();
    (app, id)
}

/// Whether a text of the dialog has `part` in it.
fn says(h: &Harness<'_, DesignApp>, part: &str) -> bool {
    let has = |text: Option<String>| text.is_some_and(|text| text.contains(part));
    h.query_all(egui_kittest::kittest::By::new()).any(|node| {
        let node = node.accesskit_node();
        node.role() == Role::Label && (has(node.label()) || has(node.value()))
    })
}

const NOTE: &str = "1 object combines transparency with spot colors";

/// The note stands while spots reach the file, and goes with its cause: an sRGB file has no spot inks, and neither has an
/// object without its shadow. Simulate Overprint opens with the sRGB destination, says what it does, and is sent only
/// while the other settings allow it.
#[test]
fn export_pdf_notes_follow_the_settings_and_the_document() {
    let (mut app, id) = app("Brand Gold");
    crate::dialogs::open_pdf_export(&mut app);
    let set = |app: &mut DesignApp, key: &str, value: &str| {
        app.ui.dialog.as_mut().unwrap().fields.insert(key.into(), json!(value));
    };
    set(&mut app, "section", "output");
    let mut h = kit::harness(app);
    assert!(says(&h, NOTE));
    assert!(kit::disabled(&h, CHECK, SIMULATE, 0) && says(&h, "sRGB destination"), "ruled out, with the reason");

    set(h.state_mut(), "colorConversion", "destination");
    set(h.state_mut(), "destination", SRGB);
    kit::steps(&mut h, 3);
    assert!(!says(&h, NOTE), "every spot is converted");
    kit::click(&mut h, CHECK, SIMULATE, 0);
    kit::steps(&mut h, 3);
    assert!(says(&h, "Pages are written as pictures") && says(&h, "Brand Gold"), "it names the spots that print as process");
    let sent = |h: &Harness<'_, DesignApp>| crate::dialogs::pdf_export::model::pdf_export_params(kit::draft(h))["simulateOverprint"] == true;
    assert!(sent(&h));
    set(h.state_mut(), "colorConversion", "none");
    kit::steps(&mut h, 3);
    assert!(kit::disabled(&h, CHECK, SIMULATE, 0) && !sent(&h) && says(&h, NOTE), "the spots are back");

    h.state_mut().run("object.effects", json!({"ids": [id], "effects": {"dropShadow": {"on": false}}})).unwrap();
    kit::steps(&mut h, 3);
    assert!(!says(&h, NOTE), "the cause is gone");
}

/// Print's Output section says how the Paper swatch prints until its button makes the pages bitmaps.
#[test]
fn print_notes_go_when_the_pages_are_bitmaps() {
    let (mut app, _) = app("[Paper]");
    crate::dialogs::open_print(&mut app);
    app.ui.dialog.as_mut().unwrap().fields.insert("section".into(), json!("output"));
    let mut h = kit::harness(app);
    let paper = designcraft_engine::cmd::PAPER_NOTE;
    assert!(says(&h, paper) && !says(&h, NOTE));
    kit::click(&mut h, &[Role::Button], "Print as Bitmap", 0);
    kit::steps(&mut h, 3);
    assert!(kit::draft(&h).b("asBitmap") && !says(&h, paper));
}

/// A note that comes, grows or goes is read out; one that stays as it was is not.
#[test]
fn changes_of_the_notes_are_read_out() {
    let notes = |spot_objects, paper| super::InkNotes { spot_objects, paper };
    let said = |before, after| super::change("en", before, after).unwrap_or_default();
    let (none, spots, paper) = (notes(0, false), notes(2, false), notes(0, true));
    assert_eq!(said(spots, spots), "");
    assert!(said(none, spots).contains("2 objects") && said(notes(1, false), spots).contains("2 objects"));
    assert!(said(none, paper).contains("Paper swatch"));
    for (before, after) in [(spots, none), (paper, none), (notes(2, true), spots)] {
        assert_eq!(said(before, after), super::REMOVED);
    }
}
