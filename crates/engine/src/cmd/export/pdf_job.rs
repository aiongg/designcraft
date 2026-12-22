//! `file.exportPdf`: which files an export writes, what happens when one misses its standard, and
//! the last pass over each (thumbnails, fast web view, passwords).

use designcraft_doc::Document;
use designcraft_pdf::{Failure, Finish, MAX_PAGE_SIDE, MonoCodec, PdfError, PdfOptions, Protection, SheetSize, Standard, Thumbnail};

use super::jobs::{self, ExportErrorKind, Step};
use super::pdf::{PrintPdf, content_warnings, document_options, pdf_report_with_progress};
use super::pdf_options::{OnStandardFailure, PdfJob};
use super::{EngineError, NameParts, Result, Session, Value, bad, file_names, json, str_param};

const ID: &str = "file.exportPdf";

/// The longest side of a page thumbnail, in pixels.
const THUMBNAIL_SIDE: f64 = 106.0;

/// One file of an export: its pages (0-based) and what its name says about them.
struct Part {
    pages: Vec<usize>,
    name: NameParts,
}

/// The files Create Separate PDF Files makes of `pages`: one per page, or per spread the pages are on.
fn parts(d: &Document, pages: &[usize], spreads: bool) -> Vec<Part> {
    if !spreads {
        return pages.iter().map(|p| Part { pages: vec![*p], name: NameParts { page: d.page_name(*p), ..Default::default() } }).collect();
    }
    let mut seen = Vec::new();
    for (si, _) in pages.iter().filter_map(|p| d.page_loc(*p)) {
        if !seen.contains(&si) {
            seen.push(si);
        }
    }
    seen.into_iter()
        .map(|si| {
            let first = d.first_page_of_spread(si);
            let count = d.spreads.get(si).map_or(0, |sp| sp.pages.len());
            let pages: Vec<usize> = (first..first.saturating_add(count)).collect();
            let names: Vec<String> = pages.iter().map(|p| d.page_name(*p)).collect();
            Part { pages, name: NameParts { page: names.join("-"), ..Default::default() } }
        })
        .collect()
}

/// `p` for the export of `pages` alone.
fn with_pages(p: &Value, pages: &[usize]) -> Value {
    crate::cmd::with_param(p, "pages", json!(pages.iter().map(|p| p.saturating_add(1)).collect::<Vec<_>>()))
}

fn all_pages(d: &Document, opts: &PdfOptions) -> Vec<usize> {
    opts.pages.clone().unwrap_or_else(|| (0..d.page_count()).collect())
}

/// The files `file.exportPdf` writes for `p`, whose `path` is given: the path itself, or one per page
/// or spread with `separateFiles`. The window asks about replacing them.
pub fn export_pdf_files(s: &Session, p: &Value) -> Result<Vec<String>> {
    let p = super::settings::effective_params(s, ID, designcraft_doc::OutputKind::PdfExport, p)?;
    let path = str_param(&p, "path").ok_or_else(|| bad(ID, "`path` is missing"))?;
    let Some(pattern) = PdfJob::parse(ID, &p)?.separate else { return Ok(vec![path.to_owned()]) };
    let d = &s.doc()?.doc;
    let (opts, _) = document_options(d, &p)?;
    let names: Vec<NameParts> = parts(d, &all_pages(d, &opts), opts.spreads).into_iter().map(|p| p.name).collect();
    Ok(file_names(path, &pattern, &names, true))
}

/// The pages of an export with `p` that are larger than a PDF page can be.
pub fn oversized_pages(s: &Session, p: &Value) -> Result<Vec<SheetSize>> {
    let p = super::settings::effective_params(s, ID, designcraft_doc::OutputKind::PdfExport, p)?;
    let d = &s.doc()?.doc;
    oversized(d, &document_options(d, &p)?.0)
}

fn oversized(d: &Document, opts: &PdfOptions) -> Result<Vec<SheetSize>> {
    let sizes = designcraft_pdf::sheet_sizes(d, opts).map_err(failure)?;
    Ok(sizes.into_iter().filter(SheetSize::oversized).collect())
}

/// The writer's error as the command's, with what it is about noted for the job's message.
pub(super) fn failure(e: PdfError) -> EngineError {
    if let PdfError::Failed { on, item, .. } = &e {
        let kind = match on {
            Failure::Image => ExportErrorKind::Image,
            Failure::Font => ExportErrorKind::Font,
            Failure::Memory => ExportErrorKind::Memory,
            Failure::Layout => ExportErrorKind::Layout,
            Failure::Standard => ExportErrorKind::Standard,
        };
        jobs::blame(kind, item.as_deref());
    }
    EngineError::Other(e.to_string())
}

/// `v` points in inches, without needless decimals.
fn inches(v: f64) -> f64 {
    (v / 72.0 * 100.0).round() / 100.0
}

/// Refuses a page larger than a PDF page can be, as command `id`; with `oversized: "crop"` the
/// export cuts it, which the warnings returned say.
pub(crate) fn page_limit(id: &str, d: &Document, p: &Value) -> Result<Vec<String>> {
    let (opts, _) = document_options(d, p)?;
    let limit = inches(MAX_PAGE_SIDE);
    let large = oversized(d, &opts)?;
    if opts.crop_oversized {
        return Ok(large.iter().map(|s| format!("Page {} was cropped to {limit} x {limit} in", s.label)).collect());
    }
    let Some(s) = large.first() else { return Ok(Vec::new()) };
    jobs::blame(ExportErrorKind::Layout, None);
    Err(bad(
        id,
        format!(
            "page {} (bleed, slug and marks included) is {} x {} in; a PDF page is at most {limit} x {limit} in. Scale the document down, or export a page range or spreads that fit.",
            s.label,
            inches(s.width),
            inches(s.height)
        ),
    ))
}

/// What an export runs with, taken from the session before it starts: a background export has none.
pub(crate) struct Source<'a> {
    pub doc: &'a Document,
    pub cache: &'a designcraft_compose::Cache,
    /// What [`crate::flattener::resolve_preset`] made of the params.
    pub flatten: Option<&'a crate::flattener::Resolved>,
}

/// Runs `file.exportPdf` with `p` (its `preset`, `useDocumentSettings` and `pageNumbering` applied
/// already): writes the file or files and returns the command's result.
pub(crate) fn run(
    source: &Source,
    p: &Value,
    progress: &mut dyn FnMut(designcraft_pdf::ExportProgress),
    should_cancel: &dyn Fn() -> bool,
) -> Result<Value> {
    let job = PdfJob::parse(ID, p)?;
    let d = source.doc;
    let (opts, skipped) = document_options(d, p)?;
    let pages = all_pages(d, &opts);
    let path = str_param(p, "path");
    let mut warnings = page_limit(ID, d, p)?;

    let (files, parts) = match (&job.separate, path) {
        (Some(_), None) if !job.dry_run => return Err(bad(ID, "`separateFiles` needs `path`: it writes several files")),
        (Some(pattern), _) => {
            let parts = parts(d, &pages, opts.spreads);
            let names: Vec<NameParts> = parts.iter().map(|p| p.name.clone()).collect();
            (path.map(|path| file_names(path, pattern, &names, true)), parts.into_iter().map(|p| Some(p.pages)).collect())
        }
        (None, _) => (path.map(|path| vec![path.to_owned()]), vec![None]),
    };
    super::names::check_lengths(files.as_deref().unwrap_or_default()).map_err(|e| bad(ID, e))?;
    if job.separate.is_some() && !job.overwrite && !job.dry_run {
        refuse_existing(files.as_deref().unwrap_or_default())?;
    }

    let label = opts.standard.label();
    // Nothing is written before every file has met the standard, when a miss stops the export.
    let hold = opts.standard != Standard::None && job.on_failure != OnStandardFailure::Warn;
    let (mut written, mut held, mut issues) = (Vec::new(), Vec::new(), Vec::<String>::new());
    let mut missing_links = Vec::new();
    let (mut page_count, mut size, mut last) = (0usize, 0usize, Vec::new());
    let mut flattening = Value::Null;
    let of = parts.len();
    for (i, part) in parts.into_iter().enumerate() {
        if of > 1 {
            jobs::step(Step::Page { number: i.saturating_add(1), of })?;
        }
        let params = part.map_or_else(|| p.clone(), |pages| with_pages(p, &pages));
        let r = pdf_report_with_progress(d, source.cache, &params, source.flatten, progress, should_cancel)?;
        add_new(&mut warnings, r.warnings);
        add_new(&mut issues, r.standard_issues);
        add_new(&mut missing_links, r.missing_links);
        add_flattening(&mut flattening, r.flattening);
        page_count = page_count.saturating_add(r.pages);
        size = size.saturating_add(r.bytes.len());
        match files.as_ref().and_then(|f| f.get(i)).filter(|_| !job.dry_run) {
            Some(file) if hold => held.push((file.clone(), r.bytes)),
            Some(file) => {
                write(file, &r.bytes, &written)?;
                written.push(file.clone());
                last = header(&r.bytes);
            }
            None => last = r.bytes,
        }
    }
    if !issues.is_empty() {
        match job.on_failure {
            OnStandardFailure::Warn => warnings.insert(0, format!("The file doesn't meet {label}.")),
            OnStandardFailure::Cancel => {
                jobs::blame(ExportErrorKind::Standard, None);
                let count = if issues.len() == 1 { "1 problem".to_owned() } else { format!("{} problems", issues.len()) };
                return Err(EngineError::Other(format!("The file doesn't meet {label}: {count}\n{}", issues.join("\n"))));
            }
            OnStandardFailure::Ask => {
                return Ok(json!({
                    "needsDecision": true,
                    "standard": label,
                    "standardIssues": issues,
                    "pages": page_count,
                    "warnings": warnings,
                    "missingLinks": super::missing_links::values(&missing_links),
                }));
            }
        }
    }
    for (file, bytes) in held {
        write(&file, &bytes, &written)?;
        last = header(&bytes);
        written.push(file);
    }

    add_new(&mut warnings, content_warnings(d, source.cache, p)?);
    add_new(&mut warnings, crate::cmd::buttons::export_warnings(d, designcraft_doc::ExportTarget::Pdf));
    let mut out = json!({
        "bytes": size,
        "pages": page_count,
        "warnings": warnings,
        "missingLinks": super::missing_links::values(&missing_links),
        "standard": super::pdf_rules::standard_id(opts.standard),
        "compatibility": opts.version().id(),
        "pdfVersion": pdf_version(&last),
        "encrypted": job.security.protected(),
        "flattening": flattening,
    });
    let mut set = |key: &str, value: Value| {
        if let Some(o) = out.as_object_mut() {
            o.insert(key.into(), value);
        }
    };
    if !issues.is_empty() {
        set("standardIssues", json!(issues));
    }
    if skipped > 0 {
        set("skippedHidden", json!(skipped));
    }
    match (path, job.dry_run) {
        (_, true) => set("dryRun", json!(true)),
        (Some(path), false) => {
            set("path", json!(path));
            if job.separate.is_some() {
                set("files", json!(written));
            }
        }
        (None, false) => set("base64", json!(crate::cmd::base64_encode(&last))),
    }
    Ok(out)
}

/// Writes one file of an export; a failure says that the files before it stay, which a job's don't.
fn write(file: &str, bytes: &[u8], written: &[String]) -> Result<()> {
    super::formats::write_file(file, bytes).map_err(|e| {
        if written.is_empty() || jobs::staged() {
            e
        } else {
            EngineError::Other(format!("{e}; the {} file(s) before it were written", written.len()))
        }
    })
}

/// The start of a file, where its version is.
fn header(bytes: &[u8]) -> Vec<u8> {
    bytes.get(..bytes.len().min(16)).unwrap_or_default().to_vec()
}

/// The version in the header of `pdf` (`1.7`).
fn pdf_version(pdf: &[u8]) -> Option<String> {
    let version = pdf.strip_prefix(b"%PDF-")?.get(..3)?;
    Some(String::from_utf8_lossy(version).into_owned())
}

/// Adds the flattener's report on another file to `all`, the one on the files before it: their spreads
/// in one list, their counts added up, and each sentence of their notes once. A spread whose pages are in several files
/// is listed for each.
fn add_flattening(all: &mut Value, more: Value) {
    if all.is_null() {
        *all = more;
        return;
    }
    if let (Some(spreads), Some(Value::Array(new))) = (all["spreads"].as_array_mut(), more.get("spreads")) {
        spreads.extend(new.iter().cloned());
    }
    let mut note = all["note"].as_str().unwrap_or_default().to_owned();
    for said in more["note"].as_str().unwrap_or_default().split_inclusive(". ").map(str::trim_end) {
        if !note.contains(said) {
            note = format!("{note} {said}").trim_start().to_owned();
        }
    }
    all["note"] = if note.is_empty() { Value::Null } else { json!(note) };
    let sum = |a: &Value, b: &Value| json!(a.as_u64().unwrap_or(0).saturating_add(b.as_u64().unwrap_or(0)));
    all["ignoredOverrides"] = sum(&all["ignoredOverrides"], &more["ignoredOverrides"]);
    if let (Some(totals), Some(new)) = (all["totals"].as_object_mut(), more["totals"].as_object()) {
        for (key, total) in totals {
            let b = new.get(key).unwrap_or(&Value::Null);
            *total = if key != "lowestPpi" {
                sum(total, b)
            } else {
                [&*total, b].into_iter().filter_map(Value::as_f64).reduce(f64::min).map_or(Value::Null, |ppi| json!(ppi))
            };
        }
    }
}

fn add_new<T: PartialEq>(all: &mut Vec<T>, more: Vec<T>) {
    for w in more {
        if !all.contains(&w) {
            all.push(w);
        }
    }
}

/// Refuses an export that would replace files nobody was asked about.
fn refuse_existing(files: &[String]) -> Result<()> {
    let mut there = Vec::new();
    for file in files {
        // Asked first: a file outside the automation roots isn't looked for.
        crate::file_access::check_write(file).map_err(EngineError::Other)?;
        if std::path::Path::new(file).exists() {
            there.push(file.as_str());
        }
    }
    match there.as_slice() {
        [] => Ok(()),
        [one] => Err(bad(ID, format!("{one} exists already: give `overwrite: true` to replace it"))),
        [first, rest @ ..] => Err(bad(ID, format!("{first} and {} more exist already: give `overwrite: true` to replace them", rest.len()))),
    }
}

/// The last pass over the PDF of `opts`' pages in `d`: thumbnails, the codec of 1-bit images, fast web
/// view and protection. No pass may follow: those before it read a classic, unencrypted file.
pub(super) fn finish(d: &Document, cache: &designcraft_compose::Cache, opts: &PdfOptions, job: &PdfJob, r: &mut PrintPdf) -> Result<()> {
    r.warnings.extend(job.warnings());
    let mono = opts.compression.mono.compression;
    if !job.thumbnails && !job.fast_web_view && !job.security.protected() && mono == MonoCodec::Zip {
        return Ok(());
    }
    jobs::step(Step::Finishing)?;
    let mut options = Finish { mono, fast_web_view: job.fast_web_view, ..Default::default() };
    if job.thumbnails {
        options.thumbnails = thumbnails(d, cache, opts);
        let missing = options.thumbnails.iter().filter(|t| t.is_none()).count();
        if missing > 0 {
            r.warnings.push(format!("{missing} page(s) have no thumbnail: they couldn't be drawn"));
        }
    }
    if job.security.protected() {
        let mut seed = [0u8; 32];
        getrandom::fill(&mut seed).map_err(|e| EngineError::Other(format!("The file can't be protected: no random numbers ({e})")))?;
        options.protection = Some(Protection { security: job.security.clone(), compatibility: opts.version(), seed });
    }
    let done = designcraft_pdf::finish(std::mem::take(&mut r.bytes), &options).map_err(failure)?;
    r.bytes = done.bytes;
    r.warnings.extend(done.warnings);
    Ok(())
}

/// A small picture of each output page, drawn from the document.
fn thumbnails(d: &Document, cache: &designcraft_compose::Cache, opts: &PdfOptions) -> Vec<Option<Thumbnail>> {
    let mut renderer = designcraft_render::Renderer::new();
    let look = designcraft_render::RenderOptions { printing_only: true, ..Default::default() };
    // Rounding to whole pixels adds up to one.
    let scale = |w: f64, h: f64| (THUMBNAIL_SIDE - 1.0) / w.max(h).max(1.0);
    let drawn: Vec<Option<designcraft_render::Rendered>> = if opts.spreads {
        let spreads = designcraft_pdf::sheet_spreads(d, opts);
        let draw = |si: usize| {
            let b = d.spreads.get(si)?.bounds();
            renderer.render_spread(d, cache, si, scale(b.width(), b.height()), false, &look)
        };
        spreads.into_iter().map(draw).collect()
    } else {
        let draw = |abs: usize| {
            let page = d.page(abs)?;
            renderer.render_page(d, cache, abs, scale(page.width, page.height), false, &look)
        };
        all_pages(d, opts).into_iter().map(draw).collect()
    };
    drawn
        .into_iter()
        .map(|image| {
            // On a white canvas every pixel is opaque.
            image.map(|i| Thumbnail {
                rgb: i.pixels.as_chunks::<4>().0.iter().flat_map(|p| [p[0], p[1], p[2]]).collect(),
                width: i.width,
                height: i.height,
            })
        })
        .collect()
}
