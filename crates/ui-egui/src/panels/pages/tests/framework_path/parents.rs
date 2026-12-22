//! Several parents at once in the parents list and tiles, and what clicks and drops with parents do.

use super::*;

/// A document of `pages` pages and `parents` parents (A, B, C…), with room in the panel for all of their rows.
fn panel(pages: u32, facing: bool, parents: usize, vertical: bool) -> Installed {
    let mut app = app_with(pages, facing);
    for _ in 1..parents {
        app.run("layout.parents.new", json!({})).unwrap();
    }
    app.ui.pages_panel.parents_vertical = vertical;
    app.ui.pages_parents_height = Some([240.0, 700.0]);
    open(app, vec2(320.0, 800.0))
}

/// The prefixes of the document's parents.
fn prefixes(h: &Installed) -> String {
    document(h).parents.iter().filter_map(|p| p.parent.as_ref().map(|info| info.prefix.clone())).collect()
}

/// The prefixes of the parents whose rows show as selected.
fn chosen(h: &Installed) -> String {
    let labels = document(h).parents.iter().filter_map(|p| p.parent.as_ref().map(|info| (info.label(), info.prefix.clone()))).collect::<Vec<_>>();
    labels.into_iter().filter(|(label, _)| selected(h, label)).map(|(_, prefix)| prefix).collect()
}

/// The prefix of each page's parent, `-` for none.
fn applied(h: &Installed) -> String {
    let doc = document(h);
    let prefix = |id| doc.parents.iter().find(|p| p.id == id).and_then(|p| p.parent.as_ref()).map(|info| info.prefix.clone());
    doc.pages().map(|(_, _, page)| page.parent.and_then(prefix).unwrap_or_else(|| "-".to_owned())).collect()
}

/// The prefixes of the parents `ui.inspect` lists as selected, in its order.
fn reported(h: &Installed) -> String {
    let report = h.state().ui.lists.report(h.state().session.active());
    let doc = document(h);
    let prefix = |id: u64| doc.parents.iter().find(|p| p.id.0 == id).and_then(|p| p.parent.as_ref()).map(|info| info.prefix.clone());
    report["parents"].as_array().unwrap().iter().filter_map(serde_json::Value::as_u64).filter_map(prefix).collect()
}

fn undo(h: &mut Installed) {
    h.state_mut().run("edit.undo", json!({})).unwrap();
    steps(h, 4);
}

fn status(h: &Installed) -> &str {
    &h.state().ui.status
}

/// Shift picks a range and Cmd toggles, in the list and in the tiles; the trash deletes exactly the rows that show as
/// selected, in one step, and a click on [None] or on a page selects none of them.
#[test]
fn several_parents_are_selected_and_deleted_together() {
    for vertical in [true, false] {
        let mut h = panel(3, false, 5, vertical);
        h.state_mut().run("layout.pages.applyParent", json!({"pages": [0], "parent": "B"})).unwrap();
        h.state_mut().run("layout.pages.applyParent", json!({"pages": [1], "parent": "D"})).unwrap();
        steps(&mut h, 3);
        click(&mut h, "A-Parent");
        click_mods(&mut h, "D-Parent", Modifiers::SHIFT);
        assert_eq!(chosen(&h), "ABCD", "list: {vertical}");
        click_mods(&mut h, "B-Parent", Modifiers::COMMAND);
        assert_eq!((chosen(&h).as_str(), reported(&h).as_str()), ("ACD", "ACD"), "list: {vertical}");
        right_click(&mut h, "C-Parent");
        assert!(h.get_by_label("Parent Options…").accesskit_node().is_disabled(), "options are for one parent");
        assert!(h.query_by_label("Delete Parent Spreads").is_some());
        key(&mut h, Key::Escape);
        assert_eq!(chosen(&h), "ACD", "a menu on a selected row keeps the selection");

        click(&mut h, "Delete selected parents");
        assert_eq!((prefixes(&h).as_str(), applied(&h).as_str()), ("BE", "B--"), "list: {vertical}");
        assert_eq!((chosen(&h).as_str(), reported(&h).as_str()), ("", ""));
        undo(&mut h);
        assert_eq!((prefixes(&h).as_str(), applied(&h).as_str()), ("ABCDE", "BDA"), "one step");

        click(&mut h, "A-Parent");
        click_mods(&mut h, "C-Parent", Modifiers::COMMAND);
        right_click(&mut h, "C-Parent");
        click(&mut h, "Duplicate Parent Spreads");
        assert_eq!((prefixes(&h).as_str(), chosen(&h).as_str()), ("ABCDEFG", "FG"), "list: {vertical}");
        undo(&mut h);
        assert_eq!(prefixes(&h), "ABCDE", "one step");

        for clear in ["[None]", "Page 2"] {
            click(&mut h, "C-Parent");
            assert_eq!(chosen(&h), "C");
            click(&mut h, clear);
            assert_eq!(chosen(&h), "", "{clear}, list: {vertical}");
        }
    }
}

/// The Delete key on a focused parent deletes the selected ones.
#[test]
fn the_delete_key_deletes_the_selected_parents() {
    for vertical in [true, false] {
        let mut h = panel(2, false, 4, vertical);
        click(&mut h, "B-Parent");
        click_mods(&mut h, "C-Parent", Modifiers::SHIFT);
        key(&mut h, Key::Delete);
        assert_eq!((prefixes(&h).as_str(), document(&h).page_count()), ("AD", 2), "list: {vertical}");
    }
}

/// The Delete key deletes the parents that show as selected, also when the one with the focus was taken out of the
/// selection or a command selected others. With none selected it deletes nothing.
#[test]
fn the_delete_key_spares_a_focused_parent_that_is_not_selected() {
    for vertical in [true, false] {
        let mut h = panel(2, false, 4, vertical);
        click(&mut h, "A-Parent");
        click_mods(&mut h, "C-Parent", Modifiers::SHIFT);
        click_mods(&mut h, "B-Parent", Modifiers::COMMAND);
        assert_eq!(chosen(&h), "AC");
        key(&mut h, Key::Delete);
        assert_eq!(prefixes(&h), "BD", "list: {vertical}");

        let mut h = panel(2, false, 3, vertical);
        for (command, left) in [("layout.parents.selectUnused", "A"), ("layout.parents.duplicate", "ABC"), ("layout.parents.fromSpread", "ABC")] {
            // Long enough after the last click not to be its double click, which opens the parent.
            steps(&mut h, 30);
            click(&mut h, "A-Parent");
            crate::menus::activate(h.state_mut(), command, &serde_json::Value::Null);
            steps(&mut h, 4);
            assert_ne!(chosen(&h), "A", "{command}");
            key(&mut h, Key::Delete);
            assert_eq!((prefixes(&h).as_str(), applied(&h).as_str()), (left, "AA"), "{command}, list: {vertical}");
            while prefixes(&h) != "ABC" {
                undo(&mut h);
            }
        }

        click(&mut h, "B-Parent");
        click_mods(&mut h, "B-Parent", Modifiers::COMMAND);
        assert_eq!(chosen(&h), "");
        key(&mut h, Key::Delete);
        assert_eq!(prefixes(&h), "ABC", "list: {vertical}");
        assert!(status(&h).contains("Select a parent"), "{}", status(&h));
    }
}

/// The arrow keys go on from the parent a command selected.
#[test]
fn the_focused_row_follows_a_command_that_selects_parents() {
    let mut h = panel(2, false, 3, true);
    click(&mut h, "A-Parent");
    crate::menus::activate(h.state_mut(), "layout.parents.duplicate", &serde_json::Value::Null);
    steps(&mut h, 4);
    assert_eq!(chosen(&h), "D");
    key(&mut h, Key::ArrowUp);
    assert_eq!(chosen(&h), "C");
}

/// Enter on the focused parent does what a click does with the same keys held: a range with Shift, in the list a toggle
/// with Cmd, and with Alt the selected parent is based on the focused one. On a tile Cmd+Enter stays Quick Apply's.
#[test]
fn enter_with_modifiers_acts_as_a_click_with_them() {
    for vertical in [true, false] {
        let mut h = panel(2, false, 3, vertical);
        click(&mut h, "A-Parent");
        // The focus on B, with A selected.
        if vertical {
            key_mods(&mut h, Key::ArrowDown, Modifiers::SHIFT);
            assert_eq!(chosen(&h), "AB");
            key_mods(&mut h, Key::Enter, Modifiers::COMMAND);
        } else {
            let mut tries = 0;
            while !h.get_by_label("B-Parent").accesskit_node().is_focused() {
                key(&mut h, Key::Tab);
                tries += 1;
                assert!(tries < 40, "Tab reaches B-Parent");
            }
        }
        assert_eq!(chosen(&h), "A", "list: {vertical}");
        key_mods(&mut h, Key::Enter, Modifiers::SHIFT);
        assert_eq!(chosen(&h), "AB", "list: {vertical}");
        key_mods(&mut h, Key::Enter, Modifiers::COMMAND);
        if !vertical {
            assert_eq!(chosen(&h), "AB");
            click_mods(&mut h, "B-Parent", Modifiers::COMMAND);
        }
        assert_eq!(chosen(&h), "A", "list: {vertical}");
        key_mods(&mut h, Key::Enter, Modifiers::ALT);
        let doc = document(&h);
        assert_eq!(doc.parents[0].parent.as_ref().unwrap().based_on, Some(doc.parents[1].id), "list: {vertical}");
        assert_eq!(chosen(&h), "A", "list: {vertical}");
        assert!(!h.state().session.active().unwrap().editing_parents, "only a plain Enter opens the parent");
    }
}

/// Alt on a parent applies it to the selected pages and changes neither selection; with no page selected it bases the
/// selected parent on the pressed one, and a cycle is refused.
#[test]
fn a_click_with_alt_applies_a_parent_or_bases_the_selected_one() {
    for vertical in [true, false] {
        let mut h = panel(5, false, 3, vertical);
        click(&mut h, "Page 3");
        click_mods(&mut h, "Page 5", Modifiers::SHIFT);
        click_mods(&mut h, "B-Parent", Modifiers::ALT);
        assert_eq!(applied(&h), "AABBB", "list: {vertical}");
        assert!(status(&h).contains("B-Parent") && status(&h).contains('3'), "{}", status(&h));
        assert!(selected(&h, "Page 3") && selected(&h, "Page 5") && chosen(&h).is_empty(), "the selections stay");
        undo(&mut h);
        assert_eq!(applied(&h), "AAAAA");

        let base = |h: &Installed, at: usize| {
            let doc = document(h);
            let on = doc.parents[at].parent.as_ref().unwrap().based_on;
            on.and_then(|id| doc.parent_index(id))
        };
        for (on, pressed, then) in [("B-Parent", "A-Parent", [None, Some(0), None]), ("C-Parent", "B-Parent", [None, Some(0), Some(1)])] {
            click(&mut h, on);
            click_mods(&mut h, pressed, Modifiers::ALT);
            assert_eq!([base(&h, 0), base(&h, 1), base(&h, 2)], then, "{on} on {pressed}, list: {vertical}");
            assert!(selected(&h, on), "the selected parent stays selected");
        }
        click(&mut h, "A-Parent");
        click_mods(&mut h, "C-Parent", Modifiers::ALT);
        assert_eq!(base(&h, 0), None, "A on C would be a cycle");
        assert!(status(&h).contains("cycle"), "{}", status(&h));
        click(&mut h, "C-Parent");
        click_mods(&mut h, "[None]", Modifiers::ALT);
        assert_eq!(base(&h, 2), None, "[None] takes the base away");

        // Neither a page nor one parent: nothing to act on.
        click(&mut h, "[None]");
        let before = document(&h);
        click_mods(&mut h, "B-Parent", Modifiers::ALT);
        assert_eq!(document(&h), before);
        assert!(status(&h).contains("Select pages"), "{}", status(&h));
    }
}

/// A parent that is still selected after Edit Parents is based on the one pressed with Alt, though the page commands act
/// on the current page again.
#[test]
fn a_click_with_alt_bases_the_parent_left_selected_by_edit_parents() {
    for vertical in [true, false] {
        let mut h = panel(2, false, 2, vertical);
        for edit in [json!({"on": true, "parent": "A"}), json!({"on": false})] {
            h.state_mut().run("layout.parents.edit", edit).unwrap();
            steps(&mut h, 3);
        }
        assert_eq!(chosen(&h), "A", "list: {vertical}");
        click_mods(&mut h, "B-Parent", Modifiers::ALT);
        let doc = document(&h);
        assert_eq!(doc.parents[0].parent.as_ref().unwrap().based_on, Some(doc.parents[1].id), "list: {vertical}");
        assert_eq!(applied(&h), "AA", "list: {vertical}");
    }
}

/// While a parent is open, Save As Parent has no current page to fall back to: it asks for a picked one.
#[test]
fn save_as_parent_asks_for_a_page_while_a_parent_is_open() {
    use crate::panels::pages::menu::MenuEntry;
    fn enabled(entries: &[MenuEntry]) -> Option<bool> {
        entries.iter().find_map(|entry| match entry {
            MenuEntry::Sub { items, .. } => enabled(items),
            MenuEntry::Item { label, enabled, .. } if label == "Save As Parent" => Some(*enabled),
            _ => None,
        })
    }
    let mut h = panel(3, false, 1, true);
    h.state_mut().run("layout.parents.edit", json!({"on": true, "parent": "A"})).unwrap();
    steps(&mut h, 3);
    for (page, then) in [(None, "A"), (Some("Page 2"), "AB")] {
        if let Some(page) = page {
            click(&mut h, page);
        }
        let doc = document(&h);
        let entries = crate::panels::pages::panel_entries(h.state(), &doc, &doc.layouts()).unwrap();
        assert_eq!(enabled(&entries), Some(page.is_some()), "{page:?}");
        crate::menus::activate(h.state_mut(), "layout.parents.fromSpread", &serde_json::Value::Null);
        steps(&mut h, 4);
        assert_eq!(prefixes(&h), then, "{page:?}: {}", status(&h));
        assert_eq!(status(&h).contains("Select the pages"), page.is_none(), "{page:?}: {}", status(&h));
    }
}

/// The second click of a double click with Alt applies nothing again and opens no parent.
#[test]
fn a_double_click_with_alt_is_one_click() {
    for vertical in [true, false] {
        let mut h = panel(3, false, 2, vertical);
        click(&mut h, "Page 2");
        let undo_steps = |h: &Installed| h.state().session.doc().unwrap().history.undo.len();
        let before = undo_steps(&h);
        let at = pos_of(&h, "B-Parent");
        event(&mut h, Event::PointerMoved(at), Modifiers::ALT);
        for pressed in [true, false, true, false] {
            press(&mut h, at, PointerButton::Primary, pressed, Modifiers::ALT);
        }
        steps(&mut h, 4);
        assert_eq!((applied(&h).as_str(), undo_steps(&h)), ("ABA", before + 1), "list: {vertical}");
        assert!(!h.state().session.active().unwrap().editing_parents, "list: {vertical}");
    }
}

/// A parent stays the only thing selected after another document was shown. The commands act on it, not on the current
/// page, which a click with Cmd doesn't add either.
#[test]
fn a_selected_parent_survives_a_document_switch() {
    let away_and_back = |h: &mut Installed| {
        h.state_mut().run("file.new", json!({"pages": 2, "facingPages": false})).unwrap();
        steps(h, 4);
        h.state_mut().run("file.activate", json!({"index": 0})).unwrap();
        steps(h, 4);
    };
    for vertical in [true, false] {
        let mut h = panel(4, false, 2, vertical);
        click(&mut h, "A-Parent");
        away_and_back(&mut h);
        assert_eq!((chosen(&h).as_str(), selected(&h, "Page 1")), ("A", false), "list: {vertical}");
        click_mods(&mut h, "B-Parent", Modifiers::ALT);
        let doc = document(&h);
        assert_eq!(applied(&h), "AAAA", "list: {vertical}");
        assert_eq!(doc.parents[0].parent.as_ref().unwrap().based_on, Some(doc.parents[1].id), "list: {vertical}");
        click_mods(&mut h, "Page 3", Modifiers::COMMAND);
        assert!(selected(&h, "Page 3") && !selected(&h, "Page 1"), "list: {vertical}");
    }
}

/// While parents are edited and no page is picked, no page counts as selected, also after another document was shown.
#[test]
fn editing_parents_selects_no_page_after_a_document_switch() {
    let mut h = panel(3, false, 2, true);
    h.state_mut().run("layout.parents.edit", json!({"on": true, "parent": "B"})).unwrap();
    steps(&mut h, 3);
    for (id, params) in [("file.new", json!({"pages": 2})), ("file.activate", json!({"index": 0}))] {
        h.state_mut().run(id, params).unwrap();
        steps(&mut h, 4);
    }
    assert!(h.state().session.active().unwrap().editing_parents);
    let picked = crate::panels::pages::explicit_selection(h.state(), &document(&h));
    assert_eq!((chosen(&h).as_str(), picked), ("B", Some(Vec::new())));
}

/// A press with Alt that moves off the parent drags nothing onto the page it ends on.
#[test]
fn a_press_with_alt_drags_no_parent() {
    for vertical in [true, false] {
        let mut h = panel(3, false, 2, vertical);
        let (from, to) = (pos_of(&h, "B-Parent"), pos_of(&h, "Page 3"));
        drag(&mut h, from, to, Modifiers::ALT);
        assert_eq!(applied(&h), "AAA", "list: {vertical}");
    }
}

/// Create new page with Cmd opens New Parent and adds nothing; a parent dropped on it is copied, with the other selected
/// ones when it is one of them, in one step; [None] dropped there does nothing.
#[test]
fn create_new_page_makes_and_copies_parents() {
    for vertical in [true, false] {
        let mut h = panel(2, false, 2, vertical);
        click_mods(&mut h, "Create new page", Modifiers::COMMAND);
        assert!(h.state().ui.dialog.as_ref().is_some_and(|d| d.id == "newParent" && d.s("prefix") == "C"));
        assert_eq!(document(&h).page_count(), 2);
        crate::dialogs::cancel(h.state_mut());

        let to = pos_of(&h, "Create new page");
        let from = pos_of(&h, "A-Parent");
        drag(&mut h, from, to, Modifiers::NONE);
        assert_eq!((prefixes(&h).as_str(), chosen(&h).as_str()), ("ABC", "C"), "list: {vertical}");
        undo(&mut h);

        click(&mut h, "A-Parent");
        click_mods(&mut h, "B-Parent", Modifiers::COMMAND);
        let from = pos_of(&h, "B-Parent");
        drag(&mut h, from, to, Modifiers::NONE);
        assert_eq!((prefixes(&h).as_str(), chosen(&h).as_str()), ("ABCD", "CD"), "list: {vertical}");
        undo(&mut h);
        assert_eq!(prefixes(&h), "AB", "one step");

        let from = pos_of(&h, "[None]");
        drag(&mut h, from, to, Modifiers::NONE);
        assert_eq!((prefixes(&h).as_str(), document(&h).page_count()), ("AB", 2));
    }
}

/// Whole spreads dropped on the parents become parents, in one step; part of a spread shows no mark, makes nothing and
/// the status line says why.
#[test]
fn whole_spreads_dropped_on_the_parents_become_parents() {
    for vertical in [true, false] {
        let mut h = panel(5, true, 1, vertical);
        let to = pos_of(&h, "A-Parent");
        click(&mut h, "Page 4");
        let from = pos_of(&h, "Page 4");
        event(&mut h, Event::PointerMoved(from), Modifiers::NONE);
        press(&mut h, from, PointerButton::Primary, true, Modifiers::NONE);
        event(&mut h, Event::PointerMoved(from + vec2(12.0, 0.0)), Modifiers::NONE);
        event(&mut h, Event::PointerMoved(to), Modifiers::NONE);
        steps(&mut h, 2);
        assert!(craft_ui_widgets::runtime::drag::mark(&h.ctx).is_none(), "no mark for part of a spread");
        press(&mut h, to, PointerButton::Primary, false, Modifiers::NONE);
        steps(&mut h, 4);
        assert_eq!(prefixes(&h), "A", "list: {vertical}");
        assert!(status(&h).contains("whole spreads"), "{}", status(&h));

        click(&mut h, "Page 2");
        click_mods(&mut h, "Page 5", Modifiers::SHIFT);
        let from = pos_of(&h, "Page 2");
        drag(&mut h, from, to, Modifiers::NONE);
        let made: Vec<usize> = document(&h).parents.iter().skip(1).map(|p| p.pages.len()).collect();
        assert_eq!((made, chosen(&h).as_str()), (vec![2, 2], "BC"), "list: {vertical}");
        assert_eq!((document(&h).page_count(), applied(&h).as_str()), (5, "AAAAA"), "the pages stay as they are");
        undo(&mut h);
        assert_eq!(prefixes(&h), "A", "one step");
    }
}

/// Select Unused Parents selects them for the trash; with none unused the selection stays.
#[test]
fn unused_parents_are_selected_from_the_menu() {
    let mut h = panel(2, false, 3, true);
    parent_pages_menu(&mut h, "Page 1");
    click(&mut h, "Select Unused Parents");
    assert_eq!(chosen(&h), "BC");
    click(&mut h, "Delete selected parents");
    assert_eq!(prefixes(&h), "A");
    click(&mut h, "A-Parent");
    right_click(&mut h, "A-Parent");
    click(&mut h, "Select Unused Parents");
    assert_eq!(chosen(&h), "A", "nothing is unused");
    assert!(status(&h).contains("No unused"), "{}", status(&h));
}

/// Hide Parent Items acts on the whole spread and reads Show once every selected spread hides them; without a parent on
/// the pages it can't run.
#[test]
fn hide_parent_items_turns_to_show_on_a_hidden_spread() {
    let mut h = panel(4, true, 1, true);
    let shown = |h: &Installed| document(h).pages().map(|(_, _, page)| page.show_parent_items).collect::<Vec<_>>();
    parent_pages_menu(&mut h, "Page 2");
    click(&mut h, "Hide Parent Items");
    assert_eq!(shown(&h), [true, false, false, true]);
    // One spread that hides them and one that shows them.
    click(&mut h, "Page 1");
    click_mods(&mut h, "Page 2", Modifiers::SHIFT);
    parent_pages_menu(&mut h, "Page 2");
    assert!(h.query_by_label("Hide Parent Items").is_some());
    key(&mut h, Key::Escape);
    key(&mut h, Key::Escape);
    click(&mut h, "Page 3");
    parent_pages_menu(&mut h, "Page 3");
    click(&mut h, "Show Parent Items");
    assert_eq!(shown(&h), [true; 4]);
    h.state_mut().run("layout.pages.applyParent", json!({"pages": [3], "parent": null})).unwrap();
    steps(&mut h, 3);
    parent_pages_menu(&mut h, "Page 4");
    assert!(h.get_by_label("Hide Parent Items").accesskit_node().is_disabled());
}

/// The rows of Layout › Pages, which give no parameters, act on what the panel has selected.
#[test]
fn the_layout_menu_acts_on_the_selection_of_the_panel() {
    let choose = |h: &mut Installed, id: &str| {
        crate::menus::activate(h.state_mut(), id, &serde_json::Value::Null);
        steps(h, 4);
    };
    let shown = |h: &Installed, parent: usize| document(h).parents[parent].pages.iter().map(|page| page.show_parent_items).collect::<Vec<_>>();
    let mut h = panel(4, true, 1, true);
    click(&mut h, "Page 2");
    choose(&mut h, "layout.parents.fromSpread");
    assert_eq!((prefixes(&h).as_str(), chosen(&h).as_str(), document(&h).parents[1].pages.len()), ("AB", "B", 2));
    for show in [false, true] {
        choose(&mut h, "layout.pages.parentItems");
        assert_eq!(shown(&h, 1), [show; 2], "on the selected parent");
    }
    choose(&mut h, "layout.parents.duplicate");
    assert_eq!((prefixes(&h).as_str(), chosen(&h).as_str()), ("ABC", "C"));
    click_mods(&mut h, "B-Parent", Modifiers::COMMAND);
    choose(&mut h, "layout.parents.delete");
    assert_eq!((prefixes(&h).as_str(), chosen(&h).as_str()), ("A", ""));

    let before = document(&h);
    for id in ["layout.parents.delete", "layout.parents.duplicate"] {
        choose(&mut h, id);
        assert_eq!(document(&h), before, "{id} without a selected parent");
        assert!(status(&h).contains("Select a parent"), "{id}: {}", status(&h));
    }
    let pages = |h: &Installed| document(h).pages().map(|(_, _, page)| page.show_parent_items).collect::<Vec<_>>();
    click(&mut h, "Page 2");
    choose(&mut h, "layout.pages.parentItems");
    assert_eq!(pages(&h), [true, false, false, true], "on the spread of the selected page");
    h.state_mut().run("layout.parents.edit", json!({"on": true, "parent": "A"})).unwrap();
    steps(&mut h, 3);
    click(&mut h, "Page 2");
    choose(&mut h, "layout.pages.parentItems");
    assert_eq!(pages(&h), [true; 4], "a page picked while a parent is edited goes before that parent");
}

/// Layout › Pages › Hide or Show Parent Items changes nothing where the panel's row is disabled, and says why.
#[test]
fn the_layout_row_hides_nothing_without_a_parent_behind() {
    let mut h = panel(2, false, 2, true);
    h.state_mut().run("layout.pages.applyParent", json!({"pages": [1], "parent": null})).unwrap();
    steps(&mut h, 3);
    let before = document(&h);
    for (picked, why) in [(&["Page 2"][..], "has a parent"), (&["A-Parent"], "This parent"), (&["A-Parent", "B-Parent"], "None of these parents")] {
        click(&mut h, picked[0]);
        for more in &picked[1..] {
            click_mods(&mut h, more, Modifiers::SHIFT);
        }
        crate::menus::activate(h.state_mut(), "layout.pages.parentItems", &serde_json::Value::Null);
        steps(&mut h, 4);
        assert_eq!(document(&h), before, "{picked:?}: {}", status(&h));
        assert!(status(&h).contains(why), "{picked:?}: {}", status(&h));
        let open = if picked[0] == "Page 2" { parent_pages_menu } else { right_click };
        open(&mut h, picked[0]);
        assert!(h.get_by_label("Hide Parent Items").accesskit_node().is_disabled(), "{picked:?}");
        key(&mut h, Key::Escape);
        key(&mut h, Key::Escape);
    }
}

/// Color Label and Hide Parent Items act on every selected parent in one step, from the menu of one of them and from
/// Layout › Pages; the menu of a parent that is not selected acts on that one alone.
#[test]
fn the_label_and_the_hidden_items_are_set_on_every_selected_parent() {
    /// The prefixes of the parents that hide their base's items, and of those with a colour label.
    fn set(h: &Installed) -> [String; 2] {
        let doc = document(h);
        let of = |test: fn(&designcraft_doc::Spread) -> bool| {
            doc.parents.iter().filter(|sp| test(sp)).filter_map(|sp| sp.parent.as_ref().map(|info| info.prefix.clone())).collect()
        };
        [
            of(|sp| sp.pages.iter().all(|page| !page.show_parent_items)),
            of(|sp| sp.parent.as_ref().is_some_and(|info| info.color_label.is_some())),
        ]
    }
    let none = ["", ""];
    for vertical in [true, false] {
        let mut h = panel(2, false, 4, vertical);
        for parent in ["B", "C", "D"] {
            h.state_mut().run("layout.parents.options", json!({"parent": parent, "basedOn": "A"})).unwrap();
        }
        steps(&mut h, 3);
        click(&mut h, "B-Parent");
        click_mods(&mut h, "D-Parent", Modifiers::SHIFT);

        right_click(&mut h, "C-Parent");
        click(&mut h, "Hide Parent Items");
        assert_eq!(set(&h), ["BCD", ""], "list: {vertical}");
        undo(&mut h);
        assert_eq!(set(&h), none, "one step");
        crate::menus::activate(h.state_mut(), "layout.pages.parentItems", &serde_json::Value::Null);
        steps(&mut h, 4);
        assert_eq!(set(&h), ["BCD", ""], "from the Layout menu, list: {vertical}");
        undo(&mut h);

        right_click(&mut h, "C-Parent");
        for row in ["Page Attributes", "Color Label", "Teal"] {
            click(&mut h, row);
        }
        assert_eq!(set(&h), ["", "BCD"], "list: {vertical}");
        undo(&mut h);
        assert_eq!(set(&h), none, "one step");

        click(&mut h, "B-Parent");
        right_click(&mut h, "D-Parent");
        click(&mut h, "Hide Parent Items");
        assert_eq!(set(&h), ["D", ""], "D is not selected, list: {vertical}");
    }
}

/// Of several targets, those without parent items neither decide between Hide and Show nor change.
#[test]
fn a_target_without_parent_items_does_not_count() {
    let activate = |h: &mut Installed| {
        crate::menus::activate(h.state_mut(), "layout.pages.parentItems", &serde_json::Value::Null);
        steps(h, 4);
    };
    // B is based on A and hides its items; A has no base.
    let mut h = panel(2, false, 2, true);
    h.state_mut().run("layout.parents.options", json!({"parent": "B", "basedOn": "A"})).unwrap();
    h.state_mut().run("layout.pages.parentItems", json!({"parent": "B", "show": false})).unwrap();
    steps(&mut h, 3);
    click(&mut h, "A-Parent");
    click_mods(&mut h, "B-Parent", Modifiers::SHIFT);
    activate(&mut h);
    let doc = document(&h);
    let parents: Vec<bool> = doc.parents.iter().map(|sp| sp.pages[0].show_parent_items).collect();
    // Page 1 has no parent; page 2 hides its parent's items.
    let mut h = panel(2, false, 1, true);
    h.state_mut().run("layout.pages.applyParent", json!({"pages": [0], "parent": null})).unwrap();
    h.state_mut().run("layout.pages.parentItems", json!({"pages": [1], "show": false})).unwrap();
    steps(&mut h, 3);
    click(&mut h, "Page 1");
    click_mods(&mut h, "Page 2", Modifiers::SHIFT);
    activate(&mut h);
    let pages: Vec<bool> = document(&h).pages().map(|(_, _, page)| page.show_parent_items).collect();
    assert_eq!((parents, pages), (vec![true; 2], vec![true; 2]), "the hidden one is shown, the other stays as it was");
}

/// While only a parent shows as selected, nothing deletes the current page, however that state came about: the panel
/// menu's rows are disabled, and Layout › Pages › Delete Page says to select pages. A page that shows as selected goes.
#[test]
fn only_a_page_that_shows_as_selected_is_deleted() {
    use crate::panels::pages::menu::MenuEntry;
    /// Whether the panel menu's Delete Page and Delete Spread are enabled.
    fn rows(h: &Installed) -> Vec<bool> {
        let doc = document(h);
        let entries = crate::panels::pages::panel_entries(h.state(), &doc, &doc.layouts()).unwrap();
        let row = |entry: &MenuEntry| match entry {
            MenuEntry::Item { label, enabled, .. } if ["Delete Page", "Delete Spread"].contains(&label.as_str()) => Some(*enabled),
            _ => None,
        };
        entries.iter().filter_map(row).collect()
    }
    let deletes_nothing = |h: &mut Installed, when: &str| {
        assert_eq!((chosen(h).as_str(), selected(h, "Page 1"), selected(h, "Page 2")), ("A", false, false), "{when}");
        let rows = rows(h);
        assert!(!rows.is_empty() && !rows.contains(&true), "{when}: {rows:?}");
        let before = document(h);
        assert!(h.state_mut().run("app.deletePage", json!({})).is_err(), "{when}");
        assert_eq!(document(h), before, "{when}");
    };
    let mut h = panel(5, true, 1, true);
    crate::canvas::go_to_page(h.state_mut(), 1);
    steps(&mut h, 4);
    click(&mut h, "A-Parent");
    deletes_nothing(&mut h, "after a click");
    for (id, params) in [("file.new", json!({"pages": 2, "facingPages": false})), ("file.activate", json!({"index": 0}))] {
        h.state_mut().run(id, params).unwrap();
        steps(&mut h, 4);
    }
    deletes_nothing(&mut h, "after a document switch");
    for on in [true, false] {
        h.state_mut().run("layout.parents.edit", json!({"on": on})).unwrap();
        steps(&mut h, 4);
    }
    crate::canvas::go_to_page(h.state_mut(), 1);
    steps(&mut h, 4);
    deletes_nothing(&mut h, "after Edit Parents");

    click(&mut h, "Page 2");
    click_mods(&mut h, "Page 4", Modifiers::COMMAND);
    h.state_mut().run("app.deletePage", json!({})).unwrap();
    steps(&mut h, 3);
    assert_eq!(document(&h).page_count(), 3, "both selected pages went");
}
