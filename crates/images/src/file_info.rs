//! What a placed file says about itself, for the Links panel: the colour space its pixels are
//! stored in, its embedded profile, and its metadata. No pixels are decoded. A TIFF or PSD, which
//! may hold gigabytes of layers beside them, is read in place: what is copied from it to be parsed
//! (a profile, a metadata block, the values of a TIFF's tags) is limited in size. From other files
//! the segments holding metadata are copied, without the image.

use std::borrow::Cow;

use craft_image_codecs::{Format, InkSet, RasterColorType};

use crate::colour::MAX_ICC_BYTES;

/// The colour space the raster `bytes` stores: `Gray`, `RGB`, `CMYK`, `Lab` or `Indexed`. `None`
/// for vector files (PDF, SVG, EPS), other formats and bytes that don't read, and for inks none
/// of these names covers (a multichannel document, a TIFF of named inks).
pub fn stored_colour_space(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(b"8BPS") {
        // Duotone inks are printed from one grey channel, which is what the file holds.
        return if crate::psd::is_duotone(bytes) { Some("Gray") } else { inspected(bytes) };
    }
    match craft_image_codecs::detect(bytes)? {
        Format::Png => {
            craft_image_codecs::png_probe::header(bytes).ok()?;
            // The colour type in the IHDR chunk the probe checked.
            match bytes.get(25)? {
                0 | 4 => Some("Gray"),
                2 | 6 => Some("RGB"),
                3 => Some("Indexed"),
                _ => None,
            }
        }
        Format::Tiff => {
            let page = crate::default_tiff_page(bytes)?;
            match page.photometric? {
                0 | 1 => Some("Gray"),
                // 6 is YCbCr, an encoding of RGB.
                2 | 6 => Some("RGB"),
                3 => Some("Indexed"),
                5 if page.ink_set.is_none_or(|set| set == InkSet::Cmyk) => Some("CMYK"),
                // CIE, ICC and ITU L*a*b*.
                8..=10 => Some("Lab"),
                _ => None,
            }
        }
        Format::Jpeg | Format::Bmp => inspected(bytes),
        // A GIF has only palette images; its screen descriptor ends at byte 13.
        Format::Gif => (bytes.len() >= 13).then_some("Indexed"),
        Format::WebP => craft_image_codecs::webp_probe::header(bytes).ok().map(|_| "RGB"),
        _ => None,
    }
}

/// [`stored_colour_space`] of a format the shared header inspection reads.
fn inspected(bytes: &[u8]) -> Option<&'static str> {
    use RasterColorType as C;
    let info = craft_image_codecs::inspect_raster(bytes).ok().flatten()?;
    // The inspection reports a palette BMP by the colours its palette expands to.
    if info.palette.is_some() {
        return Some("Indexed");
    }
    match info.color_type {
        C::Bitmap | C::Gray | C::GrayAlpha => Some("Gray"),
        C::Indexed => Some("Indexed"),
        C::Rgb | C::Rgba => Some("RGB"),
        C::Cmyk | C::CmykAlpha => Some("CMYK"),
        C::Lab => Some("Lab"),
        C::Other => None,
    }
}

/// The description of the ICC profile embedded in the raster `bytes`, whether or not the profile
/// suits the pixels; `None` without one, or when it doesn't parse.
pub fn embedded_profile_description(bytes: &[u8]) -> Option<String> {
    let icc = if bytes.starts_with(b"8BPS") {
        crate::psd::resource(bytes, craft_psd::resources::ids::ICC_PROFILE).filter(|icc| icc.len() <= MAX_ICC_BYTES).map(<[u8]>::to_vec)
    } else {
        match craft_image_codecs::detect(bytes)? {
            Format::Png => png_icc(bytes),
            Format::Tiff => crate::tiff_reduced::icc_profile(bytes).filter(|icc| icc.len() <= MAX_ICC_BYTES).map(<[u8]>::to_vec),
            Format::Jpeg | Format::WebP => craft_metadata::embedded(bytes).icc,
            _ => None,
        }
    }?;
    if icc.len() > MAX_ICC_BYTES { None } else { crate::colour::profile_name(&icc) }
}

/// The profile of a PNG's `iCCP` chunk, inflated under a limit. The chunks before the image data
/// are read; no pixels are.
fn png_icc(bytes: &[u8]) -> Option<Vec<u8>> {
    use image::ImageDecoder;
    let mut limits = image::Limits::default();
    // The profile, its compressed bytes and the decoder's row buffers.
    limits.max_alloc = Some(4 * MAX_ICC_BYTES as u64);
    let mut decoder = image::codecs::png::PngDecoder::with_limits(std::io::Cursor::new(bytes), limits).ok()?;
    decoder.icc_profile().ok().flatten()
}

/// Rows of one kind from a file's metadata ([`file_metadata`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MetadataGroup {
    pub title: String,
    /// Field names and their values as text, in the order to show them.
    pub rows: Vec<(String, String)>,
}

/// The most rows [`file_metadata`] returns, and the most characters of one value: an XMP packet
/// may hold an edit history of thousands of entries, or a preview image as text.
const MAX_ROWS: usize = 2000;
const MAX_VALUE_CHARS: usize = 1000;

/// The metadata of a file (JPEG, PNG, WebP, TIFF, PSD): what describes the picture, from EXIF,
/// IPTC and XMP together, then the EXIF tags by group, then every XMP property. Empty when the
/// file has none, or is of a kind that isn't read. The tags of a TIFF whose tag values take more
/// than 16 MiB (one with that much in layers) are left out; its IPTC and XMP are read.
pub fn file_metadata(bytes: &[u8]) -> Vec<MetadataGroup> {
    let Some(blocks) = Blocks::of(bytes) else { return Vec::new() };
    let mut groups = Groups::default();

    // EXIF first, then IPTC fills gaps, then XMP overrides what a person edits and fills the rest.
    let mut m = blocks.exif.as_deref().map(craft_metadata::read_exif).unwrap_or_default();
    if let Some(iptc) = blocks.others.iptc.as_deref() {
        m.fill_missing(&craft_metadata::parse_iptc(iptc));
    }
    let xmp = craft_metadata::embedded_xmp(&blocks.others).unwrap_or_else(|e| e.standard.map(|x| *x));
    if let Some(xmp) = &xmp {
        m.overlay_user_fields(&xmp.metadata);
        m.fill_missing(&xmp.metadata);
    }
    for (field, value) in [
        ("Title", m.title),
        ("Description", m.caption),
        ("Creator", m.artist),
        ("Copyright", m.copyright),
        ("Credit", m.credit),
        ("Usage Terms", m.usage_terms),
        ("Copyright URL", m.copyright_url),
        ("Alt Text", m.alt_text),
        ("Extended Description", m.extended_description),
        ("Keywords", Some(m.keywords.join(", "))),
        ("Location", m.sublocation),
        ("City", m.city),
        ("State", m.state),
        ("Country", m.country),
        ("Rating", m.rating.map(|r| r.to_string())),
        ("Label", m.label),
    ] {
        groups.push("Description", field, &value.unwrap_or_default());
    }
    let tags = blocks.exif.as_deref().map(|exif| craft_metadata::file_tag_rows(craft_metadata::strip_exif_header(exif))).unwrap_or_default();
    for row in &tags {
        groups.push(row.group, &row.name, &row.value);
    }
    for (name, values) in xmp.iter().flat_map(|x| &x.properties) {
        groups.push("XMP", name, &values.join(", "));
    }
    groups.list
}

/// The most bytes read as EXIF, and taken as XMP or IPTC from a TIFF tag or a Photoshop resource.
/// Reading EXIF copies the value of every tag, some more than once: a layered TIFF keeps its layers
/// in one, and a hostile file may give the whole of itself.
const MAX_BLOCK_BYTES: usize = 16 << 20;

/// The metadata blocks of a file.
struct Blocks<'a> {
    /// The EXIF block, which has the structure of a TIFF file: for a TIFF, the file itself. `None`
    /// also when reading it would copy more than [`MAX_BLOCK_BYTES`].
    exif: Option<Cow<'a, [u8]>>,
    /// The others; its own `exif` is empty.
    others: craft_metadata::Embedded,
}

impl<'a> Blocks<'a> {
    fn of(bytes: &'a [u8]) -> Option<Self> {
        use craft_psd::resources::ids;
        /// IPTC-IIM records.
        const IPTC: u16 = 1028;
        let borrowed = |exif: Option<&'a [u8]>, xmp: Option<&[u8]>, iptc: Option<&[u8]>| {
            let small = |b: &&[u8]| b.len() <= MAX_BLOCK_BYTES;
            let xmp = xmp.filter(small).map(|b| String::from_utf8_lossy(b).into_owned());
            let iptc = iptc.filter(small).map(<[u8]>::to_vec);
            Blocks { exif: exif.map(Cow::Borrowed), others: craft_metadata::Embedded { xmp, iptc, ..Default::default() } }
        };
        if bytes.starts_with(b"8BPS") {
            let resource = |id| crate::psd::resource(bytes, id);
            let exif = resource(ids::EXIF).filter(|b| b.len() <= MAX_BLOCK_BYTES);
            return Some(borrowed(exif, resource(ids::XMP), resource(IPTC)));
        }
        if crate::tiff_reduced::is_tiff(bytes) {
            let (xmp, iptc) = crate::tiff_reduced::xmp_and_iptc(bytes);
            let exif = (crate::tiff_reduced::tag_value_bytes(bytes) <= MAX_BLOCK_BYTES).then_some(bytes);
            return Some(borrowed(exif, xmp, iptc));
        }
        // These hold their blocks in segments of their own, which are copied without the image.
        if !matches!(craft_image_codecs::detect(bytes)?, Format::Jpeg | Format::Png | Format::WebP) {
            return None;
        }
        let mut others = craft_metadata::embedded(bytes);
        Some(Blocks { exif: others.exif.take().filter(|b| b.len() <= MAX_BLOCK_BYTES).map(Cow::Owned), others })
    }
}

/// The groups collected so far, under [`MAX_ROWS`].
#[derive(Default)]
struct Groups {
    list: Vec<MetadataGroup>,
    rows: usize,
}

impl Groups {
    /// Add a row to the group `title`, after the others of that title. A blank value adds none.
    fn push(&mut self, title: &str, field: &str, value: &str) {
        let value = value.trim_matches(|c: char| c == '\0' || c.is_whitespace());
        if value.is_empty() || self.rows >= MAX_ROWS {
            return;
        }
        let shown = match value.char_indices().nth(MAX_VALUE_CHARS) {
            Some((end, _)) => format!("{}…", value.get(..end).unwrap_or_default()),
            None => value.to_string(),
        };
        let row = (field.to_string(), shown);
        self.rows += 1;
        match self.list.iter_mut().find(|g| g.title == title) {
            Some(group) => group.rows.push(row),
            None => self.list.push(MetadataGroup { title: title.to_string(), rows: vec![row] }),
        }
    }
}

#[cfg(test)]
mod tests;
