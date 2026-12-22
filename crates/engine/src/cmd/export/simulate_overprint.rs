//! Simulate Overprint in Export PDF: `simulateOverprint`, where it can be used, and the pages as pictures made from their
//! plates, with the function Print makes them with ([`PlateMaker`]).

use designcraft_doc::Document;
use designcraft_pdf::{ColorConversion, ExportReport, OutputSettings};

use super::{PdfOptions, Result, Standard, Value, bad, str_param};
use crate::cmd::print::bool_opt;

const KEY: &str = "simulateOverprint";

/// The resolution of the pictures. The key has none of its own: this is what the flattener's High Resolution and Print as
/// Bitmap use.
#[cfg(not(target_arch = "wasm32"))]
const DPI: f64 = 300.0;

/// The most compressed data the pictures of one export may hold, as for a print.
#[cfg(not(target_arch = "wasm32"))]
const PICTURE_LIMIT: usize = 1 << 30;

#[cfg(not(target_arch = "wasm32"))]
const PICTURES: &str =
    "Simulate Overprint: pages are written as pictures. Links, bookmarks, form fields, tags and file information other than the title are left out.";

/// Why Simulate Overprint can't be used with the other settings of an export.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OverprintRuledOut {
    /// As the dialog says it, an i18n key.
    pub reason: &'static str,
    /// As the command says it.
    pub refusal: &'static str,
}

/// What in the `file.exportPdf` params `p` rules out Simulate Overprint, if anything does. Values `p` can't have are left to
/// the checks of their own keys.
pub fn simulate_overprint_ruled_out(p: &Value) -> Option<OverprintRuledOut> {
    let standard = str_param(p, "standard").and_then(Standard::parse).unwrap_or_default();
    let output = p.get("output").unwrap_or(&Value::Null);
    let conversion = str_param(output, "conversion").and_then(ColorConversion::from_id).unwrap_or_default();
    let destination = str_param(output, "destination").unwrap_or_default().to_owned();
    let srgb = designcraft_pdf::srgb_destination(&OutputSettings { conversion, destination, ..Default::default() });
    let (reason, refusal) = if cfg!(target_arch = "wasm32") {
        ("Simulate Overprint isn't available on the web.", "`simulateOverprint` isn't available on the web")
    } else if standard.is_pdfx() {
        ("PDF/X files can't simulate overprint: choose no standard.", "`simulateOverprint` can't be combined with PDF/X-1a or PDF/X-4")
    } else if standard != Standard::None {
        ("PDF/A files can't simulate overprint: choose no standard.", "`simulateOverprint` can't be combined with PDF/A-2b")
    } else if !srgb {
        (
            "Convert to the sRGB destination to simulate overprint: its pages are RGB pictures.",
            "`simulateOverprint` writes RGB pictures: use an sRGB output destination",
        )
    } else {
        return None;
    };
    Some(OverprintRuledOut { reason, refusal })
}

/// Whether params `p` of command `id` ask for Simulate Overprint; refused where it can't be used.
pub(crate) fn simulates_overprint(id: &str, p: &Value) -> Result<bool> {
    let on = bool_opt(id, p, KEY, false)?;
    match simulate_overprint_ruled_out(p) {
        Some(why) if on => Err(bad(id, why.refusal)),
        _ => Ok(on),
    }
}

/// `opts` for the PDF the pictures are made of: every colour in its own inks, and nothing that a picture loses.
pub(super) fn for_plates(opts: PdfOptions) -> PdfOptions {
    PdfOptions { output: OutputSettings::default(), ink_shadows: true, form_fields: false, media: false, tagged: false, ..opts }
}

/// `report`, the PDF of `doc` with the options [`for_plates`] gave, with each page a picture in sRGB of its plates.
#[cfg(not(target_arch = "wasm32"))]
pub(super) fn into_pictures(id: &str, doc: &Document, opts: &PdfOptions, mut report: ExportReport) -> Result<ExportReport> {
    use crate::cmd::print::separation::{Separation, plates::PlateMaker};

    let settings = Separation::parse(id, &serde_json::json!({"colorMode": "rgb", KEY: true, "plateResolution": DPI}))?;
    let budget = designcraft_pdf::RasterBudget::new(PICTURE_LIMIT);
    let maker = PlateMaker { doc, settings: &settings, inks: &[], destination: None, budget: &budget };
    let sheets = designcraft_pdf::page_sheets(doc, opts).map_err(|e| bad(id, e.to_string()))?;
    let names: Vec<String> = sheets.into_iter().map(|sheet| sheet.label).collect();
    let title = opts.title.as_deref().unwrap_or_else(|| doc.metadata_title());
    let made = maker.make(&report.bytes, title, &names, None).map_err(|e| {
        let help = if budget.passed() { ": export fewer pages at a time" } else { "" };
        bad(id, format!("`{KEY}`: {e}{help}"))
    })?;
    report.bytes = made.pdf.ok_or_else(|| bad(id, format!("`{KEY}`: no page could be drawn")))?;
    report.pages = made.pages;
    // Its fonts are gone with the text.
    report.subset_fallbacks.clear();
    report.warnings.extend(made.warnings);
    report.warnings.push(PICTURES.into());
    Ok(report)
}

/// The web has no plates; [`simulates_overprint`] refuses first.
#[cfg(target_arch = "wasm32")]
pub(super) fn into_pictures(id: &str, _: &Document, _: &PdfOptions, _: ExportReport) -> Result<ExportReport> {
    Err(bad(id, "`simulateOverprint` isn't available on the web"))
}
