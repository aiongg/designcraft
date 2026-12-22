//! The Links panel's list: a table with a row per link, the placements of a repeated graphic in a group, and the summary
//! line under it.

use std::sync::Arc;

use craft_behavior::{ColumnWidth, IconId, Selection};
use craft_theme::variant::Tone;
use craft_ui_widgets::buttons::Button;
use craft_ui_widgets::contract::{
    Bind, CollectionEvent, ColumnEvent, ColumnSpec, Politeness, Props as _, Show as _, ShowCollection as _, ShowContainer as _, Sizing, announce,
};
use craft_ui_widgets::display::{Badge, Divider, Icon, Shade, Spinner, Text};
use craft_ui_widgets::list::{CellStatus, ListRow, RowEvent, ThumbAspect, ThumbPoints, ThumbSize};
use craft_ui_widgets::menu::{Menu, MenuItem};
use craft_ui_widgets::primitives::IconSpec;
use craft_ui_widgets::runtime::focus;
use craft_ui_widgets::style::{DataColor, TypeRole, Variant};
use craft_ui_widgets::table::Table;
use designcraft_doc::Document;
use egui::{Color32, Rect, pos2};
use serde_json::{Value, json};

use super::columns::{self, Column, next_sort};
use super::menu::{self, Actions, Run};
use super::rows::{Line, LinkStatus, Model};
use super::{LinkKey, RowSize, footer, info, link_rows, navigate, proxy_thumb};
use crate::DesignApp;
use crate::i18n::{tr, tr_context};
use crate::list_select::{DocKey, NameSelect, SELECT_BY_NAME, applies, multi_table};

/// The room between a row's edges and its thumbnail, top and bottom together.
const THUMB_PAD: f32 = 4.0;
/// The least width of the Name column.
const NAME_MIN: f32 = 90.0;

/// The panel under its keyboard handling: the linked stories, the list, its summary, the footer and the Link Info. `room`
/// is the height of the panel.
pub(super) fn links_body(app: &mut DesignApp, ui: &mut egui::Ui, room: f32) {
    let lang = app.ui.language.clone();
    linked_stories(app, ui, &lang);
    let listed = link_rows(app, ui);
    let doc = app.session.active().map(|st| (st.uid, st.identity_epoch));
    let (Some((values, unavailable)), Some(doc)) = (listed, doc) else {
        summary(ui, None, &Model::default(), &lang);
        return;
    };
    if unavailable && !values.is_empty() {
        Text::new(tr(&lang, "Link status is unavailable.").to_owned()).role(TypeRole::Caption).shade(Shade::Muted).show(ui);
    }
    let view = app.ui.links_views.of(doc);
    view.listed = Arc::clone(&values);
    let model = Model::new(&values, view.sort.as_ref(), &lang);
    keep_selection(app, doc, &model);
    if model.rows.is_empty() {
        summary(ui, Some(doc), &model, &lang);
        return;
    }
    let from_list = list(app, ui, doc, &values, &model);
    summary(ui, Some(doc), &model, &lang);
    ui.add_space(6.0);
    let lead = app.ui.lists.links.of(doc).lead().copied();
    let actions = Actions::of(app, Some(doc), &values, &model);
    let from_footer = footer::show(ui, doc, lead, &actions);
    info::section(app, ui, doc, &model, &values, room);
    if let Some(run) = from_list.or(from_footer) {
        menu::run(app, run);
    }
}

/// The stories placed with Place and Link, each with its Update while its parent has changed.
fn linked_stories(app: &mut DesignApp, ui: &mut egui::Ui, lang: &str) {
    let stories = app.session.execute("story.links", &json!({})).ok().and_then(|v| v.as_array().cloned()).unwrap_or_default();
    if stories.is_empty() {
        return;
    }
    Text::new(tr(lang, "Linked Stories").to_owned()).role(TypeRole::BodyStrong).show(ui);
    for l in &stories {
        ui.horizontal(|ui| {
            let label =
                tr(lang, "Story {story} ← story {parent}").replace("{story}", &l["story"].to_string()).replace("{parent}", &l["parent"].to_string());
            Text::new(label).show(ui);
            if l["outOfDate"].as_bool().unwrap_or(false) {
                Badge::new(tr(lang, "⚠ out of date").to_owned()).variant(Variant::look(craft_theme::Emphasis::Soft, Tone::Warn)).show(ui);
                // The document and the story are in the id: a held press can't end on another story's button.
                let id = ui.make_persistent_id(("links_linked_story", app.session.active().map(|st| st.uid), l["story"].as_u64()));
                if Button::new(tr(lang, "Update").to_owned()).id(id).show(ui).clicked() {
                    let _ = app.run("story.updateLink", json!({"story": l["story"]}));
                }
            }
        });
    }
    Divider::horizontal().show(ui);
}

/// Drops the selected rows the list no longer has. A placement whose group is down to one row is selected as that row.
fn keep_selection(app: &mut DesignApp, doc: DocKey, model: &Model) {
    let picked = app.ui.lists.links.of(doc);
    for key in picked.keys().to_vec() {
        if let Some(now) = model.current(key).filter(|now| *now != key)
            && !picked.contains(&now)
        {
            picked.rename(&key, now);
        }
    }
    picked.settle(|key| model.knows(*key));
}

fn column_specs(lang: &str) -> Vec<ColumnSpec> {
    let spec = |column: Column| {
        // "Type" and "Size" name other things elsewhere in the app: the context tells the translations apart.
        let title = tr_context(lang, column.title(), "links").to_owned();
        let width = if column == Column::Name { ColumnWidth::fill_at_least(1.0, NAME_MIN) } else { ColumnWidth::Content };
        let mut spec = ColumnSpec::new(column.key(), title, width).sortable().resizable().movable();
        if column != Column::Name {
            spec = spec.hideable().at_most(0.5);
        }
        if matches!(column, Column::ActualPpi | Column::EffectivePpi | Column::Size) {
            spec = spec.numeric();
        }
        if column.starts_descending() { spec.first_descending() } else { spec }
    };
    Column::ALL.into_iter().map(spec).collect()
}

/// The most rows the list shows before it scrolls: about the same height at every row size.
fn rows_shown(size: RowSize) -> u16 {
    match size {
        RowSize::Small => 14,
        RowSize::Regular => 10,
        RowSize::Large => 7,
    }
}

/// What the cells of a row are drawn from beside the row itself.
struct Look<'a> {
    ctx: egui::Context,
    uid: u64,
    doc: Arc<Document>,
    lang: &'a str,
    size: RowSize,
    thumbnails: bool,
    /// The ink of an icon on a selected row.
    selected_ink: Color32,
}

/// Shows the list and applies what the user did in it. Returns what a row's menu runs, or Go To Link for the row a double
/// click or Enter activated.
fn list(app: &mut DesignApp, ui: &mut egui::Ui, doc: DocKey, values: &[Value], model: &Model) -> Option<Run> {
    let lang = app.ui.language.clone();
    let reveal = navigate::follow(app, ui.ctx(), doc, model);
    let look = Look {
        ctx: ui.ctx().clone(),
        uid: doc.0,
        doc: Arc::clone(&app.session.active()?.doc),
        lang: &lang,
        size: app.ui.links_row_size,
        thumbnails: app.ui.links_thumb_name,
        selected_ink: crate::theme::Tokens::get(ui.ctx()).on_row_selected,
    };
    let view = app.ui.links_views.of(doc);
    let sort = view.sort.clone();
    let lines = model.lines(&view.open, look.size.height());
    let saved = columns::layout(app.ui.links_columns.as_ref());
    let mut arranged = saved.clone();
    let list_id = egui::Id::unique(("links_list", doc));
    let mut names = NameSelect::load(ui.ctx(), list_id, &lang);
    // The list's area in the last pass: an Alt+Cmd press there arms select-by-name before the list sees it.
    let area_id = list_id.with("area");
    let area = ui.data(|d| d.get_temp::<Rect>(area_id)).unwrap_or(Rect::NOTHING);
    let held = names.before(ui, area, list_id);
    let mut selection: Selection<LinkKey> = app.ui.lists.links.of(doc).bound().clone();
    let before = selection.clone();
    let mut table = multi_table(Table::<LinkKey>::new(tr(&lang, "Links").to_owned(), column_specs(&lang)), &names)
        .id(list_id)
        .tree(true)
        .max_rows(rows_shown(look.size))
        .sizing(Sizing::FillWidth)
        .sort(sort)
        .column_layout(Bind::bound(&mut arranged))
        .selection(Bind::bound(&mut selection));
    if let Some(key) = reveal {
        table = table.reveal(key);
    }
    let mut out = table.show_items(ui, &lines, &mut |_, icx| match lines.get(icx.at) {
        Some(line) => row(line, &look, icx.row.selected).cells(icx.cells()).state(icx.row.clone()),
        None => ListRow::spacer(),
    });
    ui.data_mut(|d| d.insert_temp(area_id, out.response.rect));
    // The list scrolls its own rows; the panel around it brings the row into view too.
    if let Some(row) = reveal.and_then(|key| out.shown.iter().find(|row| row.key == key)) {
        ui.scroll_to_rect(row.rect, None);
    }
    names.after(ui, held, before, &mut selection, &mut out.events);
    if arranged != saved {
        app.ui.links_columns = Some(arranged);
    }
    let picked = app.ui.lists.links.of(doc);
    *picked.bound() = selection;
    picked.settle(|key| model.knows(*key));
    // The row menu opens for a row's request alone: the header's columns have a menu of their own.
    let menu_id = list_id.with("row-menu");
    let mut open = ui.data(|d| d.get_temp::<bool>(menu_id)).unwrap_or_default();
    for event in &out.events {
        if let CollectionEvent::ContextMenu(request) = event {
            let picked = app.ui.lists.links.of(doc);
            if !picked.contains(&request.key) {
                picked.set(vec![request.key]);
            }
            open = true;
        }
    }
    let activated = apply(app, doc, model, std::mem::take(&mut out.events)).filter(|_| applies(ui.ctx())).map(Run::GoTo);
    let parts = Actions::of(app, Some(doc), values, model).row_menu();
    let row_menu = Menu::context(tr(&lang, "Links").to_owned(), &out.response).id(menu_id.with("menu")).open(Bind::bound(&mut open));
    let shown = row_menu.show(ui, |ui, _| {
        let chosen = menu::show(ui, &parts);
        Divider::horizontal().show(ui);
        let by_name = MenuItem::new(tr(&lang, SELECT_BY_NAME).to_owned()).id_salt(SELECT_BY_NAME).show(ui).ran;
        (chosen, by_name)
    });
    ui.data_mut(|d| d.insert_temp(menu_id, open));
    let (chosen, by_name) = shown.inner.unwrap_or_default();
    if by_name {
        names.arm(ui.ctx(), list_id);
    }
    names.keep(ui.ctx());
    chosen.or(activated)
}

/// Applies what the list reported to the panel's view. Returns the activated row.
fn apply(app: &mut DesignApp, doc: DocKey, model: &Model, events: Vec<CollectionEvent<LinkKey, RowEvent>>) -> Option<LinkKey> {
    let mut activated = None;
    for event in events {
        match event {
            CollectionEvent::Activate(key) => activated = Some(key),
            CollectionEvent::Open(change) => {
                let open = &mut app.ui.links_views.of(doc).open;
                let mut rows: Vec<_> = model.find(change.key).into_iter().collect();
                while let Some(row) = rows.pop() {
                    if let LinkKey::Asset(asset) = row.key
                        && !row.children.is_empty()
                    {
                        if change.open {
                            open.insert(asset);
                        } else {
                            open.remove(&asset);
                        }
                    }
                    if change.all {
                        rows.extend(&row.children);
                    }
                }
            }
            CollectionEvent::Column(ColumnEvent::Sort { key, .. }) => {
                let view = app.ui.links_views.of(doc);
                view.sort = next_sort(view.sort.as_ref(), &key);
            }
            CollectionEvent::Column(ColumnEvent::Unsorted) => app.ui.links_views.of(doc).sort = None,
            // The header's own reset shows every column; the panel's default hides some.
            CollectionEvent::Column(ColumnEvent::Reset) => app.ui.links_columns = None,
            _ => {}
        }
    }
    activated
}

/// The row of `line`; the list adds its cells and state.
fn row<'r>(line: &Line<'_>, look: &Look<'_>, selected: bool) -> ListRow<'r> {
    let data = line.row;
    let mut row = ListRow::new(data.name.clone()).accessible_name(data.accessible.clone()).depth(line.depth);
    if !data.children.is_empty() {
        row = row.group(line.open);
    }
    let caption = data.caption(look.lang);
    if !caption.is_empty() {
        row = row.detail(caption).detail_after();
    }
    let tip = data.tip();
    if !tip.is_empty() {
        row = row.tooltip(tip);
    }
    if look.thumbnails {
        row = thumbnail(row, line, look);
    }
    // Every column but Name holds a cell on every row, so the name stands in its own column wherever that is.
    for column in Column::ALL {
        row = match column {
            Column::Name => row,
            Column::Status => status_cell(row, line, look, selected),
            Column::EffectivePpi if data.low_resolution() => {
                let text = data.cell(column, look.lang);
                let tip = format!("{text}\n{}", tr(look.lang, "Low resolution"));
                row.cell_status(column.key(), CellStatus::new(Tone::Warn, text).tip(tip))
            }
            _ => row.cell(column.key(), data.cell(column, look.lang)),
        };
    }
    row
}

/// The proxy before the name, or the icon of the kind of file without one.
fn thumbnail<'r>(row: ListRow<'r>, line: &Line<'_>, look: &Look<'_>) -> ListRow<'r> {
    let height = look.size.height();
    let size = ThumbSize::Custom(ThumbPoints::new(height as u16));
    let story = matches!(line.row.key, LinkKey::Story(_));
    let proxy = line.row.asset.and_then(|asset| proxy_thumb(&look.ctx, look.uid, &look.doc, asset.0, height - THUMB_PAD));
    match proxy {
        Some(texture) => row.thumb(size, move |cx, slot| {
            let picture = texture.size_vec2();
            let at = ThumbAspect::of_size(picture.x, picture.y).fit_in(slot);
            cx.picture(texture.id(), at, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), 0.0);
        }),
        None => row.thumb_inked(size, move |cx, slot, ink| {
            let icon = IconSpec::svg(IconId::new(if story { "text" } else { "image" }));
            cx.icon(slot.shrink(slot.width() * 0.15), &icon.color(ink));
            false
        }),
    }
}

/// The Status cell: an icon whose shape tells the state, none for a link that is up to date. The words are in the
/// cell's tooltip and in the row's name.
fn status_cell<'r>(row: ListRow<'r>, line: &Line<'_>, look: &Look<'_>, selected: bool) -> ListRow<'r> {
    let column = Column::Status.key();
    let row = row.cell(column.clone(), "");
    let Some((status, tip)) = &line.row.status else { return row };
    let row = row.cell_tip(column.clone(), tip.clone());
    let own = |name: &str| IconSpec::svg(crate::icons::id(name));
    let (icon, tone) = match status {
        LinkStatus::Ok => return row,
        LinkStatus::Checking => return row.cell_field(column, Spinner::new().id_salt(("links_checking", line.row.key)), |_| {}),
        LinkStatus::Modified => (IconSpec::svg(IconId::new("warning")), Tone::Warn),
        LinkStatus::Missing => (own("link-missing"), Tone::Bad),
        LinkStatus::TooLarge => (own("link-unchecked"), Tone::Warn),
        LinkStatus::Embedded | LinkStatus::Kept => (own("link-embedded"), Tone::Neutral),
    };
    let icon = if selected { icon.data_color(DataColor::new(look.selected_ink)) } else { icon };
    row.cell_field(column, Icon::new(icon).tone(tone).id_salt(("links_status", line.row.key)), |_| {})
}

/// The summary line last shown, and the document it was of.
type Counted = (DocKey, String);

/// The line under the list. A change of its counts while the list isn't focused is announced; the first line of a
/// document isn't, nor are counts still being found out.
fn summary(ui: &mut egui::Ui, doc: Option<DocKey>, model: &Model, lang: &str) {
    let text = model.summary(lang);
    let role = if model.rows.is_empty() { TypeRole::Body } else { TypeRole::Caption };
    Text::new(text.clone()).role(role).shade(Shade::Muted).show(ui);
    let Some(doc) = doc.filter(|_| !model.checking()) else { return };
    let memory = egui::Id::unique("links_summary");
    let last = ui.data(|d| d.get_temp::<Counted>(memory));
    let changed = last.as_ref().is_some_and(|(of, line)| *of == doc && *line != text);
    if changed && !focus::has(ui.ctx(), egui::Id::unique(("links_list", doc))) {
        announce(ui.ctx(), text.clone(), Politeness::Polite);
    }
    if last.is_none_or(|(of, line)| of != doc || line != text) {
        ui.data_mut(|d| d.insert_temp::<Counted>(memory, (doc, text)));
    }
}
