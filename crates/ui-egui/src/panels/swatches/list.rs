//! The Swatches panel: the header, the swatch list as rows or as a grid of chips with its row menus, and the footer
//! under it.

use craft_behavior::EditEvent;
use craft_ui_widgets::contract::{
    ActivateOn, Bind, CollectionEvent, CollectionResponse, DropAt, DropKind, DropPlace, ListDrag, Props as _, ReorderKeys, ReorderRule, RowHeight,
    Scroll, SelectMode, Show as _, ShowCollection as _, ShowContainer as _, Sizing,
};
use craft_ui_widgets::display::{Divider, Shade, Text};
use craft_ui_widgets::layout_components::{Row, Stack};
use craft_ui_widgets::list::{List, ListRow, RowEvent, ThumbAspect, ThumbPoints, ThumbSize};
use craft_ui_widgets::menu::Menu;
use craft_ui_widgets::primitives::{ContentPainterCx, IconSpec};
use craft_ui_widgets::runtime::env::{Env, UnitKind};
use craft_ui_widgets::runtime::{focus, pointer};
use craft_ui_widgets::style::TypeRole;
use craft_ui_widgets::text::NumberField;
use craft_ui_widgets::tile_grid::{CaptionPlace, GridEvent, Tile, TileGrid, TilePartEvent};
use designcraft_doc::Document;
use egui::{Rect, Ui, Vec2};
use serde_json::json;

use super::defaults;
use super::marks::{FOLDER, paint_corner, row_label, with_marks};
use super::menu::{self, Act, MenuCx, PanelState, SWATCH_ROW_MENU};
use super::rows::{self, RowKey, RowKind, Rows, SwatchRow, group_open, set_group_open, swatch_names};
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
/// line of an armed gradient stop and the footer.
///
/// The pinned footer is adapted from AlPaka1234's (storytold/designcraft#4706).
pub fn show(app: &mut DesignApp, ui: &mut Ui) {
    let (doc, identity) = defaults::shown(app);
    let target = crate::panels::color_target_or_defaults(app);
    let list_id = ui.scope_id().with(("swatches-list", identity, app.ui.swatches_view.size.chips_only()));
    // A flyout measures its content, so there the list asks for the height of all its rows. In a panel too short for the
    // header, the footer and a row, the whole panel scrolls and the footer can still be reached.
    let measuring = ui.is_sizing_pass() || craft_ui_widgets::runtime::measure::active(ui.ctx());
    let tokens = Env::of(ui).tokens.clone();
    let gaps = 3.0 * tokens.space.gap.row;
    let chrome_id = ui.scope_id().with("swatches-chrome-height");
    let chrome = ui.data(|d| d.get_temp::<f32>(chrome_id)).unwrap_or(2.0 * tokens.size.control.md + gaps);
    let short = !measuring && ui.available_height().is_finite() && ui.available_height() < chrome + tokens.size.row.tree;
    let stack = Stack::new().id_salt(("swatches-panel", identity));
    let stack = if measuring {
        stack.fill_width()
    } else if short {
        stack.fill_width().scroll(Scroll::vertical())
    } else {
        stack.fill()
    };
    let shown = stack.show(ui, |ui, cx| {
        let ctx = ui.ctx().clone();
        // Escape stops select-by-name first.
        let armed = gradient_stop::armed(app).is_some() && !crate::list_select::naming(&ctx);
        // The list clears its picks on an Escape, so the panel takes it ahead of the list.
        if armed && focus::has(&ctx, list_id) && cx.take_cancel() {
            super::footer::disarm(app, &ctx, list_id);
        }
        let (acts, focused) = focus::focus_in_run(&ctx, || {
            let header = if identity == defaults::NO_DOCUMENT { no_document(app, ui) } else { header(app, ui, target.as_ref()) };
            // After the header: a click there on the Fill or Stroke box brings it to the front.
            let front = target.as_ref().map(|(fill, _, stroke, _)| if app.ui.stroke_front { stroke } else { fill });
            let mut acts = list(app, ui, &doc, identity, list_id, front.map(String::as_str), measuring || short);
            let divider = Divider::horizontal().show(ui).rect.height();
            let mut state = panel_state(app, &doc, identity, front.map(String::as_str));
            let tint = target.as_ref().map(|(_, fill, _, stroke)| if app.ui.stroke_front { *stroke } else { *fill });
            state.front_tinted = tint.is_some_and(|t| t < FULL_TINT) && matches!(state.names.as_slice(), [one] if front == Some(one));
            let stop_line = super::footer::armed_stop(app, ui, list_id).map_or(0.0, |height| height + tokens.space.gap.row);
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

/// What the footer and the panel menu act on: the selected swatches. Swatch Options opens the one picked last, else the
/// swatch in front.
fn panel_state(app: &mut DesignApp, doc: &Document, identity: DocKey, front: Option<&str>) -> PanelState {
    let keys = app.ui.lists.swatches.of(identity).keys();
    let names = swatch_names(keys);
    let mixed = !names.is_empty() && keys.iter().any(|key| key.swatch().is_none());
    let listed = front.filter(|name| doc.swatch(name).is_some_and(|w| !w.hidden)).map(str::to_owned);
    let options = names.last().cloned().or(listed);
    PanelState::new(&doc.swatches, names, mixed, options, identity == defaults::NO_DOCUMENT)
}

/// Whether a colour drag is a paint the list of `identity` may add: any but its own rows, which move by its reorder.
fn takes_paint(identity: DocKey) -> impl Fn(&ColorDrag, &DropAt<RowKey>) -> bool {
    move |drag, _| drag.rows_of(identity).is_none()
}

/// The swatch list in the display size chosen, `natural` as tall as its rows, else filling its room and scrolling. What
/// its rows and their menus ask for.
fn list(app: &mut DesignApp, ui: &mut Ui, doc: &Document, identity: DocKey, list_id: egui::Id, front: Option<&str>, natural: bool) -> Vec<Act> {
    let lang = app.ui.language.clone();
    let view = app.ui.swatches_view;
    let ctx = ui.ctx().clone();
    let rows = rows::rows(&doc.swatches, &doc.color_groups, view.filter, &|group| group_open(&ctx, group));
    let mut names = NameSelect::load(&ctx, list_id, &lang);
    // The list's area in the last pass: an Alt+Cmd press there arms select-by-name before the list sees it.
    let area = ui.data(|d| d.get_temp::<Rect>(area_id(list_id))).unwrap_or(Rect::NOTHING);
    let held = names.before(ui, area, list_id);
    let armed = gradient_stop::armed(app).is_some();
    let picked = app.ui.lists.swatches.of(identity);
    let before = picked.bound().clone();
    let frame = Frame { doc, identity, list_id, lang: &lang, current: front.and_then(|name| rows.of_swatch(name)), natural };
    let selection = Bind::bound(picked.bound());
    if view.size.chips_only() {
        let out = grid(ui, &frame, &rows, &names, view.size, selection);
        after(app, ui, &frame, &rows, out, (names, held, before), false)
    } else {
        let out = tree(ui, &frame, &rows, &names, view.size, selection, !armed && !before.items.is_empty());
        after(app, ui, &frame, &rows, out, (names, held, before), true)
    }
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
    /// The row of the swatch in front.
    current: Option<RowKey>,
    natural: bool,
}

type Selection = craft_behavior::Selection<RowKey>;

/// The rows with names: a tree of swatches and colour groups.
fn tree(
    ui: &mut Ui,
    frame: &Frame<'_>,
    rows: &Rows,
    names: &NameSelect,
    size: SwatchSize,
    selection: Bind<'_, Selection>,
    slow_rename: bool,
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
    list.rename(true)
        // With nothing picked the row in front shows as current only: its first click applies it, and a slow click on
        // a swatch the user has picked renames it. While a gradient stop is armed, a second click colours another stop.
        .slow_click_rename(slow_rename)
        .can_rename(|key: &RowKey| key.swatch().and_then(|name| doc.swatch(name)).is_some_and(|sw| !sw.locked))
        .current(frame.current.clone())
        .drag_payload(move |drag: &ListDrag<RowKey>| rows_drag(identity, drag))
        .reorder(ReorderRule::new().into_groups().keys(ReorderKeys::AltArrows))
        .can_drag(|key: &RowKey| key.swatch().is_some())
        .accepts(|drag: &ListDrag<RowKey>, _: Option<&RowKey>, insert: usize| rows.takes(&drag.keys, insert))
        .takes_drop(DropKind::new::<ColorDrag>(DropPlace::Onto, takes_paint(identity)))
        .takes_drop(DropKind::new::<ColorDrag>(DropPlace::Between, takes_paint(identity)))
        .selection(selection)
        .show_items(ui, rows, &mut |_, icx| {
            let Some(data) = rows.get(icx.at) else { return ListRow::spacer() };
            let row = ListRow::new(data.key.name().to_owned()).depth(data.key.depth()).state(icx.row.clone());
            match &data.kind {
                RowKind::Swatch(swatch) => {
                    let (color, gradient) = swatch.chip;
                    let row = row.accessible_name(row_label(lang, data.key.name(), swatch.marks));
                    let row = row.lead_painter(move |cx: &ContentPainterCx<'_>, slot: Rect| {
                        let well = Rect::from_center_size(slot.center(), Vec2::splat(slot.width().min(slot.height()).min(most)));
                        crate::widgets::paint_chip(&cx.painter, well, color, gradient);
                    });
                    let percent = &swatch.percent;
                    let row = if percent.is_empty() { row } else { row.trailing_named(percent.clone(), percent.clone()) };
                    with_marks(row, lang, swatch.marks)
                }
                RowKind::Group { open } => row.group(*open).icon(IconSpec::glyph(&FOLDER)),
            }
        })
}

/// The chips without names: a grid of tiles under a header row per colour group.
fn grid(
    ui: &mut Ui,
    frame: &Frame<'_>,
    rows: &Rows,
    names: &NameSelect,
    size: SwatchSize,
    selection: Bind<'_, Selection>,
) -> CollectionResponse<RowKey, TilePartEvent> {
    let (identity, lang) = (frame.identity, frame.lang);
    let t = Tokens::get(ui.ctx());
    let side = if size == SwatchSize::LargeSwatch { t.swatch_chip_large } else { t.swatch_chip_small };
    let (tiles, groups) = (rows.tiles(), rows.tile_groups());
    let grid = TileGrid::<RowKey>::new(tr(lang, "Swatches").to_owned())
        .id(frame.list_id)
        .select(SelectMode::Multi)
        .arrows_select(true)
        .type_ahead(names.armed())
        .activate(ActivateOn::Click)
        .caption(CaptionPlace::None)
        .thumb_size(ThumbSize::Custom(ThumbPoints::new(u16::from(side))))
        .groups(&groups)
        .collapsible();
    let grid = if frame.natural { grid.natural_height(true).sizing(Sizing::FillWidth) } else { grid.sizing(Sizing::Fill) };
    let out = grid
        .current(frame.current.clone())
        .drag_payload(move |drag: &ListDrag<RowKey>| rows_drag(identity, drag))
        .reorder(ReorderRule::new().keys(ReorderKeys::AltArrows))
        .accepts(|drag: &ListDrag<RowKey>, _: Option<&RowKey>, insert: usize| rows.takes(&drag.keys, insert))
        .takes_drop(DropKind::new::<ColorDrag>(DropPlace::Onto, takes_paint(identity)))
        .takes_drop(DropKind::new::<ColorDrag>(DropPlace::Between, takes_paint(identity)))
        .selection(selection)
        .show_items(ui, &tiles, &mut |key, _| match tiles.of(key) {
            Some((key, swatch)) => tile(lang, key.name(), swatch),
            None => Tile::new(key.name().to_owned()),
        });
    let group = |at: usize| groups.get(at).map(|group| (group.key.name(), group.open));
    for event in &out.events {
        match event {
            GridEvent::GroupOpen { group: at, open } => {
                if let Some((name, _)) = group(*at) {
                    set_group_open(ui.ctx(), name, *open);
                }
            }
            // As a click on a folder row; Shift and Cmd clicks only select.
            GridEvent::GroupPicked { group: at, mods, .. } if !mods.shift && !mods.cmd => {
                if let Some((name, open)) = group(*at) {
                    set_group_open(ui.ctx(), name, !open);
                }
            }
            _ => {}
        }
    }
    out.response
}

/// The tile of the swatch `name`, which its tooltip names with its type and mode.
fn tile<'t>(lang: &str, name: &str, swatch: &SwatchRow) -> Tile<'t> {
    let ((color, gradient), corner) = (swatch.chip, swatch.corner);
    let label = row_label(lang, name, swatch.marks);
    let tip = if swatch.percent.is_empty() { label.clone() } else { format!("{label}, {}", swatch.percent) };
    let tile =
        Tile::new(name.to_owned()).accessible_name(label).tooltip(tip).thumb(ThumbAspect::new(1, 1), move |cx: &ContentPainterCx<'_>, chip| {
            crate::widgets::paint_chip(&cx.painter, chip, color, gradient);
            if let Some(mark) = corner {
                paint_corner(&cx.painter, chip, mark);
            }
        });
    if swatch.percent.is_empty() { tile } else { tile.description(swatch.percent.clone()) }
}

/// What a drag of the list's rows gives other targets.
fn rows_drag(identity: DocKey, drag: &ListDrag<RowKey>) -> Option<ColorDrag> {
    drag.grabbed.swatch().map(|held| ColorDrag::rows(identity, held, swatch_names(&drag.keys)))
}

/// After the list or grid is shown: settles the selection, reads the pass's events (`tree`: the list's, whose moves say
/// which group they land in) and shows the row's menu. What they ask for.
fn after<E>(
    app: &mut DesignApp,
    ui: &mut Ui,
    frame: &Frame<'_>,
    rows: &Rows,
    mut out: CollectionResponse<RowKey, E>,
    (mut names, held, before): (NameSelect, bool, Selection),
    tree: bool,
) -> Vec<Act> {
    let (identity, list_id) = (frame.identity, frame.list_id);
    ui.data_mut(|d| d.insert_temp(area_id(list_id), out.response.rect));
    names.after(ui, held, before, app.ui.lists.swatches.of(identity).bound(), &mut out.events);
    rows::settle(app);
    let mut acts = Vec::new();
    let mut renames = Vec::new();
    for event in out.events {
        match event {
            CollectionEvent::Activate(key) => acts.extend(activated(app, ui, frame, &key, out.activation_clicks)),
            CollectionEvent::Open(change) => {
                if let RowKey::Group(name) = &change.key {
                    set_group_open(ui.ctx(), name, change.open);
                }
                for group in frame.doc.color_groups.iter().filter(|_| change.all) {
                    set_group_open(ui.ctx(), &group.name, change.open);
                }
            }
            CollectionEvent::Rename(EditEvent::Commit { after, .. }) => renames.push(after),
            CollectionEvent::Reorder(EditEvent::Set { after, .. } | EditEvent::Commit { after, .. }) => {
                let to = rows.landing(&frame.doc.color_groups, &after, tree);
                acts.push(Act::Move { keys: after.keys, to });
            }
            CollectionEvent::Dropped { payload, .. } => {
                if let Some(drag) = payload.get::<ColorDrag>() {
                    add_to_swatches(app, drag);
                }
            }
            _ => {}
        }
    }
    commit_renames(app, ui, frame, renames.into_iter().map(|rename| (rename.key, rename.name)));
    acts.extend(row_menu(app, ui, frame, &out.response, out.menu.map(|request| request.key)));
    if acts.iter().any(|act| matches!(act, Act::SelectByName)) {
        names.arm(ui.ctx(), list_id);
    }
    names.keep(ui.ctx());
    acts
}

/// A click on the row `key`, its `clicks`th in a row, or Enter on it (0). A plain click or Enter applies a swatch and
/// folds a group; Shift and Cmd clicks only select. While a gradient stop is armed, and with Alt always, the swatch goes
/// to the selected stop instead. With Cmd+Shift+Alt a click selects its swatch alone, and a double click opens its
/// options, without applying it.
fn activated(app: &mut DesignApp, ui: &Ui, frame: &Frame<'_>, key: &RowKey, clicks: u8) -> Option<Act> {
    if frame.identity == defaults::NO_DOCUMENT {
        // Nothing to apply a default swatch to: a double click opens its options.
        return key.swatch().filter(|_| clicks >= 2).map(|name| Act::Run("app.swatchOptionsDialog", json!({ "name": name })));
    }
    let options_only = style_gesture(ui.ctx()) == Some(StyleGesture::OptionsOnly);
    let applying = applies(ui.ctx());
    match key {
        RowKey::Group(name) if applying => {
            // A double click's first click folded the group: it stays as it was.
            if clicks >= 2 {
                return Some(Act::Run("app.colorGroupOptionsDialog", json!({ "name": name })));
            }
            set_group_open(ui.ctx(), name, !group_open(ui.ctx(), name));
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
    let open = |key: &RowKey| key.swatch().and_then(|name| frame.doc.swatch(name)).is_some_and(|sw| !sw.locked && !sw.hidden);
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

/// The menu of the row `key`, or with none that of the list's empty part (Select by Name only). A swatch's items take
/// every selected swatch when the row is selected, else the row's.
fn row_menu(app: &DesignApp, ui: &mut Ui, frame: &Frame<'_>, list: &egui::Response, key: Option<RowKey>) -> Option<Act> {
    let picked = &app.ui.lists.swatches;
    let state = key.as_ref().and_then(|key| {
        let name = key.swatch()?.to_owned();
        let mixed = picked.contains(key) && picked.keys().iter().any(|key| key.swatch().is_none());
        Some(PanelState::new(
            &frame.doc.swatches,
            swatch_names(&picked.targets(key, |key| Some(key.clone()))),
            mixed,
            Some(name),
            frame.identity == defaults::NO_DOCUMENT,
        ))
    });
    let others = app.session.documents().iter().filter(|st| (st.uid, st.identity_epoch) != frame.identity);
    let documents: Vec<(DocKey, String)> = others.map(|st| ((st.uid, st.identity_epoch), st.title())).collect();
    let (lang, groups) = (frame.lang, frame.doc.color_groups.as_slice());
    let cx = MenuCx { lang, view: app.ui.swatches_view, groups, identity: frame.identity, documents: &documents };
    let menu = Menu::context(tr(lang, "Swatches").to_owned(), list).id(frame.list_id.with("row-menu"));
    let shown = menu.show(ui, |ui, _| match (&key, &state) {
        (Some(RowKey::Group(name)), _) => menu::group_menu(ui, lang, name),
        (_, Some(state)) => menu::draw(ui, &cx, state, SWATCH_ROW_MENU),
        _ => menu::select_by_name(ui, lang),
    });
    shown.inner.flatten()
}

/// A rename in place committed `to` for the swatch row `from`: blank or unchanged text renames nothing; a refusal (a
/// name in use) goes to the status bar.
fn rename(app: &mut DesignApp, identity: (u64, u64), from: &RowKey, to: &str) {
    let RowKey::Swatch { group, name } = from else { return };
    let to = to.trim();
    if to.is_empty() || to == name.as_str() {
        return;
    }
    if identity == defaults::NO_DOCUMENT {
        return defaults::rename(app, name, to);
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
