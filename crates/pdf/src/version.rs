//! Compatibility: the PDF version a file is written at, and what each standard allows.

use crate::{Compatibility, PdfOptions, Standard};

impl Standard {
    /// The PDF versions a file of this standard can be, oldest first.
    pub fn versions(self) -> &'static [Compatibility] {
        use Compatibility::{Pdf13, Pdf14, Pdf15, Pdf16, Pdf17};
        match self {
            Self::None => &[Pdf13, Pdf14, Pdf15, Pdf16, Pdf17],
            Self::PdfX4 => &[Pdf14, Pdf15, Pdf16],
            Self::PdfX1a | Self::PdfX3 => &[Pdf13, Pdf14],
            Self::PdfA2b => &[Pdf14, Pdf15, Pdf16, Pdf17],
        }
    }

    /// The version a file of this standard is when none is asked for.
    pub fn default_version(self) -> Compatibility {
        match self {
            Self::None | Self::PdfA2b => Compatibility::Pdf17,
            Self::PdfX4 => Compatibility::Pdf16,
            Self::PdfX1a | Self::PdfX3 => Compatibility::Pdf14,
        }
    }

    /// Refuses a version this standard can't be, naming the ones it can.
    pub fn check_version(self, version: Compatibility) -> Result<(), String> {
        let versions = self.versions();
        if versions.contains(&version) {
            return Ok(());
        }
        let ends = [versions.first(), versions.last()].map(|v| v.map_or("", |v| v.id()));
        Err(format!("`compatibility` {} doesn't fit {} ({} to {})", version.id(), self.label(), ends[0], ends[1]))
    }
}

impl PdfOptions {
    /// The PDF version of the finished file: [`Self::compatibility`], else the standard's.
    pub fn version(&self) -> Compatibility {
        self.compatibility.unwrap_or_else(|| self.standard.default_version())
    }
}

/// `pdf`, a PDF 1.7 file that uses nothing newer than `version`, such as one of page pictures, marked as that version in
/// its header; `None` when its header isn't PDF 1.7.
pub fn mark_version(pdf: &[u8], version: Compatibility) -> Option<Vec<u8>> {
    let header = |id: &str| format!("%PDF-{id}").into_bytes();
    crate::export::relabel_pdf_header(pdf, &header(Compatibility::Pdf17.id()), &header(version.id()))
}

/// `pdf`, a file without transparency written with the PDF 1.4 settings, marked as PDF 1.3 in its
/// header and XMP metadata; `None` when its header isn't PDF 1.4.
pub fn mark_pdf13(pdf: &[u8]) -> Option<Vec<u8>> {
    const XMP: &[u8] = b"<pdf:PDFVersion>1.4<";
    let mut out = crate::export::relabel_pdf_header(pdf, b"%PDF-1.4", b"%PDF-1.3")?;
    let at: Vec<usize> = out.windows(XMP.len()).enumerate().filter(|(_, w)| *w == XMP).map(|(i, _)| i).collect();
    for i in at {
        // The digit before the closing `<`: same length, so the xref offsets hold.
        if let Some(digit) = out.get_mut(i + XMP.len() - 2) {
            *digit = b'3';
        }
    }
    Some(out)
}
