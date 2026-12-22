//! Rendered pages as exported image files: the colour space a file stores its pixels in, and the
//! print resolution it records.

pub use craft_image_codecs::TiffCompression;
use craft_image_codecs::raw_metadata::{SrgbRenderingIntent, with_png_srgb};
use craft_image_codecs::{ChannelLayout, EncodeOptions, Format, Image, JpegFormat};

use crate::Rendered;

/// The colour space an exported image stores its pixels in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ImageColor {
    /// Display sRGB, as rendered.
    #[default]
    Rgb,
    /// Ink values in the working CMYK space of the colour settings. Not for PNG.
    Cmyk,
    /// One lightness value per pixel.
    Gray,
}

/// How an image file is written.
#[derive(Clone, Copy, Debug)]
pub struct ImageFileOptions {
    /// The print resolution `(x, y)` in ppi the file records.
    pub dpi: Option<(f64, f64)>,
    /// 1–100.
    pub jpeg_quality: u8,
    pub jpeg_progressive: bool,
    pub tiff_compression: TiffCompression,
    /// Embed the colour profile the pixels are in.
    pub embed_profile: bool,
}

/// Grey of an sRGB colour, from its gamma-encoded values (Rec. 601 luma, as most image editors'
/// grayscale conversion).
fn luma([r, g, b]: [u8; 3]) -> u8 {
    ((u32::from(r) * 299 + u32::from(g) * 587 + u32::from(b) * 114 + 500) / 1000) as u8
}

impl Rendered {
    /// Opaque RGB: pixels laid over white.
    fn rgb_on_white(&self, label: &str) -> Option<Vec<u8>> {
        let rgba = self.straight_rgba_padded(label)?;
        Some(
            rgba.as_chunks::<4>()
                .0
                .iter()
                .flat_map(|p| {
                    let a = u32::from(p[3]);
                    let mix = |c: u8| ((u32::from(c) * a + 255 * (255 - a)) / 255) as u8;
                    [mix(p[0]), mix(p[1]), mix(p[2])]
                })
                .collect(),
        )
    }

    fn encoded(&self, mut img: Image, dpi: Option<(f64, f64)>, format: Format, options: &EncodeOptions) -> Result<Vec<u8>, String> {
        if let Some((x, y)) = dpi.filter(|(x, y)| x.is_finite() && *x > 0.0 && y.is_finite() && *y > 0.0) {
            img.meta.dpi = Some((x as f32, y as f32));
        }
        craft_image_codecs::encode(&img, format, options).map_err(|e| e.to_string())
    }

    /// A PNG in `color` (RGB or grey; alpha is kept) that records `(x, y)` ppi as its print
    /// resolution. RGB is marked as sRGB.
    pub fn to_png_with_dpi(&self, color: ImageColor, dpi: Option<(f64, f64)>) -> Result<Vec<u8>, String> {
        if color == ImageColor::Cmyk {
            return Err("PNG has no CMYK".into());
        }
        let img = self.with_alpha(color, false, "PNG encode")?;
        let png = self.encoded(img, dpi, Format::Png, &EncodeOptions::default())?;
        if color != ImageColor::Rgb {
            return Ok(png);
        }
        with_png_srgb(&png, SrgbRenderingIntent::RelativeColorimetric, png.len() + 64).map_err(|e| e.to_string())
    }

    /// A JPEG in `color`, laid over white. CMYK is converted into the CMYK profile of `cms` (the
    /// colour context of the document exported).
    pub fn to_jpeg_with(&self, color: ImageColor, cms: &designcraft_color::cms::Cms, o: &ImageFileOptions) -> Result<Vec<u8>, String> {
        let img = self.opaque(color, cms, o.embed_profile, "JPEG encode")?;
        let jpeg_format = if o.jpeg_progressive { JpegFormat::Progressive } else { JpegFormat::Baseline };
        self.encoded(img, o.dpi, Format::Jpeg, &EncodeOptions { jpeg_quality: o.jpeg_quality.clamp(1, 100), jpeg_format, ..Default::default() })
    }

    /// A TIFF in `color`, 8 bits a channel. With `transparent` the alpha is kept (RGB and grey
    /// only), else the pixels are laid over white.
    pub fn to_tiff_with(
        &self,
        color: ImageColor,
        transparent: bool,
        cms: &designcraft_color::cms::Cms,
        o: &ImageFileOptions,
    ) -> Result<Vec<u8>, String> {
        let img = if transparent {
            self.with_alpha(color, o.embed_profile, "TIFF encode")?
        } else {
            self.opaque(color, cms, o.embed_profile, "TIFF encode")?
        };
        self.encoded(img, o.dpi, Format::Tiff, &EncodeOptions { tiff_compression: o.tiff_compression, ..Default::default() })
    }

    /// The pixels in `color` with their alpha, not multiplied into the colour.
    fn with_alpha(&self, color: ImageColor, embed: bool, label: &str) -> Result<Image, String> {
        let rgba = self.straight_rgba_padded(label).ok_or("the image is empty or too large")?;
        let (layout, data, icc) = match color {
            ImageColor::Rgb => (ChannelLayout::Rgba, rgba, Some(designcraft_images::colour::srgb_profile())),
            ImageColor::Gray => (ChannelLayout::GrayA, rgba.as_chunks::<4>().0.iter().flat_map(|p| [luma([p[0], p[1], p[2]]), p[3]]).collect(), None),
            ImageColor::Cmyk => return Err("a CMYK image has no transparency".into()),
        };
        let mut img = Image::from_u8(self.width, self.height, layout, data).map_err(|e| e.to_string())?;
        img.icc = icc.filter(|_| embed);
        Ok(img)
    }

    /// A PNG laid over white, without an alpha channel.
    pub fn to_opaque_png(&self) -> Result<Vec<u8>, String> {
        let rgb = self.rgb_on_white("PNG encode").ok_or("the image is empty or too large")?;
        let img = Image::from_u8(self.width, self.height, ChannelLayout::Rgb, rgb).map_err(|e| e.to_string())?;
        self.encoded(img, None, Format::Png, &EncodeOptions::default())
    }

    /// The pixels over white in `color`, with the profile they are in when `embed` asks for it.
    /// Grey has none.
    fn opaque(&self, color: ImageColor, cms: &designcraft_color::cms::Cms, embed: bool, label: &str) -> Result<Image, String> {
        let rgb = self.rgb_on_white(label).ok_or("the image is empty or too large")?;
        // The RGB copy is let go as soon as the converted one exists: a page holds at most the
        // rendered pixels, one copy and the encoder's buffers.
        let (layout, data, icc) = match color {
            ImageColor::Rgb => (ChannelLayout::Rgb, rgb, Some(designcraft_images::colour::srgb_profile())),
            ImageColor::Gray => {
                let grey = rgb.as_chunks::<3>().0.iter().map(|p| luma(*p)).collect();
                (ChannelLayout::Gray, grey, None)
            }
            ImageColor::Cmyk => {
                let (inks, by_profile) = designcraft_images::colour::srgb_to_cmyk8(&rgb, cms).ok_or("the CMYK image could not be allocated")?;
                // A profile the conversion did not use does not describe these inks.
                let icc = if by_profile { cms.cmyk_icc_profile().map(|p| p.to_bytes().to_vec()) } else { None };
                (ChannelLayout::Cmyk, inks, icc)
            }
        };
        let mut img = Image::from_u8(self.width, self.height, layout, data).map_err(|e| e.to_string())?;
        img.icc = icc.filter(|_| embed);
        Ok(img)
    }
}
