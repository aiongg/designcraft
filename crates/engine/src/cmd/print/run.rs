//! `file.print`: the PDF of each job, then its submission to the spooler.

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
use super::color::proof::PrintProof;
#[cfg(not(target_arch = "wasm32"))]
use super::failure::{PrintStage, describe_failure};
#[cfg(not(target_arch = "wasm32"))]
use super::graphics::{Fonts, SendData};
use super::paper::SheetKeys;
#[cfg(not(target_arch = "wasm32"))]
use super::paper::{Ask, Sheets};
#[cfg(not(target_arch = "wasm32"))]
use super::pdf_file::PdfFile;
#[cfg(not(target_arch = "wasm32"))]
use super::presets::Named;
use super::selection::{self, visible_jobs};
use super::separation::Separation;
#[cfg(not(target_arch = "wasm32"))]
use super::separation::{self, Pages, plates::PlateMaker, traps};
use super::{PageOrder, bitmap, build_job, color, groups, pass_through};
#[cfg(not(target_arch = "wasm32"))]
use super::{driver, failure, grayscale, ink_notes, proof_pages};
#[cfg(not(target_arch = "wasm32"))]
use crate::EngineError;
#[cfg(not(target_arch = "wasm32"))]
use crate::cmd::export::PrintPdf;
use crate::cmd::{bad, export};
#[cfg(not(target_arch = "wasm32"))]
use crate::trapping::plates::Estimate;
use crate::{Result, Session};

pub(super) fn print(s: &mut Session, p: &Value) -> Result<Value> {
    #[cfg(target_arch = "wasm32")]
    {
        let p = &selection::params(s, p)?;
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
    submit: impl FnMut(&[u8], &craft_print::Job) -> std::result::Result<String, craft_print::Error>,
) -> Result<Value> {
    print_with_backend(s, p, craft_print::backend(), submit)
}

#[cfg(not(target_arch = "wasm32"))]
pub(super) fn print_with_backend(
    s: &mut Session,
    p: &Value,
    backend: Option<craft_print::Backend>,
    submit: impl FnMut(&[u8], &craft_print::Job) -> std::result::Result<String, craft_print::Error>,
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
    submit: impl FnMut(&[u8], &craft_print::Job) -> std::result::Result<String, craft_print::Error>,
) -> Result<Value> {
    #[cfg(windows)]
    let driver_settings = s.take_print_driver_settings();
    s.print_failure = None;
    // After the staged settings are taken, so a refused `preset` consumes them too.
    let preset = Named::of(s, p);
    let base = separation::base(s, p);
    let (file, p) = PdfFile::split("file.print", &selection::params(s, p)?)?;
    let p = &p;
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
    let preflight = crate::cmd::preflight::gate(s, "file.print", p)?;
    // In groups of `pagesPerJob`.
    let jobs = visible_jobs(d, &s.cache, p, &opts, &order)?;
    if file.is_some() {
        PdfFile::check_jobs("file.print", p, jobs.list.len())?;
    }
    let ink_warnings = ink_notes::warnings(&ink_notes::of_job(&s.cache, d, p, &colors, &opts, &jobs.list)?);
    let mut parts: Vec<_> = jobs.list.into_iter().flat_map(|(title, pages)| groups::split(d, title, pages, per_job, opts.spreads)).collect();
    groups::tell_apart(&mut parts);
    let dry = p.get("dryRun").and_then(Value::as_bool).unwrap_or(false);
    let ink_doc = colors.document(d);
    let inks = separation.inks("file.print", &ink_doc)?;
    let destination = colors.plates_into(d);
    let budget = &RasterBudget::new(limit);
    let maker = PlateMaker { doc: &ink_doc, settings: &separation, inks: &inks, destination, budget, stop: &|| false };
    // A page that can't be trapped stops the print before any page is made.
    let mut trap_estimate: Option<Estimate> = None;
    if separation.traps {
        for (_, pages) in &parts {
            trap_estimate = traps::larger(trap_estimate, traps::of_pages("file.print", (d, &ink_doc), &opts, pages.as_deref(), separation.dpi)?);
        }
    }
    let pictures = Pictures {
        doc: d,
        cache: &s.cache,
        maker,
        proof: colors.proof.as_ref(),
        bitmap,
        opts: &opts,
        dry,
        sources: None,
        bitmap_pages: Vec::new(),
        plate_pages: Vec::new(),
        trap_pages: Vec::new(),
    };
    let mut out = Value::Null;
    let (mut total_pages, mut total_sheets, mut total_bytes) = (0usize, 0usize, 0usize);
    let mut paper = Value::Null;
    let told = colors.warnings().into_iter().filter(|text| file.is_none() || PdfFile::keeps(text));
    let told = told.chain(file.iter().flat_map(PdfFile::notes));
    let (mut titles, mut warnings) = (Vec::new(), Vec::from_iter(overprint_note(&separation, &ink_doc)));
    warnings.extend(preflight);
    warnings.extend(told.map(str::to_owned));
    warnings.extend(colors.lost_inks(d, &opts).map(str::to_owned));
    warnings.extend(selection::plate_warnings(p, &opts)?.into_iter().map(str::to_owned));
    warnings.extend(separation::left_out(base.as_ref(), p, &separation).map(str::to_owned));
    if jobs.mixed && (file.is_none() || sheet_keys.active()) {
        warnings.push(sheet_keys.sizes_differ().to_owned());
    }
    warnings.extend(sheet_keys.warnings());
    warnings.extend(ink_warnings);
    // Every job's PDF first, so a failing one sends nothing.
    let mut ready = Vec::new();
    let mut found = Found { warnings, ..Found::default() };
    let mut maker = PageMaker { s, doc: d, cache: &s.cache, colors: &colors, params: p, send, pictures };
    for (title, resolved_pages) in parts {
        let mut job = craft_print::Job { title: title.clone(), ..base_job.clone() };
        let mut pdf = maker.make(&mut job, resolved_pages.clone(), &mut found)?;
        // On paper, unless none of the job's pages has ink.
        if let Some(sheets) = sheets.as_ref().filter(|_| pdf.pages > 0) {
            let opts = designcraft_pdf::PdfOptions { pages: resolved_pages, ..opts.clone() };
            let printed = maker.pictures.sources.take();
            let made = sheets.make((d, &opts, separation.film), printed.as_deref(), &mut pdf, &mut job)?;
            found.tell(std::mem::take(&mut pdf.warnings));
            total_sheets += made.sheets;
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
    let Found { replaced, subset_fallbacks, mut warnings } = found;
    let Pictures { bitmap_pages, plate_pages, trap_pages, .. } = maker.pictures;
    let mut submissions = Vec::new();
    if let Some(file) = &file {
        let (pdf, _) = ready.first().ok_or_else(|| bad("file.print", "there is no page to write"))?;
        if !dry {
            file.write(pdf)?;
        }
        out["path"] = json!(file.path());
    } else if !dry {
        submissions = submit_all(s, &ready, submit)?;
    }
    warnings.extend(driver::layout_warnings(&base_job.options, separation.mode == color::ColorMode::Separations));
    warnings.extend(content_notes(replaced, dry, send, bitmap.is_some(), base_job.grayscale));
    if separation.traps {
        warnings.extend(traps::job_warnings(&trap_pages));
    }
    warnings.extend(picture_warnings(&separation, bitmap.is_some(), opts.standard));
    warnings.extend(separation.shape_warnings(&inks));
    if file.is_none() {
        warnings.extend(groups::size_warning(ready.iter().map(|(pdf, _)| pdf.len()).max().unwrap_or(0), ready.len()));
    }
    out["destination"] = json!(if file.is_some() { "file" } else { "printer" });
    out["passThrough"] = json!(pass_through);
    out["graphics"] = json!({"sendData": send.id(), "replaced": replaced});
    out["fonts"] = json!({"mode": fonts.id(), "subsetFallbacks": subset_fallbacks});
    out["proof"] = json!(separation.pages == Pages::Proof);
    out["separations"] = describe_plates(&separation, plate_pages);
    out["trapping"] = describe_traps(&separation, trap_pages, trap_estimate);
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

/// Refuses a paper the job's queue doesn't have.
#[cfg(not(target_arch = "wasm32"))]
pub(super) fn check_paper(job: &craft_print::Job) -> Result<()> {
    #[cfg(unix)]
    if let Some((_, requested)) = job.options.iter().find(|(key, _)| key == "media")
        && let Some(printer) = &job.printer
        && !craft_print::cups::media_catalog(printer).sizes.iter().any(|paper| paper.key == *requested)
    {
        return Err(bad("file.print", "`media`: the selected printer does not advertise this paper"));
    }
    #[cfg(not(unix))]
    let _ = job;
    Ok(())
}

/// `job` with the native dialog's settings, where they are its queue's.
#[cfg(windows)]
pub(super) fn with_driver_settings(job: craft_print::Job, settings: Option<craft_print::DriverSettings>) -> craft_print::Job {
    let driver_settings = settings.filter(|settings| job.printer.as_deref() == Some(settings.printer()));
    craft_print::Job { driver_settings, ..job }
}

/// Sends the PDFs of `ready` to the spooler in order, up to the first it refuses, and says what it answered to each.
#[cfg(not(target_arch = "wasm32"))]
pub(super) fn submit_all(
    s: &mut Session,
    ready: &[(Vec<u8>, craft_print::Job)],
    mut submit: impl FnMut(&[u8], &craft_print::Job) -> std::result::Result<String, craft_print::Error>,
) -> Result<Vec<Value>> {
    let mut submissions = Vec::new();
    for (pdf, job) in ready {
        match submit(pdf, job) {
            Ok(receipt) => submissions.push(json!({"title": job.title, "receipt": receipt})),
            Err(error) => return Err(failure::sending(s, &error, job, submissions.len(), ready.len())),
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
    pub(super) fn make(&mut self, job: &mut craft_print::Job, pages: Option<Vec<usize>>, found: &mut Found) -> Result<PrintPdf> {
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

/// The traps of a print as its result reports them, with what those of each page of `pages` came to.
#[cfg(not(target_arch = "wasm32"))]
pub(super) fn describe_traps(separation: &Separation, pages: Vec<Value>, estimate: Option<Estimate>) -> Value {
    match separation.pages {
        Pages::Composite | Pages::Overprint => json!({"mode": "off", "reason": "composite output"}),
        Pages::Plates | Pages::Proof if separation.traps => traps::report(pages, estimate),
        Pages::Plates | Pages::Proof => json!({"mode": "off"}),
    }
}

/// What Simulate Overprint can't show of the inks of `doc`, those of the print.
#[cfg(not(target_arch = "wasm32"))]
pub(super) fn overprint_note(separation: &Separation, doc: &Document) -> Option<String> {
    (separation.pages == Pages::Overprint).then(|| designcraft_pdf::inks::simulate_note(doc, str::to_owned)).flatten()
}

/// What a job whose pages are pictures says besides what each page does.
#[cfg(not(target_arch = "wasm32"))]
pub(super) fn picture_warnings(separation: &Separation, bitmap: bool, standard: designcraft_pdf::Standard) -> Vec<String> {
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
pub(super) struct Pictures<'a> {
    pub(super) doc: &'a Document,
    pub(super) cache: &'a designcraft_compose::Cache,
    pub(super) maker: PlateMaker<'a>,
    /// The proof the pages are printed as.
    pub(super) proof: Option<&'a PrintProof>,
    /// The resolution of Print as Bitmap.
    pub(super) bitmap: Option<f64>,
    /// The settings of the jobs' PDFs, without their pages.
    pub(super) opts: &'a designcraft_pdf::PdfOptions,
    pub(super) dry: bool,
    /// The job's page each page of its PDF was made of, when the pages are plates.
    pub(super) sources: Option<Vec<usize>>,
    pub(super) bitmap_pages: Vec<Value>,
    pub(super) plate_pages: Vec<Value>,
    /// What the traps of each page came to.
    pub(super) trap_pages: Vec<Value>,
}

#[cfg(not(target_arch = "wasm32"))]
impl Pictures<'_> {
    /// What makes a print's pictures hold less.
    fn smaller(&self) -> &'static str {
        match self.maker.settings.pages {
            Pages::Plates => "lower `plateResolution`, or print fewer pages or fewer inks at a time",
            Pages::Proof | Pages::Overprint => "lower `plateResolution`, or print fewer pages at a time",
            Pages::Composite if self.proof.is_some() => "lower `proofResolution`, or print fewer pages at a time",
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
    fn convert(&mut self, pdf: &mut PrintPdf, job: &mut craft_print::Job, printed: Option<Vec<usize>>) -> std::result::Result<(), String> {
        let film = self.maker.settings.film;
        let sheets = self.maker.settings.traps.then(|| traps::sheets_with_images(self.doc, self.cache, self.opts, printed.as_deref())).transpose()?;
        let names = || -> Vec<String> {
            let printed = printed.unwrap_or_else(|| (0..self.doc.page_count()).collect());
            let name = |sheet: &Vec<usize>| sheet.iter().map(|&page| self.doc.page_name(page)).collect::<Vec<_>>().join("–");
            groups::sheets(self.doc, &printed, self.opts.spreads).iter().map(name).collect()
        };
        if self.maker.settings.pages != Pages::Composite {
            let made = self.maker.make(&pdf.bytes, &job.title, &names(), sheets.as_deref())?;
            pdf.bytes = made.pdf.unwrap_or_default();
            pdf.pages = made.pages;
            self.sources = Some(made.sources);
            pdf.warnings.extend(made.warnings);
            self.plate_pages.extend(made.reports);
            self.trap_pages.extend(made.traps);
        } else if let Some(dpi) = self.proof.map(|proof| proof.dpi).or(self.bitmap) {
            let names = names();
            let budget = self.maker.budget;
            let done = match self.proof {
                Some(proof) => proof_pages::convert(proof, self.maker.doc, &pdf.bytes, &job.title, &names, budget)?,
                None => bitmap::convert(&pdf.bytes, &job.title, dpi, job.grayscale.then_some(film), &names, budget)?,
            };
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
