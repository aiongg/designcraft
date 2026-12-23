//! `file.print`: the PDF of each job, then its submission to the spooler.

#[cfg(not(target_arch = "wasm32"))]
use craft_print::submission::Failure;
#[cfg(not(target_arch = "wasm32"))]
use designcraft_compose::Cache;
#[cfg(not(target_arch = "wasm32"))]
use designcraft_doc::Document;
#[cfg(not(target_arch = "wasm32"))]
use designcraft_pdf::RasterBudget;
use serde_json::Value;
#[cfg(not(target_arch = "wasm32"))]
use serde_json::json;
#[cfg(not(target_arch = "wasm32"))]
use std::sync::Arc;

#[cfg(not(target_arch = "wasm32"))]
use super::failure::{PrintStage, describe_failure};
#[cfg(not(target_arch = "wasm32"))]
use super::graphics::{Fonts, SendData};
#[cfg(not(target_arch = "wasm32"))]
use super::grayscale;
use super::paper::SheetKeys;
#[cfg(not(target_arch = "wasm32"))]
use super::paper::{Ask, Sheets};
#[cfg(not(target_arch = "wasm32"))]
use super::pdf_file::{PdfFile, linked_paths};
#[cfg(not(target_arch = "wasm32"))]
use super::presets::Named;
use super::selection::{self, visible_jobs};
#[cfg(not(target_arch = "wasm32"))]
use super::separation::{self, plates::PlateMaker};
use super::separation::{Pages, Separation};
use super::{PageOrder, bitmap, build_job, color, groups, pass_through, stored_paper};
#[cfg(not(target_arch = "wasm32"))]
use super::{driver, failure};
#[cfg(windows)]
use super::driver_dialog;
#[cfg(not(target_arch = "wasm32"))]
use crate::EngineError;
use crate::cmd::{bad, export};
use crate::{Result, Session};

pub(super) fn print(s: &mut Session, p: &Value) -> Result<Value> {
    #[cfg(target_arch = "wasm32")]
    {
        let mut params = selection::params(s, p)?;
        stored_paper::settle(p, &mut params, craft_print::backend(), false);
        let p = &params;
        let p = &color::ColorPlan::parse("file.print", p)?.apply(p);
        let p = &SheetKeys::parse("file.print", p)?.page_params(p);
        let d = &selection::printed_document(&s.doc()?.doc, p)?;
        let opts = export::options_for("file.print", p, d.page_count())?;
        let order = PageOrder::parse("file.print", p, opts.spreads)?;
        let job = build_job("file.print", p, String::new(), craft_print::backend())?;
        check(p, &job)?;
        visible_jobs(d, &s.cache, p, &opts, &order)?;
        Err(bad("file.print", "printing isn't available on the web: export a PDF and print it"))
    }
    #[cfg(not(target_arch = "wasm32"))]
    print_with(s, p, send)
}

/// Sends `pdf` to the system's print queue and returns what that answered.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn send(pdf: &[u8], job: &craft_print::Job) -> std::result::Result<String, Failure> {
    craft_print::submit_cancellable_with_receipt(pdf, job, &mut |_, _| {}, &craft_print::Cancel::new()).map(|receipt| receipt.message)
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
    /// Attaches settings returned by the native dialog to the next `file.print` or `book.print` command.
    /// The command consumes the settings on every result and uses them only for the chosen queue.
    /// The host clears the staging slot if it does not dispatch the command.
    pub fn stage_print_driver_settings(&mut self, settings: Option<craft_print::DriverSettings>) {
        match self.active_mut() {
            Some(active) => active.staged_print_driver_settings.0 = settings,
            // A book prints without an open document.
            None => self.staged_print_driver_settings.0 = settings,
        }
    }

    /// The staged settings, which this takes from their slot.
    pub(super) fn take_print_driver_settings(&mut self) -> Option<craft_print::DriverSettings> {
        let of_session = self.staged_print_driver_settings.0.take();
        self.active_mut().and_then(|active| active.staged_print_driver_settings.0.take()).or(of_session)
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub(super) fn print_with(
    s: &mut Session,
    p: &Value,
    submit: impl FnMut(&[u8], &craft_print::Job) -> std::result::Result<String, Failure>,
) -> Result<Value> {
    print_with_backend(s, p, craft_print::backend(), submit)
}

#[cfg(not(target_arch = "wasm32"))]
pub(super) fn print_with_backend(
    s: &mut Session,
    p: &Value,
    backend: Option<craft_print::Backend>,
    submit: impl FnMut(&[u8], &craft_print::Job) -> std::result::Result<String, Failure>,
) -> Result<Value> {
    print_within(s, p, backend, PICTURE_LIMIT, submit)
}

/// The most compressed data the pages printed as pictures may hold, over every job of a print: all
/// jobs are made before the first is sent.
#[cfg(not(target_arch = "wasm32"))]
const PICTURE_LIMIT: usize = 1 << 30;

/// [`print_with_backend`] with at most `limit` bytes of compressed pictures.
#[cfg(not(target_arch = "wasm32"))]
pub(super) fn print_within(
    s: &mut Session,
    p: &Value,
    backend: Option<craft_print::Backend>,
    limit: usize,
    submit: impl FnMut(&[u8], &craft_print::Job) -> std::result::Result<String, Failure>,
) -> Result<Value> {
    #[cfg(windows)]
    let driver_settings = s.take_print_driver_settings();
    // After the staged settings are taken, so a refused `preset` consumes them too.
    let preset = Named::of(s, p);
    let base = separation::base(s, p);
    let (file, mut params) = PdfFile::split("file.print", &selection::params(s, p)?)?;
    let no_paper = stored_paper::settle(p, &mut params, backend, true);
    let p = &params;
    let colors = color::ColorPlan::parse("file.print", p)?;
    let p = &colors.apply(p);
    let sheet_keys = SheetKeys::parse("file.print", p)?;
    let p = &sheet_keys.page_params(p);
    let d = &selection::printed_document(&s.doc()?.doc, p)?;
    let page_count = d.page_count();
    let opts = export::options_for("file.print", p, page_count)?;
    let order = PageOrder::parse("file.print", p, opts.spreads)?;
    let base_job = build_job("file.print", p, d.title.clone(), backend)?;
    let (send, fonts) = (SendData::parse("file.print", p)?, Fonts::parse("file.print", p)?);
    let Checked { bitmap, per_job, separation, pass_through } = check(p, &base_job)?;
    check_paper(&base_job)?;
    #[cfg(windows)]
    let base_job = with_driver_settings(base_job, driver_settings);
    let ask = if file.is_some() { Ask::File } else { Ask::Printer };
    let sheets = Sheets::find("file.print", p, &sheet_keys, ask, backend)?;
    // In groups of `pagesPerJob`.
    let jobs = visible_jobs(d, &s.cache, p, &opts, &order)?;
    if let Some(file) = &file {
        PdfFile::check_jobs("file.print", p, jobs.list.len())?;
        let st = s.doc()?;
        file.check_target("file.print", s, [(st.path.as_deref(), linked_paths(&st.doc).as_slice())])?;
    }
    let mut parts: Vec<_> = jobs.list.into_iter().flat_map(|(title, pages)| groups::split(d, title, pages, per_job, opts.spreads)).collect();
    groups::tell_apart(&mut parts);
    // The document's pages that print; null for all of them.
    let printed: Option<Vec<Vec<usize>>> = parts.iter().map(|(_, pages)| pages.clone()).collect();
    let printed = json!(printed.map(|jobs| jobs.concat().into_iter().map(|page| page + 1).collect::<Vec<_>>()));
    let dry = p.get("dryRun").and_then(Value::as_bool).unwrap_or(false);
    let ink_doc = colors.document(d);
    let inks = separation.inks("file.print", &ink_doc)?;
    let destination = colors.plates_into(d);
    let budget = &RasterBudget::new(limit);
    let maker = PlateMaker { doc: &ink_doc, settings: &separation, inks: &inks, destination, budget };
    let pictures = Pictures { doc: d, maker, bitmap, spreads: opts.spreads, dry, sources: None, bitmap_pages: Vec::new(), plate_pages: Vec::new() };
    let mut out = Value::Null;
    let (mut total_pages, mut total_sheets, mut total_bytes) = (0usize, 0usize, 0usize);
    let mut paper = Value::Null;
    let told = colors.warnings().into_iter().filter(|text| file.is_none() || PdfFile::keeps(text));
    let told = told.chain(file.iter().flat_map(PdfFile::notes));
    let (mut titles, mut warnings) = (Vec::new(), told.map(str::to_owned).collect::<Vec<_>>());
    warnings.extend(selection::plate_warnings(p, &opts)?.into_iter().map(str::to_owned));
    warnings.extend(separation::left_out(base.as_ref(), p, &separation).map(str::to_owned));
    if jobs.mixed && (file.is_none() || sheet_keys.active()) {
        warnings.push(sheet_keys.sizes_differ().to_owned());
    }
    warnings.extend(sheet_keys.warnings());
    warnings.extend(no_paper);
    // Every job's PDF first, so a failing one sends nothing.
    let mut ready = Vec::new();
    let mut found = Found { warnings, ..Found::default() };
    let mut maker = PageMaker { s, doc: d, cache: &s.cache, colors: &colors, params: p, send, pictures };
    for (title, resolved_pages) in parts {
        let mut job = craft_print::Job { title: title.clone(), ..base_job.clone() };
        let mut pdf = maker.make(&mut job, resolved_pages.clone(), &mut found)?;
        let mut sheet_count = pdf.pages;
        // On paper, unless none of the job's pages has ink.
        if let Some(sheets) = sheets.as_ref().filter(|_| pdf.pages > 0) {
            let opts = designcraft_pdf::PdfOptions { pages: resolved_pages, ..opts.clone() };
            let printed = maker.pictures.sources.take();
            let made = sheets.make((d, &opts, separation.film), printed.as_deref(), &mut pdf, &mut job)?;
            found.tell(std::mem::take(&mut pdf.warnings));
            total_sheets += made.sheets;
            sheet_count = made.sheets;
            if paper.is_null() {
                paper = made.paper;
            }
        } else {
            total_sheets += pdf.pages;
        }
        // None of the job's pages has ink on a plate that prints.
        if pdf.pages == 0 {
            continue;
        }
        driver::keep_pages(&mut job, sheet_count, backend);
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
    let mut content = p.clone();
    if let Some(content) = content.as_object_mut() {
        content.insert("pages".into(), printed);
    }
    found.tell(export::content_warnings(d, &s.cache, &content)?);
    let Found { replaced, subset_fallbacks, mut warnings } = found;
    let Pictures { bitmap_pages, plate_pages, .. } = maker.pictures;
    let mut submissions = Vec::new();
    if let Some(file) = &file {
        let (pdf, _) = ready.first().ok_or_else(|| bad("file.print", "there is no page to write"))?;
        if !dry {
            file.write(pdf)?;
        }
        out["path"] = json!(file.path());
    } else if !dry {
        submissions = submit_all(&ready, submit)?;
    }
    warnings.extend(driver::layout_warnings(&base_job.options, separation.mode == color::ColorMode::Separations));
    warnings.extend(content_notes(replaced, dry, send, bitmap.is_some(), base_job.grayscale));
    warnings.extend(picture_warnings(&separation, bitmap.is_some(), base_job.grayscale, opts.standard));
    if file.is_none() {
        warnings.extend(groups::size_warning(ready.iter().map(|(pdf, _)| pdf.len()).max().unwrap_or(0), ready.len()));
    }
    out["destination"] = json!(if file.is_some() { "file" } else { "printer" });
    out["passThrough"] = json!(pass_through);
    out["graphics"] = json!({"sendData": send.id(), "replaced": replaced});
    out["fonts"] = json!({"mode": fonts.id(), "subsetFallbacks": subset_fallbacks});
    out["proof"] = json!(separation.pages == Pages::Proof);
    out["separations"] = describe_plates(&separation, plate_pages);
    out["bitmap"] = bitmap.map_or(Value::Null, |dpi| json!({"dpi": dpi, "pages": bitmap_pages}));
    out["pages"] = json!(total_pages);
    out["sheets"] = json!(total_sheets);
    out["paper"] = paper;
    out["skippedHidden"] = json!(jobs.skipped_hidden);
    out["skippedBlank"] = json!(jobs.skipped_blank.iter().map(|&page| selection::position(d, page)).collect::<Vec<_>>());
    out["sizes"] = json!(jobs.sizes);
    out["bytes"] = json!(total_bytes);
    out["warnings"] = json!(warnings);
    out["jobs"] = json!(titles);
    out["submissions"] = json!(submissions);
    out["colour"] = colors.describe(&s.doc()?.doc);
    if let Some(preset) = preset {
        preset.tell(&mut out);
    }
    Ok(out)
}

/// Refuses a paper the job's queue doesn't have. A queue that is gone has no papers, so that is said instead.
#[cfg(not(target_arch = "wasm32"))]
pub(super) fn check_paper(job: &craft_print::Job) -> Result<()> {
    #[cfg(unix)]
    if let Some((_, requested)) = job.options.iter().find(|(key, _)| key == "media")
        && let Some(printer) = &job.printer
        && !offers(printer, requested)
    {
        return Err(paper_refusal(printer, queue_names().as_deref()));
    }
    #[cfg(not(unix))]
    let _ = job;
    Ok(())
}

/// Whether the queue `printer` lists the paper `media`.
#[cfg(unix)]
pub(super) fn offers(printer: &str, media: &str) -> bool {
    craft_print::cups::media_catalog(printer).sizes.iter().any(|paper| paper.key == media)
}

/// The names of the system's queues; `None` when the print service doesn't answer.
#[cfg(unix)]
pub(super) fn queue_names() -> Option<Vec<String>> {
    let queues: Vec<String> = craft_print::printer_queues().into_iter().map(|queue| queue.name).collect();
    // The list is empty as well when the service doesn't answer.
    let answers = || craft_print::cups::configured_servers().is_ok_and(|servers| craft_print::cups::queues_at(&servers, false).is_ok());
    (!queues.is_empty() || answers()).then_some(queues)
}

/// Whether `printer` is one of `queues`, or an instance of one: a queue with settings of its own, which stand after its name.
#[cfg(unix)]
pub(super) fn is_queue(printer: &str, queues: &[String]) -> bool {
    let queue = printer.split_once('/').map_or(printer, |(queue, _)| queue);
    queues.iter().any(|known| known == printer || known == queue)
}

/// Why a job for `printer` can't have the paper it asks for, when the system has `queues` (`None`: it doesn't answer).
#[cfg(unix)]
pub(super) fn paper_refusal(printer: &str, queues: Option<&[String]>) -> EngineError {
    match queues {
        None => failure::no_service(),
        Some(queues) if !is_queue(printer, queues) => failure::gone(printer),
        Some(_) => bad("file.print", "`media`: the selected printer does not advertise this paper"),
    }
}

/// `job` with the native dialog's settings, where they are its queue's, and without the choices taken back after it.
#[cfg(windows)]
pub(super) fn with_driver_settings(job: craft_print::Job, settings: Option<craft_print::DriverSettings>) -> craft_print::Job {
    let driver_settings = settings.filter(|settings| job.printer.as_deref() == Some(settings.printer()));
    let driver_settings = driver_settings.map(|settings| driver_dialog::settled_driver_settings(&job, settings));
    craft_print::Job { driver_settings, ..job }
}

/// Sends the PDFs of `ready` to the spooler in order, up to the first it refuses, and says what it answered to each.
#[cfg(not(target_arch = "wasm32"))]
pub(super) fn submit_all(
    ready: &[(Vec<u8>, craft_print::Job)],
    mut submit: impl FnMut(&[u8], &craft_print::Job) -> std::result::Result<String, Failure>,
) -> Result<Vec<Value>> {
    let mut submissions = Vec::new();
    for (pdf, job) in ready {
        match submit(pdf, job) {
            Ok(receipt) => submissions.push(json!({"title": job.title, "receipt": receipt})),
            Err(error) => return Err(failure::sending(&error, job.printer.as_deref(), submissions.len(), ready.len())),
        }
    }
    Ok(submissions)
}

/// What making a print's PDFs found, over all of them.
#[cfg(not(target_arch = "wasm32"))]
#[derive(Default)]
pub(super) struct Found {
    /// How many graphics are replaced by frames.
    pub(super) replaced: usize,
    /// The fonts sent as subsets where the whole font was asked for.
    pub(super) subset_fallbacks: Vec<String>,
    /// Each text once.
    pub(super) warnings: Vec<String>,
}

#[cfg(not(target_arch = "wasm32"))]
impl Found {
    pub(super) fn tell(&mut self, warnings: Vec<String>) {
        for warning in warnings {
            if !self.warnings.contains(&warning) {
                self.warnings.push(warning);
            }
        }
    }
}

/// Makes the PDFs of a print from the pages of one document.
#[cfg(not(target_arch = "wasm32"))]
pub(super) struct PageMaker<'a> {
    pub(super) s: &'a Session,
    pub(super) doc: &'a Arc<Document>,
    /// The compositions of `doc`.
    pub(super) cache: &'a Cache,
    pub(super) colors: &'a color::ColorPlan,
    /// The parameters of the print, as [`color::ColorPlan::apply`] gives them.
    pub(super) params: &'a Value,
    pub(super) send: SendData,
    pub(super) pictures: Pictures<'a>,
}

#[cfg(not(target_arch = "wasm32"))]
impl PageMaker<'_> {
    /// The PDF that Export PDF writes with the print's settings, on `pages` (0-based; every page without a list), in the
    /// print's colours and, where `job` prints pictures, with its pages made into them. It has no pages when none of them has
    /// ink on a plate that prints.
    pub(super) fn make(&mut self, job: &mut craft_print::Job, pages: Option<Vec<usize>>, found: &mut Found) -> Result<designcraft_pdf::ExportReport> {
        let mut params = self.params.clone();
        if let (Some(pages), Some(o)) = (&pages, params.as_object_mut()) {
            o.insert("pages".into(), json!(pages.iter().map(|p| p.saturating_add(1)).collect::<Vec<_>>()));
        }
        let mut pdf = self.colors.export(self.s, self.doc, self.cache, &params).map_err(failure::preparing)?;
        if self.send == SendData::None {
            let opts = export::options_for("file.print", &params, self.doc.page_count())?;
            found.replaced += designcraft_pdf::drawn_graphics(self.doc, self.cache, &opts).map_err(|e| bad("file.print", e.to_string()))?;
        }
        for font in std::mem::take(&mut pdf.subset_fallbacks) {
            if !found.subset_fallbacks.contains(&font) {
                found.subset_fallbacks.push(font);
            }
        }
        let stage = self.pictures.stage(job);
        self.pictures.convert(&mut pdf, job, pages).map_err(|error| {
            let error = if self.pictures.maker.budget.passed() { format!("{error}: {}", self.pictures.smaller()) } else { error };
            EngineError::Other(describe_failure(stage, None, &error))
        })?;
        found.tell(std::mem::take(&mut pdf.warnings));
        Ok(pdf)
    }
}

/// What a print says of its graphics, `replaced` of them by frames, and of pages printed as bitmaps.
#[cfg(not(target_arch = "wasm32"))]
pub(super) fn content_notes(replaced: usize, dry: bool, send: SendData, bitmap: bool, gray: bool) -> Vec<String> {
    let mut out = Vec::new();
    if replaced > 0 {
        out.push(format!("Graphics are replaced by frames: {replaced} graphics"));
    }
    if dry && send != SendData::None {
        out.extend(send.warning().map(str::to_owned));
    }
    if bitmap {
        let spots = if gray { "grey" } else { "RGB" };
        out.push(format!("Print as Bitmap: pages are printed as pictures; text is not selectable and spot colours are {spots}"));
    }
    out
}

/// The separations of a print as its result reports them, with what each page of `pages` prints; null for composite pages.
#[cfg(not(target_arch = "wasm32"))]
pub(super) fn describe_plates(separation: &Separation, pages: Vec<Value>) -> Value {
    match separation.pages {
        Pages::Composite | Pages::Overprint => Value::Null,
        Pages::Plates | Pages::Proof => json!({
            "dpi": separation.dpi,
            "pages": pages,
            "flip": separation.film.flip_id(),
            "negative": separation.film.negative,
            "output": if separation.pages == Pages::Proof { "proof" } else { "plates" },
        }),
    }
}

/// What a job whose pages are pictures says besides what each page does.
#[cfg(not(target_arch = "wasm32"))]
pub(super) fn picture_warnings(separation: &Separation, bitmap: bool, gray: bool, standard: designcraft_pdf::Standard) -> Vec<String> {
    let overprint = (separation.pages == Pages::Overprint).then(|| "Simulate Overprint: pages are printed as pictures".to_owned());
    overprint.into_iter().chain(lost_standard(separation, bitmap, gray, standard)).collect()
}

/// Says that a job of `standard` loses it because its pages are made into pictures: plates, a proof, bitmaps or `gray` pages.
pub(super) fn lost_standard(separation: &Separation, bitmap: bool, gray: bool, standard: designcraft_pdf::Standard) -> Option<String> {
    let what = match separation.pages {
        Pages::Plates | Pages::Proof => "Separations",
        Pages::Overprint => "Simulate Overprint",
        Pages::Composite if bitmap => "Print as Bitmap",
        Pages::Composite if gray => "Composite Gray",
        Pages::Composite => return None,
    };
    (standard != designcraft_pdf::Standard::None).then(|| format!("{what}: the printed pages don't keep the PDF standard"))
}

/// Makes a job's pages into the pictures it asks for, and notes what it did for each page.
#[cfg(not(target_arch = "wasm32"))]
pub(super) struct Pictures<'a> {
    pub(super) doc: &'a Document,
    pub(super) maker: PlateMaker<'a>,
    /// The resolution of Print as Bitmap.
    pub(super) bitmap: Option<f64>,
    pub(super) spreads: bool,
    pub(super) dry: bool,
    /// The job's page each page of its PDF was made of, when the pages are plates.
    pub(super) sources: Option<Vec<usize>>,
    pub(super) bitmap_pages: Vec<Value>,
    pub(super) plate_pages: Vec<Value>,
}

#[cfg(not(target_arch = "wasm32"))]
impl Pictures<'_> {
    /// What makes a print's pictures hold less.
    fn smaller(&self) -> &'static str {
        match self.maker.settings.pages {
            Pages::Plates => "lower `plateResolution`, or print fewer pages or fewer inks at a time",
            Pages::Proof | Pages::Overprint => "lower `plateResolution`, or print fewer pages at a time",
            Pages::Composite if self.bitmap.is_some() => "lower `bitmapResolution`, or print fewer pages at a time",
            Pages::Composite => "print fewer pages at a time",
        }
    }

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
            self.sources = Some(made.sources);
            pdf.warnings.extend(made.warnings);
            self.plate_pages.extend(made.reports);
        } else if let Some(dpi) = self.bitmap {
            let names = names();
            let done = bitmap::convert(&pdf.bytes, &job.title, dpi, job.grayscale.then_some(film), &names, self.maker.budget)?;
            pdf.bytes = done.pdf;
            for (page, drawn) in names.into_iter().zip(done.dpi) {
                if drawn < dpi - 0.5 {
                    pdf.warnings.push(format!("page {page} printed at {drawn:.0} dpi, not {dpi:.0}: the page is too large at that resolution"));
                }
                self.bitmap_pages.push(json!({"page": page, "dpi": drawn.round()}));
            }
        } else if job.grayscale && !self.dry {
            pdf.bytes = grayscale::convert(&pdf.bytes, &job.title, film, &names(), self.maker.budget)?;
        } else {
            return Ok(());
        }
        // The pages are neutral now: the driver's grayscale request must not make the job refuse.
        job.grey_pages = job.grayscale;
        Ok(())
    }
}
