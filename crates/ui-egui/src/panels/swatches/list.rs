//! The Swatches panel: the header, the swatch list as rows or as a grid of chips with its row menus, and the footer
//! under it.

use std::sync::Arc;

use craft_behavior::EditEvent;
use craft_ui_widgets::contract::{
    ActivateOn, Bind, CollectionEvent, CollectionResponse, DropAt, DropKind, DropPlace, ListDrag, Props as _, Rename, ReorderKeys, ReorderMove,
    ReorderRule, RowHeight, Scroll, SelectMode, Show as _, ShowCollection as _, ShowContainer as _, Sizing,
};
use craft_ui_widgets::display::{Divider, Shade, Text};
use craft_ui_widgets::layout_components::{Row, Stack};
use craft_ui_widgets::list::{List, ListRow, RowEvent, ThumbAspect, ThumbPoints, ThumbSize};
use craft_ui_widgets::menu::Menu;
use craft_ui_widgets::primitives::{ContentPainterCx, IconSpec};
use craft_ui_widgets::runtime::env::{Env, UnitKind};
use craft_ui_widgets::runtime::{drag, focus, pointer};
use craft_ui_widgets::style::TypeRole;
use craft_ui_widgets::text::NumberField;
use craft_ui_widgets::tile_grid::{CaptionPlace, GridEvent, Tile, TileGrid, TilePartEvent};
use designcraft_doc::Document;
use egui::{Rect, Ui, Vec2};
use serde_json::json;

use super::defaults;
use super::groups;
use super::marks::{FOLDER, inks_text, mixed_group_icon, paint_corner, row_label, with_marks};
use super::menu::{self, Act, GROUP_ROW_MENU, MIXED_GROUP_ROW_MENU, MenuCx, PanelState, SWATCH_ROW_MENU};
use super::rows::{self, Landing, RowKey, RowKind, Rows, SwatchRow, group_open, set_group_open, set_row_open, swatch_names};
use super::spots::formula_lines;
use super::view::SwatchSize;
use crate::i18n::tr;
use crate::list_select::{DocKey, NameSelect, StyleGesture, applies, multi, style_gesture};
use crate::theme::Tokens;
use crate::widgets::color_drag::{ColorDrag, add_to_swatches};
use crate::widgets::fill_stroke::FillStrokeProxy;
use crate::{DesignApp, gradient_stop};

/// The swatches the list has selected in the active document, in pick order.
#[cfg(test)]
pub(super) fn selected_swatches(app: &DesignApp) -> Vec<String> {
    let doc = app.session.active().map(|st| (st.uid, st.identity_epoch));
    app.ui.lists.swatches.keys_of(doc).iter().filter_map(RowKey::swatch).map(str::to_owned).collect()
}

/// The swatch picked last among those the panel lists.
pub(crate) fn picked(app: &DesignApp) -> Option<String> {
    let (_, shown) = defaults::shown(app);
    app.ui.lists.swatches.keys_of(Some(shown)).iter().filter_map(RowKey::swatch).next_back().map(str::to_owned)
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

/// A tint from here up is 100 %.
pub(super) const FULL_TINT: f32 = 0.9995;

/// The Swatches panel: the proxy, Formatting Affects and Tint row, the scrolling swatch list and, pinned under it, the
/// line of an armed gradient stop and the footer. In a panel too short for them only the footer is pinned.
///
/// The pinned footer is adapted from AlPaka1234's (storytold/designcraft#4706).
pub fn show(app: &mut DesignApp, ui: &mut Ui) {
    let (doc, identity) = defaults::shown(app);
    let target = crate::panels::color_target_or_defaults(app);
    let list_id = ui.scope_id().with(("swatches-list", identity, app.ui.swatches_view.size.chips_only()));
    // A flyout measures its content, so there the list asks for the height of all its rows. In a panel too short for the
    // header, the footer and a row, everything above the footer scrolls together and the footer stays in view.
    let measuring = ui.is_sizing_pass() || craft_ui_widgets::runtime::measure::active(ui.ctx());
    let tokens = Env::of(ui).tokens.clone();
    let gaps = 3.0 * tokens.space.gap.row;
    let chrome_id = ui.scope_id().with("swatches-chrome-height");
    let chrome = ui.data(|d| d.get_temp::<f32>(chrome_id)).unwrap_or(2.0 * tokens.size.control.md + gaps);
    let short = !measuring && ui.available_height().is_finite() && ui.available_height() < chrome + tokens.size.row.tree;
    let stack = Stack::new().id_salt(("swatches-panel", identity));
    let stack = if measuring { stack.fill_width() } else { stack.fill() };
    let shown = stack.show(ui, |ui, cx| {
        let ctx = ui.ctx().clone();
        // Escape stops select-by-name first.
        let armed = gradient_stop::armed(app).is_some() && !crate::list_select::naming(&ctx);
        // The list clears its picks on an Escape, so the panel takes it ahead of the list.
        if armed && focus::has(&ctx, list_id) && cx.take_cancel() {
            super::footer::disarm(app, &ctx, list_id);
        }
        let (acts, focused) = focus::focus_in_run(&ctx, || {
            let stop_line =
                |app: &mut DesignApp, ui: &mut Ui| super::footer::armed_stop(app, ui, list_id).map_or(0.0, |height| height + tokens.space.gap.row);
            let above = |app: &mut DesignApp, ui: &mut Ui| {
                let header = if identity == defaults::NO_DOCUMENT { no_document(app, ui) } else { header(app, ui, target.as_ref()) };
                // After the header: a click there on the Fill or Stroke box brings it to the front.
                let front = target.as_ref().map(|(fill, _, stroke, _)| if app.ui.stroke_front { stroke } else { fill });
                let acts = list(app, ui, &doc, identity, list_id, front.map(String::as_str), measuring || short);
                (header, front, acts)
            };
            let (header, front, mut acts, scrolled_line) = if short {
                let part = Stack::new().id_salt("swatches-above-footer").fill().scroll(Scroll::vertical());
                let shown = part.show(ui, |ui, _| {
                    let (header, front, acts) = above(app, ui);
                    (header, front, acts, stop_line(app, ui))
                });
                shown.inner.unwrap_or_default()
            } else {
                let (header, front, acts) = above(app, ui);
                (header, front, acts, 0.0)
            };
            let divider = Divider::horizontal().show(ui).rect.height();
            let mut state = panel_state(app, &ctx, &doc, identity, front.map(String::as_str));
            let tint = target.as_ref().map(|(_, fill, _, stroke)| if app.ui.stroke_front { *stroke } else { *fill });
            // A tint swatch can't be made of a mixed ink: New Swatch copies the one selected, whatever its tint in front.
            state.front_tinted =
                tint.is_some_and(|t| t < FULL_TINT) && state.mixes.is_empty() && matches!(state.names.as_slice(), [one] if front == Some(one));
            let stop_line = if short { scrolled_line } else { stop_line(app, ui) };
            let (footer, asked) = super::footer::footer(app, ui, &doc, identity, &state);
            acts.extend(asked);
            let drawn = header + divider + stop_line + footer + gaps;
            if !measuring && header > 0.0 && footer > 0.0 && drawn.is_finite() && (drawn - chrome).abs() > 0.5 {
                ui.data_mut(|d| d.insert_temp(chrome_id, drawn));
                ui.ctx().request_repaint();
            }
            acts
        });
        if armed && focused.is_some() && cx.take_cancel() {
            super::footer::disarm(app, &ctx, list_id);
        }
        acts
    });
    menu::run(app, shown.inner.unwrap_or_default());
}

/// What the footer and the panel menu act on: the selected swatches and groups. Swatch Options opens the swatch picked
/// last, else the one in front.
fn panel_state(app: &mut DesignApp, ctx: &egui::Context, doc: &Arc<Document>, identity: DocKey, front: Option<&str>) -> PanelState {
    let rows = shown_rows(app, ctx, doc, identity);
    let keys = app.ui.lists.swatches.of(identity).keys();
    let listed = front.filter(|name| doc.swatch(name).is_some_and(|w| !w.hidden)).map(str::to_owned);
    let options = keys.iter().rev().find_map(RowKey::swatch).map(str::to_owned).or(listed);
    let mut state = PanelState::new(doc, rows.placed(), keys, options, identity == defaults::NO_DOCUMENT);
    state.graphics = crate::menus::enabled(app, menu::ADD_PLACED_SPOTS);
    state
}

/// The rows of the list `identity` over `doc` under the panel's filter.
fn shown_rows(app: &DesignApp, ctx: &egui::Context, doc: &Arc<Document>, identity: DocKey) -> Arc<Rows> {
    let revision = app.session.active().map_or(0, |st| st.revision);
    rows::cached(ctx, doc, (identity, revision), app.ui.swatches_view.filter)
}

/// Whether a colour drag is a paint the list of `identity` may add: any but its own rows, which move by its reorder.
fn takes_paint(identity: DocKey) -> impl Fn(&ColorDrag, &DropAt<RowKey>) -> bool {
    move |drag, _| drag.rows_of(identity).is_none()
}

/// The swatch list in the display size chosen, `natural` as tall as its rows, else filling its room and scrolling. What
/// its rows and their menus ask for.
fn list(app: &mut DesignApp, ui: &mut Ui, doc: &Arc<Document>, identity: DocKey, list_id: egui::Id, front: Option<&str>, natural: bool) -> Vec<Act> {
    let lang = app.ui.language.clone();
    let view = app.ui.swatches_view;
    let ctx = ui.ctx().clone();
    let rows = shown_rows(app, &ctx, doc, identity);
    if rows.is_empty() && rows.groups_only() {
        rows::settle(app);
        no_groups(ui, &lang, identity, natural);
        return Vec::new();
    }
    let mut names = NameSelect::load(&ctx, list_id, &lang);
    // The list's area in the last pass: an Alt+Cmd press there arms select-by-name before the list sees it.
    let area = ui.data(|d| d.get_temp::<Rect>(area_id(list_id))).unwrap_or(Rect::NOTHING);
    let held = names.before(ui, area, list_id);
    let armed = gradient_stop::armed(app).is_some();
    let picked = app.ui.lists.swatches.of(identity);
    // A drag of selected swatches carries them alone: folders selected beside them leave the selection as it starts, so the
    // list counts only what moves.
    if groups::drag_held(&ctx, list_id) && picked.keys().iter().any(|key| key.swatch().is_some()) {
        picked.settle(|key| key.swatch().is_some());
    }
    let before = picked.bound().clone();
    let measuring = ui.is_sizing_pass() || craft_ui_widgets::runtime::measure::active(&ctx);
    let renamed = if measuring { None } else { picked.take_renamed() };
    let current = renamed.into_iter().chain(front.and_then(|name| rows.of_swatch(name))).collect();
    let reveal = if ui.is_sizing_pass() { None } else { groups::take_reveal(&ctx, identity) };
    let frame = Frame { doc, identity, list_id, lang: &lang, current, reveal, natural };
    let selection = Bind::bound(picked.bound());
    if view.size.chips_only() {
        let (out, headers) = grid(ui, &frame, &rows, &names, view.size, selection);
        let mut acts = after(app, ui, &frame, &rows, out, (names, held, before), Some(headers.renames));
        acts.extend(headers.clicked.and_then(|(key, clicks)| activated(app, ui, &frame, &key, clicks)));
        acts
    } else {
        let out = tree(ui, &frame, &rows, &names, view.size, selection, (&before, armed));
        after(app, ui, &frame, &rows, out, (names, held, before), None)
    }
}

/// What stands in the list's place when only colour groups show and there are none.
fn no_groups(ui: &mut Ui, lang: &str, identity: DocKey, natural: bool) {
    let none = if identity == defaults::NO_DOCUMENT { "The default swatches have no color groups." } else { "This document has no color groups." };
    let stack = Stack::new().id_salt(("swatches-no-groups", identity));
    let stack = if natural { stack.fill_width() } else { stack.fill() };
    stack.show(ui, |ui, _| {
        Text::new(tr(lang, none).to_owned()).shade(Shade::Muted).sizing(Sizing::FillWidth).show(ui);
        if identity != defaults::NO_DOCUMENT {
            let hint = tr(lang, "Use New Color Group to make one.").to_owned();
            Text::new(hint).role(TypeRole::Caption).shade(Shade::Muted).sizing(Sizing::FillWidth).show(ui);
        }
    });
}

fn area_id(list: egui::Id) -> egui::Id {
    list.with("area")
}

/// What a pass of the list is drawn for.
struct Frame<'a> {
    doc: &'a Document,
    identity: DocKey,
    list_id: egui::Id,
    lang: &'a str,
    /// The row of the swatch in front; ahead of it, in the pass after a rename, the row renamed.
    current: Vec<RowKey>,
    /// The row to scroll to.
    reveal: Option<RowKey>,
    natural: bool,
}

/// Whether the list's rows `moved` may land ahead of row `insert`, over the row `over`, by a drag or a key. A drag takes
/// the place right under a folder as a drop onto the folder, which [`Rows::takes_into`] accepts instead. The drag's
/// session tells it from a key: the drop is delivered in the pass after the button goes up, and the session lasts till then. A
/// place outside its group that a mixed ink group's swatch can't take is accepted, so that the drop can say why.
fn accepts(ctx: &egui::Context, rows: &Rows, moved: &ListDrag<RowKey>, over: Option<&RowKey>, insert: usize) -> bool {
    let onto_folder = || rows.under_folder(over, insert) && drag::active::<ListDrag<RowKey>>(ctx).is_some();
    rows.takes(&moved.keys, insert) && !onto_folder()
}

/// A drop of the list's own rows onto a colour group's folder.
fn into_group(rows: &Rows) -> DropKind<'_, RowKey> {
    DropKind::new(DropPlace::Onto, move |drag: &ListDrag<RowKey>, at: &DropAt<RowKey>| rows.takes_into(&drag.keys, at))
}

type Selection = craft_behavior::Selection<RowKey>;

/// The accessible name of the row or tile of the swatch `name`.
fn swatch_label(lang: &str, name: &str, swatch: &SwatchRow) -> String {
    let label = row_label(lang, name, swatch.marks);
    match &swatch.mixed_group {
        Some(group) => format!("{label}, {}", tr(lang, "in group {group}").replace("{group}", group)),
        None => label,
    }
}

/// The rows with names: a tree of swatches, colour groups and mixed ink groups.
fn tree(
    ui: &mut Ui,
    frame: &Frame<'_>,
    rows: &Rows,
    names: &NameSelect,
    size: SwatchSize,
    selection: Bind<'_, Selection>,
    (picked, armed): (&Selection, bool),
) -> CollectionResponse<RowKey, RowEvent> {
    let (doc, identity, lang) = (frame.doc, frame.identity, frame.lang);
    let t = Tokens::get(ui.ctx());
    let compact = size == SwatchSize::SmallName;
    let most = f32::from(if compact { t.swatch_row } else { t.swatch_chip_small });
    let list = multi(List::<RowKey>::new(tr(lang, "Swatches").to_owned()).id(frame.list_id), names)
        .activate(ActivateOn::Click)
        .tree(true)
        .row_height(if compact { RowHeight::Text } else { RowHeight::Control });
    let list = if frame.natural { list.natural_height(true).sizing(Sizing::FillWidth) } else { list.sizing(Sizing::Fill) };
    let list = match &frame.reveal {
        Some(row) => list.reveal(row.clone()),
        None => list,
    };
    // With nothing picked the row in front shows as current only: its first click applies it, and a slow click on a
    // swatch the user has picked renames it. A click on a picked folder folds it. While a gradient stop is armed, a second
    // click colours another stop.
    let slow_rename = !armed && !picked.items.is_empty() && picked.items.iter().all(|key| key.swatch().is_some());
    let ctx = ui.ctx().clone();
    list.rename(true)
        .slow_click_rename(slow_rename)
        .can_rename(|key: &RowKey| match key {
            RowKey::Swatch { name, .. } => doc.swatch(name).is_some_and(|sw| !sw.locked) && !rows.placed().contains(name),
            RowKey::Group(_) => true,
            // Its options hold its name.
            RowKey::MixedGroup(_) => false,
        })
        .current_keys(frame.current.clone())
        .drag_payload(move |drag: &ListDrag<RowKey>| rows_drag(identity, drag))
        .reorder(ReorderRule::new().into_groups().keys(ReorderKeys::AltArrows))
        .can_drag(|key: &RowKey| key.swatch().is_some())
        .accepts(|drag: &ListDrag<RowKey>, over: Option<&RowKey>, insert: usize| accepts(&ctx, rows, drag, over, insert))
        // Where only groups show there is no top level to land at.
        .accepts_move(|mv: &ReorderMove<RowKey>| !rows.groups_only() || mv.parent.is_some())
        .takes_drop(into_group(rows))
        .takes_drop(DropKind::new::<ColorDrag>(DropPlace::Onto, takes_paint(identity)))
        .takes_drop(DropKind::new::<ColorDrag>(DropPlace::Between, takes_paint(identity)))
        .selection(selection)
        .show_items(ui, rows, &mut |_, icx| {
            let Some(data) = rows.get(icx.at) else { return ListRow::spacer() };
            let row = ListRow::new(data.key.name().to_owned()).depth(data.depth()).state(icx.row.clone());
            match &data.kind {
                RowKind::Swatch(swatch) => {
                    let (color, gradient) = swatch.chip;
                    let label = swatch_label(lang, data.key.name(), swatch);
                    let lines = ink_lines(rows, doc, lang, data.key.name(), swatch);
                    let row =
                        if lines.is_empty() { row } else { row.tooltip(format!("{label}\n{}", lines.join("\n"))).description(lines.join(", ")) };
                    let row = row.accessible_name(label);
                    let row = row.lead_painter(move |cx: &ContentPainterCx<'_>, slot: Rect| {
                        let well = Rect::from_center_size(slot.center(), Vec2::splat(slot.width().min(slot.height()).min(most)));
                        crate::widgets::paint_chip(&cx.painter, well, color, gradient);
                    });
                    // The percentage comes after the marks, so its width doesn't move them out of line.
                    let row = with_marks(row, lang, swatch.marks);
                    let percent = &swatch.percent;
                    match (percent.is_empty(), lines.is_empty()) {
                        (true, _) => row,
                        (false, true) => row.trailing_named(percent.clone(), percent.clone()),
                        // The lines name the tint, and in a list a named text would replace them as the description.
                        (false, false) => row.trailing(percent.clone()),
                    }
                }
                RowKind::Group { open, members } => {
                    row.group(*open).icon(IconSpec::glyph(&FOLDER)).accessible_name(groups::row_label(lang, data.key.name(), *members))
                }
                RowKind::MixedGroup { open, members, .. } => row
                    .group(*open)
                    .icon(mixed_group_icon())
                    .trailing(format!("({})", groups::count_label(lang, *members)))
                    .accessible_name(format!("{}, {}", data.key.name(), groups::mixed_words(lang, *members))),
            }
        })
}

/// What the swatch `name` says about its inks, a line each: how a spot colour or a tint of one is mixed and prints, or the
/// inks of a mixed ink; nothing for the others.
fn ink_lines(rows: &Rows, doc: &Document, lang: &str, name: &str, swatch: &SwatchRow) -> Vec<String> {
    match &swatch.mix {
        Some(mix) => vec![inks_text(lang, mix)],
        None => rows.formula(doc, name).map(|f| formula_lines(lang, f)).unwrap_or_default(),
    }
}

/// What the user did to the header rows of a grid.
#[derive(Default)]
struct Headers {
    /// The colour groups renamed in place.
    renames: Vec<Rename<RowKey>>,
    /// The parent of a mixed ink group that was clicked, and which click in a row it was.
    clicked: Option<(RowKey, u8)>,
}

/// The chips without names: a grid of tiles under a header row per colour group and mixed ink group.
fn grid(
    ui: &mut Ui,
    frame: &Frame<'_>,
    rows: &Rows,
    names: &NameSelect,
    size: SwatchSize,
    selection: Bind<'_, Selection>,
) -> (CollectionResponse<RowKey, TilePartEvent>, Headers) {
    let (identity, lang) = (frame.identity, frame.lang);
    let t = Tokens::get(ui.ctx());
    let side = if size == SwatchSize::LargeSwatch { t.swatch_chip_large } else { t.swatch_chip_small };
    let (tiles, folders) = (rows.tiles(), rows.tile_groups(|kind| groups::header_words(lang, kind)));
    let grid = TileGrid::<RowKey>::new(tr(lang, "Swatches").to_owned())
        .id(frame.list_id)
        .select(SelectMode::Multi)
        .arrows_select(true)
        .type_ahead(names.armed())
        .activate(ActivateOn::Click)
        .caption(CaptionPlace::None)
        .thumb_size(ThumbSize::Custom(ThumbPoints::new(u16::from(side))))
        .groups(&folders)
        .collapsible()
        // The folders alone: a double click or F2 on one.
        .can_rename_groups()
        .can_rename(|key: &RowKey| matches!(key, RowKey::Group(_)));
    // The grid scrolls to tiles only: for a group, its first.
    let reveal = frame.reveal.as_ref().and_then(|row| match row {
        RowKey::Swatch { .. } => Some(row.clone()),
        RowKey::Group(name) => rows.first_in(name),
        RowKey::MixedGroup(name) => rows.first_mixed(name).and_then(|first| rows.of_swatch(first)),
    });
    let grid = match reveal {
        Some(tile) => grid.reveal(tile),
        None => grid,
    };
    let ctx = ui.ctx().clone();
    let grid = if frame.natural { grid.natural_height(true).sizing(Sizing::FillWidth) } else { grid.sizing(Sizing::Fill) };
    let out = grid
        .current_keys(frame.current.clone())
        .drag_payload(move |drag: &ListDrag<RowKey>| rows_drag(identity, drag))
        .reorder(ReorderRule::new().keys(ReorderKeys::AltArrows))
        .accepts(|drag: &ListDrag<RowKey>, over: Option<&RowKey>, insert: usize| accepts(&ctx, rows, drag, over, insert))
        .takes_drop(into_group(rows))
        .takes_drop(DropKind::new::<ColorDrag>(DropPlace::Onto, takes_paint(identity)))
        .takes_drop(DropKind::new::<ColorDrag>(DropPlace::Between, takes_paint(identity)))
        .selection(selection)
        .show_items(ui, &tiles, &mut |key, _| match tiles.of(key) {
            Some((key, swatch)) => tile(lang, key.name(), swatch, &ink_lines(rows, frame.doc, lang, key.name(), swatch)),
            None => Tile::new(key.name().to_owned()),
        });
    let folder = |at: usize| folders.get(at).map(|folder| &folder.key);
    let clicks = groups::header_clicks(ui.ctx(), frame.list_id, out.headers.iter().map(|(_, rect)| *rect));
    let mut headers = Headers::default();
    for event in &out.events {
        match event {
            GridEvent::GroupOpen { group: at, open } => {
                groups::forget_click(ui.ctx(), frame.list_id);
                // An Alt-click on a triangle opens or folds every group, as in the tree.
                let all = craft_ui_widgets::runtime::pointer::mods(ui.ctx()).alt;
                for key in (0..folders.len()).filter(|i| all || i == at).filter_map(folder) {
                    set_row_open(ui.ctx(), key, *open);
                }
            }
            // As a click on a folder row; Shift and Cmd clicks only select.
            GridEvent::GroupPicked { mods, .. } if mods.shift || mods.cmd => groups::forget_click(ui.ctx(), frame.list_id),
            GridEvent::GroupPicked { group: at, .. } => match folder(*at) {
                Some(RowKey::Group(name)) => groups::click_folder(ui.ctx(), frame.list_id, name),
                Some(key) => headers.clicked = Some((key.clone(), clicks)),
                None => {}
            },
            GridEvent::GroupRenamed { group: at, title, .. } => {
                headers.renames.extend(folder(*at).map(|key| Rename::new(key.clone(), title.clone())));
            }
            _ => {}
        }
    }
    // The grid renames on a folder's double click and reports no event for it.
    for (at, rect) in &out.headers {
        if let Some(RowKey::Group(name)) = folder(*at).filter(|_| groups::second_press_on(ui.ctx(), *rect)) {
            groups::unclick_folder(ui.ctx(), frame.list_id, name);
        }
    }
    (out.response, headers)
}

/// The tile of the swatch `name`, which its tooltip names with its type and mode, over the `lines` about its inks.
fn tile<'t>(lang: &str, name: &str, swatch: &SwatchRow, lines: &[String]) -> Tile<'t> {
    let ((color, gradient), corner) = (swatch.chip, swatch.corner);
    let label = swatch_label(lang, name, swatch);
    let percent = Some(&swatch.percent).filter(|percent| !percent.is_empty());
    let title = percent.map_or_else(|| label.clone(), |percent| format!("{label}, {percent}"));
    let tip = std::iter::once(title.as_str()).chain(lines.iter().map(String::as_str)).collect::<Vec<_>>().join("\n");
    let tile =
        Tile::new(name.to_owned()).accessible_name(label).tooltip(tip).thumb(ThumbAspect::new(1, 1), move |cx: &ContentPainterCx<'_>, chip| {
            crate::widgets::paint_chip(&cx.painter, chip, color, gradient);
            if let Some(mark) = corner {
                paint_corner(&cx.painter, chip, mark);
            }
        });
    let described: Vec<&str> = percent.into_iter().chain(lines).map(String::as_str).collect();
    if described.is_empty() { tile } else { tile.description(described.join(", ")) }
}

/// What a drag of the list's rows gives other targets.
fn rows_drag(identity: DocKey, drag: &ListDrag<RowKey>) -> Option<ColorDrag> {
    drag.grabbed.swatch().map(|held| ColorDrag::rows(identity, held, swatch_names(&drag.keys)))
}

/// After the list or grid is shown: settles the selection, reads the pass's events and shows the row's menu. What they ask
/// for. `renames` are the grid's folders renamed; the tree has none, and its moves say which group they land in.
fn after<E>(
    app: &mut DesignApp,
    ui: &mut Ui,
    frame: &Frame<'_>,
    rows: &Rows,
    mut out: CollectionResponse<RowKey, E>,
    (mut names, held, before): (NameSelect, bool, Selection),
    renames: Option<Vec<Rename<RowKey>>>,
) -> Vec<Act> {
    let (identity, list_id) = (frame.identity, frame.list_id);
    ui.data_mut(|d| d.insert_temp(area_id(list_id), out.response.rect));
    names.after(ui, held, before, app.ui.lists.swatches.of(identity).bound(), &mut out.events);
    rows::settle(app);
    groups::open_under_drag(ui.ctx(), list_id, out.pending_drop.as_ref());
    let tree = renames.is_none();
    let mut acts = Vec::new();
    let mut renames = renames.unwrap_or_default();
    for event in out.events {
        match event {
            CollectionEvent::Activate(key) => acts.extend(activated(app, ui, frame, &key, out.activation_clicks)),
            CollectionEvent::Open(change) => {
                set_row_open(ui.ctx(), &change.key, change.open);
                for group in frame.doc.color_groups.iter().filter(|_| change.all) {
                    set_group_open(ui.ctx(), &group.name, change.open);
                }
                for group in frame.doc.mixed_ink_groups.iter().filter(|_| change.all) {
                    set_row_open(ui.ctx(), &RowKey::MixedGroup(group.name.clone()), change.open);
                }
            }
            CollectionEvent::Rename(EditEvent::Commit { after, .. }) => renames.push(after),
            CollectionEvent::Reorder(EditEvent::Set { after, .. } | EditEvent::Commit { after, .. }) => {
                if rows.leaves_mixed_group(&after) {
                    acts.push(Act::Say(menu::STAY_IN_GROUP));
                    continue;
                }
                let to = rows.landing(&frame.doc.color_groups, &after, tree);
                // Where only groups show there is no top level to land at.
                if to.group.is_some() || !rows.groups_only() {
                    acts.push(Act::Move { keys: after.keys, to });
                }
            }
            CollectionEvent::Dropped { at, payload, .. } => {
                if let (Some(drag), DropAt::Onto(RowKey::Group(name))) = (payload.get::<ListDrag<RowKey>>(), at) {
                    acts.push(if rows.holds_mixed_child(&drag.keys) {
                        Act::Say(menu::STAY_IN_GROUP)
                    } else {
                        Act::Move { keys: drag.keys.clone(), to: Landing { before: None, group: Some(name) } }
                    });
                } else if let Some(drag) = payload.get::<ColorDrag>() {
                    add_to_swatches(app, drag);
                }
            }
            _ => {}
        }
    }
    commit_renames(app, ui, frame, renames.into_iter().map(|rename| (rename.key, rename.name)));
    acts.extend(row_menu(app, ui, frame, rows, &out.response, out.menu.map(|request| request.key)));
    if acts.iter().any(|act| matches!(act, Act::SelectByName)) {
        names.arm(ui.ctx(), list_id);
    }
    names.keep(ui.ctx());
    acts
}

/// A click on the row `key`, its `clicks`th in a row, or Enter on it (0). A plain click or Enter applies a swatch. A plain
/// click folds or opens a group; a double click, or Enter on the only row selected, renames it and leaves it as it was.
/// Shift and Cmd clicks only select. While a gradient stop is armed, and with Alt always, the swatch goes to the selected
/// stop instead. With Cmd+Shift+Alt a click selects its swatch alone, and a double click opens its
/// options, without applying it. The parent of a mixed ink group has nothing to apply, which the status line says; a double
/// click opens its options.
fn activated(app: &mut DesignApp, ui: &Ui, frame: &Frame<'_>, key: &RowKey, clicks: u8) -> Option<Act> {
    if frame.identity == defaults::NO_DOCUMENT {
        // Nothing to apply a default swatch to: a double click opens its options.
        return key.swatch().filter(|_| clicks >= 2).map(|name| Act::Run("app.swatchOptionsDialog", json!({ "name": name })));
    }
    let options_only = style_gesture(ui.ctx()) == Some(StyleGesture::OptionsOnly);
    let applying = applies(ui.ctx());
    match key {
        RowKey::MixedGroup(name) if applying || options_only => {
            if options_only {
                app.ui.lists.swatches.of(frame.identity).set(vec![key.clone()]);
            }
            if clicks >= 2 {
                return Some(menu::mixed_group_options(name));
            }
            return (!options_only).then_some(Act::Say("A mixed ink group can't be applied; choose one of its swatches."));
        }
        RowKey::Group(name) if applying => {
            let alone = app.ui.lists.swatches.of(frame.identity).len() == 1;
            match clicks {
                0 if alone => groups::start_rename(ui.ctx(), frame.list_id, key),
                0 | 1 => groups::click_folder(ui.ctx(), frame.list_id, name),
                2 => {
                    groups::unclick_folder(ui.ctx(), frame.list_id, name);
                    groups::start_rename(ui.ctx(), frame.list_id, key);
                }
                _ => {}
            }
        }
        RowKey::Swatch { name, .. } if applying || options_only => {
            let picked = app.ui.lists.swatches.of(frame.identity);
            if options_only {
                picked.set(vec![key.clone()]);
            }
            let several = picked.len() > 1;
            if clicks >= 2 {
                return Some(Act::Run("app.swatchOptionsDialog", json!({ "name": name })));
            }
            if options_only {
                return None;
            }
            if clicks == 0 && several {
                // Enter with several rows selected: which one to apply is unclear.
                app.status(crate::list_select::select_one_to_apply(ui.ctx(), frame.lang));
            } else if pointer::frame(ui.ctx()).click_mods.alt || gradient_stop::armed(app).is_some() {
                // A swatch the stop refuses is not applied to the object either.
                let _ = gradient_stop::take_swatch(app, name);
            } else {
                let stroke = app.ui.stroke_front;
                let _ = crate::panels::apply_swatch(app, stroke, name, None);
            }
        }
        _ => {}
    }
    None
}

/// The renames a pass committed. A commit waits for the pointer to be up: the click that ended the name field may also
/// fold the folder the swatch stands in, and a swatch no longer shown is not renamed. A field retired by the panel being
/// disabled or measured, or by its swatch going, hidden or locked, never commits.
fn commit_renames(app: &mut DesignApp, ui: &Ui, frame: &Frame<'_>, renames: impl Iterator<Item = (RowKey, String)>) {
    let pending = frame.list_id.with("pending-rename");
    let open = |key: &RowKey| match key {
        RowKey::Swatch { name, .. } => frame.doc.swatch(name).is_some_and(|sw| !sw.locked && !sw.hidden),
        RowKey::Group(name) => frame.doc.color_groups.iter().any(|g| g.name == *name),
        RowKey::MixedGroup(_) => false,
    };
    for (key, name) in renames {
        if ui.is_enabled() && !ui.is_sizing_pass() && open(&key) {
            ui.data_mut(|d| d.insert_temp(pending, (key, name)));
        }
    }
    let Some((key, to)) = ui.data(|d| d.get_temp::<(RowKey, String)>(pending)) else { return };
    if ui.input(|i| i.pointer.any_down()) {
        ui.ctx().request_repaint();
        return;
    }
    ui.data_mut(|d| d.remove::<(RowKey, String)>(pending));
    let shown = match &key {
        RowKey::Swatch { group: Some(group), .. } => group_open(ui.ctx(), group),
        _ => true,
    };
    if shown && ui.is_enabled() && open(&key) {
        rename(app, frame.identity, &key, &to);
    }
}

/// The menu of the row `key`, or with none that of the list's empty part (Select by Name only). Its items take every
/// selected row when the row is selected, else the row.
fn row_menu(app: &DesignApp, ui: &mut Ui, frame: &Frame<'_>, rows: &Rows, list: &egui::Response, key: Option<RowKey>) -> Option<Act> {
    let picked = &app.ui.lists.swatches;
    let state = key.as_ref().map(|key| {
        let targets = picked.targets(key, |key| Some(key.clone()));
        let options = key.swatch().map(str::to_owned);
        let defaults = frame.identity == defaults::NO_DOCUMENT;
        PanelState::new(frame.doc, rows.placed(), &targets, options, defaults)
    });
    let others = app.session.documents().iter().filter(|st| (st.uid, st.identity_epoch) != frame.identity);
    let documents: Vec<(DocKey, String)> = others.map(|st| ((st.uid, st.identity_epoch), st.title())).collect();
    let (lang, groups) = (frame.lang, frame.doc.color_groups.as_slice());
    let cx = MenuCx { lang, view: app.ui.swatches_view, groups, identity: frame.identity, documents: &documents };
    let menu = Menu::context(tr(lang, "Swatches").to_owned(), list).id(frame.list_id.with("row-menu"));
    let shown = menu.show(ui, |ui, _| match (&key, &state) {
        (Some(RowKey::Group(_)), Some(state)) => menu::draw(ui, &cx, state, GROUP_ROW_MENU),
        (Some(RowKey::MixedGroup(_)), Some(state)) => menu::draw(ui, &cx, state, MIXED_GROUP_ROW_MENU),
        (_, Some(state)) => menu::draw(ui, &cx, state, SWATCH_ROW_MENU),
        _ => menu::select_by_name(ui, lang),
    });
    shown.inner.flatten()
}

/// A rename in place committed `to` for the row `from`: blank or unchanged text renames nothing; a refusal (a name in
/// use) goes to the status bar, a colour group's also to the live region.
fn rename(app: &mut DesignApp, identity: (u64, u64), from: &RowKey, to: &str) {
    let to = to.trim();
    if to.is_empty() || to == from.name() {
        return;
    }
    let (group, name) = match from {
        RowKey::Swatch { group, name } => (group, name),
        RowKey::Group(name) => {
            if let Err(e) = groups::rename(app, name, to) {
                app.status_announced(e);
            }
            return;
        }
        RowKey::MixedGroup(_) => return,
    };
    if identity == defaults::NO_DOCUMENT {
        return defaults::rename(app, name, to);
    }
    match app.run("swatch.options", json!({"name": name, "to": to})) {
        // A selected row stays selected under its new name.
        Ok(r) => {
            let to = r.get("name").and_then(serde_json::Value::as_str).unwrap_or(to).to_owned();
            app.ui.lists.swatches.of(identity).rename(from, RowKey::Swatch { group: group.clone(), name: to });
        }
        Err(e) => app.status_announced(e),
    }
}

/// What stands in the header's place with no document open. Its height.
fn no_document(app: &DesignApp, ui: &mut Ui) -> f32 {
    let text = tr(&app.ui.language, "No document is open: these swatches are used by new documents.").to_owned();
    Text::new(text).role(TypeRole::Caption).shade(Shade::Muted).sizing(Sizing::FillWidth).show(ui).rect.height()
}

/// The top row, as InDesign's: the Fill and Stroke boxes, Formatting Affects
/// Container / Text, and the tint of the colour in front. Its height.
fn header(app: &mut DesignApp, ui: &mut Ui, target: Option<&(String, f32, String, f32)>) -> f32 {
    let lang = app.ui.language.clone();
    let stroke_front = app.ui.stroke_front;
    // With nothing selected InDesign's field reads 100.
    // A tint that differs between the selected cells (NaN) leaves the field empty.
    let tint = target
        .map_or(Some(100.0), |(_, ft, _, st)| Some((f64::from(if stroke_front { *st } else { *ft }) * 100.0).round()).filter(|t| t.is_finite()));
    let proxy = FillStrokeProxy::new(app, egui::Id::unique("swatches-proxy"));
    let shown = Row::new().id_salt("swatches-header").show(ui, |ui, _| {
        let boxes = proxy.show(ui);
        let affects = crate::panels::affect_buttons(app, ui, "swatches-affects");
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
        (boxes, affects, tinted)
    });
    let height = shown.output.rect.height();
    let Some((boxes, affects, tinted)) = shown.inner else { return height };
    boxes.run(app);
    if let Some(on) = affects {
        let _ = app.run("app.formattingAffectsText", json!({"on": on}));
    }
    if let Some(v) = tinted.filter(|v| v.is_finite()) {
        let _ = set_tint(app, v);
    }
    height
}
