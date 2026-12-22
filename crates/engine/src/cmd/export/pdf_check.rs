//! `file.exportCheck`: what to fix or know before an export, for the use its options fit: print, a
//! screen, or a review. It reads the document and writes nothing, and it stops no export.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};

use designcraft_doc::presets::same_name;
use designcraft_doc::{AssetId, Document, OutputKind};
use designcraft_pdf::{Changes, Downsample, ImageCompression, PdfOptions, Place, PlacedImage, Standard};

use super::pdf::document_options;
use super::pdf_job::Source;
use super::pdf_options::{OnStandardFailure, PdfJob};
use super::{Result, Session, Stored, Value, bad, json, missing_links};
use crate::cmd::{LinkListChecks, with_param};

const ID: &str = "file.exportCheck";

/// The resolution that is enough for a screen, in ppi.
const SCREEN_PPI: f64 = 150.0;

/// What the file is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Workflow {
    Print,
    Screen,
    Review,
}

impl Workflow {
    const ALL: [(&'static str, Self); 3] = [("print", Self::Print), ("screen", Self::Screen), ("review", Self::Review)];

    fn id(self) -> &'static str {
        Self::ALL.iter().find(|w| w.1 == self).map_or("print", |w| w.0)
    }

    /// The `workflow` parameter.
    fn param(p: &Value) -> Result<Option<Self>> {
        match p.get("workflow") {
            None | Some(Value::Null) => Ok(None),
            Some(v) => Self::ALL
                .iter()
                .find(|w| v.as_str() == Some(w.0))
                .map(|w| Some(w.1))
                .ok_or_else(|| bad(ID, "workflow must be print, screen or review")),
        }
    }

    /// The use an export with these options fits. `preset` is the preset it was asked for by.
    fn of(opts: &PdfOptions, preset: Option<&str>) -> Self {
        let small = |c: &ImageCompression| c.downsample != Downsample::None && c.ppi <= SCREEN_PPI;
        if preset.is_some_and(|name| same_name(name, super::presets::REVIEW_COPY)) {
            Self::Review
        } else if opts.standard == Standard::None && !opts.marks.any() && small(&opts.compression.color) && small(&opts.compression.gray) {
            Self::Screen
        } else {
            Self::Print
        }
    }
}

/// What a file made with PDF preset `name`, as it is saved, is for: `print`, `screen` or `review`. `None` when there is no such
/// preset or its options can't be read.
pub fn preset_workflow(s: &Session, name: &str) -> Option<&'static str> {
    let (name, _, mut settings) = super::presets::find(s, name)?;
    settings.0.remove(super::presets::DESCRIPTION);
    let opts = super::pdf::options(&Value::Object(settings.0), 1).ok()?;
    Some(Workflow::of(&opts, Some(&name)).id())
}

/// How much an item matters, the worst first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Severity {
    /// The export is refused, or images are missing.
    Error,
    Warning,
    Info,
}

/// One thing the check found.
struct Item {
    /// What it is about, for scripts and the window. Several items can be about one thing.
    id: &'static str,
    severity: Severity,
    message: String,
    /// The name of the first page it is about.
    page: Option<String>,
    count: Option<usize>,
    /// `{label, command, params}`, or `{label, options}` for options of the export to set.
    action: Option<Value>,
}

impl Item {
    fn new(id: &'static str, severity: Severity, message: impl Into<String>) -> Self {
        Self { id, severity, message: message.into(), page: None, count: None, action: None }
    }

    fn count(self, count: usize) -> Self {
        Self { count: Some(count), ..self }
    }

    fn page(self, page: Option<String>) -> Self {
        Self { page, ..self }
    }

    fn runs(self, label: &str, command: &str, params: Value) -> Self {
        Self { action: Some(json!({"label": label, "command": command, "params": params})), ..self }
    }

    fn sets(self, label: &str, options: Value) -> Self {
        Self { action: Some(json!({"label": label, "options": options})), ..self }
    }

    fn value(self) -> Value {
        let severity = match self.severity {
            Severity::Error => "error",
            Severity::Warning => "warning",
            Severity::Info => "info",
        };
        let mut out = json!({"id": self.id, "severity": severity, "message": self.message});
        let more = [("page", self.page.map(Value::from)), ("count", self.count.map(Value::from)), ("action", self.action)];
        if let Some(o) = out.as_object_mut() {
            o.extend(more.into_iter().filter_map(|(k, v)| Some((k.to_owned(), v?))));
        }
        out
    }
}

/// `one` for a count of 1, else `many`, with the count in place of `{n}`.
fn counted(n: usize, one: &str, many: &str) -> String {
    if n == 1 { one } else { many }.replace("{n}", &n.to_string())
}

/// `bytes` in words.
fn size(bytes: usize) -> String {
    let kb = bytes as f64 / 1000.0;
    if kb < 1000.0 { format!("{} KB", kb.ceil()) } else { format!("{:.1} MB", kb / 1000.0) }
}

/// The export a check is about.
struct Checked<'a> {
    doc: &'a Document,
    cache: &'a designcraft_compose::Cache,
    /// The params, without what the export refuses in them.
    params: &'a Value,
    opts: &'a PdfOptions,
    job: &'a PdfJob,
    /// The images it draws.
    images: &'a [PlacedImage],
    /// Those without their linked file.
    missing: &'a [missing_links::MissingLink],
    stop: &'a dyn Fn() -> bool,
}

/// The file an estimate made.
struct Made {
    bytes: usize,
    pages: usize,
    /// What keeps it from meeting its standard.
    standard_issues: Vec<String>,
}

/// The most misses of a standard a check lists.
const MAX_ISSUES: usize = 20;

/// `file.exportCheck` on a thread of its own, on the document as it is now: linked files can be on a slow
/// share, and `estimate` makes the whole file. Dropped, it stops at the next page.
/// In a browser it has run once [`ExportCheck::start`] returns.
pub struct ExportCheck {
    end: mpsc::Receiver<ExportCheckEnd>,
    stop: Arc<AtomicBool>,
}

/// How an [`ExportCheck`] ended.
pub struct ExportCheckEnd {
    /// What the command returns, or why it refused.
    pub result: std::result::Result<Value, String>,
    /// The linked files it read, for the next check: that one doesn't read them again.
    pub files: LinkListChecks,
}

impl ExportCheck {
    /// Starts the check of the active document with `params`. `files`: what the check before it read.
    /// `wake` runs on the thread once the result is there.
    pub fn start(s: &Session, params: Value, files: LinkListChecks, wake: impl FnOnce() + Send + 'static) -> Result<Self> {
        let snapshot = crate::snapshot::Snapshot::of(s)?;
        let colour = designcraft_color::cms::Context::for_document(&snapshot.document().color_profiles);
        let roots = crate::file_access::current();
        let (tx, end) = mpsc::channel();
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = Arc::clone(&stop);
        let work = move || {
            let run = std::panic::AssertUnwindSafe(|| {
                let run = || {
                    let mut s = snapshot.into_session();
                    s.link_checks = files;
                    let result = check_with(&mut s, &params, &|| stopped.load(Ordering::Relaxed)).map_err(|e| message_of(&e));
                    ExportCheckEnd { result, files: std::mem::take(&mut s.link_checks) }
                };
                colour.run(|| match &roots {
                    Some(roots) => crate::file_access::confine(Some(roots), run),
                    // Not left to the process's own roots, which didn't hold where the check was started.
                    None => crate::file_access::unconfined(run),
                })
            });
            let end = std::panic::catch_unwind(run)
                .unwrap_or_else(|payload| ExportCheckEnd { result: Err(crate::guard::panic_message(payload.as_ref())), files: Default::default() });
            designcraft_render::images::forget_apart();
            // Nobody waits for the result of a check that was dropped.
            if tx.send(end).is_ok() {
                wake();
            }
        };
        #[cfg(not(target_arch = "wasm32"))]
        std::thread::Builder::new()
            .name("designcraft-export-check".into())
            .spawn(work)
            .map_err(|e| crate::EngineError::Other(format!("the check couldn't start: {e}")))?;
        #[cfg(target_arch = "wasm32")]
        work();
        Ok(Self { end, stop })
    }

    /// Stops the check at the next page or link. It still ends, with a refusal.
    pub fn stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
    }

    /// How it ended; `None` while it runs.
    pub fn end(&self) -> Option<ExportCheckEnd> {
        match self.end.try_recv() {
            Ok(end) => Some(end),
            Err(mpsc::TryRecvError::Empty) => None,
            Err(mpsc::TryRecvError::Disconnected) => {
                Some(ExportCheckEnd { result: Err("the check ended without a result".into()), files: Default::default() })
            }
        }
    }
}

impl Drop for ExportCheck {
    fn drop(&mut self) {
        self.stop();
    }
}

pub(super) fn check(s: &mut Session, p: &Value) -> Result<Value> {
    check_with(s, p, &|| false)
}

/// [`check`], which ends with an error once `stop` says so.
fn check_with(s: &mut Session, p: &Value, stop: &dyn Fn() -> bool) -> Result<Value> {
    let asked = Workflow::param(p)?;
    let estimate = crate::cmd::print::bool_opt(ID, p, "estimate", false)?;
    let mut given = p.clone();
    if let Some(o) = given.as_object_mut() {
        for key in ["workflow", "estimate", "path", "background", "dryRun"] {
            o.remove(key);
        }
    }
    let doc = Arc::clone(&s.doc()?.doc);
    let cache = Arc::clone(&s.cache);
    let resolved = super::effective_params_with(Stored::Document(s, &doc), ID, OutputKind::PdfExport, &given)?;
    let mut params = resolved.params;

    let mut items = refused(s, &doc, &mut params);
    // Without options that can be read there are no pages to check: what is wrong with them is all there is to say.
    let (Ok((mut opts, _)), Ok(job)) = (document_options(&doc, &params), PdfJob::parse(ID, &params)) else {
        return Ok(answer(asked.unwrap_or(Workflow::Print), asked.is_none(), None, items));
    };
    let workflow = asked.unwrap_or_else(|| Workflow::of(&opts, resolved.preset.as_ref().map(|p| p.name.as_str())));
    let prepared = super::include::prepare(&doc, &job.include, &mut opts);
    let images = designcraft_pdf::placed_images(&prepared, &cache, &opts, stop).map_err(super::pdf_job::failure)?;
    let missing = missing_links::among(&prepared, &images, &Default::default());
    let checked = Checked { doc: &prepared, cache: &cache, params: &params, opts: &opts, job: &job, images: &images, missing: &missing, stop };

    items.extend(checked.missing_links());
    items.extend(checked.newer_files(s)?);
    items.extend(job.warnings().into_iter().map(|w| Item::new("security", Severity::Warning, w)));
    match workflow {
        Workflow::Print => {
            items.extend(changed_links(s, &images)?);
            items.extend(checked.bleed());
            items.extend(without_effect(&params));
        }
        Workflow::Screen => items.extend(checked.screen()?),
        Workflow::Review => items.extend(checked.review()),
    }

    let refused = items.iter().any(|i| i.severity == Severity::Error && i.id != "links.missing");
    // After `refused`, which decides whether the file can be made: preflight stops only an export that asks it to.
    items.extend(preflight(s, &params)?);
    let mut made = None;
    if estimate && refused {
        items.push(Item::new("size.estimate", Severity::Info, "The size can't be estimated until the errors are fixed."));
    } else if estimate {
        match checked.estimate(s) {
            Ok(file) => {
                let text = format!("Estimated size: about {} for {}.", size(file.bytes), counted(file.pages, "{n} page", "{n} pages"));
                items.push(Item::new("size.estimate", Severity::Info, text).count(file.pages));
                items.extend(checked.missed_standard(&file.standard_issues));
                made = Some(file);
            }
            Err(_) if stop() => return Err(super::pdf_job::failure(designcraft_pdf::PdfError::Cancelled)),
            Err(e) => items.push(Item::new("size.estimate", Severity::Error, format!("The export fails: {}", message_of(&e)))),
        }
    }
    if made.is_none() && !refused && opts.standard != Standard::None {
        let text = format!("Whether the file meets {} is known only once it is made; estimating the size makes it.", opts.standard.label());
        items.push(Item::new("standard.issues", Severity::Info, text));
    }
    Ok(answer(workflow, asked.is_none(), made, items))
}

/// What `preflight` would have the export say or refuse.
fn preflight(s: &mut Session, p: &Value) -> Result<Option<Item>> {
    // A value that isn't off, warn or block is the check's own refusal, as the export's.
    crate::cmd::preflight::Gate::read(ID, p)?;
    Ok(match crate::cmd::preflight::gate(s, ID, p) {
        Ok(warning) => warning.map(|w| Item::new("preflight", Severity::Warning, w)),
        Err(e) => Some(Item::new("preflight", Severity::Error, message_of(&e))),
    })
}

/// The result of a check.
fn answer(workflow: Workflow, inferred: bool, made: Option<Made>, mut items: Vec<Item>) -> Value {
    items.sort_by_key(|i| i.severity);
    let ready = !items.iter().any(|i| i.severity == Severity::Error);
    let items: Value = items.into_iter().map(Item::value).collect();
    let mut out = json!({"workflow": workflow.id(), "inferred": inferred, "ready": ready, "items": items});
    if let Some(made) = made {
        out["estimate"] = json!({"bytes": made.bytes, "pages": made.pages});
    }
    out
}

/// An error's text without the command it names.
fn message_of(e: &crate::EngineError) -> String {
    match e {
        crate::EngineError::BadParams { msg, .. } => msg.clone(),
        e => e.to_string(),
    }
}

/// An item for each thing the export refuses in `p`. Options that only go wrong with others, or because this computer lacks
/// what they name, are taken out of `p`, so that the rest can be checked.
fn refused(s: &Session, doc: &Document, p: &mut Value) -> Vec<Item> {
    let mut items = Vec::new();
    let missing = p.as_object().map(|m| super::presets::missing(s, m)).unwrap_or_default();
    for (object, key, name) in missing {
        // The flattener's own refusal says it. Only PDF/X has an output intent.
        let idle = key == "outputIntent" && !super::pdf_rules::state(ID, p).is_ok_and(|state| state.standard.is_pdfx());
        let Some(object) = object.filter(|_| !idle) else { continue };
        let text = format!("The color profile {name} isn't installed here, so the export is refused.");
        items.push(Item::new("output.profile", Severity::Error, text));
        remove(p, &format!("{object}.{key}"));
    }
    // What the state can't be read of is refused with the options below.
    if let Ok(mut state) = super::pdf_rules::state(ID, p) {
        if let Err(reason) = state.standard.check_version(state.version) {
            items.push(Item::new("standard.issues", Severity::Error, reason));
            remove(p, "compatibility");
            state.version = state.standard.default_version();
        }
        for rule in super::pdf_rules::unavailable(&state) {
            if rule.refusal.is_some() && super::pdf_rules::asked(p, &rule) {
                items.push(Item::new("standard.issues", Severity::Error, rule.reason));
                remove(p, rule.key);
            }
        }
    }
    for (id, refusal) in super::pdf::REFUSALS {
        let Err(e) = refusal(s, doc, p) else { continue };
        let text = message_of(&e);
        // Options that can't be read are what the size of the pages is refused for too.
        if !items.iter().any(|i: &Item| i.message == text) {
            items.push(Item::new(id, Severity::Error, text));
        }
        if id == "output.flattener" {
            remove(p, "flatten");
        }
    }
    items
}

/// Takes the option `key`, dotted inside an object, out of `p`.
fn remove(p: &mut Value, key: &str) {
    let (within, key) = match key.split_once('.') {
        Some((object, key)) => (p.get_mut(object), key),
        None => (Some(p), key),
    };
    if let Some(o) = within.and_then(Value::as_object_mut) {
        o.remove(key);
    }
}

/// An item for each option of `p` that has no effect with the standard, version and conversion chosen.
fn without_effect(p: &Value) -> Vec<Item> {
    let rules = super::pdf_rules::state(ID, p).map(|state| super::pdf_rules::unavailable(&state)).unwrap_or_default();
    let idle = rules.into_iter().filter(|rule| rule.refusal.is_none() && super::pdf_rules::asked(p, rule));
    idle.map(|rule| Item::new("standard.issues", Severity::Info, rule.reason)).collect()
}

/// The images whose files changed since they were placed, and how many are still being compared.
/// Embedded images follow no file.
fn changed_links(s: &mut Session, images: &[PlacedImage]) -> Result<Vec<Item>> {
    let ids: BTreeSet<AssetId> = images.iter().map(|i| i.asset).collect();
    let (changed, checking) = crate::cmd::links::changed_among(s, &ids)?;
    let doc = &s.doc()?.doc;
    let page = images.iter().find(|i| changed.contains(&i.asset)).map(|i| missing_links::place(doc, i.place).1);
    let mut items = Vec::new();
    if !changed.is_empty() {
        let text = counted(changed.len(), "{n} linked image changed after it was placed.", "{n} linked images changed after they were placed.");
        let params = json!({"assets": changed.iter().map(|id| id.0).collect::<Vec<_>>()});
        items.push(Item::new("links.modified", Severity::Warning, text).count(changed.len()).page(page).runs("Update Links", "links.update", params));
    }
    if checking > 0 {
        let text = counted(checking, "{n} linked image is still being checked.", "{n} linked images are still being checked.");
        items.push(Item::new("links.checking", Severity::Info, text).count(checking));
    }
    Ok(items)
}

impl Checked<'_> {
    fn missing_links(&self) -> Option<Item> {
        let missing = self.missing;
        let count = missing_links::images(missing);
        let text = counted(
            count,
            "{n} linked image is missing. The file will use its preview or leave it out.",
            "{n} linked images are missing. The file will use their previews or leave them out.",
        );
        let page = missing.first()?.page().to_owned();
        let item = Item::new("links.missing", Severity::Error, text).count(count).page(Some(page));
        Some(item.runs("Find Missing Links…", "links.findMissingDialog", json!({})))
    }

    fn bleed(&self) -> Option<Item> {
        // A bleed of the export's own doesn't need the document's.
        if self.opts.bleed_override.is_some() {
            return None;
        }
        if self.doc.settings.bleed.iter().any(|b| *b > 0.0) || !(self.opts.bleed || self.opts.marks.bleed) {
            return None;
        }
        let text = if self.opts.marks.bleed {
            "Bleed marks are on but the document has no bleed."
        } else {
            "The document's bleed is included but the document has none."
        };
        Some(Item::new("bleed.none", Severity::Warning, text).runs("Document Setup…", "layout.documentSetup", Value::Null))
    }

    fn screen(&self) -> Result<Vec<Item>> {
        let mut items = Vec::new();
        items.extend(self.resolution());
        let contents = designcraft_pdf::export_contents(self.doc, self.cache, self.opts, self.stop).map_err(super::pdf_job::failure)?;
        items.push(match (contents.bookmarks, self.opts.bookmarks) {
            (0, _) => Item::new("bookmarks", Severity::Info, "The file will have no bookmarks: the exported pages have none."),
            (n, false) => Item::new("bookmarks", Severity::Warning, "The document has bookmarks but they are off.").count(n),
            (n, true) => {
                Item::new("bookmarks", Severity::Info, counted(n, "{n} bookmark will be written.", "{n} bookmarks will be written.")).count(n)
            }
        });
        items.push(match (contents.hyperlinks, contents.button_links, self.opts.hyperlinks) {
            // The writer leaves out every link, those of buttons too.
            (n, buttons, wanted) if self.opts.standard.is_pdfx() && n.saturating_add(buttons) > 0 => {
                let text = "The document has links but PDF/X files can't have them.";
                // Turned off, their absence is what was asked for.
                let severity = if wanted { Severity::Warning } else { Severity::Info };
                Item::new("hyperlinks", severity, text).count(n.saturating_add(buttons))
            }
            (n, _, false) if n > 0 => Item::new("hyperlinks", Severity::Warning, "The document has hyperlinks but they are off.").count(n),
            (n, buttons, _) => {
                let n = n.saturating_add(buttons);
                let text = if n == 0 {
                    "The file will have no links: the exported pages have none.".to_owned()
                } else {
                    counted(n, "{n} link will be written.", "{n} links will be written.")
                };
                Item::new("hyperlinks", Severity::Info, text).count(n)
            }
        });
        let security = &self.job.security;
        let set = [(&security.open_password, "Open password: set"), (&security.permissions_password, "Permissions password: set")];
        let set: Vec<&str> = set.into_iter().filter(|(password, _)| !password.is_empty()).map(|(_, text)| text).collect();
        items.push(Item::new("security", Severity::Info, if set.is_empty() { "No password is set.".to_owned() } else { set.join(". ") }));
        let spots = designcraft_pdf::spot_inks(self.doc, self.cache, self.opts, self.stop).map_err(super::pdf_job::failure)?.len();
        if spots > 0 {
            let text = counted(spots, "{n} spot color stays a spot color.", "{n} spot colors stay spot colors.");
            items.push(Item::new("spots", Severity::Info, text).count(spots).runs("Ink Manager…", "app.inkManager", json!({})));
        }
        Ok(items)
    }

    /// Images the file keeps at more than a screen shows. Colour or gray isn't known without
    /// reading the files, so an image goes by the class that keeps more of it.
    fn resolution(&self) -> Option<Item> {
        // An image goes in once, at the resolution of its widest placement.
        let mut widths: HashMap<AssetId, f64> = HashMap::new();
        for image in self.images {
            let width = widths.entry(image.asset).or_default();
            *width = width.max(image.size.0);
        }
        let c = &self.opts.compression;
        let keeps = |ppi: f64| {
            [&c.color, &c.gray]
                .into_iter()
                .filter(|class| class.downsample == Downsample::None || class.ppi > SCREEN_PPI)
                .map(|class| if class.downsample != Downsample::None && ppi > class.above_ppi { class.ppi } else { ppi })
                .fold(0.0, f64::max)
        };
        let above: Vec<f64> = widths
            .into_iter()
            .filter(|(_, width)| *width > 0.0)
            .filter_map(|(id, width)| {
                let a = self.doc.assets.get(&id).filter(|a| a.mime != "application/pdf" && a.mime != "image/svg+xml")?;
                // A missing image goes in as its preview, or not at all.
                let missing = self.missing.iter().find(|m| m.asset() == id);
                let pixels = missing.map_or(a.pixels, missing_links::MissingLink::pixels)?;
                Some(keeps(f64::from(pixels.0) * 72.0 / width))
            })
            .filter(|ppi| ppi.round() > SCREEN_PPI)
            .collect();
        let most = above.iter().copied().fold(0.0, f64::max);
        let text = format!("Images keep up to {most:.0} ppi; {SCREEN_PPI:.0} is enough for a screen.");
        let screen = super::pdf_preset(super::presets::SCREEN)?.0;
        let options = json!({"compression": screen.get("compression"), "output": screen.get("output")});
        (!above.is_empty()).then(|| {
            let item = Item::new("images.ppi", Severity::Warning, text).count(above.len());
            item.sets(&format!("Use {}", super::presets::SCREEN), options)
        })
    }

    fn review(&self) -> Vec<Item> {
        let mut items = Vec::new();
        let security = &self.job.security;
        // Only a permissions password applies them.
        if !security.permissions_password.is_empty() && !matches!(security.changes, Changes::Comments | Changes::Any) {
            let text = "Commenting is not allowed by the permissions. Reviewers can't add comments.";
            items.push(Item::new("comments.blocked", Severity::Warning, text));
        }
        items.extend(self.page_match());
        items
    }

    /// What comments from this file need to find their pages again.
    fn page_match(&self) -> Option<Item> {
        let d = self.doc;
        let pages: Vec<usize> = self.opts.pages.clone().unwrap_or_else(|| (0..d.page_count()).collect());
        let wide = |p: &usize| d.page_loc(*p).and_then(|(si, _)| d.spreads.get(si)).is_some_and(|sp| sp.pages.len() > 1);
        if self.opts.spreads && pages.iter().any(wide) {
            let text = "Spreads make each PDF page two layout pages; comments can't be matched.";
            return Some(Item::new("pages.offset", Severity::Warning, text));
        }
        let (first, last) = (pages.first()?, pages.last()?);
        if !pages.windows(2).all(|w| matches!(w, [a, b] if a.checked_add(1) == Some(*b))) {
            let text = "The exported pages don't follow one another; comments after a gap can't be matched.";
            return Some(Item::new("pages.offset", Severity::Warning, text));
        }
        let (a, b) = (first.saturating_add(1), last.saturating_add(1));
        let exported = if a == b { format!("Page {a} is exported.") } else { format!("Pages {a} to {b} are exported.") };
        let text = format!("{exported} Set the first PDF page to {a} when importing comments.");
        (a > 1).then(|| Item::new("pages.offset", Severity::Info, text))
    }

    /// Placed PDFs newer than the version of the file, for which the export is refused. Each is read, as its version is in
    /// it. One that shows only where the export may draw a picture instead is a warning.
    fn newer_files(&self, s: &Session) -> Result<Vec<Item>> {
        // What is wrong with the options is said already.
        let ignore = super::ignore_spread_overrides(ID, self.params).unwrap_or(false);
        let preset = crate::flattener::resolve_preset(s, ID, self.params.get("flatten")).unwrap_or(None);
        let job = crate::flattener::job(self.doc, preset.as_ref().map(|r| &r.settings), ignore).job;
        // Exports that blend in RGB make pictures of the transparent areas of a flattened spread.
        let in_rgb = !job.is_empty() && !designcraft_pdf::print_color(self.doc, self.opts);
        let transparent = |sp: &designcraft_doc::Spread| sp.items.iter().any(|it| it.involves_transparency());
        let on_parents = in_rgb && self.doc.parents.iter().any(|sp| transparent(sp));
        let pictured = |place: Place| match place {
            Place::Page(p) => self.doc.page_loc(p).is_some_and(|(si, _)| {
                in_rgb && job.settings(si).is_some() && (on_parents || self.doc.spreads.get(si).is_some_and(|sp| transparent(sp)))
            }),
            Place::Parent(_) => in_rgb && (on_parents || self.doc.spreads.iter().any(|sp| transparent(sp))),
        };
        let mut embedded: BTreeMap<AssetId, bool> = BTreeMap::new();
        for image in self.images {
            *embedded.entry(image.asset).or_default() |= image.embedded && !pictured(image.place);
        }
        let mut items = Vec::new();
        for (id, embedded) in embedded {
            if (self.stop)() {
                return Err(super::pdf_job::failure(designcraft_pdf::PdfError::Cancelled));
            }
            let Some(a) = self.doc.assets.get(&id).filter(|a| a.mime == "application/pdf") else { continue };
            let Some(file) = a.output_bytes().ok().filter(|file| !file.proxied) else { continue };
            let Some(version) = designcraft_pdf::too_new(&file.bytes, self.opts) else { continue };
            let written = self.opts.version().id();
            let text = format!("{} is {version} and the file is to be PDF {written}: ", a.name);
            let then = if embedded { "the export is refused." } else { "the export is refused unless a picture is made of it." };
            let severity = if embedded { Severity::Error } else { Severity::Warning };
            items.push(Item::new("placed.version", severity, format!("{text}{then} Save it as PDF {written} or older and place it again.")));
        }
        Ok(items)
    }

    /// An item for each thing that keeps the file an estimate made from meeting its standard: errors when the export is to be
    /// cancelled for it.
    fn missed_standard(&self, issues: &[String]) -> Vec<Item> {
        let severity = if self.job.on_failure == OnStandardFailure::Cancel { Severity::Error } else { Severity::Warning };
        let label = self.opts.standard.label();
        let mut items: Vec<Item> =
            issues.iter().take(MAX_ISSUES).map(|issue| Item::new("standard.issues", severity, format!("{label}: {issue}"))).collect();
        let more = issues.len().saturating_sub(MAX_ISSUES);
        if more > 0 {
            items.push(Item::new("standard.issues", severity, format!("{label}: {}.", counted(more, "{n} more problem", "{n} more problems"))));
        }
        items
    }

    /// The file, or files, the export would write, made in memory.
    fn estimate(&self, s: &Session) -> Result<Made> {
        let flatten = crate::flattener::resolve_preset(s, ID, self.params.get("flatten"))?;
        let params = with_param(&with_param(self.params, "dryRun", json!(true)), "onStandardFailure", json!("warn"));
        // The document as it is: the run applies the layer and object choices itself.
        let source = Source { doc: &s.doc()?.doc, cache: self.cache, flatten: flatten.as_ref() };
        let r = super::pdf_job::run(&source, &params, &mut |_| {}, self.stop)?;
        let number = |key: &str| r[key].as_u64().and_then(|n| usize::try_from(n).ok()).unwrap_or(0);
        let standard_issues = r["standardIssues"].as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_owned).collect();
        Ok(Made { bytes: number("bytes"), pages: number("pages"), standard_issues })
    }
}
