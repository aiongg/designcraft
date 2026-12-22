//! What the colours of the file a print job sends are written as. The job's warnings and refusals, its
//! result, the Summary and the Print dialog's notes all read [`SentColors`], so they say the same.

use designcraft_color::cms;
use designcraft_doc::Document;
use designcraft_pdf::{ColorConversion, DOCUMENT_CMYK, OutputSettings, Standard};

use super::ColorMode;

/// What a page's colours are written as. Placed PDFs and SVGs keep their own, and spot inks stay inks
/// where the file can hold them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PageColors {
    /// Each in the document's own space: RGB as RGB, CMYK as CMYK.
    Document,
    /// All as sRGB.
    Srgb,
    /// All as CMYK in this profile, [`DOCUMENT_CMYK`] for the document's.
    Cmyk(String),
}

/// Pages sent as pictures of themselves.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pictures {
    Gray,
    Rgb,
}

/// What the sent file holds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SentColors {
    /// What the pages are written as, before any pictures are made of them.
    pub pages: PageColors,
    /// Set when the file holds pictures of the pages instead.
    pub pictures: Option<Pictures>,
    /// The colours that keep their numbers although the pages are converted: `RGB` or `CMYK`.
    pub(crate) preserved: Option<&'static str>,
    /// The colour mode asks for what the pages are written as.
    by_mode: bool,
    /// The job's own `output` converts them.
    pub(super) by_output: bool,
}

impl SentColors {
    /// What a job of `standard` and `mode` sends, with the `output` it exports with (a converting
    /// mode's own) and `as_bitmap` for Print as Bitmap.
    pub(super) fn of(standard: Standard, output: &OutputSettings, mode: ColorMode, as_bitmap: bool) -> Self {
        let srgb = designcraft_pdf::srgb_destination(output);
        let converts = output.conversion != ColorConversion::None;
        // PDF/X leaves out a conversion into sRGB, PDF/A one into CMYK.
        let into_cmyk = converts && !srgb && standard != Standard::PdfA2b;
        let into_srgb = srgb && !standard.is_pdfx();
        let pages = match standard {
            // PDF/A holds only RGB, PDF/X-1a no RGB, whatever `output` says.
            Standard::PdfA2b => PageColors::Srgb,
            _ if into_srgb => PageColors::Srgb,
            _ if into_cmyk => PageColors::Cmyk(match output.destination.trim() {
                "" => DOCUMENT_CMYK.to_owned(),
                name => name.to_owned(),
            }),
            Standard::PdfX1a => PageColors::Cmyk(DOCUMENT_CMYK.to_owned()),
            _ => PageColors::Document,
        };
        let pictures = match mode {
            ColorMode::Gray => Some(Pictures::Gray),
            _ => as_bitmap.then_some(Pictures::Rgb),
        };
        let keeps = output.conversion == ColorConversion::PreserveNumbers;
        let preserved = match pages {
            _ if pictures.is_some() => None,
            // Only Convert to Destination converts RGB; the inks PDF/A turns into RGB leave it alone.
            PageColors::Srgb => (keeps || !into_srgb).then_some("RGB"),
            PageColors::Cmyk(_) => (keeps && into_cmyk).then_some("CMYK"),
            PageColors::Document => None,
        };
        let by_mode = mode.converts();
        Self { pages, pictures, preserved, by_mode, by_output: !by_mode && (into_srgb || into_cmyk) }
    }

    /// Whether DesignCraft converts the document's colours. Pictures of unconverted pages in RGB don't
    /// count: Print as Bitmap says so itself.
    pub fn converted(&self) -> bool {
        self.pages != PageColors::Document || self.pictures == Some(Pictures::Gray)
    }

    /// Whether the PDF settings convert the colours without a colour mode asking for it, so the printer
    /// can't be left to determine them: `output` does, or the standard of the file. Pictures of the
    /// pages are sent without that standard.
    pub fn rules_printer_out(&self) -> bool {
        self.by_output || (self.pages != PageColors::Document && self.pictures.is_none() && !self.by_mode)
    }

    /// The profile the sent colours are in, by name, for a job of `doc`; `None` for the document's own
    /// colours and for grey.
    pub(crate) fn profile(&self, doc: &Document) -> Option<String> {
        match (self.pictures, &self.pages) {
            (Some(Pictures::Gray), _) | (None, PageColors::Document) => None,
            (Some(Pictures::Rgb), _) | (None, PageColors::Srgb) => Some(cms::SRGB.to_owned()),
            (None, PageColors::Cmyk(name)) if name == DOCUMENT_CMYK => Some(cms::for_document(&doc.color_profiles).settings().cmyk.clone()),
            (None, PageColors::Cmyk(name)) => Some(name.clone()),
        }
    }
}
