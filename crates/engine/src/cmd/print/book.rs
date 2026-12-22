//! `book.print`: the documents of the open book as one print. Also what the Print dialog shows of it: `file.printSummary`
//! and `file.printLayout` with `documents`.
//!
//! The pages come from the saved files, as in `book.exportPdf`. A first pass over the documents finds what each can print
//! ([`plan::MemberPages`]); then each is opened by itself, its pages are made, and those of a job are merged into one PDF.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::SystemTime;

use designcraft_doc::Document;
use designcraft_pdf::{PageSheet, PdfOptions, RasterBudget, Standard, page_sheets};
use serde_json::{Value, json};

use super::color::{ColorMode, ColorPlan};
use super::graphics::{Fonts, SendData};
use super::layout::{LayoutCx, Placed};
use super::paper::{Ask, SheetKeys, SheetPages, Sheets};
use super::pdf_file::PdfFile;
use super::presets::Named;
use super::run::{self, Checked, Found, PageMaker, Pictures};
use super::selection::{self, JobList, Jobs};
use super::separation::{self, Pages, plates::PlateMaker, traps};
use super::summary::{self, SummaryCx};
use super::{PageOrder, bool_opt, build_job, color, driver, groups, ink_notes, layout};
use crate::cmd::export::PrintPdf;
use crate::cmd::{bad, book, export, str_param};
use crate::trapping::plates::Estimate;
use crate::{EngineError, FontScope, Result, Session};

mod plan;
#[cfg(test)]
mod tests;

use plan::{Grouping, MemberPages, Plan, make_plan};

const ID: &str = "book.print";

const OLD_NUMBERS: &str = "page numbering is out of date; run Update Numbering to print the numbers the book will show";
const LOST_STANDARD: &str = "Pages of several documents are merged, which doesn't keep the PDF standard";
const PROFILES_DIFFER: &str = "The documents have different CMYK profiles; each prints in its own";

/// A file as it was when it was read. `None` where the file system keeps no times, so a change could go unseen.
type Stamp = Option<(u64, SystemTime)>;

fn stamp(file: &str) -> Stamp {
    let meta = crate::io::metadata(file).ok()?;
    Some((meta.len(), meta.modified().ok()?))
}

/// What was read of the book's documents, kept while their files stay the same.
#[derive(Default)]
pub(crate) struct BookPages {
    /// By file, with the settings the pages were read for.
    pages: HashMap<String, (Stamp, String, Arc<MemberPages>)>,
    /// The document the Print dialog shows, with the fonts beside it.
    shown: Option<(String, Stamp, Arc<Document>, Option<Arc<FontScope>>)>,
}

impl BookPages {
    /// The saved document at `file`.
    fn document(&mut self, file: &str) -> Result<Arc<Document>> {
        let now = stamp(file);
        if let Some((of, read, doc, _)) = &self.shown
            && now.is_some()
            && of == file
            && *read == now
        {
            return Ok(doc.clone());
        }
        let (doc, fonts) = open(file)?;
        self.shown = Some((file.to_owned(), now, doc.clone(), fonts));
        Ok(doc)
    }
}

/// Reads the document at `file` with the fonts beside it, which are there as long as the scope is held.
fn open(file: &str) -> Result<(Arc<Document>, Option<Arc<FontScope>>)> {
    let fonts = crate::cmd::file::document_fonts(file).0;
    let scope = fonts.as_ref().map_or(0, |scope| scope.0);
    let mut doc = book::load_in(file, scope)?;
    doc.font_scope = scope;
    Ok((Arc::new(doc), fonts))
}

/// A document the print takes.
struct Member {
    /// Its index in the book.
    index: usize,
    name: String,
    file: String,
}

/// The settings of a print of a book, all read and checked before a document is.
struct Settings {
    /// The parameters every document is printed with: no pages, `title` always set, and none about a printer with `file`.
    params: Value,
    /// The file the print is saved to instead, if it is.
    file: Option<PdfFile>,
    title: String,
    colors: ColorPlan,
    keys: SheetKeys,
    opts: PdfOptions,
    order: PageOrder,
    /// Its title is the book's name.
    job: craft_print::Job,
    checked: Checked,
    /// The print preset the settings start from.
    preset: Option<Named>,
    /// What to say of a preset's setting that the plates leave out.
    left_out: Option<&'static str>,
}

impl Settings {
    /// The settings `given` asks for a print of `documents` documents.
    fn read(s: &Session, given: &Value, documents: usize, backend: Option<craft_print::Backend>) -> Result<Self> {
        export::refuse_for_print(ID, given)?;
        refuse_page_choices(given)?;
        let params = Some(export::book_print_params(s, given)?).filter(Value::is_object).unwrap_or_else(|| json!({}));
        if documents > 1 {
            book::refuse_unmergeable(ID, &params, true)?;
        }
        let (file, mut params) = PdfFile::split(ID, &params)?;
        let name = s.book.as_ref().map(|b| book_name(&b.path)).unwrap_or_default();
        let title = str_param(&params, "title").map_or_else(|| name.clone(), str::to_owned);
        if let Some(params) = params.as_object_mut() {
            for key in ["documents", "pages", "layouts"] {
                params.remove(key);
            }
            params.insert("title".into(), json!(title));
        }
        let colors = ColorPlan::parse(ID, &params)?;
        let params = colors.apply(&params);
        let keys = SheetKeys::parse(ID, &params)?;
        let params = keys.page_params(&params);
        export::check_pdf_options(s, ID, &params, 1)?;
        let opts = export::options_for(ID, &params, 1)?;
        let order = PageOrder::parse(ID, &params, opts.spreads)?;
        let job = build_job(ID, &params, name, backend)?;
        let checked = run::check(&params, &job)?;
        let left_out = separation::left_out(separation::base(s, given).as_ref(), &params, &checked.separation);
        Ok(Self { params, file, title, colors, keys, opts, order, job, checked, preset: Named::of(s, given), left_out })
    }

    fn plan(&self, pages: &[Arc<MemberPages>]) -> Result<Plan> {
        let by_size = bool_opt(ID, &self.params, "separateSizes", false)?;
        let plan = make_plan(pages, &Grouping { order: &self.order, spreads: self.opts.spreads, by_size, per_job: self.checked.per_job })?;
        if self.file.is_some() {
            PdfFile::check_jobs(ID, &self.params, plan.jobs.len())?;
        }
        Ok(plan)
    }

    /// What to know about the colours of the print before its pages are made, and which settings a file has no use for.
    fn notes(&self) -> Result<Vec<String>> {
        let told = self.colors.warnings().into_iter().filter(|text| self.file.is_none() || PdfFile::keeps(text));
        let told = told.chain(self.file.iter().flat_map(PdfFile::notes));
        Ok(told.chain(selection::plate_warnings(&self.params, &self.opts)?).chain(self.left_out).map(str::to_owned).collect())
    }
}

/// Refuses the keys that choose pages of one document.
fn refuse_page_choices(p: &Value) -> Result<()> {
    let given = |key: &str| p.get(key).is_some_and(|v| !v.is_null() && v.as_str().is_none_or(|text| !text.trim().is_empty()));
    if given("pages") {
        return Err(bad(ID, "`pages` doesn't apply to a book; leave it out"));
    }
    if given("layouts") {
        return Err(bad(ID, "`layouts` doesn't apply to a book"));
    }
    if bool_opt(ID, p, "separateJobs", false)? {
        return Err(bad(ID, "`separateJobs` makes a job for each layout, which doesn't apply to a book"));
    }
    Ok(())
}

/// The name of the book file at `path`, without its extension.
fn book_name(path: &str) -> String {
    std::path::Path::new(path).file_stem().map(|stem| stem.to_string_lossy().into_owned()).unwrap_or_default()
}

/// The indices of the documents `p` names, in book order.
fn targets(s: &Session, p: &Value) -> Result<Vec<usize>> {
    let b = s.book.as_ref().ok_or_else(book::no_book)?;
    if b.documents.len() > book::MAX_BATCH_CHAPTERS {
        return Err(bad(ID, format!("a book print supports at most {} documents", book::MAX_BATCH_CHAPTERS)));
    }
    let targets = book::targets(b, p, ID)?;
    if targets.is_empty() {
        return Err(bad(ID, "the book has no documents"));
    }
    Ok(targets)
}

/// The documents at `targets` and what to know about them before they print. One that can't be read is refused.
fn members(s: &mut Session, targets: Vec<usize>) -> Result<(Vec<Member>, Vec<String>)> {
    let listed = book::list(s)?;
    let mut old_numbers = listed["numberingNeedsUpdate"] == true;
    let (mut out, mut unsaved) = (Vec::with_capacity(targets.len()), Vec::new());
    for index in targets {
        let row = &listed["documents"][index];
        let name = book::member_name(row["path"].as_str().unwrap_or_default()).to_owned();
        if row["status"] != "available" {
            return Err(bad(ID, format!("{name} is missing or can't be read; replace or remove it before printing")));
        }
        if row["open"] == true && row["modified"] == true {
            unsaved.push(format!("{name} has unsaved changes; the saved file is printed"));
        }
        // After a document that can't be read, the numbers the next ones should have are not known.
        old_numbers |= !row["expectedFirstPage"].is_null() && row["numberingCurrent"] == false;
        out.push(Member { index, name, file: row["file"].as_str().unwrap_or_default().to_owned() });
    }
    unsaved.extend(old_numbers.then(|| OLD_NUMBERS.to_owned()));
    Ok((out, unsaved))
}

/// What each of `members` has for a print with `settings`; a file is read again only when it or the settings that matter
/// have changed.
fn member_pages(s: &mut Session, members: &[Member], settings: &Settings) -> Result<Vec<Arc<MemberPages>>> {
    let p = &settings.params;
    let keep_blank = selection::keeps_blank(p)?;
    // Bleed, marks and slug are where something can print beside the page.
    let around = ["layers", "includeNonPrinting", "parentPages", "bleed", "marks", "slug"].map(|key| p.get(key));
    let read_for = json!([around, keep_blank, settings.opts.spreads]).to_string();
    if s.book_pages.pages.len() > book::MAX_BATCH_CHAPTERS {
        s.book_pages.pages.clear();
    }
    let mut out = Vec::with_capacity(members.len());
    for member in members {
        let now = stamp(&member.file);
        if let Some((read, asked, pages)) = s.book_pages.pages.get(&member.file)
            && now.is_some()
            && *read == now
            && *asked == read_for
        {
            out.push(pages.clone());
            continue;
        }
        let (doc, _fonts) = if keep_blank { (Arc::new(book::load_in(&member.file, 0)?), None) } else { open(&member.file)? };
        let pages = Arc::new(MemberPages::read(&doc, p, &settings.opts)?);
        s.book_pages.pages.insert(member.file.clone(), (now, read_for.clone(), pages.clone()));
        out.push(pages);
    }
    plan::check_parents(p, &out)?;
    Ok(out)
}

/// The number of the state the open book's files are in, for a caller that keeps what it made from them. It reads no file.
pub fn book_print_revision(s: &Session) -> u64 {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let mut state = DefaultHasher::new();
    if let Some(b) = &s.book {
        (&b.path, &b.documents, b.numbering_needs_update).hash(&mut state);
        for stored in &b.documents {
            book::chapter(b, stored).ok().and_then(|file| stamp(&file)).hash(&mut state);
        }
    }
    state.finish()
}

/// `result` with a refusal in the name of command `id`: the settings are read by the functions `file.print` reads them with.
fn named<T>(id: &str, result: Result<T>) -> Result<T> {
    result.map_err(|e| match e {
        EngineError::BadParams { msg, .. } => bad(id, msg),
        e => e,
    })
}

/// `book.print`.
pub(crate) fn print(s: &mut Session, p: &Value) -> Result<Value> {
    print_with(s, p, craft_print::backend(), craft_print::submit)
}

fn print_with(
    s: &mut Session,
    p: &Value,
    backend: Option<craft_print::Backend>,
    submit: impl FnMut(&[u8], &craft_print::Job) -> std::result::Result<String, craft_print::Error>,
) -> Result<Value> {
    #[cfg(windows)]
    let driver_settings = s.take_print_driver_settings();
    #[cfg(windows)]
    let finish = |job: craft_print::Job| run::with_driver_settings(job, driver_settings);
    #[cfg(not(windows))]
    let finish = |job: craft_print::Job| job;
    s.print_failure = None;
    let Made { ready, mut result, file, dry } = named(ID, make(s, p, backend, finish))?;
    let mut submissions = Vec::new();
    match &file {
        // One job, as the plan was checked for.
        Some(file) => {
            if let Some((pdf, _)) = ready.first().filter(|_| !dry) {
                file.write(pdf)?;
            }
            result["path"] = json!(file.path());
        }
        None if dry => {}
        None => submissions = run::submit_all(s, &ready, submit)?,
    }
    result["submissions"] = json!(submissions);
    Ok(result)
}

/// The PDFs of a print, made and not sent.
struct Made {
    ready: Vec<(Vec<u8>, craft_print::Job)>,
    result: Value,
    file: Option<PdfFile>,
    dry: bool,
}

/// Makes every PDF of the print `given` asks for, so that one that fails sends nothing. `finish` completes the job the
/// settings ask for.
fn make(
    s: &mut Session,
    given: &Value,
    backend: Option<craft_print::Backend>,
    finish: impl FnOnce(craft_print::Job) -> craft_print::Job,
) -> Result<Made> {
    let targets = targets(s, given)?;
    let mut settings = Settings::read(s, given, targets.len(), backend)?;
    run::check_paper(&settings.job)?;
    settings.job = finish(settings.job);
    let (members, told) = members(s, targets.clone())?;
    // The print reads the files.
    let mut warnings = Vec::from_iter(book::preflight::book_preflight_gate(s, ID, given, &targets, false)?);
    warnings.extend(told);
    let pages = member_pages(s, &members, &settings)?;
    if pages.iter().any(|member| member.book_toc) {
        warnings.extend(old_toc(s)?);
    }
    warnings.extend(settings.notes()?);
    let plan = settings.plan(&pages)?;
    if plan.mixed && (settings.file.is_none() || settings.keys.active()) {
        warnings.push(settings.keys.sizes_differ().to_owned());
    }
    warnings.extend(settings.keys.warnings());
    let ask = if settings.file.is_some() { Ask::File } else { Ask::Printer };
    let sheets = Sheets::find(ID, &settings.params, &settings.keys, ask, backend)?;
    let dry = bool_opt(ID, &settings.params, "dryRun", false)?;
    // Pictures of pages go into the PDFs, so they can hold no more than those.
    let budget = RasterBudget::new(book::MAX_BOOK_CHAPTER_BYTES);
    let mut press = Press::new(s, &settings, &plan, sheets.as_ref(), (&budget, dry), warnings)?;
    for (at, (member, pages)) in members.iter().zip(&pages).enumerate() {
        press.print(at, member, pages)?;
    }
    let (ready, result) = press.finish()?;
    Ok(Made { ready, result, file: settings.file, dry })
}

/// Says that the book's Entire Book table of contents is not up to date, or that nobody can tell.
fn old_toc(s: &Session) -> Result<Option<String>> {
    let found = book::toc_freshness(s, &json!({}))?;
    let old = found["fresh"] != true;
    Ok(old.then(|| format!("the book's table of contents may be out of date: {}", found["reason"].as_str().unwrap_or_default())))
}

/// The pages of a [`plan::Run`].
struct Printed {
    pdf: Vec<u8>,
    pages: usize,
    /// The same pages for the sheets of the print, when the engine makes those.
    on_sheets: SheetPages,
}

/// Makes the PDFs of a print, one document at a time.
struct Press<'a> {
    s: &'a Session,
    settings: &'a Settings,
    plan: &'a Plan,
    /// What the merged pages of a job go on; without it the job is the PDF of its pages.
    sheets: Option<&'a Sheets<'a>>,
    /// What the compressed pictures of pages count towards.
    budget: &'a RasterBudget,
    dry: bool,
    send: SendData,
    fonts: Fonts,
    /// The job of each of the plan's, and what was made of each of its runs.
    jobs: Vec<(craft_print::Job, Vec<Option<Printed>>)>,
    /// How many bytes the PDFs have together.
    held: usize,
    found: Found,
    bitmap_pages: Vec<Value>,
    plate_pages: Vec<Value>,
    trap_pages: Vec<Value>,
    /// The most that trapping a run of pages takes.
    trap_estimate: Option<Estimate>,
    /// The colours of the first document that prints, and whether those of another go elsewhere.
    colour: Option<Value>,
    colours_differ: bool,
    members: Vec<Value>,
}

impl<'a> Press<'a> {
    fn new(
        s: &'a Session,
        settings: &'a Settings,
        plan: &'a Plan,
        sheets: Option<&'a Sheets<'a>>,
        (budget, dry): (&'a RasterBudget, bool),
        warnings: Vec<String>,
    ) -> Result<Self> {
        let mut titles: Vec<_> = plan.jobs.iter().map(|planned| (format!("{}{}", settings.job.title, planned.suffix), None)).collect();
        groups::tell_apart(&mut titles);
        let job = |(title, _)| craft_print::Job { title, ..settings.job.clone() };
        Ok(Self {
            s,
            settings,
            plan,
            sheets,
            budget,
            dry,
            send: SendData::parse(ID, &settings.params)?,
            fonts: Fonts::parse(ID, &settings.params)?,
            jobs: titles.into_iter().zip(&plan.jobs).map(|(title, planned)| (job(title), planned.runs.iter().map(|_| None).collect())).collect(),
            held: 0,
            found: Found { warnings, ..Found::default() },
            bitmap_pages: Vec::new(),
            plate_pages: Vec::new(),
            trap_pages: Vec::new(),
            trap_estimate: None,
            colour: None,
            colours_differ: false,
            members: Vec::new(),
        })
    }

    /// Makes the pages of `member`, the `at`th of the print, which had `planned` when the jobs were planned.
    fn print(&mut self, at: usize, member: &Member, planned: &MemberPages) -> Result<()> {
        let printed = if self.plan.prints(at) { self.make(at, member, planned).map_err(|e| of_file(&member.file, e))? } else { 0 };
        let left = self.plan.left_out.get(at).cloned().unwrap_or_default();
        self.members.push(json!({
            "index": member.index, "file": member.file, "pages": printed, "skippedHidden": left.hidden, "skippedBlank": left.blank,
        }));
        Ok(())
    }

    /// The PDFs of the runs of one document, and how many pages they have.
    fn make(&mut self, at: usize, member: &Member, planned: &MemberPages) -> Result<usize> {
        let (settings, separation) = (self.settings, &self.settings.checked.separation);
        // The document's own fonts are loaded for as long as its pages are made.
        let (doc, _fonts) = open(&member.file)?;
        let changed = || bad(ID, "the file changed while the book was being printed; print again");
        if MemberPages::read(&doc, &settings.params, &settings.opts)? != *planned {
            return Err(changed());
        }
        let own = plan::own_params(&settings.params, &planned.parents)?.ok_or_else(changed)?;
        let doc = &selection::printed_document(&doc, &own)?;
        // The document's own profiles resolve its colours in the PDF: offer their bytes first.
        let mut found = Found::default();
        for name in crate::colormgmt::register_unrecorded(doc) {
            found.warnings.push(format!("profile {name} isn't available; the working space is used"));
        }
        let cache = designcraft_compose::Cache::new();
        let ink_doc = settings.colors.document(doc);
        let inks = separation.inks(ID, &ink_doc)?;
        let destination = settings.colors.plates_into(doc);
        let plates = PlateMaker { doc: &ink_doc, settings: separation, inks: &inks, destination, budget: self.budget, stop: &|| false };
        let own_runs = self.plan.jobs.iter().flat_map(|job| &job.runs).filter(|run| run.member == at);
        let runs: JobList = own_runs.map(|run| (String::new(), Some(run.pages.clone()))).collect();
        if separation.traps {
            for (_, pages) in &runs {
                let estimate = traps::of_pages(ID, (doc, &ink_doc), &settings.opts, pages.as_deref(), separation.dpi)?;
                self.trap_estimate = traps::larger(self.trap_estimate.take(), estimate);
            }
        }
        found.warnings.extend(run::overprint_note(separation, &ink_doc));
        found.warnings.extend(settings.colors.lost_inks(doc, &settings.opts).map(str::to_owned));
        found.warnings.extend(ink_notes::warnings(&ink_notes::of_job(&cache, doc, &own, &settings.colors, &settings.opts, &runs)?));
        found.warnings.extend(separation.shape_warnings(&inks));
        let pictures = Pictures {
            doc,
            cache: &cache,
            maker: plates,
            proof: settings.colors.proof.as_ref(),
            bitmap: settings.checked.bitmap,
            opts: &settings.opts,
            dry: self.dry,
            sources: None,
            bitmap_pages: Vec::new(),
            plate_pages: Vec::new(),
            trap_pages: Vec::new(),
        };
        let mut maker = PageMaker { s: self.s, doc, cache: &cache, colors: &settings.colors, params: &own, send: self.send, pictures };
        let (mut count, mut printed) = (0, Vec::new());
        for ((job, pdfs), job_plan) in self.jobs.iter_mut().zip(&self.plan.jobs) {
            for (run, slot) in job_plan.runs.iter().zip(pdfs).filter(|(run, _)| run.member == at) {
                printed.extend(run.pages.iter().map(|page| page + 1));
                let pdf = maker.make(job, Some(run.pages.clone()), &mut found)?;
                self.held = self.held.saturating_add(pdf.bytes.len());
                if self.held > book::MAX_BOOK_CHAPTER_BYTES {
                    let most = book::MAX_BOOK_CHAPTER_BYTES >> 20;
                    return Err(bad(ID, format!("the book's documents are more than {most} MiB of PDF: print them in parts")));
                }
                let sources = maker.pictures.sources.take();
                let on_sheets = match self.sheets.filter(|_| pdf.pages > 0) {
                    Some(sheets) => {
                        let opts = PdfOptions { pages: Some(run.pages.clone()), ..settings.opts.clone() };
                        sheets.pages(doc, &opts, separation.film, sources.as_deref())?
                    }
                    None => SheetPages::default(),
                };
                count += pdf.pages;
                *slot = Some(Printed { pdf: pdf.bytes, pages: pdf.pages, on_sheets });
            }
        }
        let mut params = own.clone();
        params["pages"] = json!(printed);
        found.warnings.extend(export::printed_content_warnings(doc, &cache, &params)?);
        let Pictures { bitmap_pages, plate_pages, trap_pages, .. } = maker.pictures;
        self.keep(member, found, [bitmap_pages, plate_pages, trap_pages]);
        let colour = settings.colors.describe(doc);
        self.colours_differ |= self.colour.as_ref().is_some_and(|first| *first != colour);
        self.colour.get_or_insert(colour);
        Ok(count)
    }

    /// Adds what making the pages of `member` found.
    fn keep(&mut self, member: &Member, found: Found, [bitmap_pages, plate_pages, trap_pages]: [Vec<Value>; 3]) {
        self.found.replaced += found.replaced;
        for font in found.subset_fallbacks {
            if !self.found.subset_fallbacks.contains(&font) {
                self.found.subset_fallbacks.push(font);
            }
        }
        self.found.warnings.extend(found.warnings.into_iter().map(|warning| format!("{}: {warning}", member.file)));
        let of_member = |mut page: Value| {
            page["document"] = json!(member.index);
            page
        };
        self.bitmap_pages.extend(bitmap_pages.into_iter().map(of_member));
        self.plate_pages.extend(plate_pages.into_iter().map(of_member));
        self.trap_pages.extend(trap_pages.into_iter().map(of_member));
    }

    /// Merges the runs of each job, puts their pages on sheets, and says what the print is.
    fn finish(self) -> Result<(Vec<(Vec<u8>, craft_print::Job)>, Value)> {
        let (settings, Checked { bitmap, separation, pass_through, .. }) = (self.settings, &self.settings.checked);
        let to_printer = settings.file.is_none();
        let (mut ready, mut command) = (Vec::new(), Value::Null);
        let (mut pages, mut on_paper, mut paper, mut merged) = (0, 0, Value::Null, false);
        let mut found = self.found;
        for (mut job, runs) in self.jobs {
            let (mut pdfs, mut count, mut on_sheets) = (Vec::new(), 0, SheetPages::default());
            // A run is empty when none of its pages has ink on a plate that prints.
            for run in runs.into_iter().flatten().filter(|run| run.pages > 0) {
                pdfs.push(run.pdf);
                count += run.pages;
                on_sheets.append(run.on_sheets);
            }
            let mut pdf = match pdfs.len() {
                0 => continue,
                1 => pdfs.remove(0),
                _ => {
                    merged = true;
                    let (pdf, kept) = book::merge_files(pdfs.into_iter(), Some(&settings.title))?;
                    if kept != count {
                        return Err(bad(ID, format!("only {kept} of the {count} pages of the book could be merged")));
                    }
                    pdf
                }
            };
            if let Some(sheets) = self.sheets {
                let mut report = PrintPdf { bytes: pdf, pages: count, ..PrintPdf::default() };
                let made = sheets.put(on_sheets, settings.opts.standard, &mut report, &mut job)?;
                found.tell(report.warnings);
                on_paper += made.sheets;
                if paper.is_null() {
                    paper = made.paper;
                }
                pdf = report.bytes;
            } else {
                on_paper += count;
            }
            // A file needs no spooler, so none is asked how it would send the job.
            if to_printer {
                command = json!(craft_print::command_preview(&job).map_err(|e| bad(ID, e.to_string()))?);
            }
            pages += count;
            ready.push((pdf, job));
        }
        if ready.is_empty() {
            return Err(bad(ID, "no page has ink on a plate that prints"));
        }
        let Found { replaced, subset_fallbacks, mut warnings } = found;
        if self.colours_differ {
            warnings.push(PROFILES_DIFFER.to_owned());
        }
        warnings.extend(driver::layout_warnings(&settings.job.options, separation.mode == ColorMode::Separations));
        warnings.extend(run::content_notes(replaced, self.dry, self.send, bitmap.is_some(), settings.job.grayscale));
        if separation.traps {
            warnings.extend(traps::job_warnings(&self.trap_pages));
        }
        warnings.extend(run::picture_warnings(separation, bitmap.is_some(), settings.opts.standard));
        let own_pages = separation.pages == Pages::Composite && bitmap.is_none();
        if merged && own_pages && self.sheets.is_none() && settings.opts.standard != Standard::None {
            warnings.push(LOST_STANDARD.to_owned());
        }
        if to_printer {
            warnings.extend(groups::size_warning(ready.iter().map(|(pdf, _)| pdf.len()).max().unwrap_or(0), ready.len()));
        }
        let mut result = json!({
            "destination": if to_printer { "printer" } else { "file" },
            "passThrough": pass_through,
            "printer": settings.job.printer,
            "copies": settings.job.copies,
            "pages": pages,
            "sheets": on_paper,
            "paper": paper,
            "skippedHidden": self.plan.left_out.iter().map(|left| left.hidden).sum::<usize>(),
            "sizes": self.plan.sizes,
            "command": command,
            "bytes": ready.iter().map(|(pdf, _)| pdf.len()).sum::<usize>(),
            "warnings": warnings,
            "graphics": {"sendData": self.send.id(), "replaced": replaced},
            "fonts": {"mode": self.fonts.id(), "subsetFallbacks": subset_fallbacks},
            "bitmap": bitmap.map(|dpi| json!({"dpi": dpi, "pages": self.bitmap_pages})),
            "separations": run::describe_plates(separation, self.plate_pages),
            "trapping": run::describe_traps(separation, self.trap_pages, self.trap_estimate),
            "proof": separation.pages == Pages::Proof,
            "colour": self.colour,
            "members": self.members,
            "jobs": ready.iter().map(|(_, job)| job.title.as_str()).collect::<Vec<_>>(),
        });
        if let Some(preset) = &settings.preset {
            preset.tell(&mut result);
        }
        Ok((ready, result))
    }
}

/// Failure `e`, saying in which document of the book it was.
fn of_file(file: &str, e: EngineError) -> EngineError {
    let why = match e {
        EngineError::BadParams { msg, .. } => msg,
        e => e.to_string(),
    };
    // A file that can't be read is named already.
    if why.starts_with(file) { EngineError::Other(why) } else { EngineError::Other(format!("{file}: {why}")) }
}

/// What the Print dialog shows of a book: the settings, the jobs, and the first document with a page in them.
struct Shown {
    settings: Settings,
    notes: Vec<String>,
    pages: Vec<Arc<MemberPages>>,
    plan: Plan,
    first: Member,
    /// The place of `first` among the print's documents.
    at: usize,
    doc: Arc<Document>,
    /// `settings.params` for `first`.
    own: Value,
}

impl Shown {
    fn read(s: &mut Session, given: &Value) -> Result<Self> {
        let targets = targets(s, given)?;
        let settings = Settings::read(s, given, targets.len(), craft_print::backend())?;
        let (mut members, notes) = members(s, targets)?;
        let pages = member_pages(s, &members, &settings)?;
        let plan = settings.plan(&pages)?;
        let nothing = || bad(ID, "nothing to print");
        let at = (0..members.len()).find(|&at| plan.prints(at)).ok_or_else(nothing)?;
        let first = members.swap_remove(at);
        let own = plan::own_params(&settings.params, &pages.get(at).ok_or_else(nothing)?.parents)?.ok_or_else(nothing)?;
        let doc = s.book_pages.document(&first.file)?;
        Ok(Self { settings, notes, pages, plan, first, at, doc, own })
    }

    /// The PDF options of each run of pages of `doc`, in the order they print.
    fn runs(&self) -> impl Iterator<Item = PdfOptions> {
        let runs = self.plan.jobs.iter().flat_map(|job| &job.runs).filter(|run| run.member == self.at);
        runs.map(|run| PdfOptions { pages: Some(run.pages.clone()), ..self.settings.opts.clone() })
    }

    /// The PDF pages of `doc` in the order they print.
    fn sheets(&self) -> Result<Vec<PageSheet>> {
        let doc = &selection::printed_document(&self.doc, &self.own)?;
        let mut sheets = Vec::new();
        for opts in self.runs() {
            sheets.extend(page_sheets(doc, &opts).map_err(|e| bad(ID, e.to_string()))?);
        }
        Ok(sheets)
    }
}

/// `file.printSummary` with `documents`: the lines of the whole print, lengths in the ruler unit of its first document.
pub(super) fn print_summary(s: &mut Session, given: &Value) -> Result<Value> {
    named("file.printSummary", summarize(s, given))
}

fn summarize(s: &mut Session, given: &Value) -> Result<Value> {
    let shown = Shown::read(s, given)?;
    let sheets = shown.sheets()?;
    let Shown { settings, notes, pages, plan, doc, .. } = shown;
    let flatten = crate::flattener::resolve(s, ID, settings.params.get("flatten"))?;
    let inks = settings.checked.separation.inks(ID, &color::with_all_spots(&doc, settings.colors.all_spots(&doc)))?;
    let jobs = Jobs {
        list: Vec::new(),
        skipped_hidden: plan.left_out.iter().map(|left| left.hidden).sum(),
        skipped_blank: plan.left_out.iter().flat_map(|left| left.blank.iter().copied()).collect(),
        sizes: plan.sizes,
        mixed: plan.mixed,
    };
    let printed: Vec<&Arc<MemberPages>> = pages.iter().enumerate().filter(|(at, _)| plan.prints(*at)).map(|(_, member)| member).collect();
    let cx = SummaryCx {
        doc: &doc,
        given,
        params: &settings.params,
        opts: &settings.opts,
        colors: &settings.colors,
        checked: &settings.checked,
        inks: &inks,
        flatten: flatten.as_ref(),
        order: &settings.order,
        job: &settings.job,
        file: settings.file.as_ref(),
        keys: &settings.keys,
        jobs: &jobs,
        sheets: &sheets,
        laid: None,
        book: Some(summary::BookFacts { documents: printed.len(), sheets: plan.sheets, bleed: printed.iter().all(|member| member.has_bleed) }),
    };
    let mut out = summary::describe(&cx)?;
    let described = out["warnings"].as_array().cloned().unwrap_or_default();
    out["warnings"] = notes.into_iter().map(Value::from).chain(described).collect();
    if let Some(preset) = &settings.preset {
        preset.tell(&mut out);
    }
    Ok(out)
}

/// `file.printLayout` with `documents`: the sheets of the first document that prints, laid out as if it printed by itself.
pub(super) fn print_layout(s: &mut Session, given: &Value) -> Result<Value> {
    let shown = Shown::read(s, given)?;
    let Shown { settings, plan, first, at, doc, own, .. } = &shown;
    let doc = &selection::printed_document(doc, own)?;
    let left = plan.left_out.get(*at).cloned().unwrap_or_default();
    // Its blank pages are counted from 1 there and from 0, with laid parent pages after the others, here.
    let start = doc.laid_parent_pages();
    let start = if start.is_empty() { 0 } else { start.start };
    let jobs = Jobs {
        list: Vec::new(),
        skipped_hidden: left.hidden,
        skipped_blank: left.blank.iter().map(|number| start + number - 1).collect(),
        sizes: plan.sizes,
        mixed: plan.mixed,
    };
    let film = settings.checked.separation.film;
    let to_file = settings.file.is_some();
    let cx = LayoutCx { colors: &settings.colors, keys: &settings.keys, job: &settings.job, to_file, film, jobs: &jobs };
    let ask = layout::ask(own, to_file);
    let mut out = match Sheets::find(ID, own, &settings.keys, ask, craft_print::backend())? {
        Some(on_paper) => {
            let laid = shown.runs().map(|opts| on_paper.lay_out(doc, &opts, film, None)).collect::<Result<Vec<_>>>()?;
            layout::describe(doc, own, &cx, Placed::Planned(&on_paper, &laid))?
        }
        None => layout::describe(doc, own, &cx, Placed::Fitted(&shown.sheets()?, layout::paper(ID, own)?.as_ref()))?,
    };
    out["document"] = json!({"index": first.index, "name": first.name});
    Ok(out)
}

/// The document whose sheets `file.printLayout` lays out for the book print `given`, as that print draws it.
pub fn book_print_drawn_document(s: &mut Session, given: &Value) -> Result<Arc<Document>> {
    let Shown { doc, own, .. } = Shown::read(s, given)?;
    layout::drawn_document(&doc, &own)
}
