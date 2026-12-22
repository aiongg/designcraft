//! What the place cursor holds between File › Place and the click that places it, and the names
//! of the undo steps Place makes.

use designcraft_doc::AssetId;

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
}
