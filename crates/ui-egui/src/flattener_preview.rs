//! What Flattener Preview knows: for each document spread, what flattening would do to it, worked out
//! in the background and kept until the document or the preview's settings change.
//!
//! [`tick`] runs once a frame. It takes finished spreads from the job, and with Auto Refresh starts a
//! job when a spread in view is out of date and nothing has changed for [`IDLE_MS`]. An old result
//! stays, marked out of date, until a newer one replaces it. Where there are no threads (in a
//! browser) the job works out one spread a frame.

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use designcraft_compose::Cache;
use designcraft_doc::{Document, FlattenerSettings, ItemId, SpreadId, SpreadRef};
use designcraft_engine::flattener::{self, AffectedItem, PreviewedSpread, RasterReason, RegionKind};
use designcraft_geom::Rect;
use serde_json::json;

use crate::DesignApp;
use crate::i18n::tr;
use crate::state::FlattenerHighlight as H;

/// How long the document must stay as it is before Auto Refresh works out its spreads again.
pub(crate) const IDLE_MS: f64 = 750.0;

/// The panel's preset choice for no preset at all. In brackets, which no user preset's name can have.
pub(crate) const NO_PRESET: &str = "[None]";

/// The preset the preview flattens with.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Choice {
    /// Its name as shown.
    pub name: String,
    /// `None`: no preset, transparency stays live.
    pub settings: Option<FlattenerSettings>,
    /// It is the one Export PDF uses.
    pub follows_export: bool,
    /// The chosen preset that no longer exists, whose place the one of Export PDF takes.
    pub missing: Option<String>,
}

/// The panel's choice; without one, the preset Export PDF uses, else the default flattener preset,
/// else Medium Resolution. An export that can't keep transparency (PDF/X-1a, PDF/X-3, PDF 1.3) uses High
/// Resolution without one.
pub(crate) fn choice(app: &DesignApp) -> Choice {
    let lang = app.ui.language.as_str();
    let stored = app.ui.flattener_preset.as_str();
    if stored == NO_PRESET {
        return Choice { name: tr(lang, "None").to_owned(), settings: None, follows_export: false, missing: None };
    }
    let resolve = |value: &str| flattener::resolve(&app.session, "view.flattenerPreview", Some(&json!(value))).ok().flatten();
    let caption = |name: &str| crate::flattener_choice::caption(lang, name);
    if let Some((name, settings)) = Some(stored).filter(|s| !s.is_empty()).and_then(resolve) {
        return Choice { name: caption(&name), settings: Some(settings), follows_export: false, missing: None };
    }
    let pdf = &app.ui.pdf_export;
    let always = if crate::flattener_choice::always_flattens(&pdf.standard, &pdf.compatibility) { "high" } else { "" };
    let export = [crate::flattener_choice::export_value(app), always.to_owned(), crate::flattener_choice::default_value(app), "medium".to_owned()];
    let (name, settings) = export.iter().filter(|v| !v.is_empty()).find_map(|v| resolve(v)).unwrap_or_default();
    Choice { name: caption(&name), settings: Some(settings), follows_export: true, missing: (!stored.is_empty()).then(|| stored.to_owned()) }
}

/// Everything outside the document that a result depends on.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Basis {
    settings: Option<FlattenerSettings>,
    ignore_overrides: bool,
}

/// A document and the state of it.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Mark {
    owner: Owner,
    revision: u64,
    basis: Basis,
}

/// A document's uid and identity epoch.
type Owner = (u64, u64);

/// What is known of one spread.
#[derive(Default)]
struct Entry {
    /// The last result and what it was worked out from.
    shown: Option<(Mark, Arc<PreviewedSpread>)>,
    /// The last failure: that state isn't tried again on its own.
    failed: Option<(Mark, String)>,
}

/// A refresh under way.
struct Job {
    token: u64,
    mark: Mark,
    done: usize,
    total: usize,
    cancel: Arc<AtomicBool>,
    /// It was asked for, not started by Auto Refresh: its end is always said.
    asked: bool,
    failed: Option<String>,
}

/// The spreads of one job, for whoever works them out.
struct Work {
    token: u64,
    doc: Arc<Document>,
    cache: Arc<Cache>,
    basis: Basis,
    spreads: VecDeque<(SpreadId, usize)>,
    cancel: Arc<AtomicBool>,
}

struct Found {
    token: u64,
    spread: SpreadId,
    /// `None` when the job was cancelled.
    result: Option<Result<PreviewedSpread, String>>,
}

#[derive(Default)]
pub(crate) struct State {
    entries: HashMap<Owner, HashMap<SpreadId, Entry>>,
    job: Option<Job>,
    /// The job's spreads where no thread works them out.
    work: Option<Work>,
    #[cfg(not(target_arch = "wasm32"))]
    worker: Option<worker::Worker>,
    tokens: u64,
    /// The state last seen and when it was new, in [`crate::now_ms`]'s time.
    seen: Option<(Mark, f64)>,
    /// A cancelled job isn't started again before the next change.
    paused: bool,
    /// What was said last, and what the next pass is to say through the live region.
    said: Option<String>,
    to_say: Option<String>,
    said_stale: bool,
    rows: Option<(RowsKey, Arc<Rows>)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Status {
    Current,
    OutOfDate,
    Refreshing,
}

impl Status {
    pub(crate) fn id(self) -> &'static str {
        match self {
            Self::Current => "current",
            Self::OutOfDate => "outOfDate",
            Self::Refreshing => "refreshing",
        }
    }
}

/// What is shown of a spread.
pub(crate) struct Shown {
    pub preview: Arc<PreviewedSpread>,
    /// The document or the settings changed since.
    pub stale: bool,
}

/// What highlight `mode` marks on a spread, in spread coordinates, and how many regions or
/// different objects that is.
pub(crate) fn marked(mode: H, p: &PreviewedSpread) -> (Vec<Rect>, usize) {
    let f = &p.flattening;
    let regions = |complex: bool| {
        let rects: Vec<Rect> = f
            .regions
            .iter()
            .filter(|r| r.kind == RegionKind::Raster && (!complex || matches!(r.reason, Some(RasterReason::Balance | RasterReason::Degenerate))))
            .map(|r| r.rect)
            .collect();
        let n = rects.len();
        (rects, n)
    };
    if mode.is_regions() {
        return regions(mode == H::ComplexRegions);
    }
    let objects = marked_objects(mode, p);
    let different: HashSet<ItemId> = objects.iter().map(|(id, _)| *id).collect();
    (objects.into_iter().map(|(_, rect)| rect).collect(), different.len())
}

/// The objects highlight `mode` marks and what they paint: for the region modes, the objects drawn
/// into regions.
fn marked_objects(mode: H, p: &PreviewedSpread) -> Vec<(ItemId, Rect)> {
    let flag: fn(&AffectedItem) -> bool = match mode {
        H::None => return Vec::new(),
        H::Transparent => return p.transparent.clone(),
        H::Affected | H::Rasterized | H::ComplexRegions => |_| true,
        H::Graphics => |a| a.graphic,
        H::OutlinedStrokes => |a| a.outlined_strokes,
        H::OutlinedText => |a| a.outlined_text,
        H::RasterFill => |a| a.raster_fill,
        H::Eps => |a| a.eps,
    };
    let affected = p.flattening.affected.iter().filter(|a| flag(a)).map(|a| (a.id, a.rect));
    if mode.is_regions() {
        let (regions, _) = marked(mode, p);
        return affected.filter(|(_, rect)| regions.iter().any(|r| r.intersect(*rect).area() > 0.0)).collect();
    }
    affected.collect()
}

/// The rows of the panel's object list.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct Rows {
    /// Each object, its name, and whether it is on the spread itself (not on a parent).
    pub rows: Vec<(ItemId, String, bool)>,
    /// How many more there are.
    pub more: usize,
}

type RowsKey = (Mark, SpreadId, H, usize);

const MAX_ROWS: usize = 100;

fn mark(app: &DesignApp) -> Option<Mark> {
    let st = app.session.active()?;
    let basis = Basis { settings: choice(app).settings, ignore_overrides: app.ui.flattener_ignore_overrides };
    Some(Mark { owner: (st.uid, st.identity_epoch), revision: st.revision, basis })
}

/// The document spreads in view, the one nearest the view centre first.
fn wanted(app: &DesignApp) -> Vec<(SpreadId, usize)> {
    let Some(st) = app.session.active() else { return Vec::new() };
    let mut spreads: Vec<usize> = crate::canvas::spreads_in_view(app);
    if let Some(SpreadRef::Doc(si)) = crate::canvas::current_spread(app) {
        spreads.insert(0, si);
    }
    let mut seen = HashSet::new();
    spreads.retain(|si| seen.insert(*si));
    spreads.into_iter().filter_map(|si| Some((st.doc.spreads.get(si)?.id, si))).collect()
}

impl State {
    fn entry(&self, owner: Owner, spread: SpreadId) -> Option<&Entry> {
        self.entries.get(&owner)?.get(&spread)
    }

    fn is_current(&self, mark: &Mark, spread: SpreadId) -> bool {
        self.entry(mark.owner, spread).and_then(|e| e.shown.as_ref()).is_some_and(|(of, _)| of == mark)
    }

    /// Whether Auto Refresh has nothing to do for `spread`.
    fn is_settled(&self, mark: &Mark, spread: SpreadId) -> bool {
        self.is_current(mark, spread) || self.entry(mark.owner, spread).and_then(|e| e.failed.as_ref()).is_some_and(|(of, _)| of == mark)
    }

    pub(crate) fn is_refreshing(&self) -> bool {
        self.job.is_some()
    }

    /// How many spreads of the refresh under way are done, and of how many.
    pub(crate) fn progress(&self) -> Option<(usize, usize)> {
        self.job.as_ref().map(|j| (j.done, j.total))
    }

    fn stop(&mut self) {
        if let Some(job) = self.job.take() {
            job.cancel.store(true, Ordering::Relaxed);
        }
        self.work = None;
    }

    /// The highlight was turned on: the next frame needn't wait for the document to settle.
    pub(crate) fn wake(&mut self) {
        self.seen = None;
        self.paused = false;
    }

    fn say(&mut self, text: String) {
        self.to_say = Some(text.clone());
        self.said = Some(text);
    }

    pub(crate) fn take_announcement(&mut self) -> Option<String> {
        self.to_say.take()
    }
}

/// What is known of document spread `si`, current or not.
pub(crate) fn shown(app: &DesignApp, mark_now: Option<&Current>, si: usize) -> Option<Shown> {
    let id = app.session.active()?.doc.spreads.get(si)?.id;
    let now = &mark_now?.0;
    let (of, preview) = app.flattener_preview.entry(now.owner, id)?.shown.as_ref()?;
    Some(Shown { preview: Arc::clone(preview), stale: of != now })
}

/// The state [`shown`] compares results with, taken once for a frame's spreads.
pub(crate) struct Current(Mark);

pub(crate) fn current(app: &DesignApp) -> Option<Current> {
    mark(app).map(Current)
}

/// Why document spread `si` couldn't be worked out in the state it is in.
pub(crate) fn failure(app: &DesignApp, si: usize) -> Option<String> {
    let now = mark(app)?;
    let id = app.session.active()?.doc.spreads.get(si)?.id;
    app.flattener_preview.entry(now.owner, id)?.failed.as_ref().filter(|(of, _)| *of == now).map(|(_, e)| e.clone())
}

pub(crate) fn status(app: &DesignApp) -> Status {
    let state = &app.flattener_preview;
    if state.is_refreshing() {
        return Status::Refreshing;
    }
    let current = mark(app).is_some_and(|now| wanted(app).iter().all(|(id, _)| state.is_current(&now, *id)));
    if current { Status::Current } else { Status::OutOfDate }
}

/// Works out the spreads in view again, in place of a refresh under way.
pub(crate) fn refresh(app: &mut DesignApp) -> Result<(), String> {
    if app.ui.flattener_highlight == H::None {
        return Err("choose a highlight first".into());
    }
    start(app, true)
}

/// Stops the refresh under way; the spreads already done keep their results. False without one.
pub(crate) fn cancel(app: &mut DesignApp) -> bool {
    let state = &mut app.flattener_preview;
    if state.job.is_none() {
        return false;
    }
    state.stop();
    state.paused = true;
    state.say(tr(&app.ui.language, "Flattener preview canceled").to_owned());
    true
}

fn start(app: &mut DesignApp, asked: bool) -> Result<(), String> {
    let mark = mark(app).ok_or("no document open")?;
    let mut spreads = wanted(app);
    if !asked {
        spreads.retain(|(id, _)| !app.flattener_preview.is_settled(&mark, *id));
    }
    let Some(st) = app.session.active().filter(|_| !spreads.is_empty()) else { return Err("no document spread is in view".into()) };
    let (doc, cache) = (Arc::clone(&st.doc), Arc::clone(&app.session.cache));
    let state = &mut app.flattener_preview;
    state.stop();
    state.paused = false;
    state.tokens = state.tokens.wrapping_add(1);
    let cancel = Arc::new(AtomicBool::new(false));
    state.job = Some(Job { token: state.tokens, mark, done: 0, total: spreads.len(), cancel: Arc::clone(&cancel), asked, failed: None });
    state.work = Some(Work { token: state.tokens, doc, cache, basis: mark.basis, spreads: spreads.into(), cancel });
    Ok(())
}

/// Works out the next spread of `work`; `None` when none is left.
fn step(work: &mut Work, cache: &Cache) -> Option<Found> {
    let (spread, si) = work.spreads.pop_front()?;
    let run = || flattener::preview(&work.doc, cache, si, work.basis.settings.as_ref(), work.basis.ignore_overrides, &work.cancel);
    // A crash on one spread must not end the previews of the others.
    let result = match std::panic::catch_unwind(std::panic::AssertUnwindSafe(run)) {
        Ok(result) => result.map_err(|e| e.to_string()).transpose(),
        Err(_) => Some(Err("this spread can't be previewed".into())),
    };
    Some(Found { token: work.token, spread, result })
}

/// Whether a thread works the spreads out: not in a browser, nor in tests, nor with
/// `DESIGNCRAFT_SYNC_RENDER` set.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn background() -> bool {
    !cfg!(test) && std::env::var_os("DESIGNCRAFT_SYNC_RENDER").is_none()
}

#[cfg(not(target_arch = "wasm32"))]
mod worker {
    use std::sync::Arc;
    use std::sync::mpsc::{Receiver, Sender, channel};

    use designcraft_compose::Cache;

    use super::{Found, Work, step};

    /// One thread, so a cancelled job ends before the next starts.
    pub(super) struct Worker {
        pub jobs: Sender<Work>,
        pub found: Receiver<Found>,
    }

    impl Worker {
        pub(super) fn spawn(ctx: egui::Context) -> Option<Self> {
            let (jobs, waiting) = channel::<Work>();
            let (tx, found) = channel::<Found>();
            std::thread::Builder::new()
                .name("designcraft-flattener".into())
                .spawn(move || {
                    while let Ok(mut work) = waiting.recv() {
                        // Compositions the window hasn't made stay here: it draws with its own.
                        let cache = Cache::over(Arc::clone(&work.cache));
                        while let Some(found) = step(&mut work, &cache) {
                            let cancelled = found.result.is_none();
                            if tx.send(found).is_err() {
                                return;
                            }
                            ctx.request_repaint();
                            if cancelled {
                                break;
                            }
                        }
                    }
                })
                .ok()?;
            Some(Self { jobs, found })
        }
    }
}

/// The next results of the job under way, asking for another frame while more are to come.
fn collect(state: &mut State, ctx: &egui::Context) -> Vec<Found> {
    #[cfg(not(target_arch = "wasm32"))]
    if background() {
        if state.worker.is_none() && state.work.is_some() {
            state.worker = worker::Worker::spawn(ctx.clone());
        }
        if let Some(worker) = &state.worker {
            if let Some(work) = state.work.take()
                && let Err(unsent) = worker.jobs.send(work)
            {
                // The thread is gone: the next frame starts another.
                state.work = Some(unsent.0);
                state.worker = None;
                ctx.request_repaint();
                return Vec::new();
            }
            return worker.found.try_iter().collect();
        }
        // No thread could be started: work here instead, a spread a frame.
    }
    let Some(work) = &mut state.work else { return Vec::new() };
    let cache = Arc::clone(&work.cache);
    let found = step(work, &cache);
    ctx.request_repaint();
    found.into_iter().collect()
}

/// Once a frame, whether or not the panel shows.
pub(crate) fn tick(app: &mut DesignApp, ctx: &egui::Context) {
    if app.ui.flattener_highlight == H::None {
        app.flattener_preview.stop();
        return;
    }
    let live: HashSet<Owner> = app.session.documents().iter().map(|st| (st.uid, st.identity_epoch)).collect();
    app.flattener_preview.entries.retain(|of, _| live.contains(of));
    let Some(now) = mark(app) else {
        app.flattener_preview.stop();
        return;
    };
    if app.flattener_preview.job.as_ref().is_some_and(|j| j.mark.owner != now.owner) {
        app.flattener_preview.stop();
    }
    take_results(app, ctx);

    let at = crate::now_ms();
    let state = &mut app.flattener_preview;
    match &state.seen {
        Some((seen, _)) if *seen == now => {}
        seen => {
            let since = if seen.is_some() { at } else { f64::NEG_INFINITY };
            state.seen = Some((now, since));
            state.paused = false;
            // Inserting or moving pages makes new spreads of old ones.
            if let (Some(entries), Some(st)) = (state.entries.get_mut(&now.owner), app.session.active()) {
                let ids: HashSet<SpreadId> = st.doc.spreads.iter().map(|sp| sp.id).collect();
                entries.retain(|id, _| ids.contains(id));
            }
        }
    }
    let since = state.seen.map_or(at, |(_, since)| since);
    let stale = wanted(app).iter().any(|(id, _)| !app.flattener_preview.is_settled(&now, *id));
    let state = &mut app.flattener_preview;
    if !stale {
        state.said_stale = false;
        return;
    }
    if state.job.as_ref().is_some_and(|j| j.mark == now) {
        return;
    }
    if !app.ui.flattener_auto_refresh || state.paused {
        if state.job.is_none() && !std::mem::replace(&mut state.said_stale, true) {
            state.say(tr(&app.ui.language, "Flattener preview is out of date").to_owned());
        }
        return;
    }
    // A gesture's end repaints the window, which comes back here.
    let busy = ctx.input(|i| i.pointer.any_down()) || app.session.active().is_some_and(|st| st.interaction.is_some());
    if busy {
        return;
    }
    let left = IDLE_MS - (at - since);
    if left > 0.0 {
        ctx.request_repaint_after(std::time::Duration::from_secs_f64(left / 1000.0));
    } else if start(app, false).is_ok() {
        ctx.request_repaint();
    }
}

/// Files the results that have come in and ends the job with its last one.
fn take_results(app: &mut DesignApp, ctx: &egui::Context) {
    let state = &mut app.flattener_preview;
    for found in collect(state, ctx) {
        let Some(job) = state.job.as_mut().filter(|j| j.token == found.token) else { continue };
        let Some(result) = found.result else { continue };
        let entry = state.entries.entry(job.mark.owner).or_default().entry(found.spread).or_default();
        match result {
            Ok(preview) => {
                entry.shown = Some((job.mark, Arc::new(preview)));
                entry.failed = None;
            }
            Err(e) => {
                job.failed.get_or_insert_with(|| e.clone());
                entry.failed = Some((job.mark, e));
            }
        }
        job.done = job.done.saturating_add(1);
        ctx.request_repaint();
    }
    if state.job.as_ref().is_none_or(|j| j.done < j.total) {
        return;
    }
    let Some(job) = state.job.take() else { return };
    state.work = None;
    let lang = app.ui.language.clone();
    let text = match job.failed {
        Some(e) => tr(&lang, "Flattener preview failed: {reason}").replace("{reason}", &e),
        None => tr(&lang, "Flattener preview refreshed: {counts}").replace("{counts}", &legend(app).unwrap_or_default()),
    };
    if job.asked || app.flattener_preview.said.as_deref() != Some(text.as_str()) {
        app.flattener_preview.say(text);
    }
}

/// What the highlight marks on the spread nearest the view centre: "All Rasterized Regions: 4 on this
/// spread", with "(out of date)" when it is; before there is a result, that there is none yet.
pub(crate) fn legend(app: &DesignApp) -> Option<String> {
    let lang = app.ui.language.as_str();
    let mode = app.ui.flattener_highlight;
    let (count, stale) = match crate::canvas::current_spread(app)? {
        SpreadRef::Doc(si) => {
            let Some(s) = shown(app, current(app).as_ref(), si) else {
                let state = if app.flattener_preview.is_refreshing() { "Refreshing" } else { "Out of date" };
                return Some(format!("{}: {}", tr(lang, mode.label()), tr(lang, state)));
            };
            (marked(mode, &s.preview).1, s.stale)
        }
        parent if mode == H::Transparent => (flattener::transparent_objects(&app.session.active()?.doc, parent).len(), false),
        SpreadRef::Parent(_) => (0, false),
    };
    let text = tr(lang, "{highlight}: {count} on this spread").replace("{highlight}", tr(lang, mode.label())).replace("{count}", &count.to_string());
    Some(if stale { format!("{text} ({})", tr(lang, "out of date")) } else { text })
}

/// The objects the highlight marks on document spread `si`, for the panel's list.
pub(crate) fn rows(app: &mut DesignApp, si: usize) -> Arc<Rows> {
    let mode = app.ui.flattener_highlight;
    let (Some(now), Some(st)) = (mark(app), app.session.active()) else { return Arc::default() };
    let (Some(sp), Some(s)) = (st.doc.spreads.get(si), shown(app, Some(&Current(now)), si)) else { return Arc::default() };
    let key: RowsKey = (now, sp.id, mode, Arc::as_ptr(&s.preview) as usize);
    if let Some((kept, rows)) = &app.flattener_preview.rows
        && *kept == key
    {
        return Arc::clone(rows);
    }
    let mut seen = HashSet::new();
    let objects: Vec<ItemId> = marked_objects(mode, &s.preview).into_iter().map(|(id, _)| id).filter(|id| seen.insert(*id)).collect();
    // The front object first, as the Layers panel lists them. Objects deleted since are left out.
    let rows: Vec<(ItemId, String, bool)> = objects
        .iter()
        .rev()
        .take(MAX_ROWS)
        .filter_map(|id| {
            let loc = st.doc.find(*id)?;
            let it = st.doc.item_at(&loc)?;
            Some((*id, crate::panels::layers::item_label(&st.doc, it), matches!(loc.spread, SpreadRef::Doc(_))))
        })
        .collect();
    let rows = Arc::new(Rows { rows, more: objects.len().saturating_sub(MAX_ROWS) });
    app.flattener_preview.rows = Some((key, Arc::clone(&rows)));
    rows
}

#[cfg(test)]
mod tests {
    use designcraft_geom::Point;
    use serde_json::{Value, json};

    use super::{IDLE_MS, Status, choice, current, shown, status, tick};
    use crate::DesignApp;

    /// Three one-page spreads in view, a transparent object on each, and the preview of all affected
    /// objects worked out. Without Auto Refresh when `auto` is off.
    fn app(auto: bool) -> (DesignApp, egui::Context) {
        let mut app = DesignApp::new(designcraft_engine::Session::new(), crate::Services::default());
        app.run("file.new", json!({"pages": 3, "facingPages": false, "width": 200, "height": 200})).unwrap();
        for si in 0..3 {
            let spread = json!({"kind": "doc", "index": si});
            let id = app.run("frame.create", json!({"spread": spread, "rect": [40, 40, 120, 120], "content": "unassigned"})).unwrap()["id"].clone();
            app.run("object.fill", json!({"swatch": "[Black]", "ids": [id]})).unwrap();
            app.run("object.opacity", json!({"opacity": 0.5, "ids": [id]})).unwrap();
        }
        let view = crate::state::View { zoom: 0.1, origin: Point::new(-500.0, -500.0), ..Default::default() };
        app.views.insert(app.session.active().unwrap().uid, view);
        app.canvas_rect = Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1000.0, 1000.0)));
        assert_eq!(crate::canvas::spreads_in_view(&app), [0, 1, 2]);
        let ctx = egui::Context::default();
        run(&mut app, json!({"highlight": "affected", "autoRefresh": auto, "refresh": true}));
        finish(&mut app, &ctx);
        assert_eq!((status(&app), stale(&app)), (Status::Current, [false; 3]));
        (app, ctx)
    }

    fn run(app: &mut DesignApp, params: Value) -> Value {
        app.run("view.flattenerPreview", params).unwrap()
    }

    /// Frames until no refresh is under way.
    fn finish(app: &mut DesignApp, ctx: &egui::Context) {
        for _ in 0..10 {
            tick(app, ctx);
            if !app.flattener_preview.is_refreshing() {
                return;
            }
        }
        panic!("the refresh doesn't end");
    }

    /// As if nothing had changed for as long as Auto Refresh waits, then a frame.
    fn wait(app: &mut DesignApp, ctx: &egui::Context) {
        tick(app, ctx);
        if let Some((_, since)) = &mut app.flattener_preview.seen {
            *since -= IDLE_MS;
        }
        tick(app, ctx);
    }

    fn edit(app: &mut DesignApp) {
        let ids: Vec<u64> = app.session.doc().unwrap().doc.spreads.iter().flat_map(|sp| sp.items.iter().map(|it| it.id.0)).collect();
        app.run("transform.move", json!({"ids": ids, "dx": 5, "dy": 0})).unwrap();
    }

    fn stale(app: &DesignApp) -> [bool; 3] {
        let now = current(app);
        [0, 1, 2].map(|si| shown(app, now.as_ref(), si).is_none_or(|s| s.stale))
    }

    /// After an edit the old highlight stays, marked out of date. With Auto Refresh a new one is started
    /// once the document has settled, without it only when asked for.
    #[test]
    fn a_highlight_goes_out_of_date_and_is_renewed_once_the_document_settles() {
        for auto in [true, false] {
            let (mut app, ctx) = app(auto);
            edit(&mut app);
            tick(&mut app, &ctx);
            assert_eq!((status(&app), stale(&app)), (Status::OutOfDate, [true; 3]), "auto {auto}: not at once");
            assert!(shown(&app, current(&app).as_ref(), 0).is_some(), "the old one stays");
            wait(&mut app, &ctx);
            assert_eq!(app.flattener_preview.is_refreshing(), auto);
            if !auto {
                run(&mut app, json!({"refresh": true}));
            }
            finish(&mut app, &ctx);
            assert_eq!((status(&app), stale(&app)), (Status::Current, [false; 3]), "auto {auto}");
        }
    }

    /// Cancel keeps the spreads that are done, and Auto Refresh leaves the others alone until the next
    /// change.
    #[test]
    fn a_cancelled_refresh_keeps_what_is_done_and_waits_for_a_change() {
        let (mut app, ctx) = app(true);
        edit(&mut app);
        assert_eq!(run(&mut app, json!({"refresh": true}))["state"], "refreshing");
        tick(&mut app, &ctx);
        assert_eq!(app.flattener_preview.progress(), Some((1, 3)));
        assert_eq!(run(&mut app, json!({"cancel": true}))["state"], "outOfDate");
        assert_eq!(stale(&app).iter().filter(|s| **s).count(), 2);
        wait(&mut app, &ctx);
        assert!(!app.flattener_preview.is_refreshing(), "not started again by itself");
        edit(&mut app);
        wait(&mut app, &ctx);
        finish(&mut app, &ctx);
        assert_eq!(status(&app), Status::Current);

        // Turning Auto Refresh off and on again asks for it too.
        edit(&mut app);
        run(&mut app, json!({"refresh": true}));
        run(&mut app, json!({"cancel": true}));
        run(&mut app, json!({"autoRefresh": false}));
        run(&mut app, json!({"autoRefresh": true}));
        tick(&mut app, &ctx);
        assert!(app.flattener_preview.is_refreshing());
    }

    /// Results of a refresh the document changed under are shown as out of date, never as current.
    #[test]
    fn an_edit_during_a_refresh_leaves_it_out_of_date() {
        let (mut app, ctx) = app(false);
        run(&mut app, json!({"refresh": true}));
        tick(&mut app, &ctx);
        edit(&mut app);
        finish(&mut app, &ctx);
        assert_eq!((status(&app), stale(&app)), (Status::OutOfDate, [true; 3]));
    }

    /// The preset by name, none, or the one of Export PDF, which also stands in for a deleted one.
    #[test]
    fn a_deleted_preset_gives_way_to_the_one_of_export_pdf() {
        let (mut app, _) = app(false);
        app.run("preset.save", json!({"kind": "flattener", "name": "Fine", "settings": {"gradientPpi": 400}})).unwrap();
        assert_eq!(run(&mut app, json!({"preset": "fine"}))["settings"]["gradientPpi"], 400);
        assert_eq!(status(&app), Status::OutOfDate, "another preset, another result");
        let e = app.run("view.flattenerPreview", json!({"preset": "nope", "autoRefresh": true})).unwrap_err();
        assert!(e.contains("Fine") && !app.ui.flattener_auto_refresh, "{e}");

        app.run("preset.delete", json!({"kind": "flattener", "names": ["Fine"]})).unwrap();
        let fallen = choice(&app);
        assert_eq!((fallen.follows_export, fallen.missing.as_deref()), (true, Some("Fine")));
        assert_eq!(run(&mut app, json!({"preset": "none"}))["settings"], Value::Null);
        run(&mut app, json!({"preset": ""}));
        assert_eq!(choice(&app).settings, fallen.settings);
        // These always flatten: without a preset, as Export PDF then does.
        let high = app.run("flattener.resolve", json!({"flatten": "high"})).unwrap()["settings"].clone();
        for (standard, compatibility) in [("x1a", ""), ("x3", ""), ("none", "1.3")] {
            app.ui.pdf_export.standard = standard.into();
            app.ui.pdf_export.compatibility = compatibility.into();
            assert_eq!(json!(choice(&app).settings), high, "{standard} {compatibility}");
        }
    }
}
