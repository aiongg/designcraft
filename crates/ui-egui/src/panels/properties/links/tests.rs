//! The Links panel in a window of its own: the real panel, pointer and keys, with documents held in memory.

use super::menu::{Actions, Entry, Part, Run};
use super::rows::Model;
use super::*;
use designcraft_doc::{Asset, AssetData, AssetId, Content, Graphic, ItemId, Storage, StoryId, TextFileLink};
use egui::accesskit::Role;
use egui::{Event, Key, Modifiers, PointerButton, vec2};
use egui_kittest::{
    Harness,
    kittest::{NodeT, Queryable},
};
use std::sync::Arc;

mod rows;

const SVG: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" width="32" height="32"><rect width="32" height="32" fill="#4488cc"/></svg>"##;

fn app() -> DesignApp {
    let mut app = DesignApp::new(designcraft_engine::Session::new(), crate::Services::default());
    app.run("file.new", json!({"title": "Links actions"})).unwrap();
    app.answer_dialogs(crate::app::file_dialogs::testing::answer_with(None));
    app
}

/// Puts a graphic named `name`, linked to `path` or embedded, in a new frame at `at`. The SVG bytes and all document
/// content are in memory; none of these fixtures writes a file.
fn add_graphic(app: &mut DesignApp, at: (u64, u64), name: &str, path: Option<&str>) -> (ItemId, AssetId) {
    let (x, y) = at;
    let item = ItemId(app.run("frame.create", json!({"rect": [x, y, x + 72, y + 72]})).unwrap()["id"].as_u64().unwrap());
    let doc = Arc::make_mut(&mut app.session.doc_mut().unwrap().doc);
    let asset = AssetId(doc.alloc());
    doc.assets.insert(
        asset,
        Arc::new(Asset {
            id: asset,
            name: name.into(),
            mime: "image/svg+xml".into(),
            link: path.map(str::to_owned),
            storage: if path.is_some() { Storage::Linked } else { Storage::Embedded },
            data: AssetData::embedded(SVG.to_vec()),
            pixels: Some((32, 32)),
            ..Default::default()
        }),
    );
    doc.item_mut(item).unwrap().content = Content::Graphic(Graphic {
        transparency: Default::default(),
        layer_options: None,
        asset,
        size: (72.0, 72.0),
        xf: designcraft_geom::Affine::IDENTITY,
        clip: None,
        auto_fit: Default::default(),
        fit_align: 4,
        content_aware: false,
        center_in_frame: false,
        display: Default::default(),
        crop: [0.0; 4],
        wrap: Default::default(),
        fill: Default::default(),
        color: None,
    });
    (item, asset)
}

/// Two linked graphics of one name and an embedded one. Relative sources in an unsaved document are refused before
/// filesystem access.
fn graphics() -> (DesignApp, Vec<ItemId>, Vec<AssetId>) {
    let mut app = app();
    let placed = [(72, "photo.svg", Some("studio-a/photo.svg")), (172, "photo.svg", Some("studio-b/photo.svg")), (272, "embedded.svg", None)]
        .map(|(x, name, path)| add_graphic(&mut app, (x, 72), name, path));
    let (items, assets) = placed.into_iter().unzip();
    (app, items, assets)
}

/// The name of the graphic at `at` in [`many`].
fn numbered(at: usize) -> String {
    format!("{at:02}.svg")
}

/// A document with `count` embedded graphics, more than the list shows at once, and nothing selected. Their statuses
/// are known without a look at any file.
fn many(count: usize) -> (DesignApp, Vec<ItemId>, Vec<AssetId>) {
    let mut app = app();
    let placed = (0..count).map(|at| add_graphic(&mut app, (72 + 80 * (at as u64 % 5), 72 + 80 * (at as u64 / 5)), &numbered(at), None));
    let (items, assets) = placed.collect::<Vec<_>>().into_iter().unzip();
    app.run("selection.set", json!({"ids": []})).unwrap();
    (app, items, assets)
}

fn linked_stories() -> (DesignApp, StoryId, StoryId, StoryId) {
    let mut app = app();
    let parent = StoryId(
        app.run("frame.create", json!({"rect": [72, 72, 200, 140], "content": "text", "text": "Original"})).unwrap()["story"].as_u64().unwrap(),
    );
    let a = StoryId(app.run("story.placeAndLink", json!({"story": parent.0, "rect": [72, 160, 200, 230]})).unwrap()["story"].as_u64().unwrap());
    let b = StoryId(app.run("story.placeAndLink", json!({"story": parent.0, "rect": [72, 250, 200, 320]})).unwrap()["story"].as_u64().unwrap());
    app.run("story.setText", json!({"story": parent.0, "text": "Revised"})).unwrap();
    (app, parent, a, b)
}

fn region() -> egui::Id {
    egui::Id::NULL.with("ui223_links_test_region")
}

/// A real Arabic face is an explicit fixture precondition, not a synthetic glyph map. The licensed face comes first:
/// the craft-fonts Arabic face the build pins (the face the app itself draws Arabic interface text with), so the
/// test reads the same glyphs on every runner whatever fonts its OS has. A build without craft-fonts falls back to
/// the OS's own Arabic face. Either way it keeps the app's current definitions and adds the face with the app's
/// FontDb and baseline-aware fallback API.
fn install_arabic_fixture(ctx: &egui::Context, language: &str) {
    #[cfg(target_os = "macos")]
    let system = "Geeza Pro";
    #[cfg(target_os = "windows")]
    let system = "Segoe UI";
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    let system = "DejaVu Sans";
    let db = designcraft_fonts::FontDb::global();
    let craft = designcraft_fonts::CRAFT_FONTS.iter().find(|f| f.scripts.contains(&"Arab") && f.style == "Regular");
    let family = match craft {
        Some(font) => {
            db.add_font(font.bytes.to_vec());
            font.family
        }
        None => system,
    };
    assert!(
        db.has_family(family),
        "the Arabic fixture needs the craft-fonts Arabic face (CRAFT_FONTS_DIR) or the installed {system}; do not skip Arabic or substitute tofu"
    );
    let face = db.face(family, "Regular");
    assert!(face.family.eq_ignore_ascii_case(family), "the named fixture must resolve to {family}, not {}", face.family);
    assert!(!face.is_placeholder() && face.covers('\u{0627}'), "the Arabic face must contain a real alef glyph");
    for key in ["Name", "Status", "Page", "Relink…", "Go To Link", "Update Link", "Embedded", "Missing", "No placed graphics."] {
        for c in crate::i18n::tr(language, key).chars().filter(|c| designcraft_fonts::is_rtl(*c) && c.is_alphabetic()) {
            assert!(face.covers(c), "{family} lacks the real glyph U+{:04X} from {key}", u32::from(c));
        }
    }
    let mut definitions = ctx.fonts(|fonts| fonts.definitions().clone());
    let fallback = crate::theme::SystemFont::new("Arab", face.family.clone(), face.data().to_vec(), face.index());
    crate::theme::add_system_fallbacks(&mut definitions, &[fallback], language);
    ctx.set_fonts(definitions);
    eprintln!(
        "Arabic fixture: real existing {} {}, face {}, {} font bytes, explicit Links alphabetic-glyph coverage checked",
        face.family,
        face.style,
        face.index(),
        face.data().len()
    );
}

/// Real production panel, runtime hooks and input hook, but no desktop window or native chooser.
fn harness(app: DesignApp) -> Harness<'static, DesignApp> {
    harness_of(app, vec2(500.0, 700.0), |app, ui| {
        let _ = craft_ui_widgets::runtime::inspect::record(ui, region(), |ui| links_panel(app, ui));
    })
}

/// [`harness`] around what `show` draws, in a window of `size`.
fn harness_of(mut app: DesignApp, size: egui::Vec2, show: fn(&mut DesignApp, &mut egui::Ui)) -> Harness<'static, DesignApp> {
    let ctx = egui::Context::default();
    app.install_framework(&ctx);
    let mut ready = false;
    let mut locale_fonts_ready = false;
    let mut h = Harness::builder().with_context(ctx).with_size(size).build_ui_state(
        move |ui, app: &mut DesignApp| {
            if !ready {
                crate::theme::install_fonts(ui.ctx(), &app.ui.language);
                crate::theme::apply(ui.ctx(), &crate::theme::default_tokens());
                ready = true;
                return;
            }
            if !locale_fonts_ready {
                locale_fonts_ready = true;
                if app.ui.language == "ar" {
                    install_arabic_fixture(ui.ctx(), &app.ui.language);
                    return;
                }
            }
            show(app, ui);
            crate::dialogs::show(app, ui.ctx());
        },
        app,
    );
    h.input_mut().max_texture_side = Some(8192);
    idle(&mut h, 3);
    h
}

fn frame(h: &mut Harness<'_, DesignApp>, event: Option<Event>) {
    let mut raw = std::mem::take(h.input_mut());
    if let Some(event) = event {
        raw.events.push(event);
    }
    let ctx = h.ctx.clone();
    h.state_mut().raw_input_hook(&ctx, &mut raw);
    *h.input_mut() = raw;
    h.step();
}

fn idle(h: &mut Harness<'_, DesignApp>, frames: usize) {
    for _ in 0..frames {
        frame(h, None);
    }
}

fn press_at(h: &mut Harness<'_, DesignApp>, rect: egui::Rect, button: PointerButton) {
    let pos = rect.center();
    frame(h, Some(Event::PointerMoved(pos)));
    for pressed in [true, false] {
        frame(h, Some(Event::PointerButton { pos, button, pressed, modifiers: Modifiers::NONE }));
    }
    idle(h, 3);
}

fn click_at(h: &mut Harness<'_, DesignApp>, rect: egui::Rect) {
    press_at(h, rect, PointerButton::Primary);
}

fn click(h: &mut Harness<'_, DesignApp>, label: &str) {
    let rect = h.get_by_label(label).rect();
    click_at(h, rect);
}

/// The names of the list's rows, top to bottom, as a screen reader reads them.
fn rows(h: &Harness<'_, DesignApp>) -> Vec<String> {
    let mut rows: Vec<(f32, String)> =
        h.query_all_by_role(Role::TreeItem).map(|n| (n.rect().top(), n.accesskit_node().label().unwrap_or_default())).collect();
    rows.sort_by(|a, b| a.0.total_cmp(&b.0));
    rows.into_iter().map(|(_, name)| name).collect()
}

/// The row whose name starts with `name`.
fn row(h: &Harness<'_, DesignApp>, name: &str) -> egui::Rect {
    h.query_all_by_role(Role::TreeItem)
        .find(|n| n.accesskit_node().label().is_some_and(|label| label.starts_with(name)))
        .unwrap_or_else(|| panic!("no row {name} in {:?}", rows(h)))
        .rect()
}

fn pick(h: &mut Harness<'_, DesignApp>, name: &str) {
    let rect = row(h, name);
    click_at(h, rect);
}

/// Clicks the `at`th row of the list, for linked stories whose texts, and so whose names, are the same.
fn pick_linked(h: &mut Harness<'_, DesignApp>, at: usize) {
    let mut found: Vec<egui::Rect> = h.query_all_by_role(Role::TreeItem).map(|n| n.rect()).collect();
    found.sort_by(|a, b| a.top().total_cmp(&b.top()));
    click_at(h, found[at]);
}

/// A row of the open menu, as a person and a screen reader find it.
#[derive(Debug)]
struct MenuRow {
    rect: egui::Rect,
    disabled: bool,
    focused: bool,
    description: String,
}

/// The row `label` of the open menu. A menu that is closing keeps its rows under a hidden node while it fades.
fn menu_row(h: &Harness<'_, DesignApp>, label: &str) -> Option<MenuRow> {
    let shown = |node: &egui_kittest::Node<'_>| {
        let mut at = Some(node.accesskit_node());
        while let Some(node) = at {
            if node.is_hidden() {
                return false;
            }
            at = node.parent();
        }
        true
    };
    let row = |node: &egui_kittest::Node<'_>| matches!(node.accesskit_node().role(), Role::MenuItem | Role::MenuItemCheckBox);
    h.query_all_by_label(label).find(|node| row(node) && shown(node)).map(|node| MenuRow {
        rect: node.rect(),
        disabled: node.accesskit_node().is_disabled(),
        focused: node.is_focused(),
        description: node.accesskit_node().description().unwrap_or_default(),
    })
}

/// Opens the menu of the row whose name starts with `name`.
fn open_row_menu(h: &mut Harness<'_, DesignApp>, name: &str) {
    let rect = row(h, name);
    press_at(h, rect, PointerButton::Secondary);
}

/// Chooses `label` in the menu of the row whose name starts with `name`.
fn choose(h: &mut Harness<'_, DesignApp>, name: &str, label: &str) {
    open_row_menu(h, name);
    let item = menu_row(h, label).unwrap_or_else(|| panic!("no row {label}"));
    assert!(!item.disabled, "{label}: {}", item.description);
    click_at(h, item.rect);
}

fn header(h: &Harness<'_, DesignApp>, title: &str) -> Option<egui::Rect> {
    h.query_all_by_role_and_label(Role::ColumnHeader, title).next().map(|n| n.rect())
}

fn press_header(h: &mut Harness<'_, DesignApp>, title: &str) {
    let rect = header(h, title).unwrap_or_else(|| panic!("no column {title}"));
    click_at(h, rect);
}

/// The rows selected in the panel, in pick order.
fn picked(h: &Harness<'_, DesignApp>) -> Vec<LinkKey> {
    let app = h.state();
    let doc = app.session.active().map(|st| (st.uid, st.identity_epoch));
    app.ui.lists.links.keys_of(doc).to_vec()
}

fn key(h: &mut Harness<'_, DesignApp>, key: Key) {
    for pressed in [true, false] {
        frame(h, Some(Event::Key { key, physical_key: None, pressed, repeat: false, modifiers: Modifiers::NONE }));
    }
    idle(h, 3);
}

fn button(h: &Harness<'_, DesignApp>, label: &str) -> craft_ui_widgets::runtime::inspect::Element {
    let record = craft_ui_widgets::runtime::inspect::recorded(&h.ctx, region()).unwrap();
    record
        .elements
        .iter()
        .find(|e| matches!(e.component, "Button" | "IconButton") && e.facts.as_ref().and_then(|f| f.name.as_deref()) == Some(label))
        .unwrap()
        .clone()
}

fn undo(app: &DesignApp) -> usize {
    app.session.active().unwrap().history.undo.len()
}
fn text(app: &DesignApp, story: StoryId) -> String {
    app.session.active().unwrap().doc.story(story).unwrap().text.clone()
}
fn command_count(app: &DesignApp, command: &str) -> usize {
    app.session.journal.iter().filter(|(id, _)| id == command).count()
}

fn assert_last_command(app: &DesignApp, command: &str, payload: Value) {
    assert_eq!(app.session.journal.last(), Some(&(command.to_owned(), payload)));
}

#[test]
fn ui223_links_empty_list_drops_the_selected_link_before_undo_restores_it() {
    let (app, items, _) = graphics();
    let mut h = harness(app);
    pick(&mut h, "photo.svg — studio-b");
    assert!(!button(&h, "Go To Link").facts.as_ref().unwrap().disabled);

    let deleted = h.state_mut().run("edit.clear", json!({"ids": items})).unwrap();
    assert_eq!(deleted["deleted"], 3);
    idle(&mut h, 3);
    assert!(h.query_by_label("No placed graphics.").is_some());
    h.state_mut().run("edit.undo", json!({})).unwrap();
    idle(&mut h, 3);
    assert_eq!(rows(&h).len(), 3, "the same links have returned");
    assert!(picked(&h).is_empty() && h.query_by_label("1 selected").is_none(), "the empty list retired the old selection");
    assert!(button(&h, "Go To Link").facts.as_ref().unwrap().disabled, "restoring the links does not select one");

    pick(&mut h, "photo.svg — studio-b");
    let go = button(&h, "Go To Link");
    click_at(&mut h, go.rect);
    assert_last_command(h.state(), "links.goTo", json!({"item": items[1].0}));
}

#[test]
fn ui223_links_pointer_go_to_preserves_same_named_asset_identity() {
    let (app, items, _) = graphics();
    let mut h = harness(app);
    pick(&mut h, "photo.svg — studio-b");
    let steps = undo(h.state());
    let count = command_count(h.state(), "links.goTo");
    let go = button(&h, "Go To Link");
    assert!(!go.facts.as_ref().unwrap().disabled);
    click_at(&mut h, go.rect);
    assert_last_command(h.state(), "links.goTo", json!({"item": items[1].0}));
    assert_eq!(h.state().session.active().unwrap().selection.items, vec![items[1]]);
    assert_eq!(command_count(h.state(), "links.goTo"), count + 1);
    assert_eq!(undo(h.state()), steps, "navigation is not a document edit");
    let journal = h.state().session.journal.clone();
    idle(&mut h, 5);
    assert_eq!(h.state().session.journal, journal, "idle never replays the click");
    pick(&mut h, "photo.svg — studio-a");
    click(&mut h, "Go To Link");
    assert_eq!(h.state().session.active().unwrap().selection.items, vec![items[0]]);
}

#[test]
fn ui223_links_chosen_row_follows_the_canvas_selection() {
    let (app, items, _) = graphics();
    let mut h = harness(app);
    pick(&mut h, "photo.svg — studio-a");
    h.state_mut().session.active_mut().unwrap().selection.items = vec![items[1]];
    idle(&mut h, 3);
    click(&mut h, "Go To Link");
    assert_last_command(h.state(), "links.goTo", json!({"item": items[1].0}));
}

#[test]
fn ui223_links_missing_graphic_update_and_embed_are_inert() {
    let (app, _, _) = graphics();
    let mut h = harness(app);
    pick(&mut h, "photo.svg — studio-b");
    let before = Arc::clone(&h.state().session.active().unwrap().doc);
    let journal = h.state().session.journal.clone();
    let steps = undo(h.state());
    let update = button(&h, "Update Link");
    assert!(update.facts.as_ref().unwrap().disabled);
    click_at(&mut h, update.rect);
    open_row_menu(&mut h, "photo.svg — studio-b");
    for label in ["Update Link", "Embed Link"] {
        let disabled = menu_row(&h, label).unwrap();
        assert!(disabled.disabled && disabled.description.contains("missing"), "{label} says why: {disabled:?}");
        click_at(&mut h, disabled.rect);
    }
    idle(&mut h, 5);
    assert!(Arc::ptr_eq(&h.state().session.active().unwrap().doc, &before));
    assert_eq!(undo(h.state()), steps);
    assert_eq!(h.state().session.journal, journal);
}

#[test]
fn ui223_links_pointer_story_update_targets_one_child_and_undo_restores_it() {
    let (app, _, a, b) = linked_stories();
    let frames = app.session.active().unwrap().doc.story(b).unwrap().frames.clone();
    let mut h = harness(app);
    pick_linked(&mut h, 1);
    assert_eq!(picked(&h), [LinkKey::LinkedStory(b)]);
    let rect = button(&h, "Update Link").rect;
    let steps = undo(h.state());
    let count = command_count(h.state(), "content.update");
    click_at(&mut h, rect);
    assert_last_command(h.state(), "content.update", json!({"ids": [b.0]}));
    assert_eq!(text(h.state(), b), "Revised");
    assert_eq!(text(h.state(), a), "Original");
    assert_eq!(h.state().session.active().unwrap().doc.story(b).unwrap().frames, frames);
    assert_eq!(undo(h.state()), steps + 1);
    idle(&mut h, 5);
    assert_eq!(command_count(h.state(), "content.update"), count + 1);
    h.state_mut().run("edit.undo", json!({})).unwrap();
    assert_eq!(text(h.state(), b), "Original");
    assert_eq!(text(h.state(), a), "Original");
    assert_eq!(h.state().session.active().unwrap().doc.story(b).unwrap().frames, frames);
}

#[test]
fn ui223_links_natural_tab_and_enter_update_story_once() {
    let (mut app, _, a, b) = linked_stories();
    // Only one out-of-date child, so the natural Tab target is unambiguous.
    app.run("story.updateLink", json!({"story": b.0})).unwrap();
    let mut h = harness(app);
    pick_linked(&mut h, 0);
    let update = button(&h, "Update Link");
    for _ in 0..8 {
        key(&mut h, Key::Tab);
        if h.ctx.memory(|m| m.focused()) == Some(update.id) {
            break;
        }
    }
    assert_eq!(h.ctx.memory(|m| m.focused()), Some(update.id), "Tab must naturally reach the real SDK Button");
    assert_eq!(text(h.state(), a), "Original", "Tab does not activate");
    let count = command_count(h.state(), "content.update");
    let steps = undo(h.state());
    key(&mut h, Key::Enter);
    assert_eq!(text(h.state(), a), "Revised");
    assert_last_command(h.state(), "content.update", json!({"ids": [a.0]}));
    assert_eq!(undo(h.state()), steps + 1);
    idle(&mut h, 5);
    assert_eq!(command_count(h.state(), "content.update"), count + 1);
    h.state_mut().run("edit.undo", json!({})).unwrap();
    assert_eq!(text(h.state(), a), "Original");
}

#[test]
fn ui223_links_file_story_unlink_uses_story_payload_and_one_undo() {
    let mut app = app();
    let mut stories = Vec::new();
    for (index, path) in ["studio-a/chapter.txt", "studio-b/chapter.txt"].into_iter().enumerate() {
        let story = StoryId(
            app.run("frame.create", json!({"rect": [72, 72 + 100 * index, 300, 140 + 100 * index], "content": "text", "text": "Layout edits"}))
                .unwrap()["story"]
                .as_u64()
                .unwrap(),
        );
        Arc::make_mut(&mut app.session.doc_mut().unwrap().doc).story_mut(story).unwrap().file_link =
            Some(TextFileLink { path: path.into(), ..Default::default() });
        stories.push(story);
    }
    let mut h = harness(app);
    pick(&mut h, "chapter.txt — studio-b");
    assert!(!button(&h, "Update Link").facts.as_ref().unwrap().disabled, "text can always be imported again");
    let before_update = undo(h.state());
    click(&mut h, "Update Link");
    assert_last_command(h.state(), "links.update", json!({"story": stories[1].0}));
    assert_eq!(undo(h.state()), before_update, "a missing source is not a document edit");
    assert_eq!(text(h.state(), stories[1]), "Layout edits");
    assert!(h.state().ui.dialog.is_none(), "a missing source does not replace edited text");
    let steps = undo(h.state());
    let count = command_count(h.state(), "links.unlink");
    choose(&mut h, "chapter.txt — studio-b", "Unlink");
    assert_last_command(h.state(), "links.unlink", json!({"story": stories[1].0}));
    let doc = &h.state().session.active().unwrap().doc;
    assert!(doc.story(stories[0]).unwrap().file_link.is_some());
    assert!(doc.story(stories[1]).unwrap().file_link.is_none());
    assert_eq!(text(h.state(), stories[1]), "Layout edits");
    assert_eq!(undo(h.state()), steps + 1);
    idle(&mut h, 5);
    assert_eq!(command_count(h.state(), "links.unlink"), count + 1);
    h.state_mut().run("edit.undo", json!({})).unwrap();
    assert_eq!(h.state().session.active().unwrap().doc.story(stories[1]).unwrap().file_link.as_ref().unwrap().path, "studio-b/chapter.txt");
}

#[test]
fn ui223_links_cancelled_relink_folder_and_unembed_leave_document_unchanged() {
    let (app, _, assets) = graphics();
    let mut h = harness(app);
    pick(&mut h, "embedded.svg");
    // The footer replaces a file, and this graphic has none; the menu links it to one.
    assert!(button(&h, "Relink…").facts.as_ref().unwrap().disabled);
    for label in ["Relink…", "Relink to Folder…", "Unembed Link"] {
        let before = Arc::clone(&h.state().session.active().unwrap().doc);
        let journal = h.state().session.journal.clone();
        let status = h.state().ui.status.clone();
        let steps = undo(h.state());
        choose(&mut h, "embedded.svg", label);
        assert_eq!(h.state().file_dialogs.queued(), 1, "{label} asks, not writes");
        let asked_status = h.state().ui.status.clone();
        if label == "Unembed Link" {
            // Existing app.run reports the failed original-file attempt before asking for
            // a folder. Cancel must not erase that truthful message or report a success.
            assert!(asked_status.contains("its original file is missing or has changed"), "{asked_status}");
        } else {
            assert_eq!(asked_status, status);
        }
        h.state_mut().settle_dialogs();
        idle(&mut h, 5);
        assert!(Arc::ptr_eq(&h.state().session.active().unwrap().doc, &before), "{label}");
        assert_eq!(undo(h.state()), steps, "{label}");
        assert_eq!(h.state().session.journal, journal, "cancel runs no continuation: {label}");
        assert_eq!(h.state().ui.status, asked_status);
        assert_eq!(h.state().session.active().unwrap().doc.assets[&assets[2]].storage, Storage::Embedded);
    }
}

#[test]
fn ui223_links_cancel_edited_story_question_preserves_text_and_history() {
    let mut app = app();
    let story = StoryId(
        app.run("frame.create", json!({"rect": [72, 72, 300, 140], "content": "text", "text": "Layout edits"})).unwrap()["story"].as_u64().unwrap(),
    );
    // Seed the existing question as an in-memory fixture; positive file-change detection is
    // not claimed here, since that requires real source files. Render and cancel the real dialog.
    app.ui.dialog = Some(crate::dialogs::Dialog::new("updateLink", json!({"target": {"story": story.0}, "files": "chapter.txt"})));
    let mut h = harness(app);
    let journal = h.state().session.journal.clone();
    let steps = undo(h.state());
    key(&mut h, Key::Escape);
    assert!(h.state().ui.dialog.is_none());
    assert_eq!(text(h.state(), story), "Layout edits");
    assert_eq!(undo(h.state()), steps);
    idle(&mut h, 5);
    assert_eq!(h.state().session.journal, journal);
}

#[test]
fn ui223_links_localized_actions_keep_asset_identity() {
    for language in ["fr", "ar"] {
        let (mut app, items, _) = graphics();
        app.ui.language = language.into();
        let label = crate::i18n::tr(language, "Go To Link").to_owned();
        let mut h = harness(app);
        pick(&mut h, "photo.svg — studio-b");
        let go = button(&h, &label);
        click_at(&mut h, go.rect);
        assert_last_command(h.state(), "links.goTo", json!({"item": items[1].0}));
        assert_eq!(h.state().session.active().unwrap().selection.items, vec![items[1]]);
    }
}

#[test]
fn ui_links_headers_sort_the_list_and_leave_the_document_alone() {
    let (app, _, _) = graphics();
    let mut h = harness(app);
    let before = Arc::clone(&h.state().session.active().unwrap().doc);
    let steps = undo(h.state());
    let (a, b, e) = ("photo.svg — studio-a", "photo.svg — studio-b", "embedded.svg");
    let listed = |h: &Harness<'_, DesignApp>, order: [&str; 3]| {
        let shown = rows(h);
        shown.len() == 3 && shown.iter().zip(order).all(|(row, name)| row.starts_with(name))
    };
    assert!(listed(&h, [a, b, e]), "the document's order to begin with: {:?}", rows(&h));

    press_header(&mut h, "Name");
    assert!(listed(&h, [e, a, b]), "by name, ascending: {:?}", rows(&h));
    press_header(&mut h, "Name");
    assert!(listed(&h, [b, a, e]), "by name, descending: {:?}", rows(&h));
    press_header(&mut h, "Name");
    assert!(listed(&h, [a, b, e]), "a third press returns to the document's order: {:?}", rows(&h));

    // The selected row stays selected across a sort.
    pick(&mut h, b);
    let selected = picked(&h);
    press_header(&mut h, "Name");
    assert_eq!(picked(&h), selected);
    assert!(!button(&h, "Go To Link").facts.as_ref().unwrap().disabled);
    click(&mut h, "Go To Link");
    assert_eq!(h.state().session.active().unwrap().selection.items.len(), 1);

    assert!(Arc::ptr_eq(&h.state().session.active().unwrap().doc, &before), "sorting is panel state, not an edit");
    assert_eq!(undo(h.state()), steps);
}

#[test]
fn ui_links_sort_headers_are_reached_and_pressed_by_keyboard() {
    let (app, _, _) = graphics();
    let mut h = harness(app);
    // Enter on the list itself goes to a link and leaves the order alone: the first header after it is Name.
    for _ in 0..4 {
        key(&mut h, Key::Tab);
        key(&mut h, Key::Enter);
        if rows(&h).first().is_some_and(|row| row.starts_with("embedded.svg")) {
            return;
        }
    }
    panic!("Tab never reached the Name header: {:?}", rows(&h));
}

/// The announcements of the next `frames` frames.
fn said(h: &mut Harness<'_, DesignApp>, frames: usize) -> Vec<String> {
    let _ = craft_ui::runtime::frame::take_output(&h.ctx);
    let mut said = Vec::new();
    for _ in 0..frames {
        frame(h, None);
        said.extend(craft_ui::runtime::frame::take_output(&h.ctx).announcements);
    }
    said
}

/// The framework measures the panel before it shows it: what a pass takes only once must reach the pass that shows.
#[test]
fn links_the_row_of_a_graphic_selected_or_asked_for_elsewhere_is_scrolled_to() {
    let (app, items, assets) = many(40);
    let mut h = harness(app);
    let doc = h.state().session.active().map(|st| (st.uid, st.identity_epoch)).unwrap();
    let in_view = |h: &Harness<'_, DesignApp>, name: &str| {
        let area: egui::Rect = h.ctx.data(|d| d.get_temp(pass::area_memory(doc))).unwrap();
        let shown = |n: &egui_kittest::Node<'_>| n.accesskit_node().label().is_some_and(|label| label.starts_with(name));
        h.query_all_by_role(Role::TreeItem).any(|n| shown(&n) && area.expand(0.5).contains_rect(n.rect()))
    };
    assert!(in_view(&h, &numbered(0)) && !in_view(&h, &numbered(30)), "the list is longer than its area: {:?}", rows(&h));
    for (at, asked) in [(30, false), (3, true), (39, false), (20, true)] {
        let name = numbered(at);
        if asked {
            show_placement(h.state_mut(), assets[at], items[at]);
        } else {
            h.state_mut().session.active_mut().unwrap().selection.items = vec![items[at]];
        }
        let said = said(&mut h, 4);
        assert_eq!(picked(&h), [LinkKey::Asset(assets[at])]);
        assert!(in_view(&h, &name), "{name} is not in {:?}", rows(&h));
        // What asks for a row says so itself.
        assert_eq!(said.iter().any(|text| text.contains(&name)), !asked, "{name}: {said:?}");
    }
}

#[test]
fn links_a_changed_summary_is_announced_but_not_the_first_one_of_a_document() {
    let (mut app, items, _) = many(3);
    app.session.active_mut().unwrap().selection.items = vec![items[1]];
    let mut h = harness(app);
    let about_links = |said: Vec<String>| said.into_iter().filter(|text| text.contains("link")).collect::<Vec<_>>();
    // The output holds what was said since the harness opened.
    let opening = craft_ui::runtime::frame::take_output(&h.ctx).announcements;
    assert_eq!(about_links(opening), Vec::<String>::new());

    h.state_mut().run("edit.clear", json!({"ids": [items[2].0]})).unwrap();
    let changed = about_links(said(&mut h, 4));
    assert!(changed.iter().any(|text| text.starts_with("2 links")), "{changed:?}");
    assert_eq!(about_links(said(&mut h, 4)), Vec::<String>::new(), "once");

    let app = h.state_mut();
    app.run("file.new", json!({})).unwrap();
    let (item, _) = add_graphic(app, (72, 72), "other.svg", None);
    app.session.active_mut().unwrap().selection.items = vec![item];
    assert_eq!(about_links(said(&mut h, 4)), Vec::<String>::new(), "another document");
    assert_eq!(rows(&h).len(), 1);
    h.state_mut().session.set_active(0);
    assert_eq!(about_links(said(&mut h, 4)), Vec::<String>::new(), "back to the first one");
    assert_eq!(rows(&h).len(), 2);
}

/// The rows say their status in words, the panel follows the canvas into a closed group, and its own Go To Link leaves
/// the rows picked in it.
#[test]
fn links_rows_name_their_status_and_follow_a_placement_selected_on_the_canvas() {
    let (mut app, items, assets) = graphics();
    {
        let doc = Arc::make_mut(&mut app.session.doc_mut().unwrap().doc);
        let Content::Graphic(second) = &mut doc.item_mut(items[1]).unwrap().content else { panic!("a graphic") };
        second.asset = assets[0];
    }
    let mut h = harness(app);
    let shown = rows(&h);
    assert_eq!(shown.len(), 2, "one closed group and one graphic: {shown:?}");
    assert!(shown[0].starts_with("photo.svg") && shown[0].contains("Missing") && shown[0].contains("2 placements"), "{shown:?}");
    assert!(shown[1].contains("Embedded"), "{shown:?}");

    h.state_mut().session.active_mut().unwrap().selection.items = vec![items[1]];
    idle(&mut h, 3);
    assert_eq!(rows(&h).len(), 4, "the group is open: {:?}", rows(&h));
    assert_eq!(picked(&h), [LinkKey::Item(items[1])]);
    let marked = h.query_all_by_role(Role::TreeItem).filter(|n| n.accesskit_node().is_selected() == Some(true)).count();
    assert_eq!(marked, 1);

    h.state_mut().session.active_mut().unwrap().selection.items.clear();
    idle(&mut h, 3);
    assert_eq!(picked(&h), [LinkKey::Item(items[1])], "a canvas selection without a link leaves the rows alone");

    // The selected frame gets another graphic, as Replace gives it: its row is another one.
    h.state_mut().session.active_mut().unwrap().selection.items = vec![items[1]];
    idle(&mut h, 3);
    let show = |h: &mut Harness<'_, DesignApp>, asset: AssetId| {
        let doc = Arc::make_mut(&mut h.state_mut().session.doc_mut().unwrap().doc);
        let Content::Graphic(shown) = &mut doc.item_mut(items[1]).unwrap().content else { panic!("a graphic") };
        shown.asset = asset;
        idle(h, 3);
    };
    show(&mut h, assets[1]);
    assert_eq!(picked(&h), [LinkKey::Asset(assets[1])]);
    show(&mut h, assets[0]);
    assert_eq!(picked(&h), [LinkKey::Item(items[1])]);
    // With another row picked beside it, as for Unlink of the last one picked: both stay.
    let doc = h.state().session.active().map(|st| (st.uid, st.identity_epoch)).unwrap();
    h.state_mut().ui.lists.links.of(doc).set(vec![LinkKey::Item(items[0]), LinkKey::Item(items[1])]);
    show(&mut h, assets[1]);
    assert_eq!(picked(&h), [LinkKey::Asset(assets[0]), LinkKey::Asset(assets[1])]);
    show(&mut h, assets[0]);
    assert_eq!(picked(&h), [LinkKey::Item(items[1])]);

    pick(&mut h, "photo.svg");
    assert_eq!(picked(&h), [LinkKey::Asset(assets[0])]);
    key(&mut h, Key::Enter);
    assert_last_command(h.state(), "links.goTo", json!({"item": items[0].0}));
    assert_eq!(h.state().session.active().unwrap().selection.items, vec![items[0]]);
    assert_eq!(picked(&h), [LinkKey::Asset(assets[0])]);
}

#[test]
fn links_a_hidden_column_stays_hidden_after_the_preferences_are_saved_and_loaded() {
    let (app, _, _) = graphics();
    let mut h = harness(app);
    let page = header(&h, "Page").expect("Page shows by default").center();
    assert!(header(&h, "Layer").is_none());
    frame(&mut h, Some(Event::PointerMoved(page)));
    for pressed in [true, false] {
        frame(&mut h, Some(Event::PointerButton { pos: page, button: PointerButton::Secondary, pressed, modifiers: Modifiers::NONE }));
    }
    idle(&mut h, 3);
    let check = menu_row(&h, "Page").expect("the header menu lists the columns");
    click_at(&mut h, check.rect);
    let shown = columns::shown(&columns::layout(h.state().ui.links_columns.as_ref()));
    assert_eq!(shown, ["name", "status"], "the check at {:?} hides its column", check.rect);
    key(&mut h, Key::Escape);
    assert!(header(&h, "Page").is_none());

    let saved = serde_json::to_vec(&h.state().ui).unwrap();
    let (mut app, _, _) = graphics();
    app.ui = crate::UiState::from_preferences_json(&saved).unwrap();
    let h = harness(app);
    assert!(header(&h, "Page").is_none() && header(&h, "Status").is_some() && header(&h, "Layer").is_none());
}

#[test]
fn ui_links_update_all_reloads_every_modified_link_in_one_undo_step() {
    let dir = std::env::temp_dir().join(format!("dc-links-update-all-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut app = app();
    let mut stories = Vec::new();
    for (index, name) in ["one.txt", "two.txt"].into_iter().enumerate() {
        let path = dir.join(name);
        std::fs::write(&path, "Before").unwrap();
        // The frame of the first file, still selected, would take the second one.
        app.run("selection.set", json!({"ids": []})).unwrap();
        let y = 72 + 100 * index;
        let placed = app.run("file.place", json!({"path": path.to_string_lossy(), "link": true, "rect": [72, y, 300, y + 80]})).unwrap();
        stories.push(StoryId(placed["story"].as_u64().unwrap()));
    }
    assert_ne!(stories[0], stories[1]);
    let text = |app: &DesignApp, s: StoryId| app.session.active().unwrap().doc.story(s).unwrap().text.clone();
    let mut h = harness(app);
    wait_for_status(&mut h, "Modified", 0);
    open_row_menu(&mut h, "one.txt");
    let nothing = menu_row(&h, "Update All Links").unwrap();
    assert!(nothing.disabled && !nothing.description.is_empty(), "{nothing:?}");
    key(&mut h, Key::Escape);
    for name in ["one.txt", "two.txt"] {
        std::fs::write(dir.join(name), "After the render").unwrap();
    }
    wait_for_status(&mut h, "Modified", 2);

    let steps = undo(h.state());
    choose(&mut h, "one.txt", "Update All Links");
    assert_last_command(h.state(), "links.update", json!({}));
    assert!(stories.iter().all(|s| text(h.state(), *s) == "After the render"));
    assert_eq!(undo(h.state()), steps + 1, "every link updated in one step");
    wait_for_status(&mut h, "Modified", 0);
    h.state_mut().run("edit.undo", json!({})).unwrap();
    assert!(stories.iter().all(|s| text(h.state(), *s) == "Before"), "one undo restores them all");
    let _ = std::fs::remove_dir_all(&dir);
}

/// Steps until `count` rows say `status` and none is still being checked. The file check polls: it is woken as the window
/// coming back to the front does.
fn wait_for_status(h: &mut Harness<'_, DesignApp>, status: &str, count: usize) {
    h.state_mut().links_worker.note_focus(egui::ViewportId::ROOT, false);
    for _ in 0..400 {
        idle(h, 1);
        let shown = rows(h);
        if shown.iter().filter(|row| row.contains(status)).count() == count && !shown.iter().any(|row| row.contains("Checking")) {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    panic!("never {count} rows {status}: {:?}", rows(h));
}

/// A bitmap `side` pixels wide, too large to be kept in the document when it is placed.
fn png(side: u32, shade: u8) -> Vec<u8> {
    let pixels = vec![shade; (side * side * 4) as usize];
    crate::tests::past_auto_embed(&designcraft_render::Rendered { width: side, height: side, pixels }.to_png())
}

/// A document with a graphic placed from each of the files `names` of `dir`, 10 pixels wide and written here.
fn placed(dir: &std::path::Path, names: &[&str]) -> (DesignApp, Vec<ItemId>, Vec<AssetId>) {
    let mut app = app();
    let (mut items, mut assets) = (Vec::new(), Vec::new());
    for (index, name) in names.iter().enumerate() {
        let path = dir.join(name);
        std::fs::write(&path, png(10, 40 + 30 * index as u8)).unwrap();
        let placed = app.run("file.place", json!({"path": path.to_string_lossy(), "spread": 0})).unwrap();
        items.push(ItemId(placed["id"].as_u64().unwrap()));
        assets.push(AssetId(placed["asset"].as_u64().unwrap()));
    }
    (app, items, assets)
}

fn pixels(app: &DesignApp, asset: AssetId) -> Option<(u32, u32)> {
    app.session.active().unwrap().doc.assets[&asset].pixels
}

#[test]
fn links_update_takes_only_the_modified_of_the_selected_rows_in_one_undo_step() {
    let dir = tempfile::tempdir().unwrap();
    let (app, _, assets) = placed(dir.path(), &["one.png", "two.png", "same.png", "gone.png"]);
    let mut h = harness(app);
    for name in ["one.png", "two.png"] {
        std::fs::write(dir.path().join(name), png(20, 200)).unwrap();
    }
    std::fs::remove_file(dir.path().join("gone.png")).unwrap();
    wait_for_status(&mut h, "Modified", 2);
    let doc = h.state().session.active().map(|st| (st.uid, st.identity_epoch)).unwrap();
    h.state_mut().ui.lists.links.of(doc).set(assets.iter().copied().map(LinkKey::Asset).collect());
    idle(&mut h, 3);

    assert!(h.query_by_label("4 Selected").is_some());
    let _ = button(&h, "Relink to Folder…");
    let steps = undo(h.state());
    let before: Vec<_> = assets.iter().map(|asset| pixels(h.state(), *asset)).collect();
    click(&mut h, "Update Link");
    assert_last_command(h.state(), "links.update", json!({"assets": [assets[0].0, assets[1].0]}));
    assert_eq!(undo(h.state()), steps + 1);
    let changed: Vec<bool> = assets.iter().zip(&before).map(|(asset, before)| pixels(h.state(), *asset) != *before).collect();
    assert_eq!(changed, [true, true, false, false]);
    h.state_mut().run("edit.undo", json!({})).unwrap();
    let after: Vec<_> = assets.iter().map(|asset| pixels(h.state(), *asset)).collect();
    assert_eq!(after, before, "one undo takes both back");
}

#[test]
fn links_update_of_graphics_and_an_edited_story_asks_before_anything_changes() {
    let dir = tempfile::tempdir().unwrap();
    let (mut app, _, assets) = placed(dir.path(), &["one.png"]);
    let note = dir.path().join("note.txt");
    std::fs::write(&note, "One").unwrap();
    let placed = app.run("file.place", json!({"path": note.to_string_lossy(), "link": true, "rect": [72, 72, 300, 200]})).unwrap();
    let story = StoryId(placed["story"].as_u64().unwrap());
    app.run("story.setText", json!({"story": story.0, "text": "Mine"})).unwrap();
    std::fs::write(&note, "From the file").unwrap();
    std::fs::write(dir.path().join("one.png"), png(20, 200)).unwrap();
    let before = pixels(&app, assets[0]);
    let steps = undo(&app);

    // A null list isn't given, so this updates everything, the edited story too.
    assert_eq!(edited_linked_stories(&mut app, &json!({"assets": null})), ["note.txt"]);
    assert!(edited_linked_stories(&mut app, &json!({"asset": assets[0].0, "stories": null})).is_empty());
    menu::run(&mut app, Run::Update(json!({"assets": [assets[0].0], "stories": [story.0]})));
    assert_eq!(app.ui.dialog.as_ref().map(|d| (d.id.as_str(), d.s("files"))), Some(("updateLink", "note.txt".to_owned())));
    assert_eq!((text(&app, story).as_str(), pixels(&app, assets[0])), ("Mine", before));
    crate::dialogs::confirm(&mut app).unwrap();
    assert_eq!(text(&app, story), "From the file");
    assert_ne!(pixels(&app, assets[0]), before);
    assert_eq!(undo(&app), steps + 1, "the graphic and the text are one undo step");
}

#[test]
fn links_unlink_on_one_placement_leaves_the_others_linked() {
    let dir = tempfile::tempdir().unwrap();
    let (mut app, items, assets) = placed(dir.path(), &["one.png", "two.png"]);
    let shown = |app: &DesignApp, item: ItemId| app.session.active().unwrap().doc.item(item).unwrap().graphic().unwrap().asset;
    {
        let doc = Arc::make_mut(&mut app.session.doc_mut().unwrap().doc);
        let Content::Graphic(second) = &mut doc.item_mut(items[1]).unwrap().content else { panic!("a graphic") };
        second.asset = assets[0];
        doc.item_mut(items[1]).unwrap().name = "Logo".into();
    }
    let mut h = harness(app);
    // The canvas selection opens the group.
    h.state_mut().session.active_mut().unwrap().selection.items = vec![items[0]];
    wait_for_status(&mut h, "Up to date", 1);
    let steps = undo(h.state());
    choose(&mut h, "Logo", "Unlink");
    assert_last_command(h.state(), "links.unlink", json!({"item": items[1].0}));
    assert_eq!(undo(h.state()), steps + 1);
    let own = shown(h.state(), items[1]);
    let doc = &h.state().session.active().unwrap().doc;
    assert!(own != assets[0] && doc.assets[&own].link.is_none(), "the placement has a graphic of its own");
    assert!(shown(h.state(), items[0]) == assets[0] && doc.assets[&assets[0]].link.is_some());
}

/// The row `id` of the menu for the rows `keys` of `values`, the last of which is the lead.
fn entry(app: &DesignApp, values: &[Value], keys: &[LinkKey], id: &str) -> Entry {
    let model = Model::new(&Arc::new(values.to_vec()), None, "");
    let parts = Actions::of(app, keys, keys.last().copied(), &model).row_menu();
    let mut entries = parts.into_iter().flat_map(|part| match part {
        Part::Row(entry) => vec![entry],
        Part::Submenu(_, entries) => entries,
        Part::Rule => Vec::new(),
    });
    entries.find(|entry| entry.id == id).unwrap_or_else(|| panic!("no row {id}"))
}

#[test]
fn links_actions_say_what_they_take_what_they_skip_and_why_they_are_disabled() {
    let mut app = app();
    let used = |id: u64, anchored: bool| json!({"id": id, "page": "1", "pageIndex": 0, "anchored": anchored});
    let graphic = |id: u64, name: &str, status: &str, uses: Value| json!({"asset": id, "name": name, "status": status, "uses": uses});
    let values = [
        graphic(1, "twice.png", "modified", json!([used(11, false), used(12, true)])),
        graphic(2, "fine.png", "ok", json!([used(21, false)])),
        graphic(3, "gone.png", "missing", json!([used(31, false)])),
        graphic(4, "pasted.png", "embedded", json!([used(41, false)])),
        json!({"story": 5, "name": "text.txt", "status": "ok", "edited": true, "uses": [used(51, false)]}),
    ];
    let [twice, fine, gone, pasted] = [1, 2, 3, 4].map(|id| LinkKey::Asset(AssetId(id)));
    let (free, anchored, story) = (LinkKey::Item(ItemId(11)), LinkKey::Item(ItemId(12)), LinkKey::Story(StoryId(5)));

    // One placement: Relink and Unlink are its own, Update the graphic's, and it says so.
    assert_eq!(entry(&app, &values, &[free], "relink").run, Ok(Run::Relink(free, Some(AssetId(1)))));
    let update = entry(&app, &values, &[free], "update");
    assert_eq!(update.run, Ok(Run::Update(json!({"asset": 1}))));
    assert!(update.explanation().is_some_and(|text| text.contains("twice.png")), "{update:?}");
    for id in ["relink", "unlink"] {
        let refused = entry(&app, &values, &[anchored], id);
        assert!(refused.run.as_ref().is_err_and(|reason| reason.contains("anchored")), "{refused:?}");
    }

    // Several rows, text among them.
    let update = entry(&app, &values, &[fine, twice, gone, story], "update");
    assert_eq!(update.run, Ok(Run::Update(json!({"assets": [1], "stories": [5]}))));
    assert!(update.explanation().is_some_and(|text| text.contains("2 of the 4")), "{update:?}");
    assert!(entry(&app, &values, &[fine, gone, pasted], "update").run.is_err());
    let unlink = entry(&app, &values, &[fine, gone], "unlink");
    assert_eq!(unlink.run, Ok(Run::Unlink { key: gone, ask: Some("gone.png".to_owned()) }), "only a preview would be kept");

    // Embed or Unembed goes by the lead and takes the graphics stored that way.
    let embed = entry(&app, &values, &[pasted, gone, fine], "embed");
    assert!(matches!(&embed.run, Ok(Run::Command { id: "links.embed", params, .. }) if *params == json!({"asset": 2})), "{embed:?}");
    assert_eq!(entry(&app, &values, &[fine, gone, pasted], "unembed").run, Ok(Run::Unembed(vec![4])));

    // An embedded graphic has no path to copy, and only a graphic has file information.
    assert!(entry(&app, &values, &[pasted], "copy_full").run.is_err_and(|reason| reason.contains("no file path")));
    let copy = entry(&app, &values, &[fine, story, pasted], "copy_full");
    assert!(copy.run.is_ok() && copy.explanation().is_some_and(|text| text.contains("1 of the 3")), "{copy:?}");
    assert!(entry(&app, &values, &[fine, story], "file_info").run.is_err());

    // Relink to Folder looks for graphics.
    assert!(entry(&app, &values, &[], "relink_folder").run.is_ok());
    let refused = entry(&app, &values[4..], &[story], "relink_folder");
    assert!(refused.run.is_err_and(|reason| reason == "No placed graphics."));

    // A browser hands over a file for a whole graphic only.
    app.services.open_async = Some(Box::new(|_| {}));
    assert!(entry(&app, &values, &[free], "relink").run.is_err());
    assert!(entry(&app, &values, &[twice], "relink").run.is_ok());
}

#[test]
fn links_panel_menu_opens_by_key_runs_a_row_and_gives_the_focus_back() {
    use craft_ui_widgets::runtime::focus::{self, FocusTarget};
    let (mut app, _, _) = graphics();
    app.ui.dock_tab = "links".into();
    app.session.active_mut().unwrap().selection.items.clear();
    let mut h = harness_of(app, vec2(1280.0, 800.0), |app, ui| {
        egui::CentralPanel::default().frame(egui::Frame::NONE).show(ui, |ui| crate::panel_docking::show(app, ui));
    });
    idle(&mut h, 6);
    assert!(h.query_by_role_and_label(Role::Button, "Links Panel Menu").is_some());
    let opener = egui::Id::unique("designcraft-links-panel-menu");
    focus::request(&h.ctx, FocusTarget::Id(opener));
    idle(&mut h, 3);

    const SEARCH: &str = "Search for Missing Links in the Chosen Folder";
    key(&mut h, Key::Enter);
    assert!(menu_row(&h, SEARCH).is_some(), "Enter opens the menu");
    let nothing = menu_row(&h, "Go To Link").unwrap();
    assert!(nothing.disabled && !nothing.description.is_empty(), "nothing is selected: {nothing:?}");
    key(&mut h, Key::Escape);
    idle(&mut h, 6);
    assert!(menu_row(&h, SEARCH).is_none() && focus::has(&h.ctx, opener), "Escape closes it and the button has the focus");

    key(&mut h, Key::Enter);
    for _ in 0..20 {
        if menu_row(&h, SEARCH).unwrap().focused {
            break;
        }
        key(&mut h, Key::ArrowDown);
    }
    assert!(menu_row(&h, SEARCH).unwrap().focused, "the arrows reach the row");
    let before = h.state().ui.relink_search_folder;
    key(&mut h, Key::Enter);
    idle(&mut h, 6);
    assert_eq!(h.state().ui.relink_search_folder, !before);
    assert!(menu_row(&h, SEARCH).is_none() && focus::has(&h.ctx, opener), "a row closes the menu and the button has the focus");
}

/// Copy Info takes the paths of every selected row in the order the list shows them; a graphic without a file is left out,
/// and alone it is refused with the reason in the status line.
#[test]
fn ui_links_copy_info_copies_the_selected_paths_in_the_order_shown() {
    let (mut app, _, _) = graphics();
    let (clip, services) = crate::test_clipboard::fake_clipboard(Some("before"), None);
    app.services = services;
    let mut h = harness(app);
    let steps = undo(h.state());
    pick(&mut h, "embedded.svg");
    let refused = h.state_mut().run("links.copyInfo", json!({"form": "full"})).unwrap_err();
    assert!(refused.contains("no file path") && h.state().ui.status.contains(&refused), "{refused}");
    assert!(h.state_mut().run("links.copyInfo", json!({"form": "short"})).is_err());
    assert_eq!(clip.borrow().text.as_deref(), Some("before"), "nothing was copied");

    // Names from Z to A: the second folder's file comes first.
    press_header(&mut h, "Name");
    press_header(&mut h, "Name");
    pick(&mut h, "photo.svg — studio-a");
    for pressed in [true, false] {
        frame(&mut h, Some(Event::Key { key: Key::A, physical_key: None, pressed, repeat: false, modifiers: Modifiers::COMMAND }));
    }
    frame(&mut h, Some(Event::ModifiersChanged(Modifiers::NONE)));
    idle(&mut h, 3);
    assert_eq!(picked(&h).len(), 3);
    assert!(h.query_by_label("3 links selected").is_some(), "Link Info says it shows one of them");
    let copied = h.state_mut().run("links.copyInfo", json!({"form": "full"})).unwrap();
    assert_eq!(copied["copied"], 2);
    assert_eq!(clip.borrow().text.as_deref(), Some("studio-b/photo.svg\nstudio-a/photo.svg"));
    assert!(h.state().ui.status.contains('2'), "{}", h.state().ui.status);
    assert_eq!(undo(h.state()), steps, "copying is no edit");
}

/// The options the panel keeps in the preferences: the row size, both thumbnail flags, and the columns with their order
/// and widths.
fn options(app: &DesignApp) -> (RowSize, bool, bool, craft_ui_widgets::contract::ColumnLayout) {
    let ui = &app.ui;
    (ui.links_row_size, ui.links_thumb_name, ui.links_thumb_info, columns::layout(ui.links_columns.as_ref()))
}

fn click_role(h: &mut Harness<'_, DesignApp>, role: Role, label: &str) {
    let rect = h.query_all_by_role_and_label(role, label).next().unwrap_or_else(|| panic!("no {role:?} named {label}")).rect();
    click_at(h, rect);
}

/// Panel Options edits a draft: Cancel drops it, Reset puts the defaults into it, and OK gives the panel the draft's
/// columns in the user's own order and widths.
#[test]
fn links_panel_options_dialog_changes_the_panel_only_on_ok_and_keeps_the_column_order() {
    let (mut app, _, _) = graphics();
    app.run("links.panelOptions", json!({"columns": ["type", "name", "status"]})).unwrap();
    app.ui.links_columns.as_mut().unwrap().widths = vec![(columns::Column::Name.key(), 140.0)];
    let mut h = harness(app);
    h.set_size(vec2(900.0, 1000.0));
    idle(&mut h, 3);
    let own = options(h.state());
    let steps = undo(h.state());

    let edit = |h: &mut Harness<'_, DesignApp>| {
        h.state_mut().run("links.panelOptions", json!({})).unwrap();
        idle(h, 3);
        let name = h.query_all_by_role_and_label(Role::CheckBox, "Name").next().expect("Name has a check");
        assert!(name.accesskit_node().is_disabled(), "the Name column can't be hidden");
        click_role(h, Role::RadioButton, "Large");
        click_role(h, Role::CheckBox, "Show Thumbnail in Name Column");
        click_role(h, Role::CheckBox, "Type");
        click_role(h, Role::CheckBox, "Size");
    };
    // The list is sorted by the column the edit hides.
    let doc = h.state().session.active().map(|st| (st.uid, st.identity_epoch)).unwrap();
    let by = |column: columns::Column| Some(craft_ui_widgets::contract::ColumnSort::new(column.key(), false));
    let sort = |h: &mut Harness<'_, DesignApp>| h.state_mut().ui.links_views.of(doc).sort.clone();
    h.state_mut().ui.links_views.of(doc).sort = by(columns::Column::Type);
    edit(&mut h);
    assert_eq!(options(h.state()), own, "the draft changes nothing until OK");
    click_role(&mut h, Role::Button, "Cancel");
    assert!(h.state().ui.dialog.is_none());
    assert_eq!(options(h.state()), own);
    assert_eq!(sort(&mut h), by(columns::Column::Type));

    edit(&mut h);
    click_role(&mut h, Role::Button, "OK");
    assert!(h.state().ui.dialog.is_none());
    let (size, thumb_name, thumb_info, layout) = options(h.state());
    assert_eq!((size, thumb_name, thumb_info), (RowSize::Large, false, true));
    assert_eq!((&layout.order, &layout.widths), (&own.3.order, &own.3.widths));
    assert!(header(&h, "Type").is_none() && header(&h, "Size").is_some() && header(&h, "Status").is_some());
    assert_eq!(sort(&mut h), None, "no header is left to show the sort or to change it");

    h.state_mut().run("links.panelOptions", json!({})).unwrap();
    idle(&mut h, 3);
    click_role(&mut h, Role::Button, "Reset");
    assert_eq!(options(h.state()), (size, thumb_name, thumb_info, layout), "Reset sets the dialog's controls only");
    click_role(&mut h, Role::Button, "OK");
    let (size, thumb_name, thumb_info, layout) = options(h.state());
    assert_eq!((size, thumb_name, thumb_info), (RowSize::default(), true, true));
    assert_eq!((&layout.order, &layout.widths), (&own.3.order, &own.3.widths));
    let shows = |column: &columns::Column| !layout.hidden.contains(&column.key());
    assert!(columns::Column::ALL.iter().all(|column| shows(column) == column.shown_by_default()));
    assert_eq!(undo(h.state()), steps);

    // The command hides columns too, in the panel of every document; a sort by a column that stays is kept.
    let another = (doc.0 + 1, doc.1);
    for (shown, kept) in [(json!(["name", "size"]), by(columns::Column::Size)), (json!(["name"]), None)] {
        let app = h.state_mut();
        for doc in [doc, another] {
            app.ui.links_views.of(doc).sort = by(columns::Column::Size);
        }
        app.run("links.panelOptions", json!({"columns": shown})).unwrap();
        for doc in [doc, another] {
            assert_eq!(app.ui.links_views.of(doc).sort, kept);
        }
    }
}

/// `ui.inspect`'s `linksPanel` lists what the panel would show, also before the panel was ever drawn.
#[test]
fn links_panel_report_lists_rows_groups_selection_columns_and_sort() {
    let ctx = egui::Context::default();
    let inspect = |app: &DesignApp| crate::control::inspect(app, &ctx);
    let empty = inspect(&DesignApp::new(designcraft_engine::Session::new(), crate::Services::default()))["linksPanel"].clone();
    assert_eq!((&empty["rows"], &empty["selected"], &empty["sort"]), (&json!([]), &json!([]), &Value::Null));
    assert!(empty["columns"].as_array().is_some_and(|columns| !columns.is_empty()) && empty["rowSize"].is_string());

    let (mut app, items, assets) = graphics();
    {
        let doc = Arc::make_mut(&mut app.session.doc_mut().unwrap().doc);
        let Content::Graphic(second) = &mut doc.item_mut(items[1]).unwrap().content else { panic!("a graphic") };
        second.asset = assets[0];
        doc.item_mut(items[1]).unwrap().name = "Portrait".into();
    }
    let group = json!({"asset": assets[0].0});
    let single = json!({"asset": assets[2].0});
    let closed = inspect(&app)["linksPanel"].clone();
    let keys = |report: &Value| report["rows"].as_array().unwrap().iter().map(|row| row["key"].clone()).collect::<Vec<_>>();
    assert_eq!(keys(&closed), [group.clone(), single.clone()]);
    assert_eq!((&closed["rows"][0]["open"], &closed["rows"][0]["status"]), (&json!(false), &json!("missing")));
    assert_eq!((&closed["rows"][1]["status"], closed["rows"][1].get("open")), (&json!("embedded"), None));

    // The panel opens the group for a placement selected on the canvas.
    let mut h = harness(app);
    h.state_mut().session.active_mut().unwrap().selection.items = vec![items[1]];
    idle(&mut h, 3);
    let app = h.state_mut();
    app.run("links.panelOptions", json!({"columns": ["name", "type"]})).unwrap();
    let doc = app.session.active().map(|st| (st.uid, st.identity_epoch)).unwrap();
    app.ui.links_views.of(doc).sort = Some(craft_ui_widgets::contract::ColumnSort::new(columns::Column::Name.key(), false));
    let all = inspect(app);
    let open = &all["linksPanel"];
    let (first, second) = (json!({"item": items[0].0}), json!({"item": items[1].0}));
    assert_eq!(keys(open), [single, group, first, second.clone()], "sorted by name, the placements inside their group");
    let depths: Vec<&Value> = open["rows"].as_array().unwrap().iter().map(|row| &row["depth"]).collect();
    assert_eq!(depths, [0, 0, 1, 1]);
    assert_eq!((&open["rows"][1]["open"], &open["rows"][3]["name"], &open["rows"][3]["status"]), (&json!(true), &json!("Portrait"), &Value::Null));
    assert_eq!(open["selected"], json!([second]));
    assert_eq!(open["selected"], all["listSelections"]["links"]);
    assert_eq!((&open["columns"], &open["sort"]), (&json!(["name", "type"]), &json!({"column": "name", "descending": false})));
}

/// A column shown later is as wide as one that was there from the start, although no row has changed.
#[test]
fn links_a_column_shown_later_is_measured() {
    const COLUMNS: [&str; 4] = ["name", "status", "layer", "colorSpace"];
    let widths = |h: &Harness<'_, DesignApp>| ["Layer", "Color Space"].map(|title| header(h, title).expect(title).width());
    let (mut app, _, _) = graphics();
    app.run("links.panelOptions", json!({"columns": COLUMNS})).unwrap();
    let mut from_the_start = harness(app);
    idle(&mut from_the_start, 3);

    let (app, _, _) = graphics();
    let mut later = harness(app);
    idle(&mut later, 3);
    later.state_mut().run("links.panelOptions", json!({"columns": COLUMNS})).unwrap();
    idle(&mut later, 3);
    for (a, b) in widths(&from_the_start).into_iter().zip(widths(&later)) {
        assert!((a - b).abs() < 1.0, "{a} from the start, {b} later");
    }
}

/// The panel is measured as tall as it shows. A body measured shorter cuts off its last line: the hint under Link Info
/// while nothing is selected.
#[test]
fn links_the_hint_under_link_info_is_not_cut_off() {
    let (app, _, _) = many(2);
    let h = harness(app);
    let record = craft_ui_widgets::runtime::inspect::recorded(&h.ctx, region()).unwrap();
    // A component comes before what it shows, so the first Stack is the panel's body, which clips what is under its end.
    let body = record.elements.iter().find(|e| e.component == "Stack" && e.part.is_none()).expect("the body").rect;
    let says = |text: &Option<String>| text.as_deref() == Some("Select a link to see its details.");
    let hint = record.elements.iter().find(|e| e.facts.as_ref().is_some_and(|f| says(&f.name) || says(&f.value))).expect("the hint").rect;
    assert!(hint.height() > 5.0 && hint.bottom() <= body.bottom() + 0.5, "the hint {hint:?} in the body {body:?}");
}
