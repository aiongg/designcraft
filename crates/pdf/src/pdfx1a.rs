//! DesignCraft's PDF/X-1a export adapter: convert shared warnings and errors to app PDF results.

#[cfg(test)]
use craft_prepress::flatten::FlattenTotals;

use crate::PdfError;

pub(crate) use craft_prepress::pdfx1a::PageGraphics;

/// RGB process colour into the output intent's CMYK with the colour settings' rendering intent
/// and black point compensation, for PDF/X-1a. The flattener converts the RGB left in the print
/// file relative colorimetric without black point compensation, so this is made only for other
/// settings: otherwise the export stays the flattener's.
pub(crate) struct ProcessConversion {
    transform: std::sync::Arc<craft_cms::Transform>,
    /// Whether it has converted a colour.
    used: std::cell::Cell<bool>,
}

impl ProcessConversion {
    /// Into CMYK profile `icc` with `intent` and black point compensation `bpc`; `None` for
    /// relative colorimetric without it, or when the profile isn't a CMYK profile craft-cms
    /// converts into (the flattener then converts).
    pub(crate) fn new(icc: &[u8], intent: designcraft_color::cms::Intent, bpc: bool) -> Option<Self> {
        if matches!(intent, designcraft_color::cms::Intent::RelativeColorimetric) && !bpc {
            return None;
        }
        let profile = craft_cms::Profile::parse(icc).ok()?;
        if profile.color_space != craft_cms::ColorSpace::Cmyk {
            return None;
        }
        let opts = craft_cms::TransformOptions { intent: intent.into(), bpc, precise_float: false };
        craft_cms::cached(craft_cms::builtin::srgb(), &profile, opts).ok().map(|transform| Self { transform, used: Default::default() })
    }

    pub(crate) fn used(&self) -> bool {
        self.used.get()
    }

    /// The CMYK of 8-bit sRGB `rgb` (as the flattener reads DeviceRGB); `None` when it can't
    /// convert.
    pub(crate) fn cmyk(&self, rgb: [u8; 3]) -> Option<[f32; 4]> {
        let src = rgb.map(|v| f32::from(v) / 255.0);
        let mut out = [0.0f32; 4];
        self.transform.convert_f32(&src, 3, &mut out, 4, false).ok()?;
        self.used.set(true);
        Some(out.map(|v| if v.is_finite() { v.clamp(0.0, 1.0) } else { 0.0 }))
    }
}

/// Why the flattener stopped: an image it couldn't read, which it names, or a file that can't be PDF/X-1a.
fn failure(message: String, pages: &[PageGraphics]) -> PdfError {
    let named = pages.iter().flat_map(|p| &p.graphics).find(|name| message.contains(&format!("`{name}`")));
    match named {
        Some(name) => PdfError::Failed { on: crate::Failure::Image, item: Some(name.clone()), message },
        None => PdfError::Failed { on: crate::Failure::Standard, item: None, message },
    }
}

/// The PDF/X-1a file for print file `pdf`, flattened with `opts`, and what was done to each page.
pub(crate) fn flatten_x1a(
    pdf: &[u8],
    opts: &craft_prepress::flatten::FlattenPagesOptions,
    pages: &[PageGraphics],
    warnings: &mut Vec<String>,
) -> crate::Result<(Vec<u8>, Vec<crate::PageFlattening>)> {
    let file = craft_prepress::pdfx1a::flatten_x1a_pages(pdf, opts, pages, &mut |_, _| {}).map_err(|message| failure(message, pages))?;
    warnings.extend(file.warnings);
    Ok((file.bytes, crate::flatten::x1a_flattenings(&file.report, pdf)))
}

/// [`crate::pdfx::write_condition`] on a flattened file. The flattener leaves out the profile of a
/// condition it knows as registered, and PDF/X-1a then takes no other identifier, so one that
/// needs the profile is refused.
pub(crate) fn write_condition(pdf: Vec<u8>, output: &crate::OutputSettings) -> crate::Result<Vec<u8>> {
    if !crate::pdfx::has_condition(output) {
        return Ok(pdf);
    }
    let before = check_pdfx1a(&pdf);
    let written = crate::pdfx::write_condition(pdf, output)?;
    match check_pdfx1a(&written).into_iter().find(|issue| !before.contains(issue)) {
        Some(issue) => Err(PdfError::Unsupported(format!(
            "output.outputConditionId: with this identifier and registry, {issue}: choose an output intent with an ICC v2 profile, or leave both empty"
        ))),
        None => Ok(written),
    }
}

#[cfg(test)]
pub(crate) fn flatten_warnings(totals: &FlattenTotals, dpi: f32) -> Vec<String> {
    craft_prepress::pdfx1a::flatten_warnings(totals, dpi)
}

#[cfg(test)]
pub(crate) fn finish(pdf: &[u8]) -> Result<Vec<u8>, String> {
    craft_prepress::pdfx1a::finish_x1a(pdf)
}

pub fn check_pdfx1a(pdf: &[u8]) -> Vec<String> {
    let mut issues = craft_prepress::pdfx1a::check_pdfx1a(pdf);
    // craft-prepress looks at no annotations. It says itself when the file can't be read.
    if let Ok(file) = craft_pdf::syntax::Pdf::new(pdf.to_vec()) {
        issues.extend(crate::pdfx::interactive(&file));
    }
    issues
}
