//! The override group of the Parent Pages submenu, and its commands without parameters.

use super::*;

/// Three facing pages; A has a frame on each of its pages.
fn panel() -> Installed {
    let mut app = app_with(3, true);
    for x in [36, 700] {
        app.run("frame.create", json!({"spread": {"kind": "parent", "index": 0}, "rect": [x, 36, x + 100, 90], "content": "unassigned"})).unwrap();
    }
    app.run("edit.deselectAll", json!({})).unwrap();
    open(app, vec2(320.0, 800.0))
}

fn overrides(h: &Installed) -> usize {
    let doc = document(h);
    (0..doc.spreads.len()).map(|si| doc.override_copies(designcraft_doc::SpreadRef::Doc(si)).len()).sum()
}

/// The rows act on the whole spread of the page and say how much they did. With no overrides there is nothing to remove or
/// detach.
#[test]
fn override_rows_act_on_the_whole_spread() {
    let mut h = panel();
    parent_pages_menu(&mut h, "Page 2");
    for label in ["Remove All Local Overrides", "Detach All Objects from Parent"] {
        assert!(h.get_by_label(label).accesskit_node().is_disabled(), "{label}");
    }
    click(&mut h, "Override All Parent Page Items");
    assert_eq!((overrides(&h), h.state().ui.status.as_str()), (2, "Overrode 2 parent items."));
    parent_pages_menu(&mut h, "Page 3");
    click(&mut h, "Remove All Local Overrides");
    assert_eq!((overrides(&h), h.state().ui.status.as_str()), (0, "Removed 2 overrides."));

    // The shortcut and Quick Apply take the current page.
    crate::menus::activate(h.state_mut(), "layout.overrideParentItems", &serde_json::Value::Null);
    assert_eq!(overrides(&h), 1, "page 1 shows the right page of A alone");
}

/// Allow Parent Item Overrides on Selection is a check row for the parent items selected while parents are edited.
#[test]
fn the_allow_row_turns_overrides_off_and_on_for_the_selected_parent_items() {
    const ALLOW: &str = "layout.parents.allowItemOverrides";
    let mut h = panel();
    let items: Vec<u64> = document(&h).parents[0].items.iter().map(|it| it.id.0).collect();
    let allowed = |h: &Installed| document(h).parents[0].items.iter().map(|it| it.allow_override).collect::<Vec<_>>();
    let row = |h: &Installed| {
        let app = h.state();
        let entries = super::super::super::override_acts::entries(app, &app.session.active().unwrap().doc, &[0]);
        match entries.into_iter().next() {
            Some(MenuEntry::Item { enabled, check, .. }) => (enabled, check),
            _ => panic!("the allow row"),
        }
    };
    assert!(!row(&h).0);
    crate::menus::activate(h.state_mut(), ALLOW, &serde_json::Value::Null);
    assert_eq!((allowed(&h), h.state().ui.status.as_str()), (vec![true, true], "Select parent items to change this."));

    h.state_mut().run("layout.parents.edit", json!({"on": true})).unwrap();
    h.state_mut().run("selection.set", json!({"ids": items})).unwrap();
    assert_eq!(row(&h), (true, Some(super::super::super::menu::Checked::On)));
    h.state_mut().run(ALLOW, json!({"ids": [items[0]], "allow": false})).unwrap();
    assert_eq!(row(&h), (true, Some(super::super::super::menu::Checked::Off)), "not every selected item allows it");
    for on in [true, false] {
        crate::menus::activate(h.state_mut(), ALLOW, &serde_json::Value::Null);
        assert_eq!(allowed(&h), [on; 2]);
    }
}
