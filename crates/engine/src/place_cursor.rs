//! What the place cursor holds between File › Place and the click that places it, and the names
//! of the undo steps Place makes.

use std::sync::Arc;

use designcraft_doc::{AssetId, ClippingPath, Content, Document, Item, ItemId, OwnLayers};
use designcraft_tools::{LoadedCursor, LoadedKind};

use crate::cmd::{LayoutSource, SnippetSource};

/// The undo step of a graphic put in a new frame, an empty frame or a grid.
pub const STEP_PLACE: &str = "Place";
/// The undo step of a graphic that took another's place in its frame.
pub const STEP_REPLACE: &str = "Replace";
/// The undo step of the objects of a snippet.
pub(crate) const STEP_SNIPPET: &str = "Place Snippet";
/// The undo step of the file going into the place cursor, before anything is placed.
pub(crate) const STEP_LOAD: &str = "Load Place Cursor";

/// The undo steps Edit › Undo and Redo name in their menu rows ("Undo Replace").
pub const NAMED_STEPS: [&str; 5] = [STEP_PLACE, STEP_REPLACE, STEP_SNIPPET, "Place Caption", "Place Contact Sheet"];

/// What Import Options chose for a placement rather than for its file: every item made from the loaded graphic gets it.
#[derive(Clone, Debug, Default)]
pub struct PlacementChoices {
    /// The layers shown and hidden; `None` shows them as the file does.
    pub layers: Option<OwnLayers>,
    /// The layers were chosen, though it be to show them as the file does: a frame the graphic goes into gives up the
    /// choice made for its old picture.
    pub layers_chosen: bool,
    pub clip: Option<Arc<ClippingPath>>,
}

impl PlacementChoices {
    /// Gives `item`, which shows the graphic, these choices.
    pub(crate) fn give(&self, item: &mut Item) {
        if self.layers_chosen || self.layers.is_some() {
            item.set_own_layers(self.layers.clone());
        }
        if let Content::Graphic(graphic) = &mut item.content {
            if self.layers_chosen {
                // The older choice of an imported document, which stands in while the item has none.
                graphic.layer_options = None;
            }
            if let Some(clip) = &self.clip {
                graphic.clip = Some(Arc::clone(clip));
            }
        }
    }
}

/// A graphic loaded in the place cursor (`place.load`, File › Place with no frame to fill).
#[derive(Clone, Debug)]
pub struct LoadedGraphic {
    pub asset: AssetId,
    /// An id the document gave out for this load. A state of the document from before the load hasn't given it out yet,
    /// also when the asset is one it had already.
    pub(crate) load_id: u64,
    /// Natural size in points: the Image Import Options › Crop to box for a PDF page (the asset's
    /// `pdf_box`).
    pub size: (f64, f64),
    /// The page a click places, from 0.
    pub page: u32,
    /// How many pages there are to place with Alt-click: the file's, or 1 when it has one page or
    /// one was chosen.
    pub pages: u32,
    /// Placing it asks for a caption: Create Static Captions was on when it was loaded.
    pub caption: bool,
    /// What its items get from Import Options; `None` for nothing.
    pub choices: Option<Arc<PlacementChoices>>,
}

/// A page of another layout document loaded in the place cursor. Nothing of it is in the document before it is placed.
#[derive(Clone, Debug)]
pub struct LoadedPage {
    /// The document it is a page of, shared by all the pages loaded from it.
    pub source: Arc<LayoutSource>,
    /// The page, from 0.
    pub page: u32,
    /// The page's own size, in points.
    pub size: (f64, f64),
    /// What the text on it lost when the document was read, in English.
    pub warnings: Vec<String>,
}

/// A caption the next click places, before the file after its picture. The picture is placed already.
#[derive(Clone, Debug)]
pub struct PendingCaption {
    /// The document the picture is in ([`crate::DocState::uid`]).
    pub doc: u64,
    pub item: ItemId,
    /// The picture's file name.
    pub name: String,
    /// The frame a click makes: as wide as the picture.
    pub size: (f64, f64),
}

/// What a placed snippet came to, for the window to say; `snippet.place` answers with the same.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PlacedSnippet {
    pub name: String,
    pub items: usize,
    /// How many styles and swatches the document defines in another way than the snippet.
    pub conflicts: usize,
    pub missing_fonts: Vec<String>,
    pub locked_layers: Vec<String>,
    /// What could not be read of the file, in English.
    pub warnings: Vec<String>,
}

impl PlacedSnippet {
    /// `result` is what placing `snippet` answered.
    pub(crate) fn of(snippet: &SnippetSource, result: &serde_json::Value) -> Self {
        let names = |key: &str| -> Vec<String> {
            let list = result.get(key).and_then(serde_json::Value::as_array);
            list.into_iter().flatten().filter_map(|v| v.as_str().map(str::to_string)).collect()
        };
        let items = result.get("items").and_then(serde_json::Value::as_u64).and_then(|n| usize::try_from(n).ok()).unwrap_or(0);
        PlacedSnippet {
            name: snippet.name().to_string(),
            items,
            conflicts: names("conflicts").len(),
            missing_fonts: names("missingFonts"),
            locked_layers: names("lockedLayers"),
            warnings: names("warnings"),
        }
    }
}

/// An item waiting in the place cursor.
#[derive(Clone, Debug)]
pub enum LoadedPlace {
    Graphic(LoadedGraphic),
    Page(LoadedPage),
    /// The objects of a snippet. Nothing of it is in the document before it is placed.
    Snippet(Arc<SnippetSource>),
}

impl LoadedPlace {
    pub fn as_graphic(&self) -> Option<LoadedGraphic> {
        match self {
            Self::Graphic(graphic) => Some(graphic.clone()),
            Self::Page(_) | Self::Snippet(_) => None,
        }
    }

    /// The asset the item keeps in the document while it waits.
    pub fn asset(&self) -> Option<AssetId> {
        match self {
            Self::Graphic(graphic) => Some(graphic.asset),
            Self::Page(_) | Self::Snippet(_) => None,
        }
    }

    /// The file it was read from.
    pub fn name<'a>(&'a self, doc: &'a Document) -> &'a str {
        match self {
            Self::Graphic(graphic) => doc.assets.get(&graphic.asset).map_or("", |a| a.name.as_str()),
            Self::Page(page) => page.source.name(),
            Self::Snippet(snippet) => snippet.name(),
        }
    }

    /// Whether it was loaded into `doc` and can still be placed there: Undo goes back to a state from before the load, and
    /// takes its asset away unless the document showed it already.
    pub(crate) fn is_in(&self, doc: &Document) -> bool {
        match self {
            Self::Graphic(graphic) => graphic.load_id <= doc.next_id && doc.assets.contains_key(&graphic.asset),
            Self::Page(_) | Self::Snippet(_) => true,
        }
    }

    /// `original`: a snippet goes where its objects were (the preference).
    fn cursor(&self, count: usize, original: bool) -> LoadedCursor {
        match self {
            Self::Graphic(graphic) => LoadedCursor { kind: LoadedKind::Graphic { pages: graphic.pages }, size: graphic.size, count },
            Self::Page(page) => LoadedCursor { kind: LoadedKind::Page, size: page.size, count },
            Self::Snippet(snippet) => LoadedCursor { kind: LoadedKind::Snippet { original }, size: snippet.size(), count },
        }
    }
}

impl crate::Session {
    /// What the place cursor holds, as its tool sees it: for the Content Placer, the conveyor's current item.
    pub fn loaded_cursor(&self) -> Option<LoadedCursor> {
        if self.tool_id() == "contentPlacer" {
            let entry = self.conveyor.entries().get(self.conveyor.current())?;
            return Some(LoadedCursor { kind: LoadedKind::Conveyor, size: entry.size(), count: self.conveyor.entries().len() });
        }
        let count = self.loaded_queue.len().saturating_add(usize::from(self.loaded.is_some()));
        match self.waiting_caption() {
            Some(caption) => Some(LoadedCursor { kind: LoadedKind::Caption, size: caption.size, count }),
            None => self.loaded.as_ref().map(|item| item.cursor(count, self.prefs.snippet_import_original_location)),
        }
    }

    /// The assets the place cursor holds: in the document, but shown by nothing yet.
    pub(crate) fn loaded_assets(&self) -> Vec<AssetId> {
        self.loaded.iter().chain(&self.loaded_queue).filter_map(LoadedPlace::asset).collect()
    }

    /// The caption the next click places, while its picture is still in the active document.
    pub fn waiting_caption(&self) -> Option<&PendingCaption> {
        let st = self.active()?;
        self.pending_caption.as_ref().filter(|c| c.doc == st.uid && st.doc.item(c.item).is_some())
    }

    /// The caption is placed or given up: on to the next file, or back to the Selection tool.
    pub(crate) fn end_caption(&mut self) {
        if self.pending_caption.take().is_none() {
            return;
        }
        if self.loaded.is_none() && self.tool_id() == "placeGun" {
            self.set_tool("selection");
        }
    }

    /// What a command took out of the document no longer waits: a file whose loading was undone, a caption whose picture
    /// is gone. Run after every command, so whatever the cursor holds can be placed and `loaded` answers whether
    /// anything waits. With nothing left the cursor's tool goes too.
    pub(crate) fn settle_place_cursor(&mut self) {
        if self.loaded.is_none() && self.pending_caption.is_none() {
            return;
        }
        if self.waiting_caption().is_none() {
            self.pending_caption = None;
        }
        let doc = self.active().map(|st| st.doc.clone());
        let live = |item: &LoadedPlace| doc.as_deref().is_some_and(|doc| item.is_in(doc));
        self.loaded_queue.retain(live);
        if !self.loaded.as_ref().is_some_and(live) {
            self.loaded = self.loaded_queue.pop_front();
        }
        if self.loaded.is_none() && self.pending_caption.is_none() {
            self.unload_place_cursor();
        }
    }
}
