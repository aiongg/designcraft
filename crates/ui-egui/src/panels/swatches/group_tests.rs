//! Colour groups in the Swatches panel, driven by real pointer and key events: drags onto and among them, the view that
//! shows only them, and the name edited in place.

use craft_ui_widgets::contract::ReorderMove;
use designcraft_color::{Color, Swatch};
use designcraft_doc::ColorGroup;
use egui::accesskit::Role;
use egui::{Event, Key, Modifiers, PointerButton, Pos2, Rect, pos2};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use serde_json::json;

use super::framework_panel_tests::{
    Panel, State, app_with_frame, chip, click_at, click_holding, drag, event, harness, key, options_only, press, row, steps, undo_len, wait,
};
use super::menu::{self, Act};
use super::rows::{Landing, RowKey, group_open, rows};
use super::view::SwatchFilter;
use super::{names_swatch, show};
use crate::DesignApp;

/// Top level "Port Fill", "Port Two" and "Port Three"; group "Kit" with "In One" and "In Two"; empty group "Spare".
fn app() -> DesignApp {
    let mut app = app_with_frame();
    for (name, color) in [("Port Two", "#c03060"), ("Port Three", "#3060c0"), ("In One", "#408020"), ("In Two", "#804020")] {
        app.run("swatch.create", json!({"name": name, "color": color})).unwrap();
    }
    app.run("swatch.newColorGroup", json!({"name": "Kit", "swatches": ["In One", "In Two"]})).unwrap();
    app.run("swatch.newColorGroup", json!({"name": "Spare"})).unwrap();
    app
}

fn members(h: &Harness<'_, State>, group: &str) -> Vec<String> {
    let groups = &h.state().app.session.active().unwrap().doc.color_groups;
    groups.iter().find(|g| g.name == group).unwrap().swatches.clone()
}

/// Where the row, tile or folder `name` is, in any display size; `None` when it doesn't show.
fn find(h: &Harness<'_, State>, name: &str) -> Option<Rect> {
    let item = |role: Role| matches!(role, Role::TreeItem | Role::ListItem | Role::ListBoxOption);
    h.query_by(|node| item(node.role()) && node.label().is_some_and(|label| names_swatch(&label, name))).map(|node| node.rect())
}

fn place(h: &Harness<'_, State>, name: &str) -> Rect {
    find(h, name).unwrap_or_else(|| panic!("{name} shows"))
}

fn retype(h: &mut Harness<'_, State>, to: &str) {
    event(h, Event::Text(to.to_owned()));
    key(h, Key::Enter, Modifiers::NONE);
}

/// The top edge of the row `name`, where a drop lands ahead of it.
fn head(h: &Harness<'_, State>, name: &str) -> Pos2 {
    let rect = row(h, name).expect("the row");
    pos2(rect.left() + 10.0, rect.top() + rect.height() * 0.2)
}

/// Dropped onto a folder, open or folded, swatches go to the end of its group; dropped between its rows, to that place;
/// between top-level rows, out of it. Each drop is one undo step, one that changes nothing is none, and a special swatch
/// goes nowhere.
#[test]
fn installed_swatches_are_dragged_into_a_group_within_it_and_out() {
    let mut h = harness(app(), vec![show as Panel]);
    let undo = undo_len(&h);
    let (from, to) = (chip(&h, "Port Fill"), place(&h, "Kit").center());
    drag(&mut h, from, to);
    assert_eq!(members(&h, "Kit"), ["In One", "In Two", "Port Fill"], "onto an open folder");
    let (from, to) = (chip(&h, "Port Fill"), place(&h, "Kit").center());
    drag(&mut h, from, to);
    assert_eq!(undo_len(&h), undo + 1, "it is the last already");
    let (from, to) = (chip(&h, "Port Fill"), head(&h, "In One"));
    drag(&mut h, from, to);
    assert_eq!(members(&h, "Kit"), ["Port Fill", "In One", "In Two"], "ahead of the first");

    wait(&mut h);
    for (name, mods) in [("Port Two", options_only()), ("Port Three", Modifiers::COMMAND)] {
        let at = chip(&h, name);
        click_holding(&mut h, at, mods);
        wait(&mut h);
    }
    let (from, to) = (chip(&h, "Port Three"), head(&h, "In Two"));
    drag(&mut h, from, to);
    assert_eq!(members(&h, "Kit"), ["Port Fill", "In One", "Port Two", "Port Three", "In Two"]);
    assert_eq!(undo_len(&h), undo + 3);

    let (from, to) = (chip(&h, "In One"), head(&h, "C=100 M=0 Y=0 K=0"));
    drag(&mut h, from, to);
    assert!(!members(&h, "Kit").contains(&"In One".to_owned()));
    assert!(row(&h, "In One").unwrap().top() < row(&h, "C=100 M=0 Y=0 K=0").unwrap().top());
    assert!(h.state().app.ui.status.contains("out of Kit"), "{}", h.state().app.ui.status);
    let undo = undo_len(&h);
    let (from, to) = (chip(&h, "[Black]"), place(&h, "Spare").center());
    drag(&mut h, from, to);
    assert_eq!((members(&h, "Spare").len(), undo_len(&h)), (0, undo));

    let kit = place(&h, "Kit").center();
    click_at(&mut h, kit);
    assert!(row(&h, "In Two").is_none(), "folded");
    wait(&mut h);
    let (from, to) = (chip(&h, "In One"), place(&h, "Kit").center());
    drag(&mut h, from, to);
    assert_eq!(members(&h, "Kit").last().map(String::as_str), Some("In One"));
}

/// Show Color Groups lists every group, empty ones too, with its colours alone: no top level, no [None], no gradients.
/// The view changes no group.
#[test]
fn installed_groups_view_shows_only_groups_and_their_colours() {
    let mut app = app();
    let stops = json!([{"location": 0, "color": "#ffffff"}, {"location": 100, "color": "#000000"}]);
    app.run("swatch.create", json!({"name": "Dusk", "gradient": {"stops": stops}})).unwrap();
    app.run("swatch.moveToGroup", json!({"swatches": ["Dusk"], "group": "Kit"})).unwrap();
    app.run("swatches.view", json!({"filter": "groups"})).unwrap();
    let mut h = harness(app, vec![show as Panel]);
    for name in ["Kit", "In One", "In Two", "Spare"] {
        assert!(row(&h, name).is_some(), "{name}");
    }
    for name in ["Port Fill", "[None]", "[Black]", "Dusk"] {
        assert!(row(&h, name).is_none(), "{name}");
    }
    assert_eq!(members(&h, "Kit"), ["In One", "In Two", "Dusk"]);
    // There is no top level to drop at above the first group.
    let (from, to) = (chip(&h, "In One"), head(&h, "Kit"));
    drag(&mut h, from, to);
    assert!(members(&h, "Kit").contains(&"In One".to_owned()));

    h.state_mut().app.run("swatch.deleteColorGroup", json!({"names": ["Kit", "Spare"]})).unwrap();
    wait(&mut h);
    assert!(h.query_by_label("This document has no color groups.").is_some());
}

/// F2 on a folder edits its name: a folded group stays folded and selected under the new one, and a name another group
/// has changes nothing.
#[test]
fn installed_group_renamed_in_place_stays_folded_and_a_taken_name_is_refused() {
    let mut h = harness(app(), vec![show as Panel]);
    let kit = place(&h, "Kit").center();
    click_at(&mut h, kit);
    wait(&mut h);
    let undo = undo_len(&h);
    let rename = |h: &mut Harness<'_, State>, to: &str| {
        key(h, Key::F2, Modifiers::NONE);
        retype(h, to);
    };
    rename(&mut h, "Brand");
    assert_eq!(members(&h, "Brand"), ["In One", "In Two"]);
    assert!(!group_open(&h.ctx, "Brand") && row(&h, "In One").is_none(), "still folded");
    assert_eq!(undo_len(&h), undo + 1);
    rename(&mut h, "Spare");
    assert_eq!(members(&h, "Brand").len(), 2, "the selected folder kept its name");
    assert_eq!(undo_len(&h), undo + 1);
    assert!(h.state().app.ui.status.contains("a group named `Spare` exists"), "{}", h.state().app.ui.status);
    h.state_mut().app.run("edit.undo", json!({})).unwrap();
    wait(&mut h);
    assert!(row(&h, "Kit").is_some() && row(&h, "In One").is_none(), "Undo brings the old name back, still folded");
}

/// In every display size the keyboard stays on a row renamed in place, a folder or a swatch: the next F2 edits its name
/// again, though the swatch in front is another. The chip sizes rename folders only.
#[test]
fn installed_keyboard_stays_on_the_row_renamed_in_place() {
    for size in super::SwatchSize::ALL {
        let mut app = app();
        app.run("swatches.view", json!({ "size": size.id() })).unwrap();
        let mut h = harness(app, vec![show as Panel]);
        let rename_twice = |h: &mut Harness<'_, State>, names: [&str; 2]| {
            for to in names {
                key(h, Key::F2, Modifiers::NONE);
                retype(h, to);
            }
        };
        let folder = place(&h, "Kit").center();
        click_at(&mut h, folder);
        wait(&mut h);
        let undo = undo_len(&h);
        rename_twice(&mut h, ["Brand", "Mark"]);
        assert_eq!(members(&h, "Mark"), ["In One", "In Two"], "{}", size.id());
        assert_eq!(undo_len(&h), undo + 2, "{}: the renames alone", size.id());
        if size.chips_only() {
            continue;
        }
        let at = chip(&h, "Port Two");
        click_holding(&mut h, at, options_only());
        wait(&mut h);
        rename_twice(&mut h, ["Teal", "Rust"]);
        let doc = &h.state().app.session.active().unwrap().doc;
        assert!(doc.swatch("Rust").is_some() && doc.swatch("Port Three").is_some(), "{}", size.id());
        assert_eq!(undo_len(&h), undo + 4, "{}: the renames alone", size.id());
    }
}

/// In every display size a click on a folder folds it and the next opens it, a double click edits its name and leaves it
/// as it was, open or folded, and a swatch dropped on it goes to the end of its group.
#[test]
fn installed_folders_work_alike_in_every_display_size() {
    for size in super::SwatchSize::ALL {
        let size = size.id();
        let mut app = app();
        app.run("swatches.view", json!({ "size": size })).unwrap();
        let mut h = harness(app, vec![show as Panel]);
        let folder = place(&h, "Kit").center();
        click_at(&mut h, folder);
        assert!(find(&h, "In One").is_none(), "{size}: folded");
        wait(&mut h);
        for (to, open) in [("Brand", false), ("Mark", true)] {
            if open {
                click_at(&mut h, folder);
                assert!(find(&h, "In One").is_some(), "{size}: opened");
                wait(&mut h);
            }
            event(&mut h, Event::PointerMoved(folder));
            for pressed in [true, false, true, false] {
                press(&mut h, folder, PointerButton::Primary, pressed);
            }
            steps(&mut h, 3);
            retype(&mut h, to);
            assert_eq!(members(&h, to), ["In One", "In Two"], "{size}");
            assert_eq!((group_open(&h.ctx, to), find(&h, "In One").is_some()), (open, open), "{size}: as it was");
            wait(&mut h);
        }
        let from = if size.ends_with("Swatch") { place(&h, "Port Fill").center() } else { chip(&h, "Port Fill") };
        let to = place(&h, "Mark").center();
        drag(&mut h, from, to);
        assert_eq!(members(&h, "Mark"), ["In One", "In Two", "Port Fill"], "{size}");
    }
}

/// A folder selected beside the swatches dragged stays where it is and leaves the selection: in the chip sizes, dropped
/// at the end of the top level the swatch stays there, though the folder comes next.
#[test]
fn installed_drag_of_a_selection_with_a_folder_moves_the_swatches_alone() {
    let mut app = app();
    app.run("swatches.view", json!({"size": "largeSwatch"})).unwrap();
    let mut h = harness(app, vec![show as Panel]);
    for (name, mods) in [("Port Fill", options_only()), ("Kit", Modifiers::COMMAND)] {
        let at = place(&h, name).center();
        click_holding(&mut h, at, mods);
        wait(&mut h);
    }
    let picked = |h: &Harness<'_, State>| {
        let st = h.state().app.session.active().unwrap();
        h.state().app.ui.lists.swatches.keys_of(Some((st.uid, st.identity_epoch))).to_vec()
    };
    assert_eq!(picked(&h).len(), 2);
    let (from, last) = (place(&h, "Port Fill").center(), place(&h, "Port Three"));
    drag(&mut h, from, pos2(last.right() - last.width() * 0.2, last.center().y));
    assert_eq!(members(&h, "Kit"), ["In One", "In Two"]);
    let doc = &h.state().app.session.active().unwrap().doc;
    let at = |name: &str| doc.swatches.iter().position(|w| w.name == name).unwrap();
    assert!(at("Port Fill") > at("Port Three"), "it moved");
    assert_eq!(picked(&h), [RowKey::Swatch { group: None, name: "Port Fill".into() }]);
}

/// In a grid, what lands right after a folder is in its group only when the folder shows swatches, though they all move
/// themselves; past a folded one it is at the top level, as in the list sizes.
#[test]
fn a_grid_steps_over_a_folder_that_shows_nothing() {
    let swatches: Vec<Swatch> = ["Red", "Blue", "One"].iter().map(|n| Swatch::color(n, Color::BLACK)).collect();
    let groups = [ColorGroup { name: "Kit".into(), swatches: vec!["One".into()] }];
    let blue = RowKey::Swatch { group: None, name: "Blue".into() };
    let one = RowKey::Swatch { group: Some("Kit".into()), name: "One".into() };
    let landing = |open: bool, keys: Vec<RowKey>| {
        let mv = ReorderMove::new(blue.clone(), keys, 2, false);
        rows(&swatches, &groups, &[], true, SwatchFilter::All, &|_| open, std::sync::Arc::default()).landing(&groups, &mv, false)
    };
    assert_eq!(landing(false, vec![blue.clone()]), Landing { before: None, group: None });
    assert_eq!(landing(true, vec![blue.clone(), one]), Landing { before: None, group: Some("Kit".into()) });
}

/// Move to Color Group puts swatches in the order the list has them, as a drag does, not in the order they were picked.
#[test]
fn the_menu_moves_swatches_in_the_lists_order() {
    let mut app = app();
    let names = ["Port Three", "Port Fill"].map(str::to_owned).to_vec();
    menu::run(&mut app, vec![Act::MoveToGroup { names, group: Some("Spare".into()) }]);
    let groups = &app.session.active().unwrap().doc.color_groups;
    assert_eq!(groups.last().unwrap().swatches, ["Port Fill", "Port Three"]);
}
