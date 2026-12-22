//! What the place cursor holds between File › Place and the click that places it, and the names
//! of the undo steps Place makes.

use designcraft_doc::{AssetId, Document, ItemId};
use designcraft_tools::{LoadedCursor, LoadedKind};

/// The undo step of a graphic put in a new frame, an empty frame or a grid.
pub const STEP_PLACE: &str = "Place";
/// The undo step of a graphic that took another's place in its frame.
pub const STEP_REPLACE: &str = "Replace";
/// The undo step of the file going into the place cursor, before anything is placed.
pub(crate) const STEP_LOAD: &str = "Load Place Cursor";

/// The undo steps Edit › Undo and Redo name in their menu rows ("Undo Replace").
pub const NAMED_STEPS: [&str; 4] = [STEP_PLACE, STEP_REPLACE, "Place Caption", "Place Contact Sheet"];

/// A graphic loaded in the place cursor (`place.load`, File › Place with no frame to fill).
#[derive(Clone, Copy, Debug)]
pub struct LoadedGraphic {
    pub asset: AssetId,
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

/// An item waiting in the place cursor.
#[derive(Clone, Debug)]
pub enum LoadedPlace {
    Graphic(LoadedGraphic),
}

impl LoadedPlace {
    pub fn as_graphic(&self) -> Option<LoadedGraphic> {
        match self {
            Self::Graphic(graphic) => Some(*graphic),
        }
    }

    /// The asset the item keeps in the document while it waits.
    pub fn asset(&self) -> Option<AssetId> {
        self.as_graphic().map(|g| g.asset)
    }

    /// The file it was read from.
    pub fn name<'a>(&'a self, doc: &'a Document) -> &'a str {
        match self {
            Self::Graphic(graphic) => doc.assets.get(&graphic.asset).map_or("", |a| a.name.as_str()),
        }
    }

    /// Whether it can still be placed into `doc`: Undo may have taken its asset away.
    pub(crate) fn is_in(&self, doc: &Document) -> bool {
        match self {
            Self::Graphic(graphic) => doc.assets.contains_key(&graphic.asset),
        }
    }

    fn cursor(&self, count: usize) -> LoadedCursor {
        match self {
            Self::Graphic(graphic) => LoadedCursor { kind: LoadedKind::Graphic { pages: graphic.pages }, size: graphic.size, count },
        }
    }
}

impl crate::Session {
    /// What the place cursor holds, as its tool sees it.
    pub fn loaded_cursor(&self) -> Option<LoadedCursor> {
        let count = self.loaded_queue.len().saturating_add(usize::from(self.loaded.is_some()));
        match self.waiting_caption() {
            Some(caption) => Some(LoadedCursor { kind: LoadedKind::Caption, size: caption.size, count }),
            None => self.loaded.as_ref().map(|item| item.cursor(count)),
        }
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

    /// A command may have taken the picture of a waiting caption away.
    pub(crate) fn drop_stale_caption(&mut self) {
        if self.pending_caption.is_some() && self.waiting_caption().is_none() {
            self.end_caption();
        }
    }
}
