//! View › Separations Preview on the canvas: each visible spread exported as Export PDF prints
//! it and separated into plates (`designcraft_engine::separations`), drawn over the spread.
//!
//! Sheets are kept per spread, keyed by document revision, resolution, print settings and color
//! settings (the CMYK working space is the printing condition plates are separated for), so
//! panning and redrawing reuse them. Separating runs on a background thread (native); while it
//! runs the previous sheet of that spread stays on screen. On the web it runs on the UI thread
//! at a lower resolution.
//!
//! With Show Traps the part of a spread in view is separated again, at a resolution traps show at, trapped, and drawn over
//! the spread's plates. The panel lists and measures the whole spread's plates either way.

use std::sync::Arc;

use designcraft_doc::SpreadRef;
use designcraft_engine::separations::{MAX_DPI, MIN_DPI, Overlay, Print, Sheet};
use designcraft_geom::{Point, Rect};
use designcraft_tools::CanvasLayout;
use egui::{Color32, pos2};

use crate::DesignApp;
use crate::canvas::Xf;

/// View › Separations Preview settings (`None` in `UiState::separations` is off).
///
/// `plate` and `hidden` hold stored names ([`stored_name_on`]), read back exactly
/// ([`Sheet::named`]) on every spread; names coming in from commands and the panel are read as
/// [`Sheet::ink`] reads them.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Separations {
    /// The ink shown alone; `None` shows every ink as printed.
    pub plate: Option<String>,
    /// Ink Limit: areas whose total ink is over this percentage show in red over gray.
    pub ink_limit: Option<f32>,
    /// Rich Black: areas with Black from this percentage and colour under it show in blue over
    /// gray. Never set together with `ink_limit`.
    pub rich_black: Option<f32>,
    /// The inks hidden while no single plate is picked. Kept across spreads; a spread that
    /// doesn't print one ignores it.
    pub hidden: Vec<String>,
    /// Show Traps: the plates as they are after trapping. Off until chosen, and with the preview;
    /// always off while [`designcraft_engine::trapping::AVAILABLE`] is false.
    pub traps: bool,
}

/// Why Show Traps can't be turned on, while that is so.
pub(crate) const NO_TRAPS: &str = "The web version doesn't print separations, the only output that is trapped";

/// The percentages Ink Limit and Rich Black start from when they are chosen: the last ones used.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Kept {
    pub ink_limit: f32,
    pub rich_black: f32,
}

impl Default for Kept {
    fn default() -> Self {
        Kept { ink_limit: 300.0, rich_black: 95.0 }
    }
}

/// The panel's View selector: one choice for the preview and View › Overprint Preview together.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum View {
    Off,
    Separations,
    InkLimit,
    RichBlack,
    /// View › Overprint Preview with no plates shown.
    Overprint,
}

impl View {
    pub const ALL: [View; 5] = [View::Off, View::Separations, View::InkLimit, View::RichBlack, View::Overprint];

    /// The name `view.separations` takes and reports.
    pub fn name(self) -> &'static str {
        match self {
            View::Off => "off",
            View::Separations => "separations",
            View::InkLimit => "inkLimit",
            View::RichBlack => "richBlack",
            View::Overprint => "overprint",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            View::Off => "Off",
            View::Separations => "Separations",
            View::InkLimit => "Ink Limit",
            View::RichBlack => "Rich Black",
            View::Overprint => "Overprint Preview",
        }
    }

    /// The choice in effect. Plates on screen win over Overprint Preview, which may be on under them.
    pub fn of(ui: &crate::UiState) -> View {
        match &ui.separations {
            Some(sep) if sep.ink_limit.is_some() => View::InkLimit,
            Some(sep) if sep.rich_black.is_some() => View::RichBlack,
            Some(_) => View::Separations,
            None if ui.overprint_preview => View::Overprint,
            None => View::Off,
        }
    }
}

/// The name a view stores for plate name `s` when no sheet prints it: its PDF name
/// ([`craft_prepress::normalize_name`]), a process ink's in title case (`/cyan` is `Cyan`).
pub(crate) fn stored_name(s: &str) -> String {
    let name = craft_prepress::normalize_name(s);
    craft_prepress::Process::ALL
        .into_iter()
        .map(craft_prepress::Process::name)
        .find(|p| p.eq_ignore_ascii_case(&name))
        .map_or_else(|| name.into_owned(), str::to_string)
}

/// The name a view stores for plate name `s`: `sheet`'s own name for the ink it reads `s` as
/// ([`Sheet::ink`]), else [`stored_name`].
pub(crate) fn stored_name_on(sheet: Option<&Sheet>, s: &str) -> String {
    sheet.and_then(|sheet| sheet.ink(s).and_then(|id| sheet.plates.inks.get(id))).map_or_else(|| stored_name(s), |ink| ink.name().to_string())
}

impl Separations {
    /// What the view marks over the plates.
    pub fn overlay(&self) -> Overlay {
        match (self.ink_limit, self.rich_black) {
            (Some(limit), _) => Overlay::InkLimit(limit),
            (None, Some(start)) => Overlay::RichBlack(start),
            (None, None) => Overlay::None,
        }
    }

    /// Whether ink `name` is shown: as `sheet` shows it when that sheet prints it, else, by its
    /// [`stored_name`], the picked plate alone or every ink not hidden.
    pub fn shows(&self, name: &str, sheet: Option<&Sheet>) -> bool {
        if let Some(sheet) = sheet
            && let Some(id) = sheet.ink(name)
        {
            return sheet.shown(self.plate.as_deref(), &self.hidden).get(id.index()).copied().unwrap_or(true);
        }
        let name = stored_name(name);
        match &self.plate {
            Some(p) => *p == name,
            None => !self.hidden.contains(&name),
        }
    }

    /// The names of `sheet`'s plates this view shows, process inks first.
    pub fn shown(&self, sheet: &Sheet) -> Vec<String> {
        let shown = sheet.shown(self.plate.as_deref(), &self.hidden);
        sheet.inks().into_iter().zip(shown).filter(|(_, on)| *on).map(|((name, _), _)| name).collect()
    }

    /// The hidden list that shows on `sheet` just what this view shows there, with no plate picked:
    /// its plates not shown, and the hidden inks it doesn't print.
    pub fn hidden_on(&self, sheet: &Sheet) -> Vec<String> {
        let off_sheet = self.hidden.iter().filter(|h| sheet.named(h).is_none()).cloned();
        let shown = sheet.shown(self.plate.as_deref(), &self.hidden);
        off_sheet.chain(sheet.inks().into_iter().zip(shown).filter(|(_, on)| !on).map(|((name, _), _)| name)).collect()
    }

    /// Hides or shows ink `name` on `sheet`, the current spread's plates; `name` reads as
    /// [`Sheet::ink`] reads it. With a plate picked, the toggle starts from what the sheet
    /// showed: the picked plate alone when the sheet prints it, so toggling the picked plate
    /// itself hides every plate, else every plate. Hidden inks the sheet doesn't print stay hidden
    /// for the spreads that do. Either way the pick ends. Hiding every plate leaves none shown.
    pub fn toggle(&mut self, name: &str, sheet: &Sheet) {
        if self.plate.is_some() {
            self.hidden = self.hidden_on(sheet);
            self.plate = None;
        }
        // The sheet's own name for the ink, so another spread's hidden spot `cyan` isn't taken for process Cyan.
        let target = stored_name_on(Some(sheet), name);
        let id = sheet.named(&target);
        let same = |h: &String| match id {
            Some(id) => sheet.named(h) == Some(id),
            None => stored_name(h) == target,
        };
        if self.hidden.iter().any(same) {
            self.hidden.retain(|h| !same(h));
        } else {
            self.hidden.push(target);
        }
    }
}

/// Sheets kept when few spreads are visible (each holds one plane per ink).
const MAX_SHEETS: usize = 6;
/// Visible spreads separated at most: beyond this many the rest show without plates.
const MAX_VISIBLE: usize = 4 * MAX_SHEETS;
/// The highest resolution the web build separates at (on the UI thread).
#[cfg(target_arch = "wasm32")]
const WEB_MAX_DPI: f32 = 72.0;

/// What a sheet was separated from.
#[derive(Clone, Debug, PartialEq)]
pub struct Key {
    pub uid: u64,
    pub revision: u64,
    pub spread: usize,
    pub dpi: f32,
    pub print: Print,
    /// The color settings it was separated under ([`designcraft_color::cms::generation`]).
    pub cms: u64,
    /// For Show Traps, the part of the spread that is separated and trapped; `None` for the whole spread without traps.
    pub traps: Option<Rect>,
}

impl Key {
    /// Whether `other` is the same kind of sheet of the same spread, of which only the newest is wanted.
    fn replaces(&self, other: &Key) -> bool {
        self.spread == other.spread && self.traps.is_some() == other.traps.is_some()
    }
}

/// What the panel says of the traps of a spread.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum TrapNote {
    /// They show in the view.
    Shown,
    /// They are being made.
    Waiting,
    /// The view is too large for them.
    ZoomIn,
    Failed(String),
}

struct Entry {
    key: Key,
    sheet: Result<Arc<Sheet>, String>,
    /// The texture of the current view of `sheet`, single plates in black or not.
    texture: Option<(Separations, bool, egui::TextureHandle)>,
    /// How many areas an overlay marks on `sheet`, counted when the panel first asks.
    areas: Option<(Overlay, usize)>,
    /// The frame it was last drawn in.
    used: u64,
}

struct Job {
    key: Key,
    doc: Arc<designcraft_doc::Document>,
    cache: Arc<designcraft_compose::Cache>,
}

struct Done {
    key: Key,
    sheet: Result<Sheet, String>,
    ms: f64,
}

#[cfg(not(target_arch = "wasm32"))]
struct Worker {
    tx: std::sync::mpsc::Sender<Job>,
    rx: std::sync::mpsc::Receiver<Done>,
}

#[cfg(not(target_arch = "wasm32"))]
impl Worker {
    fn spawn(ctx: egui::Context) -> Option<Self> {
        let (tx, jobs) = std::sync::mpsc::channel::<Job>();
        let (done_tx, rx) = std::sync::mpsc::channel::<Done>();
        std::thread::Builder::new()
            .name("designcraft-separations".into())
            .spawn(move || {
                while let Ok(first) = jobs.recv() {
                    // Of the jobs waiting, only the newest per spread matters.
                    let mut batch = vec![first];
                    while let Ok(next) = jobs.try_recv() {
                        batch.retain(|j| !next.key.replaces(&j.key));
                        batch.push(next);
                    }
                    for job in batch {
                        let done = separate(job);
                        if done_tx.send(done).is_err() {
                            return;
                        }
                        ctx.request_repaint();
                    }
                }
            })
            .ok()?;
        Some(Worker { tx, rx })
    }
}

fn separate(job: Job) -> Done {
    let t0 = crate::now_ms();
    use designcraft_engine::separations::{separate, separate_trapped};
    let Key { spread, dpi, print, traps, .. } = &job.key;
    let sheet = match traps {
        Some(area) => separate_trapped(&job.doc, &job.cache, *spread, *area, *dpi, print),
        None => separate(&job.doc, &job.cache, *spread, *dpi, print),
    };
    let sheet = sheet.map_err(|e| e.to_string());
    Done { key: job.key, sheet, ms: crate::now_ms() - t0 }
}

/// A spot plate's command that waits for its spread's sheet, which says whether there is such a plate.
/// Until then it changes nothing, not even whether the preview is on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Asked {
    /// The document and the spread it was given on.
    uid: u64,
    spread: usize,
    /// The number after [`PLATE_COMMAND`].
    pub(crate) number: usize,
}

/// The canvas's separated sheets.
#[derive(Default)]
pub struct Preview {
    /// The whole spreads, without traps: what the panel lists and measures.
    entries: Vec<Entry>,
    /// The parts in view with their traps, drawn over them.
    trapped: Vec<Entry>,
    /// What the panel says of the traps of each spread last drawn.
    trap_notes: Vec<(usize, TrapNote)>,
    pending: Vec<Key>,
    /// The spreads the canvas last drew: every one keeps its sheet, so a visible sheet is never
    /// evicted only to be separated again next frame.
    visible: usize,
    #[cfg(not(target_arch = "wasm32"))]
    worker: Option<Worker>,
    #[cfg(not(target_arch = "wasm32"))]
    worker_started: bool,
    frame: u64,
    /// The frame that last separated a sheet on the UI thread.
    separated_in: Option<u64>,
    /// The spread and the point in it under the pointer, for the panel's readout.
    pub pointer: Option<(usize, Point)>,
    /// How long the last separation took, in milliseconds.
    pub last_ms: f64,
    /// The pixels per point the canvas last drew at (0 before it drew).
    ppp: f64,
    /// The drag across the panel's eyes, from the press on one to its release.
    pub(crate) eye_drag: Option<crate::panels::separations::EyeDrag>,
    /// A spot plate's command given while its spread wasn't separated: see [`Asked`].
    pub(crate) asked: Option<Asked>,
}

impl Preview {
    fn insert(&mut self, key: Key, sheet: Result<Arc<Sheet>, String>) {
        self.pending.retain(|k| *k != key);
        let frame = self.frame;
        let entries = if key.traps.is_some() { &mut self.trapped } else { &mut self.entries };
        match entries.iter_mut().find(|e| e.key.spread == key.spread) {
            Some(e) => *e = Entry { key, sheet, texture: None, areas: None, used: frame },
            None => entries.push(Entry { key, sheet, texture: None, areas: None, used: frame }),
        }
        let limit = self.visible.clamp(MAX_SHEETS, MAX_VISIBLE);
        if entries.len() > limit {
            entries.sort_by_key(|e| std::cmp::Reverse(e.used));
            entries.truncate(limit);
        }
    }

    /// Notes `key` as sent to the worker. The worker keeps only the newest waiting job of a
    /// spread and drops the rest unanswered, so an older key of the spread is no longer pending.
    fn queued(&mut self, key: Key) {
        self.pending.retain(|k| !key.replaces(k));
        self.pending.push(key);
    }

    /// Collects finished separations.
    fn poll(&mut self) {
        #[cfg(not(target_arch = "wasm32"))]
        {
            let mut done = Vec::new();
            if let Some(w) = &self.worker {
                while let Ok(d) = w.rx.try_recv() {
                    done.push(d);
                }
            }
            for d in done {
                self.last_ms = d.ms;
                self.insert(d.key, d.sheet.map(Arc::new));
            }
        }
    }

    /// Asks for `key` to be separated, unless it is already or is being.
    fn request(&mut self, ctx: &egui::Context, job: Job) {
        if self.pending.contains(&job.key) || self.entries.iter().chain(&self.trapped).any(|e| e.key == job.key) {
            return;
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            if !self.worker_started {
                self.worker_started = true;
                self.worker = Worker::spawn(ctx.clone());
            }
            if let Some(w) = &self.worker {
                let key = job.key.clone();
                if w.tx.send(job).is_ok() {
                    self.queued(key);
                    return;
                }
                self.worker = None;
                return;
            }
        }
        // On the UI thread (the web build) one sheet per frame, so input and drawing keep up;
        // the next frame asks for the rest.
        if self.separated_in == Some(self.frame) {
            ctx.request_repaint();
            return;
        }
        self.separated_in = Some(self.frame);
        let done = separate(job);
        self.last_ms = done.ms;
        self.insert(done.key, done.sheet.map(Arc::new));
    }

    /// The sheet separated for `key` at any resolution, if there is one.
    fn ready(&mut self, key: &Key) -> Option<Result<Arc<Sheet>, String>> {
        self.poll();
        let same = |k: &Key| k.uid == key.uid && k.revision == key.revision && k.spread == key.spread && k.print == key.print && k.cms == key.cms;
        self.entries.iter().find(|e| same(&e.key)).map(|e| e.sheet.clone())
    }

    /// The newest sheet of spread `si` (it may be of an earlier revision while the current one
    /// is being separated).
    pub fn sheet(&self, si: usize) -> Option<&Result<Arc<Sheet>, String>> {
        self.entries.iter().find(|e| e.key.spread == si).map(|e| &e.sheet)
    }

    /// What to say of the traps of spread `si`, while they are chosen and the canvas draws it.
    pub(crate) fn trap_note(&self, si: usize) -> Option<&TrapNote> {
        self.trap_notes.iter().find(|(spread, _)| *spread == si).map(|(_, note)| note)
    }

    /// How many areas `overlay` marks on spread `si`'s sheet, at most
    /// [`craft_prepress::MAX_REGIONS`]; `None` without a sheet or with nothing to mark.
    pub fn areas(&mut self, si: usize, overlay: Overlay) -> Option<usize> {
        let entry = self.entries.iter_mut().find(|e| e.key.spread == si)?;
        if let Some((_, count)) = entry.areas.filter(|(counted, _)| *counted == overlay) {
            return Some(count);
        }
        let count = overlay.marked(&entry.sheet.as_ref().ok()?.plates)?.regions().len();
        entry.areas = Some((overlay, count));
        Some(count)
    }
}

/// The Export PDF settings the preview separates with.
pub fn print_settings(app: &DesignApp) -> Print {
    let s = &app.ui.pdf_export;
    let flatten = serde_json::json!(crate::flattener_choice::export_value(app));
    Print {
        standard: designcraft_engine::separations::Standard::parse(&s.standard).unwrap_or_default(),
        compress_images: s.compress_images,
        // An empty value names no preset: transparency stays live.
        flatten: designcraft_engine::flattener::resolve(&app.session, "view.separations", Some(&flatten))
            .ok()
            .flatten()
            .map(|(_, settings)| settings),
    }
}

/// The resolution for a view at `zoom` with `ppp` pixels per point: device pixels per point,
/// rounded up to a power of two of 72 dpi so that zooming within a step keeps the plates.
pub fn dpi_for(zoom: f64, ppp: f64) -> f32 {
    let want = (zoom * ppp).max(1e-3);
    let step = want.log2().ceil().exp2() * 72.0;
    let dpi = (step as f32).clamp(MIN_DPI, MAX_DPI);
    #[cfg(target_arch = "wasm32")]
    let dpi = dpi.min(WEB_MAX_DPI);
    dpi
}

fn key(app: &DesignApp, si: usize, dpi: f32) -> Option<(Key, Job)> {
    let st = app.session.active()?;
    let key = Key {
        uid: st.uid,
        revision: st.revision,
        spread: si,
        dpi,
        print: print_settings(app),
        cms: designcraft_color::cms::generation(),
        traps: None,
    };
    Some((key.clone(), Job { key, doc: st.doc.clone(), cache: app.session.cache.clone() }))
}

/// What the spread nearest the view center is separated from now.
fn current_job(app: &DesignApp) -> Result<(Key, Job), String> {
    let st = app.session.active().ok_or("no document")?;
    let layout = st.canvas_layout();
    let slot = crate::canvas::current_slot(app, &layout).and_then(|i| layout.slots.get(i)).map(|s| s.spread);
    let si = match slot {
        Some(SpreadRef::Doc(si)) => si,
        Some(_) => return Err("parent spreads aren't separated".into()),
        None => st.doc.page_loc(0).map(|(si, _)| si).ok_or("no spread")?,
    };
    let ppp = if app.canvas.separations.ppp > 0.0 { app.canvas.separations.ppp } else { 1.0 };
    let dpi = app.view().map_or(72.0, |v| dpi_for(v.zoom, ppp));
    key(app, si, dpi).ok_or_else(|| "no document".into())
}

/// The sheet of the spread nearest the view center, separated now if the canvas hasn't yet
/// (for commands and automation, which want an answer).
pub fn current_sheet(app: &mut DesignApp) -> Result<Arc<Sheet>, String> {
    let (key, job) = current_job(app)?;
    let preview = &mut app.canvas.separations;
    if let Some(sheet) = preview.ready(&key) {
        return sheet;
    }
    let done = separate(job);
    preview.last_ms = done.ms;
    let sheet = done.sheet.map(Arc::new);
    preview.insert(done.key, sheet.clone());
    sheet
}

/// Whether [`current_sheet`] would have to separate the spread first.
pub(crate) fn must_separate(app: &mut DesignApp) -> bool {
    current_job(app).is_ok_and(|(key, _)| app.canvas.separations.ready(&key).is_none())
}

/// Keeps spot plate command `number` until the spread nearest the view center is separated ([`run_asked`]).
pub(crate) fn ask(app: &mut DesignApp, number: usize) {
    app.canvas.separations.asked = current_job(app).ok().map(|(key, _)| Asked { uid: key.uid, spread: key.spread, number });
    // The canvas separates it, also while the preview is off.
    if let Some(ctx) = &app.egui_ctx {
        ctx.request_repaint();
    }
}

/// Runs the spot plate's command that waited for its spread's sheet, or asks for that sheet. The
/// command ends with a notice once its spread isn't the one nearest the view center or isn't among
/// `visible`, the spreads the canvas separates; so it never picks a plate later. Another document
/// drops it.
fn run_asked(app: &mut DesignApp, ctx: &egui::Context, visible: &[usize]) {
    let Some(asked) = app.canvas.separations.asked else { return };
    let current = current_job(app).ok();
    if let Some((key, job)) = current
        && key.uid == asked.uid
        && key.spread == asked.spread
    {
        if app.canvas.separations.ready(&key).is_some() {
            app.canvas.separations.asked = None;
            if let Err(e) = app.run(&format!("{PLATE_COMMAND}{}", asked.number), serde_json::json!({})) {
                app.status_error("Separations Preview", e);
            }
            return;
        }
        if visible.contains(&key.spread) {
            app.canvas.separations.request(ctx, job);
            // Separated on the UI thread (the web build) it is there already: the next frame runs the command.
            if app.canvas.separations.ready(&key).is_some() {
                ctx.request_repaint();
            }
            return;
        }
    }
    app.canvas.separations.asked = None;
    if app.session.active().is_some_and(|st| st.uid == asked.uid) {
        let nth = asked.number.saturating_sub(craft_prepress::Process::ALL.len()).to_string();
        let notice = crate::i18n::tr(&app.ui.language, "Spot plate {number} is not shown: its spread is not separated now").replace("{number}", &nth);
        app.status_announced(notice);
    }
}

/// The sheet of the spread nearest the view center if the active document has one separated
/// already (possibly of an earlier revision, as the panel shows it), without separating.
pub fn cached_sheet(app: &DesignApp) -> Option<Arc<Sheet>> {
    let uid = app.session.active()?.uid;
    let Some(SpreadRef::Doc(si)) = crate::canvas::current_spread(app) else { return None };
    app.canvas.separations.entries.iter().find(|e| e.key.uid == uid && e.key.spread == si)?.sheet.as_ref().ok().cloned()
}

/// The commands that show one plate: this and a number, 1 to 4 for the process inks in plate order,
/// then the spread's spot inks in plate order.
pub(crate) const PLATE_COMMAND: &str = "view.separationsPlate";

/// The spot ink plate command `number` (5 for the first) shows on `sheet`.
pub(crate) fn spot_plate(sheet: &Sheet, number: usize) -> Option<String> {
    let nth = number.checked_sub(craft_prepress::Process::ALL.len() + 1)?;
    sheet.inks().into_iter().filter(|(_, spot)| *spot).nth(nth).map(|(name, _)| name)
}

/// Whether plate command `id` names what the preview shows: every plate, or the plate picked.
pub(crate) fn plate_command_checked(app: &DesignApp, id: &str) -> bool {
    let Some(view) = &app.ui.separations else { return false };
    let sheet = cached_sheet(app);
    let Some(number) = id.strip_prefix(PLATE_COMMAND).and_then(|n| n.parse::<usize>().ok()) else {
        let hides = sheet.map_or(!view.hidden.is_empty(), |sheet| sheet.shown(None, &view.hidden).contains(&false));
        return view.plate.is_none() && !hides;
    };
    let ink = match number.checked_sub(1).and_then(|i| craft_prepress::Process::ALL.get(i).copied()) {
        Some(ink) => Some(ink.name().to_owned()),
        None => sheet.and_then(|sheet| spot_plate(&sheet, number)),
    };
    ink.is_some() && view.plate == ink
}

/// The preview's state for `ui.inspect`: the view, and each kept sheet's plates (`null` when the
/// preview is off).
pub fn inspect(app: &DesignApp) -> serde_json::Value {
    let Some(view) = &app.ui.separations else { return serde_json::Value::Null };
    let revision = app.session.active().map(|st| (st.uid, st.revision));
    let preview = &app.canvas.separations;
    let sheets: Vec<serde_json::Value> = preview
        .entries
        .iter()
        .map(|e| {
            let mut v = serde_json::json!({"spread": e.key.spread, "dpi": e.key.dpi, "current": revision == Some((e.key.uid, e.key.revision))});
            match &e.sheet {
                Ok(sheet) => v["inks"] = sheet.inks().into_iter().map(|(name, spot)| serde_json::json!({"name": name, "spot": spot})).collect(),
                Err(err) => v["error"] = serde_json::json!(err),
            }
            v
        })
        .collect();
    let current = cached_sheet(app);
    serde_json::json!({
        "view": View::of(&app.ui).name(),
        "plate": view.plate.as_deref().unwrap_or("all"),
        "inkLimit": view.ink_limit,
        "richBlack": view.rich_black,
        "singlePlatesInBlack": app.ui.separations_single_black,
        "hidden": view.hidden,
        "traps": view.traps,
        "shown": current.as_ref().map(|sheet| view.shown(sheet)),
        "pending": preview.pending.len(),
        "lastMs": preview.last_ms,
        "sheets": sheets,
    })
}

/// Draws the preview over each visible spread of the canvas.
pub fn paint(app: &mut DesignApp, ctx: &egui::Context, painter: &egui::Painter, xf: &Xf, layout: &CanvasLayout, screen: egui::Rect) {
    if app.ui.separations.is_none() && app.canvas.separations.asked.is_none() {
        // Off: free the plates.
        app.canvas.separations.entries.clear();
        app.canvas.separations.trapped.clear();
        app.canvas.separations.trap_notes.clear();
        return;
    }
    let single_black = app.ui.separations_single_black;
    let ppp = f64::from(ctx.pixels_per_point());
    let dpi = dpi_for(xf.zoom, ppp);
    app.canvas.separations.ppp = ppp;
    app.canvas.separations.poll();
    app.canvas.separations.frame += 1;
    let frame = app.canvas.separations.frame;
    let hover = ctx.pointer_hover_pos().filter(|p| screen.contains(*p)).map(|p| xf.to_canvas(p));
    app.canvas.separations.pointer = None;
    let Some(st) = app.session.active() else { return };
    let doc = st.doc.clone();
    let visible: Vec<(usize, &designcraft_tools::SpreadSlot)> = layout
        .slots
        .iter()
        .filter_map(|slot| {
            let SpreadRef::Doc(si) = slot.spread else { return None };
            let sp = doc.spreads.get(si)?;
            xf.rect(slot.xf.transform_rect_bbox(sp.bounds())).intersects(screen).then_some((si, slot))
        })
        .take(MAX_VISIBLE)
        .collect();
    app.canvas.separations.visible = visible.len();
    let spreads: Vec<usize> = visible.iter().map(|(si, _)| *si).collect();
    run_asked(app, ctx, &spreads);
    let Some(view) = app.ui.separations.clone() else { return };
    if !view.traps {
        app.canvas.separations.trapped.clear();
    }
    let mut notes = Vec::new();
    for (si, slot) in visible {
        let Some(sp) = doc.spreads.get(si) else { continue };
        if let Some(c) = hover {
            let p = slot.xf.inverse() * c;
            if sp.bounds().contains(p) {
                app.canvas.separations.pointer = Some((si, p));
            }
        }
        if let Some((_, job)) = key(app, si, dpi) {
            app.canvas.separations.request(ctx, job);
        }
        let Some(entry) = app.canvas.separations.entries.iter_mut().find(|e| e.key.spread == si) else { continue };
        entry.used = frame;
        draw(entry, ctx, painter, (xf, slot.xf), &view, single_black);
        if view.traps {
            let seen = (xf.to_canvas(screen.min), xf.to_canvas(screen.max));
            let seen = slot.xf.inverse().transform_rect_bbox(Rect::from_points(seen.0, seen.1));
            notes.push((si, show_traps(app, ctx, painter, (xf, slot.xf), &doc, (si, seen, xf.zoom * ppp), &view)));
        }
    }
    if app.canvas.separations.trap_notes != notes {
        app.canvas.separations.trap_notes = notes;
        // The panel may have been drawn before the canvas.
        ctx.request_repaint();
    }
}

/// Draws the part of spread `si` in the view `seen` (in the spread, at this many pixels a point) with its traps over the spread's plates, and asks for it
/// when it isn't separated yet.
fn show_traps(
    app: &mut DesignApp,
    ctx: &egui::Context,
    painter: &egui::Painter,
    place: (&Xf, designcraft_geom::Affine),
    doc: &designcraft_doc::Document,
    (si, seen, pixels_per_point): (usize, Rect, f64),
    view: &Separations,
) -> TrapNote {
    use designcraft_engine::separations::{TrapView, trap_view};
    let area = match trap_view(doc, si, seen) {
        TrapView::Area(area) => area,
        TrapView::TooLarge => return TrapNote::ZoomIn,
        TrapView::OffSheet => return TrapNote::Shown,
    };
    let Some((mut key, mut job)) = key(app, si, trap_dpi(pixels_per_point)) else { return TrapNote::Waiting };
    key.traps = Some(area);
    job.key = key.clone();
    let single_black = app.ui.separations_single_black;
    let preview = &mut app.canvas.separations;
    preview.request(ctx, job);
    let frame = preview.frame;
    // Plates of the document as it is now: older ones would show traps where the artwork was. Those of another part of
    // the spread, or another resolution, stay until the new ones are there.
    let current = |k: &Key| k.uid == key.uid && k.revision == key.revision && k.spread == si && k.print == key.print && k.cms == key.cms;
    let waiting = !preview.trapped.iter().any(|e| e.key == key);
    let picked = view.plate.as_deref();
    let known = |plates: Option<&Entry>, name: &str| plates.and_then(|e| e.sheet.as_ref().ok()).is_some_and(|sheet| sheet.named(name).is_some());
    // A plate picked that has no ink in this part: the spread's own plate says so already.
    let blank = picked.is_some_and(|name| {
        known(preview.entries.iter().find(|e| e.key.spread == si), name) && !known(preview.trapped.iter().find(|e| current(&e.key)), name)
    });
    let Some(entry) = preview.trapped.iter_mut().find(|e| current(&e.key)) else { return TrapNote::Waiting };
    entry.used = frame;
    if let Err(e) = &entry.sheet {
        return if waiting { TrapNote::Waiting } else { TrapNote::Failed(e.clone()) };
    }
    if !blank {
        draw(entry, ctx, painter, place, view, single_black);
    }
    if waiting { TrapNote::Waiting } else { TrapNote::Shown }
}

/// The resolution traps are shown at in a view of `pixels_per_point`: in the steps of [`dpi_for`], from the least they need.
fn trap_dpi(pixels_per_point: f64) -> f32 {
    use designcraft_engine::separations::TRAP_DPI;
    let step = pixels_per_point.max(1e-3).log2().ceil().exp2() * 72.0;
    (step as f32).clamp(*TRAP_DPI.start(), *TRAP_DPI.end())
}

/// Draws the plates of `entry` as `view` shows them. `place` leads from the canvas to the screen and from the spread to the
/// canvas.
fn draw(
    entry: &mut Entry,
    ctx: &egui::Context,
    painter: &egui::Painter,
    place: (&Xf, designcraft_geom::Affine),
    view: &Separations,
    single_black: bool,
) {
    let Ok(sheet) = &entry.sheet else { return };
    let texture = match &entry.texture {
        Some((v, black, tex)) if v == view && *black == single_black => tex.clone(),
        _ => {
            let rgba = sheet.image(&sheet.shown(view.plate.as_deref(), &view.hidden), view.overlay(), single_black);
            let size = [sheet.plates.width as usize, sheet.plates.height as usize];
            if size[0] == 0 || size[1] == 0 || rgba.len() != size[0] * size[1] * 4 {
                return;
            }
            let ci = egui::ColorImage::from_rgba_unmultiplied(size, &rgba);
            let ci = crate::widgets::fit_texture(ci, ctx.input(|i| i.max_texture_side));
            let name = if entry.key.traps.is_some() { "traps" } else { "separations" };
            let tex = ctx.load_texture(format!("{name}-{}", entry.key.spread), ci, egui::TextureOptions::LINEAR);
            entry.texture = Some((view.clone(), single_black, tex.clone()));
            tex
        }
    };
    let (xf, slot) = place;
    let a = sheet.area;
    let corners = [
        (Point::new(a.x0, a.y0), pos2(0.0, 0.0)),
        (Point::new(a.x1, a.y0), pos2(1.0, 0.0)),
        (Point::new(a.x1, a.y1), pos2(1.0, 1.0)),
        (Point::new(a.x0, a.y1), pos2(0.0, 1.0)),
    ];
    let mut mesh = egui::Mesh::with_texture(texture.id());
    for (c, uv) in corners {
        mesh.vertices.push(egui::epaint::Vertex { pos: xf.to_screen(slot * c), uv, color: Color32::WHITE });
    }
    mesh.indices.extend([0, 1, 2, 0, 2, 3]);
    painter.add(egui::Shape::mesh(mesh));
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use crate::menus::run_ui;

    #[test]
    fn every_visible_sheet_stays_and_a_superseded_job_is_not_pending() {
        let key = |spread, dpi| super::Key { uid: 1, revision: 1, spread, dpi, print: Default::default(), cms: 0, traps: None };
        let mut p = super::Preview { visible: 10, ..Default::default() };
        for si in 0..10 {
            p.insert(key(si, 72.0), Err("unseparated".into()));
        }
        assert_eq!(p.entries.len(), 10, "ten visible spreads keep ten sheets");
        p.visible = 1;
        p.insert(key(10, 72.0), Err("unseparated".into()));
        assert_eq!(p.entries.len(), super::MAX_SHEETS);
        // The worker drops a spread's older waiting job, so only the newest stays pending.
        p.queued(key(3, 72.0));
        p.queued(key(3, 288.0));
        p.queued(key(4, 72.0));
        assert_eq!(p.pending.iter().map(|k| (k.spread, k.dpi)).collect::<Vec<_>>(), [(3, 288.0), (4, 72.0)]);
    }

    /// The traps of a part of a spread stand beside the spread's own plates: neither takes the other's place, waiting or
    /// done, and plates of an older revision are not drawn over the artwork as it is now.
    #[test]
    fn trapped_parts_and_whole_spreads_are_kept_apart() {
        let whole = super::Key { uid: 1, revision: 1, spread: 0, dpi: 72.0, print: Default::default(), cms: 0, traps: None };
        let part = |x| super::Key { dpi: 600.0, traps: Some(designcraft_geom::Rect::new(x, 0.0, x + 96.0, 96.0)), ..whole.clone() };
        let mut p = super::Preview::default();
        p.queued(whole.clone());
        p.queued(part(0.0));
        p.queued(part(12.0));
        assert_eq!(p.pending, [whole.clone(), part(12.0)]);
        p.insert(whole.clone(), Err("whole".into()));
        p.insert(part(12.0), Err("part".into()));
        assert!(p.pending.is_empty() && p.trapped.len() == 1);
        assert_eq!(p.sheet(0).unwrap().as_ref().unwrap_err(), "whole", "the panel reads the whole spread");
    }

    #[test]
    #[cfg(not(target_arch = "wasm32"))]
    fn the_ui_thread_separates_one_sheet_per_frame() {
        let mut app = crate::DesignApp::new(designcraft_engine::Session::new(), crate::Services::default());
        app.session.execute("file.new", &json!({"pages": 4, "facing": false})).unwrap();
        let ctx = egui::Context::default();
        let jobs = |app: &crate::DesignApp| [0, 1].map(|si| super::key(app, si, 36.0).unwrap().1);
        // No worker thread, as on the web.
        app.canvas.separations.worker_started = true;
        app.canvas.separations.frame = 1;
        for job in jobs(&app) {
            app.canvas.separations.request(&ctx, job);
        }
        assert_eq!(app.canvas.separations.entries.len(), 1);
        app.canvas.separations.frame = 2;
        for job in jobs(&app) {
            app.canvas.separations.request(&ctx, job);
        }
        assert_eq!(app.canvas.separations.entries.len(), 2, "the next frame separates the other");
    }

    #[test]
    fn view_separations_lists_the_spot_plate_and_shows_it_alone() {
        let mut app = crate::DesignApp::new(designcraft_engine::Session::new(), crate::Services::default());
        app.session.execute("file.new", &json!({})).unwrap();
        app.session.execute("swatch.create", &json!({"name": "Gold", "spot": true, "color": {"c": 0, "m": 20, "y": 80, "k": 10}})).unwrap();
        let id = app.session.execute("frame.create", &json!({"rect": [72, 72, 172, 172]})).unwrap()["id"].clone();
        app.session.execute("object.fill", &json!({"swatch": "Gold", "ids": [id]})).unwrap();

        let r = run_ui(&mut app, "view.separations", &json!({"plate": "Gold"})).unwrap().unwrap();
        assert_eq!((r["on"].clone(), r["plate"].clone()), (json!(true), json!("Gold")), "{r}");
        let inks: Vec<(String, bool)> =
            r["inks"].as_array().unwrap().iter().map(|i| (i["name"].as_str().unwrap().to_string(), i["spot"] == true)).collect();
        assert_eq!(inks.last(), Some(&("Gold".to_string(), true)), "{r}");
        assert_eq!(inks.len(), 5, "the process inks and Gold: {r}");
        assert_eq!(app.ui.separations.as_ref().and_then(|s| s.plate.as_deref()), Some("Gold"));

        // A process ink's name in any case picks it where no spot has that name.
        run_ui(&mut app, "view.separations", &json!({"plate": "cyan"})).unwrap().unwrap();
        assert_eq!(app.ui.separations.as_ref().and_then(|s| s.plate.as_deref()), Some("Cyan"));
        let r = run_ui(&mut app, "view.separations", &json!({"inkLimit": 300})).unwrap().unwrap();
        assert_eq!(r["inkLimit"], 300.0);
        let r = run_ui(&mut app, "view.separations", &json!({"plate": null, "inkLimit": null})).unwrap().unwrap();
        assert_eq!(r["on"], false);
        assert!(app.ui.separations.is_none() && r.get("inks").is_none_or(Value::is_null));
    }

    /// Hidden names resolve against the spread's plates when the canvas has none separated yet (a
    /// spot named `cyan` is not process Cyan), a hidden ink outlives a toggle on a spread that
    /// doesn't print it, and `ui.inspect` reports only the active document's sheet.
    #[test]
    fn hidden_inks_keep_their_plate_across_spreads_and_documents() {
        let mut app = crate::DesignApp::new(designcraft_engine::Session::new(), crate::Services::default());
        app.run("file.new", json!({"pages": 2, "facing": false})).unwrap();
        for (name, m, rect) in [("cyan", 60, [72, 72, 172, 172]), ("Gold", 20, [220, 72, 320, 172])] {
            app.run("swatch.create", json!({"name": name, "spot": true, "color": {"c": 0, "m": m, "y": 80, "k": 10}})).unwrap();
            let id = app.run("frame.create", json!({"spread": 0, "rect": rect})).unwrap()["id"].clone();
            app.run("object.fill", json!({"swatch": name, "ids": [id]})).unwrap();
        }
        app.canvas_rect = Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(400.0, 300.0)));
        app.view_mut().unwrap().zoom = 0.125;
        crate::canvas::go_to_page(&mut app, 0);
        assert!(app.canvas.separations.entries.is_empty(), "nothing separated yet");
        let names = |v: &Value| v.as_array().map(|a| a.iter().filter_map(Value::as_str).map(str::to_string).collect::<Vec<_>>()).unwrap_or_default();

        let r = app.run("view.separations", json!({"hide": ["cyan", "Gold", "cyan"]})).unwrap();
        let shown = names(&r["shown"]);
        assert!(shown.iter().any(|n| n == "Cyan") && !shown.iter().any(|n| n == "cyan" || n == "Gold"), "{r}");
        assert_eq!(names(&r["hidden"]).len(), 2, "each ink hidden once: {r}");

        // Cyan picked, then toggled on a spread that prints neither spot: both stay hidden, and process Cyan is
        // hidden there in its own right.
        app.run("view.separations", json!({"plate": "Cyan"})).unwrap();
        crate::canvas::go_to_page(&mut app, 1);
        let r = app.run("view.separations", json!({"toggle": "Cyan"})).unwrap();
        assert!(!r["inks"].as_array().unwrap().iter().any(|i| i["name"] == "Gold"), "{r}");
        let hidden = names(&r["hidden"]);
        assert!(["Gold", "cyan", "Cyan"].iter().all(|n| hidden.iter().any(|h| h == n)), "{r}");
        // Shown again there, process Cyan comes back while the other spread's spot `cyan` stays hidden.
        let r = app.run("view.separations", json!({"toggle": "Cyan"})).unwrap();
        assert!(names(&r["shown"]).iter().any(|n| n == "Cyan") && names(&r["hidden"]).iter().any(|n| n == "cyan"), "{r}");
        // The hidden list given again with one ink more, as a drag across the eyes gives it, still names that spot.
        let mut hide = names(&r["hidden"]);
        hide.push("Magenta".into());
        let r = app.run("view.separations", json!({"hide": hide})).unwrap();
        assert!(names(&r["shown"]).iter().any(|n| n == "Cyan") && !names(&r["shown"]).iter().any(|n| n == "Magenta"), "{r}");
        crate::canvas::go_to_page(&mut app, 0);
        let back = super::inspect(&app);
        assert!(!names(&back["shown"]).iter().any(|n| n == "cyan"), "{back}");

        // The first document's spot plate is never reported as another document's.
        app.run("view.separations", json!({"plate": "all"})).unwrap();
        let first = super::inspect(&app);
        assert!(names(&first["shown"]).iter().any(|n| n == "cyan"), "{first}");
        app.run("file.new", json!({"pages": 2, "facing": false})).unwrap();
        app.view_mut().unwrap().zoom = 0.125;
        crate::canvas::go_to_page(&mut app, 0);
        let other = super::inspect(&app);
        assert!(other.is_object() && !names(&other["shown"]).iter().any(|n| n == "cyan"), "{other}");
    }

    /// A picked or hidden ink is kept by the name of the plate it named: on a spread that doesn't
    /// print that plate it names nothing, never another ink by the same name in another case.
    #[test]
    fn a_stored_plate_names_its_own_ink_on_every_spread() {
        let mut app = crate::DesignApp::new(designcraft_engine::Session::new(), crate::Services::default());
        app.run("file.new", json!({"pages": 2, "facing": false})).unwrap();
        for (name, m) in [("cyan", 60), ("Gold", 20)] {
            app.run("swatch.create", json!({"name": name, "spot": true, "color": {"c": 0, "m": m, "y": 80, "k": 10}})).unwrap();
        }
        for (spread, rect, swatch) in [
            (0, [72, 72, 172, 172], "cyan"),
            (0, [220, 72, 320, 172], "Gold"),
            (0, [72, 220, 172, 320], "C=100 M=0 Y=0 K=0"),
            (1, [72, 220, 172, 320], "C=100 M=0 Y=0 K=0"),
        ] {
            let id = app.run("frame.create", json!({"spread": spread, "rect": rect})).unwrap()["id"].clone();
            app.run("object.fill", json!({"swatch": swatch, "ids": [id]})).unwrap();
        }
        app.canvas_rect = Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(400.0, 300.0)));
        app.view_mut().unwrap().zoom = 0.125;
        let names = |v: &Value| v.as_array().map(|a| a.iter().filter_map(Value::as_str).map(str::to_string).collect::<Vec<_>>()).unwrap_or_default();

        // The spot `cyan` picked: the spread without it shows the composite, not process Cyan alone.
        crate::canvas::go_to_page(&mut app, 0);
        app.run("view.separations", json!({"plate": "cyan"})).unwrap();
        crate::canvas::go_to_page(&mut app, 1);
        let r = app.run("view.separations", json!({})).unwrap();
        assert_eq!(names(&r["shown"]).len(), r["inks"].as_array().unwrap().len(), "{r}");

        // Gold hidden where it prints, shown again by its PDF name on a spread without it.
        crate::canvas::go_to_page(&mut app, 0);
        app.run("view.separations", json!({"plate": "all", "hide": ["Gold"]})).unwrap();
        crate::canvas::go_to_page(&mut app, 1);
        app.run("view.separations", json!({"toggle": "/Gold"})).unwrap();
        crate::canvas::go_to_page(&mut app, 0);
        let r = app.run("view.separations", json!({})).unwrap();
        assert!(names(&r["shown"]).iter().any(|n| n == "Gold"), "{r}");
    }

    /// A process ink hidden by its PDF name with no document open is hidden in the next document.
    #[test]
    fn a_process_ink_hidden_before_a_document_opens_stays_hidden() {
        let mut app = crate::DesignApp::new(designcraft_engine::Session::new(), crate::Services::default());
        app.run("view.separations", json!({"hide": ["/cyan"]})).unwrap();
        app.run("file.new", json!({})).unwrap();
        let id = app.run("frame.create", json!({"rect": [72, 72, 172, 172]})).unwrap()["id"].clone();
        app.run("object.fill", json!({"swatch": "C=100 M=0 Y=0 K=0", "ids": [id]})).unwrap();
        let r = app.run("view.separations", json!({})).unwrap();
        let shown = r["shown"].as_array().unwrap();
        assert!(!shown.is_empty() && !shown.iter().any(|n| n == "Cyan"), "{r}");
    }

    /// PRE-002, PRE-003, PRE-015: the ink limit and the rich black start exclude each other and are kept while the
    /// preview is off; Overprint Preview is a view of its own only without plates; a refused call changes nothing.
    #[test]
    fn views_exclude_each_other_and_keep_their_percentages() {
        let mut app = crate::DesignApp::new(designcraft_engine::Session::new(), crate::Services::default());
        app.run("file.new", json!({})).unwrap();
        let mut run = |id: &str, params: Value| app.run(id, params);
        let marks = |r: &Value| (r["view"].as_str().unwrap().to_string(), r["inkLimit"].as_f64(), r["richBlack"].as_f64());
        run("view.separations", json!({"inkLimit": 280})).unwrap();
        let r = run("view.separations", json!({"richBlack": 90, "singlePlatesInBlack": false})).unwrap();
        assert_eq!(marks(&r), ("richBlack".into(), None, Some(90.0)));
        for (bad, why) in [
            (json!({"view": "sepia"}), "`view`"),
            (json!({"inkLimit": -5}), "`inkLimit`"),
            (json!({"inkLimit": 1e9}), "`inkLimit`"),
            (json!({"inkLimit": "abc"}), "`inkLimit`"),
            (json!({"richBlack": 49}), "`richBlack`"),
            (json!({"inkLimit": 300, "richBlack": 95}), "not both"),
            (json!({"process": true, "plate": "Cyan"}), "give `process` alone"),
            (json!({"inkLimit": 200, "singlePlatesInBlack": "yes"}), "must be true or false"),
        ] {
            let e = run("view.separations", bad.clone()).unwrap_err();
            assert!(e.contains(why), "{bad}: {e}");
        }
        let r = run("view.separations", json!({"view": "off"})).unwrap();
        assert_eq!((r["on"].clone(), r["singlePlatesInBlack"].clone()), (json!(false), json!(false)));
        let r = run("view.separations", json!({"view": "inkLimit"})).unwrap();
        assert_eq!(marks(&r), ("inkLimit".into(), Some(280.0), None));
        let r = run("view.separations", json!({"view": "richBlack"})).unwrap();
        assert_eq!(marks(&r), ("richBlack".into(), None, Some(90.0)));
        let r = run("view.separations", json!({"richBlack": null})).unwrap();
        assert_eq!(marks(&r), ("separations".into(), None, None));
        let saved = crate::UiState::from_preferences_json(&serde_json::to_vec(&app.ui).unwrap()).unwrap();
        assert!(!saved.separations_single_black && saved.separations.is_none(), "the next start keeps the setting, not the view");
        let mut run = |id: &str, params: Value| app.run(id, params);

        run("view.overprintPreview", json!({})).unwrap();
        assert_eq!(run("view.separations", json!({})).unwrap()["view"], "separations", "the plates stay on screen");
        let r = run("view.separations", json!({"plate": null, "inkLimit": null})).unwrap();
        assert_eq!((r["on"].clone(), r["view"].clone()), (json!(false), json!("overprint")));
        run("view.overprintPreview", json!({})).unwrap();
        assert_eq!(run("view.separations", json!({})).unwrap()["view"], "off");
    }

    /// Two pages, the first with a Gold square, in a canvas that separates on the UI thread as the web's does, so a
    /// request separates its sheet at once and the next frame finds it.
    fn gold_on_the_first_page() -> crate::DesignApp {
        let mut app = crate::DesignApp::new(designcraft_engine::Session::new(), crate::Services::default());
        app.run("file.new", json!({"pages": 2, "facing": false})).unwrap();
        app.run("swatch.create", json!({"name": "Gold", "spot": true, "color": {"c": 0, "m": 20, "y": 80, "k": 10}})).unwrap();
        let id = app.run("frame.create", json!({"spread": 0, "rect": [72, 72, 172, 172]})).unwrap()["id"].clone();
        app.run("object.fill", json!({"swatch": "Gold", "ids": [id]})).unwrap();
        app.canvas_rect = Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(400.0, 300.0)));
        app.view_mut().unwrap().zoom = 0.125;
        crate::canvas::go_to_page(&mut app, 0);
        app.canvas.separations.worker_started = true;
        app
    }

    /// A frame of the canvas with the spreads `visible`, as far as a waiting plate command goes.
    fn canvas_frame(app: &mut crate::DesignApp, visible: &[usize]) {
        app.canvas.separations.frame += 1;
        super::run_asked(app, &egui::Context::default(), visible);
    }

    /// PRE-017, PRE-018: the plate commands turn the preview on and pick by the spread's plate order; one for a spot
    /// the spread doesn't have warns and leaves the view, and none runs without a document.
    #[test]
    fn plate_commands_pick_by_the_spreads_plate_order() {
        let mut empty = crate::DesignApp::new(designcraft_engine::Session::new(), crate::Services::default());
        assert!(empty.run("view.separationsPlate1", json!({})).is_err() && empty.ui.separations.is_none(), "no document");
        let mut app = gold_on_the_first_page();
        for id in ["view.separations", "view.separationsAll", "view.separationsPlate1", "view.separationsPlate5"] {
            assert!(!crate::menus::enabled(&empty, id) && crate::menus::enabled(&app, id), "{id}");
        }
        super::current_sheet(&mut app).unwrap();
        for (id, plate) in [("view.separationsPlate4", "Black"), ("view.separationsPlate5", "Gold"), ("view.separationsAll", "all")] {
            let r = app.run(id, json!({})).unwrap();
            assert_eq!(r["plate"], plate, "{id}: {r}");
            assert_eq!(crate::menus::checked(&app, id, &Value::Null), Some(true), "{id}");
        }
        let view = app.ui.separations.clone();
        let r = app.run("view.separationsPlate6", json!({})).unwrap();
        assert!(r["warning"].as_str().is_some_and(|w| w.contains("no spot plate 2")), "{r}");
        assert_eq!(app.ui.separations, view);
    }

    /// On a spread not separated yet, no plate command holds the window: a process plate shows at once, and a spot's
    /// waits for the sheet without changing anything. From off as from on, a plate the spread lacks then changes
    /// nothing and says so, and one it has shows.
    #[test]
    fn a_spot_plate_command_changes_nothing_until_its_sheet_shows_the_plate() {
        let mut app = gold_on_the_first_page();
        assert_eq!(app.run("view.separationsPlate5", json!({})).unwrap()["waiting"], true);
        assert_eq!(app.run("view.separationsPlate4", json!({})).unwrap()["plate"], "Black");
        assert!(app.canvas.separations.asked.is_none(), "the process plate took its place");
        assert!(app.canvas.separations.entries.is_empty(), "no command separated anything");
        let plate = |app: &crate::DesignApp| app.ui.separations.as_ref().and_then(|sep| sep.plate.clone());
        for start in [json!({"view": "off"}), json!({"plate": "Black"})] {
            for (id, shows) in [("view.separationsPlate6", None), ("view.separationsPlate5", Some("Gold".to_string()))] {
                app.run("view.separations", start.clone()).unwrap();
                app.canvas.separations.entries.clear();
                app.ui.status.clear();
                let before = app.ui.separations.clone();
                app.run(id, json!({})).unwrap();
                canvas_frame(&mut app, &[0]);
                assert_eq!(app.ui.separations, before, "{id} from {start}: waiting changes nothing");
                canvas_frame(&mut app, &[0]);
                if shows.is_some() {
                    assert_eq!(plate(&app), shows, "{id} from {start}");
                } else {
                    assert_eq!(app.ui.separations, before, "{id} from {start}");
                    assert!(app.ui.status.contains("no spot plate 2"), "{id} from {start}: {}", app.ui.status);
                }
            }
        }
    }

    /// A spot plate's command whose spread the canvas doesn't separate, or is no longer nearest the view center, ends
    /// with a notice and picks nothing when the spread comes back.
    #[test]
    fn a_spot_plate_command_ends_when_its_spread_is_out_of_view() {
        for (page, visible) in [(1, vec![0, 1]), (0, vec![])] {
            let mut app = gold_on_the_first_page();
            app.run("view.separationsPlate5", json!({})).unwrap();
            crate::canvas::go_to_page(&mut app, page);
            canvas_frame(&mut app, &visible);
            assert!(app.ui.status.contains("is not separated now"), "page {page}: {}", app.ui.status);
            crate::canvas::go_to_page(&mut app, 0);
            super::current_sheet(&mut app).unwrap();
            canvas_frame(&mut app, &[0]);
            assert!(app.ui.separations.is_none(), "page {page}");
        }
    }

    /// Plates separated under other color settings (another CMYK working space) aren't reused.
    #[test]
    fn plates_of_other_color_settings_are_separated_again() {
        let mut app = crate::DesignApp::new(designcraft_engine::Session::new(), crate::Services::default());
        app.session.execute("file.new", &json!({})).unwrap();
        let first = super::current_sheet(&mut app).unwrap();
        assert!(std::sync::Arc::ptr_eq(&first, &super::current_sheet(&mut app).unwrap()), "the same settings reuse the sheet");
        for e in &mut app.canvas.separations.entries {
            e.key.cms = e.key.cms.wrapping_add(1);
        }
        let again = super::current_sheet(&mut app).unwrap();
        assert!(!std::sync::Arc::ptr_eq(&first, &again), "a sheet of other color settings is separated again");
        assert!(app.canvas.separations.entries.iter().all(|e| e.key.cms == designcraft_color::cms::generation()));
    }

    #[test]
    fn print_settings_respects_saved_no_flatten_and_screen_and_email_migration() {
        let mut app = crate::DesignApp::new(designcraft_engine::Session::new(), crate::Services::default());
        app.run("preset.setDefault", serde_json::json!({"kind": "flattener", "name": "[Low Resolution]"})).unwrap();
        // Unset flatten before any dialog choice falls back to global flattener.
        app.ui.pdf_export.flatten = String::new();
        app.ui.pdf_export.flatten_chosen = false;
        assert_eq!(super::print_settings(&app).flatten.map(|f| f.gradient_ppi), Some(72));
        // Explicit No Flattening choice keeps live transparency despite global flattener = "low".
        app.ui.pdf_export.flatten = String::new();
        app.ui.pdf_export.flatten_chosen = true;
        assert_eq!(super::print_settings(&app).flatten, None);
        // Earlier "Screen and Email" settings with "low" migrate on load to keep live transparency.
        let saved = serde_json::json!({
            "flattener": "low",
            "pdfExport": { "preset": "Screen and Email", "flatten": "low" }
        });
        app.ui = crate::UiState::read_preferences(&serde_json::to_vec(&saved).unwrap()).unwrap().ui;
        assert_eq!(super::print_settings(&app).flatten, None);
    }
}
