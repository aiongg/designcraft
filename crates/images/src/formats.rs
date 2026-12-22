//! The graphic formats File › Place takes: one list for the file pickers, the drop filter and the
//! refusals. Text, spreadsheets, media and layout documents are placed too, by their own importers.

use craft_file_formats::Format;

/// A graphic format that can be placed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PlaceableFormat {
    /// The name shown to the user: a format's own name, the same in every language.
    pub label: &'static str,
    /// File name extensions, lowercase and without the dot.
    pub extensions: &'static [&'static str],
    /// A file can hold several pages to choose from.
    pub paged: bool,
}

const fn image(label: &'static str, extensions: &'static [&'static str]) -> PlaceableFormat {
    PlaceableFormat { label, extensions, paged: false }
}

const FORMATS: &[PlaceableFormat] = &[
    PlaceableFormat { label: "PDF", extensions: &["pdf"], paged: true },
    PlaceableFormat { label: "AI", extensions: &["ai"], paged: true },
    image("PSD", &["psd", "psb"]),
    image("JPEG", &["jpg", "jpeg"]),
    image("PNG", &["png"]),
    image("TIFF", &["tif", "tiff"]),
    image("GIF", &["gif"]),
    image("BMP", &["bmp"]),
    image("WebP", &["webp"]),
    image("SVG", &["svg"]),
    image("EPS", &["eps"]),
];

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
    FORMATS
}

/// The placeable format `name`'s extension stands for (in any case).
pub fn placeable_by_name(name: &str) -> Option<&'static PlaceableFormat> {
    let file = name.rsplit(['/', '\\']).next().unwrap_or(name);
    let (_, ext) = file.rsplit_once('.')?;
    FORMATS.iter().find(|f| f.extensions.iter().any(|e| e.eq_ignore_ascii_case(ext)))
}

/// The placeable format `bytes` hold, whatever the file is called.
pub fn placeable_by_content(bytes: &[u8]) -> Option<&'static PlaceableFormat> {
    let file = match crate::file_format(bytes) {
        Some(Format::Illustrator) => "a.ai",
        Some(Format::Pdf) => "a.pdf",
        Some(Format::Eps) => "a.eps",
        Some(Format::Psd) => "a.psd",
        Some(Format::Svg) => "a.svg",
        Some(Format::Png) => "a.png",
        Some(Format::Jpeg) => "a.jpg",
        Some(Format::Gif) => "a.gif",
        Some(Format::WebP) => "a.webp",
        Some(Format::Tiff) => "a.tif",
        Some(Format::Bmp) => "a.bmp",
        None if crate::is_pdf(bytes) => "a.pdf",
        _ => return None,
    };
    placeable_by_name(file)
}

/// The placeable format a damaged file claims by its name: its `bytes` are no format that is
/// recognised. A file that is another recognised format, whatever its name, isn't damaged.
pub fn damaged_placeable(name: &str, bytes: &[u8]) -> Option<&'static PlaceableFormat> {
    // Plain PostScript is what an EPS or AI file without its header comments looks like.
    matches!(crate::file_format(bytes), None | Some(Format::PostScript)).then(|| placeable_by_name(name)).flatten()
}
