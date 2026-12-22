//! How the import options of a placed PNG change its pixels. Every reader of a placed file goes
//! through [`PngRead`]: a decode takes it in [`crate::colour::ReadAs`], and an export that writes
//! the file itself writes [`PngRead::reencoded`].

use craft_image_codecs::{Format, Image, SampleType};
use designcraft_doc::{Asset, ImportOptions, PngBackground};

use crate::png_facts::is_png;

/// A placed PNG's import options, for a file they change.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PngRead {
    transparency: bool,
    background: PngBackground,
    gamma: Option<f64>,
    /// The bytes read are the asset's preview, made from the PNG as stored: a PNG or a JPEG that
    /// keeps no colour where the file is see-through.
    preview: bool,
}

/// What becomes of see-through pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Alpha {
    /// They stay see-through.
    Live,
    /// They show the colour stored under them.
    Ignored,
    /// They are put on this colour, given in the file's own values, 0 to 1.
    Over([f32; 3]),
}

impl PngRead {
    /// How `options` read a PNG; `None` when they read it as stored.
    pub fn of(options: &ImportOptions) -> Option<Self> {
        options.changes_png().then(|| Self {
            transparency: options.png_transparency,
            background: options.png_background,
            gamma: options.gamma(),
            preview: false,
        })
    }

    /// How the preview of `asset`, a PNG, is read: as the options read the file, as far as the
    /// preview's pixels allow. `None` for another kind of asset too.
    pub fn of_preview(asset: &Asset) -> Option<Self> {
        Self::of(asset.import_options()).filter(|_| asset.mime == "image/png").map(|read| Self { preview: true, ..read })
    }

    /// The preview of a page that lies on opaque white.
    pub(crate) const ON_PAPER: Self = Self { transparency: true, background: PngBackground::White, gamma: None, preview: true };

    /// Whether these options are for `bytes`: only a PNG has them, and its preview.
    fn is_for(&self, bytes: &[u8]) -> bool {
        self.preview || is_png(bytes)
    }

    fn alpha(&self, bytes: &[u8]) -> Alpha {
        const WHITE: Alpha = Alpha::Over([1.0; 3]);
        match self.background {
            // The colour under a see-through pixel is lost in a preview.
            _ if !self.transparency => {
                if self.preview {
                    WHITE
                } else {
                    Alpha::Ignored
                }
            }
            PngBackground::None => Alpha::Live,
            PngBackground::White => WHITE,
            // A file that names no colour stays see-through.
            PngBackground::File => {
                crate::png_facts(bytes).and_then(|f| f.background).map_or(Alpha::Live, |c| Alpha::Over(c.map(|v| f32::from(v) / 255.0)))
            }
        }
    }

    /// Whether every pixel of `bytes` is opaque when read this way.
    pub fn makes_opaque(&self, bytes: &[u8]) -> bool {
        self.is_for(bytes) && self.alpha(bytes) != Alpha::Live
    }

    /// Whether `bytes` read this way can look other than as stored.
    pub fn changes(&self, bytes: &[u8]) -> bool {
        if !self.is_for(bytes) {
            return false;
        }
        match crate::png_facts(bytes) {
            // Black and white stay so at any gamma. Made opaque, the image is a greyscale one,
            // whose white covers what is beneath it.
            Some(_) if crate::is_bitmap(bytes) => self.makes_opaque(bytes),
            Some(facts) => self.gamma.is_some() || facts.transparency && self.makes_opaque(bytes),
            None => self.gamma.is_some(),
        }
    }

    /// Change `image`, decoded from `bytes`: its own colour values, before any colour management.
    pub(crate) fn apply(&self, image: &mut Image, bytes: &[u8]) {
        let layout = image.layout();
        if !self.is_for(bytes) || !(layout.is_gray() || layout.is_rgb()) {
            return;
        }
        let (channels, colours) = (layout.channels(), layout.color_channels());
        match image.sample_type() {
            SampleType::U8 => self.apply_to(image.data_mut().as_chunks_mut::<1>().0, channels, colours, bytes),
            SampleType::U16 => self.apply_to(image.data_mut().as_chunks_mut::<2>().0, channels, colours, bytes),
            // No PNG holds floating-point samples.
            SampleType::F16 | SampleType::F32 => {}
        }
    }

    /// [`PngRead::apply`] for 8-bit RGBA pixels.
    pub(crate) fn apply_rgba(&self, pixels: &mut image::RgbaImage, bytes: &[u8]) {
        if self.is_for(bytes) {
            self.apply_to(pixels.as_chunks_mut::<1>().0, 4, 3, bytes);
        }
    }

    /// Change the pixels in `samples`: `channels` samples each, the first `colours` of them the
    /// colour and the next one, if any, the alpha.
    ///
    /// The order is the one the PNG specification gives for showing a picture: a sample becomes
    /// light (`c ^ gamma`), a see-through pixel's light is blended with the background's, taken
    /// from the same values, and the sum is encoded for a display of gamma 2.2. An opaque pixel
    /// so becomes `c ^ (gamma / 2.2)`. Blending the encoded values would darken soft edges.
    fn apply_to<S: Sample>(&self, samples: &mut [S], channels: usize, colours: usize, bytes: &[u8]) {
        const DISPLAY: f32 = ImportOptions::NEUTRAL_GAMMA as f32;
        let alpha = if channels > colours { self.alpha(bytes) } else { Alpha::Live };
        let gamma = self.gamma.map(|g| g as f32);
        let light = gamma.unwrap_or(DISPLAY);
        let table = |power: f32| (0..=S::MAX).map(move |v| S::of(v).unit().powf(power));
        let shown: Option<Vec<S>> = gamma.map(|g| table(g / DISPLAY).map(S::from_unit).collect());
        let (lights, under): (Vec<f32>, [f32; 3]) = match alpha {
            Alpha::Over(c) => (table(light).collect(), c.map(|v| v.powf(light))),
            Alpha::Live | Alpha::Ignored => (Vec::new(), [0.0; 3]),
        };
        let at = |v: S| usize::from(v.value());
        for px in samples.chunks_exact_mut(channels.max(1)) {
            let (colour, rest) = px.split_at_mut(colours.min(channels));
            let a = rest.first().map_or(1.0, |a| a.unit());
            if a < 1.0 && matches!(alpha, Alpha::Over(_)) {
                for (s, under) in colour.iter_mut().zip(under) {
                    let over = lights.get(at(*s)).copied().unwrap_or_default();
                    *s = S::from_unit((over * a + under * (1.0 - a)).powf(1.0 / DISPLAY));
                }
            } else if let Some(shown) = &shown {
                for s in colour {
                    *s = shown.get(at(*s)).copied().unwrap_or(*s);
                }
            }
            if alpha != Alpha::Live
                && let Some(a) = rest.first_mut()
            {
                *a = S::of(S::MAX);
            }
        }
    }

    /// `bytes` as a PNG file of the pixels shown, with its colour profile and resolution: opaque
    /// when they all are. `None` when nothing changes, and for a file that can't be decoded.
    pub fn reencoded(&self, bytes: &[u8]) -> Option<Vec<u8>> {
        if !self.changes(bytes) || crate::too_large_to_decode(bytes) {
            return None;
        }
        let mut image = craft_image_codecs::decode_with(bytes, &crate::decode_options()).ok()?;
        self.apply(&mut image, bytes);
        let layout = image.layout();
        if layout.has_alpha() && self.makes_opaque(bytes) {
            image = image.convert(layout.without_alpha(), image.sample_type());
        }
        craft_image_codecs::encode(&image, Format::Png, &Default::default()).ok()
    }
}

/// One stored sample, native-endian.
trait Sample: Copy {
    const MAX: u16;
    fn value(self) -> u16;
    fn of(value: u16) -> Self;

    /// 0 to 1.
    fn unit(self) -> f32 {
        f32::from(self.value()) / f32::from(Self::MAX)
    }

    fn from_unit(v: f32) -> Self {
        Self::of((v.clamp(0.0, 1.0) * f32::from(Self::MAX)).round() as u16)
    }
}

impl Sample for [u8; 1] {
    const MAX: u16 = 255;
    fn value(self) -> u16 {
        u16::from(self[0])
    }
    fn of(value: u16) -> Self {
        [value.min(Self::MAX) as u8]
    }
}

impl Sample for [u8; 2] {
    const MAX: u16 = u16::MAX;
    fn value(self) -> u16 {
        u16::from_ne_bytes(self)
    }
    fn of(value: u16) -> Self {
        value.to_ne_bytes()
    }
}
