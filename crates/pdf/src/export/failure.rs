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
        match PdfError::from(error) {
            PdfError::Failed { on, message, .. } => PdfError::Failed { on, item, message },
            e => e,
        }
    }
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
