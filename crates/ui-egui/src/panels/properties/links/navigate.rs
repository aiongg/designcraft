//! The Links panel and the canvas: the rows follow the canvas selection, and Go To Link shows a row's graphic there.

use std::sync::Arc;

use craft_behavior::DisplayOrder as _;
use designcraft_doc::{Content, Document, Item, ItemId, SpreadRef};
use designcraft_engine::DocState;
use serde_json::{Value, json};

use super::LinkKey;
use super::rows::Model;
use super::state::{Canvas, LinksView};
use crate::DesignApp;
use crate::i18n::tr;
use crate::list_select::ListSelection;

/// What is selected on the canvas. The graphics are there because Replace and a relink of one placement give the same item
/// another one. The caret's place is left out, so typing in a linked story doesn't take the selection back from a row
/// picked in the panel.
fn canvas_selection(st: &DocState) -> Canvas {
    let graphic = |item: Option<&Item>| item.and_then(showing).and_then(|item| item.graphic()).map(|graphic| graphic.asset);
    let (items, anchored) = (&st.selection.items, anchored_item(st));
    Canvas {
        ids: items.iter().map(|id| id.0).chain(anchored.map(|item| item.id.0)).chain(caret_story(st)).collect(),
        graphics: items.iter().map(|id| graphic(st.doc.item(*id))).chain(anchored.map(|item| graphic(Some(item)))).collect(),
    }
}

fn anchored_item(st: &DocState) -> Option<&Item> {
    st.selection.anchored.as_ref()?.object(&st.doc).map(|object| &object.item)
}

fn caret_story(st: &DocState) -> Option<u64> {
    st.selection.text.as_ref().map(|text| text.story.0).or_else(|| st.selection.cells.as_ref().map(|cells| cells.story.0))
}

/// The object that shows what a selected `item` holds: itself, or the one object pasted into it.
fn showing(item: &Item) -> Option<&Item> {
    match &item.content {
        Content::Group { items } if item.has_nested_items() => match items.as_slice() {
            [child] => Some(&**child),
            _ => None,
        },
        _ => Some(item),
    }
}

/// The row of a selected object: a graphic, a frame holding one graphic pasted into it, or a frame of a linked text
/// file.
fn row_of_item(model: &Model, item: &Item) -> Option<LinkKey> {
    model.row_showing(showing(item)?.id)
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

/// What following the canvas asks of the list.
#[derive(Debug, Default)]
pub(super) struct Followed {
    /// The row to scroll to: the first of the rows selected, which is the lead.
    pub reveal: Option<LinkKey>,
    /// What to announce.
    pub say: Option<String>,
}

/// Selects in `list` the rows of what is linked in the canvas selection of `st` when that has changed, or the row
/// [`show_placement`](super::show_placement) asked for, and opens their groups in `view`. A canvas selection without
/// linked content leaves the rows alone.
pub(super) fn follow(st: &DocState, view: &mut LinksView, list: &mut ListSelection<LinkKey>, model: &Model, lang: &str) -> Followed {
    let now = canvas_selection(st);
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
    let same_objects = view.followed.as_ref().is_some_and(|last| last.ids == now.ids);
    view.followed = Some(now);
    if rows.is_empty() {
        return Followed::default();
    }
    view.open.extend(rows.iter().filter_map(|key| model.group_of(*key)));
    let lines = model.lines(&view.open, 0.0);
    let first = rows.iter().copied().min_by_key(|key| lines.index_of(key).unwrap_or(usize::MAX));
    // Only the graphics changed (Unlink of one of several rows): rows picked in the panel beside these stay picked.
    let picked = asked.is_none() && same_objects && list.lead().is_some_and(|lead| rows.contains(lead)) && rows.iter().all(|row| list.contains(row));
    let news = !picked && list.lead() != first.as_ref() && asked.is_none() && !first_pass;
    if !picked {
        list.set(rows);
        list.bound().lead = first;
    }
    let named = first.filter(|_| news).and_then(|key| model.find(key));
    Followed { reveal: first, say: named.map(|row| tr(lang, "Selected link: {name}").replace("{name}", &row.name)) }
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
    let model = Model::new(&Arc::new(values), None, &app.ui.language);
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
