use egui::accesskit::Role;
use egui::{Key, Modifiers, vec2};
use egui_kittest::{Harness, kittest::Queryable as _};

use super::*;
use crate::dialogs::table_layout_kit as kit;
use crate::panels::swatches::RowKey;

const BUTTON: &[Role] = &[Role::Button];
const TAB: &[Role] = &[Role::Tab];

fn panel(app: DesignApp) -> Harness<'static, DesignApp> {
    kit::panel_harness(app, vec2(420.0, 1000.0), show)
}

fn with_theme(rule: &str) -> DesignApp {
    let mut app = kit::app(1, false);
    app.run("colorTheme.fromRule", json!({"base": "#3366cc", "rule": rule})).unwrap();
    app
}

fn groups(h: &Harness<'_, DesignApp>) -> Vec<(String, Vec<String>)> {
    let doc = &h.state().session.active().unwrap().doc;
    doc.color_groups.iter().map(|g| (g.name.clone(), g.swatches.clone())).collect()
}

/// The swatches selected in the Swatches panel, each with its group.
fn selected(h: &Harness<'_, DesignApp>) -> Vec<(Option<String>, String)> {
    let app = h.state();
    let doc = app.session.active().map(|st| (st.uid, st.identity_epoch));
    let rows = app.ui.lists.swatches.keys_of(doc).iter();
    rows.map(|row| match row {
        RowKey::Swatch { group, name } => (group.clone(), name.clone()),
        other => panic!("not a swatch: {other:?}"),
    })
    .collect()
}

/// The theme goes to the swatches as a group with the name in the field, selected there; the same name again is numbered.
/// A typed name is kept while the theme is varied.
#[test]
fn a_theme_added_to_the_swatches_is_selected_there() {
    let mut h = panel(with_theme("triad"));
    let (steps, had) = (kit::undo_steps(&h), groups(&h).len());
    for name in ["Triad", "Triad 2"] {
        kit::click(&mut h, BUTTON, "Add This Theme to Swatches", 0);
        let (group, swatches) = groups(&h).pop().unwrap();
        assert_eq!((group.as_str(), swatches.len()), (name, 5));
        let rows: Vec<_> = swatches.into_iter().map(|swatch| (Some(group.clone()), swatch)).collect();
        assert_eq!(selected(&h), rows);
    }
    assert_eq!((kit::undo_steps(&h), groups(&h).len()), (steps + 2, had + 2));
    kit::type_and_commit(&mut h, "Name:", 0, "Sunset");
    kit::pick(&mut h, "Variations", "Dark");
    kit::click(&mut h, BUTTON, "Add This Theme to Swatches", 0);
    assert_eq!(groups(&h).pop().unwrap().0, "Sunset");
}

/// A chip is chosen by a click and by the arrow keys; Escape on it clears the theme.
#[test]
fn chips_take_clicks_arrow_keys_and_escape() {
    let mut h = panel(with_theme("analogous"));
    let colors = h.state().session.color_theme().unwrap().colors();
    let active = |h: &Harness<'_, DesignApp>| h.state().session.color_theme().map(ColorTheme::active);
    kit::click(&mut h, &[Role::RadioButton], &chip_name("en", 2, colors.len(), colors[2]), 0);
    assert_eq!(active(&h), Some(2));
    h.get_by_role_and_label(Role::RadioButton, &chip_name("en", 2, colors.len(), colors[2])).focus();
    kit::steps(&mut h, 2);
    kit::key(&mut h, Key::ArrowRight, Modifiers::NONE);
    assert_eq!(active(&h), Some(3));
    kit::key(&mut h, Key::ArrowLeft, Modifiers::NONE);
    assert_eq!(active(&h), Some(2));
    kit::key(&mut h, Key::Escape, Modifiers::NONE);
    assert_eq!(active(&h), None);
    assert!(kit::shows(&h, NO_THEME));
}

/// The list holds the variations and the rules: a variation varies the theme, a rule replaces it.
#[test]
fn the_list_of_all_themes_varies_and_replaces_the_theme() {
    let mut h = panel(with_theme("analogous"));
    kit::click(&mut h, BUTTON, "View All Themes", 0);
    kit::click(&mut h, BUTTON, "Dark", 0);
    let theme = |h: &Harness<'_, DesignApp>| h.state().session.color_theme().cloned().unwrap();
    assert_eq!(theme(&h).variation(), Some(ThemeVariation::Dark));
    let active = theme(&h).colors()[0];
    kit::click(&mut h, BUTTON, "Triad", 0);
    let after = theme(&h);
    assert_eq!((after.default_name().as_str(), after.variation()), ("Triad", None));
    assert_eq!(after.colors(), rule_colors("triad", active), "the rule starts from the colour that was active");
}

/// Create adds the theme it shows without touching the session's, until Use as Current Theme.
#[test]
fn create_leaves_the_current_theme_alone_until_told() {
    let mut app = kit::app(1, false);
    app.run("colorTheme.options", json!({"convert": "rgb"})).unwrap();
    let mut h = panel(app);
    kit::click(&mut h, TAB, "Create", 0);
    kit::type_and_commit(&mut h, "HEX", 0, "#3366cc");
    kit::pick(&mut h, "Harmony rule", "Triad");
    kit::click(&mut h, BUTTON, "Add This Theme to Swatches", 0);
    let (group, swatches) = groups(&h).pop().unwrap();
    assert_eq!(group, "Triad");
    let doc = h.state().session.active().unwrap().doc.clone();
    let near = |name: &String, color: &[u8; 3]| {
        let shown = doc.resolve_color(name, 1.0).unwrap().to_rgba8(1.0);
        shown.iter().zip(color).all(|(a, b)| a.abs_diff(*b) <= 1)
    };
    let made = rule_colors("triad", [0x33, 0x66, 0xcc]);
    assert_eq!(swatches.len(), made.len());
    assert!(swatches.iter().zip(&made).all(|(name, color)| near(name, color)), "{swatches:?} are {made:?}");
    assert!(h.state().session.color_theme().is_none());
    kit::click(&mut h, BUTTON, "Use as Current Theme", 0);
    assert_eq!(h.state().session.color_theme().map(ColorTheme::colors), Some(made));
}
