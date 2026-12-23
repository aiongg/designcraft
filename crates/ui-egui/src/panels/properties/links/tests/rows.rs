//! The rows of the Links panel, their selection in documents with the same ids, and what Update Link says.

use super::*;

type DocId = (u64, u64);

fn doc_id(h: &Harness<'_, DesignApp>) -> DocId {
    h.state().session.active().map(|st| (st.uid, st.identity_epoch)).unwrap()
}

fn select(h: &mut Harness<'_, DesignApp>, items: Vec<ItemId>) {
    h.state_mut().session.active_mut().unwrap().selection.items = items;
    idle(h, 3);
}

/// Item `item` shows graphic `asset`.
fn share(app: &mut DesignApp, item: ItemId, asset: AssetId) {
    let doc = Arc::make_mut(&mut app.session.doc_mut().unwrap().doc);
    let Content::Graphic(shown) = &mut doc.item_mut(item).unwrap().content else { panic!("a graphic") };
    shown.asset = asset;
}

/// The three graphics of [`graphics`] with the first two placements in one group and nothing selected.
fn grouped() -> (DesignApp, Vec<ItemId>, Vec<AssetId>) {
    let (mut app, items, assets) = graphics();
    share(&mut app, items[1], assets[0]);
    app.session.active_mut().unwrap().selection.items.clear();
    (app, items, assets)
}

/// A PDF of `pages` pages, `width` points wide.
fn pdf(pages: u32, width: u32) -> Vec<u8> {
    let mut s = designcraft_engine::Session::new();
    s.execute("file.new", &json!({"pages": pages, "width": width, "height": 100, "facingPages": false})).unwrap();
    let r = s.execute("file.exportPdf", &json!({})).unwrap();
    designcraft_engine::cmd::base64_decode(r["base64"].as_str().unwrap())
}

/// An embedded graphic that remembers a file on another computer is embedded and nothing else: the reason why such a link
/// isn't followed belongs to a missing one.
#[test]
fn links_an_embedded_graphic_with_a_refused_link_says_it_is_embedded() {
    let mut app = app();
    let (_, asset) = add_graphic(&mut app, (72, 72), "logo.svg", None);
    let tip = |app: &mut DesignApp, storage: Storage| {
        let doc = Arc::make_mut(&mut app.session.doc_mut().unwrap().doc);
        let a = Arc::make_mut(doc.assets.get_mut(&asset).unwrap());
        (a.link, a.link_hash, a.storage) = (Some("//server/art/logo.svg".into()), Some("0".into()), storage);
        let st = app.session.active().unwrap();
        let values = designcraft_engine::cmd::preview_document_links(&st.doc, &app.session.cache, None);
        let model = Model::new(&Arc::new(values), None, "");
        let (status, tip) = model.find(LinkKey::Asset(asset)).unwrap().status.clone().unwrap();
        (status.id(), tip)
    };
    let (status, reason) = tip(&mut app, Storage::Linked);
    assert!(status == "missing" && reason.contains("another computer"), "{status}: {reason}");
    let (status, words) = tip(&mut app, Storage::Embedded);
    assert_eq!(status, "embedded");
    assert!(words.starts_with("Embedded"), "{words}");
}

/// A graphic with one object and, on an earlier page, the picture of a table cell is a flat row named like its object.
#[test]
fn links_a_row_keeps_its_objects_name_when_a_cell_picture_comes_first() {
    let values = vec![json!({"asset": 1, "name": "one.png", "status": "ok", "uses": [
        {"id": null, "name": "", "page": "1", "pageIndex": 0},
        {"id": 11, "name": "Cover", "page": "3", "pageIndex": 2}]})];
    let model = Model::new(&Arc::new(values), None, "");
    let row = model.find(LinkKey::Asset(AssetId(1))).unwrap();
    assert!(row.children.is_empty());
    assert_eq!(row.name, "Cover");
}

/// Two pages of one PDF and a PDF of that name in another folder, whose own folder has the same name.
#[test]
fn links_files_of_one_name_are_told_apart_also_when_one_is_listed_twice() {
    let listed = |id: u64, path: &str| json!({"asset": id, "name": "catalog.pdf", "path": path, "status": "ok", "uses": [{"id": id + 10, "page": "1", "pageIndex": 0}]});
    let values = vec![listed(1, "/a/art/catalog.pdf"), listed(2, "/a/art/catalog.pdf"), listed(3, "/b/art/catalog.pdf")];
    let model = Model::new(&Arc::new(values), None, "");
    let caption = |id: u64| model.find(LinkKey::Asset(AssetId(id))).unwrap().caption();
    assert_ne!(caption(1), caption(3), "two different files read the same");
}

/// Another document with the same ids, and the same document after a revert, have a selection and open groups of their
/// own.
#[test]
fn links_selection_and_open_groups_belong_to_one_document() {
    let (app, items, assets) = grouped();
    let mut h = harness(app);
    select(&mut h, vec![items[1]]);
    assert_eq!((picked(&h), rows(&h).len()), (vec![LinkKey::Item(items[1])], 4));

    let same_ids = h.state().session.active().unwrap().doc.as_ref().clone();
    h.state_mut().run("file.new", json!({})).unwrap();
    let other = h.state_mut().session.active_mut().unwrap();
    other.doc = Arc::new(same_ids.clone());
    other.bump_revision();
    idle(&mut h, 3);
    assert_eq!((picked(&h), rows(&h).len()), (Vec::new(), 2), "nothing is selected or open in the other document");
    pick(&mut h, "embedded.svg");
    assert_eq!(picked(&h), [LinkKey::Asset(assets[2])]);

    h.state_mut().session.set_active(0);
    idle(&mut h, 3);
    assert_eq!((picked(&h), rows(&h).len()), (vec![LinkKey::Item(items[1])], 4), "back in the first one");

    let mut reverted = designcraft_engine::DocState::new(same_ids, None);
    reverted.uid = doc_id(&h).0;
    *h.state_mut().session.active_mut().unwrap() = reverted;
    idle(&mut h, 3);
    assert_eq!((picked(&h), rows(&h).len()), (Vec::new(), 2), "after a revert");

    h.state_mut().session.set_active(1);
    idle(&mut h, 3);
    assert_eq!(picked(&h), [LinkKey::Asset(assets[2])]);
}

/// The group loses its other placement: the selected one is a flat row and stays selected.
#[test]
fn links_a_placement_left_alone_stays_selected_as_its_graphics_row() {
    let (app, items, assets) = grouped();
    let mut h = harness(app);
    let doc = doc_id(&h);
    h.state_mut().ui.lists.links.of(doc).set(vec![LinkKey::Asset(assets[2]), LinkKey::Item(items[1])]);
    idle(&mut h, 3);
    h.state_mut().run("edit.clear", json!({"ids": [items[0].0]})).unwrap();
    idle(&mut h, 3);
    assert_eq!(rows(&h).len(), 2);
    assert_eq!(picked(&h), [LinkKey::Asset(assets[2]), LinkKey::Asset(assets[0])]);
    h.state_mut().run("edit.undo", json!({})).unwrap();
    idle(&mut h, 3);
    assert!(rows(&h).iter().any(|row| row.contains("2 placements")), "{:?}", rows(&h));
}

/// A group the user closes stays closed while the canvas selection inside it stays; selecting another placement opens it.
#[test]
fn links_a_closed_group_opens_again_only_for_another_selection() {
    let (app, items, _) = grouped();
    let mut h = harness(app);
    select(&mut h, vec![items[1]]);
    assert_eq!(rows(&h).len(), 4);
    let doc = doc_id(&h);
    h.state_mut().ui.links_views.of(doc).open.clear();
    idle(&mut h, 5);
    assert_eq!(rows(&h).len(), 2, "it stays closed");
    select(&mut h, vec![items[0]]);
    assert_eq!((picked(&h), rows(&h).len()), (vec![LinkKey::Item(items[0])], 4));
}

/// The page number is a link to the graphic: it goes there and selects the row, as the row's own click would.
#[test]
fn links_a_press_on_a_page_number_goes_to_the_graphic_of_its_row() {
    let (app, items, assets) = many(3);
    let mut h = harness(app);
    let line = row(&h, &numbered(1));
    let page = h.query_all_by_role(Role::Link).map(|n| n.rect()).find(|rect| line.contains(rect.center())).expect("the page is a link");
    click_at(&mut h, page);
    assert_last_command(h.state(), "links.goTo", json!({"item": items[1].0}));
    assert_eq!(h.state().session.active().unwrap().selection.items, vec![items[1]]);
    assert_eq!(picked(&h), [LinkKey::Asset(assets[1])]);
}

/// Two clicks at `at`, close enough in time to be a double click: each click's press and release share a frame.
fn double_click(h: &mut Harness<'_, DesignApp>, at: egui::Pos2) {
    frame(h, Some(Event::PointerMoved(at)));
    for _ in 0..2 {
        let button = |pressed| Event::PointerButton { pos: at, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
        h.input_mut().events.push(button(true));
        frame(h, Some(button(false)));
    }
    idle(h, 3);
}

/// A double click on a row shows or hides Link Info, also on a group and on one of several selected rows; on the page
/// number it goes to the graphic, as one click does.
#[test]
fn links_a_double_click_on_a_row_hides_or_shows_link_info_and_goes_nowhere() {
    let (app, items, assets) = grouped();
    let mut h = harness(app);
    let doc = doc_id(&h);
    let went = command_count(h.state(), "links.goTo");
    let shown = |h: &Harness<'_, DesignApp>| h.state().ui.links_info_shown;
    let was = shown(&h);

    let single = row(&h, "embedded.svg");
    double_click(&mut h, single.center());
    assert_eq!((shown(&h), picked(&h)), (!was, vec![LinkKey::Asset(assets[2])]), "a row that wasn't selected");

    h.state_mut().ui.lists.links.of(doc).set(vec![LinkKey::Asset(assets[2]), LinkKey::Asset(assets[0])]);
    idle(&mut h, 3);
    let group = row(&h, "photo.svg");
    double_click(&mut h, group.center());
    assert_eq!((shown(&h), picked(&h)), (was, vec![LinkKey::Asset(assets[0])]), "a group, one of two selected rows");
    assert_eq!(command_count(h.state(), "links.goTo"), went);
    assert!(h.state().session.active().unwrap().selection.items.is_empty());

    let line = row(&h, "photo.svg");
    let page = h.query_all_by_role(Role::Link).map(|n| n.rect()).find(|rect| line.contains(rect.center())).expect("the page is a link");
    double_click(&mut h, page.center());
    assert_eq!(shown(&h), was, "the page number is no part of the row's double click");
    assert!(command_count(h.state(), "links.goTo") > went);
    assert_eq!(h.state().session.active().unwrap().selection.items, vec![items[0]]);
}

/// A double click on the Modified icon updates that link alone, also while others are selected; once it is up to date the
/// same spot shows or hides Link Info.
#[test]
fn links_a_double_click_on_the_modified_icon_updates_that_link() {
    let (app, _, a, b) = linked_stories();
    let mut h = harness(app);
    let doc = doc_id(&h);
    h.state_mut().ui.lists.links.of(doc).set(vec![LinkKey::LinkedStory(a), LinkKey::LinkedStory(b)]);
    idle(&mut h, 3);
    let (was, steps) = (h.state().ui.links_info_shown, undo(h.state()));
    let mut lines: Vec<egui::Rect> = h.query_all_by_role(Role::TreeItem).map(|n| n.rect()).collect();
    lines.sort_by(|a, b| a.top().total_cmp(&b.top()));
    let icon = egui::pos2(header(&h, "Status").unwrap().center().x, lines[1].center().y);
    double_click(&mut h, icon);
    assert_last_command(h.state(), "content.update", json!({"ids": [b.0]}));
    assert_eq!((text(h.state(), a).as_str(), text(h.state(), b).as_str()), ("Original", "Revised"));
    assert_eq!((undo(h.state()), h.state().ui.links_info_shown), (steps + 1, was));

    idle(&mut h, 3);
    double_click(&mut h, icon);
    assert_eq!((undo(h.state()), h.state().ui.links_info_shown), (steps + 1, !was));
}

/// The arrows beside Link Info select the link before or after the one it shows, in the order the list has on the screen,
/// and leave the canvas alone. They are off at the list's ends and without a link.
#[test]
fn links_the_arrows_beside_link_info_select_the_link_before_or_after() {
    let (app, items, assets) = grouped();
    let mut h = harness(app);
    let doc = doc_id(&h);
    let (group, single) = (LinkKey::Asset(assets[0]), LinkKey::Asset(assets[2]));
    let [first, second] = [items[0], items[1]].map(LinkKey::Item);
    let off = |h: &Harness<'_, DesignApp>| ["Previous Link", "Next Link"].map(|label| button(h, label).facts.unwrap().disabled);
    let step = |h: &mut Harness<'_, DesignApp>, label: &str| {
        let rect = button(h, label).rect;
        click_at(h, rect);
        picked(h)
    };
    assert_eq!(off(&h), [true, true], "nothing is selected");

    pick(&mut h, "photo.svg");
    assert_eq!(off(&h), [true, false], "the first link");
    assert_eq!(step(&mut h, "Next Link"), [single], "past the closed group");
    assert_eq!(off(&h), [false, true], "the last link");

    h.state_mut().ui.links_views.of(doc).open.insert(group);
    idle(&mut h, 3);
    assert_eq!(step(&mut h, "Previous Link"), [second]);
    assert_eq!(step(&mut h, "Previous Link"), [first]);
    h.state_mut().ui.links_views.of(doc).open.clear();
    idle(&mut h, 3);
    assert_eq!(picked(&h), [first], "a placement in a closed group stays selected");
    assert_eq!(step(&mut h, "Next Link"), [single]);

    // Of several rows the lead counts: the group, which sorting by name puts last.
    h.state_mut().ui.links_views.of(doc).sort = Some(columns::next_sort(None, &columns::Column::Name.key()));
    h.state_mut().ui.lists.links.of(doc).set(vec![single, group]);
    idle(&mut h, 3);
    assert_eq!(off(&h), [false, true], "sorted by name");
    assert_eq!(step(&mut h, "Previous Link"), [single]);
    assert_eq!(command_count(h.state(), "links.goTo"), 0);
    assert!(h.state().session.active().unwrap().selection.items.is_empty());
}

/// The list scrolls to the link an arrow selects, a screen reader hears its name, and the arrow keeps the keyboard focus.
#[test]
fn links_an_arrow_beside_link_info_scrolls_the_list_and_can_be_pressed_again_by_key() {
    let (app, _, assets) = many(40);
    let mut h = harness(app);
    let doc = doc_id(&h);
    pick(&mut h, &numbered(0));
    let next = button(&h, "Next Link").id;
    for _ in 0..20 {
        if h.ctx.memory(|m| m.focused()) != Some(next) {
            key(&mut h, Key::Tab);
        }
    }
    assert_eq!(h.ctx.memory(|m| m.focused()), Some(next), "Tab reaches the arrow");
    let _ = craft_ui::runtime::frame::take_output(&h.ctx);
    for _ in 0..21 {
        key(&mut h, Key::Enter);
    }
    let said = craft_ui::runtime::frame::take_output(&h.ctx).announcements;
    assert_eq!(picked(&h), [LinkKey::Asset(assets[21])]);
    let area: egui::Rect = h.ctx.data(|d| d.get_temp(pass::area_memory(doc))).unwrap();
    assert!(area.expand(0.5).contains_rect(row(&h, &numbered(21))), "{:?}", rows(&h));
    assert!(said.iter().any(|text| text.contains(&numbered(21))), "{said:?}");
}

/// The question about edited text was asked of one document; answered over another one with the same ids, it must not
/// replace that one's text.
#[test]
fn links_the_update_question_acts_on_the_document_it_was_asked_of() {
    let dir = tempfile::tempdir().unwrap();
    let linked = |app: &mut DesignApp, name: &str| {
        let path = dir.path().join(name);
        std::fs::write(&path, "One").unwrap();
        let r = app.run("file.place", json!({"path": path.to_string_lossy(), "link": true, "rect": [72, 72, 300, 200]})).unwrap();
        let story = StoryId(r["story"].as_u64().unwrap());
        app.run("story.setText", json!({"story": story.0, "text": format!("Mine, {name}")})).unwrap();
        std::fs::write(&path, "From the file").unwrap();
        story
    };
    let mut app = app();
    let first = linked(&mut app, "a.txt");
    app.run("file.new", json!({"title": "Other"})).unwrap();
    let second = linked(&mut app, "b.txt");
    assert_eq!(first, second, "the two documents use the same ids");

    app.session.set_active(0);
    menu::run(&mut app, Run::Update(json!({"story": first.0})));
    assert_eq!(app.ui.dialog.as_ref().map(|d| d.id.as_str()), Some("updateLink"));
    app.session.set_active(1);
    let _ = crate::dialogs::confirm(&mut app);
    assert_eq!(text(&app, second), "Mine, b.txt", "the other document's text");
    assert!(app.ui.status.contains("nothing was changed"), "{}", app.ui.status);

    // Nor may it when its own document was reverted meanwhile: the ids may name other things.
    app.session.set_active(0);
    menu::run(&mut app, Run::Update(json!({"story": first.0})));
    let st = app.session.active_mut().unwrap();
    let mut reverted = designcraft_engine::DocState::new(st.doc.as_ref().clone(), None);
    reverted.uid = st.uid;
    *st = reverted;
    assert!(crate::dialogs::confirm(&mut app).is_err());
    assert_eq!(text(&app, first), "Mine, a.txt");
}

/// Two PDFs lost the page they show: the status line names both, and nothing changes.
#[test]
fn links_update_reports_every_graphic_it_left_as_it_was() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = app();
    let mut assets = Vec::new();
    for (name, width) in [("one.pdf", 200), ("two.pdf", 210)] {
        let path = dir.path().join(name);
        std::fs::write(&path, pdf(2, width)).unwrap();
        app.run("selection.set", json!({"ids": []})).unwrap();
        let r = app.run("file.place", json!({"path": path.to_string_lossy(), "spread": 0})).unwrap();
        let asset = AssetId(r["asset"].as_u64().unwrap());
        let doc = Arc::make_mut(&mut app.session.doc_mut().unwrap().doc);
        Arc::make_mut(doc.assets.get_mut(&asset).unwrap()).page = 1;
        std::fs::write(&path, pdf(1, width + 50)).unwrap();
        assets.push(asset.0);
    }
    let steps = undo(&app);
    let r = run_update_links(&mut app, json!({"assets": assets})).unwrap();
    assert_eq!((&r["updated"], undo(&app)), (&json!(0), steps), "{r}");
    let status = &app.ui.status;
    assert!(status.contains("one.pdf") && status.contains("two.pdf"), "{status}");
}
