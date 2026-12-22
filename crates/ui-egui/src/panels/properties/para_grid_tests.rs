//! Align to Baseline Grid where no grid reaches the text, and the composer choices of the Paragraph panel menu.

use super::framework_test_kit::*;
use super::typography::MENU_COMMAND;
use crate::DesignApp;
use egui::accesskit::Role;
use egui_kittest::kittest::{NodeT as _, Queryable as _};
use serde_json::json;

/// In a turned frame the pressed button says why the lines are not on the grid, and a line under it shows the same; on an
/// upright frame neither does.
#[test]
fn the_paragraph_panel_says_where_the_grid_does_not_apply() {
    const NOTE: &str = "Not applied here: frame is rotated";
    for turned in [false, true] {
        let mut app = document();
        let (id, _) = text_frame(&mut app, "Hello");
        app.run("type.toggleGridAlign", json!({})).unwrap();
        if turned {
            app.session
                .edit(|d, _| {
                    d.item_mut(designcraft_doc::ItemId(id)).unwrap().xf = designcraft_geom::Affine::rotate_about(0.5, (200.0, 200.0));
                    Ok(())
                })
                .unwrap();
        }
        let h = open(app, crate::panels::properties::paragraph_panel);
        let button = h.query_all_by_label("Align to Baseline Grid").next().expect("the button").accesskit_node();
        assert_eq!(button.toggled(), Some(egui::accesskit::Toggled::True), "the attribute is set either way");
        assert_eq!(button.description().is_some_and(|d| d.contains(NOTE)), turned);
        assert_eq!(h.query_all_by(|n| n.role() == Role::Label && n.value().or(n.label()).as_deref() == Some(NOTE)).count(), usize::from(turned));
    }
}

fn menu(app: &mut DesignApp) -> Vec<(&'static str, Option<bool>)> {
    super::typography::panel_menu(app).into_iter().flatten().filter(|e| e.row.ends_with("Composer")).map(|e| (e.row, e.checked)).collect()
}

fn choose(app: &mut DesignApp, row: &str) {
    crate::menus::run_ui(app, MENU_COMMAND, &json!({ "row": row })).unwrap().unwrap();
}

/// With CJK features off the Japanese composers show only while a selected paragraph has one, the first or not. Paragraphs
/// with different composers check none; a pick sets them all in one undo step, and picking it again adds none.
#[test]
fn the_panel_menu_offers_the_japanese_composers_where_they_are_used() {
    let mut app = document();
    app.session.prefs.cjk_features = Some(false);
    let (id, story) = text_frame(&mut app, "One\nTwo");
    let steps = |app: &DesignApp| app.session.active().unwrap().history.undo.len();
    assert_eq!(menu(&mut app).len(), 4);
    app.session.prefs.cjk_features = Some(true);
    assert_eq!(menu(&mut app).len(), 6);
    app.session.prefs.cjk_features = Some(false);
    app.run("text.select", json!({"story": story, "anchor": 5, "focus": 5})).unwrap();
    app.run("type.para", json!({"attrs": {"composer": "japanese"}})).unwrap();
    assert!(menu(&mut app).contains(&("Japanese Paragraph Composer", Some(true))));
    app.run("selection.set", json!({"ids": [id]})).unwrap();
    let mixed = menu(&mut app);
    assert!(mixed.len() == 6 && mixed.iter().all(|row| row.1 == Some(false)), "{mixed:?}");
    let before = steps(&app);
    for _ in 0..2 {
        choose(&mut app, "Single-line Composer");
        assert_eq!(steps(&app), before + 1);
    }
    assert_eq!(menu(&mut app).iter().filter(|row| row.1 == Some(true)).map(|row| row.0).collect::<Vec<_>>(), ["Single-line Composer"]);
}
