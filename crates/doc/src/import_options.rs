//! Import options that change how a placed file is read: they belong to the asset, because every
//! placement of it shows the same pixels or page.

use std::hash::{DefaultHasher, Hash, Hasher};

use serde::{Deserialize, Serialize};

use crate::SourceKey;

/// What Update does with a placement's own choice of visible layers.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum UpdateLayers {
    /// The placement keeps its choice.
    #[default]
    Keep,
    /// The layers show as the updated file saves them.
    File,
}

impl UpdateLayers {
    /// The name commands use.
    pub fn name(self) -> &'static str {
        match self {
            Self::Keep => "keep",
            Self::File => "file",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        [Self::Keep, Self::File].into_iter().find(|v| v.name() == name)
    }
}

/// What a PNG's transparent pixels are put on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PngBackground {
    /// They stay transparent.
    #[default]
    None,
    White,
    /// The background colour the file names (its `bKGD` chunk).
    File,
}

impl PngBackground {
    /// The name commands use.
    pub fn name(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::White => "white",
            Self::File => "file",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        [Self::None, Self::White, Self::File].into_iter().find(|v| v.name() == name)
    }
}

/// How a placed file is read ([`crate::Asset::import`]). The default reads it as it is stored.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ImportOptions {
    /// A PDF page's paper is transparent; else it is opaque white.
    #[serde(skip_serializing_if = "is_true")]
    pub pdf_transparent: bool,
    #[serde(skip_serializing_if = "is_default")]
    pub update_layers: UpdateLayers,
    /// A PNG's transparency counts; else every pixel is opaque.
    #[serde(skip_serializing_if = "is_true")]
    pub png_transparency: bool,
    #[serde(skip_serializing_if = "is_default")]
    pub png_background: PngBackground,
    /// The gamma a PNG's colours are corrected by ([`ImportOptions::gamma`]).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub png_gamma: Option<f64>,
    /// The layer comp the placement's layers were chosen by.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub layer_comp: Option<String>,
}

impl ImportOptions {
    /// The gamma values a PNG can be corrected by.
    pub const GAMMA: std::ops::RangeInclusive<f64> = 0.01..=3.0;
    /// The gamma that leaves a picture as it is.
    pub const NEUTRAL_GAMMA: f64 = 2.2;

    /// The default options, for an asset without its own.
    pub const STORED: Self = Self {
        pdf_transparent: true,
        update_layers: UpdateLayers::Keep,
        png_transparency: true,
        png_background: PngBackground::None,
        png_gamma: None,
        layer_comp: None,
    };

    /// The gamma to correct by: `None` for none, for one that changes nothing, and for one out of
    /// range (a damaged file).
    pub fn gamma(&self) -> Option<f64> {
        self.png_gamma.filter(|g| Self::GAMMA.contains(g) && (g - Self::NEUTRAL_GAMMA).abs() > 1e-9)
    }

    /// Whether a PNG read with these options looks other than it is stored.
    pub fn changes_png(&self) -> bool {
        !self.png_transparency || self.png_background != PngBackground::None || self.gamma().is_some()
    }

    /// Tells apart the pixels different options read from one PNG, for caches of them: 0 when it
    /// is read as stored.
    pub fn png_key(&self) -> u64 {
        if !self.changes_png() {
            return 0;
        }
        let mut h = DefaultHasher::new();
        (self.png_transparency, self.png_background, self.gamma().map(f64::to_bits)).hash(&mut h);
        h.finish().max(1)
    }
}

impl Default for ImportOptions {
    fn default() -> Self {
        Self::STORED
    }
}

impl crate::Asset {
    /// How the file is read, the defaults included.
    pub fn import_options(&self) -> &ImportOptions {
        static STORED: ImportOptions = ImportOptions::STORED;
        self.import.as_deref().unwrap_or(&STORED)
    }

    /// Read the file with `options`. The defaults are kept as `None`, so that assets read the same
    /// way compare equal.
    pub fn set_import(&mut self, options: ImportOptions) {
        self.import = (options != ImportOptions::STORED).then(|| Box::new(options));
    }

    /// Whether a placed PDF page lies on opaque white, which covers what is beneath it.
    pub fn opaque_paper(&self) -> bool {
        self.mime == "application/pdf" && !self.import_options().pdf_transparent
    }

    /// The key of the pixels this asset shows: that of its data, mixed with the options that
    /// change how a PNG is read.
    pub fn pixels_key(&self) -> SourceKey {
        match self.import_options().png_key() {
            0 => self.data.key(),
            options => self.data.key().read_as(options),
        }
    }
}

fn is_true(v: &bool) -> bool {
    *v
}

fn is_default<T: Default + PartialEq>(v: &T) -> bool {
    *v == T::default()
}
