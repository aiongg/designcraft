//! [`FlattenerSettings`]: how transparent artwork becomes opaque artwork on output.

use serde::{Deserialize, Serialize};

/// The settings one flattening runs with. Presets store them, a spread may carry its own, and
/// the exporter applies them. Out-of-range values are refused by [`FlattenerSettings::check`],
/// never clamped, so a typo in a script doesn't change the output unnoticed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct FlattenerSettings {
    /// How much of the overlapping artwork stays vector, 0 to 100 ([`Self::max_regions`]).
    pub raster_vector_balance: u32,
    /// Resolution of the other rasterised regions.
    pub line_art_ppi: u32,
    /// Resolution of rasterised regions that a gradient, mesh, function shading or soft mask (soft
    /// shadows, glows, feathers) reaches: more doesn't improve those.
    pub gradient_ppi: u32,
    /// Outline all text on a page with transparency, also where nothing overlaps it.
    pub outline_text: bool,
    /// Outline all strokes on a page with transparency.
    pub outline_strokes: bool,
    /// Clip a rasterised region's picture to the region's outline. Off, the picture fills the
    /// region's bounding rectangle and replaces the vector artwork inside it.
    pub clip_complex_regions: bool,
}

impl Default for FlattenerSettings {
    fn default() -> Self {
        Self {
            raster_vector_balance: 75,
            line_art_ppi: 300,
            gradient_ppi: 150,
            outline_text: false,
            outline_strokes: false,
            clip_complex_regions: true,
        }
    }
}

impl FlattenerSettings {
    pub const MIN_PPI: u32 = 36;
    pub const MAX_PPI: u32 = 2400;

    /// Both resolutions at `ppi`, rounded and brought into range, and the rest at the defaults:
    /// what a plain number in `flatten` means.
    pub fn from_ppi(ppi: f64) -> Self {
        // `as` saturates and turns NaN into 0, which the clamp then raises.
        let ppi = (ppi.round() as u32).clamp(Self::MIN_PPI, Self::MAX_PPI);
        Self { line_art_ppi: ppi, gradient_ppi: ppi, ..Self::default() }
    }

    /// Refuses the first field that is out of range, by its JSON name.
    pub fn check(&self) -> Result<(), String> {
        if self.raster_vector_balance > 100 {
            return Err("`rasterVectorBalance`: 0 to 100".into());
        }
        for (name, ppi) in [("lineArtPpi", self.line_art_ppi), ("gradientPpi", self.gradient_ppi)] {
            if !(Self::MIN_PPI..=Self::MAX_PPI).contains(&ppi) {
                return Err(format!("`{name}`: {} to {}", Self::MIN_PPI, Self::MAX_PPI));
            }
        }
        Ok(())
    }

    /// The most regions one group of overlapping objects may be cut into; a group that needs
    /// more is rasterised whole. 0 rasterises every transparent group.
    pub fn max_regions(&self) -> usize {
        match self.raster_vector_balance.min(100) {
            0 => 0,
            b => 10_f64.powf(f64::from(b) / 20.0).round() as usize,
        }
    }
}

/// How one spread is flattened when it doesn't follow the output's preset
/// ([`Spread::flatten`](crate::Spread::flatten)).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "mode", rename_all = "camelCase")]
pub enum SpreadFlatten {
    /// Its objects are output without their transparency.
    None,
    /// It is flattened with settings of its own.
    Custom { settings: FlattenerSettings },
}

impl SpreadFlatten {
    pub fn id(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Custom { .. } => "custom",
        }
    }

    /// Reads a stored value. One this build doesn't know, or with settings out of range, reads as
    /// no override, so the document still opens.
    pub(crate) fn read<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<Self>, D::Error> {
        let stored = serde_json::Value::deserialize(d)?;
        Ok(serde_json::from_value::<Self>(stored).ok().filter(|f| match f {
            Self::None => true,
            Self::Custom { settings } => settings.check().is_ok(),
        }))
    }
}
