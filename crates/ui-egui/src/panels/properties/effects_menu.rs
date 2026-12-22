//! The Effects panel's commands on its selected levels: Clear Effects, Clear All Transparency, Copy and Paste Effects,
//! Copy and Move Effects To another level, and Show Options. The panel's menu, a level row's context menu and Object ›
//! Effects show them, and they are the keyboard way to every drop of a dragged fx badge (`effects_drag`).

use craft_ui_widgets::menu::PanelRow;
use designcraft_color::BlendMode;
use designcraft_doc::{Item, ItemId, Level};
use egui::Ui;
use serde_json::{Value, json};

use crate::DesignApp;
use crate::effects_dialog::{PAGES, applied_pages, level_label, levels_info, targets};

pub(crate) const SHOW_OPTIONS: &str = "effects.showOptions";
pub(crate) const CLEAR: &str = "effects.clearEffects";
pub(crate) const CLEAR_ALL: &str = "effects.clearAll";
pub(crate) const COPY: &str = "effects.copyEffects";
pub(crate) const PASTE: &str = "effects.pasteEffects";
pub(crate) const TRANSFER: &str = "effects.transferTo";
const DIALOG: &str = "effects.dialog";
const GLOBAL_LIGHT: &str = "effects.globalLight";

/// The commands of the panel's menu and their labels on the framework's board; the menu's own titles are in its states.
const COMMANDS: [(&str, &str); 8] = [
    (SHOW_OPTIONS, "Show Options"),
    (DIALOG, "Effects…"),
    (CLEAR, "Clear Effects"),
    (CLEAR_ALL, "Clear All Transparency"),
    (COPY, "Copy Effects"),
    (PASTE, "Paste Effects"),
    (TRANSFER, "Copy Effects To"),
    (GLOBAL_LIGHT, "Global Light…"),
];

/// The level Copy Effects took. Paste Effects copies the effects it has then.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct EffectsClip {
    /// The document, by its `identity_epoch`: ids name other objects in another one.
    doc: u64,
    item: ItemId,
    level: Level,
}

/// `s` in the interface language.
fn tr(app: &DesignApp, s: &str) -> String {
    crate::i18n::tr(&app.ui.language, s).to_owned()
}

/// The name of `level` as the panel shows it; `group` when the first selected object is a group.
pub(crate) fn level_name(app: &DesignApp, level: Level, group: bool) -> String {
    tr(app, level_label(level, group))
}

/// Whether `it` has effects turned on at `level`: whether the level's row shows the fx badge for it.
pub(crate) fn has_effects(it: &Item, level: Level) -> bool {
    it.transparency(level).is_some_and(|t| !applied_pages(&t.effects).is_empty())
}

/// What the panel's commands and drags act on.
#[derive(Clone, Debug)]
pub(crate) struct Scene {
    /// The document, by its `identity_epoch`.
    pub(crate) doc: u64,
    pub(crate) targets: Vec<ItemId>,
    /// The first selected object: the one effects are copied and moved from.
    pub(crate) source: ItemId,
    pub(crate) group: bool,
    /// The levels every selected object has: the panel's rows, in their order.
    pub(crate) available: Vec<Level>,
    /// The current level.
    pub(crate) level: Level,
    /// The selected levels, the current one among them.
    pub(crate) levels: Vec<Level>,
    /// The levels on which the source has effects.
    pub(crate) applied: Vec<Level>,
    /// The levels on which some selected object has effects: the rows with a badge.
    pub(crate) worn: Vec<Level>,
    /// The effects of the source's current level, as the pages of the Effects dialog.
    pages: Vec<&'static str>,
    /// Whether Clear All Transparency has anything to clear.
    transparent: bool,
    /// Whether some selected object can be edited (not all are locked).
    pub(crate) editable: bool,
}

impl Scene {
    pub(crate) fn of(app: &DesignApp) -> Option<Scene> {
        let st = app.session.active()?;
        let content = st.selection.content;
        let targets = targets(app);
        let items: Vec<&Item> = targets.iter().filter_map(|id| st.doc.item(*id)).collect();
        let first = *items.first()?;
        let shared = |level: &Level| items.iter().all(|it| it.levels_available(content).contains(level));
        let available: Vec<Level> = first.levels_available(content).iter().copied().filter(shared).collect();
        let level = if available.contains(&app.ui.effects_level) { app.ui.effects_level } else { *available.first()? };
        // Levels picked for other objects don't count.
        let picked = if app.ui.effects_levels_over == targets { app.ui.effects_levels.as_slice() } else { &[] };
        let mut levels: Vec<Level> = available.iter().copied().filter(|l| picked.contains(l)).collect();
        if !levels.contains(&level) {
            levels = vec![level];
        }
        // A Direct-Selected graphic has only its Graphic level here; Clear All then leaves its frame alone.
        let cleared = if available == [Level::Graphic] { available.clone() } else { Level::ALL.to_vec() };
        let shows = |it: &Item, l: Level| {
            it.transparency(l).is_some_and(|t| t.opacity < 1.0 || t.blend != BlendMode::Normal || !applied_pages(&t.effects).is_empty())
        };
        Some(Scene {
            doc: st.identity_epoch,
            source: first.id,
            group: first.is_group(),
            level,
            levels,
            applied: available.iter().copied().filter(|l| has_effects(first, *l)).collect(),
            worn: available.iter().copied().filter(|l| items.iter().any(|it| has_effects(it, *l))).collect(),
            pages: first.transparency(level).map(|t| applied_pages(&t.effects)).unwrap_or_default(),
            transparent: items.iter().any(|it| cleared.iter().any(|l| shows(it, *l))),
            editable: crate::menus::enabled(app, "object.clearEffects"),
            available,
            targets,
        })
    }

    fn clears(&self) -> bool {
        self.editable && self.levels.iter().any(|l| self.worn.contains(l))
    }

    fn clears_all(&self) -> bool {
        self.editable && self.transparent
    }

    /// Whether the current level has effects to copy. Copying a level without any would empty the destination.
    fn copies(&self) -> bool {
        self.applied.contains(&self.level)
    }

    /// The levels the current one's effects can go to.
    fn others(&self) -> impl Iterator<Item = Level> + '_ {
        self.available.iter().copied().filter(|l| *l != self.level)
    }
}

/// Brings the panel's current and selected levels in line with the selection, whose levels are `available`: with other
/// objects selected than the levels were picked for, only the current level stays selected. Whether the selection changed
/// the current level.
pub(super) fn follow(app: &mut DesignApp, available: &[Level]) -> bool {
    let (doc, text, content) = app
        .session
        .active()
        .map(|st| (Some(st.identity_epoch), st.selection.items.is_empty() && st.selection.text.is_some(), st.selection.content))
        .unwrap_or_default();
    let changed = app.ui.follow_effects_level(doc, text, content, available);
    let over = targets(app);
    if app.ui.effects_levels_over != over {
        app.ui.select_effects_level(app.ui.effects_level);
        app.ui.effects_levels_over = over;
    }
    changed
}

/// Refuses with `why`, on the status line and aloud.
fn refuse(app: &mut DesignApp, why: String) -> Result<Value, String> {
    app.status_announced(why.clone());
    Err(why)
}

/// Says `text` on the status line and aloud when the command that gave `result` changed something.
fn say_changed(app: &mut DesignApp, result: &Value, text: String) {
    if result["changed"].as_u64().is_some_and(|n| n > 0) {
        app.status_announced(text);
    }
}

/// Clears the effects of `levels` on the selected objects; each level keeps its opacity and blend mode.
pub(super) fn clear(app: &mut DesignApp, group: bool, levels: &[Level]) -> Result<Value, String> {
    let result = app.run("object.clearEffects", json!({"levels": levels.iter().map(|l| l.id()).collect::<Vec<_>>()}))?;
    let names = levels.iter().map(|l| level_name(app, *l, group)).collect::<Vec<_>>().join(", ");
    let text = tr(app, "Effects removed from {levels}").replace("{levels}", &names);
    say_changed(app, &result, text);
    Ok(result)
}

/// Clear All: every level loses its effects and becomes Normal 100 %; of a Direct-Selected graphic, its Graphic level.
pub(super) fn clear_all(app: &mut DesignApp, available: &[Level]) -> Result<Value, String> {
    let p = if available == [Level::Graphic] { json!({"level": "graphic", "opaque": true}) } else { json!({"opaque": true}) };
    let result = app.run("object.clearEffects", p)?;
    let text = tr(app, "Transparency cleared");
    say_changed(app, &result, text);
    Ok(result)
}

/// Copies the effects of `source`'s level `from` to its level `to`, or moves them there.
pub(super) fn transfer(app: &mut DesignApp, scene: &Scene, from: Level, to: Level, moves: bool) -> Result<Value, String> {
    let p = json!({"from": scene.source.0, "level": from.id(), "toLevel": to.id(), "move": moves});
    let result = app.run("object.transferEffects", p)?;
    let text = tr(app, if moves { "Effects moved to {target}" } else { "Effects copied to {target}" });
    let text = text.replace("{target}", &level_name(app, to, scene.group));
    say_changed(app, &result, text);
    Ok(result)
}

/// Copies the effects of `from`'s `level` to the same level of the objects `to`, saying they went to `target`.
pub(crate) fn copy_to_objects(app: &mut DesignApp, from: ItemId, level: Level, to: &[ItemId], target: &str) -> Result<Value, String> {
    let to: Vec<u64> = to.iter().map(|id| id.0).collect();
    let result = app.run("object.transferEffects", json!({"from": from.0, "level": level.id(), "to": to}))?;
    let text = tr(app, "Effects copied to {target}").replace("{target}", target);
    say_changed(app, &result, text);
    Ok(result)
}

/// Why Paste Effects can't run.
struct NoPaste {
    why: String,
    /// The object copied from was deleted. The row stays enabled then: choosing it says so.
    gone: bool,
}

/// What Paste Effects would paste onto `scene`'s objects.
fn pasted(app: &DesignApp, scene: &Scene) -> Result<EffectsClip, NoPaste> {
    let no = |why: &str, gone: bool| NoPaste { why: tr(app, why), gone };
    let first = || no("Copy effects from a level first.", false);
    let clip = app.ui.effects_clip.filter(|clip| clip.doc == scene.doc).ok_or_else(first)?;
    let doc = &app.session.active().ok_or_else(first)?.doc;
    let from = doc.item(clip.item).ok_or_else(|| no("The object the effects were copied from is gone.", true))?;
    if !has_effects(from, clip.level) {
        return Err(first());
    }
    if !scene.targets.iter().filter_map(|id| doc.item(*id)).any(|it| it.transparency(clip.level).is_some()) {
        let why = tr(app, "The selection has no {level} level.").replace("{level}", &level_name(app, clip.level, scene.group));
        return Err(NoPaste { why, gone: false });
    }
    Ok(clip)
}

/// Whether the command `id` can run now; `None` for one that isn't the panel's.
pub(crate) fn available(app: &DesignApp, id: &str) -> Option<bool> {
    let can = |test: fn(&Scene) -> bool| Scene::of(app).is_some_and(|scene| test(&scene));
    Some(match id {
        SHOW_OPTIONS => true,
        CLEAR => can(Scene::clears),
        CLEAR_ALL => can(Scene::clears_all),
        COPY => can(Scene::copies),
        PASTE => Scene::of(app).is_some_and(|scene| scene.editable && can_paste(&pasted(app, &scene))),
        TRANSFER => can(|scene| scene.editable && scene.copies() && scene.others().next().is_some()),
        _ => return None,
    })
}

fn can_paste(pasted: &Result<EffectsClip, NoPaste>) -> bool {
    pasted.as_ref().err().is_none_or(|no| no.gone)
}

/// Runs one of the panel's commands. A refusal is on the status line.
pub(crate) fn run(app: &mut DesignApp, id: &str, p: &Value) -> Result<Value, String> {
    if id == SHOW_OPTIONS {
        let on = match p.get("on") {
            None | Some(Value::Null) => !app.ui.effects_show_options,
            Some(on) => on.as_bool().ok_or("on must be true or false")?,
        };
        app.ui.effects_show_options = on;
        return Ok(json!({ "on": on }));
    }
    if let Some(info) = levels_info(app) {
        follow(app, &info.available);
    }
    let Some(scene) = Scene::of(app) else {
        let why = tr(app, "Select an object.");
        return refuse(app, why);
    };
    match id {
        CLEAR => clear(app, scene.group, &scene.levels),
        CLEAR_ALL => clear_all(app, &scene.available),
        COPY | TRANSFER if !scene.copies() => {
            let why = tr(app, "{level} has no effects to copy.").replace("{level}", &level_name(app, scene.level, scene.group));
            refuse(app, why)
        }
        COPY => {
            app.ui.effects_clip = Some(EffectsClip { doc: scene.doc, item: scene.source, level: scene.level });
            let text = tr(app, "Effects copied from {level}").replace("{level}", &level_name(app, scene.level, scene.group));
            app.status_announced(text);
            Ok(Value::Null)
        }
        PASTE => match pasted(app, &scene) {
            Ok(clip) => {
                let target = level_name(app, clip.level, scene.group);
                copy_to_objects(app, clip.item, clip.level, &scene.targets, &target)
            }
            Err(no) => refuse(app, no.why),
        },
        TRANSFER => {
            let to = p.get("level").and_then(Value::as_str).and_then(Level::parse);
            let to = to.filter(|to| scene.others().any(|l| l == *to)).ok_or("level must be another level of the first selected object")?;
            let moves = match p.get("move") {
                None | Some(Value::Null) => false,
                Some(moves) => moves.as_bool().ok_or("move must be true or false")?,
            };
            transfer(app, &scene, scene.level, to, moves)
        }
        _ => Err(format!("unknown Effects panel command {id}")),
    }
}

// ---------------------------------------------------------------------------------------------------------------------
// The menus

/// A row of the panel's menu: the command it runs, and how it shows.
#[derive(Clone, Debug, PartialEq)]
pub struct MenuRow {
    id: &'static str,
    params: Value,
    pub(crate) title: String,
    pub(crate) checked: Option<bool>,
    pub(crate) enabled: bool,
    /// Why a disabled row is disabled.
    hint: Option<String>,
}

impl MenuRow {
    fn new(id: &'static str, title: String, enabled: bool) -> MenuRow {
        MenuRow { id, params: Value::Null, title, checked: None, enabled, hint: None }
    }

    fn command(&self) -> craft_keymap::CommandRef {
        craft_keymap::CommandRef::with_params(self.id, self.params.clone())
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum MenuEntry {
    Rule,
    Row(MenuRow),
    /// A submenu, which opens when some row of it can run.
    Sub(String, Vec<MenuRow>),
}

impl MenuEntry {
    fn rows(&self) -> &[MenuRow] {
        match self {
            MenuEntry::Rule => &[],
            MenuEntry::Row(row) => std::slice::from_ref(row),
            MenuEntry::Sub(_, rows) => rows,
        }
    }
}

/// Copy and Paste Effects, and Copy and Move Effects To with the current level's other levels.
fn transfer_entries(app: &DesignApp, scene: Option<&Scene>) -> Vec<MenuEntry> {
    let copies = scene.is_some_and(Scene::copies);
    let editable = scene.is_some_and(|s| s.editable);
    let paste = scene.map(|scene| pasted(app, scene));
    let to = |title: &str, moves: bool| {
        let rows = scene.into_iter().flat_map(|scene| {
            scene.others().map(move |level| {
                let params = if moves { json!({"level": level.id(), "move": true}) } else { json!({"level": level.id()}) };
                MenuRow { params, ..MenuRow::new(TRANSFER, level_name(app, level, scene.group), copies && editable) }
            })
        });
        MenuEntry::Sub(tr(app, title), rows.collect())
    };
    vec![
        MenuEntry::Row(MenuRow::new(COPY, tr(app, "Copy Effects"), copies)),
        MenuEntry::Row(MenuRow {
            hint: paste.as_ref().and_then(|p| p.as_ref().err()).filter(|no| !no.gone).map(|no| no.why.clone()),
            ..MenuRow::new(PASTE, tr(app, "Paste Effects"), editable && paste.as_ref().is_some_and(can_paste))
        }),
        to("Copy Effects To", false),
        to("Move Effects To", true),
    ]
}

/// The panel's menu for the selection. Without one, only Show Options and Global Light… can run.
pub fn panel_menu(app: &DesignApp) -> Vec<MenuEntry> {
    let scene = Scene::of(app);
    let scene = scene.as_ref();
    let shown = app.ui.effects_show_options;
    let options = MenuRow { checked: Some(shown), ..MenuRow::new(SHOW_OPTIONS, tr(app, if shown { "Hide Options" } else { "Show Options" }), true) };
    let editable = scene.is_some_and(|s| s.editable);
    let pages = PAGES.iter().skip(1).map(|(page, label)| MenuRow {
        params: json!({ "page": page }),
        checked: Some(scene.is_some_and(|s| s.pages.contains(page))),
        ..MenuRow::new(DIALOG, format!("{}…", tr(app, label)), editable)
    });
    let mut menu = vec![
        MenuEntry::Row(options),
        MenuEntry::Sub(tr(app, "Effects"), pages.collect()),
        MenuEntry::Rule,
        MenuEntry::Row(MenuRow::new(CLEAR, tr(app, "Clear Effects"), scene.is_some_and(Scene::clears))),
        MenuEntry::Row(MenuRow::new(CLEAR_ALL, tr(app, "Clear All Transparency"), scene.is_some_and(Scene::clears_all))),
        MenuEntry::Rule,
    ];
    menu.extend(transfer_entries(app, scene));
    menu.push(MenuEntry::Rule);
    menu.push(MenuEntry::Row(MenuRow::new(GLOBAL_LIGHT, tr(app, "Global Light…"), crate::menus::enabled(app, GLOBAL_LIGHT))));
    menu
}

/// `menu` as the dock's menu shows it: a command row each.
pub fn panel_rows(menu: &[MenuEntry]) -> Vec<PanelRow> {
    menu.iter()
        .map(|entry| match entry {
            MenuEntry::Rule => PanelRow::Separator,
            MenuEntry::Row(row) => PanelRow::Command(row.command()),
            MenuEntry::Sub(title, rows) => PanelRow::SubmenuEnabled(
                title.clone().into(),
                rows.iter().any(|row| row.enabled),
                rows.iter().map(|row| PanelRow::Command(row.command())).collect(),
            ),
        })
        .collect()
}

/// Puts each row of `menu` on the board's command states: its title, check, enabled state and why it is disabled.
pub fn set_states(menu: &[MenuEntry], states: &mut craft_ui_widgets::runtime::commands::CommandStates) {
    use craft_ui_widgets::runtime::commands::CommandState;
    for row in menu.iter().flat_map(MenuEntry::rows) {
        let mut state = CommandState::new().enabled(row.enabled).title(row.title.as_str());
        if let Some(on) = row.checked {
            state = state.checked(on);
        }
        if let Some(hint) = &row.hint {
            state = state.hint(hint.as_str());
        }
        states.set(row.command(), state);
    }
}

/// The board's definitions of the menu's commands, labelled in `lang`; the app runs them when a row fires one.
pub fn defs(lang: &str) -> Vec<craft_keymap::CommandDef> {
    use craft_keymap::{CommandDef, CommandRef, Dispatch, Scope};
    COMMANDS
        .iter()
        .map(|(id, label)| CommandDef::new(CommandRef::new(*id), crate::i18n::tr(lang, label), Scope::app()).with_dispatch(Dispatch::App))
        .collect()
}

/// The context menu of a level row, which `opener` (the level list) opened: every outcome of a drag of its fx badge. It
/// acts on the current level, which the request made the row's own, and Clear Effects on the selected ones.
pub(super) fn context_menu(app: &mut DesignApp, ui: &mut Ui, opener: &egui::Response) {
    use craft_ui_widgets::contract::ShowContainer as _;
    let scene = Scene::of(app);
    let mut entries = transfer_entries(app, scene.as_ref());
    entries.push(MenuEntry::Rule);
    entries.push(MenuEntry::Row(MenuRow::new(CLEAR, tr(app, "Clear Effects"), scene.as_ref().is_some_and(Scene::clears))));
    let mut picked = None;
    let _ = craft_ui_widgets::menu::Menu::context(tr(app, "Effects"), opener).show(ui, |ui, _| {
        for (at, entry) in entries.iter().enumerate() {
            show_entry(ui, at, entry, &mut picked);
        }
    });
    if let Some((id, params)) = picked {
        // A refusal is on the status line.
        let _ = app.run(id, params);
    }
}

/// Shows `entry`, the menu's `at`th; the row run is put in `picked`.
fn show_entry(ui: &mut Ui, at: usize, entry: &MenuEntry, picked: &mut Option<(&'static str, Value)>) {
    use craft_ui_widgets::contract::Show as _;
    match entry {
        MenuEntry::Rule => {
            craft_ui_widgets::display::Divider::horizontal().show(ui);
        }
        MenuEntry::Row(row) => show_row(ui, at, row, picked),
        MenuEntry::Sub(title, rows) => {
            let enabled = rows.iter().any(|row| row.enabled);
            craft_ui_widgets::menu::Menu::submenu_row_enabled(ui, title.clone(), enabled, |ui, _| {
                for (at, row) in rows.iter().enumerate() {
                    show_row(ui, at, row, picked);
                }
            });
        }
    }
}

fn show_row(ui: &mut Ui, at: usize, row: &MenuRow, picked: &mut Option<(&'static str, Value)>) {
    use craft_ui_widgets::contract::{Props as _, Show as _};
    let mut item = craft_ui_widgets::menu::MenuItem::new(row.title.clone()).id_salt(at).enabled(row.enabled);
    if let Some(hint) = row.hint.as_ref().filter(|_| !row.enabled) {
        item = item.disabled_reason(hint.clone());
    }
    if item.show(ui).ran {
        *picked = Some((row.id, row.params.clone()));
    }
}
