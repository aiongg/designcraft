//! Don't Include Profiles (`output.profiles` `none`): a placed picture goes in without the profile
//! it is read with, its numbers as they are.
//!
//! The profile is taken off the picture before anything writes it, so every way a picture goes in
//! (passed through, downsampled, cropped, as JPEG) leaves it out. A picture that Output converts
//! keeps the profile until then, as it is converted from it.

use std::sync::Arc;

use craft_cms::{Builtin, ColorSpace, Profile};
use designcraft_color::cms::Cms;
use designcraft_images::colour::{DisplayColour, ImageKind, MAX_ICC_BYTES, ReadAs, SourceChoice, image_kind, usable_embedded_icc};

use super::images::{ImageColour, OwnProfile, embedded_icc, encode_png, is_grey, needs_srgb_conversion};
use super::{AssetId, Exporter};
use crate::ColorConversion;

/// A picture as the export takes it on.
#[derive(Clone)]
pub(super) struct Bare {
    data: Arc<Vec<u8>>,
    colour: ImageColour,
    /// Whether the profile left out gave its numbers other colours than they have without one.
    differs: bool,
}

impl Exporter<'_> {
    /// `data`, the picture of asset `id` read as `colour`, without its profile when the export
    /// leaves profiles out, else as it is.
    pub(super) fn without_profile(&mut self, id: AssetId, data: Arc<Vec<u8>>, colour: &ImageColour) -> (Arc<Vec<u8>>, ImageColour) {
        if !crate::profiles::leaves_out(self.opts) {
            return (data, colour.clone());
        }
        let key = (id, colour.key());
        if let Some(bare) = self.bare.get(&key) {
            return (bare.data.clone(), bare.colour.clone());
        }
        let bare = self.bared(&data, colour).unwrap_or_else(|| Bare { data, colour: colour.clone(), differs: false });
        self.bare.insert(key, bare.clone());
        (bare.data, bare.colour)
    }

    /// [`Self::without_profile`]; `None` for a picture that stays as it is.
    fn bared(&self, data: &Arc<Vec<u8>>, colour: &ImageColour) -> Option<Bare> {
        let kind = image_kind(data)?;
        let cmyk = kind == ImageKind::Cmyk;
        let rgb = !cmyk && kind != ImageKind::Gray && !is_grey(data);
        let jpeg = craft_image_codecs::detect(data) == Some(craft_image_codecs::Format::Jpeg);
        // PDF/X-4 takes RGB only with a profile; RGB-only output takes CMYK as sRGB pixels.
        if (rgb && self.opts.standard.is_pdfx()) || (cmyk && self.rgb_only) || (!jpeg && designcraft_images::too_large_to_decode(data)) {
            return None;
        }
        let stored = colour.own == OwnProfile::Stored;
        // An RGB Photoshop file goes in as sRGB pixels, its profile applied.
        if rgb && stored && designcraft_images::is_psd(data) {
            return None;
        }
        let read_with = match &colour.own {
            OwnProfile::Stored if jpeg => craft_image_codecs::jpeg_inks::jpeg_icc_profile(data).map(Arc::new),
            OwnProfile::Stored if designcraft_images::is_psd(data) => usable_embedded_icc(data, kind).map(Arc::new),
            OwnProfile::Stored => embedded_icc(data).map(Arc::new),
            OwnProfile::Icc(icc) | OwnProfile::DocumentRgb(icc) => Some(icc.clone()),
            OwnProfile::Untagged => None,
        };
        if let Some(conv) = self.to_cmyk.as_deref() {
            // The stored inks of a TIFF or Photoshop file are taken for the document's.
            let icc = read_with.as_deref().filter(|_| jpeg || !stored).map(Vec::as_slice);
            if rgb || (cmyk && conv.cmyk_transform_as(icc, colour.intent).is_some()) {
                return None;
            }
        }
        if rgb
            && self.srgb
            && self.opts.output.conversion == ColorConversion::Destination
            && let Some(png) = read_with.as_deref().and_then(|icc| srgb_pixels(data, icc, colour, &self.cms))
        {
            return Some(Bare { data: Arc::new(png), colour: ImageColour::STORED, differs: false });
        }
        // The document's profile is no picture's own.
        let own = read_with.filter(|_| !matches!(colour.own, OwnProfile::DocumentRgb(_)));
        let press = self.to_cmyk.as_deref().map_or(&*self.cms, |conv| conv.destination());
        let space = match kind {
            ImageKind::Cmyk => ColorSpace::Cmyk,
            _ if rgb => ColorSpace::Rgb,
            _ => ColorSpace::Gray,
        };
        let differs = own.is_some_and(|icc| differs(&icc, space, press));
        // The stored inks of a TIFF or Photoshop file are written without a profile.
        if cmyk && !jpeg && stored {
            return Some(Bare { data: data.clone(), colour: colour.clone(), differs });
        }
        let clean = without_icc(data);
        // What can't be written again is read as a picture whose profile is ignored.
        let own = if colour.intent.is_some() || clean.is_none() { OwnProfile::Untagged } else { OwnProfile::Stored };
        Some(Bare { data: clean.unwrap_or_else(|| data.clone()), colour: ImageColour { own, intent: colour.intent }, differs })
    }

    /// One warning for the pictures that look different without the profile left out.
    pub(super) fn warn_left_out_profiles(&mut self) {
        let pictures: std::collections::HashSet<AssetId> = self.bare.iter().filter(|(_, bare)| bare.differs).map(|((id, _), _)| *id).collect();
        match pictures.len() {
            0 => {}
            1 => self.warn("1 picture is written without its color profile (Don't Include Profiles), so its colors may look different"),
            n => self
                .warn(format!("{n} pictures are written without their color profiles (Don't Include Profiles), so their colors may look different")),
        }
    }
}

/// Whether numbers of `space` that `icc` describes look different without it: RGB is then taken for
/// sRGB, gray for a plain gray ramp and CMYK for the inks of `press`. Not when `icc` can't be read
/// or is of another space: nothing used it.
fn differs(icc: &[u8], space: ColorSpace, press: &Cms) -> bool {
    if space == ColorSpace::Rgb {
        return needs_srgb_conversion(icc);
    }
    if icc.len() > MAX_ICC_BYTES {
        return false;
    }
    Profile::parse(icc).ok().filter(|p| p.color_space == space).is_some_and(|p| {
        if space == ColorSpace::Cmyk {
            press.cmyk_icc_profile().is_none_or(|inks| !p.same_colors(&inks))
        } else {
            ![Builtin::SGray, Builtin::GrayGamma22].into_iter().any(|ramp| p.same_colors(ramp.profile()))
        }
    })
}

/// The RGB picture `data`, read with `icc` and the intent of `colour`, as a PNG of sRGB pixels.
/// `None` when its numbers are sRGB already, and when it can't be converted.
fn srgb_pixels(data: &[u8], icc: &[u8], colour: &ImageColour, cms: &Cms) -> Option<Vec<u8>> {
    if !needs_srgb_conversion(icc) {
        return None;
    }
    let choice = SourceChoice::Profile(Arc::new(Profile::parse(icc).ok()?));
    let read = ReadAs { choice, intent: colour.intent.map(craft_cms::Intent::from) };
    let rgba = designcraft_images::decode_rgba_in(data, &read, &DisplayColour::of(cms))?;
    encode_png(&image::DynamicImage::ImageRgba8(rgba), false, None)
}

/// The picture file `data` without its profile: a JPEG with its scan as it is, another file as it
/// is when it has none, else as a PNG of its own numbers. `None` when that can't be made: a CMYK
/// file but a JPEG, an RGB Photoshop file, a damaged one.
fn without_icc(data: &Arc<Vec<u8>>) -> Option<Arc<Vec<u8>>> {
    use craft_image_codecs::{Format, Image, SampleType};
    if craft_image_codecs::detect(data) == Some(Format::Jpeg) {
        return craft_image_codecs::jpeg_inks::jpeg_without_icc(data)
            .map(|bare| if bare.len() == data.len() { data.clone() } else { Arc::new(bare) });
    }
    if designcraft_images::is_psd(data) {
        let (grey, _) = designcraft_images::decode_grey_psd_with_profile(data)?;
        return encode_png(&image::DynamicImage::ImageRgba8(grey), true, None).map(Arc::new);
    }
    let img = craft_image_codecs::decode(data).ok()?;
    if img.layout().is_cmyk() {
        return None;
    }
    if img.icc.is_none() {
        return Some(data.clone());
    }
    let (layout, (w, h)) = (img.layout(), img.dimensions());
    let sample = if img.sample_type() == SampleType::U16 { SampleType::U16 } else { SampleType::U8 };
    let samples = img.convert(layout, sample).into_data();
    // A new image, as the decoded one is upright and its metadata may still ask for a turn.
    let bare = Image::from_raw(w, h, layout, sample, samples).ok()?;
    craft_image_codecs::encode(&bare, Format::Png, &Default::default()).ok().map(Arc::new)
}
