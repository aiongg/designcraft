use super::super::graphic_import::option_tests::tiff;
use super::super::table_layout_kit as kit;
use super::*;
use designcraft_doc::{ClippingKind, ClippingPath};
use designcraft_engine::cmd::base64_encode;
use egui::accesskit::Role;
use egui_kittest::Harness;

/// 40 × 40: a dark square of 20 × 20 on white.
fn on_white() -> Vec<u8> {
    let dark = |i: usize| (10..30).contains(&(i % 40)) && (10..30).contains(&(i / 40));
    let pixels = (0..40 * 40).flat_map(|i| if dark(i) { [20, 20, 40, 255] } else { [255; 4] }).collect();
    designcraft_render::Rendered { width: 40, height: 40, pixels }.to_png()
}

fn place(app: &mut DesignApp, bytes: &[u8]) -> u64 {
    let placed = app.run("file.place", json!({"base64": base64_encode(bytes), "name": "a", "x": 0, "y": 0, "clip": "none"})).unwrap();
    placed["id"].as_u64().unwrap()
}

fn clip(h: &Harness<'_, DesignApp>, id: u64) -> Option<ClippingPath> {
    h.state().session.doc().unwrap().doc.item(ItemId(id)).unwrap().graphic().unwrap().clip.as_deref().cloned()
}

/// Has the first point of the clip of `id` moved, as Direct Selection does.
fn edit_by_hand(app: &mut DesignApp, id: u64) {
    app.run("path.moveAnchors", json!({"id": id, "anchors": [[0, 0]], "dx": -3, "dy": -3, "clip": true})).unwrap();
}

fn click(h: &mut Harness<'_, DesignApp>, button: &str) {
    kit::click(h, &[Role::Button], button, 0);
}

/// The page follows the dialog while Preview is on; Cancel leaves the document and its history as they were, and OK makes
/// one step of it all, on the fine grid. The dialog opens again with what was chosen.
#[test]
fn the_page_shows_the_clip_until_cancel_or_ok() {
    let mut app = kit::app(1, false);
    let id = place(&mut app, &on_white());
    kit::open(&mut app, "app.clippingPath");
    let mut h = kit::harness(app);
    let steps = kit::undo_steps(&h);
    kit::pick(&mut h, "Type", "Detect Edges");
    kit::steps(&mut h, 4);
    let previewed = clip(&h, id).expect("shown on the page");
    assert!(!previewed.use_high_resolution && kit::draft(&h).fields["_anchors"] == json!(previewed.path.anchor_count()));
    click(&mut h, "Cancel");
    assert_eq!((clip(&h, id), kit::undo_steps(&h)), (None, steps));

    kit::reopen(&mut h, "app.clippingPath");
    kit::pick(&mut h, "Type", "Detect Edges");
    kit::type_and_commit(&mut h, "Threshold", 0, "40");
    kit::steps(&mut h, 4);
    click(&mut h, "OK");
    let made = clip(&h, id).unwrap();
    assert_eq!((made.kind, made.threshold, made.use_high_resolution), (ClippingKind::DetectEdges, 40.0, true));
    assert_eq!(kit::undo_steps(&h), steps + 1);
    kit::reopen(&mut h, "app.clippingPath");
    let d = kit::draft(&h);
    assert_eq!((d.s("type"), d.n("threshold")), ("edges".to_string(), Some(40.0)));
    assert!(params(d).unwrap().is_none(), "nothing is changed yet");
}

/// The Path menu starts with the path the file marks and the chosen one is what OK clips to; a picture without paths has
/// the menu off, and OK says why nothing came of it.
#[test]
fn the_path_menu_offers_what_the_file_has() {
    let mut app = kit::app(1, false);
    let (with, without) = (place(&mut app, &tiff(true)), place(&mut app, &on_white()));
    app.run("selection.set", json!({"ids": [with]})).unwrap();
    kit::open(&mut app, "app.clippingPath");
    let mut h = kit::harness(app);
    assert!(kit::disabled(&h, kit::FIELD, "Path", 0), "the type isn't Saved Path");
    kit::pick(&mut h, "Type", "Saved Path");
    assert!(!kit::disabled(&h, kit::FIELD, "Path", 0) && kit::disabled(&h, kit::FIELD, "Threshold", 0));
    click(&mut h, "OK");
    let made = clip(&h, with).unwrap();
    assert_eq!((made.kind, made.source_name.as_str()), (ClippingKind::PhotoshopPath, "Box"));

    h.state_mut().run("selection.set", json!({"ids": [without]})).unwrap();
    kit::reopen(&mut h, "app.clippingPath");
    kit::pick(&mut h, "Type", "Saved Path");
    assert!(kit::disabled(&h, kit::FIELD, "Path", 0) && kit::shows(&h, NO_PATHS));
    click(&mut h, "OK");
    assert!(clip(&h, without).is_none() && kit::draft(&h).s("status").contains("no saved path"));
}

/// A path edited by hand has only Invert to change. Another type asks before the edit goes, and Reset makes the path anew
/// without asking.
#[test]
fn an_edited_path_is_replaced_after_a_question_or_by_reset() {
    let mut app = kit::app(1, false);
    let id = place(&mut app, &on_white());
    app.run("object.clippingPath", json!({"type": "edges"})).unwrap();
    edit_by_hand(&mut app, id);
    kit::open(&mut app, "app.clippingPath");
    let mut h = kit::harness(app);
    let edited = clip(&h, id).unwrap();
    assert_eq!(kit::draft(&h).s("type"), EDITED);
    assert!(kit::disabled(&h, kit::FIELD, "Threshold", 0) && !kit::disabled(&h, &[Role::CheckBox], "Invert", 0));
    kit::pick(&mut h, "Type", "Detect Edges");
    click(&mut h, "OK");
    assert!(kit::shows(&h, REPLACE_EDITS));
    assert_eq!(clip(&h, id).unwrap(), edited, "not before the answer");
    click(&mut h, "Cancel");
    assert_eq!(clip(&h, id).unwrap(), edited);

    kit::reopen(&mut h, "app.clippingPath");
    kit::pick(&mut h, "Type", "Detect Edges");
    click(&mut h, "OK");
    click(&mut h, "Replace");
    assert_eq!(clip(&h, id).unwrap().kind, ClippingKind::DetectEdges);

    edit_by_hand(h.state_mut(), id);
    kit::reopen(&mut h, "app.clippingPath");
    click(&mut h, "Reset to Generated Path");
    click(&mut h, "OK");
    assert_eq!(clip(&h, id).unwrap().kind, ClippingKind::DetectEdges);
    assert!(h.state().ui.dialog.is_none());
}

/// For several graphics the fields that differ are unset, and OK changes in each only what was changed in the dialog.
#[test]
fn several_graphics_change_only_in_what_was_edited() {
    let mut app = kit::app(1, false);
    let ids = [(); 3].map(|()| place(&mut app, &on_white()));
    app.run("object.clippingPath", json!({"ids": [ids[0]], "type": "edges", "threshold": 60, "tolerance": 1})).unwrap();
    app.run("object.clippingPath", json!({"ids": [ids[1]], "type": "edges", "threshold": 90, "tolerance": 1})).unwrap();
    app.run("selection.set", json!({"ids": ids})).unwrap();
    kit::open(&mut app, "app.clippingPath");
    let d = app.ui.dialog.as_ref().unwrap();
    assert_eq!((value(d, "type"), value(d, "threshold"), value(d, "tolerance")), (Value::Null, Value::Null, json!(1.0)));
    let mut h = kit::harness(app);
    kit::type_and_commit(&mut h, "Tolerance", 0, "4");
    click(&mut h, "OK");
    let options = |id| clip(&h, id).map(|clip| (clip.threshold, clip.tolerance));
    assert_eq!(ids.map(options), [Some((60.0, 4.0)), Some((90.0, 4.0)), None]);
}
