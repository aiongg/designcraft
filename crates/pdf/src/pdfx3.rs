//! PDF/X-3:2003: the PDF/X-1a file with PDF/X-3's identification. PDF/X-3 also allows RGB and
//! ICC-based colours; the flattener writes inks only, so those are in the output intent's CMYK here,
//! which is PDF/X-3 as well.

use crate::pdfx1a::{PageGraphics, check_pdfx1a, flatten_x1a, write_condition};
use crate::transitions::find;
use crate::{OutputSettings, PdfError, Result};

const VERSION: &str = "PDF/X-3:2003";
const X1A_VERSION: &str = "PDF/X-1:2003";
/// Entries that name the PDF/X-1a conformance level, which PDF/X-3 doesn't have: in the document
/// information and in the XMP metadata.
const X1A_CONFORMANCE: [&str; 2] = ["/GTS_PDFXConformance(PDF/X-1a:2003)", "<pdfx:GTS_PDFXConformance>PDF/X-1a:2003</pdfx:GTS_PDFXConformance>"];

/// `text`, a message about a PDF/X-1a file, for a PDF/X-3 one. The names of placed graphics in it (`pages`) stay.
fn renamed(text: &str, pages: &[PageGraphics]) -> String {
    const X1A: &str = "PDF/X-1a";
    let mut names: Vec<&str> = pages.iter().flat_map(|p| &p.graphics).map(String::as_str).filter(|n| n.contains(X1A) && text.contains(n)).collect();
    // The longest first: one name can be part of another.
    names.sort_by_key(|n| std::cmp::Reverse(n.len()));
    let mark = |i: usize| format!("\u{0}{i}\u{0}");
    let mut out = text.to_owned();
    for (i, name) in names.iter().enumerate() {
        out = out.replace(name, &mark(i));
    }
    out = out.replace(X1A, "PDF/X-3");
    for (i, name) in names.iter().enumerate() {
        out = out.replace(&mark(i), name);
    }
    out
}

/// The PDF/X-3 file for `pdf`, the PDF/X-4 print file, and what was done to each page: see [`flatten_x1a`].
pub(crate) fn flatten_x3(
    pdf: &[u8],
    opts: &craft_prepress::flatten::FlattenPagesOptions,
    pages: &[PageGraphics],
    output: &OutputSettings,
    warnings: &mut Vec<String>,
) -> Result<(Vec<u8>, Vec<crate::PageFlattening>)> {
    let in_x3_words = |e| match e {
        PdfError::Write(m) => PdfError::Write(renamed(&m, pages)),
        PdfError::Failed { on, item, message } => PdfError::Failed { on, item, message: renamed(&message, pages) },
        PdfError::Unsupported(m) => PdfError::Unsupported(renamed(&m, pages)),
        e => e,
    };
    let mut found = Vec::new();
    let (flat, flattened) = flatten_x1a(pdf, opts, pages, &mut found).map_err(in_x3_words)?;
    let flat = write_condition(flat, output).map_err(in_x3_words)?;
    warnings.extend(found.iter().map(|w| renamed(w, pages)));
    let file = identify(flat).ok_or_else(|| PdfError::Write("PDF/X-3: the file's identification couldn't be written".into()))?;
    Ok((file, flattened))
}

/// Whether the print file `pdf` has RGB for the flattener to convert: device RGB, or an RGB ICC
/// profile, which images carry. A file that can't be read counts as having some.
pub(crate) fn uses_rgb(pdf: &[u8]) -> bool {
    use craft_pdf::syntax::Pdf;
    use craft_pdf::syntax::object::Object;
    let Ok(file) = Pdf::new(pdf.to_vec()) else { return true };
    let profile = |o: Object<'_>| match o {
        // An object stream has an `/N` too, and a type.
        Object::Stream(s) => s.dict().get::<i32>(b"N") == Some(3) && !s.dict().contains_key(b"Type"),
        _ => false,
    };
    file.objects().into_iter().any(profile) || crate::default_cmyk::uses_device(pdf, crate::default_cmyk::Model::Rgb).unwrap_or(true)
}

/// A PDF/X-1a file identified as PDF/X-3. Every change keeps its length, so the cross-reference
/// table holds. `None` when the document information doesn't name PDF/X-1a.
fn identify(mut pdf: Vec<u8>) -> Option<Vec<u8>> {
    let info = format!("/GTS_PDFXVersion({X1A_VERSION})");
    find(&pdf, info.as_bytes(), 0)?;
    replace(&mut pdf, &info, &format!("/GTS_PDFXVersion({VERSION})"));
    replace(&mut pdf, &format!("GTS_PDFXVersion>{X1A_VERSION}<"), &format!("GTS_PDFXVersion>{VERSION}<"));
    for entry in X1A_CONFORMANCE {
        replace(&mut pdf, entry, &" ".repeat(entry.len()));
    }
    Some(pdf)
}

/// Every `from` in `pdf` as `to`, which is as long.
fn replace(pdf: &mut [u8], from: &str, to: &str) {
    let mut at = 0;
    while let Some(i) = find(pdf, from.as_bytes(), at) {
        at = i + from.len();
        if let Some(place) = pdf.get_mut(i..at).filter(|p| p.len() == to.len()) {
            place.copy_from_slice(to.as_bytes());
        }
    }
}

/// PDF/X-3:2003 checks on a file this export wrote (empty = passes them): the rules of PDF/X-1a,
/// whose files PDF/X-3 includes, with PDF/X-3's identification. A file that keeps RGB or ICC-based
/// colours, which PDF/X-3 allows, doesn't pass.
pub fn check_pdfx3(pdf: &[u8]) -> Vec<String> {
    const NAMED: &str = "the document information doesn't name";
    let mut issues: Vec<String> = check_pdfx1a(pdf).iter().filter(|issue| !issue.starts_with(NAMED)).map(|issue| renamed(issue, &[])).collect();
    if crate::pdfx_version(pdf).ok().flatten().as_deref() != Some(VERSION) {
        issues.insert(0, format!("{NAMED} {VERSION}"));
    }
    if find(pdf, b"/GTS_PDFXConformance", 0).is_some() {
        issues.push("the document information names a conformance level, which PDF/X-3 doesn't have".into());
    }
    issues
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A message about a PDF/X-1a file is told of the PDF/X-3 one, but a graphic keeps its name in it.
    #[test]
    fn a_graphics_own_name_stays_in_a_message() {
        let graphics = vec!["PDF/X-1a logo.pdf".to_owned(), "PDF/X-1a logo.pdf.pdf".to_owned()];
        let pages = [PageGraphics { label: "1".into(), graphics }];
        let said = renamed("PDF/X-1a: `PDF/X-1a logo.pdf.pdf` and `PDF/X-1a logo.pdf` can't be flattened", &pages);
        assert_eq!(said, "PDF/X-3: `PDF/X-1a logo.pdf.pdf` and `PDF/X-1a logo.pdf` can't be flattened");
    }
}
