//! What the Links panel keeps outside its passes: the keys of its rows, and per document the open groups, the sort and
//! the row another part of the app asked it to show.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use craft_ui_widgets::contract::{ColumnLayout, ColumnSort};
use designcraft_doc::{AssetId, Document, ItemId, StoryId};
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
}

impl LinkKey {
    /// The selector the `links.*` commands take for this row: `{asset}`, `{item}` or `{story}`.
    pub fn selector(self) -> Value {
        match self {
            LinkKey::Asset(id) => json!({"asset": id.0}),
            LinkKey::Item(id) => json!({"item": id.0}),
            LinkKey::Story(id) => json!({"story": id.0}),
        }
    }

    /// Whether `doc` still holds what the row stands for.
    pub fn exists(self, doc: &Document) -> bool {
        match self {
            LinkKey::Asset(id) => doc.assets.contains_key(&id),
            LinkKey::Item(id) => doc.item(id).is_some() || doc.anchored_item(id).is_some(),
            LinkKey::Story(id) => doc.story(id).is_some_and(|st| st.file_link.is_some()),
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
    /// The groups shown open.
    pub open: HashSet<AssetId>,
    /// The column the rows are sorted by; `None` is the document's order.
    pub sort: Option<ColumnSort>,
    /// The canvas selection the rows last followed.
    pub followed: Option<Canvas>,
    /// A placement whose row the next pass selects and scrolls to ([`show_placement`]).
    pub show: Option<(AssetId, ItemId)>,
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
    // `window.panel` on a panel whose flyout is open closes it.
    if app.ui.hidden_panels == 0 && crate::panel_docking::showing(app, "links") {
        return;
    }
    if let Err(e) = app.run("window.panel", json!({"panel": "links"})) {
        app.status_error("Links", e);
    }
}
