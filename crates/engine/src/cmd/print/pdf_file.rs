//! `path`: the job's PDF goes to a file instead of a printer. The settings that are about a printer stay valid, so stored
//! print settings still work, and the result says that they had no use.

#[cfg(not(target_arch = "wasm32"))]
use std::path::Path;

#[cfg(not(target_arch = "wasm32"))]
use designcraft_doc::Document;
use serde_json::Value;

use super::color::DOUBLE_CONVERSION;
use super::paper::SheetKeys;
use crate::Result;
#[cfg(not(target_arch = "wasm32"))]
use crate::Session;
use crate::cmd::bad;
#[cfg(not(target_arch = "wasm32"))]
use crate::cmd::book;

/// The keys of `file.print` that are about a printer or its queue. A setting that changes the pages of the PDF doesn't
/// belong here: it applies to a file too. `scaling` is both: with settings that put the pages on sheets it says how large
/// they are there, and a file keeps it.
pub const PRINTER_KEYS: [&str; 9] = ["printer", "copies", "collate", "duplex", "scaling", "media", "driverOptions", "passThrough", "pagesPerJob"];

/// The note for printer settings given with a file.
pub(super) const PRINTER_ONLY: &str = "Copies, two-sided, the printer's paper and printer options do not apply to a PDF file.";
/// The note for `pagesPerJob` given with a file.
pub(super) const ONE_FILE: &str = "Split into jobs does not apply to a PDF file: every page is in it.";

/// The file a job's PDF is written to.
#[derive(Debug)]
pub(super) struct PdfFile {
    #[cfg_attr(target_arch = "wasm32", expect(dead_code, reason = "the web build writes no file"))]
    path: String,
    /// The printer settings the job gave that differ from their defaults.
    unused: Vec<&'static str>,
}

impl PdfFile {
    /// The file `p` names as command `id`, none for a printer, and the parameters the job runs with: with a file, `p`
    /// without the printer's keys.
    pub(super) fn split(id: &str, p: &Value) -> Result<(Option<Self>, Value)> {
        let path = match p.get("path") {
            None | Some(Value::Null) => return Ok((None, p.clone())),
            Some(Value::String(path)) if !path.trim().is_empty() => path.clone(),
            Some(_) => return Err(bad(id, "`path` must be a file name")),
        };
        let unused = no_use(p).filter(|key| p.get(key).is_some_and(|value| is_set(key, value))).collect();
        let mut params = file_params(p);
        if let Some(params) = params.as_object_mut() {
            params.remove("path");
        }
        Ok((Some(Self { path, unused }), params))
    }

    /// Refuses a print of `jobs` jobs, which one file can't hold.
    pub(super) fn check_jobs(id: &str, p: &Value, jobs: usize) -> Result<()> {
        if jobs < 2 {
            return Ok(());
        }
        // One of the two keys has made more than one job.
        let separate = ["separateJobs", "separateSizes"].into_iter().find(|key| p.get(key).and_then(Value::as_bool) == Some(true));
        Err(bad(id, format!("`path` writes one file; use `{}: false`", separate.unwrap_or("separateJobs"))))
    }

    /// What the job's printer settings had no effect on, one text each.
    pub(super) fn notes(&self) -> impl Iterator<Item = &'static str> + use<> {
        let split = self.unused.contains(&"pagesPerJob");
        let others = self.unused.iter().any(|key| *key != "pagesPerJob");
        [others.then_some(PRINTER_ONLY), split.then_some(ONE_FILE)].into_iter().flatten()
    }

    /// Whether the warning `text` of a print job is true of a file too.
    pub(super) fn keeps(text: &str) -> bool {
        text != DOUBLE_CONVERSION
    }

    /// Writes the job's PDF, over a file already there and only inside the automation write root when there is one.
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn write(&self, pdf: &[u8]) -> Result<()> {
        crate::io::write_file(&self.path, pdf).map_err(crate::EngineError::Other)
    }

    /// Refuses, before command `id` makes the PDF, a file that is an open document, the open book, one of its documents, or one
    /// linked in a document that prints. `linked` has the file of each of those and its [`linked_paths`]. Files are compared as
    /// the file system knows them, however their paths are written.
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn check_target<'a>(&self, id: &str, s: &Session, linked: impl IntoIterator<Item = (Option<&'a str>, &'a [String])>) -> Result<()> {
        use crate::io::{document_path, same_existing_write_file, write_target};

        // What can't be resolved can't be written either, and the write says why.
        let Ok(target) = write_target(&self.path) else { return Ok(()) };
        let is_target = |path: &Path| write_target(path).is_ok_and(|file| file.path == target.path || same_existing_write_file(&file, &target));
        let refused = |what: &str| Err(bad(id, format!("{} is {what}; choose another file name", self.path)));
        if s.docs.iter().filter_map(|open| open.path.as_deref()).any(|path| is_target(Path::new(path))) {
            return refused("an open document");
        }
        if let Some(b) = &s.book {
            if is_target(Path::new(&b.path)) {
                return refused("the open book");
            }
            if b.documents.iter().filter_map(|stored| book::chapter(b, stored).ok()).any(|path| is_target(Path::new(&path))) {
                return refused("a document of the open book");
            }
        }
        for (document, paths) in linked {
            if paths.iter().filter_map(|path| document_path(path, document.map(Path::new)).ok()).any(|path| is_target(&path)) {
                return refused("linked in the document");
            }
        }
        Ok(())
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn path(&self) -> &str {
        &self.path
    }
}

/// The paths `doc` stores for the files it follows: placed graphics, linked text files and data sources. One may have two, the
/// second for a file that moved together with the document.
#[cfg(not(target_arch = "wasm32"))]
pub(super) fn linked_paths(doc: &Document) -> Vec<String> {
    let used = doc.used_assets();
    let graphics = doc.assets.values().filter(|asset| used.contains(&asset.id)).flat_map(|asset| [&asset.link, &asset.link_relative]);
    let data = doc.data_merge.sources.iter().flat_map(|source| [&source.path, &source.relative_path]);
    let texts = doc.stories.values().filter_map(|story| story.file_link.as_ref()).map(|link| &link.path);
    graphics.chain(data).flatten().chain(texts).cloned().collect()
}

/// The [`PRINTER_KEYS`] that a file of the job `p` has no use for. Sheet settings that would be refused keep `scaling`, for the
/// refusal to be the same.
fn no_use(p: &Value) -> impl Iterator<Item = &'static str> + use<> {
    let on_sheets = SheetKeys::parse("file.print", p).map_or(true, |keys| keys.active());
    PRINTER_KEYS.into_iter().filter(move |key| !(on_sheets && *key == "scaling"))
}

/// The job `p` without the settings a PDF file has no use for, for the Print dialog.
pub fn file_params(p: &Value) -> Value {
    let mut params = p.clone();
    if let Some(params) = params.as_object_mut() {
        for key in no_use(p) {
            params.remove(key);
        }
    }
    params
}

/// Whether `value` of the printer key `key` is something else than its default.
fn is_set(key: &str, value: &Value) -> bool {
    if value.is_null() {
        return false;
    }
    match key {
        "copies" => value.as_f64() != Some(1.0),
        "collate" => value.as_bool() != Some(true),
        "passThrough" => value.as_bool() != Some(false),
        "duplex" => value.as_str() != Some("default"),
        "scaling" => value.as_str() != Some("shrinkToFit"),
        "printer" => value.as_str() != Some(""),
        "driverOptions" => value.as_object().is_none_or(|options| !options.is_empty()),
        _ => true,
    }
}
