//! Window › Output › Preflight: whether the active document is checked, with which profile, the
//! issues last found, and the page and item each one leads to. Also the profile menu, which the
//! status bar shows too, and the steps that keep a profile in the document.

use craft_behavior::Proposal;
use craft_theme::ControlSize;
use craft_ui_widgets::buttons::{Button, IconButton};
use craft_ui_widgets::choice::Checkbox;
use craft_ui_widgets::contract::{Bind, Props as _, Show as _, ShowContainer as _, Trigger};
use craft_ui_widgets::display::{Divider, Elide, Shade, Text};
use craft_ui_widgets::menu::{Menu, MenuItem};
use craft_ui_widgets::primitives::IconSpec;
use craft_ui_widgets::style::{TypeRole, Variant};
use designcraft_doc::presets::same_name;
use designcraft_engine::cmd::preflight::{Resolved, embedded, resolved};
use designcraft_engine::preflight_profile::{PreflightProfile, RULES};
use designcraft_engine::presets::{self, Source};
use serde_json::json;

use super::properties::{block, sub};
use crate::DesignApp;
use crate::theme::Tokens;
use crate::widgets::{FIELD_H, divider};

/// The panel menu's commands.
pub(crate) const OPTIONS_COMMAND: &str = "app.preflightOptions";
pub(crate) const PROFILES_COMMAND: &str = "app.defineProfiles";
pub(crate) const FOR_ALL_COMMAND: &str = "app.preflightForAll";

/// Command `id` as the panel menu's row names it. The parameter tells the row from Quick Apply's pick of the same
/// command, which Quick Apply runs itself; the commands don't read it.
pub(crate) fn menu_command(id: &str) -> craft_keymap::CommandRef {
    craft_keymap::CommandRef::with_params(id, json!({"panel": "preflight"}))
}

/// The Preflight panel's own menu rows, which the dock shows on its tab strip.
pub(crate) fn menu_rows() -> Vec<craft_ui_widgets::menu::PanelRow> {
    use craft_ui_widgets::menu::PanelRow;
    [OPTIONS_COMMAND, PROFILES_COMMAND, FOR_ALL_COMMAND].map(|id| PanelRow::Command(menu_command(id))).into()
}

/// The definitions of [`menu_rows`]'s commands for the board, labelled in `lang`; the app runs them.
pub(crate) fn menu_defs(lang: &str) -> Vec<craft_keymap::CommandDef> {
    use craft_keymap::{CommandDef, CommandKind, Dispatch, Scope};
    let def = |id, label| CommandDef::new(menu_command(id), crate::i18n::tr(lang, label), Scope::app()).with_dispatch(Dispatch::App);
    vec![
        def(OPTIONS_COMMAND, "Preflight Options…"),
        def(PROFILES_COMMAND, "Define Profiles…"),
        def(FOR_ALL_COMMAND, "Enable Preflight for All Documents").with_kind(CommandKind::Toggle),
    ]
}

/// What the profile menu asks for.
pub(crate) enum ProfileAsk {
    Choose(String),
    Define,
}

/// The profile menu: a button named "Profile: <name>" that paints `caption`, and the profiles it
/// opens: the built-ins, the document's own, the user's, then Define Profiles….
pub(crate) fn profile_menu(app: &DesignApp, ui: &mut egui::Ui, used: &Resolved, caption: &str, salt: &str) -> Option<ProfileAsk> {
    let lang = app.ui.language.as_str();
    let tr = |s: &str| crate::i18n::tr(lang, s).to_owned();
    let label = tr("Profile: {name}").replace("{name}", &used.name);
    let opener = Button::new(label).painted(caption.to_owned()).id_salt((salt, "button")).variant(Variant::GHOST).show(ui);
    let mut ask = None;
    let _ = Menu::new(tr("Preflight Profile")).id_salt((salt, "menu")).opened_by(&opener.response, Trigger::Click).show(ui, |ui, _| {
        let listed = presets::names::<PreflightProfile>(&app.session);
        let own = |name: &str| listed.iter().any(|l| l.source == Source::Document && same_name(&l.name, name));
        // The document's copy is the one its name finds, so a user profile of that name has no row.
        for row in listed.iter().filter(|l| l.source != Source::User || !own(&l.name)) {
            let shown = match row.source {
                Source::Document => tr("{name} (embedded)").replace("{name}", &row.name),
                _ => row.name.clone(),
            };
            let checked = row.source == used.source && same_name(&row.name, &used.name);
            if MenuItem::new(shown).id_salt((row.name.as_str(), row.source == Source::Document)).check(checked).show(ui).ran {
                ask = Some(ProfileAsk::Choose(row.name.clone()));
            }
        }
        Divider::horizontal().show(ui);
        if MenuItem::new(tr("Define Profiles…")).id_salt("define").show(ui).ran {
            ask = Some(ProfileAsk::Define);
        }
    });
    ask
}

/// Does what the profile menu asked for, and says a new choice.
pub(crate) fn run_profile_ask(app: &mut DesignApp, ask: ProfileAsk) {
    let said = match ask {
        ProfileAsk::Define => app.run(PROFILES_COMMAND, json!({})).map(|_| None),
        ProfileAsk::Choose(name) => app.run("preflight.setProfile", json!({"name": name})).map(|_| Some(("Profile set to {name}", name))),
    };
    report(app, said);
}

/// Says a step's result: a message with `{name}` in it and the name, or the error.
fn report(app: &mut DesignApp, said: Result<Option<(&str, String)>, String>) {
    match said {
        Ok(Some((message, name))) => {
            let message = crate::i18n::tr(&app.ui.language, message).replace("{name}", &name);
            app.status_announced(message);
        }
        Ok(None) => {}
        Err(e) => app.status_announced(e),
    }
}

/// The dialogs that ask before the document's own profile is replaced or removed.
pub(crate) const REPLACE_DIALOG: &str = "preflightReplaceEmbedded";
pub(crate) const REMOVE_DIALOG: &str = "preflightRemoveEmbedded";

/// The profile the document keeps, when it is not `name`: embedding `name` would replace it.
pub(crate) fn replaced_by(app: &DesignApp, name: &str) -> Option<String> {
    let held = embedded(&app.session.active()?.doc)?;
    (!same_name(&held.name, name)).then(|| held.name.clone())
}

/// The question [`REPLACE_DIALOG`] asks.
pub(crate) fn replace_question(lang: &str, held: &str, name: &str) -> String {
    crate::i18n::tr(lang, "Replace the embedded profile '{held}' with '{name}'?").replace("{held}", held).replace("{name}", name)
}

/// The question [`REMOVE_DIALOG`] asks.
pub(crate) fn remove_question(lang: &str, name: &str) -> String {
    crate::i18n::tr(lang, "Remove the embedded profile '{name}' from this document?").replace("{name}", name)
}

/// Keeps profile `name` in the document, in place of the one it has.
pub(crate) fn embed_profile(app: &mut DesignApp, name: &str) -> Result<serde_json::Value, String> {
    let done = app.run("preflight.embed", json!({"name": name, "replace": true}));
    report(app, done.clone().map(|_| Some(("Profile {name} embedded", name.to_owned()))));
    done
}

/// Removes the profile the document keeps.
pub(crate) fn unembed_profile(app: &mut DesignApp) -> Result<serde_json::Value, String> {
    let done = app.run("preflight.unembed", json!({}));
    report(app, done.clone().map(|r| Some(("Embedded profile {name} removed", r["name"].as_str().unwrap_or_default().to_owned()))));
    done
}

/// The Embed button beside the profile menu: pressed while the profile in use is the document's
/// own, when it removes it. Built-ins are never embedded.
fn embed_button(app: &mut DesignApp, ui: &mut egui::Ui, used: &Resolved) {
    let own = used.source == Source::Document;
    let label = crate::i18n::tr(&app.ui.language, if own { "Remove embedded profile" } else { "Embed this profile" }).to_owned();
    let tip = if own { label.clone() } else { crate::i18n::tr(&app.ui.language, "Embed this profile in the document").to_owned() };
    let clicked = IconButton::new(IconSpec::svg(crate::icons::id("preset-save")))
        .id_salt("preflight_embed")
        .label(label)
        .tooltip(tip)
        .selected(own)
        .enabled(used.source != Source::BuiltIn && app.session.active().is_some())
        .show(ui)
        .clicked();
    if !clicked {
        return;
    }
    if own {
        // The button removes the embedded profile; an entry an older file carries beside it is not it.
        let held = app.session.active().and_then(|st| embedded(&st.doc)).map(|e| e.name.clone());
        app.ui.dialog = held.map(|name| crate::dialogs::Dialog::new(REMOVE_DIALOG, json!({"name": name})));
    } else if let Some(held) = replaced_by(app, &used.name) {
        app.ui.dialog = Some(crate::dialogs::Dialog::new(REPLACE_DIALOG, json!({"name": used.name, "held": held})));
    } else {
        let _ = embed_profile(app, &used.name);
    }
}

/// What the profile in use leaves unsaid by the issue list: a chosen profile that is not there,
/// one that checks nothing, rules only Preflight Document checks.
fn profile_notes(app: &DesignApp, used: &Resolved) -> Vec<String> {
    let tr = |s: &str| crate::i18n::tr(&app.ui.language, s).to_owned();
    let mut out = Vec::new();
    if let Some(missing) = &used.missing {
        out.push(tr("Profile '{name}' not found; using {working}").replace("{name}", missing).replace("{working}", &used.name));
    }
    if used.profile.rules_on().0 == 0 {
        out.push(tr("All checks are off in {name}").replace("{name}", &used.name));
    }
    let unchecked: Vec<String> = RULES.iter().filter(|d| !d.live && used.profile.on(d.rule)).map(|d| tr(d.label)).collect();
    if !unchecked.is_empty() {
        out.push(tr("Not checked live: {rules}").replace("{rules}", &unchecked.join(", ")));
    }
    out
}

/// A result is a navigation target, never a row index or whichever item happens to be selected.
/// Keep the worker's last-known issues visible, but a held press cannot follow a new document
/// incarnation, revision, item, page, kind or message.
fn preflight_issue_button(app: &DesignApp, ui: &mut egui::Ui, issue: &designcraft_engine::cmd::preflight::Issue, page: Option<&str>) -> bool {
    let owner = app.session.active().map(|st| (st.uid, st.identity_epoch, st.revision));
    let id = ui.make_persistent_id(("preflight_issue", owner, issue.severity, issue.kind, &issue.message, issue.item, issue.page));
    let target_exists = app.session.active().is_some_and(|st| {
        issue.item.is_none_or(|id| st.doc.item(designcraft_doc::ItemId(id)).is_some()) && issue.page.is_none_or(|p| p < st.doc.page_count())
    });
    let sign = if issue.is_error() { "⛔" } else { "⚠" };
    let text = format!("{sign}  {}", issue.message);
    // Page and item context distinguish identical messages and expose the complete action name.
    let name = match (page, issue.item) {
        (Some(page), Some(item)) => format!("{text} · page {page} · item {item}"),
        (Some(page), None) => format!("{text} · page {page}"),
        (None, Some(item)) => format!("{text} · item {item}"),
        (None, None) => text,
    };
    // The row reads as the native one did: the sign at the panel's edge, the whole message wrapped beside it, and the
    // page on a line of its own under the message. The button covers the row and keeps the complete name as its
    // accessible name; its face paints nothing, for the sign and message laid over it (they take no input).
    const PAD_Y: f32 = 2.0;
    let width = ui.available_width();
    let mut mark = Text::new(sign).role(TypeRole::Label).enabled(target_exists);
    let mark_size = mark.measure_in(ui, Proposal::Ideal);
    let indent = mark_size.x + 4.0;
    let room = (width - indent).max(40.0);
    let mut message = Text::new(issue.message.clone()).role(TypeRole::Label).enabled(target_exists);
    let height = message.measure_in(ui, Proposal::Width(room)).y.max(mark_size.y);
    let row = block(ui, height + 2.0 * PAD_Y);
    let clicked =
        Button::new(name).painted("").id(id).enabled(target_exists).size(ControlSize::Sm).variant(Variant::GHOST).show_at(ui, row).clicked();
    mark.show_at(ui, sub(row, 0.0, PAD_Y, mark_size.x, mark_size.y));
    message.show_at(ui, sub(row, indent, PAD_Y, room, height));
    if let Some(page) = page {
        let mut line = Text::new(format!("page {page}")).role(TypeRole::Caption).shade(Shade::Muted).elide(Elide::End);
        let line_h = line.measure_in(ui, Proposal::Ideal).y;
        let at = block(ui, line_h);
        line.show_at(ui, sub(at, indent, 0.0, room, line_h));
    }
    clicked
}

/// The Preflight panel's status: Preflight is off, Checking, No errors, or the error and warning counts.
fn preflight_status(app: &DesignApp, live: bool, checking: bool, issues: &[designcraft_engine::cmd::preflight::Issue], errors: usize) -> String {
    if !live {
        crate::i18n::tr(&app.ui.language, "Preflight is off").to_string()
    } else if checking {
        crate::i18n::tr(&app.ui.language, "Checking").to_string()
    } else if issues.is_empty() {
        crate::i18n::tr(&app.ui.language, "No errors").to_string()
    } else {
        format!(
            "{}, {}",
            crate::i18n::count_label(&app.ui.language, "errors", errors),
            crate::i18n::count_label(&app.ui.language, "warnings", issues.len() - errors)
        )
    }
}

/// The colour of the Preflight status dot: dim when off or checking, green without errors, red with them.
fn preflight_dot(t: &Tokens, live: bool, checking: bool, errors: usize) -> egui::Color32 {
    if !live || checking {
        t.text_dim
    } else if errors == 0 {
        t.good
    } else {
        t.bad
    }
}

/// Goes to a Preflight issue: selects its item and shows its page.
fn preflight_go_to(app: &mut DesignApp, issue: &designcraft_engine::cmd::preflight::Issue) {
    if let Some(id) = issue.item {
        let _ = app.run("selection.set", json!({"ids": [id]}));
    }
    if let Some(p) = issue.page {
        crate::canvas::go_to_page(app, p);
    }
}

/// The panel's body.
pub fn preflight_panel(app: &mut DesignApp, ui: &mut egui::Ui) {
    let used = resolved(&app.session);
    ui.horizontal(|ui| {
        let live = crate::preflight_worker::live(app);
        let on_out = Checkbox::new(Bind::given(live))
            .id_salt("preflight_on")
            .label(crate::i18n::tr(&app.ui.language, "On").to_owned())
            .description(crate::i18n::tr(&app.ui.language, "Check this document while it is edited").to_owned())
            .enabled(app.session.active().is_some())
            .show(ui);
        if let Some(next) = on_out.events.committed().copied().filter(|next| *next != live) {
            let _ = app.run("preflight.setOn", json!({"on": next}));
        }
        if app.session.active().is_some() {
            let caption = format!("{} ▾", used.name);
            if let Some(ask) = profile_menu(app, ui, &used, &caption, "preflight_profile") {
                run_profile_ask(app, ask);
            }
            embed_button(app, ui, &used);
        }
    });
    for note in profile_notes(app, &used) {
        Text::new(note).role(TypeRole::Caption).shade(Shade::Muted).show(ui);
    }
    ui.add_space(4.0);
    let live = crate::preflight_worker::live(app);
    let found = crate::preflight_worker::issues(app, ui.ctx());
    // The active document's first check hasn't ended.
    let checking = live && found.is_none() && app.session.active().is_some();
    let issues = found.unwrap_or_default();
    let errors = issues.iter().filter(|i| i.is_error()).count();
    let b = block(ui, FIELD_H);
    // The status dot is drawing only; the status text after it is what is read out.
    let t = Tokens::get(ui.ctx());
    ui.painter().circle_filled(sub(b, 0.0, 6.0, 10.0, 10.0).center(), 4.5, preflight_dot(&t, live, checking, errors));
    Text::new(preflight_status(app, live, checking, &issues, errors)).show_at(ui, sub(b, 16.0, 0.0, (b.width() - 16.0).max(40.0), FIELD_H));
    divider(ui);
    for i in issues.iter() {
        let page = i.page.filter(|_| app.session.active().is_some()).map(|p| app.session.page_label(p));
        // The row shows the issue's page on its own line, under the message.
        if preflight_issue_button(app, ui, i, page.as_deref()) {
            preflight_go_to(app, i);
        }
    }
}

#[cfg(test)]
mod ui_preflight_navigation_tests {
    use super::*;
    use designcraft_doc::{Document, ItemId, Selection};
    use designcraft_engine::cmd::preflight::Issue;
    use egui::{Event, Key, Modifiers, PointerButton, vec2};
    use egui_kittest::{
        Harness,
        kittest::{NodeT, Queryable},
    };
    use std::sync::Arc;

    type History = Vec<(String, Arc<Document>, Selection)>;
    struct QuietDoc {
        uid: u64,
        epoch: u64,
        document: Arc<Document>,
        saved: Arc<Document>,
        undo: History,
        redo: History,
        saved_revision: u64,
        history_limit: usize,
        dirty: bool,
        selection: Selection,
    }

    fn quiet(app: &DesignApp) -> Vec<QuietDoc> {
        let history = |entries: &[designcraft_engine::HistoryEntry]| -> History {
            entries.iter().map(|entry| (entry.label.clone(), entry.doc.clone(), entry.selection.clone())).collect()
        };
        app.session
            .documents()
            .iter()
            .map(|st| QuietDoc {
                uid: st.uid,
                epoch: st.identity_epoch,
                document: Arc::clone(&st.doc),
                saved: Arc::clone(&st.saved_doc),
                undo: history(&st.history.undo),
                redo: history(&st.history.redo),
                saved_revision: st.saved_revision,
                history_limit: st.history.limit,
                dirty: st.is_dirty(),
                selection: st.selection.clone(),
            })
            .collect()
    }

    fn assert_quiet(app: &DesignApp, before: &[QuietDoc], navigation_uid: Option<u64>) {
        let now = quiet(app);
        assert_eq!(now.len(), before.len());
        for (now, before) in now.iter().zip(before) {
            assert_eq!(
                (now.uid, now.epoch, now.saved_revision, now.history_limit, now.dirty),
                (before.uid, before.epoch, before.saved_revision, before.history_limit, before.dirty)
            );
            assert!(Arc::ptr_eq(&now.document, &before.document), "navigation preserves each document allocation");
            assert!(Arc::ptr_eq(&now.saved, &before.saved), "navigation preserves each saved allocation");
            assert_eq!(now.document.as_ref(), before.document.as_ref());
            assert_eq!(now.saved.as_ref(), before.saved.as_ref());
            assert_eq!(now.undo, before.undo);
            assert_eq!(now.redo, before.redo);
            if Some(now.uid) != navigation_uid {
                assert_eq!(now.selection, before.selection, "another document is not a navigation target");
            }
        }
    }

    fn fixture() -> (DesignApp, Vec<u64>) {
        let mut app = DesignApp::new(designcraft_engine::Session::new(), crate::Services::default());
        app.run("file.new", json!({"pages": 3, "facingPages": false})).unwrap();
        let mut items = Vec::new();
        for page in 0..3 {
            let spread = app.session.active().unwrap().doc.page_loc(page).unwrap().0;
            let text = if page == 2 { String::new() } else { "Words that do not fit the frame. ".repeat(40) };
            let result = app.run("frame.create", json!({"spread": spread, "rect": [72, 72, 200, 100], "content": "text", "text": text})).unwrap();
            items.push(result["id"].as_u64().unwrap());
        }
        app.run("selection.set", json!({"ids": []})).unwrap();
        app.canvas_rect = Some(egui::Rect::from_min_size(egui::Pos2::ZERO, vec2(800.0, 600.0)));
        app.view_mut().unwrap().zoom = 1.0;
        (app, items)
    }

    fn issue(app: &mut DesignApp, ctx: &egui::Context, item: u64, kind: &str) -> Issue {
        // This official test path executes the REAL check_document inline once per state.
        // No injected issues, invented worker result or claim about background-thread completion.
        crate::preflight_worker::issues(app, ctx).unwrap().iter().find(|issue| issue.item == Some(item) && issue.kind == kind).unwrap().clone()
    }

    fn name(app: &DesignApp, issue: &Issue) -> String {
        let text = format!("{}  {}", if issue.severity == "error" { "⛔" } else { "⚠" }, issue.message);
        match (issue.page.map(|p| app.session.page_label(p)), issue.item) {
            (Some(page), Some(item)) => format!("{text} · page {page} · item {item}"),
            (Some(page), None) => format!("{text} · page {page}"),
            (None, Some(item)) => format!("{text} · item {item}"),
            (None, None) => text,
        }
    }

    fn harness(mut app: DesignApp) -> Harness<'static, DesignApp> {
        let ctx = egui::Context::default();
        app.install_framework(&ctx);
        let mut ready = false;
        let mut h = Harness::builder().with_context(ctx).with_size(vec2(640.0, 700.0)).build_ui_state(
            move |ui, app: &mut DesignApp| {
                if !ready {
                    crate::theme::install_fonts(ui.ctx(), &app.ui.language);
                    crate::theme::apply(ui.ctx(), &crate::theme::default_tokens());
                    ready = true;
                    return;
                }
                let _ =
                    craft_ui_widgets::runtime::inspect::record(ui, egui::Id::NULL.with("preflight_issue_test_region"), |ui| preflight_panel(app, ui));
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
    fn idle(h: &mut Harness<'_, DesignApp>, count: usize) {
        for _ in 0..count {
            frame(h, None);
        }
    }
    fn pointer(h: &mut Harness<'_, DesignApp>, pos: egui::Pos2, pressed: bool) {
        frame(h, Some(Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE }));
    }
    fn click(h: &mut Harness<'_, DesignApp>, label: &str) {
        let pos = h.get_by_role_and_label(egui::accesskit::Role::Button, label).rect().center();
        frame(h, Some(Event::PointerMoved(pos)));
        pointer(h, pos, true);
        pointer(h, pos, false);
        idle(h, 3);
    }
    fn key_event(h: &mut Harness<'_, DesignApp>, key: Key, pressed: bool) {
        frame(h, Some(Event::Key { key, physical_key: None, pressed, repeat: false, modifiers: Modifiers::NONE }));
    }
    fn key(h: &mut Harness<'_, DesignApp>, key: Key) {
        key_event(h, key, true);
        key_event(h, key, false);
        idle(h, 3);
    }
    fn tab_to(h: &mut Harness<'_, DesignApp>, label: &str) {
        let count = h.query_all_by_role(egui::accesskit::Role::Button).count();
        for _ in 0..count + 1 {
            if h.get_by_role_and_label(egui::accesskit::Role::Button, label).is_focused() {
                return;
            }
            key(h, Key::Tab);
        }
        assert!(h.get_by_role_and_label(egui::accesskit::Role::Button, label).is_focused(), "natural Tab reaches the exact real issue row");
    }
    fn issue_rows(h: &Harness<'_, DesignApp>) -> usize {
        h.query_all_by(|n| n.role() == egui::accesskit::Role::Button && n.label().is_some_and(|l| l.starts_with(['⛔', '⚠']))).count()
    }
    fn sdk_row(h: &Harness<'_, DesignApp>, label: &str) {
        let record = craft_ui_widgets::runtime::inspect::recorded(&h.ctx, egui::Id::NULL.with("preflight_issue_test_region")).unwrap();
        let matches: Vec<_> = record
            .elements
            .iter()
            .filter(|element| element.component == "Button" && element.facts.as_ref().and_then(|facts| facts.name.as_deref()) == Some(label))
            .collect();
        assert_eq!(matches.len(), 1, "the complete actual issue name resolves to one real SDK Button");
        assert!(!matches[0].facts.as_ref().unwrap().disabled);
        assert_eq!(h.get_all_by_role_and_label(egui::accesskit::Role::Button, label).count(), 1);
    }

    fn assert_navigation(h: &Harness<'_, DesignApp>, item: u64, page: usize, before: &[QuietDoc], journal_len: usize) {
        let app = h.state();
        let st = app.session.active().unwrap();
        assert_eq!(st.selection.items, vec![ItemId(item)]);
        assert_eq!(crate::canvas::current_page(app), Some(page));
        assert_eq!(app.session.journal.len(), journal_len + 1, "exactly one real selection command");
        assert_eq!(app.session.journal.last(), Some(&("selection.set".to_owned(), json!({"ids": [item]}))));
        assert_quiet(app, before, Some(st.uid));
    }

    /// The menu chooses the profile the document is checked with, and the button beside it keeps that profile in the
    /// document, then offers to remove it.
    #[test]
    fn ui_preflight_profile_menu_and_embed_button_act_on_the_document() {
        use egui::accesskit::Role;
        let (mut app, _) = fixture();
        let quiet = json!({"text": {"overset": {"on": false}}});
        app.run("preset.save", json!({"kind": "preflight", "name": "Proof", "settings": quiet})).unwrap();
        let mut h = harness(app);
        let embed =
            |h: &Harness<'_, DesignApp>, label: &str| h.query_by_role_and_label(Role::Button, label).map(|n| n.accesskit_node().is_disabled());
        assert_eq!(embed(&h, "Embed this profile"), Some(true), "a built-in is not embedded");
        click(&mut h, "Profile: [Basic]");
        let row = h.query_all_by(|n| n.label().as_deref() == Some("Proof")).next().expect("the user profile's row").rect().center();
        frame(&mut h, Some(Event::PointerMoved(row)));
        pointer(&mut h, row, true);
        pointer(&mut h, row, false);
        idle(&mut h, 3);
        assert_eq!(resolved(&h.state().session).name, "Proof");
        assert!(h.query_all_by(|n| n.label().is_some_and(|l| l.contains("Overset"))).next().is_none(), "the profile's rules are in force");
        click(&mut h, "Embed this profile");
        assert_eq!(resolved(&h.state().session).source, Source::Document);
        assert_eq!(embed(&h, "Remove embedded profile"), Some(false));
    }

    #[test]
    fn ui_preflight_sdk_pointer_targets_duplicate_messages_on_distinct_pages_without_editing() {
        let (mut app, items) = fixture();
        let ctx = egui::Context::default();
        let a = issue(&mut app, &ctx, items[0], "overset");
        let b = issue(&mut app, &ctx, items[1], "overset");
        assert_eq!(a.message, b.message, "fixture exercises duplicate real messages");
        assert_eq!((a.page, b.page), (Some(0), Some(1)));
        let names = [name(&app, &a), name(&app, &b)];
        assert_ne!(names[0], names[1]);
        let mut h = harness(app);
        let before = quiet(h.state());
        for (at, page) in [(1, 1), (0, 0)] {
            assert_eq!(h.get_all_by_role_and_label(egui::accesskit::Role::Button, &names[at]).count(), 1);
            sdk_row(&h, &names[at]);
            let journal = h.state().session.journal.len();
            click(&mut h, &names[at]);
            assert_navigation(&h, items[at], page, &before, journal);
            let after = h.state().session.journal.clone();
            idle(&mut h, 3);
            assert_eq!(h.state().session.journal, after, "idle never repeats navigation");
        }
    }

    #[test]
    fn ui_preflight_sdk_natural_tab_enter_and_space_target_actual_error_and_warning() {
        let (mut app, items) = fixture();
        let ctx = egui::Context::default();
        let error = issue(&mut app, &ctx, items[1], "overset");
        let warning = issue(&mut app, &ctx, items[2], "emptyText");
        assert_eq!((error.severity, warning.severity), ("error", "warning"));
        let targets = [(name(&app, &error), items[1], 1, Key::Enter), (name(&app, &warning), items[2], 2, Key::Space)];
        let mut h = harness(app);
        let before = quiet(h.state());
        for (label, item, page, activate) in targets {
            sdk_row(&h, &label);
            let journal = h.state().session.journal.clone();
            let selection = h.state().session.active().unwrap().selection.clone();
            tab_to(&mut h, &label);
            assert_eq!(h.state().session.journal, journal, "Tab is navigation only, not activation");
            assert_eq!(h.state().session.active().unwrap().selection, selection);
            let focused = h.get_by_role_and_label(egui::accesskit::Role::Button, &label).accesskit_node().id();
            let actual_focus: Vec<_> = h.query_all_by(|n| n.is_focused()).map(|n| n.accesskit_node().id()).collect();
            assert_eq!(actual_focus, vec![focused], "one actual AX-focused issue stop before activation");
            key(&mut h, activate);
            assert_navigation(&h, item, page, &before, journal.len());
        }
    }

    #[test]
    fn ui_preflight_status_counts_and_no_document_remain_real() {
        let (mut app, items) = fixture();
        let ctx = egui::Context::default();
        let found = crate::preflight_worker::issues(&mut app, &ctx).unwrap();
        let errors = found.iter().filter(|i| i.severity == "error").count();
        let status = format!(
            "{}, {}",
            crate::i18n::count_label(&app.ui.language, "errors", errors),
            crate::i18n::count_label(&app.ui.language, "warnings", found.len() - errors)
        );
        assert!(errors >= 2 && found.len() - errors >= 1);
        let warning = issue(&mut app, &ctx, items[2], "emptyText");
        let label = name(&app, &warning);
        let mut h = harness(app);
        assert!(h.query_by_label(&status).is_some());
        let before = quiet(h.state());
        let journal = h.state().session.journal.len();
        click(&mut h, &label);
        assert_navigation(&h, items[2], 2, &before, journal);
        h.state_mut().run("file.new", json!({"title": "Clean Preflight"})).unwrap();
        idle(&mut h, 3);
        assert!(h.query_by_label("No errors").is_some());
        assert_eq!(issue_rows(&h), 0);
        while !h.state().session.documents().is_empty() {
            h.state_mut().session.execute("file.close", &json!({"force": true})).unwrap();
        }
        let journal = h.state().session.journal.clone();
        idle(&mut h, 3);
        assert!(h.query_by_label("No errors").is_some());
        assert_eq!(issue_rows(&h), 0);
        assert_eq!(h.state().session.journal, journal);
    }

    #[test]
    fn ui_preflight_held_pointer_cannot_follow_switched_replaced_or_closed_document_and_recovers() {
        for change in ["switch", "replace", "close"] {
            let (mut app, items) = fixture();
            let ctx = egui::Context::default();
            let target = issue(&mut app, &ctx, items[1], "overset");
            let label = name(&app, &target);
            let mut h = harness(app);
            let pos = h.get_by_role_and_label(egui::accesskit::Role::Button, &label).rect().center();
            frame(&mut h, Some(Event::PointerMoved(pos)));
            pointer(&mut h, pos, true);
            let old_uid = h.state().session.active().unwrap().uid;
            let old_epoch = h.state().session.active().unwrap().identity_epoch;
            if change == "switch" {
                // The new document repeats the REAL item IDs/message/page: uid, not a row index,
                // distinguishes its actions from the old press.
                let doc = h.state().session.active().unwrap().doc.as_ref().clone();
                h.state_mut().run("file.new", json!({})).unwrap();
                let current = h.state_mut().session.active_mut().unwrap();
                current.doc = Arc::new(doc);
                current.bump_revision();
            } else if change == "replace" {
                let doc = h.state().session.active().unwrap().doc.as_ref().clone();
                let mut replacement = designcraft_engine::DocState::new(doc, None);
                replacement.uid = old_uid;
                assert_ne!(replacement.identity_epoch, old_epoch);
                *h.state_mut().session.active_mut().unwrap() = replacement;
            } else {
                h.state_mut().session.execute("file.close", &json!({"force": true})).unwrap();
            }
            frame(&mut h, None);
            let before = quiet(h.state());
            let journal = h.state().session.journal.clone();
            pointer(&mut h, pos, false);
            idle(&mut h, 3);
            assert_eq!(h.state().session.journal, journal, "old release cannot navigate a new incarnation or absent document: {change}");
            assert_quiet(h.state(), &before, None);
            if change == "close" {
                continue;
            }
            let current = issue(h.state_mut(), &ctx, items[1], "overset");
            let fresh = name(h.state(), &current);
            let journal = h.state().session.journal.len();
            click(&mut h, &fresh);
            assert_navigation(&h, items[1], 1, &before, journal);
        }
    }

    #[test]
    fn ui_preflight_held_enter_cannot_follow_document_switch_and_fresh_keyboard_recovers() {
        let (mut app, items) = fixture();
        let ctx = egui::Context::default();
        let target = issue(&mut app, &ctx, items[0], "overset");
        let label = name(&app, &target);
        let mut h = harness(app);
        tab_to(&mut h, &label);
        key_event(&mut h, Key::Enter, true);
        let doc = h.state().session.active().unwrap().doc.as_ref().clone();
        h.state_mut().run("file.new", json!({})).unwrap();
        let current = h.state_mut().session.active_mut().unwrap();
        current.doc = Arc::new(doc);
        current.bump_revision();
        frame(&mut h, None);
        let before = quiet(h.state());
        let journal = h.state().session.journal.clone();
        key_event(&mut h, Key::Enter, false);
        idle(&mut h, 3);
        assert_eq!(h.state().session.journal, journal, "held Enter cannot retarget the new document");
        assert_quiet(h.state(), &before, None);
        tab_to(&mut h, &label);
        let journal = h.state().session.journal.len();
        key(&mut h, Key::Enter);
        assert_navigation(&h, items[0], 0, &before, journal);
    }

    #[test]
    fn ui_preflight_held_pointer_drops_removed_issue_then_fresh_target_recovers() {
        let (mut app, items) = fixture();
        let ctx = egui::Context::default();
        let old = issue(&mut app, &ctx, items[1], "overset");
        let old_label = name(&app, &old);
        let mut h = harness(app);
        let pos = h.get_by_role_and_label(egui::accesskit::Role::Button, &old_label).rect().center();
        frame(&mut h, Some(Event::PointerMoved(pos)));
        pointer(&mut h, pos, true);
        h.state_mut().run("selection.set", json!({"ids": [items[1]]})).unwrap();
        h.state_mut().run("edit.clear", json!({})).unwrap();
        frame(&mut h, None);
        assert!(h.query_by_role_and_label(egui::accesskit::Role::Button, &old_label).is_none());
        let before = quiet(h.state());
        let journal = h.state().session.journal.clone();
        pointer(&mut h, pos, false);
        idle(&mut h, 3);
        assert_eq!(h.state().session.journal, journal, "the old press cannot follow the row now occupying that position");
        assert_quiet(h.state(), &before, None);
        let fresh = issue(h.state_mut(), &ctx, items[0], "overset");
        let fresh_label = name(h.state(), &fresh);
        let journal = h.state().session.journal.len();
        click(&mut h, &fresh_label);
        assert_navigation(&h, items[0], 0, &before, journal);
    }

    #[test]
    fn ui_preflight_whole_app_parent_opens_real_panel_and_navigates_exact_issue() {
        let (mut app, items) = fixture();
        let ctx = egui::Context::default();
        let target = issue(&mut app, &ctx, items[1], "overset");
        let label = name(&app, &target);
        let mut h = crate::test_window::open(app, vec2(1300.0, 850.0));
        let ctx = h.ctx.clone();
        h.state_mut().app.install_framework(&ctx);
        h.state_mut().app.run("window.panel", json!({"panel": "preflight"})).unwrap();
        fn step(h: &mut Harness<'_, crate::test_window::Window>, event: Option<Event>) {
            let mut raw = std::mem::take(h.input_mut());
            if let Some(event) = event {
                raw.events.push(event);
            }
            let ctx = h.ctx.clone();
            h.state_mut().app.raw_input_hook(&ctx, &mut raw);
            *h.input_mut() = raw;
            h.step();
        }
        for _ in 0..3 {
            step(&mut h, None);
        }
        assert_eq!(h.get_all_by_role_and_label(egui::accesskit::Role::Button, &label).count(), 1);
        let before = quiet(&h.state().app);
        let journal = h.state().app.session.journal.len();
        let pos = h.get_by_role_and_label(egui::accesskit::Role::Button, &label).rect().center();
        step(&mut h, Some(Event::PointerMoved(pos)));
        for pressed in [true, false] {
            step(&mut h, Some(Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE }));
        }
        for _ in 0..3 {
            step(&mut h, None);
        }
        let app = &h.state().app;
        assert_eq!(app.session.active().unwrap().selection.items, vec![ItemId(items[1])]);
        assert_eq!(crate::canvas::current_page(app), Some(1));
        assert_eq!(app.session.journal.len(), journal + 1);
        assert_eq!(app.session.journal.last(), Some(&("selection.set".to_owned(), json!({"ids": [items[1]]}))));
        assert_quiet(app, &before, Some(app.session.active().unwrap().uid));
        let journal = app.session.journal.clone();
        for _ in 0..3 {
            step(&mut h, None);
        }
        assert_eq!(h.state().app.session.journal, journal);
    }
}
