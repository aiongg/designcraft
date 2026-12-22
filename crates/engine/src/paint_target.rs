//! What a colour dropped at a point of a spread lands on: the object under the point and whether its
//! fill or its stroke takes the colour. The canvas's drop and `document.hit` both ask here.

use designcraft_compose::Cache;
use designcraft_doc::{AnchoredSel, Document, ItemId, SpreadRef};
use designcraft_geom::{Affine, Point};

/// How far from an object's outline, in screen pixels at 100 %, a drop still lands on its edge
/// (beside half the stroke's weight).
pub const EDGE_PX: f64 = 4.0;

/// Where and how a drop is tested.
#[derive(Clone, Copy, Debug)]
pub struct PaintProbe {
    pub spread: SpreadRef,
    /// In spread space.
    pub at: Point,
    /// The edge tolerance in spread points ([`EDGE_PX`] over the zoom).
    pub tol: f64,
    /// Only what prints is shown (Preview, Bleed and Slug modes).
    pub printing: bool,
}

/// The object a drop colours.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PaintTarget {
    /// The object: a spread item, a group's member, an object anchored in text or a member of one.
    pub id: ItemId,
    /// The anchored object `id` is, or is a member of.
    pub anchored: Option<AnchoredSel>,
    /// Whether its stroke takes the colour, else its fill.
    pub stroke: bool,
    /// The object's own space → spread space.
    pub to_spread: Affine,
}

/// What is under the point.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PaintHit {
    /// No object, or one that shows nothing there.
    Empty,
    /// The object in front is locked, or something that holds it is: it is refused, and the drop is
    /// not handed to what is behind it.
    Locked(ItemId),
    Target(PaintTarget),
}

/// What a drop at `probe` lands on.
pub fn paint_target(_doc: &Document, _cache: &Cache, _probe: PaintProbe) -> PaintHit {
    PaintHit::Empty
}
