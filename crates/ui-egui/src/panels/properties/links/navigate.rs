//! The Links panel and the canvas: the rows follow the canvas selection, and Go To Link shows a row's graphic there.

use craft_behavior::DisplayOrder as _;
use craft_ui_widgets::contract::{Politeness, announce};
use designcraft_doc::{Content, Document, Item, ItemId, SpreadRef};
use designcraft_engine::DocState;
use serde_json::{Value, json};

use super::LinkKey;
use super::rows::Model;
use crate::DesignApp;
use crate::i18n::tr;
use crate::list_select::DocKey;

/// What is selected on the canvas, as the rows follow it: the items, the anchored object and the story holding the
/// caret. Items and stories share one id counter. The caret's place is left out, so typing in a linked story doesn't
/// take the selection back from a row picked in the panel.
fn canvas_selection(st: &DocState) -> Vec<u64> {
    let anchored = anchored_item(st).map(|item| item.id.0);
    st.selection.items.iter().map(|item| item.0).chain(anchored).chain(caret_story(st)).collect()
}

fn anchored_item(st: &DocState) -> Option<&Item> {
    st.selection.anchored.as_ref()?.object(&st.doc).map(|object| &object.item)
}

fn caret_story(st: &DocState) -> Option<u64> {
    st.selection.text.as_ref().map(|text| text.story.0).or_else(|| st.selection.cells.as_ref().map(|cells| cells.story.0))
}

/// The row of a selected object: a graphic, a frame holding one graphic pasted into it, or a frame of a linked text
/// file.
fn row_of_item(model: &Model, item: &Item) -> Option<LinkKey> {
    let shown = match &item.content {
        Content::Group { items } if item.has_nested_items() => match items.as_slice() {
            [child] => child.id,
            _ => return None,
        },
        _ => item.id,
    };
    model.row_showing(shown)
}

/// The rows of everything linked that is selected on the canvas, in the order it was selected.
fn selected_rows(st: &DocState, model: &Model) -> Vec<LinkKey> {
    let items = st.selection.items.iter().filter_map(|id| st.doc.item(*id)).chain(anchored_item(st));
    let mut rows: Vec<LinkKey> = Vec::new();
    let caret = caret_story(st).map(|story| LinkKey::Story(designcraft_doc::StoryId(story))).filter(|key| model.knows(*key));
    for key in items.filter_map(|item| row_of_item(model, item)).chain(caret) {
        if !rows.contains(&key) {
            rows.push(key);
        }
    }
    rows
}

/// Selects the rows of what is linked in the canvas selection when that has changed, or the row
/// [`show_placement`](super::show_placement) asked for, and opens their groups. A canvas selection without linked
/// content leaves the rows alone. Returns the row to scroll to: the first one in the list, which becomes the lead.
pub(super) fn follow(app: &mut DesignApp, ctx: &egui::Context, doc: DocKey, model: &Model) -> Option<LinkKey> {
    let st = app.session.active()?;
    let now = canvas_selection(st);
    let view = app.ui.links_views.of(doc);
    let asked = view.show.take();
    let changed = view.followed.as_ref() != Some(&now);
    // The panel's first pass shows what is selected without saying it.
    let first_pass = view.followed.is_none();
    let rows = match asked {
        Some((asset, item)) => {
            let graphic = Some(LinkKey::Asset(asset)).filter(|key| model.knows(*key));
            model.row_showing(item).or(graphic).into_iter().collect()
        }
        None if changed => selected_rows(st, model),
        None => Vec::new(),
    };
    view.followed = Some(now);
    if rows.is_empty() {
        return None;
    }
    view.open.extend(rows.iter().filter_map(|key| model.group_of(*key)));
    let lines = model.lines(&view.open, 0.0);
    let first = rows.iter().copied().min_by_key(|key| lines.index_of(key).unwrap_or(usize::MAX));
    let list = app.ui.lists.links.of(doc);
    let moved = list.lead() != first.as_ref();
    list.set(rows);
    list.bound().lead = first;
    if moved
        && asked.is_none()
        && !first_pass
        && let Some(row) = first.and_then(|key| model.find(key))
    {
        announce(ctx, tr(&app.ui.language, "Selected link: {name}").replace("{name}", &row.name), Politeness::Polite);
    }
    first
}

/// Whether the canvas had to change between the document's pages and the parent pages to show item `id`. The change
/// clears the selection.
fn show_side_of(app: &mut DesignApp, id: ItemId) -> bool {
    let Some(st) = app.session.active() else { return false };
    let Some(place) = st.doc.find(id) else { return false };
    let parents = matches!(place.spread, SpreadRef::Parent(_));
    if parents == st.editing_parents {
        return false;
    }
    app.run("layout.parents.edit", json!({"on": parents})).is_ok()
}

/// The spread item `id` stands on, and its bounds there.
fn place_of(doc: &Document, id: ItemId) -> Option<(SpreadRef, designcraft_geom::Rect)> {
    let place = doc.find(id)?;
    Some((place.spread, doc.item_at(&place)?.transform_bounds_under(doc.parent_xf(&place))))
}

/// The item on a spread that Go To Link selected: the graphic's frame, or the frame whose text holds it.
fn went_to(app: &DesignApp, result: &Value) -> Option<ItemId> {
    let st = app.session.active()?;
    let ids = result["ids"].as_array().into_iter().flatten().filter_map(Value::as_u64).map(ItemId);
    ids.chain(st.selection.items.iter().copied()).find(|id| st.doc.find(*id).is_some())
}

/// Go To Link for the row `key`: selects its graphic on the canvas (the first placement for a group, every frame of a
/// linked text file) and scrolls to it. The panel's own selection stays as it is.
pub(crate) fn go_to_link(app: &mut DesignApp, key: LinkKey) {
    let Some(st) = app.session.active() else { return };
    let doc = (st.uid, st.identity_epoch);
    let document = st.path.as_deref().map(std::path::Path::new);
    let values = designcraft_engine::cmd::preview_document_links(&st.doc, &app.session.cache, document);
    let model = Model::new(&values, None, &app.ui.language);
    let key = model.current(key).unwrap_or(key);
    let row = model.find(key);
    let first = row.and_then(|row| row.uses.first()).copied();
    let name = row.map(|row| row.name.clone()).unwrap_or_default();
    let page = row.and_then(|row| row.page_index);
    let target = match (key, first) {
        (LinkKey::Asset(_), Some(item)) => LinkKey::Item(item).selector(),
        _ => key.selector(),
    };
    if let Some(item) = first {
        show_side_of(app, item);
    }
    // A refusal is already in the status line.
    let Ok(result) = app.run("links.goTo", target.clone()) else { return };
    let shown = went_to(app, &result);
    // The frame holding an anchored graphic is known only once it is selected; changing sides cleared the selection.
    if let Some(item) = shown
        && show_side_of(app, item)
        && app.run("links.goTo", target).is_err()
    {
        return;
    }
    let place = shown.and_then(|item| app.session.active().and_then(|st| place_of(&st.doc, item)));
    match (place, page) {
        (Some((spread, bounds)), _) => crate::canvas::go_to_spread_rect(app, spread, bounds),
        (None, Some(page)) => crate::canvas::go_to_page(app, page),
        (None, None) => {}
    }
    // The canvas selection is the panel's own doing: following it would shrink the rows picked here.
    if let Some(now) = app.session.active().map(canvas_selection) {
        app.ui.links_views.of(doc).followed = Some(now);
    }
    if result["overset"] == true {
        app.status_announced(tr(&app.ui.language, "{name} is in overset text; it has no page yet").replace("{name}", &name));
    }
}
