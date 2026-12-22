//! The Swatches panel: the swatch list with its row menus, the header, the footer and the panel menu.

use craft_behavior::{DisplayOrder, EditEvent, ItemSource};
use craft_ui_widgets::buttons::{IconButton, ToggleButton};
use craft_ui_widgets::contract::{
    ActivateOn, Bind, CollectionEvent, DropKind, DropPlace, ListDrag, PopupKind, Props as _, Show as _, ShowCollection as _, ShowContainer as _,
    Sizing, TooltipSpec, Trigger,
};
use craft_ui_widgets::display::{Divider, Text};
use craft_ui_widgets::layout_components::Row;
use craft_ui_widgets::list::{List, ListRow};
use craft_ui_widgets::menu::{Menu, MenuItem};
use craft_ui_widgets::primitives::{ContentPainterCx, IconSpec};
use craft_ui_widgets::runtime::env::UnitKind;
use craft_ui_widgets::text::NumberField;
use designcraft_color::SwatchValue;
use egui::{Color32, Rect, Ui, Vec2};
use serde_json::{Value, json};
use std::borrow::Cow;

use super::marks::{FOLDER, FooterAction, RowMarks, row_marks, with_marks};
use super::proxy::{Proxy, ProxyButton};
use super::shared::{GradientDrag, SwatchDrag};
use crate::DesignApp;
use crate::i18n::tr;
use crate::list_select::{ListSelection, NameSelect, SELECT_BY_NAME, applies, multi};

/// A row of the swatch list: a swatch (top level, or in the colour group `group`) or a colour group's folder.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum RowKey {
    Swatch { group: Option<String>, name: String },
    Group(String),
}

impl RowKey {
    pub fn swatch(&self) -> Option<&str> {
        match self {
            RowKey::Swatch { name, .. } => Some(name),
            RowKey::Group(_) => None,
        }
    }

    /// The row's depth in the tree: a colour group's swatches stand under its folder.
    fn depth(&self) -> usize {
        match self {
            RowKey::Swatch { group: Some(_), .. } => 1,
            RowKey::Swatch { group: None, .. } | RowKey::Group(_) => 0,
        }
    }
}

/// The swatches the list has selected in the active document, in pick order.
#[cfg(test)]
pub(super) fn selected_swatches(app: &DesignApp) -> Vec<String> {
    let doc = app.session.active().map(|st| (st.uid, st.identity_epoch));
    app.ui.lists.swatches.keys_of(doc).iter().filter_map(RowKey::swatch).map(str::to_owned).collect()
}

/// The swatch picked last in the active document.
#[cfg(test)]
pub(super) fn picked_swatch(app: &DesignApp) -> Option<String> {
    selected_swatches(app).pop()
}

/// The Tint field: `percent` of the colour in front of the proxy, for the text, the selected cells
/// (their fill or the chosen edges) or each selected object, which keep their own swatches.
pub(super) fn set_tint(app: &mut DesignApp, percent: f64) -> Result<serde_json::Value, String> {
    let v = percent.clamp(0.0, 100.0) / 100.0;
    let stroke = app.ui.stroke_front;
    if crate::panels::colors_affect_cells(app) {
        let p = if stroke { json!({"stroke": {"tint": v, "edges": crate::panels::chosen_cell_stroke_edges(app)?}}) } else { json!({ "tint": v }) };
        app.run("table.setCell", p)
    } else if crate::panels::colors_affect_text(app) {
        app.run("type.char", json!({"attrs": {if stroke { "strokeTint" } else { "fillTint" }: v}}))
    } else {
        app.run(if stroke { "object.stroke" } else { "object.fill" }, json!({"tint": v}))
    }
}

/// What a row shows.
enum RowKind {
    Swatch { chip: (Option<Color32>, Option<(Color32, Color32)>), marks: RowMarks, note: String },
    Group { open: bool },
}

struct RowData {
    key: RowKey,
    kind: RowKind,
}

/// The rows in display order: the swatches outside colour groups, then each group and, while it is open, its
/// swatches.
struct Rows(Vec<RowData>);

impl DisplayOrder<RowKey> for Rows {
    fn len(&self) -> usize {
        self.0.len()
    }

    fn key(&self, at: usize) -> RowKey {
        self.0[at].key.clone()
    }

    fn index_of(&self, key: &RowKey) -> Option<usize> {
        self.0.iter().position(|row| row.key == *key)
    }

    fn depth(&self, at: usize) -> usize {
        self.0.get(at).map_or(0, |row| row.key.depth())
    }

    fn has_children(&self, at: usize) -> bool {
        self.0.get(at).is_some_and(|row| matches!(row.kind, RowKind::Group { .. }))
    }

    fn open(&self, at: usize) -> bool {
        self.0.get(at).is_some_and(|row| matches!(row.kind, RowKind::Group { open: true }))
    }

    fn text(&self, at: usize) -> Option<Cow<'_, str>> {
        self.0.get(at).map(|row| match &row.key {
            RowKey::Swatch { name, .. } => Cow::Borrowed(name.as_str()),
            RowKey::Group(name) => Cow::Borrowed(name.as_str()),
        })
    }
}

impl ItemSource<RowKey> for Rows {}

impl Rows {
    /// The first row of the swatch `name`.
    fn of_swatch(&self, name: &str) -> Option<RowKey> {
        self.0.iter().find(|row| row.key.swatch() == Some(name)).map(|row| row.key.clone())
    }
}

/// The temp-data key of a colour group's open state; the native list keeps the same.
fn open_id(group: &str) -> egui::Id {
    egui::Id::unique(("color_group_open", group))
}

fn rows(ui: &Ui, lang: &str, doc: &designcraft_doc::Document) -> Rows {
    let grouped: std::collections::HashSet<&str> = doc.color_groups.iter().flat_map(|g| g.swatches.iter().map(String::as_str)).collect();
    let mut by_name: std::collections::HashMap<&str, &designcraft_color::swatch::Swatch> = std::collections::HashMap::new();
    for w in &doc.swatches {
        by_name.entry(w.name.as_str()).or_insert(w);
    }
    let swatch = |sw: &designcraft_color::swatch::Swatch, group: Option<&str>| {
        let note = match &sw.value {
            SwatchValue::Gradient { .. } => tr(lang, "Gradient").to_owned(),
            SwatchValue::Tint { tint, .. } => format!("{:.0}%", tint * 100.0),
            _ => String::new(),
        };
        RowData {
            key: RowKey::Swatch { group: group.map(str::to_owned), name: sw.name.clone() },
            kind: RowKind::Swatch { chip: crate::widgets::swatch_colors(doc, &sw.name, 1.0), marks: row_marks(sw), note },
        }
    };
    let mut out: Vec<RowData> = doc.swatches.iter().filter(|w| !w.hidden && !grouped.contains(w.name.as_str())).map(|sw| swatch(sw, None)).collect();
    for g in &doc.color_groups {
        let open = ui.data(|d| d.get_temp::<bool>(open_id(&g.name))).unwrap_or(true);
        out.push(RowData { key: RowKey::Group(g.name.clone()), kind: RowKind::Group { open } });
        if open {
            out.extend(g.swatches.iter().filter_map(|n| by_name.get(n.as_str()).copied()).map(|sw| swatch(sw, Some(&g.name))));
        }
    }
    Rows(out)
}

/// What a row's menu or the panel menu asks for, run after the menus are shown.
enum Action {
    Run(&'static str, Value),
    ApplyStroke(String),
    ColorTheme,
    /// Select by Name: the list arms itself before the actions run.
    SelectByName,
}

fn run_actions(app: &mut DesignApp, actions: Vec<Action>) {
    for action in actions {
        match action {
            Action::Run(id, params) => {
                let _ = app.run(id, params);
            }
            Action::ApplyStroke(name) => {
                let _ = crate::panels::apply_swatch(app, true, &name, None);
            }
            Action::ColorTheme => crate::menus::activate(app, "swatch.addColorTheme", &Value::Null),
            Action::SelectByName => {}
        }
    }
}

/// Whether the row `key` still stands in `doc`'s list: a swatch at the top level or in its colour group, or a colour
/// group's folder. A folded group's swatches still stand in it.
fn listed(doc: &designcraft_doc::Document, key: &RowKey) -> bool {
    match key {
        RowKey::Group(group) => doc.color_groups.iter().any(|g| g.name == *group),
        RowKey::Swatch { group: Some(group), name } => {
            doc.swatch(name).is_some() && doc.color_groups.iter().any(|g| g.name == *group && g.swatches.contains(name))
        }
        RowKey::Swatch { group: None, name } => {
            doc.swatch(name).is_some_and(|w| !w.hidden) && !doc.color_groups.iter().any(|g| g.swatches.contains(name))
        }
    }
}

/// The swatch names of `keys`, each once, in their order; group rows are left out.
fn swatch_names<'k>(keys: impl IntoIterator<Item = &'k RowKey>) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    for name in keys.into_iter().filter_map(RowKey::swatch) {
        if !names.iter().any(|n| n == name) {
            names.push(name.to_owned());
        }
    }
    names
}

/// The label of a delete of `count` swatches: "Delete Swatch" for one, "Delete {n} Swatches" for several.
fn delete_label(lang: &str, count: usize) -> String {
    if count > 1 { tr(lang, "Delete {n} Swatches").replace("{n}", &count.to_string()) } else { tr(lang, "Delete Swatch").to_owned() }
}

/// Why Delete Swatch refuses the selection `keys`: it holds both swatch rows and colour group rows.
fn mixed(lang: &str, keys: &[RowKey]) -> Option<String> {
    let groups = keys.iter().any(|k| matches!(k, RowKey::Group(_)));
    let swatches = keys.iter().any(|k| matches!(k, RowKey::Swatch { .. }));
    (groups && swatches).then(|| tr(lang, "Select swatches or color groups, not both").to_owned())
}

/// Why `names` can't be deleted: one of them is a special swatch.
fn undeletable(lang: &str, doc: &designcraft_doc::Document, names: &[String]) -> Option<String> {
    names.iter().any(|n| doc.swatch(n).is_some_and(|w| w.locked)).then(|| tr(lang, "Special swatches can't be deleted").to_owned())
}

/// The Swatches panel: the proxy, Formatting Affects and Tint row, the swatch list and the footer.
pub fn show(app: &mut DesignApp, ui: &mut Ui) {
    let Some(st) = app.session.active() else { return };
    let doc = st.doc.clone();
    let identity = (st.uid, st.identity_epoch);
    let lang = app.ui.language.clone();
    let target = crate::panels::color_target_or_defaults(app);
    header(app, ui, &doc, target.as_ref());
    let fill_cur = target.map(|(fill, _, stroke, _)| if app.ui.stroke_front { stroke } else { fill });
    let rows = rows(ui, &lang, &doc);
    let renamable = |key: &RowKey| key.swatch().and_then(|name| doc.swatch(name)).is_some_and(|sw| !sw.locked);
    let list_id = ui.scope_id().with(("swatches-list", identity));
    let mut names = NameSelect::load(ui.ctx(), list_id, &lang);
    // The list's area in the last pass: an Alt+Cmd press there arms select-by-name before the list sees it.
    let area_id = list_id.with("area");
    let area = ui.data(|d| d.get_temp::<Rect>(area_id)).unwrap_or(Rect::NOTHING);
    let held = names.before(ui, area, list_id);
    let before = app.ui.lists.swatches.of(identity).bound().clone();
    let picked_any = !before.items.is_empty();
    let mut out = multi(List::<RowKey>::new(tr(&lang, "Swatches").to_owned()).id(list_id), &names)
        .activate(ActivateOn::Click)
        .tree(true)
        .natural_height(true)
        .sizing(Sizing::FillWidth)
        .rename(true)
        // With nothing picked the row in front shows as current only: its first click applies it, and a slow click on
        // a swatch the user has picked renames it.
        .slow_click_rename(picked_any)
        .can_rename(renamable)
        .current(fill_cur.as_deref().and_then(|name| rows.of_swatch(name)))
        .drag_payload(|drag: &ListDrag<RowKey>| drag.grabbed.swatch().map(|name| SwatchDrag(name.to_owned())))
        .takes_drop(DropKind::new::<GradientDrag>(DropPlace::Onto, |_, _| true))
        .takes_drop(DropKind::new::<GradientDrag>(DropPlace::Between, |_, _| true))
        .selection(Bind::bound(app.ui.lists.swatches.of(identity).bound()))
        .show_items(ui, &rows, &mut |_, icx| {
            let Some(data) = rows.0.get(icx.at) else { return ListRow::spacer() };
            let name = match &data.key {
                RowKey::Swatch { name, .. } | RowKey::Group(name) => name.clone(),
            };
            let row = ListRow::new(name).depth(data.key.depth()).state(icx.row.clone());
            match &data.kind {
                RowKind::Swatch { chip: (color, gradient), marks, note } => {
                    let (color, gradient) = (*color, *gradient);
                    let row = row.lead_painter(move |cx: &ContentPainterCx<'_>, slot: Rect| {
                        let well = Rect::from_center_size(slot.center(), Vec2::splat(slot.width().min(slot.height())));
                        crate::widgets::paint_chip(&cx.painter, well, color, gradient);
                    });
                    let row = if note.is_empty() { row } else { row.trailing(note.clone()) };
                    with_marks(row, &lang, *marks)
                }
                RowKind::Group { open } => row.group(*open).icon(IconSpec::glyph(&FOLDER)),
            }
        });
    ui.data_mut(|d| d.insert_temp(area_id, out.response.rect));
    {
        let picked = app.ui.lists.swatches.of(identity);
        names.after(ui, held, before, picked.bound(), &mut out.events);
        picked.settle(|key| listed(&doc, key));
    }
    // Shift and Cmd clicks only select; a plain click or Enter applies.
    let applying = applies(ui.ctx());
    let several = app.ui.lists.swatches.of(identity).len() > 1;
    let menu_id = list_id.with("row-menu");
    let mut actions = Vec::new();
    // The renames the pass committed.
    let mut renames = Vec::new();
    for event in &out.events {
        match event {
            // Shift and Cmd clicks, single or double, only select.
            CollectionEvent::Activate(RowKey::Group(name)) if applying => {
                // A double click's first click folded the group: it stays as it was.
                if out.activation_clicks >= 2 {
                    actions.push(Action::Run("app.colorGroupOptionsDialog", json!({"name": name})));
                } else {
                    let open = ui.data(|d| d.get_temp::<bool>(open_id(name))).unwrap_or(true);
                    ui.data_mut(|d| d.insert_temp(open_id(name), !open));
                }
            }
            CollectionEvent::Activate(RowKey::Swatch { name, .. }) if applying => {
                if out.activation_clicks >= 2 {
                    // Double-click: Swatch Options (the first click has applied the swatch).
                    actions.push(Action::Run("app.swatchOptionsDialog", json!({"name": name})));
                } else if out.activation_clicks == 0 && several {
                    // Enter with several rows selected: which one to apply is unclear.
                    app.status(crate::list_select::select_one_to_apply(ui.ctx(), &lang));
                } else {
                    let stroke = app.ui.stroke_front;
                    let _ = crate::panels::apply_swatch(app, stroke, name, None);
                }
            }
            CollectionEvent::Open(change) => {
                let groups: Vec<&str> = if change.all { doc.color_groups.iter().map(|g| g.name.as_str()).collect() } else { Vec::new() };
                if let RowKey::Group(name) = &change.key {
                    ui.data_mut(|d| d.insert_temp(open_id(name), change.open));
                }
                for name in groups {
                    ui.data_mut(|d| d.insert_temp(open_id(name), change.open));
                }
            }
            CollectionEvent::Rename(EditEvent::Commit { after, .. }) => renames.push(after),
            CollectionEvent::ContextMenu(request) => {
                let key = request.key.clone();
                ui.data_mut(|d| d.insert_temp(menu_id, key));
            }
            CollectionEvent::Dropped { payload, .. } => {
                // An unnamed gradient becomes "New Gradient Swatch"; one that is a swatch already stays one.
                if let Some(g) = payload.get::<GradientDrag>()
                    && doc.swatch(&g.0).is_some_and(|w| w.hidden)
                {
                    actions.push(Action::Run("swatch.new", json!({"swatch": g.0})));
                }
            }
            _ => {}
        }
    }
    // A commit waits for the pointer to be up: the click that ended the name field may also fold the folder the swatch
    // stands in, and a swatch no longer shown is not renamed. A field retired by the panel being disabled or measured, or
    // by its swatch going, hidden or locked, never commits.
    let pending_id = list_id.with("pending-rename");
    for after in renames {
        let Some(name) = after.key.swatch() else { continue };
        if ui.is_enabled() && !ui.is_sizing_pass() && doc.swatch(name).is_some_and(|sw| !sw.locked && !sw.hidden) {
            ui.data_mut(|d| d.insert_temp(pending_id, (after.key.clone(), after.name.clone())));
        }
    }
    if let Some((key, to)) = ui.data(|d| d.get_temp::<(RowKey, String)>(pending_id)) {
        if ui.input(|i| i.pointer.any_down()) {
            ui.ctx().request_repaint();
        } else {
            ui.data_mut(|d| d.remove::<(RowKey, String)>(pending_id));
            let shown = match &key {
                RowKey::Swatch { group: Some(group), .. } => ui.data(|d| d.get_temp::<bool>(open_id(group))).unwrap_or(true),
                _ => true,
            };
            if shown && ui.is_enabled() && key.swatch().is_some_and(|name| doc.swatch(name).is_some_and(|sw| !sw.locked && !sw.hidden)) {
                rename(app, identity, &key, &to);
            }
        }
    }
    // A row's menu, or the menu of the list's empty part (Select by Name only).
    let key = ui.data(|d| d.get_temp::<RowKey>(menu_id));
    let picked = &app.ui.lists.swatches;
    let shown = Menu::context(tr(&lang, "Swatches").to_owned(), &out.response).id(menu_id.with("menu")).show(ui, |ui, _| {
        let mut chosen = key.as_ref().and_then(|key| row_menu(ui, &lang, &doc, picked, key));
        if key.is_some() {
            Divider::horizontal().show(ui);
        }
        if MenuItem::new(tr(&lang, SELECT_BY_NAME).to_owned()).id_salt(SELECT_BY_NAME).show(ui).ran {
            chosen = Some(Action::SelectByName);
        }
        chosen
    });
    actions.extend(shown.inner.flatten());
    if shown.output.closed.is_some() {
        ui.data_mut(|d| d.remove::<RowKey>(menu_id));
    }
    if actions.iter().any(|a| matches!(a, Action::SelectByName)) {
        names.arm(ui.ctx(), list_id);
    }
    names.keep(ui.ctx());
    run_actions(app, actions);
    ui.add_space(6.0);
    footer(app, ui, &doc, identity, fill_cur.as_deref());
}

/// A rename in place committed `to` for the swatch row `from`: blank or unchanged text renames nothing; a refusal (a
/// name in use) goes to the status bar.
fn rename(app: &mut DesignApp, identity: (u64, u64), from: &RowKey, to: &str) {
    let RowKey::Swatch { group, name } = from else { return };
    let to = to.trim();
    if to.is_empty() || to == name.as_str() {
        return;
    }
    match app.run("swatch.options", json!({"name": name, "to": to})) {
        // A selected row stays selected under its new name.
        Ok(r) => {
            let to = r.get("name").and_then(serde_json::Value::as_str).unwrap_or(to).to_owned();
            app.ui.lists.swatches.of(identity).rename(from, RowKey::Swatch { group: group.clone(), name: to });
        }
        Err(e) => app.status_error("Swatch Options", e),
    }
}

/// A row's menu: a swatch's (options, apply to the stroke, its colour group, delete) or a colour group's. Move to
/// Color Group and Delete Swatch take every selected swatch when the row is selected, else the row's.
fn row_menu(ui: &mut Ui, lang: &str, doc: &designcraft_doc::Document, picked: &ListSelection<RowKey>, key: &RowKey) -> Option<Action> {
    let item = |ui: &mut Ui, label: &str| MenuItem::new(tr(lang, label).to_owned()).id_salt(label.to_owned()).show(ui).ran;
    match key {
        RowKey::Group(name) => {
            if item(ui, "Color Group Options…") {
                return Some(Action::Run("app.colorGroupOptionsDialog", json!({"name": name})));
            }
            if item(ui, "Ungroup Color Group") {
                return Some(Action::Run("swatch.ungroupColorGroup", json!({"name": name})));
            }
            None
        }
        RowKey::Swatch { name, .. } => {
            let mut picked_action = None;
            if item(ui, "Swatch Options…") {
                picked_action = Some(Action::Run("app.swatchOptionsDialog", json!({"name": name})));
            }
            if item(ui, "Apply to Stroke") {
                picked_action = Some(Action::ApplyStroke(name.clone()));
            }
            let selected = swatch_names(&picked.targets(key, |k| Some(k.clone())));
            // Special swatches stay where they are; Delete refuses them, as the footer does.
            let mut targets = selected.clone();
            targets.retain(|name| doc.swatch(name).is_some_and(|sw| !sw.locked));
            if !targets.is_empty() {
                let _ = Menu::submenu_row(ui, tr(lang, "Move to Color Group").to_owned(), |ui, _| {
                    if MenuItem::new(tr(lang, "(Top Level)").to_owned()).id_salt("top-level").show(ui).ran {
                        picked_action = Some(Action::Run("swatch.moveToGroup", json!({"swatches": targets, "group": null})));
                    }
                    for g in &doc.color_groups {
                        if MenuItem::new(g.name.clone()).id_salt(("group", g.name.clone())).show(ui).ran {
                            picked_action = Some(Action::Run("swatch.moveToGroup", json!({"swatches": targets, "group": g.name})));
                        }
                    }
                });
            }
            if doc.swatch(name).is_some_and(|sw| !sw.locked) {
                if item(ui, "New Color Group with Swatch") {
                    picked_action = Some(Action::Run("swatch.newColorGroup", json!({"swatches": [name]})));
                }
                Divider::horizontal().show(ui);
                let delete = MenuItem::new(delete_label(lang, selected.len())).id_salt("Delete Swatch");
                let refusal = if picked.contains(key) { mixed(lang, picked.keys()) } else { None };
                let delete = match refusal.or_else(|| undeletable(lang, doc, &selected)) {
                    Some(reason) => delete.disabled_reason(reason),
                    None => delete,
                };
                if delete.show(ui).ran {
                    picked_action = Some(Action::Run("swatch.delete", json!({"names": selected})));
                }
            }
            picked_action
        }
    }
}

/// The top row, as InDesign's: a Fill/Stroke proxy (a click brings the other to the front), Formatting Affects
/// Container / Text, and the tint of the colour in front.
fn header(app: &mut DesignApp, ui: &mut Ui, doc: &designcraft_doc::Document, target: Option<&(String, f32, String, f32)>) {
    let lang = app.ui.language.clone();
    let (fill_sw, stroke_sw) = target.map_or(("[None]", "[Black]"), |(f, _, s, _)| (f.as_str(), s.as_str()));
    let text = crate::panels::colors_affect_text(app) || app.ui.formatting_affects_text;
    let stroke_front = app.ui.stroke_front;
    // With nothing selected InDesign's field reads 100.
    // A tint that differs between the selected cells (NaN) leaves the field empty.
    let tint = target
        .map_or(Some(100.0), |(_, ft, _, st)| Some((f64::from(if stroke_front { *st } else { *ft }) * 100.0).round()).filter(|t| t.is_finite()));
    let (fill, fill_gradient) = crate::widgets::swatch_colors(doc, fill_sw, 1.0);
    let (stroke, stroke_gradient) = crate::widgets::swatch_colors(doc, stroke_sw, 1.0);
    let proxy = Proxy { fill, fill_gradient, stroke, stroke_gradient, stroke_front };
    ui.add_space(3.0);
    let shown = Row::new().id_salt("swatches-header").show(ui, |ui, _| {
        let tip = tr(&lang, if stroke_front { "Stroke" } else { "Fill" }).to_owned();
        let toggle = ProxyButton::new(tip.clone(), proxy.clone()).id_salt("swatches-proxy").tooltip(tip).show(ui).clicked;
        let mut affects = None;
        for (k, (icon, tip)) in
            [("format-container", "Formatting affects container (J)"), ("format-text", "Formatting affects text (J)")].into_iter().enumerate()
        {
            let out = ToggleButton::new(tr(&lang, tip).to_owned(), Bind::given(text == (k == 1)))
                .icon(IconSpec::svg(crate::icons::id(icon)))
                .icon_only()
                .tooltip(tr(&lang, tip).to_owned())
                .id_salt(("swatches-affects", k))
                .show(ui);
            if out.events.committed().is_some() {
                affects = Some(k == 1);
            }
        }
        Text::new(tr(&lang, "Tint:").to_owned()).show(ui);
        let tinted = NumberField::new(tr(&lang, "Tint").to_owned(), Bind::given(tint))
            .id_salt("swatches_tint")
            .unit_kind(UnitKind::Percent)
            .range(0.0..=100.0)
            .fixed_decimals(0)
            .show(ui)
            .edit
            .events
            .committed()
            .copied()
            .flatten();
        (toggle, affects, tinted)
    });
    let Some((toggle, affects, tinted)) = shown.inner else { return };
    if toggle {
        let _ = app.run("color.toggleFillStroke", json!({}));
    }
    if let Some(on) = affects {
        let _ = app.run("app.formattingAffectsText", json!({"on": on}));
    }
    if let Some(v) = tinted.filter(|v| v.is_finite()) {
        let _ = set_tint(app, v);
    }
}

/// InDesign's bottom row: the panel menu, New Color Group, New Swatch and Delete Swatch (every swatch selected).
fn footer(app: &mut DesignApp, ui: &mut Ui, doc: &designcraft_doc::Document, identity: (u64, u64), fill_cur: Option<&str>) {
    let lang = app.ui.language.clone();
    let selected: Vec<String> = swatch_names(app.ui.lists.swatches.of(identity).keys()).into_iter().filter(|n| doc.swatch(n).is_some()).collect();
    let reason = mixed(&lang, app.ui.lists.swatches.of(identity).keys()).or_else(|| undeletable(&lang, doc, &selected));
    let front = if app.ui.stroke_front { "stroke" } else { "fill" };
    let button = |ui: &mut Ui, action: FooterAction, targets: &[String], label: String, enabled: bool, reason: Option<String>| {
        let tip = TooltipSpec::new(label.clone()).disabled_text(reason.clone().unwrap_or_else(|| label.clone()));
        let button = IconButton::new(IconSpec::glyph(&action))
            .id_salt(("swatches-footer", identity, action.key(), targets.to_vec()))
            .label(label)
            .tooltip(tip)
            .enabled(enabled);
        let button = match reason {
            Some(reason) => button.description(reason),
            None => button,
        };
        button.show(ui).clicked()
    };
    let mut actions = Vec::new();
    let mut deleted = false;
    ui.horizontal(|ui| {
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let can_delete = !selected.is_empty() && reason.is_none();
            if button(ui, FooterAction::Delete, &selected, delete_label(&lang, selected.len()), can_delete, reason.clone()) {
                deleted = can_delete;
            }
            // The selection's fill or stroke (whichever is in front) becomes a swatch; with nothing selected, a
            // new colour.
            if button(ui, FooterAction::New, &[front.to_owned()], tr(&lang, "New Swatch").to_owned(), true, None) {
                actions.push(Action::Run("swatch.new", json!({"target": front})));
            }
            if button(ui, FooterAction::Group, &[], tr(&lang, "New Color Group").to_owned(), true, None) {
                actions.push(Action::Run("swatch.newColorGroup", json!({})));
            }
            let current = fill_cur.filter(|n| doc.swatch(n).is_some_and(|w| !w.hidden)).map(str::to_owned);
            actions.extend(panel_menu(ui, &lang, identity, current));
        });
    });
    if deleted && app.run("swatch.delete", json!({"names": selected})).is_ok() {
        app.ui.lists.swatches.of(identity).clear();
    }
    run_actions(app, actions);
}

/// The panel menu: Swatch Options of the swatch in front, Color Theme, the Ink Manager, New Color Group and the
/// swatch files.
fn panel_menu(ui: &mut Ui, lang: &str, identity: (u64, u64), current: Option<String>) -> Vec<Action> {
    let opener = IconButton::new(IconSpec::svg(crate::icons::id("menu")))
        .id_salt(("swatches-menu-opener", identity))
        .label(tr(lang, "Swatches").to_owned())
        .tooltip(tr(lang, "Swatches").to_owned())
        .popup(PopupKind::Menu)
        .show(ui);
    let shown =
        Menu::new(tr(lang, "Swatches").to_owned()).id_salt(("swatches-menu", identity)).opened_by(&opener, Trigger::Click).show(ui, |ui, _| {
            let mut picked = Vec::new();
            let item = |ui: &mut Ui, label: &str, enabled: bool| {
                MenuItem::new(tr(lang, label).to_owned()).id_salt(label.to_owned()).enabled(enabled).show(ui).ran
            };
            if item(ui, "Swatch Options…", current.is_some()) {
                picked.push(Action::Run("app.swatchOptionsDialog", json!({"name": current})));
            }
            if item(ui, "Color Theme…", true) {
                picked.push(Action::ColorTheme);
            }
            if item(ui, "Ink Manager…", true) {
                picked.push(Action::Run("app.inkManager", json!({})));
            }
            if item(ui, "New Color Group", true) {
                picked.push(Action::Run("swatch.newColorGroup", json!({})));
            }
            if item(ui, "Load Swatches…", true) {
                picked.push(Action::Run("app.loadSwatches", json!({})));
            }
            if item(ui, "Save Swatches for Exchange…", true) {
                picked.push(Action::Run("app.saveSwatches", json!({})));
            }
            picked
        });
    shown.inner.unwrap_or_default()
}
