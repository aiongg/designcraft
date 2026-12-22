//! The spot inks a placed file carries, as stored on its asset.

use serde::{Deserialize, Serialize};

/// A spot ink a placed file paints with.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PlacedSpot {
    pub name: String,
    #[serde(flatten)]
    pub color: SpotColor,
}

/// How a spot ink looks at 100 %. Not a [`crate::color::Color`]: a stored Lab colour makes a
/// document need a newer file version, which a placed file must not do.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SpotColor {
    /// Ink amounts, 0 to 1.
    Cmyk([f32; 4]),
    /// CIE L*a*b* (D50).
    Lab([f32; 3]),
}
