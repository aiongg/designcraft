//! The Links panel's list: a table with a row per link and the placements of a repeated graphic in a group.

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;

use craft_behavior::{ColumnWidth, IconId, Selection};
use craft_theme::variant::Tone;
use craft_ui_widgets::buttons::Link;
use craft_ui_widgets::contract::{
    Bind, CollectionEvent, ColumnEvent, ColumnSpec, Lazy, Props as _, Show as _, ShowCollection as _, ShowContainer as _, Sizing,
};
use craft_ui_widgets::display::{Divider, Icon, Shade, Spinner, Text};
use craft_ui_widgets::list::{CellStatus, ListRow, RowEvent, ThumbAspect, ThumbPoints, ThumbSize};
use craft_ui_widgets::menu::{Menu, MenuItem};
use craft_ui_widgets::primitives::IconSpec;
use craft_ui_widgets::runtime::measure;
use craft_ui_widgets::style::{DataColor, TypeRole};
use craft_ui_widgets::table::Table;
use designcraft_doc::Document;
use egui::{Color32, Rect, pos2};

use super::columns::{self, Column, next_sort};
use super::menu::{self, Actions, Run};
use super::pass::{self, Draft, Listed, Outcome, Pass};
use super::rows::{Line, LinkStatus, Model, Setup};
use super::{LinkKey, RowSize, footer, info, proxy_thumb};
use crate::DesignApp;
use crate::i18n::{tr, tr_context};
use crate::list_select::{SELECT_BY_NAME, applies, multi_table};

/// The room between a row's edges and its thumbnail, top and bottom together.
const THUMB_PAD: f32 = 4.0;
/// The least width of the Name column.
const NAME_MIN: f32 = 90.0;

/// The panel under its keyboard handling: the list, the footer and the Link Info. `room`
/// is the height of the panel. It runs to be measured and to be shown, so it has no effect of its own: what it changes
/// or asks for is in what it returns.
pub(super) fn links_body(app: &DesignApp, pass: &Pass, ui: &mut egui::Ui, room: f32) -> Outcome {
    let lang = pass.lang.as_str();
    let nothing_placed = |ui: &mut egui::Ui| {
        Text::new(pass.summary.clone()).role(TypeRole::Body).shade(Shade::Muted).show(ui);
    };
    let Some(listed) = &pass.listed else {
        nothing_placed(ui);
        return Outcome { draft: None };
    };
    let model = &*listed.model;
    let mut draft = listed.draft.clone();
    if listed.unavailable && !model.values().is_empty() {
        Text::new(tr(lang, "Link status is unavailable.").to_owned()).role(TypeRole::Caption).shade(Shade::Muted).show(ui);
    }
    if model.rows.is_empty() {
        nothing_placed(ui);
        return Outcome { draft: Some(draft) };
    }
    let (from_list, actions, beside) = list(app, ui, listed, &mut draft, lang);
    ui.add_space(6.0);
    let picked = draft.picked.of(listed.doc);
    let from_footer = footer::show(ui, listed.doc, picked.lead().copied(), &actions);
    if let Some(key) = info::section(app, ui, listed, picked, beside, room, lang) {
        picked.set(vec![key]);
        draft.view.step = Some(key);
    }
    draft.run = from_list.or(from_footer);
    Outcome { draft: Some(draft) }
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
        // The title stays the header's name, its tooltip and its line in the header menu.
        match column {
            Column::Status => spec = spec.header_icon(IconId::new("warning")),
            Column::Page => spec = spec.header_icon(crate::icons::id("page")),
            _ => {}
        }
        spec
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
    /// The list is only measured.
    measuring: bool,
    /// The ink of an icon on a selected row.
    selected_ink: Color32,
}

/// Shows the list and takes what the user did in it into `draft`. Returns what a row's menu or a double click on a row
/// runs, or Go To Link for the row Enter or its page number activated, the actions of the rows selected after it, and the
/// rows beside the one Link Info shows.
fn list<'m>(
    app: &DesignApp,
    ui: &mut egui::Ui,
    listed: &'m Listed,
    draft: &mut Draft,
    lang: &str,
) -> (Option<Run>, Actions<'m>, Option<info::Beside>) {
    let (doc, model) = (listed.doc, &*listed.model);
    let look = Look {
        ctx: ui.ctx().clone(),
        uid: doc.0,
        doc: Arc::clone(&listed.document),
        lang,
        size: app.ui.links_row_size,
        thumbnails: app.ui.links_thumb_name,
        measuring: pass::measuring(ui),
        selected_ink: crate::theme::Tokens::get(ui.ctx()).on_row_selected,
    };
    let saved = columns::layout(draft.columns.as_ref());
    let sort = draft.view.sort.as_ref().and_then(|sort| Some((Column::of(&sort.key)?.id(), sort.descending)));
    let setup = Setup { thumbnails: look.thumbnails, columns: columns::shown(&saved), sort, lang };
    let lines = model.lines(&draft.view.open, look.size.height()).shown_in(&setup);
    let mut arranged = saved.clone();
    let list_id = pass::list_id(doc);
    let mut names = listed.names.clone();
    let mut selection: Selection<LinkKey> = draft.picked.of(doc).bound().clone();
    let before = selection.clone();
    // The list scrolls its own rows and the panel around it scrolls to the list. The mark is there in every pass, since
    // the panel glides to where it last stood.
    Lazy::new("links_list_mark", 0.0).reveal(listed.show_list).mark(ui);
    let mut table = multi_table(Table::<LinkKey>::new(tr(lang, "Links").to_owned(), column_specs(lang)), &names)
        .id(list_id)
        .tree(true)
        .max_rows(rows_shown(look.size))
        .sizing(Sizing::FillWidth)
        .sort(draft.view.sort.clone())
        .column_layout(Bind::bound(&mut arranged))
        .selection(Bind::bound(&mut selection));
    if let Some(key) = listed.reveal {
        table = table.reveal(key);
    }
    let page_pressed: Rc<Cell<Option<LinkKey>>> = Rc::default();
    let mut out = table.show_items(ui, &lines, &mut |_, icx| match lines.get(icx.at) {
        Some(line) => row(line, &look, icx.row.selected, &page_pressed).cells(icx.cells()).state(icx.row.clone()),
        None => ListRow::spacer(),
    });
    draft.area = out.response.rect;
    names.after(ui, listed.held, before, &mut selection, &mut out.events);
    if arranged != saved {
        draft.columns = Some(arranged);
    }
    let picked = draft.picked.of(doc);
    *picked.bound() = selection;
    picked.settle(|key| model.knows(*key));
    // The press was the page number's own, so the list didn't select its row.
    let page_pressed = page_pressed.take();
    if let Some(key) = page_pressed.filter(|key| !picked.contains(key)) {
        picked.set(vec![key]);
    }
    // The row menu opens for a row's request alone: the header's columns have a menu of their own.
    for event in &out.events {
        if let CollectionEvent::ContextMenu(request) = event {
            if !picked.contains(&request.key) {
                picked.set(vec![request.key]);
            }
            draft.menu_open = true;
        }
    }
    let actions = Actions::of(app, picked.keys(), picked.lead().copied(), model);
    let beside = info::lead_of(picked).map(|lead| model.beside(&lines, lead));
    let activated = match take_events(draft, model, std::mem::take(&mut out.events)) {
        // A key has no clicks.
        Some(key) if out.activation_clicks > 0 => {
            let pointer = ui.ctx().pointer_interact_pos();
            let cells = out.shown.iter().filter(|row| row.key == key).flat_map(|row| &row.cells);
            let status = Column::Status.key();
            let on_status = cells.filter(|(column, _)| *column == status).any(|(_, rect)| pointer.is_some_and(|at| rect.contains(at)));
            double_click(app, model, key, on_status)
        }
        key => key.or(page_pressed).map(Run::GoTo),
    };
    let activated = activated.filter(|_| applies(ui.ctx()));
    // Made only once the menu is open.
    let mut parts = None;
    let row_menu =
        Menu::context(tr(lang, "Links").to_owned(), &out.response).id(pass::menu_memory(doc).with("menu")).open(Bind::bound(&mut draft.menu_open));
    let shown = row_menu.show(ui, |ui, _| {
        let chosen = menu::show(ui, parts.get_or_insert_with(|| actions.row_menu()));
        Divider::horizontal().show(ui);
        let by_name = MenuItem::new(tr(lang, SELECT_BY_NAME).to_owned()).id_salt(SELECT_BY_NAME).show(ui).ran;
        (chosen, by_name)
    });
    let (chosen, by_name) = shown.inner.unwrap_or_default();
    draft.name_a_row = by_name;
    (chosen.or(activated), actions, beside)
}

/// What a double click on the row `key` alone runs, whatever else was selected: on the Modified icon Update Link, which
/// asks first where the button does, and elsewhere showing or hiding Link Info.
fn double_click(app: &DesignApp, model: &Model, key: LinkKey, on_status: bool) -> Option<Run> {
    let actions = Actions::of(app, &[key], Some(key), model);
    let modified = || model.find(key).and_then(|row| row.status.as_ref()).is_some_and(|(status, _)| matches!(status, LinkStatus::Modified));
    let update = (on_status && modified()).then(|| actions.update().run.ok()).flatten();
    update.or_else(|| actions.info_disclosure().0.run.ok())
}

/// Takes what the list reported into the panel's view. Returns the activated row.
fn take_events(draft: &mut Draft, model: &Model, events: Vec<CollectionEvent<LinkKey, RowEvent>>) -> Option<LinkKey> {
    let mut activated = None;
    let view = &mut draft.view;
    for event in events {
        match event {
            CollectionEvent::Activate(key) => activated = Some(key),
            CollectionEvent::Open(change) => {
                let mut rows: Vec<_> = model.find(change.key).into_iter().collect();
                while let Some(row) = rows.pop() {
                    if !row.children.is_empty() {
                        if change.open {
                            view.open.insert(row.key);
                        } else {
                            view.open.remove(&row.key);
                        }
                    }
                    if change.all {
                        rows.extend(&row.children);
                    }
                }
            }
            CollectionEvent::Column(ColumnEvent::Sort { key, .. }) => view.sort = Some(next_sort(view.sort.as_ref(), &key)),
            CollectionEvent::Column(ColumnEvent::Unsorted) => view.sort = None,
            // The header's own reset shows every column; the panel's default hides some.
            CollectionEvent::Column(ColumnEvent::Reset) => draft.columns = None,
            _ => {}
        }
    }
    activated
}

/// The row of `line`; the list adds its cells and state. A press on its page number puts its key in `page_pressed`.
fn row<'r>(line: &Line<'_>, look: &Look<'_>, selected: bool, page_pressed: &Rc<Cell<Option<LinkKey>>>) -> ListRow<'r> {
    let data = line.row;
    let mut row = ListRow::new(data.name.clone()).accessible_name(data.accessible.clone()).depth(line.depth);
    if !data.children.is_empty() {
        row = row.group(line.open);
    }
    let caption = data.caption();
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
            Column::Page => page_cell(row, line, look, selected, page_pressed),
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

/// The proxy before the name, or the icon of the kind of file without one. A row that is only measured declares the room
/// it takes: its proxy is decoded once the row shows.
fn thumbnail<'r>(row: ListRow<'r>, line: &Line<'_>, look: &Look<'_>) -> ListRow<'r> {
    let height = look.size.height();
    let size = ThumbSize::Custom(ThumbPoints::new(height as u16));
    if look.measuring || measure::active(&look.ctx) {
        return row.thumb(size, |_, _| {});
    }
    let kind = match line.row.key {
        LinkKey::Story(_) | LinkKey::LinkedStory(_) | LinkKey::PageStory(..) => IconId::new("text"),
        LinkKey::LinkedItem(_) => IconId::new("link"),
        LinkKey::Page(_) => crate::icons::id("panel-pages"),
        LinkKey::Asset(_) | LinkKey::Item(_) | LinkKey::PageAsset(..) => IconId::new("image"),
    };
    let proxy = line.row.asset.and_then(|asset| proxy_thumb(&look.ctx, look.uid, &look.doc, asset.0, height - THUMB_PAD));
    match proxy {
        Some(texture) => row.thumb(size, move |cx, slot| {
            let picture = texture.size_vec2();
            let at = ThumbAspect::of_size(picture.x, picture.y).fit_in(slot);
            cx.picture(texture.id(), at, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), 0.0);
        }),
        None => row.thumb_inked(size, move |cx, slot, ink| {
            let icon = IconSpec::svg(kind);
            cx.icon(slot.shrink(slot.width() * 0.15), &icon.color(ink));
            false
        }),
    }
}

/// The Page cell: the page as a link that goes to the graphic there.
fn page_cell<'r>(row: ListRow<'r>, line: &Line<'_>, look: &Look<'_>, selected: bool, pressed: &Rc<Cell<Option<LinkKey>>>) -> ListRow<'r> {
    let column = Column::Page.key();
    let row = row.cell(column.clone(), "");
    if line.row.page.is_empty() {
        return row;
    }
    let (key, pressed) = (line.row.key, Rc::clone(pressed));
    let mut link = Link::new(line.row.page.clone()).id_salt(("links_page", key)).tooltip(tr(look.lang, "Go To Link").to_owned());
    if selected {
        // On the fill of a selected row it has the colour of the row's text; the underline tells it is a link.
        link = link.shade(Shade::Normal);
    }
    row.cell_field(column, link, move |out| {
        if out.clicked() {
            pressed.set(Some(key));
        }
    })
}

/// The Status cell: an icon whose shape tells the state, none for a link that is up to date. The words are in the
/// cell's tooltip and in the row's name.
fn status_cell<'r>(row: ListRow<'r>, line: &Line<'_>, look: &Look<'_>, selected: bool) -> ListRow<'r> {
    let column = Column::Status.key();
    let row = row.cell(column.clone(), "");
    let Some((status, tip)) = &line.row.status else { return row };
    // A link that is fine leaves the icon to what is wrong with how an EPS is drawn.
    let settled = matches!(status, LinkStatus::Ok | LinkStatus::Kept | LinkStatus::Embedded);
    let warning = line.row.drawn.as_ref().filter(|drawn| settled && drawn.warning);
    let tip = match warning {
        Some(drawn) => format!("{}: {}\n{tip}", tr(look.lang, "Warning"), drawn.text),
        None => tip.clone(),
    };
    let row = row.cell_tip(column.clone(), tip);
    let own = |name: &str| IconSpec::svg(crate::icons::id(name));
    let (icon, tone) = match status {
        _ if warning.is_some() => (IconSpec::svg(IconId::new("warning")), Tone::Warn),
        LinkStatus::Ok => return row,
        LinkStatus::Checking => return row.cell_field(column, Spinner::new().id_salt(("links_checking", line.row.key)), |_| {}),
        LinkStatus::Modified => (IconSpec::svg(IconId::new("warning")), Tone::Warn),
        LinkStatus::Missing | LinkStatus::MissingParent => (own("link-missing"), Tone::Bad),
        LinkStatus::TextEdited | LinkStatus::Edited => (own("link-edited"), Tone::Neutral),
        LinkStatus::TooLarge => (own("link-unchecked"), Tone::Warn),
        LinkStatus::Embedded | LinkStatus::Kept => (own("link-embedded"), Tone::Neutral),
    };
    let icon = if selected { icon.data_color(DataColor::new(look.selected_ink)) } else { icon };
    row.cell_field(column, Icon::new(icon).tone(tone).id_salt(("links_status", line.row.key)), |_| {})
}
