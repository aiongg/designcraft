//! `file.exportCheck`: what to fix or know before an export, for the use its options fit: print, a
//! screen, or a review. It reads the document and writes nothing, and it stops no export.

use std::collections::{BTreeSet, HashMap};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};

use designcraft_doc::presets::same_name;
use designcraft_doc::{AssetId, Document, OutputKind};
use designcraft_pdf::{Changes, Downsample, ImageCompression, PdfOptions, PlacedImage, Standard};

use super::pdf::document_options;
use super::pdf_job::Source;
use super::pdf_options::PdfJob;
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

/// How much an item matters, the worst first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Severity {
    /// The export is refused, or its file isn't fit for the use.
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
}

/// `file.exportCheck` on a thread of its own, on the document as it is now: linked files can be on a slow
/// share, and `estimate` makes the whole file. Dropped, it stops an estimate before its next page.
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

    /// Stops an estimate before its next page. The check still ends with a result.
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

/// [`check`], whose estimate stops when `stop` says so.
fn check_with(s: &mut Session, p: &Value, stop: &dyn Fn() -> bool) -> Result<Value> {
    let asked = Workflow::param(p)?;
    let estimate = crate::cmd::print::bool_opt(ID, p, "estimate", false)?;
    let mut given = p.clone();
    if let Some(o) = given.as_object_mut() {
        for key in ["workflow", "estimate", "path", "background", "dryRun", "onStandardFailure"] {
            o.remove(key);
        }
    }
    let st = s.doc()?;
    let doc = Arc::clone(&st.doc);
    let cache = Arc::clone(&s.cache);
    let resolved = super::effective_params_with(Stored::Document(s, &doc), ID, OutputKind::PdfExport, &given)?;
    let mut params = resolved.params;

    let mut items = refused(s, &mut params)?;
    let (mut opts, _) = document_options(&doc, &params)?;
    let job = PdfJob::parse(ID, &params)?;
    let workflow = asked.unwrap_or_else(|| Workflow::of(&opts, resolved.preset.as_ref().map(|p| p.name.as_str())));
    let prepared = super::include::prepare(&doc, &job.include, &mut opts);
    let images = designcraft_pdf::placed_images(&prepared, &cache, &opts).map_err(super::pdf_job::failure)?;
    let checked = Checked { doc: &prepared, cache: &cache, params: &params, opts: &opts, job: &job, images: &images };

    if let Err(e) = super::page_limit(ID, &prepared, &params) {
        items.push(Item::new("pages.size", Severity::Error, message_of(&e)));
    }
    items.extend(checked.missing_links());
    items.extend(job.warnings().into_iter().map(|w| Item::new("security", Severity::Warning, w)));
    match workflow {
        Workflow::Print => {
            items.extend(changed_links(s, &images)?);
            items.extend(checked.bleed());
            items.extend(without_effect(&params)?);
            // An item `preflight`, its counts of errors and warnings on the exported pages, belongs here
            // once output can run a preflight profile.
        }
        Workflow::Screen => items.extend(checked.screen()?),
        Workflow::Review => items.extend(checked.review()),
    }

    let mut out = json!({"workflow": workflow.id(), "inferred": asked.is_none()});
    if estimate {
        let refused = items.iter().any(|i| i.severity == Severity::Error && i.id != "links.missing");
        let estimated = (!refused).then(|| checked.estimate(s, stop));
        match estimated {
            Some(Ok((bytes, pages))) => {
                out["estimate"] = json!({"bytes": bytes, "pages": pages});
                let text = format!("Estimated size: about {} for {}.", size(bytes), counted(pages, "{n} page", "{n} pages"));
                items.push(Item::new("size.estimate", Severity::Info, text).count(pages));
            }
            Some(Err(e)) => {
                items.push(Item::new("size.estimate", Severity::Error, format!("The size can't be estimated: {}", message_of(&e))));
            }
            None => items.push(Item::new("size.estimate", Severity::Info, "The size can't be estimated until the errors are fixed.")),
        }
    }
    items.sort_by_key(|i| i.severity);
    out["ready"] = json!(!items.iter().any(|i| i.severity == Severity::Error));
    out["items"] = items.into_iter().map(Item::value).collect();
    Ok(out)
}

/// An error's text without the command it names.
fn message_of(e: &crate::EngineError) -> String {
    match e {
        crate::EngineError::BadParams { msg, .. } => msg.clone(),
        e => e.to_string(),
    }
}

/// An item for each option of `p` the export refuses because of another, or because this computer
/// lacks what it names. They are taken out of `p`, so that the rest can be checked.
fn refused(s: &Session, p: &mut Value) -> Result<Vec<Item>> {
    let mut items = Vec::new();
    let missing = p.as_object().map(|m| super::presets::missing(s, m)).unwrap_or_default();
    for (object, key, name) in missing {
        let pdfx = super::pdf_rules::state(ID, p)?.standard.is_pdfx();
        let (id, text) = match (object, key) {
            // Only PDF/X has an output intent.
            (Some(_), "outputIntent") if !pdfx => continue,
            (Some(_), _) => ("output.profile", format!("The color profile {name} isn't installed here, so the export is refused.")),
            (None, _) => ("output.flattener", format!("The flattener preset {name} isn't saved here, so the export is refused.")),
        };
        items.push(Item::new(id, Severity::Error, text));
        remove(p, &object.map_or_else(|| key.to_owned(), |object| format!("{object}.{key}")));
    }
    let mut state = super::pdf_rules::state(ID, p)?;
    if let Err(reason) = state.standard.check_version(state.version) {
        items.push(Item::new("standard.issues", Severity::Error, reason));
        remove(p, "compatibility");
        state = super::pdf_rules::state(ID, p)?;
    }
    for rule in super::pdf_rules::unavailable(&state) {
        if rule.refusal.is_some() && super::pdf_rules::asked(p, &rule) {
            items.push(Item::new("standard.issues", Severity::Error, rule.reason));
            remove(p, rule.key);
        }
    }
    Ok(items)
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
fn without_effect(p: &Value) -> Result<Vec<Item>> {
    let rules = super::pdf_rules::unavailable(&super::pdf_rules::state(ID, p)?);
    let idle = rules.into_iter().filter(|rule| rule.refusal.is_none() && super::pdf_rules::asked(p, rule));
    Ok(idle.map(|rule| Item::new("standard.issues", Severity::Info, rule.reason)).collect())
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
        let missing = missing_links::among(self.doc, self.images, &Default::default());
        let count = missing_links::images(&missing);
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
        let contents = designcraft_pdf::export_contents(self.doc, self.cache, self.opts).map_err(super::pdf_job::failure)?;
        items.push(match (contents.bookmarks, self.opts.bookmarks) {
            (0, _) => Item::new("bookmarks", Severity::Info, "The file will have no bookmarks: the exported pages have none."),
            (n, false) => Item::new("bookmarks", Severity::Warning, "The document has bookmarks but they are off.").count(n),
            (n, true) => {
                Item::new("bookmarks", Severity::Info, counted(n, "{n} bookmark will be written.", "{n} bookmarks will be written.")).count(n)
            }
        });
        items.push(match (contents.hyperlinks, contents.button_links, self.opts.hyperlinks) {
            // The writer leaves out every link, those of buttons too.
            (n, buttons, _) if self.opts.standard.is_pdfx() && n.saturating_add(buttons) > 0 => {
                let text = "The document has links but PDF/X files can't have them.";
                Item::new("hyperlinks", Severity::Warning, text).count(n.saturating_add(buttons))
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
        let spots = designcraft_pdf::spot_inks(self.doc, self.cache, self.opts).map_err(super::pdf_job::failure)?.len();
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
                Some(keeps(f64::from(a.pixels?.0) * 72.0 / width))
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

    /// The size and page count of the file, or files, the export would write, made in memory.
    fn estimate(&self, s: &Session, stop: &dyn Fn() -> bool) -> Result<(usize, usize)> {
        let flatten = crate::flattener::resolve_preset(s, ID, self.params.get("flatten"))?;
        let params = with_param(&with_param(self.params, "dryRun", json!(true)), "onStandardFailure", json!("warn"));
        // The document as it is: the run applies the layer and object choices itself.
        let source = Source { doc: &s.doc()?.doc, cache: self.cache, flatten: flatten.as_ref() };
        let r = super::pdf_job::run(&source, &params, &mut |_| {}, stop)?;
        let number = |key: &str| r[key].as_u64().and_then(|n| usize::try_from(n).ok()).unwrap_or(0);
        Ok((number("bytes"), number("pages")))
    }
}
