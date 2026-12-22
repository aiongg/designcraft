//! Mixed ink groups in the Swatches panel, driven by real pointer events.

use egui::pos2;
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable as _;
use serde_json::json;

use super::framework_panel_tests::{Panel, State, app_with_frame, chip, click_at, drag, harness, row, undo_len, wait};
use super::show;
use crate::DesignApp;

/// "Port Fill" on the selected frame; mixed ink group "Tints" of Cyan and the spot colour "Gold" with four swatches; colour
/// group "Kit" with "In One".
fn app() -> DesignApp {
    let mut app = app_with_frame();
    app.run("object.fill", json!({"swatch": "Port Fill"})).unwrap();
    app.run("swatch.create", json!({"name": "Gold", "color": {"c": 0, "m": 30, "y": 90, "k": 0}, "spot": true})).unwrap();
    let inks = json!([
        {"process": "cyan", "initial": 20, "repeat": 1, "increment": 20},
        {"ink": "Gold", "initial": 10, "repeat": 1, "increment": 40},
    ]);
    app.run("swatch.createMixedInkGroup", json!({"name": "Tints", "inks": inks})).unwrap();
    app.run("swatch.create", json!({"name": "In One", "color": "#408020"})).unwrap();
    app.run("swatch.newColorGroup", json!({"name": "Kit", "swatches": ["In One"]})).unwrap();
    app
}

fn fill(h: &Harness<'_, State>) -> String {
    let st = h.state().app.session.active().unwrap();
    st.doc.item(st.selection.items[0]).unwrap().fill.swatch.clone()
}

fn order(h: &Harness<'_, State>) -> Vec<String> {
    h.state().app.session.active().unwrap().doc.swatch_display_order()
}

/// The parent row can be selected and applies nothing, which the status line says; its swatches apply like any other.
#[test]
fn the_parent_of_a_mixed_ink_group_applies_nothing_and_its_swatches_do() {
    let mut h = harness(app(), vec![show as Panel]);
    for name in ["Tints, Mixed ink group, parent, 4 swatches", "Tints Swatch 1, Mixed ink, in group Tints"] {
        assert!(h.query_by_label(name).is_some(), "{name}");
    }
    let undo = undo_len(&h);
    let parent = row(&h, "Tints").unwrap().center();
    click_at(&mut h, parent);
    assert_eq!((fill(&h).as_str(), undo_len(&h)), ("Port Fill", undo));
    assert!(h.state().app.ui.status.contains("can't be applied"), "{}", h.state().app.ui.status);
    wait(&mut h);
    let child = chip(&h, "Tints Swatch 1");
    click_at(&mut h, child);
    assert_eq!(fill(&h), "Tints Swatch 1");
}

/// A swatch of a mixed ink group changes places within its group and goes nowhere else, and a swatch from outside dropped
/// among them goes past the group.
#[test]
fn a_mixed_ink_group_keeps_its_swatches_together_through_drags() {
    let mut h = harness(app(), vec![show as Panel]);
    let head = |h: &Harness<'_, State>, name: &str| {
        let rect = row(h, name).unwrap();
        pos2(rect.left() + 10.0, rect.top() + rect.height() * 0.2)
    };
    let (before, undo) = (order(&h), undo_len(&h));
    for to in [row(&h, "Kit").unwrap().center(), head(&h, "In One"), head(&h, "Port Fill")] {
        let from = chip(&h, "Tints Swatch 1");
        drag(&mut h, from, to);
        assert_eq!((order(&h), undo_len(&h)), (before.clone(), undo));
        assert!(h.state().app.ui.status.contains("stay in the group"), "{}", h.state().app.ui.status);
        h.state_mut().app.ui.status.clear();
        wait(&mut h);
    }

    let children = |h: &Harness<'_, State>| h.state().app.session.active().unwrap().doc.mixed_ink_children("Tints");
    let (from, to) = (chip(&h, "Tints Swatch 4"), head(&h, "Tints Swatch 1"));
    drag(&mut h, from, to);
    let moved = ["Tints Swatch 4", "Tints Swatch 1", "Tints Swatch 2", "Tints Swatch 3"];
    assert_eq!(children(&h), moved);

    wait(&mut h);
    let (from, to) = (chip(&h, "Port Fill"), head(&h, "Tints Swatch 2"));
    drag(&mut h, from, to);
    assert_eq!(children(&h), moved);
    let order = order(&h);
    let at = |name: &str| order.iter().position(|held| held == name).unwrap();
    assert!(at("Port Fill") > at("Tints Swatch 3"), "{order:?}");
}
