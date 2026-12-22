//! `file.printLayout`: where a print job's sheets land on the paper, worked out from the page boxes of the PDF the job
//! sends ([`page_sheets`]). Nothing is drawn, exported or sent.

use std::borrow::Cow;
use std::sync::Arc;

use designcraft_doc::Document;
use designcraft_geom::{Affine, Rect};
use designcraft_pdf::sheets::{cut, place_on_paper};
use designcraft_pdf::{PageSheet, PdfOptions, page_sheets};
use serde_json::{Value, json};

use super::color::{ColorMode, ColorPlan};
use super::pdf_file::PdfFile;
use super::selection::{self, Jobs};
use super::separation::Film;
use super::{PageOrder, build_job, run, scope};
use crate::cmd::{bad, export, str_param};
use crate::{EngineError, Result, Session};

const ID: &str = "file.printLayout";

/// The warning for a job whose paper nobody named.
const PAPER_UNKNOWN: &str = "The paper size is not known; the preview assumes paper that exactly fits the page";
const OFF_PAPER: &str = "The page, bleed, slug or marks do not fit the paper";
const OFF_PRINTABLE: &str = "Part of the page falls outside the printable area";
/// The warnings that say what a sheet's `overflow` shows.
pub const OVERFLOW_WARNINGS: [&str; 2] = [OFF_PAPER, OFF_PRINTABLE];

/// Unprintable edges in points: left, top, right, bottom.
type Margins = [f64; 4];

/// The paper a job prints on, in points.
#[derive(Clone, Debug, PartialEq)]
pub struct PrintPaper {
    pub width: f64,
    pub height: f64,
    /// The printer's name for it.
    pub label: Option<String>,
    /// The edges the printer can't print on: left, top, right, bottom. `None`: not known.
    pub margins: Option<Margins>,
}

impl PrintPaper {
    /// The default paper of the queue `printer` with its margins, `None` when the queue doesn't say. Asks the queue, so it
    /// belongs on a worker thread.
    pub fn default_of(printer: &str) -> Option<Self> {
        printer_paper(printer, None, None).ok().flatten()
    }

    fn area(&self) -> Rect {
        Rect::new(0.0, 0.0, self.width, self.height)
    }

    /// The part the printer can print on, when its margins are known and leave any.
    pub fn printable(&self) -> Option<Rect> {
        let [left, top, right, bottom] = self.margins.filter(|margins| margins.iter().all(|edge| *edge >= 0.0))?;
        let (x1, y1) = (self.width - right, self.height - bottom);
        (left < x1 && top < y1).then(|| Rect::new(left, top, x1, y1))
    }
}

/// The document whose pages a print with the parameters `p` draws, for a preview of them: `doc`, or a copy with the parent
/// pages laid after its own ([`Document::laid_parent_pages`]) or with the layers and non-printing objects that print shown.
/// Guides that print are not in it.
pub fn drawn_document(doc: &Arc<Document>, p: &Value) -> Result<Arc<Document>> {
    let printed = selection::printed_document(doc, p)?;
    let scoped = match scope::scope("file.print", p)?.document(&printed) {
        Cow::Borrowed(_) => None,
        Cow::Owned(scoped) => Some(Arc::new(scoped)),
    };
    Ok(scoped.unwrap_or(printed))
}

/// `file.printLayout`. The parameters are read by the functions `file.print` reads them with, in the same order, so the
/// ones that command refuses are refused here in the same words, under this command's name.
pub(super) fn print_layout(s: &mut Session, given: &Value) -> Result<Value> {
    layout(s, given).map_err(|e| match e {
        EngineError::BadParams { msg, .. } => bad(ID, msg),
        e => e,
    })
}

fn layout(s: &mut Session, given: &Value) -> Result<Value> {
    #[cfg(not(target_arch = "wasm32"))]
    if given.get("documents").is_some() {
        return super::book::print_layout(s, given);
    }
    let (file, p) = PdfFile::split("file.print", &selection::params(s, given)?)?;
    let p = &p;
    let doc = &selection::printed_document(&s.doc()?.doc, p)?;
    let colors = ColorPlan::parse("file.print", p)?;
    let opts = export::options_for("file.print", &colors.apply(p), doc.page_count())?;
    let order = PageOrder::parse("file.print", p, opts.spreads)?;
    let job = build_job("file.print", p, String::new(), craft_print::backend())?;
    let film = run::check(p, &job)?.separation.film;
    let (sheets, jobs) = job_sheets(doc, p, &opts, &order)?;
    describe(doc, p, &Laid { colors: &colors, job: &job, to_file: file.is_some(), film, sheets: &sheets, jobs: &jobs })
}

/// The sheets of a print, and the settings that place them on the paper.
pub(super) struct Laid<'a> {
    pub(super) colors: &'a ColorPlan,
    pub(super) job: &'a craft_print::Job,
    /// The print is saved as a PDF.
    pub(super) to_file: bool,
    pub(super) film: Film,
    pub(super) sheets: &'a [PageSheet],
    pub(super) jobs: &'a Jobs,
}

/// The layout of the sheet that `p` shows of those of `doc`.
pub(super) fn describe(doc: &Document, p: &Value, laid: &Laid<'_>) -> Result<Value> {
    let Laid { colors, job, to_file, film, sheets, jobs } = *laid;
    let shown = shown_sheet(p, sheets.len())?;
    let sheet = sheets.get(shown).ok_or_else(|| bad(ID, "nothing to print"))?;
    let given_paper = paper(p)?;
    let mut warnings = Vec::new();
    // A PDF file has no paper: its pages are the sheets.
    if given_paper.is_none() && !to_file {
        warnings.push(PAPER_UNKNOWN);
    }
    let paper = given_paper.as_ref();
    let shrink = matches!(job.scaling, craft_print::Scaling::ShrinkToFit);
    let (entry, warning) = sheet_entry(doc, sheet, shown + 1, paper, shrink, film);
    warnings.extend(warning);
    let paper = match paper {
        Some(paper) => json!({"width": paper.width, "height": paper.height, "source": "printer", "label": paper.label}),
        None => json!({"width": sheet.media.width(), "height": sheet.media.height(), "source": "document", "label": null}),
    };
    let imageable = given_paper.as_ref().and_then(|paper| paper.printable().and(paper.margins));
    Ok(json!({
        "outputMode": output_mode(colors),
        "flip": {"horizontal": film.horizontal, "vertical": film.vertical},
        "paper": paper,
        "imageable": imageable.map(|[left, top, right, bottom]| json!({"left": left, "top": top, "right": right, "bottom": bottom})),
        "sheets": [entry],
        "sheetCount": sheets.len(),
        "pageCount": sheets.iter().map(|sheet| sheet.pages.len()).sum::<usize>(),
        "skippedHidden": jobs.skipped_hidden,
        "skippedBlank": jobs.skipped_blank.iter().map(|&page| selection::position(doc, page)).collect::<Vec<_>>(),
        "sizes": jobs.sizes,
        // Of a book print, the document these are the sheets of.
        "document": null,
        "warnings": warnings,
        // PRT-P05: the limits and offsets of a custom paper size.
        "custom": null,
    }))
}

/// The sheets of every job `p` asks for, in the order they print, and the jobs.
fn job_sheets(doc: &Document, p: &Value, opts: &PdfOptions, order: &PageOrder) -> Result<(Vec<PageSheet>, Jobs)> {
    let jobs = selection::visible_jobs(doc, p, opts, order)?;
    let mut sheets = Vec::new();
    for (_, pages) in &jobs.list {
        let opts = PdfOptions { pages: pages.clone(), ..opts.clone() };
        sheets.extend(page_sheets(doc, &opts).map_err(|e| bad(ID, e.to_string()))?);
    }
    Ok((sheets, jobs))
}

/// The 0-based sheet `previewSheet` (1-based, the first when left out) names; a number past either end is the nearest one.
fn shown_sheet(p: &Value, count: usize) -> Result<usize> {
    let Some(v) = p.get("previewSheet").filter(|v| !v.is_null()) else { return Ok(0) };
    let number = v.as_f64().filter(|n| n.fract() == 0.0).ok_or_else(|| bad(ID, format!("`previewSheet` must be a whole number, not {v}")))?;
    // The cast stops at the ends of the integer's range.
    Ok((number.max(1.0) as usize).min(count).saturating_sub(1))
}

/// `sheet`, the `number`th of the job, on `paper` (none: paper of its own size), in points from the paper's top left corner,
/// turned over as `film` says, and the warning when some of it doesn't print.
fn sheet_entry(
    doc: &Document,
    sheet: &PageSheet,
    number: usize,
    paper: Option<&PrintPaper>,
    shrink: bool,
    film: Film,
) -> (Value, Option<&'static str>) {
    let (to_paper, scale) = place(sheet.media, paper, shrink);
    let to_paper = to_paper * mirror(sheet.media, film);
    let on_paper = |r: Rect| to_paper.transform_rect_bbox(r);
    let extents = [sheet.slug, sheet.marks].into_iter().flatten().fold(sheet.bleed, |all, extent| all.union(extent));
    let printed = on_paper(extents);
    let (overflow, warning) = match paper {
        None => (Vec::new(), None),
        Some(paper) => {
            let overflow = cut(&[printed], paper.printable().unwrap_or(paper.area()).intersect(paper.area()));
            let warning = if !cut(&[printed], paper.area()).is_empty() { Some(OFF_PAPER) } else { (!overflow.is_empty()).then_some(OFF_PRINTABLE) };
            (overflow, warning)
        }
    };
    let page_boxes: Vec<_> = sheet.pages.iter().filter_map(|&page| doc.page(page)).map(|page| xywh(on_paper(page.bounds()))).collect();
    let entry = json!({
        "number": number,
        "pages": sheet.pages.iter().map(|&page| doc.page_name(page)).collect::<Vec<_>>(),
        "positions": sheet.pages.iter().map(|&page| selection::position(doc, page)).collect::<Vec<_>>(),
        "pageBoxes": page_boxes,
        "trim": xywh(on_paper(sheet.trim)),
        "bleed": xywh(on_paper(sheet.bleed)),
        "marks": sheet.marks.map(|marks| xywh(on_paper(marks))),
        "slug": sheet.slug.map(|slug| xywh(on_paper(slug))),
        "content": xywh(on_paper(sheet.media)),
        "scale": scale,
        // PRT-P05: a rectangle for each tile, and for each page of a sheet of thumbnails.
        "tiles": null,
        "thumbnails": null,
        "overflow": overflow.into_iter().map(xywh).collect::<Vec<_>>(),
    });
    (entry, warning)
}

/// Takes `content` to its place on the paper, and by which factor it scales it: shrunk to fit and centred on the printable
/// area (the whole paper when that isn't known) with `shrink`, else at its size and centred on the paper.
fn place(content: Rect, paper: Option<&PrintPaper>, shrink: bool) -> (Affine, f64) {
    let area = paper.map(|paper| if shrink { paper.printable().unwrap_or(paper.area()) } else { paper.area() });
    let placed = place_on_paper((content.width(), content.height()), area.map(|area| (area.width(), area.height())), shrink);
    let corner = area.map_or(Affine::IDENTITY, |area| Affine::translate(area.origin().to_vec2()));
    (corner * placed.matrix() * Affine::translate(-content.origin().to_vec2()), placed.scale)
}

/// Turns what is on `media` over within it.
fn mirror(media: Rect, film: Film) -> Affine {
    let side = |on: bool, ends: f64| if on { (-1.0, ends) } else { (1.0, 0.0) };
    let ((a, e), (d, f)) = (side(film.horizontal, media.x0 + media.x1), side(film.vertical, media.y0 + media.y1));
    Affine::new([a, 0.0, 0.0, d, e, f])
}

fn xywh(r: Rect) -> [f64; 4] {
    [r.x0, r.y0, r.width(), r.height()]
}

fn output_mode(colors: &ColorPlan) -> &'static str {
    match colors.mode {
        ColorMode::Unchanged => "composite",
        mode => mode.id(),
    }
}

/// The paper `p` names: `paperSize`, else the paper `media` of the printer, else the printer's default one; `None` when
/// nothing says. Without `paperSize` this asks the printer, and may wait for it.
fn paper(p: &Value) -> Result<Option<PrintPaper>> {
    let size = numbers::<2>(p, "paperSize", |size| size.iter().all(|n| *n > 0.0), "`paperSize` must be [width, height] in points")?;
    let margins = numbers::<4>(
        p,
        "imageable",
        |edges| edges.iter().all(|n| *n >= 0.0),
        "`imageable` must be the unprintable margins [left, top, right, bottom] in points",
    )?;
    let paper = match size {
        Some([width, height]) => Some(PrintPaper { width, height, label: None, margins }),
        None => match str_param(p, "printer").filter(|name| !name.trim().is_empty()) {
            Some(printer) => printer_paper(printer, str_param(p, "media"), margins)?,
            None => None,
        },
    };
    match paper {
        Some(paper) if margins.is_some() && paper.printable().is_none() => Err(bad(ID, "`imageable` leaves nothing of the paper to print on")),
        paper => Ok(paper),
    }
}

/// `N` finite numbers in the parameter `key` that are `valid`, `None` without the key; anything else is refused with
/// `refusal`.
fn numbers<const N: usize>(p: &Value, key: &str, valid: impl Fn(&[f64; N]) -> bool, refusal: &str) -> Result<Option<[f64; N]>> {
    let Some(v) = p.get(key).filter(|v| !v.is_null()) else { return Ok(None) };
    let list: Option<Vec<f64>> = v.as_array().and_then(|list| list.iter().map(|n| n.as_f64().filter(|n| n.is_finite())).collect());
    let numbers = list.and_then(|list| <[f64; N]>::try_from(list).ok()).filter(valid);
    numbers.map(Some).ok_or_else(|| bad(ID, refusal))
}

/// The paper `media` of the queue `printer`, or its default one, with `margins` or the ones the queue reports.
#[cfg(unix)]
fn printer_paper(printer: &str, media: Option<&str>, margins: Option<Margins>) -> Result<Option<PrintPaper>> {
    let catalog = craft_print::cups::media_catalog(printer);
    let Some(key) = media.or(catalog.default.as_deref()) else { return Ok(None) };
    let size = catalog.sizes.iter().find(|size| size.key == key);
    let size = size.ok_or_else(|| bad(ID, "the selected printer does not advertise this paper"))?;
    let measured =
        || craft_print::cups::paper_margins(printer, key, size.width, size.height).map(|[left, bottom, right, top]| [left, top, right, bottom]);
    Ok(Some(PrintPaper { width: size.width, height: size.height, label: Some(size.label.clone()), margins: margins.or_else(measured) }))
}

/// The default paper of the queue `printer`, with `margins` or the ones its driver reports. `file.print` takes no `media`
/// here.
#[cfg(windows)]
fn printer_paper(printer: &str, _: Option<&str>, margins: Option<Margins>) -> Result<Option<PrintPaper>> {
    let Some(catalog) = craft_print::windows_paper_catalog(printer) else { return Ok(None) };
    let paper = catalog.papers.iter().find(|paper| Some(&paper.key) == catalog.default_key.as_ref());
    Ok(paper.map(|paper| {
        let points = |mm: f64| mm * 72.0 / 25.4;
        let measured = || paper.margins.map(|[left, bottom, right, top]| [left, top, right, bottom].map(points));
        let [width, height] = [paper.width, paper.height].map(|um| points(f64::from(um) / 1000.0));
        PrintPaper { width, height, label: Some(paper.name.clone()), margins: margins.or_else(measured) }
    }))
}

#[cfg(not(any(unix, windows)))]
fn printer_paper(_: &str, _: Option<&str>, _: Option<Margins>) -> Result<Option<PrintPaper>> {
    Ok(None)
}
