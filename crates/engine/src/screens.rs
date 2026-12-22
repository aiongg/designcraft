//! Screen rulings: which halftone frequencies suit which work, and which ones a plate resolution
//! can draw.

use std::ops::RangeInclusive;

/// A common screen ruling, in lines per inch, and the work it is used for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ruling {
    pub lpi: f64,
    pub used_for: &'static str,
}

pub const RULINGS: [Ruling; 4] = [
    Ruling { lpi: 65.0, used_for: "coarse" },
    Ruling { lpi: 85.0, used_for: "newspaper" },
    Ruling { lpi: 133.0, used_for: "four-colour magazine" },
    Ruling { lpi: 177.0, used_for: "very fine work" },
];

/// The resolutions plates are made at, in dpi.
pub const RESOLUTIONS: RangeInclusive<f64> = 150.0..=2400.0;
/// Up to this resolution, in dpi, a printer does best with [`LOW_RESOLUTION_RULINGS`].
pub const LOW_RESOLUTION: f64 = 600.0;
/// The rulings for a low-resolution printer, in lines per inch.
pub const LOW_RESOLUTION_RULINGS: RangeInclusive<f64> = 53.0..=85.0;

/// Pixels a halftone cell needs a side for 65 grey levels, enough for smooth tints.
const FINE_CELL: f64 = 8.0;

/// The tints a halftone cell can show at `dpi` and `lpi`, no ink included.
pub fn grey_levels(dpi: f64, lpi: f64) -> u32 {
    ((dpi / lpi).powi(2) + 1.0) as u32
}

/// Whether plates at `dpi` show smooth tints with a screen of `lpi`.
pub fn is_fine(dpi: f64, lpi: f64) -> bool {
    dpi / lpi >= FINE_CELL
}
