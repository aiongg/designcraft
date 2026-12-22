//! Spot colours that placed graphics define, in the Swatches panel.

use std::sync::Arc;

use designcraft_doc::{PlacedSpot, SpotColor};
use egui::accesskit::Role;
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT as _, Queryable as _};
use serde_json::json;

use super::framework_panel_tests::{Panel, State, app_with_frame, harness, steps};
use super::{names_swatch, show};
use crate::DesignApp;
use crate::dialogs::spots_replaced;

/// Places a graphic whose file paints with the spot ink `name`.
pub(crate) fn place_ink(app: &mut DesignApp, name: &str, cmyk: [f32; 4]) {
    let png = designcraft_render::Rendered { width: 4, height: 4, pixels: vec![200; 4 * 4 * 4] }.to_png();
    app.run("file.place", json!({"base64": designcraft_engine::cmd::base64_encode(&png), "name": "ink.png", "x": 100, "y": 100})).unwrap();
    set_inks(app, &[PlacedSpot { name: name.to_owned(), color: SpotColor::Cmyk(cmyk) }]);
}

/// Every graphic's file now paints with `inks`.
fn set_inks(app: &mut DesignApp, inks: &[PlacedSpot]) {
    app.session
        .edit(|doc, _| {
            for asset in doc.assets.values_mut() {
                Arc::make_mut(asset).spots = inks.to_vec();
            }
            Ok(())
        })
        .unwrap();
}

/// The accessible name and description of the row of swatch `name`.
fn said(h: &Harness<'_, State>, name: &str) -> (String, String) {
    let row = h.get_by(|node| node.role() == Role::TreeItem && node.label().is_some_and(|label| names_swatch(&label, name)));
    (row.accesskit_node().label().unwrap_or_default(), row.accesskit_node().description().unwrap_or_default())
}

/// The rows of a spot swatch and of a tint of it say how the ink is mixed, without a hover, and that a graphic defines it
/// while one does.
#[test]
fn spot_rows_describe_their_ink() {
    let _settings = designcraft_engine::colormgmt::lock_settings();
    let mut app = app_with_frame();
    place_ink(&mut app, "Brand Gold", [0.0, 0.3, 1.0, 0.0]);
    app.run("swatch.options", json!({"name": "Brand Gold", "varnish": true})).unwrap();
    app.run("swatch.create", json!({"name": "Soft Gold", "base": "Brand Gold", "tint": 0.4})).unwrap();
    let mut h = harness(app, vec![show as Panel]);
    let (label, gold) = said(&h, "Brand Gold");
    assert!(label.contains("Cannot be edited"), "{label}");
    assert!(gold.contains("Spot, C=0 M=30 Y=100 K=0, Varnish, From a placed graphic"), "{gold}");
    let (_, tint) = said(&h, "Soft Gold");
    assert!(tint.contains("Spot, 40% of C=0 M=30 Y=100 K=0"), "{tint}");
    let (_, process) = said(&h, "Port Fill");
    assert!(!process.contains("C="), "a process swatch has no formula line: {process}");

    set_inks(&mut h.state_mut().app, &[]);
    steps(&mut h, 2);
    let (label, gold) = said(&h, "Brand Gold");
    assert!(!label.contains("Cannot be edited") && !gold.contains("From a placed graphic"), "an ordinary swatch again: {label}; {gold}");
    assert!(gold.contains("Spot, C=0 M=30 Y=100 K=0"), "{gold}");
}

/// A swatch that took a graphic's colour is named in an alert of its own, not in the import's warnings.
#[test]
fn a_replaced_swatch_has_one_alert() {
    let mut app = app_with_frame();
    app.run("swatch.create", json!({"name": "Gold", "color": {"c": 0, "m": 30, "y": 100, "k": 0}, "spot": true})).unwrap();
    place_ink(&mut app, "Gold", [0.0, 0.2, 0.6, 0.0]);
    app.run("prefs.set", json!({"placedSpotsReplace": true})).unwrap();
    let done = app.run("swatch.addPlacedSpots", json!({})).unwrap();
    app.show_warnings("Import Warnings", "ink.png", &done);
    assert!(app.ui.dialog.is_none(), "no import warning is left: {done}");
    app.show_queued_open_dialog();
    let alert = app.ui.dialog.take().unwrap();
    assert!(alert.id == spots_replaced::ID && alert.s("status").contains("Gold"), "{alert:?}");
    app.show_queued_open_dialog();
    assert!(app.ui.dialog.is_none());
}
