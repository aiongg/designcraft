//! Simulate Overprint in Export PDF: `simulateOverprint`, where it can be used, and the pages as pictures made from their
//! plates, with the function Print makes them with ([`PlateMaker`]).

use designcraft_doc::Document;
use designcraft_pdf::{ColorConversion, Compatibility, OutputSettings};

use super::pdf::PrintPdf;
use super::pdf_rules::srgb_output;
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
const PICTURES: &str = "Simulate Overprint: pages are written as pictures. Links, bookmarks, form fields, tags, PDF layers and file information other than the title are left out.";

/// Why Simulate Overprint can't be used with the other settings of an export.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct OverprintRuledOut {
    /// As the dialog says it, an i18n key.
    pub(super) reason: &'static str,
    /// As the command says it.
    pub(super) refusal: &'static str,
}

/// What in the `file.exportPdf` params `p` rules out Simulate Overprint, if anything does. Values `p` can't have are left to
/// the checks of their own keys.
fn simulate_overprint_ruled_out(p: &Value) -> Option<OverprintRuledOut> {
    let standard = str_param(p, "standard").and_then(Standard::parse).unwrap_or_default();
    let output = p.get("output").unwrap_or(&Value::Null);
    let conversion = str_param(output, "conversion").and_then(ColorConversion::from_id).unwrap_or_default();
    overprint_ruled_out(standard, srgb_output(conversion, str_param(output, "destination").unwrap_or_default()))
}

/// What rules out Simulate Overprint in a file of `standard`, whose output is in sRGB or not (`srgb`).
pub(super) fn overprint_ruled_out(standard: Standard, srgb: bool) -> Option<OverprintRuledOut> {
    let (reason, refusal) = if cfg!(target_arch = "wasm32") {
        ("Simulate Overprint isn't available on the web.", "`simulateOverprint` isn't available on the web")
    } else if standard.is_pdfx() {
        ("PDF/X files can't simulate overprint: choose no standard.", "`simulateOverprint` can't be combined with a PDF/X standard")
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

/// `opts` for the PDF the pictures are made of: every colour in its own inks, and nothing that a picture loses. That file
/// is never the one written, so it has a version that keeps transparency live, whatever the export's is.
pub(super) fn for_plates(opts: PdfOptions) -> PdfOptions {
    PdfOptions {
        output: OutputSettings::default(),
        profiles: None,
        compatibility: None,
        ink_shadows: true,
        form_fields: false,
        media: false,
        tagged: false,
        bookmarks: false,
        hyperlinks: false,
        layers: None,
        font_subset_percent: 100.0,
        font_subset_threshold: 0,
        ..opts
    }
}

/// `report`, the PDF of `doc` with the options `opts` that [`for_plates`] gave, with each page a picture in sRGB of its
/// plates, as a file of `version`. `stop` is asked before each band of a page.
#[cfg(not(target_arch = "wasm32"))]
pub(super) fn into_pictures(
    id: &str,
    doc: &Document,
    opts: &PdfOptions,
    version: Compatibility,
    mut report: PrintPdf,
    stop: &dyn Fn() -> bool,
) -> Result<PrintPdf> {
    use crate::cmd::print::separation::{Separation, plates::PlateMaker};

    let settings = Separation::parse(id, &serde_json::json!({"colorMode": "rgb", KEY: true, "plateResolution": DPI}))?;
    let budget = designcraft_pdf::RasterBudget::new(PICTURE_LIMIT);
    let maker = PlateMaker { doc, settings: &settings, inks: &[], destination: None, budget: &budget, stop };
    let sheets = designcraft_pdf::page_sheets(doc, opts).map_err(|e| bad(id, e.to_string()))?;
    let names: Vec<String> = sheets.into_iter().map(|sheet| sheet.label).collect();
    let title = opts.title.as_deref().unwrap_or_else(|| doc.metadata_title());
    let made = maker.make(&report.bytes, title, &names, None);
    super::pdf::stop_if(stop)?;
    let made = made.map_err(|e| {
        let help = if budget.passed() { ": export fewer pages at a time" } else { "" };
        bad(id, format!("`{KEY}`: {e}{help}"))
    })?;
    let pdf = made.pdf.ok_or_else(|| bad(id, format!("`{KEY}`: no page could be drawn")))?;
    report.bytes = designcraft_pdf::mark_version(&pdf, version).ok_or_else(|| bad(id, format!("`{KEY}`: the PDF version couldn't be set")))?;
    report.pages = made.pages;
    // Its fonts are gone with the text.
    report.subset_fallbacks.clear();
    report.warnings.extend(made.warnings);
    report.warnings.push(PICTURES.into());
    Ok(report)
}

/// The web has no plates; [`simulates_overprint`] refuses first.
#[cfg(target_arch = "wasm32")]
pub(super) fn into_pictures(id: &str, _: &Document, _: &PdfOptions, _: Compatibility, _: PrintPdf, _: &dyn Fn() -> bool) -> Result<PrintPdf> {
    Err(bad(id, "`simulateOverprint` isn't available on the web"))
}
