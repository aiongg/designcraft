//! The graphic formats File › Place takes: one list for the file pickers, the drop filter and the
//! refusals. Text, spreadsheets, media and layout documents are placed too, by their own importers.

use std::sync::LazyLock;

use craft_file_formats::Format;
use craft_image_codecs::Format as Raster;

/// A graphic format that can be placed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PlaceableFormat {
    /// The name shown to the user: a format's own name, the same in every language.
    pub label: &'static str,
    /// File name extensions, lowercase and without the dot.
    pub extensions: &'static [&'static str],
    /// A file can hold several pages to choose from.
    pub paged: bool,
    /// The decoder that reads it; `None` for a format with a reader of its own.
    raster: Option<Raster>,
}

/// The formats read by something other than the raster decoder.
const OWN: [PlaceableFormat; 5] = [
    PlaceableFormat { label: "PDF", extensions: &["pdf"], paged: true, raster: None },
    PlaceableFormat { label: "AI", extensions: &["ai"], paged: true, raster: None },
    PlaceableFormat { label: "PSD", extensions: &["psd", "psb"], paged: false, raster: None },
    PlaceableFormat { label: "SVG", extensions: &["svg"], paged: false, raster: None },
    PlaceableFormat { label: "EPS", extensions: &["eps"], paged: false, raster: None },
];

/// [`OWN`], then every raster format this build's decoder says it reads, so the list can't promise one it doesn't draw
/// or leave out one it does.
static FORMATS: LazyLock<Vec<PlaceableFormat>> = LazyLock::new(|| {
    let rasters = Raster::ALL.into_iter().filter(|f| *f != Raster::Heif && f.caps().read);
    OWN.into_iter().chain(rasters.map(|f| PlaceableFormat { label: f.name(), extensions: f.extensions(), paged: false, raster: Some(f) })).collect()
});

/// Whether `bytes` are a HEIC/HEIF photo, whatever the file is called. DesignCraft has no decoder
/// for them and recognises them only to say so ([`heif_refusal`]).
pub fn is_heif(bytes: &[u8]) -> bool {
    bytes.get(4..8) == Some(b"ftyp") && craft_image_codecs::detect(bytes) == Some(craft_image_codecs::Format::Heif)
}

/// What every refusal of a HEIC/HEIF photo says ([`heif_refusal`]).
pub const HEIF_REASON: &str = "this build doesn't open HEIC/HEIF pictures. Convert it to JPEG and place that.";

/// Why a HEIC/HEIF photo isn't taken, to go after the file's name and a colon; `None` for anything
/// else. Every command that reads a picture gives this reason.
pub fn heif_refusal(bytes: &[u8]) -> Option<&'static str> {
    is_heif(bytes).then_some(HEIF_REASON)
}

/// The graphic formats this build places.
pub fn placeable_formats() -> &'static [PlaceableFormat] {
    &FORMATS
}

/// Whether `name` is a picture's: of a placeable format, or a HEIC/HEIF photo, which is taken only to be refused with
/// the reason ([`heif_refusal`]) rather than passed over.
pub fn is_picture_name(name: &str) -> bool {
    placeable_by_name(name).is_some()
        || name.rsplit_once('.').is_some_and(|(_, ext)| Raster::Heif.extensions().iter().any(|e| e.eq_ignore_ascii_case(ext)))
}

/// The placeable format `name`'s extension stands for (in any case).
pub fn placeable_by_name(name: &str) -> Option<&'static PlaceableFormat> {
    let file = name.rsplit(['/', '\\']).next().unwrap_or(name);
    let (_, ext) = file.rsplit_once('.')?;
    FORMATS.iter().find(|f| f.extensions.iter().any(|e| e.eq_ignore_ascii_case(ext)))
}

/// The placeable format `bytes` hold, whatever the file is called.
pub fn placeable_by_content(bytes: &[u8]) -> Option<&'static PlaceableFormat> {
    let own = match crate::file_format(bytes) {
        Some(Format::Illustrator) => Some("AI"),
        Some(Format::Eps) => Some("EPS"),
        Some(Format::Psd) => Some("PSD"),
        Some(Format::Svg) => Some("SVG"),
        _ if crate::is_pdf(bytes) => Some("PDF"),
        _ => None,
    };
    match own {
        Some(label) => FORMATS.iter().find(|f| f.label == label),
        None => craft_image_codecs::detect(bytes).and_then(|found| FORMATS.iter().find(|f| f.raster == Some(found))),
    }
}

/// The placeable format a damaged file claims by its name: its `bytes` are no format that is
/// recognised. A file that is another recognised format, whatever its name, isn't damaged.
pub fn damaged_placeable(name: &str, bytes: &[u8]) -> Option<&'static PlaceableFormat> {
    // Plain PostScript is what an EPS or AI file without its header comments looks like.
    matches!(crate::file_format(bytes), None | Some(Format::PostScript)).then(|| placeable_by_name(name)).flatten()
}
