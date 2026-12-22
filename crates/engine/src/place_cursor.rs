//! What the place cursor holds between File › Place and the click that places it, and the names
//! of the undo steps Place makes.

use designcraft_doc::{AssetId, Document};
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
        self.loaded.as_ref().map(|item| item.cursor(self.loaded_queue.len().saturating_add(1)))
    }
}
