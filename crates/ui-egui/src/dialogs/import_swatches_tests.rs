//! Import Swatches in the real dialog host, driven with pointer events.

use super::super::swatch_forms::NEW_ID;
use super::super::table_layout_kit as kit;
use super::*;
use crate::app::file_dialogs::testing::answer_with;
use crate::panels::swatches::names_swatch;
use designcraft_color::ase::{self, AseFile, AseGroup};
use egui::accesskit::Role;
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT as _, Queryable as _};

const BUTTON: &[Role] = &[Role::Button];
const CHECK_BOX: &[Role] = &[Role::CheckBox];

fn swatch(name: &str, magenta: f32) -> Swatch {
    Swatch { name: name.to_owned(), named: true, ..Swatch::cmyk(0.0, magenta, 0.5, 0.0) }
}

/// Writes a swatch exchange file with `loose` outside groups and "Gold" and "Sea" in the group "Set"; its path.
fn write(dir: &std::path::Path, loose: &[Swatch]) -> String {
    let groups = vec![AseGroup { name: "Set".to_owned(), swatches: vec![swatch("Gold", 0.2), swatch("Sea", 0.4)] }];
    let path = dir.join("palette.ase");
    std::fs::write(&path, ase::write(&AseFile { loose: loose.to_vec(), groups, ..AseFile::default() }).unwrap()).unwrap();
    path.to_string_lossy().into_owned()
}

fn check(h: &mut Harness<'_, DesignApp>, name: &str) {
    kit::click_named_like(h, CHECK_BOX, &format!("Import {name}"), 0);
}

fn add_disabled(h: &Harness<'_, DesignApp>) -> bool {
    kit::disabled(h, BUTTON, "Add", 0)
}

/// What a screen reader reads for the row of swatch `name`.
fn row_name(h: &Harness<'_, DesignApp>, name: &str) -> String {
    let row = h.get_by(|node| node.role() == Role::TreeItem && node.label().is_some_and(|label| names_swatch(&label, name)));
    row.accesskit_node().label().unwrap_or_default()
}

/// Each Add loads what is checked and nothing else, as one undo step, and leaves nothing checked. A group's check box
/// checks its swatches, also when only some of them are checked. A row's name says what an Add does with it.
#[test]
fn each_add_loads_the_checked_swatches_only() {
    let _settings = designcraft_engine::colormgmt::lock_settings();
    let dir = tempfile::tempdir().unwrap();
    let path = write(dir.path(), &[swatch("Red", 0.9), swatch("Rose", 0.6)]);
    let mut app = kit::app(1, false);
    app.run("swatch.create", json!({"name": "Rose", "color": "#102030"})).unwrap();
    app.run("app.importSwatchesDialog", json!({"path": path})).unwrap();
    let mut h = kit::harness(app);
    let steps = kit::undo_steps(&h);
    assert!(add_disabled(&h));
    let (red, rose) = (row_name(&h, "Red"), row_name(&h, "Rose"));
    assert!(rose.contains("Rose 2"), "the row says the name it gets: {rose}");

    check(&mut h, "Red");
    kit::click(&mut h, BUTTON, "Add", 0);
    assert_ne!(row_name(&h, "Red"), red, "the row says that it was added");
    assert!(add_disabled(&h), "the checks are cleared: {}", kit::draft(&h).s("status"));
    check(&mut h, "Sea");
    check(&mut h, "Set");
    kit::click(&mut h, BUTTON, "Add", 0);

    let names: Vec<Value> = kit::journal(&h, "swatch.load").into_iter().map(|(_, p)| p["names"].clone()).collect();
    assert_eq!(names, [json!(["Red"]), json!(["Gold", "Sea"])]);
    assert_eq!(kit::undo_steps(&h), steps + 2);
    kit::click(&mut h, BUTTON, "Done", 0);
    assert!(h.state().ui.dialog.is_none());
}

/// Other Library… leaves New Color Swatch as it was, whether the chooser is cancelled or swatches are added.
#[test]
fn other_library_comes_back_to_new_color_swatch() {
    let _settings = designcraft_engine::colormgmt::lock_settings();
    let dir = tempfile::tempdir().unwrap();
    let path = write(dir.path(), &[swatch("Red", 0.9)]);
    let mut app = kit::app(1, false);
    app.run("app.newColorSwatchDialog", json!({"name": "Mine"})).unwrap();
    let mut h = kit::harness(app);
    kit::pick(&mut h, "Color Mode", "RGB");
    let before = kit::draft(&h).fields.clone();
    let choose = |h: &mut Harness<'_, DesignApp>, path: Option<String>| {
        h.state_mut().answer_dialogs(answer_with(path));
        kit::pick(h, "Color Mode", "Other Library…");
        h.state_mut().settle_dialogs();
        kit::steps(h, 3);
    };

    choose(&mut h, None);
    assert_eq!((kit::draft(&h).id.as_str(), &kit::draft(&h).fields), (NEW_ID, &before));

    choose(&mut h, Some(path));
    assert_eq!(kit::draft(&h).id, ID);
    check(&mut h, "Red");
    kit::click(&mut h, BUTTON, "Add", 0);
    kit::click(&mut h, BUTTON, "Done", 0);
    assert!(h.state().session.doc().unwrap().doc.swatch("Red").is_some());
    assert_eq!((kit::draft(&h).id.as_str(), &kit::draft(&h).fields), (NEW_ID, &before));
}

/// A file that changed since it was listed may hold other colours under the names checked: Add shows it again instead
/// of loading it.
#[test]
fn a_file_changed_since_it_was_listed_is_not_loaded_unseen() {
    let dir = tempfile::tempdir().unwrap();
    let path = write(dir.path(), &[swatch("Red", 0.9)]);
    let mut app = kit::app(1, false);
    app.run("app.importSwatchesDialog", json!({"path": path})).unwrap();
    let ask = |app: &mut DesignApp| app.ui.dialog.as_mut().unwrap().set_field(CHECKED, json!(["Red"]));
    let has = |app: &DesignApp| app.session.doc().unwrap().doc.swatch("Red").is_some();

    write(dir.path(), &[swatch("Red", 0.1), swatch("Rose", 0.6)]);
    ask(&mut app);
    assert!(crate::dialogs::confirm(&mut app).is_err());
    assert!(!has(&app) && !accepts(app.ui.dialog.as_ref().unwrap()), "nothing is loaded and nothing stays checked");
    ask(&mut app);
    crate::dialogs::confirm(&mut app).unwrap();
    assert!(has(&app));
}
