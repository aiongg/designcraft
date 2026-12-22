//! What stopped the writer: the image, placed PDF or font at fault, by its name in the document.

use craft_pdf::write::WriteError;

use super::{Exporter, krilla};
use crate::{Failure, PdfError};

impl Exporter<'_> {
    /// `error` of the writer, with what it is about.
    pub(super) fn failure(&self, error: WriteError) -> PdfError {
        use krilla::error::KrillaError as K;
        let asset = |id| self.doc.assets.get(&id).map(|a| a.name.clone());
        let item = match &error {
            WriteError::Serialization(e) => match &**e {
                K::Font(font, _) => {
                    let id = self.fonts.iter().find(|(_, f)| f.as_ref() == Some(font)).map(|(key, _)| key.0);
                    id.and_then(|id| self.font_use.name(id))
                }
                K::Image(image, ..) | K::SixteenBitImage(image, _) => {
                    self.images.iter().find(|(_, i)| i.as_ref().is_some_and(|i| i.image == *image)).and_then(|(id, _)| asset(*id))
                }
                K::Pdf(pdf, ..) => self.pdfs.iter().find(|(_, p)| p.as_ref().is_some_and(|p| p.0 == *pdf)).and_then(|(key, _)| asset(key.0)),
                _ => None,
            },
            _ => None,
        };
        if let WriteError::Serialization(e) = &error
            && let K::Validation(errors) = &**e
        {
            let placed = self.pdfs.iter().filter(|(_, p)| p.is_some()).filter_map(|(key, _)| asset(key.0)).collect();
            return not_archival(errors.iter().map(|(e, _)| e), placed);
        }
        match PdfError::from(error) {
            PdfError::Failed { on, message, .. } => PdfError::Failed { on, item, message },
            e => e,
        }
    }
}

/// The error of a PDF/A file that misses its standard, which isn't written: every problem once, with the names of the
/// `placed` PDFs, each of which is one.
fn not_archival<'a>(errors: impl Iterator<Item = &'a krilla::configure::ValidationError>, mut placed: Vec<String>) -> PdfError {
    use krilla::configure::ValidationError as V;
    placed.sort();
    placed.dedup();
    let mut problems: Vec<String> = Vec::new();
    for error in errors {
        let problem = match error {
            V::EmbeddedPDF(_) => format!("placed PDF files can't be checked against the standard: {}. Place them as images", placed.join(", ")),
            V::ContainsNotDefGlyph(_, _, text) => format!("a font has no glyph for `{}`", text.trim()),
            V::NoCodepointMapping(..) | V::InvalidCodepointMapping(..) => "a glyph stands for no character, so its text can't be read back".into(),
            V::UnicodePrivateArea(..) => "a character of a font's private area is used".into(),
            V::RestrictedLicense(_) => "a font's licence doesn't allow embedding it".into(),
            V::ContainsPostScript(_) => "a color or gradient needs a PostScript function".into(),
            V::MissingCMYKProfile => "CMYK colors have no output intent profile".into(),
            V::InconsistentSeparationFallback(_) => "one spot color has two different process colors".into(),
            V::Transparency(_) => "it has transparency".into(),
            V::ImageInterpolation(_) => "an image asks for interpolation".into(),
            V::EmbeddedFile(..) => "a file is attached".into(),
            V::OptionalContent(_) => "it has PDF layers".into(),
            V::TooManyIndirectObjects
            | V::TooHighQNestingLevel
            | V::TooLongString
            | V::TooLongName
            | V::TooLongArray
            | V::TooLongDictionary
            | V::TooLargeFloat => "it is larger or nested deeper than the standard allows".into(),
            _ => "it misses another requirement of the standard".into(),
        };
        if !problems.contains(&problem) {
            problems.push(problem);
        }
    }
    let count = if problems.len() == 1 { "1 problem".to_owned() } else { format!("{} problems", problems.len()) };
    let message = format!("The file doesn't meet PDF/A-2b, so it wasn't written: {count}\n{}", problems.join("\n"));
    PdfError::Failed { on: Failure::Standard, item: placed.into_iter().next(), message }
}

/// What a writer error is about, as far as its kind says.
pub(crate) fn kind(error: &WriteError) -> Option<Failure> {
    use krilla::error::KrillaError as K;
    Some(match error {
        WriteError::FontLimit | WriteError::FontVariations | WriteError::InvalidFont => Failure::Font,
        WriteError::Allocation => Failure::Memory,
        WriteError::Serialization(e) => match &**e {
            K::Font(..) => Failure::Font,
            K::Image(..) | K::SixteenBitImage(..) | K::Pdf(..) => Failure::Image,
            K::Validation(_) => Failure::Standard,
            K::Limit(_) | K::InvalidPageBox(_) => Failure::Layout,
            _ => return None,
        },
        _ => return None,
    })
}
