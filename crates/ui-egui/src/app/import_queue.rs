//! The files a Place, a drop or a browser's delivery handed over, placed strictly in the order they came. A file whose
//! import options are asked for pauses the queue: OK places it, Cancel skips it, and the files after it go on.

use super::files::{file_name_of, graphic_warnings, is_cursor_image, opens_as_document};
use super::{DesignApp, ImportRequest, ImportedFile, Value, dialogs, json};
use crate::canvas;
use crate::i18n::tr;
use designcraft_engine::file_access::{self, AutomationRoots};
use std::collections::VecDeque;
use std::sync::Arc;

/// The alert of a file that can't be placed.
pub(super) const CANT_PLACE: &str = "Can't Place the File";
/// The alert of a document or book that can't be opened.
pub(super) const CANT_OPEN: &str = "Can't Open the File";
/// The alert when a drop has files of both kinds.
const CANT_OPEN_OR_PLACE: &str = "Can't Open or Place Some Files";
/// The alert of what a placed file could not keep.
const IMPORT_WARNINGS: &str = "Import Warnings";
/// The key of a result with the names of an agent's files that are still to be placed ([`DesignApp::run_imports`]).
const WAITING_FILES: &str = "waitingFiles";
/// What such a result says of them.
const WAITING_NOTE: &str = "The person using the window chose other files first: these are placed after them, once no dialog is open.";
/// The dialog field that names the job a dialog belongs to ([`ImportQueue::owns`]).
pub(crate) const JOB: &str = "job";

/// Where a file's bytes are: at a path, or handed over by the host.
#[derive(Clone, Debug)]
pub(crate) enum Source {
    Path(String),
    Bytes { name: String, bytes: Arc<Vec<u8>> },
}

impl Source {
    /// The file's name, without its folders.
    pub(crate) fn name(&self) -> String {
        match self {
            Self::Path(path) => std::path::Path::new(path).file_name().map_or_else(|| path.clone(), |n| n.to_string_lossy().to_string()),
            Self::Bytes { name, .. } => name.clone(),
        }
    }

    /// The parameters that name the file to a command.
    pub(crate) fn params(&self) -> Value {
        match self {
            Self::Path(path) => json!({"path": path}),
            Self::Bytes { name, bytes } => json!({"name": name, "base64": designcraft_engine::cmd::base64_encode(bytes)}),
        }
    }
}

/// How a file goes into its document.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Way {
    /// As File › Place: into a frame, or into the place cursor.
    Place,
    /// Into the place cursor, after what it holds.
    Load,
    /// At once, into the frame it was dropped on, at the point, or, for text, into a frame of its own.
    Drop,
}

/// Where a file goes.
#[derive(Clone, Debug)]
pub(crate) struct Placement {
    /// The document, with the objects selected when the file was asked for.
    pub(crate) request: Option<ImportRequest>,
    pub(crate) way: Way,
    /// The destination's parameters of `file.place`.
    pub(crate) params: Value,
    /// Placed, the file takes the frame under the pointer from the files dropped with it.
    pub(crate) takes_frame: bool,
}

/// A file waiting for its turn.
pub(crate) struct Entry {
    pub(crate) file: Incoming,
    /// The document of a file given by path; `None`: the one active when its turn comes.
    document: Option<u64>,
    /// The folders the request that named the file is kept to: they apply when its turn comes, however late.
    roots: Option<Arc<AutomationRoots>>,
    /// Its import options are asked for.
    ask: bool,
    /// The file came with others: one that can't be placed is named at the end, not in an alert of its own.
    hold: bool,
    /// The file goes on over an open dialog, as one chosen with File › Place alone does.
    over_dialog: bool,
}

pub(crate) enum Incoming {
    Place {
        path: String,
        append: bool,
        frame: Option<u64>,
        cursor: bool,
    },
    /// Files dropped together have the same `batch`; `several` of them are to be placed.
    Drop {
        path: String,
        pointer: Option<egui::Pos2>,
        batch: u64,
        cursor: bool,
        several: bool,
    },
    Delivered {
        file: ImportedFile,
        append: bool,
    },
}

impl Entry {
    /// The file's name, without its folders.
    fn name(&self) -> String {
        match &self.file {
            Incoming::Place { path, .. } | Incoming::Drop { path, .. } => file_name_of(path).to_string(),
            Incoming::Delivered { file, .. } => file.name.clone(),
        }
    }

    fn delivers_image(&self) -> bool {
        matches!(&self.file, Incoming::Delivered { file, .. } if cursor_image(file))
    }

    /// The path of a picture that loads the place cursor together with its neighbours: of the same drop (`batch`) or
    /// Place, and for the same document.
    fn grouped_path(&self, document: Option<u64>, batch: Option<u64>, roots: Option<&Arc<AutomationRoots>>) -> Option<&str> {
        if self.ask || self.document != document || self.roots.as_ref().map(Arc::as_ptr) != roots.map(Arc::as_ptr) {
            return None;
        }
        match &self.file {
            Incoming::Place { path, cursor: true, .. } if batch.is_none() => Some(path),
            Incoming::Drop { path, cursor: true, batch: own, .. } if batch == Some(*own) => Some(path),
            _ => None,
        }
    }
}

/// The file whose import options are open.
pub(crate) struct Asking {
    job: u64,
    source: Source,
    to: Placement,
    batch: Option<u64>,
    roots: Option<Arc<AutomationRoots>>,
    hold: bool,
}

#[derive(Default)]
pub(crate) struct ImportQueue {
    waiting: VecDeque<Entry>,
    /// How many files had their turn since the queue last ended, with the one whose options are open.
    taken: usize,
    asking: Option<Asking>,
    /// The number of the last dialog opened for a file.
    jobs: u64,
    /// The files left out, each with the title of its alert and the reason, and the warnings about files placed, shown
    /// when the queue ends.
    refused: Vec<(&'static str, String)>,
    warnings: Vec<String>,
    /// How many steps placed or loaded something.
    placed: usize,
    /// The last drop, and the one whose frame a graphic took.
    drops: u64,
    frame_taken: u64,
}

impl ImportQueue {
    /// Whether `d` is the dialog of the file the queue waits for.
    fn owns(&self, d: &dialogs::Dialog) -> bool {
        self.asking.as_ref().is_some_and(|asking| d.fields.get(JOB).and_then(Value::as_u64) == Some(asking.job))
    }

    /// The next file, whose turn it is.
    fn take_next(&mut self) -> Option<Entry> {
        let next = self.waiting.pop_front()?;
        self.taken = self.taken.saturating_add(1);
        Some(next)
    }

    /// Has `entry`, taken last, wait for its turn again.
    fn put_back(&mut self, entry: Entry) {
        self.taken = self.taken.saturating_sub(1);
        self.waiting.push_front(entry);
    }

    /// A number for the next import options dialog.
    pub(crate) fn next_job(&mut self) -> u64 {
        self.jobs = self.jobs.saturating_add(1);
        self.jobs
    }

    /// The files after a document opens go into it.
    pub(super) fn follow_opened_document(&mut self) {
        for next in &mut self.waiting {
            if matches!(next.file, Incoming::Drop { .. }) {
                next.document = None;
            }
        }
    }

    /// Whether no file waits, neither for its turn nor for its options.
    #[cfg(test)]
    pub(crate) fn is_empty(&self) -> bool {
        self.asking.is_none() && self.waiting.is_empty()
    }

    #[cfg(test)]
    pub(crate) fn waiting(&self) -> usize {
        self.waiting.len()
    }

    /// The name of the file whose options are open.
    #[cfg(test)]
    pub(crate) fn asking_name(&self) -> Option<String> {
        self.asking.as_ref().map(|asking| asking.source.name())
    }
}

/// `over`'s keys written into `params`.
pub(super) fn merge(params: &mut Value, over: Value) {
    if let (Some(params), Value::Object(over)) = (params.as_object_mut(), over) {
        params.extend(over);
    }
}

impl DesignApp {
    fn active_uid(&self) -> Option<u64> {
        self.session.active().map(|d| d.uid)
    }

    /// File › Place of the file at `path`. With `append`, a graphic that loads the cursor queues after the ones already
    /// loaded rather than replacing them.
    pub(crate) fn place_path(&mut self, path: &str, append: bool) -> Result<Value, String> {
        self.place_one(path, append, None, self.ui.place_options.show_import_options)
    }

    /// File › Place of the file at `path` into `frame`.
    pub(crate) fn place_path_into(&mut self, path: &str, frame: u64) -> Result<Value, String> {
        self.place_one(path, false, Some(frame), self.ui.place_options.show_import_options)
    }

    fn place_one(&mut self, path: &str, append: bool, frame: Option<u64>, ask: bool) -> Result<Value, String> {
        self.settle_imports();
        // A file that joins the files waiting on a dialog adds to what they load.
        let append = append || self.imports.asking.is_some();
        let file = Incoming::Place { path: path.to_string(), append, frame, cursor: false };
        let (document, roots) = (self.active_uid(), file_access::current());
        self.imports.waiting.push_back(Entry { file, document, roots, ask, hold: false, over_dialog: true });
        self.run_imports()
    }

    /// Place an ordered batch of files, as File › Place with several chosen: every graphic goes to the place cursor,
    /// after what it holds; one file alone goes where [`Self::place_path`] puts it. Images in a row load together. A file
    /// that can't be placed is left out: an alert names each with the reason once the rest is placed. With no file placed
    /// that is the error returned, so automation doesn't carry on as if the batch had loaded. A dialog that is open
    /// already stops the batch. The result is null, or names the files still to be placed.
    pub(crate) fn place_paths(&mut self, paths: Vec<String>) -> Result<Value, String> {
        self.place_batch(paths, self.ui.place_options.show_import_options)
    }

    fn place_batch(&mut self, paths: Vec<String>, ask: bool) -> Result<Value, String> {
        self.settle_imports();
        let several = paths.len() > 1;
        let append = several || self.session.loaded.is_some() || self.imports.asking.is_some();
        let (document, roots) = (self.active_uid(), file_access::current());
        self.imports.waiting.extend(paths.into_iter().map(|path| {
            let cursor = several && is_cursor_image(&path);
            let file = Incoming::Place { path, append, frame: None, cursor };
            Entry { file, document, roots: roots.clone(), ask, hold: several, over_dialog: false }
        }));
        self.run_imports().map(|done| if done.get(WAITING_FILES).is_some() { done } else { Value::Null })
    }

    /// File › Place with Import Options… of the files at `paths`: File › Place with Show Import Options on this once.
    pub(crate) fn place_with_options(&mut self, paths: Vec<String>) -> Result<Value, String> {
        match paths.as_slice() {
            [path] => self.place_one(path, false, None, true),
            _ => self.place_batch(paths, true),
        }
    }

    /// Files dropped on the window together, each with the pointer it was dropped at, handled in the order they came.
    /// Each that isn't an image opens or is placed as [`Self::open_dropped_at`] does at its own pointer. One image is
    /// dropped as that does too; several load the place cursor, each run of them where it came in the order, after any
    /// images it already holds, whatever is under the pointer. Files to place that come together where no place is known
    /// go there too, as several chosen with File › Place do.
    pub fn open_dropped_batch(&mut self, drops: Vec<(String, Option<egui::Pos2>)>) {
        self.settle_imports();
        let images = drops.iter().filter(|(p, _)| is_cursor_image(p)).count() > 1;
        let several = drops.iter().filter(|(p, _)| is_placed(p)).count() > 1;
        // A picture alone that was dropped at no place known: the page shows nothing of it, so the status line does.
        let unseen = matches!(drops.as_slice(), [(path, pointer)] if is_cursor_image(path) && canvas::drop_point(self, *pointer).is_none());
        let waiting = |app: &Self| app.session.loaded.iter().chain(&app.session.loaded_queue).count();
        let before = waiting(self);
        self.imports.drops = self.imports.drops.saturating_add(1);
        let (batch, ask, roots) = (self.imports.drops, self.ui.place_options.show_import_options, file_access::current());
        self.imports.waiting.extend(drops.into_iter().map(|(path, pointer)| {
            let cursor = images && is_cursor_image(&path);
            Entry {
                file: Incoming::Drop { path, pointer, batch, cursor, several },
                document: None,
                roots: roots.clone(),
                ask,
                hold: true,
                over_dialog: false,
            }
        }));
        // Each file that can't be placed has shown its alert.
        let placed = self.run_imports();
        if unseen && waiting(self) > before && placed.is_ok_and(|placed| placed.get("note").is_none()) {
            let message = tr(&self.ui.language, "Image loaded for placement");
            self.status(message);
            if let Some(ctx) = &self.egui_ctx {
                use craft_ui::runtime::access::{Politeness, announce};
                announce(ctx, message, Politeness::Polite);
            }
        }
    }

    /// [`Self::open_dropped`] at the pointer: a graphic dropped on an empty or graphic frame fills it; elsewhere an image
    /// is placed where it lands (or queued when the place cursor holds images), and another graphic's top left lands
    /// where the file was dropped on the canvas; with no place known a graphic goes where File › Place puts it. Text goes
    /// to a new frame on the document page there, or on the one in view.
    pub fn open_dropped_at(&mut self, path: &str, pointer: Option<egui::Pos2>) -> Result<Value, String> {
        self.settle_imports();
        self.imports.drops = self.imports.drops.saturating_add(1);
        let file = Incoming::Drop { path: path.to_string(), pointer, batch: self.imports.drops, cursor: false, several: false };
        self.imports.waiting.push_back(Entry {
            file,
            document: None,
            roots: file_access::current(),
            ask: self.ui.place_options.show_import_options,
            hold: false,
            over_dialog: true,
        });
        self.run_imports()
    }

    /// Queue files the host delivered (a browser's Place or drop). The files to place go to the place cursor when they are
    /// several, whatever is selected.
    pub(super) fn queue_delivered(&mut self, files: Vec<ImportedFile>) {
        let several = files.iter().filter(|f| f.request.purpose == "place" || (f.request.purpose == "drop" && is_placed(&f.name))).count() > 1;
        let append = several || self.imports.asking.is_some();
        let (switch, roots) = (self.ui.place_options.show_import_options, file_access::current());
        self.imports.waiting.extend(files.into_iter().map(|file| {
            let placing = matches!(file.request.purpose.as_str(), "place" | "drop");
            let ask = switch || file.request.options;
            Entry { file: Incoming::Delivered { file, append }, document: None, roots: roots.clone(), ask, hold: placing, over_dialog: false }
        }));
        // What failed is in the status line or an alert.
        let _ = self.run_imports();
    }

    /// Goes on with the files of the person at the keyboard that an agent's request got to ([`Self::run_imports`]). An open
    /// dialog would refuse them, so they wait until it closes.
    pub(super) fn resume_imports(&mut self) {
        let idle = self.imports.asking.is_none() && self.ui.dialog.is_none();
        if idle && !self.imports.waiting.is_empty() && file_access::current().is_none() {
            // What failed is in the status line or an alert.
            let _ = self.run_imports();
        }
    }

    /// Handles the waiting files until one opens its import options or none is left. An agent's request, such as the OK of
    /// the dialog before them, stops at a file the person at the keyboard named: its folders would refuse that file, and
    /// lifting them would read it for the agent. It goes on once the request has ended ([`Self::resume_imports`]). The
    /// result names the agent's own files that wait behind one of the person's. Else the result is the last file's, or the
    /// first error; with nothing but files left out, their reasons.
    pub(crate) fn run_imports(&mut self) -> Result<Value, String> {
        let mut last = Value::Null;
        let mut failed: Option<String> = None;
        while self.imports.asking.is_none()
            && let Some(entry) = self.imports.take_next()
        {
            if entry.roots.is_none() && file_access::current().is_some() {
                self.imports.put_back(entry);
                self.look_again();
                return failed.map_or_else(|| Ok(self.agents_waiting().unwrap_or(last)), Err);
            }
            if self.ui.dialog.is_some() && !entry.over_dialog {
                self.imports.put_back(entry);
                self.refuse_waiting();
                break;
            }
            let name = entry.name();
            let delivered = matches!(entry.file, Incoming::Delivered { .. });
            // Styles, swatches and documents a browser delivers are handled in their turn, but load nothing.
            let placing = entry.hold || !delivered;
            let hold = placing && (entry.hold || !self.imports.waiting.is_empty() || !self.imports.refused.is_empty());
            let stops = matches!(entry.file, Incoming::Place { .. });
            let roots = entry.roots.clone();
            let step = file_access::confine(roots.as_ref(), || self.import_entry(entry));
            let step = if hold { self.hold_refused(step, Some(&name)) } else { step };
            if let Some(asking) = &mut self.imports.asking {
                asking.hold = hold;
            }
            match step {
                Ok(done) => {
                    if !done.is_null() {
                        self.imports.placed = self.imports.placed.saturating_add(usize::from(placing));
                        last = done;
                    }
                    self.hold_warnings();
                }
                Err(e) => {
                    if delivered {
                        self.status(format!("{name}: {e}"));
                    } else if stops {
                        self.imports.waiting.clear();
                    }
                    failed.get_or_insert(e);
                }
            }
        }
        if let Some(asking) = &self.imports.asking {
            // The person's own dialog; that of an agent's file says itself what the files after it wait for.
            let persons = asking.roots.is_none();
            return Ok(self.agents_waiting().filter(|_| persons).unwrap_or(last));
        }
        self.imports.taken = 0;
        let nothing_placed = std::mem::take(&mut self.imports.placed) == 0;
        let refused = std::mem::take(&mut self.imports.refused);
        let warnings = std::mem::take(&mut self.imports.warnings);
        self.show_import_notes(&refused, &warnings);
        match failed {
            Some(e) => Err(e),
            None if nothing_placed && !refused.is_empty() => Err(refused.into_iter().map(|(_, reason)| reason).collect::<Vec<_>>().join("\n")),
            None => Ok(last),
        }
    }

    /// Has the window go on with the files waiting in its next frame.
    fn look_again(&self) {
        if let Some(ctx) = self.egui_ctx.as_ref().filter(|_| !self.imports.waiting.is_empty()) {
            ctx.request_repaint();
        }
    }

    /// The result that names the files the agent of this request has waiting; `None` without any.
    fn agents_waiting(&self) -> Option<Value> {
        let own = file_access::current()?;
        let names: Vec<String> =
            self.imports.waiting.iter().filter(|entry| entry.roots.as_ref().is_some_and(|roots| Arc::ptr_eq(roots, &own))).map(Entry::name).collect();
        (!names.is_empty()).then(|| json!({WAITING_FILES: names, "waitingNote": WAITING_NOTE}))
    }

    /// The alert for the files left out (`refused`) and the `warnings` about the others, or the status line
    /// while another dialog is open.
    fn show_import_notes(&mut self, refused: &[(&'static str, String)], warnings: &[String]) {
        let lines: Vec<&str> = refused.iter().map(|(_, reason)| reason).chain(warnings).map(String::as_str).collect();
        if lines.is_empty() {
            return;
        }
        if self.ui.dialog.is_none() {
            let title = match refused {
                [] => IMPORT_WARNINGS,
                [(first, _), rest @ ..] if rest.iter().all(|(title, _)| title == first) => *first,
                _ => CANT_OPEN_OR_PLACE,
            };
            self.ui.dialog = Some(dialogs::Dialog::new("alert", json!({"title": title, "file": "", "message": lines.join("\n")})));
        } else {
            self.status_announced(lines.join(" "));
        }
    }

    /// `placed` of one step, about the file `name` when it is about one. The alert of a file refused is taken back and the
    /// reason kept, so the files after it go on; null then. An error that showed none (the document has closed) stays one.
    fn hold_refused(&mut self, placed: Result<Value, String>, name: Option<&str>) -> Result<Value, String> {
        match placed {
            Ok(mut done) => {
                // Taken out of the result, which can come here again as part of a longer step.
                if let Some(Value::Array(refused)) = done.as_object_mut().and_then(|done| done.remove("refused")) {
                    self.imports.refused.extend(refused.iter().filter_map(Value::as_str).map(|reason| (CANT_PLACE, reason.to_string())));
                }
                Ok(done)
            }
            Err(e) => match self.ui.dialog.take_if(|d| d.id == "alert") {
                Some(alert) => {
                    self.leave_out(if alert.s("title") == CANT_OPEN { CANT_OPEN } else { CANT_PLACE }, &e, name);
                    Ok(Value::Null)
                }
                None => Err(e),
            },
        }
    }

    /// Keeps why a file was refused for the end of the queue, with the `title` of its alert, and its `name` unless the
    /// reason starts with it.
    fn leave_out(&mut self, title: &'static str, error: &str, name: Option<&str>) {
        // Without the engine's "invalid parameters for `…`: ".
        let reasons = error.split_once("`: ").map_or(error, |(_, reasons)| reasons);
        match name.filter(|name| !reasons.starts_with(*name)) {
            Some(name) => self.imports.refused.push((title, format!("{name}: {reasons}"))),
            None => self.imports.refused.extend(reasons.lines().map(|reason| (title, reason.to_string()))),
        }
    }

    /// Keeps the warnings about placed text or a document for the end while more files wait: their alert would stop them.
    fn hold_warnings(&mut self) {
        if self.imports.waiting.is_empty() && self.imports.warnings.is_empty() {
            return;
        }
        if let Some(d) = self.ui.dialog.take_if(|d| d.id == "alert" && d.s("title") == IMPORT_WARNINGS) {
            self.imports.warnings.push(format!("{}: {}", d.s("file"), d.s("message")));
        }
    }

    /// Lets the waiting files go, with why in the status line: a dialog is open. An agent's request leaves those of the
    /// person at the keyboard waiting.
    fn refuse_waiting(&mut self) {
        let agent = file_access::current().is_some();
        let (waiting, kept): (VecDeque<Entry>, VecDeque<Entry>) =
            std::mem::take(&mut self.imports.waiting).into_iter().partition(|entry| !agent || entry.roots.is_some());
        self.imports.waiting = kept;
        let images = waiting.iter().filter(|entry| entry.delivers_image()).count();
        for entry in waiting {
            let lang = &self.ui.language;
            let message = match &entry.file {
                Incoming::Delivered { .. } if images > 1 && entry.delivers_image() => {
                    tr(lang, "Image import cancelled while a dialog is open").to_string()
                }
                Incoming::Delivered { file, .. } => {
                    tr(lang, "{name}: import cancelled while a dialog is open; choose the file again").replace("{name}", &file.name)
                }
                _ => tr(lang, "Place cancelled while a dialog is open").to_string(),
            };
            self.status(message);
        }
    }

    /// Takes the files that load the place cursor with the one before them.
    fn take_group(&mut self, first: String, document: Option<u64>, batch: Option<u64>, roots: Option<&Arc<AutomationRoots>>) -> Vec<Value> {
        let mut files = vec![json!({"path": first})];
        while let Some(path) = self.imports.waiting.front().and_then(|next| next.grouped_path(document, batch, roots)).map(str::to_string) {
            self.imports.take_next();
            files.push(json!({"path": path}));
        }
        files
    }

    fn import_entry(&mut self, entry: Entry) -> Result<Value, String> {
        let Entry { file, document, roots, ask, .. } = entry;
        // Making a document active empties another one's place cursor.
        if document.is_some() && document != self.active_uid() {
            self.activate_import_target(&ImportRequest { purpose: "place".into(), target: document, ..Default::default() })?;
        }
        let to = |way: Way, params: Value| Placement {
            request: document.map(|uid| ImportRequest { purpose: "place".into(), target: Some(uid), ..Default::default() }),
            way,
            params,
            takes_frame: false,
        };
        match file {
            Incoming::Place { path, cursor: true, .. } if !ask => {
                let files = self.take_group(path, document, None, roots.as_ref());
                self.load_place_cursor(files)
            }
            Incoming::Place { path, cursor: true, .. } => self.place_or_ask(Source::Path(path), to(Way::Load, json!({})), ask),
            Incoming::Place { path, append, frame, .. } => {
                self.place_or_ask(Source::Path(path), to(Way::Place, json!({"append": append, "frame": frame})), ask)
            }
            Incoming::Drop { path, batch, cursor: true, .. } if !ask => {
                let files = self.take_group(path, document, Some(batch), roots.as_ref());
                self.load_place_cursor(files)
            }
            Incoming::Drop { path, cursor: true, .. } => {
                let request = self.active_uid().map(|uid| ImportRequest { purpose: "drop".into(), target: Some(uid), ..Default::default() });
                self.place_or_ask(Source::Path(path), Placement { request, ..to(Way::Load, json!({})) }, ask)
            }
            Incoming::Drop { path, pointer, batch, several, .. } => {
                // Where no place is known, several files go to the place cursor and leave the frame selected alone.
                let mut frame_free = self.imports.frame_taken != batch && (!several || canvas::drop_point(self, pointer).is_some());
                let placed = self.place_dropped(&path, pointer, &mut frame_free, ask);
                if !frame_free {
                    self.imports.frame_taken = batch;
                }
                if let Some(asking) = &mut self.imports.asking {
                    asking.batch = Some(batch);
                }
                placed
            }
            Incoming::Delivered { file, append } => self.import_delivered(file, append, ask),
        }
    }

    /// Imports a delivered file. Images for the same document in a row load the place cursor together.
    fn import_delivered(&mut self, file: ImportedFile, append: bool, ask: bool) -> Result<Value, String> {
        let mut group = vec![];
        if !ask && cursor_image(&file) {
            let same = |next: &Entry| match &next.file {
                Incoming::Delivered { file: next, .. } => {
                    cursor_image(next) && next.request.target == file.request.target && next.request.purpose == file.request.purpose
                }
                _ => false,
            };
            while self.imports.waiting.front().is_some_and(same) {
                if let Some(Entry { file: Incoming::Delivered { file, .. }, .. }) = self.imports.take_next() {
                    group.push(file);
                }
            }
        }
        if !group.is_empty() {
            // The status line says so when the document has closed.
            if self.activate_import_target(&file.request).is_err() {
                return Ok(Value::Null);
            }
            let sources = std::iter::once(file)
                .chain(group)
                .map(|f| json!({"name": f.name, "base64": designcraft_engine::cmd::base64_encode(&f.bytes)}))
                .collect();
            return self.load_place_cursor(sources);
        }
        let append = append || self.imports.placed > 0;
        self.import_file(file, append, ask)
    }

    /// `place.load` of `files` (`{path}` or `{name, base64}` each), queued after the images already loaded. An image that
    /// can't be read gets an alert, as a placed one does.
    fn load_place_cursor(&mut self, files: Vec<Value>) -> Result<Value, String> {
        let loaded = self.place_file(Way::Load, json!({"files": files}), String::new());
        // The reasons name the files, as they are several.
        self.hold_refused(loaded, None)
    }

    /// Places `source`, or opens its import options first when they are asked for and it has some.
    pub(super) fn place_or_ask(&mut self, source: Source, to: Placement, ask: bool) -> Result<Value, String> {
        // The frame of Replace Image takes a picture and nothing else: a text file or document is refused, not asked about.
        let into_frame = to.way == Way::Place && to.params.get("frame").is_some_and(|frame| !frame.is_null());
        if !ask || (into_frame && self.is_text_or_document(&source)) {
            return self.place_unasked(&source, &to);
        }
        if let Some(dialog) = self.text_import_dialog(&source) {
            self.ask(dialog, source, to);
            return Ok(Value::Null);
        }
        // Placing says in an alert why a file can't be read.
        let Ok(info) = self.session.execute("import.inspect", &source.params()) else { return self.place_unasked(&source, &to) };
        if info["options"] != true {
            let placed = self.place_unasked(&source, &to)?;
            let message = tr(&self.ui.language, "{name}: no import options for this format").replace("{name}", &source.name());
            self.status_announced(message);
            return Ok(placed);
        }
        let target = to.request.as_ref().and_then(|request| request.target);
        let dialog = dialogs::graphic_import::place_dialog(&self.ui.place_options, &source, info, target);
        self.ask(dialog, source, to);
        Ok(Value::Null)
    }

    /// Opens `dialog` for `source`; the files after it wait.
    fn ask(&mut self, mut dialog: dialogs::Dialog, source: Source, to: Placement) {
        let job = self.imports.next_job();
        dialog.fields.insert(JOB.into(), json!(job));
        if dialog.id == dialogs::graphic_import::ID {
            self.import_preview = Some(dialogs::graphic_import::Preview::new(job, Some(source.clone())));
        }
        // The files after it go to the document they came for, whichever is active by then.
        let document = self.active_uid();
        for next in &mut self.imports.waiting {
            if !matches!(next.file, Incoming::Delivered { .. }) {
                next.document = next.document.or(document);
            }
        }
        self.imports.asking = Some(Asking { job, source, to, batch: None, roots: file_access::current(), hold: false });
        self.ui.dialog = Some(dialog);
    }

    /// A dialog for the file at `path` opened by a script, which waits for its OK as a chosen file's does. `false`: the
    /// file can't be read, so nothing waits.
    pub(crate) fn ask_scripted(&mut self, path: &str, fields: &serde_json::Map<String, Value>) -> bool {
        let source = Source::Path(path.to_string());
        let Ok(info) = self.session.execute("import.inspect", &source.params()) else { return false };
        let to = self.scripted_placement(fields);
        let target = to.request.as_ref().and_then(|request| request.target);
        let mut dialog = dialogs::graphic_import::place_dialog(&self.ui.place_options, &source, info, target);
        dialog.fields.extend(fields.iter().filter(|(key, _)| key.as_str() != "info" && key.as_str() != JOB).map(|(k, v)| (k.clone(), v.clone())));
        self.ask(dialog, source, to);
        true
    }

    /// Where a dialog opened over `fields` alone places its file: `target` (a document's uid), `append` and `frame`.
    fn scripted_placement(&self, fields: &serde_json::Map<String, Value>) -> Placement {
        let target = fields.get("target").and_then(Value::as_u64).or_else(|| self.active_uid());
        Placement {
            request: target.map(|uid| ImportRequest { purpose: "place".into(), target: Some(uid), ..Default::default() }),
            way: Way::Place,
            params: json!({"append": fields.get("append").and_then(Value::as_bool) == Some(true), "frame": fields.get("frame")}),
            takes_frame: false,
        }
    }

    /// Places `source` with the crop last chosen for its format; a file of several pages gives its first, and the status
    /// line says how to choose others.
    pub(super) fn place_unasked(&mut self, source: &Source, to: &Placement) -> Result<Value, String> {
        let paged = self.paged_file(source);
        let crop = paged.and_then(|(artboards, _)| self.ui.place_options.last_crop(artboards));
        let choices = crop.map_or(json!({}), |crop| json!({"import": {"crop": crop.name()}}));
        let placed = self.place_at(source, to, choices, 1)?;
        let artboards = paged.is_some_and(|(artboards, _)| artboards);
        // A layout document says how many pages it has.
        let on_offer = || placed["documentPages"].as_u64().filter(|_| is_document(source)).and_then(|n| usize::try_from(n).ok());
        if let Some(pages) = paged.map(|(_, pages)| pages).or_else(on_offer).filter(|pages| *pages > 1) {
            let message = if artboards {
                "{name}: placed artboard 1 of {pages}. Show Import Options chooses artboards."
            } else {
                "{name}: placed page 1 of {pages}. Show Import Options chooses pages."
            };
            let message = tr(&self.ui.language, message).replace("{pages}", &pages.to_string()).replace("{name}", &source.name());
            let message = match graphic_warnings("file.place", &placed, &self.ui.language) {
                Some(warnings) => format!("{message} {warnings}"),
                None => message,
            };
            self.status_announced(message);
        }
        Ok(placed)
    }

    /// Whether `source` is an .ai file with artboards rather than a PDF, and how many pages it has; `None` for any other
    /// file and for one that can't be read.
    fn paged_file(&self, source: &Source) -> Option<(bool, usize)> {
        use craft_file_formats::Format;
        let (artboards, pages) = match source {
            Source::Path(path) => {
                let lower = path.to_ascii_lowercase();
                let artboards = lower.ends_with(".ai");
                if !artboards && !lower.ends_with(".pdf") {
                    return None;
                }
                let bytes = self.services.read.as_ref()?(path.as_str()).ok()?;
                (artboards, designcraft_render::is_pdf(&bytes).then(|| designcraft_render::pdf_page_count(&bytes))?)
            }
            Source::Bytes { name, bytes } => {
                let artboards = match craft_file_formats::detect(name, bytes) {
                    Some(Format::Pdf) => false,
                    Some(Format::Illustrator) => true,
                    _ => return None,
                };
                (artboards, designcraft_render::is_pdf(bytes).then(|| designcraft_render::pdf_page_count(bytes))?)
            }
        };
        Some((artboards, pages?))
    }

    /// Places `source` into the active document with the import `choices`, which take `pages` of its pages.
    fn place_at(&mut self, source: &Source, to: &Placement, choices: Value, pages: usize) -> Result<Value, String> {
        let mut params = to.params.clone();
        let mut way = to.way;
        // Several pages have no single place on the page: they wait in the place cursor.
        if way == Way::Drop && pages > 1 && params.get("frame").is_none_or(Value::is_null) {
            (way, params) = (Way::Load, json!({}));
        }
        merge(&mut params, source.params());
        merge(&mut params, choices);
        if way == Way::Load {
            params = json!({"files": [params]});
        }
        self.place_file(way, params, source.name())
    }

    /// The file whose import options `d` holds, when the queue waits for them.
    pub(crate) fn import_source(&self, d: &dialogs::Dialog) -> Option<Source> {
        self.imports.asking.as_ref().filter(|_| self.imports.owns(d)).map(|asking| asking.source.clone())
    }

    /// `import.inspect` of `source`, the file `d` is about, as it is now.
    pub(crate) fn inspect_again(&mut self, d: &dialogs::Dialog, source: &Source) -> Result<Value, String> {
        let roots = self.imports.asking.as_ref().filter(|_| self.imports.owns(d)).and_then(|asking| asking.roots.clone());
        file_access::confine(roots.as_ref(), || self.session.execute("import.inspect", &source.params())).map_err(|e| e.to_string())
    }

    /// OK of the import options `d`: places its file with `choices` in the document it was asked for, `pages` of its
    /// pages. A dialog that no waiting file opened places the file its fields name. A refusal keeps the file waiting;
    /// [`Self::go_on`] or [`Self::go_on_without`] follows.
    pub(crate) fn place_asked(&mut self, d: &dialogs::Dialog, choices: Value, pages: usize) -> Result<Value, String> {
        let asking = if self.imports.owns(d) { self.imports.asking.take() } else { None };
        let Some(asking) = asking else {
            let to = self.scripted_placement(&d.fields);
            if let Some(request) = &to.request {
                self.activate_import_target(request)?;
            }
            return self.place_at(&Source::Path(d.s("path")), &to, choices, pages);
        };
        let activated = asking.to.request.as_ref().map_or(Ok(()), |request| self.activate_import_target(request));
        let place = || self.place_at(&asking.source, &asking.to, choices, pages);
        match activated.and_then(|()| file_access::confine(asking.roots.as_ref(), place)) {
            Ok(placed) => {
                self.imports.placed = self.imports.placed.saturating_add(1);
                if let Some(batch) = asking.batch.filter(|_| asking.to.takes_frame) {
                    self.imports.frame_taken = batch;
                }
                self.hold_warnings();
                Ok(placed)
            }
            Err(e) => {
                self.imports.asking = Some(asking);
                Err(e)
            }
        }
    }

    /// After a file asked about is `placed`: the files that waited for it. The error of one that can't be placed is
    /// returned, so automation doesn't carry on as if all had loaded; the result names an agent's files still to be placed.
    pub(crate) fn go_on(&mut self, mut placed: Value) -> Result<Value, String> {
        self.import_preview = None;
        let rest = self.run_imports()?;
        if rest.get(WAITING_FILES).is_some() {
            if placed.is_object() {
                merge(&mut placed, rest);
            } else {
                placed = rest;
            }
        }
        Ok(placed)
    }

    /// After a file asked about could not be placed (`error`): one that came with others is left out and they go on, one
    /// alone keeps its alert. An error that showed no alert ends the queue: the document has closed. Always `error`, so
    /// automation knows.
    pub(crate) fn go_on_without(&mut self, error: String) -> Result<Value, String> {
        self.import_preview = None;
        let alert = self.ui.dialog.as_ref().is_some_and(|d| d.id == "alert");
        // A dialog no file of the queue opened: the files waiting have nothing to do with it.
        let Some(asking) = self.imports.asking.take() else { return Err(error) };
        if alert && (asking.hold || !self.imports.waiting.is_empty()) {
            self.ui.dialog = None;
            self.leave_out(CANT_PLACE, &error, Some(&asking.source.name()));
            // A file after it that can't be placed is named with it.
            let _ = self.run_imports();
        } else {
            self.end_imports();
        }
        Err(error)
    }

    /// Cancel of the dialog `d`: a file's import options skip that file, and the files after it go on. Any other dialog
    /// is [`Self::other_dialog_closed`].
    pub(crate) fn import_dialog_cancelled(&mut self, d: Option<&dialogs::Dialog>) {
        if d.is_some_and(|d| self.imports.owns(d)) {
            self.imports.asking = None;
            self.import_preview = None;
            // A file after it that can't be placed has shown its alert.
            let _ = self.run_imports();
        } else {
            self.other_dialog_closed();
        }
    }

    /// A dialog that no file of the queue opened closes, or takes the place of the one that is open. A queue that waits
    /// for import options has lost their dialog to it, and ends. Files that wait for the window go on once no dialog is
    /// open.
    pub(crate) fn other_dialog_closed(&mut self) {
        if self.imports.asking.is_some() {
            self.end_imports();
        }
        self.look_again();
    }

    /// Which file of how many `d` asks about, counted from 1, when it is one of several that came or wait together.
    pub(crate) fn import_turn(&self, d: &dialogs::Dialog) -> Option<(usize, usize)> {
        let turn = self.imports.taken;
        let count = turn.saturating_add(self.imports.waiting.len());
        (self.imports.owns(d) && turn > 0 && count > 1).then_some((turn, count))
    }

    /// Whether `d` is the dialog a waiting file opened.
    pub(crate) fn owns_import_dialog(&self, d: &dialogs::Dialog) -> bool {
        self.imports.owns(d)
    }

    /// Lets every waiting file go, with its bytes. The dialog that is open keeps the file it holds: `release_preview` frees
    /// that once the dialog is gone.
    pub(crate) fn end_imports(&mut self) {
        self.imports =
            ImportQueue { jobs: self.imports.jobs, drops: self.imports.drops, frame_taken: self.imports.frame_taken, ..Default::default() };
    }

    /// Ends the queue when the dialog it waits for is gone or replaced, or the document its file is for has closed.
    pub(crate) fn settle_imports(&mut self) {
        let Some(asking) = &self.imports.asking else { return };
        let owned = self.ui.dialog.as_ref().is_some_and(|d| self.imports.owns(d));
        let target = asking.to.request.as_ref().and_then(|request| request.target);
        let open = target.is_none_or(|uid| self.session.documents().iter().any(|d| d.uid == uid));
        if owned && open {
            return;
        }
        let waiting = !self.imports.waiting.is_empty();
        self.end_imports();
        if !open {
            if owned {
                self.ui.dialog = None;
            }
            self.status(tr(&self.ui.language, "Import cancelled: the originating document has closed"));
        } else if waiting && self.ui.dialog.is_some() {
            self.status(tr(&self.ui.language, "Place cancelled while a dialog is open"));
        }
    }

    /// The Import Options of a Word or RTF file, or the Spreadsheet Import Options of a workbook; `None` for any other
    /// file and for one that can't be read, which placing says in an alert.
    fn text_import_dialog(&mut self, source: &Source) -> Option<dialogs::Dialog> {
        use craft_file_formats::Format;
        let (name, bytes) = match source {
            Source::Path(path) => (path.as_str(), None),
            Source::Bytes { name, bytes } => (name.as_str(), Some(bytes.clone())),
        };
        let held = bytes.as_deref().map_or(&[][..], Vec::as_slice);
        if self.is_spreadsheet(name, bytes.as_deref()) {
            return self.spreadsheet_dialog(name, source);
        }
        if !matches!(craft_file_formats::detect(name, held), Some(Format::Docx | Format::Rtf)) {
            return None;
        }
        let info = self.run("place.styles", source.params()).ok()?;
        Some(dialogs::Dialog::new(
            "importOptions",
            json!({"path": name, "styles": info["paragraph"], "charStyles": info["character"], "conflicts": info["conflicts"], "styleConflicts": "useExisting", "removeStyles": false, "map": {}}),
        ))
    }

    /// Whether `source` is text, a spreadsheet or a layout document, by its name or its content.
    fn is_text_or_document(&self, source: &Source) -> bool {
        let (name, bytes) = match source {
            Source::Path(path) => (path.as_str(), None),
            Source::Bytes { name, bytes } => (name.as_str(), Some(&**bytes)),
        };
        designcraft_textimport::is_text_file(name) || is_document(source) || self.is_spreadsheet(name, bytes)
    }

    /// Is the file a workbook: by its name (`.xlsx`, `.xls`, `.ods`), or, for a name that says nothing about its format, by
    /// its content (`bytes`, else read from the path `name`), as the importer tells?
    fn is_spreadsheet(&self, name: &str, bytes: Option<&Vec<u8>>) -> bool {
        if designcraft_textimport::is_spreadsheet(name, &[]) {
            return true;
        }
        if let Some(bytes) = bytes {
            return designcraft_textimport::is_spreadsheet(name, bytes);
        }
        if craft_file_formats::detect(name, &[]).is_some() {
            return false;
        }
        self.services.read.as_ref().and_then(|read| read(name).ok()).is_some_and(|bytes| designcraft_textimport::is_spreadsheet(name, &bytes))
    }

    /// Spreadsheet Import Options of the workbook `source`, with the reference application's choices: the first visible
    /// worksheet and its used range, a formatted table, 3 decimal places and the typographer's quotes preference.
    fn spreadsheet_dialog(&mut self, name: &str, source: &Source) -> Option<dialogs::Dialog> {
        let info = self.run("place.sheets", source.params()).ok()?;
        let sheets = info["sheets"].as_array().cloned().unwrap_or_default();
        let first = sheets.iter().find(|s| s["hidden"] != true).or(sheets.first());
        let sheet = first.and_then(|s| s["name"].as_str()).unwrap_or_default();
        let range = first.and_then(|s| s["usedRange"].as_str()).unwrap_or_default();
        let can_hidden = info["hiddenCells"] == true;
        let can_pictures = info["pictures"] == true;
        let mut dialog = dialogs::Dialog::new(
            "spreadsheetImportOptions",
            json!({
                "path": name,
                "format": info["format"],
                "sheets": sheets,
                "names": info["names"],
                "canFormat": info["formatting"] == true,
                "canPictures": can_pictures,
                "canHidden": can_hidden,
                "sheet": sheet,
                "range": range,
                // A format that can't tell hidden rows places them all, and the disabled box says so.
                "hidden": !can_hidden,
                "table": designcraft_doc::SheetTable::Formatted.name(),
                "tableStyle": designcraft_doc::BASIC_TABLE,
                "align": designcraft_doc::SheetAlign::Current.name(),
                "pictures": can_pictures,
                "decimals": 3,
                "quotes": self.session.prefs.typographers_quotes,
            }),
        );
        // The workbook places into the document active now; OK in another one is refused.
        dialog.document = self.session.active().map(|st| (st.uid, st.identity_epoch));
        Some(dialog)
    }
}

/// Whether `source` is a layout document, by its name or its content.
fn is_document(source: &Source) -> bool {
    use craft_file_formats::Format;
    let format = match source {
        Source::Path(path) => craft_file_formats::detect(path, &[]),
        Source::Bytes { name, bytes } => craft_file_formats::detect(name, bytes),
    };
    matches!(format, Some(Format::DesignCraft | Format::DesignCraftJson | Format::Idml | Format::Indd))
}

/// Whether a dropped file is placed rather than opened or loaded, by its name.
fn is_placed(name: &str) -> bool {
    !opens_as_document(name)
        && !designcraft_engine::cmd::book::is_book_file(name)
        && !crate::panels::library::is_library_file(name)
        && craft_file_formats::detect(name, &[]) != Some(craft_file_formats::Format::Ase)
}

/// Whether a delivered file is an image that can wait in the place cursor, by its name or its content.
pub(super) fn cursor_image(file: &ImportedFile) -> bool {
    matches!(file.request.purpose.as_str(), "place" | "drop")
        && !file.name.to_ascii_lowercase().ends_with(".pdf")
        && (is_cursor_image(&file.name) || designcraft_render::image_size(&file.bytes).is_some())
}
