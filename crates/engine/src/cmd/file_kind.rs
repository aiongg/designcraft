//! What a file is, as far as its import options go.

use craft_file_formats::Format;

/// The kind of a file to place. Its bytes decide; only text, sound and video go by the name, as File › Place takes them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FileKind {
    Pdf,
    /// An `.ai` file that holds a PDF: its pages are artboards.
    Ai,
    Psd,
    Tiff,
    Jpeg,
    Png,
    DesignCraft,
    Idml,
    Indd,
    /// Another picture that can be placed.
    Picture,
    Heif,
    /// Text and spreadsheets, whose options are `file.place`'s own.
    Text,
    Media,
    /// Objects saved in a file of their own (`.idms`). The older `.inds` counts, so it is refused with its reason.
    Snippet,
    Other,
}

impl FileKind {
    pub(crate) fn of(name: &str, bytes: &[u8]) -> Self {
        if super::snippet_source::is_snippet_file(name, bytes) {
            return Self::Snippet;
        }
        match craft_file_formats::detect(name, bytes) {
            Some(Format::DesignCraft | Format::DesignCraftJson) => return Self::DesignCraft,
            Some(Format::Idml) => return Self::Idml,
            _ if super::interchange::is_indd(name, bytes) => return Self::Indd,
            _ => {}
        }
        if designcraft_doc::media_mime(name).is_some() {
            return Self::Media;
        }
        if designcraft_textimport::is_text_file(name) {
            return Self::Text;
        }
        if designcraft_render::is_heif(bytes) {
            return Self::Heif;
        }
        if designcraft_render::is_pdf(bytes) {
            return if has_artboards(name) { Self::Ai } else { Self::Pdf };
        }
        match designcraft_render::image_mime(bytes) {
            "image/vnd.adobe.photoshop" => Self::Psd,
            "image/tiff" => Self::Tiff,
            "image/jpeg" => Self::Jpeg,
            "image/png" => Self::Png,
            _ if designcraft_images::placeable_by_content(bytes).is_some() => Self::Picture,
            _ => Self::Other,
        }
    }

    /// The format `import.inspect` names.
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Pdf => "pdf",
            Self::Ai => "ai",
            Self::Psd => "psd",
            Self::Tiff => "tiff",
            Self::Jpeg => "jpeg",
            Self::Png => "png",
            Self::DesignCraft => "designcraft",
            Self::Idml => "idml",
            Self::Indd => "indd",
            Self::Picture | Self::Heif | Self::Text | Self::Media | Self::Snippet | Self::Other => "other",
        }
    }

    /// The kind as a sentence names it.
    pub(crate) fn noun(self) -> &'static str {
        match self {
            Self::Pdf => "a PDF",
            Self::Ai => "an .ai file",
            Self::Psd => "a PSD",
            Self::Tiff => "a TIFF",
            Self::Jpeg => "a JPEG",
            Self::Png => "a PNG",
            Self::DesignCraft => "a DesignCraft document",
            Self::Idml => "an IDML document",
            Self::Indd => "an INDD document",
            Self::Picture => "this kind of picture",
            Self::Heif => "a HEIC/HEIF picture",
            Self::Text => "a text file or spreadsheet",
            Self::Media => "video or sound",
            Self::Snippet => "a snippet",
            Self::Other => "this kind of file",
        }
    }

    /// Whether a file of this kind is placed as a picture, which can have a clipping path.
    pub(crate) fn is_picture(self) -> bool {
        !self.holds_objects() && !matches!(self, Self::Text | Self::Media)
    }

    pub(crate) fn is_document(self) -> bool {
        matches!(self, Self::DesignCraft | Self::Idml | Self::Indd)
    }

    /// Its objects are placed, not a graphic that shows it.
    pub(crate) fn holds_objects(self) -> bool {
        self.is_document() || self == Self::Snippet
    }

    pub(crate) fn has_import_options(self) -> bool {
        self.name() != "other"
    }
}

/// Whether the pages of the PDF called `name` are artboards.
pub(crate) fn has_artboards(name: &str) -> bool {
    name.rsplit_once('.').is_some_and(|(_, extension)| extension.eq_ignore_ascii_case("ai"))
}
