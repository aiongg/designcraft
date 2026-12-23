//! What the Links panel keeps outside its passes: the keys of its rows, and per document the open groups, the sort and
//! the row another part of the app asked it to show.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use craft_ui_widgets::contract::{ColumnLayout, ColumnSort};
use designcraft_doc::{AssetId, Document, ItemId, Story, StoryId};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::rows::Model;
use crate::DesignApp;
use crate::list_select::DocKey;

/// A row of the Links panel.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum LinkKey {
    /// A graphic: its only placement, or the group of all of them.
    Asset(AssetId),
    /// One placement of a graphic placed more than once.
    Item(ItemId),
    /// A linked text file.
    Story(StoryId),
    /// A linked object: a copy of another one that follows it.
    LinkedItem(ItemId),
    /// A story whose text follows another one's.
    LinkedStory(StoryId),
    /// A placed page of a layout document: the group of its objects.
    Page(ItemId),
    /// A graphic in the placed page of that group. The graphic has a row of its own too.
    PageAsset(ItemId, AssetId),
    /// A linked text file in the placed page of that group. It has a row of its own too.
    PageStory(ItemId, StoryId),
}

impl LinkKey {
    /// The selector the `links.*` commands take for this row, or for linked content the `content.*` ones: `{asset}`,
    /// `{item}` or `{story}`.
    pub fn selector(self) -> Value {
        match self {
            LinkKey::Asset(id) | LinkKey::PageAsset(_, id) => json!({"asset": id.0}),
            LinkKey::Item(id) | LinkKey::LinkedItem(id) | LinkKey::Page(id) => json!({"item": id.0}),
            LinkKey::Story(id) | LinkKey::LinkedStory(id) | LinkKey::PageStory(_, id) => json!({"story": id.0}),
        }
    }

    /// The row in `ui.inspect`: its selector, and what tells it from a row of the same graphic, object or story.
    pub(crate) fn report(self) -> Value {
        let mut row = self.selector();
        match self {
            LinkKey::Asset(_) | LinkKey::Item(_) | LinkKey::Story(_) => {}
            LinkKey::LinkedItem(_) | LinkKey::LinkedStory(_) => row["contentLink"] = json!(true),
            LinkKey::Page(_) => row["placedPage"] = json!(true),
            LinkKey::PageAsset(page, _) | LinkKey::PageStory(page, _) => row["inPage"] = json!(page.0),
        }
        row
    }

    /// The id of a linked object or story, for the `content.*` commands.
    pub fn linked_content(self) -> Option<u64> {
        match self {
            LinkKey::LinkedItem(id) => Some(id.0),
            LinkKey::LinkedStory(id) => Some(id.0),
            _ => None,
        }
    }

    /// Whether the row is a link to a graphic or text file, which the `links.*` commands act on.
    pub fn names_file(self) -> bool {
        !matches!(self, LinkKey::LinkedItem(_) | LinkKey::LinkedStory(_) | LinkKey::Page(_))
    }

    /// Whether `doc` still holds what the row stands for.
    pub fn is_in(self, doc: &Document) -> bool {
        let item = |id: ItemId| doc.item(id).or_else(|| doc.anchored_item(id));
        match self {
            LinkKey::Asset(id) => doc.assets.contains_key(&id),
            LinkKey::Item(id) => item(id).is_some(),
            LinkKey::Story(id) => doc.story(id).is_some_and(|st| st.file_link.is_some()),
            LinkKey::LinkedItem(id) => item(id).is_some_and(|it| it.content_link.is_some()),
            LinkKey::LinkedStory(id) => doc.story(id).is_some_and(Story::is_linked),
            LinkKey::Page(id) => item(id).is_some_and(|it| it.placed_page.is_some()),
            LinkKey::PageAsset(page, _) | LinkKey::PageStory(page, _) => LinkKey::Page(page).is_in(doc),
        }
    }
}

/// The height of the panel's rows (Links Panel Options).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum RowSize {
    Small,
    #[default]
    Regular,
    Large,
}

impl RowSize {
    pub const ALL: [RowSize; 3] = [RowSize::Small, RowSize::Regular, RowSize::Large];

    /// The name `links.panelOptions` and `ui.inspect` use.
    pub fn id(self) -> &'static str {
        match self {
            RowSize::Small => "small",
            RowSize::Regular => "regular",
            RowSize::Large => "large",
        }
    }

    pub fn parse(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|size| size.id() == id)
    }

    /// The row height in points.
    pub fn height(self) -> f32 {
        match self {
            RowSize::Small => 22.0,
            RowSize::Regular => 34.0,
            RowSize::Large => 50.0,
        }
    }
}

/// What is selected on the canvas, as the panel's rows follow it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Canvas {
    /// The items, the anchored object and the story holding the caret. Items and stories share one id counter.
    pub ids: Vec<u64>,
    /// The graphic each of the objects shows.
    pub graphics: Vec<Option<AssetId>>,
}

/// One document's Links panel, for the session.
#[derive(Clone, Debug, Default)]
pub struct LinksView {
    /// The groups shown open: graphics placed more than once and placed pages.
    pub open: HashSet<LinkKey>,
    /// The column the rows are sorted by; `None` is the document's order.
    pub sort: Option<ColumnSort>,
    /// The canvas selection the rows last followed.
    pub followed: Option<Canvas>,
    /// A placement whose row the next pass selects and scrolls to ([`show_placement`]).
    pub show: Option<(AssetId, ItemId)>,
    /// The same for a linked object or story ([`show_link`]).
    pub show_link: Option<LinkKey>,
    /// The row an arrow beside Link Info selected: the next pass scrolls the list to it and says its name.
    pub step: Option<LinkKey>,
    /// The rows the panel last showed, for its next pass and for the panel menu, which the dock draws outside the panel.
    pub(super) model: Option<Arc<Model>>,
}

impl LinksView {
    /// The rows made from the `links.list` values `values`, kept until the values, the sort or the language change.
    pub(super) fn model(&mut self, values: &Arc<Vec<Value>>, lang: &str) -> Arc<Model> {
        if let Some(kept) = self.model.as_ref().filter(|model| model.made_from(values, self.sort.as_ref(), lang)) {
            return Arc::clone(kept);
        }
        let model = Arc::new(Model::new(values, self.sort.as_ref(), lang));
        self.model = Some(Arc::clone(&model));
        model
    }
}

/// The Links panel of every open document. Session state, never saved.
#[derive(Clone, Debug, Default)]
pub struct LinksViews(HashMap<DocKey, LinksView>);

impl LinksViews {
    pub fn of(&mut self, doc: DocKey) -> &mut LinksView {
        self.0.entry(doc).or_default()
    }

    pub fn get(&self, doc: DocKey) -> Option<&LinksView> {
        self.0.get(&doc)
    }

    /// Forgets the documents `live` no longer lists.
    pub fn retain_docs(&mut self, live: &[DocKey]) {
        self.0.retain(|doc, _| live.contains(doc));
    }

    /// Clears every document's sort by a column `layout` hides: its header, which shows and changes the sort, is gone.
    pub(crate) fn drop_hidden_sorts(&mut self, layout: &ColumnLayout) {
        for view in self.0.values_mut() {
            if view.sort.as_ref().is_some_and(|sort| layout.hidden.contains(&sort.key)) {
                view.sort = None;
            }
        }
    }
}

/// Brings the Links panel into view with the row of placement `item` of graphic `asset` selected, its group open.
pub(crate) fn show_placement(app: &mut DesignApp, asset: AssetId, item: ItemId) {
    let Some(doc) = app.session.active().map(|st| (st.uid, st.identity_epoch)) else { return };
    app.ui.links_views.of(doc).show = Some((asset, item));
    bring_up(app);
}

/// [`show_placement`] for the row `key` of a linked object or story.
pub(crate) fn show_link(app: &mut DesignApp, key: LinkKey) {
    let Some(doc) = app.session.active().map(|st| (st.uid, st.identity_epoch)) else { return };
    app.ui.links_views.of(doc).show_link = Some(key);
    bring_up(app);
}

fn bring_up(app: &mut DesignApp) {
    // `window.panel` on a panel whose flyout is open closes it.
    if app.ui.hidden_panels == 0 && crate::panel_docking::showing(app, "links") {
        return;
    }
    if let Err(e) = app.run("window.panel", json!({"panel": "links"})) {
        app.status_error("Links", e);
    }
}
