//! The Swatches panel's bottom row: the filter buttons, New Color Group, New Swatch, Delete and the panel menu.
//! Above it, while a gradient stop is armed, the line that says so.

use craft_theme::ControlSize;
use craft_ui_widgets::buttons::{Button, IconButton};
use craft_ui_widgets::choice::{Segmented, SegmentedLayout};
use craft_ui_widgets::contract::{
    Bind, DropOperation, Entry, Politeness, PopupKind, Props as _, RowAlign, Show as _, ShowContainer as _, Sizing, TooltipSpec, Trigger, announce,
};
use craft_ui_widgets::display::Text;
use craft_ui_widgets::layout_components::Row;
use craft_ui_widgets::menu::Menu;
use craft_ui_widgets::primitives::IconSpec;
use craft_ui_widgets::runtime::drag::{DropMark, DropTarget, DropZone, zone_target};
use craft_ui_widgets::runtime::focus::{self, FocusTarget};
use craft_ui_widgets::runtime::measure;
use craft_ui_widgets::style::TypeRole;
use designcraft_doc::Document;
use egui::{Pos2, Rect, Ui};
use serde_json::json;

use super::marks::{FooterAction, filter_icon};
use super::menu::{self, Act, MenuCx, PANEL_MENU, PanelState};
use super::view::SwatchFilter;
use crate::i18n::tr;
use crate::list_select::DocKey;
use crate::widgets::color_drag::ColorDrag;
use crate::{DesignApp, gradient_stop};

/// The New Swatch button as a target of the list's own rows: a drop makes a copy of each swatch dragged.
struct CopyDrop<'a> {
    doc: &'a Document,
    identity: DocKey,
    button: Rect,
}

impl DropTarget<ColorDrag> for CopyDrop<'_> {
    type Drop = Vec<String>;

    fn accept(&self, drag: &ColorDrag, _: Pos2, _: DropOperation) -> Option<Vec<String>> {
        let copied = |name: &&String| self.doc.swatch(name).is_some_and(menu::duplicable);
        let names: Vec<String> = drag.rows_of(self.identity)?.iter().filter(copied).cloned().collect();
        (!names.is_empty()).then_some(names)
    }

    fn mark(&self, _: &Vec<String>) -> DropMark {
        DropMark::Into(self.button)
    }
}

/// While a gradient stop is armed: which stop a click on a swatch of the list `list` colours, and Done, which disarms it.
/// Its height, `None` with no stop armed.
pub(super) fn armed_stop(app: &mut DesignApp, ui: &mut Ui, list: egui::Id) -> Option<f32> {
    let (stop, _) = gradient_stop::armed(app)?;
    let lang = app.ui.language.clone();
    let text = tr(&lang, "Colouring stop {n} of Gradient. Click a swatch.").replace("{n}", &(stop + 1).to_string());
    announce_shown(ui, list.with("armed-stop"), &text);
    let shown = Row::new().id_salt("swatches-armed-stop").fill_width().show(ui, |ui, _| {
        Text::new(text.clone()).role(TypeRole::Caption).sizing(Sizing::FillWidth).show(ui);
        Button::new(tr(&lang, "Done").to_owned()).id(done_id(list)).size(ControlSize::Sm).show(ui).clicked()
    });
    let height = shown.output.rect.height();
    if shown.inner.unwrap_or_default() {
        disarm(app, ui.ctx(), list);
    }
    Some(height)
}

fn done_id(list: egui::Id) -> egui::Id {
    list.with("armed-stop-done")
}

/// Disarms the stop. Done goes with it, so the focus it had goes to the list.
pub(super) fn disarm(app: &mut DesignApp, ctx: &egui::Context, list: egui::Id) {
    if focus::has(ctx, done_id(list)) {
        focus::request(ctx, FocusTarget::Id(list));
    }
    gradient_stop::disarm(app);
    ctx.request_repaint();
}

/// Announces `text`, shown this frame, unless the last frame showed the same.
fn announce_shown(ui: &Ui, memory: egui::Id, text: &str) {
    let ctx = ui.ctx();
    if ui.is_sizing_pass() || measure::active(ctx) {
        return;
    }
    let frame = ctx.cumulative_frame_nr();
    let last = ctx.data(|d| d.get_temp::<(String, u64)>(memory));
    if last.is_none_or(|(said, at)| said != text || at + 1 < frame) {
        announce(ctx, text, Politeness::Polite);
    }
    ctx.data_mut(|d| d.insert_temp(memory, (text.to_owned(), frame)));
}

/// Shows the row for the selection `state`; its height, and what its buttons ask for.
pub(super) fn footer(app: &DesignApp, ui: &mut Ui, doc: &Document, identity: DocKey, state: &PanelState) -> (f32, Vec<Act>) {
    let lang = app.ui.language.as_str();
    let view = app.ui.swatches_view;
    let front = if app.ui.stroke_front { "stroke" } else { "fill" };
    let button = |ui: &mut Ui, action: FooterAction, targets: &[&str], label: String, reason: Option<&str>| {
        let reason = reason.map(|reason| tr(lang, reason).to_owned());
        let tip = match action {
            FooterAction::New if crate::keys::platform().is_mac() => tr(lang, "New Swatch (Command+Option-click: new spot color)").to_owned(),
            FooterAction::New => tr(lang, "New Swatch (Ctrl+Alt-click: new spot color)").to_owned(),
            _ => label.clone(),
        };
        let tip = TooltipSpec::new(tip).disabled_text(reason.clone().unwrap_or_else(|| label.clone()));
        // The targets are part of the id: a press can't be released on others.
        let button = IconButton::new(IconSpec::glyph(&action))
            .id_salt(("swatches-footer", identity, action.key(), targets.iter().map(|target| (*target).to_owned()).collect::<Vec<_>>()))
            .label(label)
            .tooltip(tip)
            .enabled(reason.is_none());
        let button = match reason {
            Some(reason) => button.description(reason),
            None => button,
        };
        button.show(ui)
    };
    let names: Vec<&str> = state.names.iter().map(String::as_str).collect();
    let entries = SwatchFilter::ALL.map(|filter| Entry::new(filter, tr(lang, filter.label()).to_owned()).icon(filter_icon(filter)));
    let shown = Row::new().id_salt("swatches-footer").fill_width().align(RowAlign::SpaceBetween).show(ui, |ui, _| {
        let mut acts = Vec::new();
        let filter = Segmented::new(tr(lang, "Swatch filter").to_owned(), Bind::given(view.filter), &entries)
            .layout(SegmentedLayout::Row)
            .id_salt(("swatches-filter", identity))
            .show(ui)
            .events
            .committed()
            .copied();
        if let Some(filter) = filter.filter(|filter| *filter != view.filter) {
            acts.push(Act::Run("swatches.view", json!({ "filter": filter.id() })));
        }
        let buttons = Row::new().id_salt("swatches-footer-buttons").show(ui, |ui, _| {
            let mut acts = Vec::new();
            if button(ui, FooterAction::Group, &[], tr(lang, "New Color Group").to_owned(), state.defaults.then_some(menu::NEEDS_DOCUMENT)).clicked()
            {
                acts.push(new_group(app, state, craft_ui_widgets::runtime::pointer::mods(ui.ctx()).alt));
            }
            let targets: Vec<&str> = [front].into_iter().chain(names.iter().copied()).collect();
            let new = button(ui, FooterAction::New, &targets, tr(lang, "New Swatch").to_owned(), None);
            if new.clicked() {
                let mods = craft_ui_widgets::runtime::pointer::mods(ui.ctx());
                acts.push(new_swatch(state, front, mods.alt && mods.cmd));
            }
            let zone = DropZone::new(ui.layer_id(), new.rect);
            let target = CopyDrop { doc, identity, button: new.rect };
            if let Some(names) = zone_target::<ColorDrag, _>(ui, egui::Id::unique(("swatches-new-drop", identity)), zone, &target) {
                acts.push(Act::Duplicate { names, spot: false });
            }
            let targets: Vec<&str> = names.iter().copied().chain(state.groups.iter().chain(&state.mixed_groups).map(String::as_str)).collect();
            if button(ui, FooterAction::Delete, &targets, delete_label(lang, state), menu::can_delete_selected(state)).clicked() {
                acts.push(menu::delete_selected(state));
            }
            acts.extend(panel_menu(app, ui, doc, identity, state));
            acts
        });
        acts.extend(buttons.inner.unwrap_or_default());
        acts
    });
    (shown.output.rect.height(), shown.inner.unwrap_or_default())
}

/// New Swatch copies the selected swatches; with none selected, the fill or stroke in front becomes a swatch, or with
/// `spot` the dialog for a new spot colour opens. The one selected swatch, in front at a tint below 100 %, becomes a
/// tint swatch. Mixed ink groups alone can't be copied.
fn new_swatch(state: &PanelState, front: &'static str, spot: bool) -> Act {
    if state.names.is_empty() && !state.mixed_groups.is_empty() {
        return Act::Say(menu::GROUP_NOT_COPIED);
    }
    match (state.names.is_empty(), spot) {
        (true, true) => return Act::Run(menu::NEW_DIALOG, json!({ "type": "spot" })),
        (true, false) => return Act::New(front),
        (false, false) if state.front_tinted => return Act::New(front),
        (false, _) => {}
    }
    // With nothing to copy among them, the command says why.
    let names = if state.duplicable.is_empty() { &state.names } else { &state.duplicable };
    Act::Duplicate { names: names.clone(), spot }
}

/// New Color Group holds the selected swatches, else the ones the selected objects use, else nothing; with Alt the dialog
/// asks for its name and which of them.
fn new_group(app: &DesignApp, state: &PanelState, ask: bool) -> Act {
    if ask {
        Act::Run("app.newColorGroupDialog", json!({}))
    } else if !state.ordinary.is_empty() {
        Act::NewGroup(json!({ "swatches": state.ordinary }))
    } else if app.session.active().is_some_and(|st| crate::dialogs::new_color_group::has_objects(&st.selection)) {
        Act::NewGroup(json!({ "fromItems": true }))
    } else {
        Act::NewGroup(json!({}))
    }
}

/// The label of the delete of the selected swatches and mixed ink groups, or of the colour groups, with their number when
/// there are several.
fn delete_label(lang: &str, state: &PanelState) -> String {
    let (count, one, many) = match state.groups.len() {
        0 => (state.names.len() + state.mixed_groups.len(), "Delete Swatch", "Delete {n} Swatches"),
        groups => (groups, "Delete Color Group", "Delete {n} Color Groups"),
    };
    if count > 1 { tr(lang, many).replace("{n}", &count.to_string()) } else { tr(lang, one).to_owned() }
}

fn panel_menu(app: &DesignApp, ui: &mut Ui, doc: &Document, identity: DocKey, state: &PanelState) -> Option<Act> {
    let lang = app.ui.language.as_str();
    let label = tr(lang, "Swatches").to_owned();
    let opener = IconButton::new(IconSpec::svg(crate::icons::id("menu")))
        .id_salt(("swatches-menu-opener", identity))
        .label(label.clone())
        .tooltip(label.clone())
        .popup(PopupKind::Menu)
        .show(ui);
    let cx = MenuCx { lang, view: app.ui.swatches_view, groups: &doc.color_groups, identity, documents: &[] };
    let menu = Menu::new(label).id_salt(("swatches-menu", identity)).opened_by(&opener, Trigger::Click);
    menu.show(ui, |ui, _| menu::draw(ui, &cx, state, PANEL_MENU)).inner.flatten()
}
