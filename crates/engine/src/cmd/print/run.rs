//! `file.print`: the PDF of each job, then its submission to the spooler.

#[cfg(not(target_arch = "wasm32"))]
use designcraft_doc::Document;
use serde_json::Value;
#[cfg(not(target_arch = "wasm32"))]
use serde_json::json;

#[cfg(not(target_arch = "wasm32"))]
use super::failure::{PrintStage, describe_failure};
#[cfg(not(target_arch = "wasm32"))]
use super::graphics::{Fonts, SendData};
#[cfg(not(target_arch = "wasm32"))]
use super::grayscale;
#[cfg(not(target_arch = "wasm32"))]
use super::pdf_file::PdfFile;
use super::selection::{self, visible_jobs};
use super::separation::Separation;
#[cfg(not(target_arch = "wasm32"))]
use super::separation::{Pages, plates::PlateMaker};
use super::{PageOrder, bitmap, build_job, color, groups, pass_through};
#[cfg(not(target_arch = "wasm32"))]
use super::{driver, failure};
#[cfg(not(target_arch = "wasm32"))]
use crate::EngineError;
use crate::cmd::{bad, export};
use crate::{Result, Session};

pub(super) fn print(s: &mut Session, p: &Value) -> Result<Value> {
    #[cfg(target_arch = "wasm32")]
    {
        let p = &selection::params(s, p)?;
        let p = &color::ColorPlan::parse("file.print", p)?.apply(p);
        let d = &selection::printed_document(&s.doc()?.doc, p)?;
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
    /// The printer gets the PDF as it is.
    pub(super) pass_through: bool,
}

/// Checks the keys that depend on each other or on the rest of `job`.
pub(super) fn check(p: &Value, job: &craft_print::Job) -> Result<Checked> {
    let pass_through = pass_through::parse("file.print", p)?;
    let bitmap = bitmap::resolution("file.print", p)?;
    if bitmap.is_some() {
        bitmap::check_mode("file.print", color::ColorMode::resolve("file.print", p)?)?;
    }
    let per_job = groups::pages_per_job("file.print", p)?;
    groups::check_copies("file.print", per_job, job)?;
    Ok(Checked { bitmap, per_job, separation: Separation::parse("file.print", p)?, pass_through })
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
    s.print_failure = None;
    // After the staged settings are taken, so a refused `preset` consumes them too.
    let (file, p) = PdfFile::split("file.print", &selection::params(s, p)?)?;
    let p = &p;
    let colors = color::ColorPlan::parse("file.print", p)?;
    let p = &colors.apply(p);
    let d = &selection::printed_document(&s.doc()?.doc, p)?;
    let page_count = d.page_count();
    let opts = export::options(p, page_count)?;
    let order = PageOrder::parse("file.print", p, opts.spreads)?;
    let base_job = build_job("file.print", p, d.title.clone(), backend)?;
    let (send, fonts) = (SendData::parse("file.print", p)?, Fonts::parse("file.print", p)?);
    let Checked { bitmap, per_job, separation, pass_through } = check(p, &base_job)?;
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
    // In groups of `pagesPerJob`.
    let jobs = visible_jobs(d, p, &opts, &order)?;
    if file.is_some() {
        PdfFile::check_jobs("file.print", p, jobs.list.len())?;
    }
    let parts: Vec<_> = jobs.list.into_iter().flat_map(|(title, pages)| groups::split(d, title, pages, per_job, opts.spreads)).collect();
    let dry = p.get("dryRun").and_then(Value::as_bool).unwrap_or(false);
    let ink_doc = colors.document(d);
    let inks = separation.inks("file.print", &ink_doc)?;
    let destination = colors.plates_into(d);
    let maker = PlateMaker { doc: &ink_doc, settings: &separation, inks: &inks, destination };
    let mut pictures = Pictures { doc: d, maker, bitmap, spreads: opts.spreads, dry, bitmap_pages: Vec::new(), plate_pages: Vec::new() };
    let mut out = Value::Null;
    let (mut total_pages, mut total_bytes) = (0usize, 0usize);
    let told = colors.warnings().into_iter().filter(|text| file.is_none() || PdfFile::keeps(text));
    let told = told.chain(file.iter().flat_map(PdfFile::notes));
    let (mut titles, mut warnings) = (Vec::new(), told.map(str::to_owned).collect::<Vec<_>>());
    warnings.extend(selection::plate_warnings(p, &opts)?.into_iter().map(str::to_owned));
    if jobs.mixed && file.is_none() {
        warnings.push(selection::SIZES_DIFFER.to_owned());
    }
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
        let mut pdf = colors.export(s, d, &params).map_err(failure::preparing)?;
        if send == SendData::None {
            let opts = export::options(&params, page_count)?;
            replaced += designcraft_pdf::drawn_graphics(d, &s.cache, &opts).map_err(|e| bad("file.print", e.to_string()))?;
        }
        for font in std::mem::take(&mut pdf.subset_fallbacks) {
            if !subset_fallbacks.contains(&font) {
                subset_fallbacks.push(font);
            }
        }
        let stage = pictures.stage(&job);
        pictures.convert(&mut pdf, &mut job, resolved_pages).map_err(|error| EngineError::Other(describe_failure(stage, None, &error)))?;
        for w in std::mem::take(&mut pdf.warnings) {
            if !warnings.contains(&w) {
                warnings.push(w);
            }
        }
        // None of the job's pages has ink on a plate that prints.
        if pdf.pages == 0 {
            continue;
        }
        // A file needs no spooler, so none is asked how it would send the job.
        let command = match &file {
            Some(_) => None,
            None => Some(craft_print::command_preview(&job).map_err(|e| bad("file.print", e.to_string()))?),
        };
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
    if let Some(file) = &file {
        let (pdf, _) = ready.first().ok_or_else(|| bad("file.print", "there is no page to write"))?;
        if !dry {
            file.write(pdf)?;
        }
        out["path"] = json!(file.path());
    } else if !dry {
        for (pdf, job) in &ready {
            match submit(pdf, job) {
                Ok(receipt) => submissions.push(json!({"title": job.title, "receipt": receipt})),
                Err(error) => return Err(failure::sending(s, &error, job, submissions.len(), ready.len())),
            }
        }
    }
    warnings.extend(driver::layout_warnings(&base_job.options, separation.mode == color::ColorMode::Separations));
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
    if file.is_none() {
        warnings.extend(groups::size_warning(ready.iter().map(|(pdf, _)| pdf.len()).max().unwrap_or(0), ready.len()));
    }
    out["destination"] = json!(if file.is_some() { "file" } else { "printer" });
    out["passThrough"] = json!(pass_through);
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
    out["skippedHidden"] = json!(jobs.skipped_hidden);
    out["skippedBlank"] = json!(jobs.skipped_blank.iter().map(|&page| selection::position(d, page)).collect::<Vec<_>>());
    out["sizes"] = json!(jobs.sizes);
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
    bitmap_pages: Vec<Value>,
    plate_pages: Vec<Value>,
}

#[cfg(not(target_arch = "wasm32"))]
impl Pictures<'_> {
    /// What [`Self::convert`] does to `job`'s pages, for the message when it fails.
    fn stage(&self, job: &craft_print::Job) -> PrintStage {
        let only_grey = self.maker.settings.pages == Pages::Composite && self.bitmap.is_none() && job.grayscale;
        if only_grey { PrintStage::Grey } else { PrintStage::Preparing }
    }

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
