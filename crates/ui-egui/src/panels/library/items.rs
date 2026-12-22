//! The items of the library in front: a grid of thumbnails in two sizes, or a list with columns. Both have the same
//! selection rules, keys, drags and menu.

use std::borrow::Cow;

use craft_behavior::{ColumnKey, ColumnWidth, DisplayOrder, IconId, ItemSource, Selection, SizeHint};
use craft_theme::variant::Tone;
use craft_ui_widgets::contract::{
    Bind, CollectionEvent, CollectionResponse, ColumnSpec, DragPayload, ListDrag, Props as _, SelectMode, Show as _, ShowCollection as _,
    ShowContainer as _, Sizing,
};
use craft_ui_widgets::display::Divider;
use craft_ui_widgets::list::{ListRow, ThumbAspect, ThumbPoints, ThumbSize};
use craft_ui_widgets::menu::{Menu, MenuItem};
use craft_ui_widgets::primitives::IconSpec;
use craft_ui_widgets::table::Table;
use craft_ui_widgets::tile_grid::{BadgeKind, BadgeSlot, Tile, TileBadge, TileGrid};
use designcraft_engine::cmd::library::{ItemKind, Library, LibraryItem};
use egui::{Color32, CornerRadius, Rect, Ui, pos2};

use super::panel::{Draft, Front, Pass, menu_memory};
use super::run::Run;
use super::state::{ItemView, Shown};
use super::{LibraryDrag, key, menu};
use crate::DesignApp;
use crate::i18n::tr;
use crate::list_select::{SELECT_BY_NAME, multi_table};

/// The side of a thumbnail in each view, in points.
const THUMB: u16 = 96;
const LARGE_THUMB: u16 = 192;
const ROW_THUMB: u16 = 24;
/// The least width of the Name column.
const NAME_MIN: f32 = 90.0;

const NAME: ColumnKey = ColumnKey::new("name");
const TYPE: ColumnKey = ColumnKey::new("type");
const CREATED: ColumnKey = ColumnKey::new("created");
const DESCRIPTION: ColumnKey = ColumnKey::new("description");

/// The name of a type (an i18n key).
pub(crate) fn kind_label(kind: ItemKind) -> &'static str {
    match kind {
        ItemKind::Geometry => "Geometry",
        ItemKind::Image => "Image",
        ItemKind::Text => "Text",
        ItemKind::Grouped => "Grouped",
        ItemKind::Page => "Page",
        ItemKind::Mixed => "Mixed",
    }
}

/// The icon that stands for an item without a thumbnail.
fn kind_icon(kind: ItemKind) -> IconSpec<'static> {
    let name = match kind {
        // The framework's own, as the Links panel shows them.
        ItemKind::Image => return IconSpec::svg(IconId::new("image")),
        ItemKind::Text => return IconSpec::svg(IconId::new("text")),
        ItemKind::Geometry => "shape-rect",
        ItemKind::Grouped => "panel-layers",
        ItemKind::Page => "panel-pages",
        ItemKind::Mixed => "panel-library",
    };
    IconSpec::svg(crate::icons::id(name))
}

/// A time in milliseconds since 1970 as the panel shows it, in UTC: the app doesn't know how far the user's clock is from
/// it. "-" for an item of a file that has no dates.
pub(crate) fn date(time: Option<i64>) -> String {
    let Some(time) = time else { return "-".into() };
    let (year, at) = designcraft_doc::time::utc_parts(time.div_euclid(1000), 0);
    format!("{year:04}-{}", at.format("%m-%d %H:%M"))
}

/// The items shown, in their order.
struct Items<'a> {
    library: &'a Library,
    shown: &'a Shown,
    /// The height of a row of the list; `None` in the grid.
    row: Option<f32>,
}

impl<'a> Items<'a> {
    fn get(&self, at: usize) -> Option<&'a LibraryItem> {
        self.library.items.get(*self.shown.places.get(at)?)
    }
}

impl DisplayOrder<String> for Items<'_> {
    fn len(&self) -> usize {
        self.shown.places.len()
    }

    fn key(&self, at: usize) -> String {
        self.get(at).map(|item| item.id.clone()).unwrap_or_default()
    }

    fn index_of(&self, key: &String) -> Option<usize> {
        self.shown.index.get(key).copied()
    }

    fn text(&self, at: usize) -> Option<Cow<'_, str>> {
        self.get(at).map(|item| Cow::Borrowed(item.name.as_str()))
    }
}

impl ItemSource<String> for Items<'_> {
    fn size_hint(&self, _at: usize) -> SizeHint {
        self.row.map_or(SizeHint::Auto, SizeHint::Height)
    }
}

/// What a collection reported, whichever view it is.
struct Reported {
    response: egui::Response,
    run: Option<Run>,
}

/// Shows the items and takes what the user did into `draft`. Returns what is to be run.
pub(super) fn show(app: &DesignApp, pass: &Pass, ui: &mut Ui, front: &Front, library: &Library, draft: &mut Draft) -> Option<Run> {
    front.wanted.borrow_mut().clear();
    let mut selection: Selection<String> = draft.picked.of(key(front.handle)).bound().clone();
    let before = selection.clone();
    let reported = if front.view.view == ItemView::List {
        let out = list(app, pass, ui, front, library, &mut selection);
        take(ui, front, draft, before, selection, out)
    } else {
        let out = grid(app, pass, ui, front, library, &mut selection);
        take(ui, front, draft, before, selection, out)
    };
    let picked = draft.picked.of(key(front.handle)).keys().to_vec();
    let lang = pass.lang.as_str();
    // Made only once the menu is open.
    let mut parts = None;
    let shown = Menu::context(tr(lang, "Library Items").to_owned(), &reported.response)
        .id(menu_memory(front.list_id()).with("menu"))
        .open(Bind::bound(&mut draft.menu_open))
        .show(ui, |ui, _| {
            let rows = parts.get_or_insert_with(|| menu::Actions::of(app, library, &picked, front.element).row_menu());
            let chosen = crate::panels::action_menu::show(ui, rows);
            Divider::horizontal().show(ui);
            let by_name = MenuItem::new(tr(lang, SELECT_BY_NAME).to_owned()).id_salt(SELECT_BY_NAME).show(ui).ran;
            (chosen, by_name)
        });
    let (chosen, by_name) = shown.inner.unwrap_or_default();
    draft.name_an_item |= by_name;
    chosen.or(reported.run)
}

/// Keeps the selection `selection` that the collection left in place of `before`, and reads its events.
fn take<E>(
    ui: &mut Ui,
    front: &Front,
    draft: &mut Draft,
    before: Selection<String>,
    mut selection: Selection<String>,
    mut out: CollectionResponse<String, E>,
) -> Reported {
    draft.area = out.response.rect;
    let mut names = front.names.clone();
    names.after(ui, front.held, before.clone(), &mut selection, &mut out.events);
    draft.picked_now = selection.items != before.items;
    let picked = draft.picked.of(key(front.handle));
    *picked.bound() = selection;
    picked.settle(|id| front.shown.index.contains_key(id));
    let mut run = None;
    for event in out.events {
        match event {
            // Enter places, a double click opens the information. A held key asks for the information too.
            CollectionEvent::Activate(item) => {
                let held = ui.input(|i| i.modifiers.shift || i.modifiers.command || i.modifiers.alt);
                run = Some(if out.activation_clicks > 0 || held {
                    Run::Information(item)
                } else {
                    let items = if picked.contains(&item) { picked.keys().to_vec() } else { vec![item] };
                    Run::Place { library: front.handle, items, parent: None }
                });
            }
            CollectionEvent::Delete(items) => run = Some(Run::Delete(items)),
            CollectionEvent::ContextMenu(request) => {
                if !picked.contains(&request.key) {
                    picked.set(vec![request.key]);
                    draft.picked_now = true;
                }
                draft.menu_open = true;
            }
            _ => {}
        }
    }
    Reported { response: out.response, run }
}

/// What a drag of items carries to the canvas, a tab, the Delete button or the Structure list.
fn payload(library: u32) -> impl Fn(&ListDrag<String>) -> Option<LibraryDrag> + Send + Sync + 'static {
    move |drag| Some(LibraryDrag { library, items: drag.keys.clone() })
}

/// The name of an item for a screen reader: its type and whether it carries XML follow the name.
fn spoken(item: &LibraryItem, lang: &str) -> String {
    let mut name = format!("{}, {}", item.name, tr(lang, kind_label(item.kind)));
    if item.xml {
        name.push_str(", XML");
    }
    if item.problem.is_some() {
        name.push_str(", ");
        name.push_str(tr(lang, "can't be placed"));
    }
    name
}

/// What an item's tooltip says beyond its name.
fn tip(item: &LibraryItem, lang: &str) -> String {
    let mut lines = vec![item.name.clone()];
    if !item.description.is_empty() {
        lines.push(item.description.clone());
    }
    if item.xml {
        lines.push(tr(lang, "It has XML tags: it can be placed into a structure element").to_owned());
    }
    if let Some(problem) = &item.problem {
        lines.push(format!("{}: {problem}", tr(lang, "It can't be placed")));
    }
    lines.join("\n")
}

/// The texture of `item`, and notes that the pass needs it.
fn picture(app: &DesignApp, front: &Front, item: &LibraryItem) -> Option<egui::TextureHandle> {
    front.wanted.borrow_mut().push(item.id.clone());
    app.ui.library_tabs.pictures.get(front.handle, &item.id, item.thumb.as_ref()).cloned()
}

/// Where a picture of the size `size` goes in `slot`, on white: objects are drawn on nothing, and most are made for paper.
fn on_paper(painter: &egui::Painter, slot: Rect, size: egui::Vec2) -> Rect {
    let at = ThumbAspect::of_size(size.x, size.y).fit_in(slot);
    painter.rect_filled(at, CornerRadius::ZERO, Color32::WHITE);
    at
}

const WHOLE: Rect = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));

fn grid(
    app: &DesignApp,
    pass: &Pass,
    ui: &mut Ui,
    front: &Front,
    library: &Library,
    selection: &mut Selection<String>,
) -> CollectionResponse<String, craft_ui_widgets::tile_grid::TilePartEvent> {
    let lang = pass.lang.as_str();
    let large = front.view.view == ItemView::Large;
    let source = Items { library, shown: &front.shown, row: None };
    let mut grid = TileGrid::<String>::new(tr(lang, "Library Items").to_owned())
        .id(front.list_id())
        .select(SelectMode::Multi)
        .arrows_select(true)
        .type_ahead(front.names.armed())
        .deletable(true)
        .sizing(Sizing::Fill)
        .thumb_size(ThumbSize::Custom(ThumbPoints::new(if large { LARGE_THUMB } else { THUMB })))
        .drag_payload(payload(front.handle))
        .selection(Bind::bound(selection));
    if large {
        grid = grid.detail_line();
    }
    if let Some(item) = &front.reveal {
        grid = grid.reveal(item.clone());
    }
    let shown = grid.show_items(ui, &source, &mut |_, icx| match source.get(icx.at) {
        Some(item) => tile(app, front, item, large, lang),
        None => Tile::new(String::new()),
    });
    shown.response
}

fn tile<'r>(app: &DesignApp, front: &Front, item: &LibraryItem, large: bool, lang: &str) -> Tile<'r> {
    let mut tile = Tile::new(item.name.clone()).accessible_name(spoken(item, lang)).tooltip(tip(item, lang));
    if large {
        tile = tile.detail(tr(lang, kind_label(item.kind)).to_owned());
    }
    if item.xml {
        tile = tile.badge(TileBadge::new(BadgeSlot::StartTop, BadgeKind::Text("XML".into()), Tone::Neutral, None));
    }
    match picture(app, front, item) {
        Some(texture) => {
            let size = texture.size_vec2();
            tile.thumb(ThumbAspect::of_size(size.x, size.y), move |cx, slot| {
                let at = on_paper(&cx.painter, slot, size);
                cx.picture(texture.id(), at, WHOLE, 0.0);
            })
        }
        None => tile.icon(kind_icon(item.kind)),
    }
}

fn columns(lang: &str) -> Vec<ColumnSpec> {
    let spec = |key: ColumnKey, title: &str, width: ColumnWidth| ColumnSpec::new(key, tr(lang, title).to_owned(), width).resizable();
    vec![
        spec(NAME, "Name", ColumnWidth::fill_at_least(1.0, NAME_MIN)),
        spec(TYPE, "Type", ColumnWidth::Content),
        spec(CREATED, "Created (UTC)", ColumnWidth::Content),
        spec(DESCRIPTION, "Description", ColumnWidth::fill_at_least(1.0, NAME_MIN)),
    ]
}

fn list(
    app: &DesignApp,
    pass: &Pass,
    ui: &mut Ui,
    front: &Front,
    library: &Library,
    selection: &mut Selection<String>,
) -> CollectionResponse<String, craft_ui_widgets::list::RowEvent> {
    let lang = pass.lang.as_str();
    let source = Items { library, shown: &front.shown, row: Some(f32::from(ROW_THUMB) + 4.0) };
    let mut table = multi_table(Table::<String>::new(tr(lang, "Library Items").to_owned(), columns(lang)), &front.names)
        .id(front.list_id())
        .deletable(true)
        .sizing(Sizing::Fill)
        .carry(DragPayload::new(payload(front.handle)))
        .selection(Bind::bound(selection));
    if let Some(item) = &front.reveal {
        table = table.reveal(item.clone());
    }
    table.show_items(ui, &source, &mut |_, icx| match source.get(icx.at) {
        Some(item) => row(app, front, item, lang).cells(icx.cells()).state(icx.row.clone()),
        None => ListRow::spacer(),
    })
}

fn row<'r>(app: &DesignApp, front: &Front, item: &LibraryItem, lang: &str) -> ListRow<'r> {
    let size = ThumbSize::Custom(ThumbPoints::new(ROW_THUMB));
    let kind = tr(lang, kind_label(item.kind));
    let row = ListRow::new(item.name.clone())
        .accessible_name(spoken(item, lang))
        .tooltip(tip(item, lang))
        .cell(TYPE, if item.xml { format!("{kind}, XML") } else { kind.to_owned() })
        .cell(CREATED, date(item.created))
        .cell(DESCRIPTION, item.description.lines().next().unwrap_or_default().to_owned());
    match picture(app, front, item) {
        Some(texture) => row.thumb(size, move |cx, slot| {
            let at = on_paper(&cx.painter, slot, texture.size_vec2());
            cx.picture(texture.id(), at, WHOLE, 0.0);
        }),
        None => {
            let icon = kind_icon(item.kind);
            row.thumb_inked(size, move |cx, slot, ink| {
                cx.icon(slot.shrink(slot.width() * 0.15), &icon.color(ink));
                false
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The dates of items are times in UTC, as the column says; a file of the first version has none.
    #[test]
    fn a_date_shows_the_day_and_minute_in_utc() {
        assert_eq!(date(Some(1_766_361_600_000 + 5 * 60_000)), "2025-12-22 00:05");
        assert_eq!(date(Some(-60_000)), "1969-12-31 23:59");
        assert_eq!(date(None), "-");
    }
}
