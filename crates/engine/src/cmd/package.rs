//! File › Package and Links › Copy Links To: gather a document with the files it uses.
//!
//! - [`job`]: `file.package`, and what `book.package` shares with it
//! - [`staging`]: where the package goes, and how it takes its place or leaves nothing
//! - [`guard`]: what keeps a folder from being replaced
//! - [`content`]: which files, stories and fonts a document uses
//! - [`inventory`], for `package.inventory`

use serde_json::Value;

use super::{CommandSpec, cmd, has_doc};
use crate::{Result, Session};

mod component;
#[cfg(not(target_arch = "wasm32"))]
mod content;
#[cfg(not(target_arch = "wasm32"))]
mod disk;
#[cfg(not(target_arch = "wasm32"))]
mod fonts;
#[cfg(not(target_arch = "wasm32"))]
mod guard;
#[cfg(not(target_arch = "wasm32"))]
pub(super) mod inventory;
#[cfg(not(target_arch = "wasm32"))]
pub(super) mod job;
#[cfg(not(target_arch = "wasm32"))]
mod links;
#[cfg(not(target_arch = "wasm32"))]
mod names;
#[cfg(not(target_arch = "wasm32"))]
pub(super) mod options;
#[cfg(not(target_arch = "wasm32"))]
mod output;
#[cfg(not(target_arch = "wasm32"))]
mod progress;
#[cfg(not(target_arch = "wasm32"))]
mod report;
#[cfg(not(target_arch = "wasm32"))]
mod staging;

pub(crate) use component::is_reserved_windows_name;
pub(super) use component::safe_component;
#[cfg(not(target_arch = "wasm32"))]
pub use {
    inventory::InventoryJob,
    job::PackageJob,
    progress::{CANCELLED, Progress, Step},
};

/// The folder of a package that holds the files its document places.
#[cfg(not(target_arch = "wasm32"))]
const LINKS_FOLDER: &str = "Links";
pub(super) const INVENTORY: &str = "package.inventory";

/// A package a window is about to make on another thread ([`Session::prepare_package`]).
#[cfg(not(target_arch = "wasm32"))]
#[derive(Default)]
pub(crate) enum Deferred {
    /// The command makes its package itself.
    #[default]
    No,
    /// The command hands its job over instead of running it.
    Asked,
    Ready(Box<PackageJob>),
}

#[cfg(not(target_arch = "wasm32"))]
impl Session {
    /// Runs `file.package` or `book.package` with parameters `p` as far as the job: everything is
    /// checked and nothing is written. [`PackageJob::run`] then makes the package on any thread.
    pub fn prepare_package(&mut self, id: &str, p: &Value) -> Result<PackageJob> {
        self.deferred_package = Deferred::Asked;
        let checked = self.execute(id, p);
        let deferred = std::mem::take(&mut self.deferred_package);
        checked?;
        match deferred {
            Deferred::Ready(job) => Ok(*job),
            _ => Err(super::bad(id, "it does not make a package")),
        }
    }

    /// Takes what `package.inventory` with parameters `p` looks through out of the session.
    /// [`InventoryJob::run`] then makes the inventory on any thread.
    pub fn prepare_inventory(&self, p: &Value) -> Result<InventoryJob> {
        match (super::str_param(p, "scope"), p.get("documents")) {
            (None | Some("document"), None) => InventoryJob::of_active(self, p),
            (Some("book"), _) | (None, Some(_)) => super::book::package::inventory(self, p),
            (Some("document"), Some(_)) => Err(super::bad(INVENTORY, "`documents` are those of the book: leave out `scope`, or make it book")),
            (Some(other), _) => Err(super::bad(INVENTORY, format!("`scope` is document or book, not {other}"))),
        }
    }
}

/// Makes the package of `job` now, or hands the job to [`Session::prepare_package`].
#[cfg(not(target_arch = "wasm32"))]
pub(super) fn run_or_defer(s: &mut Session, mut job: PackageJob) -> Result<Value> {
    if matches!(s.deferred_package, Deferred::Asked) {
        s.deferred_package = Deferred::Ready(Box::new(job));
        return Ok(Value::Null);
    }
    let progress = Progress::default();
    job.begin(s, &progress);
    let made = job.run(&progress);
    progress.end(s);
    made
}

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            noundo "file.package",
            "Package…",
            ["File"],
            None,
            "{dir: the folder the package goes in, folderName?: the folder to make there for it (blank: \"<name> Folder\"; without it the package goes into `dir` itself, beside what is there), overwrite?: false (true: replaces a `folderName` folder that has something in it, deleting all of it; refused while it holds a file that an open document, the open book or one of its documents is or uses), copyFonts?: true, copyLinks?: true, updateLinks?: true (the packaged document links to the copies), includeHidden?: true (false leaves out the fonts and files only hidden or nonprinting content uses), idml?: true, pdf?: false|true|{…options of file.exportPdf, pageNumbering?, preset? and useDocumentSettings? included (the document's sections and stored PDF export settings)}, documentHyphenationOnly?: false (true: the packaged document composes with its own hyphenation exceptions only), instructions?: text|{filename?, contact?, company?, address?, phone?, fax?, email?, projectDetails?, instructions?}, reportName?: \"Instructions\", created?: the date the report says, preflight?: off (default)|warn|block (check the document first with its preflight profile: warn adds a warning that counts the errors and warnings, block writes nothing when there are errors)} — the document (its linked files relinked to Links/), Links/, the font files that draw its text in Document Fonts/ (fallback fonts included; unless their licence restricts them), an IDML copy (linking the files in Links/), an optional PDF and a report. The files are named after the document's file. Nothing that is in `dir` is replaced: a name the package needs that is taken there is refused. A package that fails leaves nothing → {dir, folder, base, files, report, reportFile, copied: {fonts, links}, leftOut: {fonts, links}, warnings: link, font, IDML and PDF export warnings (each used file that wasn't found or can't be read, which the package lacks; the IDML copy's include settings it can't hold, such as those of inks without a swatch), and each Bounding Box crop of a PDF that can't be read, which the IDML copy writes with only its size, missingLinks: as file.exportPdf for the images its PDF draws; every other used file the package lacks has used \"none\" and page null when no page shows it, preset: as file.exportPdf (with a `preset` in `pdf`)}",
            has_doc,
            package
        ),
        cmd!(
            query "package.inventory",
            "Package Inventory",
            [],
            None,
            "{scope?: document (default: the active one)|book (the open book), documents?: [index] (only these documents of the book), copyFonts?, copyLinks?, updateLinks?, includeHidden? (as in file.package: what `copy` goes by)} → {scope: document|book|selection, documents: [{index?, file, title}], fonts: [{family, style, status: ok|missing|substituted|protected|incomplete, source, uses: [text|overset|pasteboard|placedPdf|fallback], licence: ok|restricted|bitmapOnly|notStated|unknown, copy: copied|bundled|restricted|bitmapOnly|noFile|missing|notCopied|off, instead, problem: bool, document?}], links: [{asset, story, name, path, page, pageIndex, kind: graphic|pdf|document|media|text, status: ok|modified|missing|embedded|tooLarge, colorSpace: rgb|cmyk|gray|lab|other|unknown, rgbInPrint: bool, fontsUnsure: bool (a placed PDF that was not looked at completely: it may use other fonts it does not embed), copy: bool, problem: bool, document?}], inks: [{name, kind: process|spot, toProcess}], preflight: {errors, warnings, profile}} — what a package would hold, and what in it needs attention before output. `document` is the index in the book",
            inventory_enabled,
            inventory_query
        ),
        cmd!(
            "links.copyTo",
            "Copy Link(s) To…",
            [],
            None,
            "{dir, assets?: [asset ids] (default: all)} — write the placed files to `dir` and relink to the copies → {copied, files: [path]}",
            has_doc,
            copy_links
        ),
    ]
}

/// A document to look through, or a book.
fn inventory_enabled(s: &Session) -> std::result::Result<(), String> {
    if s.book.is_some() { Ok(()) } else { has_doc(s) }
}

#[cfg(not(target_arch = "wasm32"))]
fn inventory_query(s: &mut Session, p: &Value) -> Result<Value> {
    let job = s.prepare_inventory(p)?.knowing(std::mem::take(&mut s.link_checks));
    let (found, checks) = job.run(&Progress::default());
    s.link_checks = checks;
    found
}

#[cfg(not(target_arch = "wasm32"))]
fn package(s: &mut Session, p: &Value) -> Result<Value> {
    let job = job::begin(s, p)?;
    run_or_defer(s, job)
}

#[cfg(not(target_arch = "wasm32"))]
fn copy_links(s: &mut Session, p: &Value) -> Result<Value> {
    use designcraft_doc::AssetId;
    use links::{LinkCopies, Relink};

    let dir = super::str_param(p, "dir").ok_or_else(|| super::bad("links.copyTo", "missing `dir`"))?;
    let dir = std::path::PathBuf::from(dir);
    let only: Option<Vec<AssetId>> = p.get("assets").and_then(Value::as_array).map(|a| a.iter().filter_map(Value::as_u64).map(AssetId).collect());
    let d = s.doc()?.doc.clone();
    let root = output::OutputRoot::new(dir.clone())?;
    // Only files something places; the saved document leaves the others out.
    let ids: Vec<AssetId> = d.used_assets().into_iter().filter(|id| only.as_ref().is_none_or(|only| only.contains(id))).collect();
    let mut copies = LinkCopies::new(dir, false);
    let mut linked = copies.copy(&root, &d, &ids, Relink::Absolute, &mut |_| Ok(()))?;
    let not_copied = super::export::missing_links::not_copied(&d, &s.cache, &linked.unread, &[], "it wasn't copied")?;
    linked.warnings.extend(not_copied.into_iter().map(|(warning, _)| warning));
    s.edit(|doc, _| {
        doc.assets = linked.doc.assets;
        Ok(())
    })?;
    // The paths as well as the count: a caller that reports every file a run writes cannot
    // report files the command does not name (#1214).
    let files: Vec<String> = copies.files.iter().map(|f| f.to_string_lossy().to_string()).collect();
    Ok(serde_json::json!({"copied": files.len(), "files": files, "warnings": linked.warnings}))
}

#[cfg(target_arch = "wasm32")]
fn on_the_web(id: &str) -> crate::EngineError {
    super::bad(id, "package files are unavailable on the web")
}

#[cfg(target_arch = "wasm32")]
fn inventory_query(_: &mut Session, _: &Value) -> Result<Value> {
    Err(on_the_web(INVENTORY))
}

#[cfg(target_arch = "wasm32")]
fn package(_: &mut Session, _: &Value) -> Result<Value> {
    Err(on_the_web("file.package"))
}

#[cfg(target_arch = "wasm32")]
fn copy_links(_: &mut Session, _: &Value) -> Result<Value> {
    Err(on_the_web("links.copyTo"))
}

#[cfg(test)]
#[cfg(not(target_arch = "wasm32"))]
mod failure_tests;
#[cfg(test)]
#[cfg(not(target_arch = "wasm32"))]
mod tests;
