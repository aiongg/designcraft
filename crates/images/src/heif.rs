//! HEIC/HEIF photos. The decoder (`craft-heif`, behind this crate's `heif` feature) is left out of
//! a default build, because distributing an HEVC decoder is a patent decision for whoever builds
//! the packages. Without it the files are still recognised, so a refusal can say what is missing.

use craft_image_codecs::Format;

/// Why a HEIC/HEIF file has no usable size.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HeifError {
    /// This build has no decoder.
    NotInBuild,
    /// The picture (this size, upright) takes more than 512 MB decoded.
    TooLarge(u32, u32),
    /// The decoder's reason: a damaged file, or a kind of HEIF it doesn't read.
    Unreadable(String),
}

/// The largest decoded picture, counted as RGBA at the file's own depth (8 or 16 bits a sample).
/// The decoder works in 16-bit samples, and in 32-bit float ones for high dynamic range, so this
/// keeps its working copy within the budget every raster decodes under.
#[cfg(feature = "heif")]
const MAX_DECODED_BYTES: u64 = 512 << 20;

/// Whether `bytes` are a HEIC/HEIF file, whether or not this build can decode it.
pub fn is_heif(bytes: &[u8]) -> bool {
    bytes.get(4..8) == Some(b"ftyp") && craft_image_codecs::detect(bytes) == Some(Format::Heif)
}

/// The upright pixel size of a HEIC/HEIF file, read from its container without decoding a pixel.
#[cfg(feature = "heif")]
pub fn heif_size(bytes: &[u8]) -> Result<(u32, u32), HeifError> {
    let info = craft_heif::probe(bytes).map_err(|e| HeifError::Unreadable(e.to_string()))?;
    let pixels = |w: u32, h: u32| u64::from(w).saturating_mul(u64::from(h));
    // The coded picture is allocated whole before the container's crop is applied to it.
    let largest = pixels(info.width, info.height).max(pixels(info.coded_width, info.coded_height));
    let sample_bytes = if info.bit_depth > 8 { 2 } else { 1 };
    if largest.saturating_mul(4 * sample_bytes) > MAX_DECODED_BYTES {
        return Err(HeifError::TooLarge(info.width, info.height));
    }
    Ok((info.width, info.height))
}

/// The upright pixel size of a HEIC/HEIF file, which this build has no decoder to read.
#[cfg(not(feature = "heif"))]
pub fn heif_size(_bytes: &[u8]) -> Result<(u32, u32), HeifError> {
    Err(HeifError::NotInBuild)
}

/// The resolution recorded in the photo's EXIF or XMP.
#[cfg(feature = "heif")]
pub(crate) fn resolution(bytes: &[u8]) -> Option<(f64, f64)> {
    let (exif, xmp) = craft_heif::read_metadata(bytes).ok()?;
    let (x, y) = craft_image_codecs::resolution::resolution(exif.as_deref(), xmp.as_deref())?;
    Some((f64::from(x), f64::from(y)))
}

#[cfg(not(feature = "heif"))]
pub(crate) fn resolution(_bytes: &[u8]) -> Option<(f64, f64)> {
    None
}

/// The display-sRGB pixels of a decoded HEIC/HEIF whose colours are described by code points in
/// the container (Display P3, HLG…) and not by an ICC profile. `None` when it has a profile, no
/// description, or one that names no RGB profile: its pixels are then read as any raster's.
#[cfg(feature = "heif")]
pub(crate) fn described_colours(decoded: &craft_image_codecs::Image) -> Option<image::RgbaImage> {
    const UNSPECIFIED: u16 = 2;
    let described = decoded.cicp.as_ref().is_some_and(|c| c.primaries != UNSPECIFIED || c.transfer != UNSPECIFIED);
    if decoded.icc.is_some() || !described {
        return None;
    }
    let limits = crate::decode_options().limits;
    let rgba = decoded.to_display_rgba8(craft_cms::builtin::srgb(), craft_cms::TransformOptions::default(), &limits).ok()?;
    image::RgbaImage::from_raw(decoded.width(), decoded.height(), rgba)
}

#[cfg(not(feature = "heif"))]
pub(crate) fn described_colours(_decoded: &craft_image_codecs::Image) -> Option<image::RgbaImage> {
    None
}

/// A HEIC/HEIF photo as an sRGB PNG, upright and with its alpha, for formats whose readers don't
/// open HEIC. `None` when it can't be decoded here.
pub fn heif_png(bytes: &[u8]) -> Option<Vec<u8>> {
    if !is_heif(bytes) {
        return None;
    }
    let rgba = crate::decode_rgba(bytes)?;
    let (w, h) = rgba.dimensions();
    crate::png_from_rgba(w, h, rgba.into_raw())
}
