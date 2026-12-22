//! `file.print`: the PDF of each job, then its submission to the spooler.

use designcraft_doc::Document;
use designcraft_pdf::PdfOptions;
use serde_json::Value;
#[cfg(not(target_arch = "wasm32"))]
use serde_json::json;

#[cfg(not(target_arch = "wasm32"))]
use super::graphics::{Fonts, SendData};
#[cfg(not(target_arch = "wasm32"))]
use super::grayscale;
use super::order::ALL_HIDDEN;
use super::separation::Separation;
#[cfg(not(target_arch = "wasm32"))]
use super::separation::{Pages, plates::PlateMaker};
use super::paper::SheetKeys;
#[cfg(not(target_arch = "wasm32"))]
use super::paper::{Ask, Sheets};
use super::{PageOrder, bitmap, build_job, color, groups};
use crate::cmd::{bad, export, export_batch};
use crate::{Result, Session};

pub(super) fn print(s: &mut Session, p: &Value) -> Result<Value> {
    #[cfg(target_arch = "wasm32")]
    {
        let p = &export::effective_params(s, "file.print", designcraft_doc::OutputKind::Print, p)?;
        let p = &color::ColorPlan::parse("file.print", p)?.apply(p);
        let p = &SheetKeys::parse("file.print", p)?.page_params(p);
        let d = &s.doc()?.doc;
        let opts = export::options(p, d.page_count())?;
        let order = PageOrder::parse("file.print", p, opts.spreads)?;
        let job = build_job("file.print", p, String::new(), craft_print::backend())?;
        check(p, &job)?;
        visible_jobs(d, p, &opts, &order)?;
        Err(bad("file.print", "printing isn't available on the web: export a PDF and print it"))
    }
    #[cfg(not(target_arch = "wasm32"))]
    print_with(s, p, craft_print::submit)
}

/// What [`check`] reads.
pub(super) struct Checked {
    /// The resolution to print pages as bitmaps at, if they are.
    pub(super) bitmap: Option<f64>,
    /// The most pages a job may hold, if set.
    pub(super) per_job: Option<usize>,
    pub(super) separation: Separation,
}

/// Checks the keys that depend on each other or on the rest of `job`.
pub(super) fn check(p: &Value, job: &craft_print::Job) -> Result<Checked> {
    let bitmap = bitmap::resolution("file.print", p)?;
    if bitmap.is_some() {
        bitmap::check_mode("file.print", color::ColorMode::resolve("file.print", p)?)?;
    }
    let per_job = groups::pages_per_job("file.print", p)?;
    groups::check_copies("file.print", per_job, job)?;
    Ok(Checked { bitmap, per_job, separation: Separation::parse("file.print", p)? })
}

#[cfg(windows)]
impl Session {
    /// Attaches settings returned by the native dialog to the next `file.print` command.
    /// The command consumes the settings on every result and uses them only for the chosen queue.
    /// The host clears the staging slot if it does not dispatch the command.
    pub fn stage_print_driver_settings(&mut self, settings: Option<craft_print::DriverSettings>) {
        if let Some(active) = self.active_mut() {
            active.staged_print_driver_settings.0 = settings;
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub(super) fn print_with(
    s: &mut Session,
    p: &Value,
    submit: impl FnMut(&[u8], &craft_print::Job) -> std::result::Result<String, craft_print::Error>,
) -> Result<Value> {
    print_with_backend(s, p, craft_print::backend(), submit)
}

#[cfg(not(target_arch = "wasm32"))]
pub(super) fn print_with_backend(
    s: &mut Session,
    p: &Value,
    backend: Option<craft_print::Backend>,
    mut submit: impl FnMut(&[u8], &craft_print::Job) -> std::result::Result<String, craft_print::Error>,
) -> Result<Value> {
    #[cfg(windows)]
    let driver_settings = s.active_mut().and_then(|active| active.staged_print_driver_settings.0.take());
    // After the staged settings are taken, so a refused `preset` consumes them too.
    let p = &export::effective_params(s, "file.print", designcraft_doc::OutputKind::Print, p)?;
    let colors = color::ColorPlan::parse("file.print", p)?;
    let p = &colors.apply(p);
    let sheet_keys = SheetKeys::parse("file.print", p)?;
    let p = &sheet_keys.page_params(p);
    let d = &s.doc()?.doc;
    let page_count = d.page_count();
    let opts = export::options(p, page_count)?;
    let order = PageOrder::parse("file.print", p, opts.spreads)?;
    let base_job = build_job("file.print", p, d.title.clone(), backend)?;
    let (send, fonts) = (SendData::parse("file.print", p)?, Fonts::parse("file.print", p)?);
    let Checked { bitmap, per_job, separation } = check(p, &base_job)?;
    #[cfg(unix)]
    if let Some((_, requested)) = base_job.options.iter().find(|(key, _)| key == "media")
        && let Some(printer) = &base_job.printer
        && !craft_print::cups::media_catalog(printer).sizes.iter().any(|paper| paper.key == *requested)
    {
        return Err(bad("file.print", "the selected printer does not advertise this paper"));
    }
    #[cfg(windows)]
    let base_job = {
        let driver_settings = driver_settings.filter(|settings| base_job.printer.as_deref() == Some(settings.printer()));
        craft_print::Job { driver_settings, ..base_job }
    };
    let sheets = Sheets::find("file.print", p, &sheet_keys, Ask::Printer, backend)?;
    // In groups of `pagesPerJob`.
    let (jobs, skipped_hidden) = visible_jobs(d, p, &opts, &order)?;
    let parts: Vec<_> = jobs.into_iter().flat_map(|(title, pages)| groups::split(d, title, pages, per_job, opts.spreads)).collect();
    let dry = p.get("dryRun").and_then(Value::as_bool).unwrap_or(false);
    let ink_doc = colors.document(d);
    let inks = separation.inks("file.print", &ink_doc)?;
    let destination = colors.plates_into(d);
    let maker = PlateMaker { doc: &ink_doc, settings: &separation, inks: &inks, destination };
    let mut pictures = Pictures { doc: d, maker, bitmap, spreads: opts.spreads, dry, sources: None, bitmap_pages: Vec::new(), plate_pages: Vec::new() };
    let mut out = Value::Null;
    let (mut total_pages, mut total_sheets, mut total_bytes) = (0usize, 0usize, 0usize);
    let mut paper = Value::Null;
    let (mut titles, mut warnings) = (Vec::new(), colors.warnings().into_iter().map(str::to_owned).collect::<Vec<_>>());
    warnings.extend(sheet_keys.warnings());
    // Every job's PDF first, so a failing one sends nothing.
    let mut ready = Vec::new();
    let mut replaced = 0;
    let mut subset_fallbacks = Vec::new();
    for (title, resolved_pages) in parts {
        let mut job = craft_print::Job { title: title.clone(), ..base_job.clone() };
        // The PDF that Export PDF writes with these settings, on the job's pages, in the job's colours.
        let mut params = p.clone();
        if let (Some(pages), Some(o)) = (&resolved_pages, params.as_object_mut()) {
            o.insert("pages".into(), json!(pages.iter().map(|p| p.saturating_add(1)).collect::<Vec<_>>()));
        }
        let mut pdf = colors.export(s, &params)?;
        if send == SendData::None {
            let opts = export::options(&params, page_count)?;
            replaced += designcraft_pdf::drawn_graphics(d, &s.cache, &opts).map_err(|e| bad("file.print", e.to_string()))?;
        }
        for font in std::mem::take(&mut pdf.subset_fallbacks) {
            if !subset_fallbacks.contains(&font) {
                subset_fallbacks.push(font);
            }
        }
        pictures.convert(&mut pdf, &mut job, resolved_pages).map_err(|error| bad("file.print", error))?;
        // On paper, unless none of the job's pages has ink.
        if let Some(sheets) = sheets.as_ref().filter(|_| pdf.pages > 0) {
            let opts = export::options(&params, page_count)?;
            let made = sheets.make((d, &opts, separation.film), pictures.sources.take().as_deref(), p, &mut pdf, &mut job, backend)?;
            total_sheets += made.sheets;
            if paper.is_null() {
                paper = made.paper;
            }
        } else {
            total_sheets += pdf.pages;
        }
        for w in std::mem::take(&mut pdf.warnings) {
            if !warnings.contains(&w) {
                warnings.push(w);
            }
        }
        // None of the job's pages has ink on a plate that prints.
        if pdf.pages == 0 {
            continue;
        }
        let command = craft_print::command_preview(&job).map_err(|e| bad("file.print", e.to_string()))?;
        total_pages += pdf.pages;
        total_bytes += pdf.bytes.len();
        out = json!({"printer": job.printer, "copies": job.copies, "command": command});
        titles.push(title);
        ready.push((pdf.bytes, job));
    }
    if ready.is_empty() && matches!(separation.pages, Pages::Plates | Pages::Proof) {
        return Err(bad("file.print", "no page has ink on a plate that prints"));
    }
    let mut submissions = Vec::new();
    if !dry {
        for (pdf, job) in &ready {
            match submit(pdf, job) {
                Ok(receipt) => submissions.push(json!({"title": job.title, "receipt": receipt})),
                Err(error) if submissions.is_empty() => return Err(bad("file.print", error.to_string())),
                Err(error) => {
                    return Err(bad(
                        "file.print",
                        format!("The spooler acknowledged {} of {} jobs before an error: {error}", submissions.len(), ready.len()),
                    ));
                }
            }
        }
    }
    if replaced > 0 {
        warnings.push(format!("Graphics are replaced by frames: {replaced} graphics"));
    }
    if dry && matches!(send, SendData::Optimized(_) | SendData::Proxy) {
        warnings.push(format!("Images are sent at reduced quality (Send Data: {})", send.label()));
    }
    if bitmap.is_some() {
        let spots = if base_job.grayscale { "grey" } else { "RGB" };
        warnings.push(format!("Print as Bitmap: pages are printed as pictures; text is not selectable and spot colours are {spots}"));
    }
    let Pictures { bitmap_pages, plate_pages, .. } = pictures;
    warnings.extend(picture_warnings(&separation, bitmap.is_some(), opts.standard));
    warnings.extend(groups::size_warning(ready.iter().map(|(pdf, _)| pdf.len()).max().unwrap_or(0), ready.len()));
    out["graphics"] = json!({"sendData": send.id(), "replaced": replaced});
    out["fonts"] = json!({"mode": fonts.id(), "subsetFallbacks": subset_fallbacks});
    out["proof"] = json!(separation.pages == Pages::Proof);
    out["separations"] = match separation.pages {
        Pages::Composite | Pages::Overprint => Value::Null,
        Pages::Plates | Pages::Proof => json!({
            "dpi": separation.dpi,
            "pages": plate_pages,
            "flip": separation.film.flip_id(),
            "negative": separation.film.negative,
            "output": if separation.pages == Pages::Proof { "proof" } else { "plates" },
        }),
    };
    out["bitmap"] = bitmap.map_or(Value::Null, |dpi| json!({"dpi": dpi, "pages": bitmap_pages}));
    out["pages"] = json!(total_pages);
    out["sheets"] = json!(total_sheets);
    out["paper"] = paper;
    out["skippedHidden"] = json!(skipped_hidden);
    out["bytes"] = json!(total_bytes);
    out["warnings"] = json!(warnings);
    out["jobs"] = json!(titles);
    out["submissions"] = json!(submissions);
    out["colour"] = colors.describe(&s.doc()?.doc, &opts);
    Ok(out)
}

/// What a job whose pages are pictures says besides what each page does.
#[cfg(not(target_arch = "wasm32"))]
fn picture_warnings(separation: &Separation, bitmap: bool, standard: designcraft_pdf::Standard) -> Vec<String> {
    let mut out = Vec::new();
    if separation.pages == Pages::Overprint {
        out.push("Simulate Overprint: pages are printed as pictures".to_owned());
    }
    let what = match separation.pages {
        Pages::Plates | Pages::Proof => "Separations",
        Pages::Overprint => "Simulate Overprint",
        Pages::Composite if bitmap => "Print as Bitmap",
        Pages::Composite => return out,
    };
    if standard != designcraft_pdf::Standard::None {
        out.push(format!("{what}: the printed pages don't keep the PDF standard"));
    }
    out
}

/// Makes a job's pages into the pictures it asks for, and notes what it did for each page.
#[cfg(not(target_arch = "wasm32"))]
struct Pictures<'a> {
    doc: &'a Document,
    maker: PlateMaker<'a>,
    /// The resolution of Print as Bitmap.
    bitmap: Option<f64>,
    spreads: bool,
    dry: bool,
    /// The job's page each page of its PDF was made of, when the pages are plates.
    sources: Option<Vec<usize>>,
    bitmap_pages: Vec<Value>,
    plate_pages: Vec<Value>,
}

#[cfg(not(target_arch = "wasm32"))]
impl Pictures<'_> {
    /// Replaces the pages of `pdf`, which are the document's `printed` ones (0-based; all without a
    /// list), where `job` prints pictures. `pdf` has no pages left when no plate of them prints.
    fn convert(
        &mut self,
        pdf: &mut designcraft_pdf::ExportReport,
        job: &mut craft_print::Job,
        printed: Option<Vec<usize>>,
    ) -> std::result::Result<(), String> {
        let film = self.maker.settings.film;
        let names = || -> Vec<String> {
            let printed = printed.unwrap_or_else(|| (0..self.doc.page_count()).collect());
            let name = |sheet: &Vec<usize>| sheet.iter().map(|&page| self.doc.page_name(page)).collect::<Vec<_>>().join("–");
            groups::sheets(self.doc, &printed, self.spreads).iter().map(name).collect()
        };
        if self.maker.settings.pages != Pages::Composite {
            let made = self.maker.make(&pdf.bytes, &job.title, &names())?;
            pdf.bytes = made.pdf.unwrap_or_default();
            pdf.pages = made.pages;
            self.sources = Some(made.sources);
            pdf.warnings.extend(made.warnings);
            self.plate_pages.extend(made.reports);
        } else if let Some(dpi) = self.bitmap {
            let done = bitmap::convert(&pdf.bytes, &job.title, dpi, job.grayscale.then_some(film)).map_err(|error| error.to_string())?;
            pdf.bytes = done.pdf;
            for (page, drawn) in names().into_iter().zip(done.dpi) {
                if drawn < dpi - 0.5 {
                    pdf.warnings.push(format!("page {page} printed at {drawn:.0} dpi, not {dpi:.0}: the page is too large at that resolution"));
                }
                self.bitmap_pages.push(json!({"page": page, "dpi": drawn.round()}));
            }
        } else if job.grayscale && !self.dry {
            pdf.bytes = grayscale::convert(&pdf.bytes, &job.title, film).map_err(|error| error.to_string())?;
        } else {
            return Ok(());
        }
        // The pages are neutral now: the driver's grayscale request must not make the job refuse.
        job.grey_pages = job.grayscale;
        Ok(())
    }
}

/// Jobs by title, with their 0-based pages (`None`: every page the parameters name).
pub(super) type JobList = Vec<(String, Option<Vec<usize>>)>;

/// [`jobs`] with each one's visible pages in print order, and how many pages were left out because their spread is
/// hidden. A layout with none left is no job; a print with none left is refused.
pub(super) fn visible_jobs(d: &Document, p: &Value, opts: &PdfOptions, order: &PageOrder) -> Result<(JobList, usize)> {
    let mut out = Vec::new();
    let mut skipped = 0;
    for (title, pages) in jobs(d, p)? {
        let job = order.job_pages(d, pages.as_deref().or(opts.pages.as_deref()))?;
        skipped += job.skipped;
        if !job.all_hidden() {
            out.push((title, job.pages));
        }
    }
    if out.is_empty() && skipped > 0 {
        return Err(bad("file.print", ALL_HIDDEN));
    }
    Ok((out, skipped))
}

/// The jobs `p` asks for: each one's title and its 0-based pages (`None`: the pages `p` names). `layouts` prints their
/// pages, in one job or a job each.
fn jobs(d: &Document, p: &Value) -> Result<JobList> {
    Ok(match p.get("layouts") {
        None | Some(Value::Null) => vec![(d.title.clone(), None)],
        Some(v) => {
            let names: Vec<String> = serde_json::from_value(v.clone()).map_err(|_| bad("file.print", "`layouts` is a list of layout names"))?;
            let groups = export_batch::layout_pages("file.print", d, &names)?;
            if p.get("separateJobs").and_then(Value::as_bool).unwrap_or(false) {
                groups.into_iter().map(|(name, pages)| (format!("{} - {name}", d.title), Some(pages))).collect()
            } else {
                vec![(d.title.clone(), Some(groups.into_iter().flat_map(|(_, p)| p).collect()))]
            }
        }
    })
}
