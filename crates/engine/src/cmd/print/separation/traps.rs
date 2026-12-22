//! Traps on the plates of a print: the pages a job traps and with what, checked before any page is made, and what
//! became of each.

use craft_prepress::{Band, Fallback};
use designcraft_compose::Cache;
use designcraft_doc::Document;
use designcraft_pdf::{PdfOptions, page_sheets, sheet_images};
use serde_json::{Value, json};

use crate::trapping;
use crate::trapping::checklist::most_needed;
use crate::trapping::photos::Photos;
use crate::trapping::plates::{BandTrapper, Estimate, Sheet, width_warnings, widths};

type Result<T> = std::result::Result<T, String>;

/// What traps each page of the PDF of a job with the PDF settings `opts` and the document pages `pages` (0-based; all
/// without a list), in order.
pub(in crate::cmd::print) fn sheets(doc: &Document, opts: &PdfOptions, pages: Option<&[usize]>) -> Result<Vec<Sheet>> {
    let opts = PdfOptions { pages: pages.map(<[usize]>::to_vec), ..opts.clone() };
    let pages = page_sheets(doc, &opts).map_err(|e| e.to_string())?;
    Ok(pages.iter().map(|page| Sheet::of(doc, page)).collect())
}

/// [`sheets`] with the images of each, for the job's pages to be trapped with.
pub(in crate::cmd::print) fn sheets_with_images(doc: &Document, cache: &Cache, opts: &PdfOptions, pages: Option<&[usize]>) -> Result<Vec<Sheet>> {
    let mut sheets = sheets(doc, opts, pages)?;
    let opts = PdfOptions { pages: pages.map(<[usize]>::to_vec), ..opts.clone() };
    let images = sheet_images(doc, cache, &opts).map_err(|e| e.to_string())?;
    sheets.iter_mut().zip(images).for_each(|(sheet, images)| sheet.images = images);
    Ok(sheets)
}

/// What trapping `sheets` takes at most, `None` when none is trapped; or why one can't be.
fn estimate(doc: &Document, sheets: &[Sheet], dpi: f64) -> Result<Option<Estimate>> {
    Ok(most_needed(doc, sheets, dpi)?.map(|need| need.estimate))
}

/// What trapping the document pages `pages` (as [`sheets`] takes them) of `doc`, whose inks are those of `ink_doc`, takes at
/// most; or the refusal of command `id` when one can't be trapped.
pub(in crate::cmd::print) fn of_pages(
    id: &str,
    (doc, ink_doc): (&Document, &Document),
    opts: &PdfOptions,
    pages: Option<&[usize]>,
    dpi: f64,
) -> crate::Result<Option<Estimate>> {
    sheets(doc, opts, pages).and_then(|sheets| estimate(ink_doc, &sheets, dpi)).map_err(|e| crate::cmd::bad(id, e))
}

/// The one of two estimates that needs more memory.
pub(in crate::cmd::print) fn larger(most: Option<Estimate>, next: Option<Estimate>) -> Option<Estimate> {
    match (most, next) {
        (Some(most), Some(next)) => Some(if next.memory > most.memory { next } else { most }),
        (most, next) => most.or(next),
    }
}

/// Traps the plates of one page on their way to its [`PageSink`](super::plates::PageSink).
pub(super) struct PageTraps<'a> {
    doc: &'a Document,
    sheet: Option<&'a Sheet>,
    step: Option<BandTrapper<'a>>,
    /// Why the page isn't trapped though its preset says so.
    failed: Option<String>,
    /// The resolution its plates are made at.
    dpi: f64,
}

/// What became of the traps of a page.
#[derive(Default)]
pub(super) struct PageTrapped {
    /// An entry for each part of the page with a preset of its own.
    pub(super) report: Vec<Value>,
    /// Each to be read after "page N".
    pub(super) warnings: Vec<String>,
    /// What holds for every page with the same preset, to be read as it is.
    pub(super) notes: Vec<String>,
}

impl<'a> PageTraps<'a> {
    /// For page `index` of `pdf`, which `sheets` says how to trap; `None` for a job without traps.
    pub(super) fn new(doc: &'a Document, sheets: Option<&'a [Sheet]>, pdf: &[u8], index: usize, dpi: f64, fallback: &Fallback) -> Self {
        let mut out = Self { doc, sheet: None, step: None, failed: None, dpi };
        let Some(sheets) = sheets else { return out };
        out.sheet = sheets.get(index);
        match out.sheet {
            None => out.failed = Some("its trap preset can't be told".into()),
            Some(sheet) if sheet.traps(dpi) => match Photos::read(doc, sheet, pdf, index, fallback.clone()) {
                Ok(photos) => out.step = Some(BandTrapper::new(doc, sheet, photos)),
                // Without knowing where its images are, traps could land in photos.
                Err(e) => out.failed = Some(format!("its images can't be located: {e}")),
            },
            Some(_) => {}
        }
        out
    }

    /// Hands `band` on to `each`: trapped, in bands of its own, when the page is.
    pub(super) fn band(&mut self, band: &Band, mut each: impl FnMut(&Band) -> Result<()>) -> Result<()> {
        self.dpi = f64::from(band.plates.dpi);
        match &mut self.step {
            Some(step) => step.band(band, each),
            None => each(band),
        }
    }

    pub(super) fn finish(self) -> Result<PageTrapped> {
        let mut out = PageTrapped::default();
        out.warnings.extend(self.failed.as_ref().map(|why| format!("is not trapped: {why}")));
        let Some(sheet) = self.sheet else { return Ok(out) };
        let counts = self.step.map(BandTrapper::finish).transpose()?;
        for (at, area) in sheet.areas.iter().enumerate() {
            let abs = area.page.saturating_sub(1);
            let effective = &area.effective;
            let count = counts.as_ref().and_then(|counts| counts.get(at)).filter(|_| effective.trapped()).map(|(_, count)| *count);
            let mut row = json!({"page": self.doc.page_name(abs), "preset": effective.preset, "trapped": count.is_some()});
            if let Some(count) = count {
                row["edges"] = json!(count.edges);
                row["traps"] = json!(count.traps);
                row["thinSkipped"] = json!(count.thin_skipped);
                row["imageEdgesSkipped"] = json!(count.image_edges_skipped);
            }
            if let Some(why) = self.failed.as_ref().filter(|_| effective.trapped()) {
                row["reason"] = json!(why);
            }
            if let Some(settings) = &effective.settings {
                let (default, black) = widths(settings, self.dpi);
                row["widthPx"] = json!({"default": default, "black": black});
                out.notes.extend(width_warnings(settings, self.dpi).into_iter().map(|warning| format!("{}: {warning}", effective.preset)));
            }
            if let Some(page) = self.doc.page(abs) {
                out.notes.extend(trapping::warning(area.page, page, effective));
            }
            out.notes.extend(effective.default_unreadable.then(|| trapping::DEFAULT_UNREADABLE.to_owned()));
            out.report.push(row);
        }
        Ok(out)
    }
}

/// `file.print`'s `trapping` result for the entries `pages` of its trapped job.
pub(in crate::cmd::print) fn report(pages: Vec<Value>, estimate: Option<Estimate>) -> Value {
    json!({"mode": "builtIn", "pages": pages, "estimate": estimate.map(Estimate::to_json)})
}

/// What a trapped job says of its pages together.
pub(in crate::cmd::print) fn job_warnings(pages: &[Value]) -> Vec<String> {
    let trapped: Vec<&Value> = pages.iter().filter(|page| page["trapped"] == true).collect();
    let mut out = Vec::new();
    if trapped.is_empty() {
        if pages.iter().all(|page| page.get("reason").is_none()) {
            out.push("Trapping: no printed page has a trap preset that makes traps at this resolution".to_owned());
        }
        return out;
    }
    let none = |key: &str| trapped.iter().all(|page| page[key] == 0);
    let full_widths = trapped.iter().all(|page| page["widthPx"]["default"] != 0 && page["widthPx"]["black"] != 0);
    if full_widths && ["traps", "thinSkipped", "imageEdgesSkipped"].into_iter().all(none) {
        out.push("Trapping: no abutting colours need a trap".to_owned());
    }
    out
}
