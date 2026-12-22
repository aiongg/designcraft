use craft_ui_widgets::runtime::inspect::{Element, Recorded, record};
use designcraft_color::SwatchValue;
use designcraft_doc::{Document, ItemId};
use egui::vec2;
use egui::{Event, Key, Modifiers, PointerButton, UiBuilder};
use egui_kittest::{
    Harness,
    kittest::{NodeT, Queryable},
};
use serde_json::Value;
use serde_json::json;
use std::sync::Arc;

use super::list::picked_swatch;
use super::names_swatch;
use crate::DesignApp;

struct Rig {
    app: DesignApp,
    controls: Option<Arc<Recorded>>,
    enabled: bool,
    sizing: bool,
    visible: bool,
    height: f32,
    viewport: egui::Rect,
    scrolled: bool,
    outside: egui::Rect,
}
struct Snapshot {
    doc: Arc<Document>,
    saved: Arc<Document>,
    owner: (u64, u64),
    revisions: (u64, u64),
    selection: String,
    history: (usize, usize),
    journal: usize,
}
fn frame(h: &mut Harness<'_, Rig>, event: Option<Event>) {
    let mut raw = std::mem::take(h.input_mut());
    if let Some(event) = event {
        raw.events.push(event);
    }
    let ctx = h.ctx.clone();
    h.state_mut().app.raw_input_hook(&ctx, &mut raw);
    *h.input_mut() = raw;
    h.step();
}
fn idle(h: &mut Harness<'_, Rig>, count: usize) {
    for _ in 0..count {
        frame(h, None);
    }
}
fn key(h: &mut Harness<'_, Rig>, key: Key) {
    for pressed in [true, false] {
        frame(h, Some(Event::Key { key, physical_key: None, pressed, repeat: false, modifiers: Modifiers::NONE }));
    }
    idle(h, 2);
}
fn press(h: &mut Harness<'_, Rig>, at: egui::Pos2, pressed: bool) {
    frame(h, Some(Event::PointerButton { pos: at, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE }));
}
fn click(h: &mut Harness<'_, Rig>, at: egui::Pos2) {
    frame(h, Some(Event::PointerMoved(at)));
    press(h, at, true);
    press(h, at, false);
    idle(h, 2);
}
fn wait_click_interval(h: &mut Harness<'_, Rig>) {
    let seconds = h.ctx.options(|o| o.input_options.max_double_click_delay);
    idle(h, (seconds / 0.05).ceil() as usize + 2);
}
/// The row of `name` in the framework's swatch list, a tree that draws the rows in its view only.
fn drawn(h: &Harness<'_, Rig>, name: &str) -> Option<egui::Rect> {
    h.query_by(|node| node.role() == egui::accesskit::Role::TreeItem && node.label().is_some_and(|label| names_swatch(&label, name)))
        .map(|node| node.rect())
}
fn row(h: &Harness<'_, Rig>, name: &str) -> egui::Rect {
    drawn(h, name).unwrap_or_else(|| panic!("no row {name:?} in view"))
}
/// Whether the row of `name` shows, whole but for what the edge of the list may cut.
fn shows(h: &Harness<'_, Rig>, name: &str) -> bool {
    drawn(h, name).is_some_and(|rect| rect.height() >= 16.0 && h.state().viewport.contains_rect(rect))
}
fn rows_in_view(h: &Harness<'_, Rig>) -> Vec<(Option<String>, egui::Rect)> {
    h.query_all_by_role(egui::accesskit::Role::TreeItem).map(|node| (node.accesskit_node().label(), node.rect())).collect()
}
/// Wheels the list until the row of `name` shows: down to its end, then up.
fn reveal(h: &mut Harness<'_, Rig>, name: &str) -> egui::Pos2 {
    let mut down = true;
    for _ in 0..40 {
        if shows(h, name) {
            break;
        }
        let (before, viewport) = (rows_in_view(h), h.state().viewport);
        frame(h, Some(Event::PointerMoved(viewport.center())));
        let delta_y = match drawn(h, name).filter(|rect| rect.height() >= 1.0) {
            Some(rect) => viewport.center().y - rect.center().y,
            None if down => -viewport.height() * 0.25,
            None => viewport.height() * 0.25,
        };
        let delta = vec2(0.0, delta_y);
        for phase in [egui::TouchPhase::Start, egui::TouchPhase::Move, egui::TouchPhase::End] {
            frame(
                h,
                Some(Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Point,
                    delta: if phase == egui::TouchPhase::Move { delta } else { egui::Vec2::ZERO },
                    phase,
                    modifiers: Modifiers::NONE,
                    source: egui::MouseWheelSource::Wheel,
                }),
            );
        }
        idle(h, 2);
        if rows_in_view(h) == before {
            down = !down;
        } else {
            h.state_mut().scrolled = true;
        }
    }
    let rect = row(h, name);
    // The middle of the row is in the name's column whichever way the row reads; the ends hold the chip and the marks.
    let at = rect.center();
    assert!(rect.height() >= 8.0 && h.state().viewport.contains(at), "the same real row must be physically visible: {rect:?}");
    at
}
/// The framework list's rename field is named after the name it renames.
fn editor_name(_: &Harness<'_, Rig>, source: &str) -> String {
    source.to_owned()
}
fn editor(h: &Harness<'_, Rig>, source: &str) -> Element {
    let name = editor_name(h, source);
    let fields: Vec<_> = h
        .state()
        .controls
        .as_ref()
        .unwrap()
        .elements
        .iter()
        .filter(|element| {
            element.component == "TextField" && element.facts.as_ref().is_some_and(|facts| facts.name.as_deref() == Some(name.as_str()))
        })
        .cloned()
        .collect();
    assert_eq!(fields.len(), 1, "the real installed name editor, not a header field");
    let field = fields[0].clone();
    assert!(h.state().viewport.contains_rect(field.rect));
    assert!(row(h, source).contains_rect(field.rect), "the original row's actual name allocation");
    field
}
/// The open rename: the name it renames and the text typed, from the list's rename field (its name and value).
fn draft(h: &Harness<'_, Rig>) -> Option<(String, String)> {
    let controls = h.state().controls.as_ref()?;
    let field = controls.elements.iter().find(|element| element.component == "TextField")?;
    let facts = field.facts.as_ref()?;
    Some((facts.name.clone().unwrap_or_default(), facts.value.clone().unwrap_or_default()))
}
fn open(h: &mut Harness<'_, Rig>, source: &str) {
    // A click picks the row, and a click on the row that is the sole pick starts its rename. The swatch the selection
    // has in front is the pick from the first frame, so one click opens its editor; any other row takes two.
    for _ in 0..2 {
        if draft(h).as_ref().map(|value| value.0.as_str()) == Some(source) {
            break;
        }
        let at = reveal(h, source);
        click(h, at);
        wait_click_interval(h);
    }
    assert_eq!(draft(h).as_ref().map(|value| value.0.as_str()), Some(source));
    editor(h, source);
}
fn type_name(h: &mut Harness<'_, Rig>, name: &str) {
    frame(h, Some(Event::Text(name.to_owned())));
    idle(h, 2);
    assert_eq!(draft(h).unwrap().1, name, "normal one-time select-on-focus replaced the full original name");
}
fn snapshot(h: &Harness<'_, Rig>) -> Snapshot {
    let st = h.state().app.session.active().unwrap();
    Snapshot {
        doc: st.doc.clone(),
        saved: st.saved_doc.clone(),
        owner: (st.uid, st.identity_epoch),
        revisions: (st.revision, st.saved_revision),
        selection: format!("{:?}", st.selection),
        history: (st.history.undo.len(), st.history.redo.len()),
        journal: h.state().app.session.journal.len(),
    }
}
#[track_caller]
fn unchanged(h: &Harness<'_, Rig>, before: &Snapshot) {
    let now = snapshot(h);
    let since = &h.state().app.session.journal[before.journal.min(h.state().app.session.journal.len())..];
    assert!(Arc::ptr_eq(&now.doc, &before.doc), "the document was replaced; commands since: {since:?}");
    assert!(Arc::ptr_eq(&now.saved, &before.saved));
    assert_eq!(
        (now.owner, now.revisions, now.selection, now.history, now.journal),
        (before.owner, before.revisions, before.selection.clone(), before.history, before.journal)
    );
}
fn renamed(before: &Document, from: &str, to: &str) -> Document {
    let mut expected = before.clone();
    let swatch = expected.swatches.iter_mut().find(|swatch| swatch.name == from).unwrap();
    swatch.name = to.to_owned();
    swatch.named = true;
    expected.rename_swatch_refs(from, to);
    expected.refresh_gradient_stops();
    expected
}
fn rename_calls(h: &Harness<'_, Rig>, start: usize) -> Vec<Value> {
    h.state().app.session.journal[start..].iter().filter(|(command, _)| command == "swatch.options").map(|(_, args)| args.clone()).collect()
}
fn fixture() -> (DesignApp, [u64; 2]) {
    let mut s = designcraft_engine::Session::new();
    s.execute("file.new", &json!({})).unwrap();
    for (name, color) in [("Brand", "#d03010"), ("Other", "#108080")] {
        s.execute("swatch.create", &json!({"name":name,"color":color})).unwrap();
    }
    let made = s.execute("frame.create", &json!({"rect":[30,30,180,130],"content":"text","text":"Hello"})).unwrap();
    let first = made["id"].as_u64().unwrap();
    s.execute("object.fill", &json!({"ids":[first],"swatch":"Brand"})).unwrap();
    s.execute("object.stroke", &json!({"ids":[first],"swatch":"Brand"})).unwrap();
    s.execute("text.select", &json!({"story":made["story"],"anchor":0,"focus":3})).unwrap();
    s.execute("type.char", &json!({"attrs":{"fill":"Brand"}})).unwrap();
    s.execute("swatch.newColorGroup", &json!({"name":"Brand Colors","swatches":["Brand"]})).unwrap();
    s.execute("style.character.create", &json!({"name":"Accent"})).unwrap();
    s.edit(|doc, _| {
        doc.styles_mut().char_style_mut("Accent").unwrap().chars.fill = Some("Brand".into());
        doc.styles_mut().para_mut(designcraft_doc::BASIC_PARAGRAPH).unwrap().para.shading_color = Some("Brand".into());
        doc.swatches.push(designcraft_color::Swatch {
            name: "Brand Half".into(),
            value: SwatchValue::Tint { base: "Brand".into(), tint: 0.5 },
            locked: false,
            named: true,
            hidden: false,
            overprint: false,
            imported: false,
            mixed: None,
        });
        Ok(())
    })
    .unwrap();
    let second = s.execute("frame.create", &json!({"rect":[200,30,270,110],"content":"unassigned"})).unwrap()["id"].as_u64().unwrap();
    s.execute("object.fill", &json!({"ids":[second],"swatch":"Other"})).unwrap();
    s.execute("selection.set", &json!({"ids":[first]})).unwrap();
    s.execute("frame.create", &json!({"rect":[300,30,340,80]})).unwrap();
    s.execute("edit.undo", &json!({})).unwrap();
    assert!(!s.active().unwrap().history.undo.is_empty());
    assert_eq!(s.active().unwrap().history.redo.len(), 1);
    (DesignApp::new_for_panel_tests(s, crate::Services::default()), [first, second])
}
fn harness(mut app: DesignApp) -> Harness<'static, Rig> {
    let ctx = egui::Context::default();
    app.install_framework(&ctx);
    app.egui_ctx = Some(ctx.clone());
    app.raw_input_hook(&ctx, &mut egui::RawInput::default());
    let mut fonts = false;
    let mut h = Harness::builder().with_context(ctx).with_size(vec2(380.0, 720.0)).with_step_dt(0.05).build_ui_state(
        move |ui, state: &mut Rig| {
            if !fonts {
                crate::theme::install_fonts(ui.ctx(), &state.app.ui.language);
                fonts = true;
                return;
            }
            state.controls = None;
            if !state.visible {
                return;
            }
            let builder = if state.sizing { UiBuilder::new().sizing_pass() } else { UiBuilder::new() };
            ui.scope_builder(builder, |ui| {
                ui.add_enabled_ui(state.enabled, |ui| {
                    state.controls = record(ui, egui::Id::unique("swatches-rename-apply-workflow"), |ui| {
                        egui::Frame::NONE.inner_margin(egui::Margin::same(8)).show(ui, |ui| {
                            // The panel scrolls its own list in the room the dock gives it.
                            let size = vec2(ui.available_width(), state.height);
                            state.viewport = egui::Rect::from_min_size(ui.cursor().min, size);
                            ui.allocate_ui_with_layout(size, egui::Layout::top_down(egui::Align::Min), |ui| {
                                ui.set_min_size(size);
                                crate::dock::panel_body(&mut state.app, ui, "swatches");
                            });
                        });
                    })
                    .1;
                    state.outside = ui.button("Next native control").rect;
                });
            });
        },
        Rig {
            app,
            controls: None,
            enabled: true,
            sizing: false,
            visible: true,
            height: 600.0,
            viewport: egui::Rect::NOTHING,
            scrolled: false,
            outside: egui::Rect::NOTHING,
        },
    );
    h.input_mut().max_texture_side = Some(8192);
    idle(&mut h, 4);
    h
}

#[test]
fn installed_rename_then_live_row_apply_two_undos_and_redos_preserve_the_complete_document() {
    let (app, ids) = fixture();
    let mut h = harness(app);
    open(&mut h, "Brand");
    let before = snapshot(&h);
    let name = "  Signal & α  ";
    type_name(&mut h, name);
    unchanged(&h, &before);
    key(&mut h, Key::Enter);
    assert!(draft(&h).is_none());
    assert_eq!(rename_calls(&h, before.journal), vec![json!({"name":"Brand","to":"Signal & α"})]);
    let expected = renamed(&before.doc, "Brand", "Signal & α");
    let after = snapshot(&h);
    assert_eq!(after.doc.as_ref(), &expected);
    assert_eq!(after.history, (before.history.0 + 1, 0));
    assert_eq!(after.owner, before.owner);
    assert!(Arc::ptr_eq(&after.saved, &before.saved));
    h.state_mut().app.run("selection.set", json!({"ids":[ids[1]]})).unwrap();
    idle(&mut h, 2);
    let apply_before = snapshot(&h);
    let at = reveal(&mut h, "Signal & α");
    click(&mut h, at);
    let mut applied = expected.clone();
    applied.item_mut(ItemId(ids[1])).unwrap().fill.swatch = "Signal & α".into();
    assert_eq!(h.state().app.session.active().unwrap().doc.as_ref(), &applied);
    assert_eq!(&h.state().app.session.journal[apply_before.journal..], &[("object.fill".to_owned(), json!({"swatch":"Signal & α"}))]);
    assert_eq!(snapshot(&h).history, (before.history.0 + 2, 0));
    for document in [&expected, before.doc.as_ref()] {
        h.state_mut().app.run("edit.undo", json!({})).unwrap();
        idle(&mut h, 2);
        assert_eq!(h.state().app.session.active().unwrap().doc.as_ref(), document);
    }
    for document in [&expected, &applied] {
        h.state_mut().app.run("edit.redo", json!({})).unwrap();
        idle(&mut h, 2);
        assert_eq!(h.state().app.session.active().unwrap().doc.as_ref(), document);
    }
    let settled = snapshot(&h);
    idle(&mut h, 8);
    unchanged(&h, &settled);
}

#[test]
fn installed_clean_pointer_loss_closes_the_actual_editor_without_a_command_or_model_edit() {
    let (app, _) = fixture();
    let mut h = harness(app);
    open(&mut h, "Brand");
    let before = snapshot(&h);
    let at = h.state().outside.center();
    click(&mut h, at);
    assert!(draft(&h).is_none(), "the editor is still open: {:?}; egui focus: {:?}", draft(&h), h.ctx.memory(|memory| memory.focused()));
    unchanged(&h, &before);
    assert!(rename_calls(&h, before.journal).is_empty());
    idle(&mut h, 5);
    unchanged(&h, &before);
}

#[test]
fn installed_dirty_pointer_loss_renames_once_and_preserves_the_other_row_picked_and_applied() {
    let (app, ids) = fixture();
    let mut h = harness(app);
    open(&mut h, "Brand");
    let before = snapshot(&h);
    type_name(&mut h, "  New Brand  ");
    let at = reveal(&mut h, "Other");
    click(&mut h, at);
    idle(&mut h, 2);
    assert!(draft(&h).is_none());
    assert_eq!(rename_calls(&h, before.journal), vec![json!({"name":"Brand","to":"New Brand"})]);
    let mut expected = renamed(&before.doc, "Brand", "New Brand");
    expected.item_mut(ItemId(ids[0])).unwrap().fill.swatch = "Other".into();
    assert_eq!(h.state().app.session.active().unwrap().doc.as_ref(), &expected);
    assert_eq!(picked_swatch(&h.state().app).as_deref(), Some("Other"));
    let after = snapshot(&h);
    idle(&mut h, 5);
    unchanged(&h, &after);
}

#[test]
fn installed_blank_or_trim_unchanged_enter_closes_without_rename_history_or_retry() {
    for name in ["Brand", "  Brand  ", " \u{2003} "] {
        let (app, _) = fixture();
        let mut h = harness(app);
        open(&mut h, "Brand");
        let before = snapshot(&h);
        type_name(&mut h, name);
        unchanged(&h, &before);
        key(&mut h, Key::Enter);
        assert!(draft(&h).is_none());
        unchanged(&h, &before);
        idle(&mut h, 5);
        unchanged(&h, &before);
    }
}

#[test]
fn installed_duplicate_name_refusal_closes_once_without_document_identity_or_history_changes() {
    let (app, _) = fixture();
    let mut h = harness(app);
    open(&mut h, "Brand");
    let before = snapshot(&h);
    type_name(&mut h, "Other");
    key(&mut h, Key::Enter);
    assert!(draft(&h).is_none());
    unchanged(&h, &before);
    assert!(h.state().app.ui.status.contains("exists"));
    idle(&mut h, 6);
    unchanged(&h, &before);
}

#[test]
fn installed_dirty_escape_cancels_and_clean_idle_escape_matches_the_actual_native_route() {
    let (app, _) = fixture();
    let mut h = harness(app);
    open(&mut h, "Brand");
    let before = snapshot(&h);
    type_name(&mut h, "Abandoned");
    key(&mut h, Key::Escape);
    assert!(draft(&h).is_none());
    unchanged(&h, &before);
    let (app, _) = fixture();
    let mut h = harness(app);
    open(&mut h, "Brand");
    let before = snapshot(&h);
    key(&mut h, Key::Escape);
    unchanged(&h, &before);
}

#[test]
fn installed_tab_closes_clean_text_and_commits_dirty_text_once_without_pointer_cause_inference() {
    for to in ["Brand", "Tabbed Brand"] {
        let (app, _) = fixture();
        let mut h = harness(app);
        open(&mut h, "Brand");
        let before = snapshot(&h);
        if to != "Brand" {
            type_name(&mut h, to);
        }
        key(&mut h, Key::Tab);
        assert!(draft(&h).is_none());
        if to == "Brand" {
            unchanged(&h, &before);
        } else {
            assert_eq!(rename_calls(&h, before.journal), vec![json!({"name":"Brand","to":to})]);
            assert_eq!(h.state().app.session.active().unwrap().doc.as_ref(), &renamed(&before.doc, "Brand", to));
            assert_eq!(snapshot(&h).history, (before.history.0 + 1, 0));
        }
        let settled = snapshot(&h);
        idle(&mut h, 5);
        unchanged(&h, &settled);
    }
}

#[test]
fn installed_global_rename_survives_live_object_selection_changes_with_the_same_editor_identity() {
    let (app, ids) = fixture();
    let mut h = harness(app);
    open(&mut h, "Brand");
    let field = editor(&h, "Brand");
    type_name(&mut h, "Global Brand");
    h.state_mut().app.run("selection.set", json!({"ids":[ids[1]]})).unwrap();
    idle(&mut h, 2);
    assert_eq!(editor(&h, "Brand").id, field.id, "object selection is not the named swatch's lifetime");
    let before = snapshot(&h);
    key(&mut h, Key::Enter);
    let after = snapshot(&h);
    assert_eq!(after.selection, before.selection);
    assert_eq!(after.doc.as_ref(), &renamed(&before.doc, "Brand", "Global Brand"));
    assert_eq!(after.doc.item(ItemId(ids[1])).unwrap().fill.swatch, "Other");
    assert_eq!(rename_calls(&h, before.journal), vec![json!({"name":"Brand","to":"Global Brand"})]);
    let at = reveal(&mut h, "Global Brand");
    click(&mut h, at);
    assert_eq!(h.state().app.session.active().unwrap().doc.item(ItemId(ids[1])).unwrap().fill.swatch, "Global Brand");
}

#[test]
fn installed_held_editor_input_retires_after_observed_disabled_sizing_and_absent_parent_lifetimes() {
    for change in ["disabled", "sizing", "absent"] {
        let (app, _) = fixture();
        let mut h = harness(app);
        open(&mut h, "Brand");
        type_name(&mut h, "Retired");
        let at = editor(&h, "Brand").rect.center();
        frame(&mut h, Some(Event::PointerMoved(at)));
        press(&mut h, at, true);
        match change {
            "disabled" => h.state_mut().enabled = false,
            "sizing" => h.state_mut().sizing = true,
            _ => h.state_mut().visible = false,
        }
        let before = snapshot(&h);
        idle(&mut h, 3);
        unchanged(&h, &before);
        press(&mut h, at, false);
        h.state_mut().enabled = true;
        h.state_mut().sizing = false;
        h.state_mut().visible = true;
        idle(&mut h, 3);
        key(&mut h, Key::Enter);
        key(&mut h, Key::Space);
        assert!(draft(&h).is_none(), "{change} must retire the old editor");
        unchanged(&h, &before);
        open(&mut h, "Brand");
        type_name(&mut h, "Fresh");
        let fresh = snapshot(&h);
        key(&mut h, Key::Enter);
        assert_eq!(rename_calls(&h, fresh.journal), vec![json!({"name":"Brand","to":"Fresh"})]);
    }
}

#[test]
fn installed_held_editor_input_retires_after_observed_hidden_locked_removed_or_externally_renamed_sources() {
    for change in ["hidden", "locked", "removed", "renamed"] {
        let (app, _) = fixture();
        let mut h = harness(app);
        open(&mut h, "Brand");
        type_name(&mut h, "Retired");
        let at = editor(&h, "Brand").rect.center();
        frame(&mut h, Some(Event::PointerMoved(at)));
        press(&mut h, at, true);
        match change {
            "removed" => {
                h.state_mut().app.run("swatch.delete", json!({"name":"Brand","unnamed":true})).unwrap();
            }
            "renamed" => {
                h.state_mut().app.run("swatch.options", json!({"name":"Brand","to":"External"})).unwrap();
            }
            _ => {
                h.state_mut()
                    .app
                    .session
                    .edit(|doc, _| {
                        let swatch = doc.swatches.iter_mut().find(|swatch| swatch.name == "Brand").unwrap();
                        if change == "hidden" {
                            swatch.hidden = true;
                        } else {
                            swatch.locked = true;
                        }
                        Ok(())
                    })
                    .unwrap();
            }
        }
        let before = snapshot(&h);
        // The keys of the held editor input go down while the source changes, before any pass has observed it: they are
        // the editor's, and must apply nothing. (A key pressed after the editor is gone is the list's, which has taken
        // the focus back: Enter on its current row is a real activation, not stale input.)
        for pressed in [true, false] {
            for key in [Key::Enter, Key::Space] {
                h.input_mut().events.push(Event::Key { key, physical_key: None, pressed, repeat: false, modifiers: Modifiers::NONE });
            }
            frame(&mut h, None);
        }
        idle(&mut h, 2);
        press(&mut h, at, false);
        assert!(draft(&h).is_none(), "{change} must retire the observed source");
        unchanged(&h, &before);
        assert!(rename_calls(&h, before.journal).is_empty());
    }
}

#[test]
fn installed_physical_group_collapse_retires_the_editor_before_a_later_return_can_apply_its_old_draft() {
    let (app, _) = fixture();
    let mut h = harness(app);
    open(&mut h, "Brand");
    type_name(&mut h, "Retired");
    let before = snapshot(&h);
    let group = row(&h, "Brand Colors").center();
    click(&mut h, group);
    idle(&mut h, 2);
    assert!(draft(&h).is_none());
    unchanged(&h, &before);
    wait_click_interval(&mut h);
    click(&mut h, group);
    key(&mut h, Key::Enter);
    unchanged(&h, &before);
    // Enter on the folder the click focused is the list's own keyboard activation: it opens the folder's name field. The
    // folder is open for the rename that follows.
    let brand_shown = |h: &Harness<'_, Rig>| {
        h.query_all_by(|node| node.role() == egui::accesskit::Role::TreeItem && node.label().is_some_and(|label| names_swatch(&label, "Brand")))
            .next()
            .is_some()
    };
    if !brand_shown(&h) {
        wait_click_interval(&mut h);
        click(&mut h, group);
    }
    assert!(brand_shown(&h), "the folder is open again");
    open(&mut h, "Brand");
    type_name(&mut h, "Returned");
    let fresh = snapshot(&h);
    key(&mut h, Key::Enter);
    assert_eq!(rename_calls(&h, fresh.journal), vec![json!({"name":"Brand","to":"Returned"})]);
}

#[test]
fn installed_held_editor_input_retires_on_document_swap_same_uid_epoch_replacement_and_close() {
    for change in ["document", "epoch", "close"] {
        let (app, _) = fixture();
        let mut h = harness(app);
        open(&mut h, "Brand");
        type_name(&mut h, "Retired");
        let at = editor(&h, "Brand").rect.center();
        frame(&mut h, Some(Event::PointerMoved(at)));
        press(&mut h, at, true);
        match change {
            "document" => {
                h.state_mut().app.run("file.new", json!({})).unwrap();
                h.state_mut().app.run("swatch.create", json!({"name":"Brand","color":"#00aabb"})).unwrap();
            }
            "epoch" => {
                let old = h.state().app.session.active().unwrap();
                let mut replacement = designcraft_engine::DocState::new((*old.doc).clone(), old.path.clone());
                replacement.uid = old.uid;
                replacement.selection = old.selection.clone();
                assert_ne!(replacement.identity_epoch, old.identity_epoch);
                *h.state_mut().app.session.active_mut().unwrap() = replacement;
            }
            _ => {
                h.state_mut().app.run("file.close", json!({})).unwrap();
                assert!(h.state().app.session.active().is_none());
            }
        }
        if change == "close" {
            let journal = h.state().app.session.journal.len();
            idle(&mut h, 2);
            press(&mut h, at, false);
            key(&mut h, Key::Enter);
            assert_eq!(h.state().app.session.journal.len(), journal);
            assert!(draft(&h).is_none());
            h.state_mut().app.run("file.new", json!({})).unwrap();
            h.state_mut().app.run("swatch.create", json!({"name":"Brand","color":"#00aabb"})).unwrap();
            let before = snapshot(&h);
            idle(&mut h, 3);
            key(&mut h, Key::Enter);
            unchanged(&h, &before);
        } else {
            let before = snapshot(&h);
            idle(&mut h, 2);
            press(&mut h, at, false);
            key(&mut h, Key::Enter);
            key(&mut h, Key::Space);
            assert!(draft(&h).is_none());
            unchanged(&h, &before);
        }
    }
}

#[test]
fn installed_real_double_click_still_opens_options_and_locked_names_never_start_an_editor() {
    let (app, _) = fixture();
    let mut h = harness(app);
    // Brand is the swatch in front, so it is the pick already: a click first would start its rename.
    let at = reveal(&mut h, "Brand");
    let start = h.state().app.session.journal.len();
    frame(&mut h, Some(Event::PointerMoved(at)));
    for _ in 0..2 {
        press(&mut h, at, true);
        press(&mut h, at, false);
    }
    idle(&mut h, 3);
    assert_eq!(h.state().app.ui.dialog.as_ref().map(|dialog| dialog.id.as_str()), Some("swatchOptions"));
    assert!(draft(&h).is_none());
    assert!(rename_calls(&h, start).is_empty());
    h.state_mut().app.ui.dialog = None;
    wait_click_interval(&mut h);
    let at = reveal(&mut h, "[Black]");
    click(&mut h, at);
    wait_click_interval(&mut h);
    click(&mut h, at);
    wait_click_interval(&mut h);
    assert!(draft(&h).is_none());
    assert!(h.state().app.session.active().unwrap().doc.swatch("[Black]").unwrap().locked);
}

#[test]
fn installed_real_scroll_host_and_full_unicode_names_have_no_sdk_default_length_truncation_in_german_and_rtl() {
    for language in ["de", "ar"] {
        let (mut app, _) = fixture();
        app.ui.language = language.into();
        let mut h = harness(app);
        h.state_mut().height = 220.0;
        idle(&mut h, 3);
        assert!(!shows(&h, "Brand"), "the grouped row starts out of the short list's view");
        // The keyboard gets to it without the wheel, and the focus a screen reader reads goes with it.
        h.get_by(|node| node.role() == egui::accesskit::Role::TreeItem && node.label().is_some_and(|label| names_swatch(&label, "[None]"))).focus();
        idle(&mut h, 2);
        key(&mut h, Key::End);
        assert!(shows(&h, "Brand"), "End scrolls to the last row");
        let focused = h
            .query_all_by_role(egui::accesskit::Role::TreeItem)
            .find(|node| node.accesskit_node().is_focused())
            .and_then(|node| node.accesskit_node().label());
        assert!(focused.is_some_and(|label| names_swatch(&label, "Brand")), "and moves the focus there");
        key(&mut h, Key::Home);
        assert!(!shows(&h, "Brand"));
        open(&mut h, "Brand");
        assert!(h.state().scrolled, "real wheel revealed the grouped row");
        let before = snapshot(&h);
        let full = format!("{} & α آخر", "Long名".repeat(230));
        assert!(full.chars().count() > 1024);
        type_name(&mut h, &full);
        unchanged(&h, &before);
        assert!(
            h.query_all_by_role(egui::accesskit::Role::TextInput).any(|node| node.accesskit_node().value().as_deref() == Some(full.as_str())),
            "full public text value, not clipped paint or a fallback label"
        );
        key(&mut h, Key::Enter);
        assert_eq!(rename_calls(&h, before.journal), vec![json!({"name":"Brand","to":full})]);
        assert_eq!(h.state().app.session.active().unwrap().doc.as_ref(), &renamed(&before.doc, "Brand", &full));
        open(&mut h, &full);
        type_name(&mut h, "Short");
        let replace = snapshot(&h);
        key(&mut h, Key::Enter);
        assert_eq!(
            rename_calls(&h, replace.journal),
            vec![json!({"name":full,"to":"Short"})],
            "full Unicode source identity and one-shot replacement selection"
        );
    }
}
