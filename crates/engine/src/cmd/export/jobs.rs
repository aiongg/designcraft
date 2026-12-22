//! Background exports: an export command run on its own thread against a snapshot of the document.
//!
//! `background: true` on an export command (those [`runs_in_background`] names) queues a job and
//! returns `{job}` at once. One job runs at a time, in the order they were started. The command
//! itself is the same one a direct call runs: the job gives it a session that holds the snapshot
//! ([`crate::snapshot`]), the colour settings and the file access of the thread that started it.
//!
//! A command tells the job how far it is with [`step`], which is also where it stops when the job
//! is cancelled. The files it writes through `crate::io::write_file` are kept aside in temporary
//! files and put in place together after it has succeeded. Between the two the job either accepts
//! that it was cancelled or starts saving, in one step under one lock: a cancel that was accepted
//! never leaves a file, and one that comes later is refused.
//!
//! The web has no threads: the job runs before the command returns.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};

use serde::Serialize;
use serde_json::{Value, json};

use crate::cmd::{CommandSpec, bad};
use crate::snapshot::Snapshot;
use crate::{EngineError, Result, Session};

/// Finished jobs remembered; the oldest goes first. One that failed stays until it is dismissed: nobody may have seen it.
const MAX_FINISHED: usize = 50;

const CANCELLED: &str = "export cancelled";

/// How far an export is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Preparing,
    /// About to write page (or image, or chapter) `number` of `of`, from 1.
    Page {
        number: usize,
        of: usize,
    },
    /// The pages are done; the file is being put together.
    Finishing,
}

/// What stopped an export, which decides the help its message offers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExportErrorKind {
    Write,
    Memory,
    Image,
    Font,
    Layout,
    Standard,
    Cancelled,
    Other,
}

/// What may help after a failed export, most useful first: ids of the interface's hint texts.
/// `paged`: the format has pages to choose from, `pdf`: it is a PDF.
pub fn hints(kind: ExportErrorKind, pdf: bool, paged: bool) -> Vec<&'static str> {
    let (page, preset) = (paged.then_some("pageRange"), pdf.then_some("preset"));
    let all = match kind {
        ExportErrorKind::Cancelled => [None; 4],
        ExportErrorKind::Write => [Some("folder"), None, None, None],
        ExportErrorKind::Memory => [page, Some("memory"), preset, None],
        ExportErrorKind::Image => [page, Some("images"), preset, None],
        ExportErrorKind::Font => [page, Some("fonts"), preset, None],
        ExportErrorKind::Layout => [page, preset, Some("idml"), None],
        ExportErrorKind::Standard => [page, preset, Some("standard"), None],
        ExportErrorKind::Other => [page, preset.or(Some("idml")), None, None],
    };
    all.into_iter().flatten().collect()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum JobState {
    Queued,
    Running,
    /// Its files are being put in place: too late to cancel.
    Saving,
    Done,
    Failed,
    Cancelled,
}

impl JobState {
    pub fn finished(self) -> bool {
        matches!(self, JobState::Done | JobState::Failed | JobState::Cancelled)
    }
}

/// `done` of `total` pages, with `label` in English (`Page 3 of 12`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct JobProgress {
    pub done: usize,
    pub total: usize,
    pub label: String,
}

impl JobProgress {
    fn at(step: Step) -> Self {
        match step {
            Step::Preparing => Self { done: 0, total: 0, label: "Preparing".into() },
            Step::Page { number, of } => Self { done: number.saturating_sub(1), total: of, label: format!("Page {number} of {of}") },
            Step::Finishing => Self { done: 1, total: 1, label: "Writing".into() },
        }
    }
}

/// One background export, as `file.export.job` reports it.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct JobInfo {
    pub id: u64,
    /// The command that runs.
    pub command: &'static str,
    /// The format's id in `file.export.formats`.
    pub format: &'static str,
    /// The output file's name.
    pub title: String,
    pub document_uid: u64,
    pub state: JobState,
    /// Asked to stop, which it does at its next step.
    pub cancelling: bool,
    pub progress: JobProgress,
    pub path: String,
    /// Bytes written, over all files.
    pub bytes: Option<u64>,
    pub warnings: Vec<String>,
    pub error: Option<String>,
    /// The page (1-based position in the export) it failed on, when known.
    pub failed_page: Option<usize>,
    /// That page as the document names it (`iv`, `6–7`), when the writer said so.
    pub failed_page_name: Option<String>,
    /// The image or font at fault, when known.
    pub failed_item: Option<String>,
    pub hints: Vec<&'static str>,
    /// Unix time in seconds.
    pub started_at: Option<f64>,
    pub finished_at: Option<f64>,
    /// The command wrote nothing and wants an answer first; `result` says which.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub needs_decision: bool,
    /// What the command returned.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub result: Option<Value>,
}

/// A job as its thread writes it and the session reads it. One lock guards all of it, so a cancel
/// and the start of saving can't both win.
struct Shared(Mutex<JobInfo>);

impl Shared {
    fn lock(&self) -> MutexGuard<'_, JobInfo> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Records `step`; false when the job has been cancelled.
    fn step(&self, step: Step) -> bool {
        let mut info = self.lock();
        if info.cancelling {
            return false;
        }
        info.progress = JobProgress::at(step);
        true
    }

    /// The last point where a cancel counts; false when there was one.
    fn start_saving(&self) -> bool {
        let mut info = self.lock();
        if info.cancelling {
            return false;
        }
        info.state = JobState::Saving;
        info.progress = JobProgress::at(Step::Finishing);
        true
    }

    fn finish(&self, end: End) {
        let mut info = self.lock();
        // It was accepted, whatever the writer made of it: an error, a question.
        let end = if info.cancelling { End::Cancelled } else { end };
        info.finished_at = now();
        info.cancelling = false;
        match end {
            End::Done(result) => {
                let files = result["files"].as_array().map(|f| f.iter().filter_map(|f| f["bytes"].as_u64()).sum::<u64>());
                info.bytes = result["bytes"].as_u64().or(files);
                info.warnings = result["warnings"].as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_owned).collect();
                info.needs_decision = result["needsDecision"] == true;
                info.state = if info.needs_decision { JobState::Failed } else { JobState::Done };
                if info.needs_decision {
                    info.error = Some("nothing was written: the export needs a decision first, see `result`".into());
                }
                info.result = Some(result);
            }
            End::Failed { error, failure } => {
                let spec = super::command::by_id(info.format);
                info.state = JobState::Failed;
                if let Some((number, name)) = failure.page.filter(|_| failure.kind != ExportErrorKind::Write) {
                    info.failed_page = Some(number);
                    info.failed_page_name = Some(name).filter(|n| !n.is_empty());
                }
                info.hints = hints(failure.kind, spec.is_some_and(|f| f.is_pdf()), spec.is_some_and(|f| f.paged));
                info.failed_item = failure.item;
                info.error = Some(error);
            }
            End::Cancelled => info.state = JobState::Cancelled,
        }
    }
}

enum End {
    Done(Value),
    Failed { error: String, failure: Failure },
    Cancelled,
}

struct Failure {
    kind: ExportErrorKind,
    page: Option<(usize, String)>,
    item: Option<String>,
}

/// Unix time in seconds; the web has no clock here.
fn now() -> Option<f64> {
    #[cfg(not(target_arch = "wasm32"))]
    return std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).ok().map(|d| d.as_secs_f64());
    #[cfg(target_arch = "wasm32")]
    None
}

// ---------- open documents and files being written ----------

/// The files of the open documents, and those unfinished jobs are about to write. An export never
/// replaces an open document's file behind its back, whichever comes first: a document neither
/// opens from nor is saved to a file a job is to write ([`claim`]), and a job stops at a file that
/// is open ([`Files::take`]). One lock guards both lists.
#[derive(Default)]
struct Files {
    open: Vec<PathBuf>,
    /// The paths `open` was made from. `None`: a file has been claimed since.
    named: Option<Vec<String>>,
    /// By job. A job of several files adds each when it makes it.
    writing: Vec<(u64, PathBuf)>,
}

impl Files {
    /// Notes that job `id` writes `path`, unless that is an open document's file.
    fn take(&mut self, id: u64, path: &Path) -> std::result::Result<(), String> {
        let path = real(path);
        if self.open.iter().any(|open| same_file(open, &path)) {
            return Err(format!("{}: a document opened from this file is open: export to another one", path.display()));
        }
        if !self.writing.iter().any(|(job, p)| *job == id && *p == path) {
            self.writing.push((id, path));
        }
        Ok(())
    }
}

/// One spelling for a file: links followed as far as it exists.
fn real(path: &Path) -> PathBuf {
    let absolute = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
    let real = |p: &Path| std::fs::canonicalize(p).ok();
    real(&absolute).or_else(|| Some(real(absolute.parent()?)?.join(absolute.file_name()?))).unwrap_or(absolute)
}

/// Whether two real paths lead to one file, also where they are spelled in different case.
fn same_file(a: &Path, b: &Path) -> bool {
    #[cfg(not(target_arch = "wasm32"))]
    let same = {
        let target = |path: &Path| crate::io::WriteTarget { path: path.to_path_buf(), existed: true };
        crate::io::same_existing_write_file(&target(a), &target(b))
    };
    #[cfg(target_arch = "wasm32")]
    let same = false;
    a == b || same
}

fn lock(files: &Mutex<Files>) -> MutexGuard<'_, Files> {
    files.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Called where a document gets the file `path`, opened or about to be written: refused for one an
/// unfinished export is to write. From here on no export takes that file.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn claim(s: &Session, path: &str) -> Result<()> {
    if !s.exporting(None) {
        return Ok(());
    }
    let mut files = lock(&s.export_jobs.files);
    let path = real(Path::new(path));
    if files.writing.iter().any(|(_, writing)| same_file(writing, &path)) {
        let why = "an export is writing this file; wait for it or cancel it in Background Tasks";
        return Err(EngineError::Other(format!("{}: {why}", path.display())));
    }
    files.open.push(path);
    files.named = None;
    Ok(())
}

/// After every command: the files of the documents open now.
pub(crate) fn note_open(s: &Session) {
    if !s.exporting(None) {
        return;
    }
    let mut files = lock(&s.export_jobs.files);
    let named = s.documents().iter().filter_map(|st| st.path.as_deref());
    if !files.named.as_ref().is_some_and(|known| known.iter().map(String::as_str).eq(named.clone())) {
        files.named = Some(named.map(str::to_owned).collect());
        files.open = open_files(s);
    }
}

fn open_files(s: &Session) -> Vec<PathBuf> {
    s.documents().iter().filter_map(|st| st.path.as_deref()).map(|p| real(Path::new(p))).collect()
}

// ---------- what a writer calls ----------

/// The job running on this thread.
struct Current {
    shared: Arc<Shared>,
    #[cfg(not(target_arch = "wasm32"))]
    files: Arc<Mutex<Files>>,
    /// The page the export is at, with its name. `None` before the first and after the last: what fails there is no
    /// page's fault.
    page: Option<(usize, String)>,
    blame: Option<(ExportErrorKind, Option<String>)>,
    #[cfg(not(target_arch = "wasm32"))]
    staged: Vec<crate::io::Staged>,
}

thread_local! {
    static CURRENT: RefCell<Option<Current>> = const { RefCell::new(None) };
}

fn with_current<T>(f: impl FnOnce(&mut Current) -> T) -> Option<T> {
    CURRENT.with(|c| c.borrow_mut().as_mut().map(f))
}

/// Reports `step` and returns an error when the export has been cancelled: pass it on with `?`.
/// Outside a job it does nothing.
pub(crate) fn step(step: Step) -> Result<()> {
    step_named(step, "")
}

/// [`step`] for a page the document names `name`: an export of some pages counts them from 1, which is not what the user
/// calls them.
pub(crate) fn step_named(step: Step, name: &str) -> Result<()> {
    let going = with_current(|c| {
        c.page = match step {
            Step::Page { number, .. } => Some((number, name.to_owned())),
            Step::Preparing | Step::Finishing => None,
        };
        c.shared.clone()
    })
    .is_none_or(|shared| {
        let going = shared.step(step);
        #[cfg(any(test, feature = "testing"))]
        let going = {
            let path = shared.lock().path.clone();
            gate::pass(&path, step);
            going && !shared.lock().cancelling
        };
        going
    });
    if going { Ok(()) } else { Err(EngineError::Other(CANCELLED.into())) }
}

/// Whether the export on this thread has been cancelled, for writers that take a flag.
pub(crate) fn cancelled() -> bool {
    with_current(|c| c.shared.clone()).is_some_and(|shared| shared.lock().cancelling)
}

/// [`step`] for the PDF writer's progress callback; the writer asks [`cancelled`] itself.
pub(crate) fn pdf_progress(p: designcraft_pdf::ExportProgress) {
    let at = match p.phase {
        "pages" if p.done < p.total => Step::Page { number: p.done + 1, of: p.total },
        "pages" | "finishing" => Step::Finishing,
        _ => Step::Preparing,
    };
    let _ = step_named(at, &p.page);
}

/// Puts an error that is about to be returned on page `number`, named `name`: for an export whose pages are files of
/// their own, each with steps that are no page's.
pub(crate) fn at_page(number: usize, name: &str) {
    with_current(|c| c.page = Some((number, name.to_owned())));
}

/// Notes why the export is about to fail, for the message the user gets: call it just before
/// returning the error. `item` names the image or font at fault. The page is the last one given
/// to [`step`].
pub(crate) fn blame(kind: ExportErrorKind, item: Option<&str>) {
    with_current(|c| c.blame = Some((kind, item.map(str::to_owned))));
}

/// Whether a job keeps the files written here aside, so none is in place while the export runs.
pub(crate) fn staged() -> bool {
    cfg!(not(target_arch = "wasm32")) && with_current(|_| ()).is_some()
}

/// Leaves making the folder at `path` to the end of the job, when one runs on this thread.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn stage_folder(path: &Path) -> bool {
    with_current(|c| c.staged.push(crate::io::Staged::Folder(path.to_path_buf()))).is_some()
}

/// Keeps `bytes` aside for `path` when a job runs on this thread. `None`: write them now.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn stage(path: &Path, bytes: &[u8]) -> Option<std::result::Result<(), String>> {
    if !staged() {
        return None;
    }
    if cancelled() {
        return Some(Err(CANCELLED.into()));
    }
    let (id, files) = with_current(|c| (c.shared.lock().id, c.files.clone()))?;
    if let Err(e) = lock(&files).take(id, path) {
        blame(ExportErrorKind::Write, None);
        return Some(Err(e));
    }
    // Outside the borrow: staging reads the file access scope and may take long.
    let staged = crate::io::Staged::file(path, bytes);
    Some(match staged {
        Ok(file) => with_current(|c| c.staged.push(file)).ok_or_else(|| "the export has ended".into()),
        Err(e) => {
            blame(ExportErrorKind::Write, None);
            Err(e)
        }
    })
}

// ---------- the queue ----------

/// Everything a job's thread needs. Its params may hold passwords: it has no `Debug` and is gone
/// when the job ends.
struct Job {
    shared: Arc<Shared>,
    files: Arc<Mutex<Files>>,
    snapshot: Snapshot,
    run: crate::cmd::Run,
    params: Value,
    /// The files that are there it may replace; `None`: any.
    replace: Option<Vec<PathBuf>>,
    /// What preflight found before the job was queued: the first of its warnings.
    warning: Option<String>,
    colour: designcraft_color::cms::Context,
    /// The file access of the thread that started the job; `None`: no roots.
    roots: Option<Arc<crate::file_access::AutomationRoots>>,
}

#[derive(Default)]
struct Queue {
    waiting: Mutex<Waiting>,
    /// Signalled when the last job has ended.
    idle: Condvar,
}

#[derive(Default)]
struct Waiting {
    jobs: VecDeque<Job>,
    /// A thread runs a job, and takes the next one after it.
    busy: bool,
}

impl Queue {
    fn lock(&self) -> MutexGuard<'_, Waiting> {
        self.waiting.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The next job, or none and the queue is idle.
    fn next(&self) -> Option<Job> {
        let mut waiting = self.lock();
        let job = waiting.jobs.pop_front();
        waiting.busy = job.is_some();
        if job.is_none() {
            self.idle.notify_all();
        }
        job
    }
}

/// Runs the queue's next job on a thread of its own, which starts the one after it. A new thread
/// for each job leaves nothing thread-local behind from the last.
#[cfg(not(target_arch = "wasm32"))]
fn start_next(queue: &Arc<Queue>) {
    while let Some(job) = queue.next() {
        let (shared, files, after) = (job.shared.clone(), job.files.clone(), queue.clone());
        let work = move || {
            run(job);
            start_next(&after);
        };
        match std::thread::Builder::new().name("designcraft-export".into()).spawn(work) {
            Ok(_) => return,
            Err(e) => end_job(
                &shared,
                &files,
                End::Failed {
                    error: format!("could not start the export: {e}"),
                    failure: Failure { kind: ExportErrorKind::Memory, page: None, item: None },
                },
            ),
        }
    }
}

#[cfg(target_arch = "wasm32")]
fn start_next(queue: &Arc<Queue>) {
    while let Some(job) = queue.next() {
        run(job);
    }
}

/// Runs `job` to its end and records it. A panic in the export becomes the job's error, and the
/// queue goes on.
fn run(job: Job) {
    let shared = job.shared.clone();
    {
        // Cancelled between leaving the queue and here.
        let mut info = shared.lock();
        if info.cancelling {
            drop(info);
            return end_job(&shared, &job.files, End::Cancelled);
        }
        info.state = JobState::Running;
        info.started_at = now();
    }
    CURRENT.with(|c| {
        *c.borrow_mut() = Some(Current {
            shared: shared.clone(),
            #[cfg(not(target_arch = "wasm32"))]
            files: job.files.clone(),
            page: None,
            blame: None,
            #[cfg(not(target_arch = "wasm32"))]
            staged: Vec::new(),
        });
    });
    let (colour, roots, files) = (job.colour.clone(), job.roots.clone(), job.files.clone());
    let work = std::panic::AssertUnwindSafe(|| {
        colour.run(|| {
            let export = || export(job);
            match &roots {
                Some(roots) => crate::file_access::confine(Some(roots), export),
                // Not left to the process's own roots, which didn't hold where the job was started.
                None => crate::file_access::unconfined(export),
            }
        })
    });
    let end = std::panic::catch_unwind(work).unwrap_or_else(|payload| failed(crate::guard::panic_message(payload.as_ref())));
    // Drops the files still kept aside.
    let current = CURRENT.with(|c| c.borrow_mut().take());
    drop(current);
    designcraft_render::images::forget_apart();
    end_job(&shared, &files, end);
}

/// Records how a job ended and frees the files it was to write.
fn end_job(shared: &Shared, files: &Mutex<Files>, end: End) {
    shared.finish(end);
    let id = shared.lock().id;
    lock(files).writing.retain(|(job, _)| *job != id);
}

fn failed(error: String) -> End {
    let failure = with_current(|c| {
        let (kind, item) = c.blame.take().unwrap_or((ExportErrorKind::Other, None));
        Failure { kind, item, page: c.page.take() }
    });
    End::Failed { error, failure: failure.unwrap_or(Failure { kind: ExportErrorKind::Other, page: None, item: None }) }
}

fn export(job: Job) -> End {
    let Job { shared, snapshot, run, params, replace, warning, .. } = job;
    let mut result = step(Step::Preparing).and_then(|()| run(&mut snapshot.into_session(), &params));
    if let (Some(warning), Ok(result)) = (warning, result.as_mut())
        && let Some(warnings) = result["warnings"].as_array_mut()
    {
        warnings.insert(0, warning.into());
    }
    match result {
        Err(EngineError::BadParams { msg, .. }) => failed(msg),
        Err(e) => failed(e.to_string()),
        Ok(result) if result["needsDecision"] == true => End::Done(result),
        Ok(_) if !shared.start_saving() => End::Cancelled,
        Ok(result) => save(result, replace.as_deref()),
    }
}

/// Puts the files kept aside in place, all or none. `replace`: the files that are there it may replace; `None`: any.
fn save(result: Value, replace: Option<&[PathBuf]>) -> End {
    #[cfg(not(target_arch = "wasm32"))]
    {
        let files = with_current(|c| std::mem::take(&mut c.staged)).unwrap_or_default();
        // A folder the user named has to exist: only those the export makes are among the files.
        let replace = replace.map_or(crate::io::Replace::Any, crate::io::Replace::Only);
        if let Err(e) = crate::io::put_all(Path::new(""), files, replace) {
            blame(ExportErrorKind::Write, None);
            return failed(e);
        }
    }
    #[cfg(target_arch = "wasm32")]
    let _ = replace;
    End::Done(result)
}

/// The files `overwrite` names, or `None` for any. Left out it means any, but none for `separate` files.
pub(super) fn overwrite_param(id: &str, params: &Value, separate: bool) -> Result<Option<Vec<PathBuf>>> {
    let wrong = || bad(id, "`overwrite`: true, false or the paths of the files to replace");
    match params.get("overwrite") {
        Some(Value::Bool(true)) => Ok(None),
        None | Some(Value::Null) if !separate => Ok(None),
        None | Some(Value::Null | Value::Bool(false)) => Ok(Some(Vec::new())),
        Some(Value::Array(files)) => files.iter().map(|f| f.as_str().map(PathBuf::from).ok_or_else(wrong)).collect::<Result<_>>().map(Some),
        Some(_) => Err(wrong()),
    }
}

/// The session's background exports.
#[derive(Default)]
pub(crate) struct Jobs {
    last: u64,
    /// Oldest first.
    list: Vec<Arc<Shared>>,
    queue: Arc<Queue>,
    files: Arc<Mutex<Files>>,
}

/// The app is going away, or the document's session: nothing waits for these files any more.
impl Drop for Jobs {
    fn drop(&mut self) {
        for shared in &self.list {
            self.cancel_shared(shared);
        }
    }
}

impl Jobs {
    fn find(&self, id: u64) -> Option<&Arc<Shared>> {
        self.list.iter().find(|s| s.lock().id == id)
    }

    /// Cancels a job; false when it is saving or finished.
    fn cancel_shared(&self, shared: &Arc<Shared>) -> bool {
        // Out of the queue first, and let go of its snapshot outside both locks.
        let waiting = {
            let mut waiting = self.queue.lock();
            let at = waiting.jobs.iter().position(|j| Arc::ptr_eq(&j.shared, shared));
            at.and_then(|at| waiting.jobs.remove(at))
        };
        if waiting.is_some() {
            end_job(shared, &self.files, End::Cancelled);
            return true;
        }
        let mut info = shared.lock();
        if info.state == JobState::Saving || info.state.finished() {
            return false;
        }
        info.cancelling = true;
        true
    }

    fn drop_old(&mut self) {
        let goes = |s: &Arc<Shared>| matches!(s.lock().state, JobState::Done | JobState::Cancelled);
        let mut over = self.list.iter().filter(|s| goes(s)).count().saturating_sub(MAX_FINISHED);
        self.list.retain(|s| {
            let old = over > 0 && goes(s);
            over -= usize::from(old);
            !old
        });
    }
}

/// Whether `params` ask the export command `id` to run as a job. [`start`] refuses the commands
/// that can't.
pub(crate) fn wanted(id: &str, params: &Value) -> bool {
    params.get("background").and_then(Value::as_bool) == Some(true) && id != "file.export" && id.contains(".export")
}

/// Queues the export command `spec` with `params` and returns `{job}`.
pub(crate) fn start(s: &mut Session, spec: &CommandSpec, params: &Value) -> Result<Value> {
    let id = spec.id;
    let format = super::command::by_command(id, params).ok_or_else(|| {
        // Its chapters may be open with unsaved changes, which a snapshot of one document lacks.
        let book = "a book can't be exported in the background yet: leave out `background`";
        bad(id, if id.starts_with("book.") { book } else { "this command has no `background`" })
    })?;
    let path = params.get("path").and_then(Value::as_str).filter(|p| !p.is_empty());
    let path = path.ok_or_else(|| bad(id, "`background` needs a `path` to write"))?.to_owned();
    // The gesture's preview is in the document and can still be cancelled.
    if s.doc()?.interaction.is_some() {
        return Err(bad(id, "finish the gesture before exporting"));
    }
    crate::file_access::check_write(&path).map_err(|e| bad(id, e))?;
    let replace = overwrite_param(id, params, params.get("separateFiles") == Some(&Value::Bool(true)))?;
    // Of the commands that run here, Export PDF has the `preflight` key.
    let pdf = id == "file.exportPdf";
    let warning = if pdf { super::pdf::queued_preflight_gate(s, params)? } else { None };
    let snapshot = Snapshot::of(s)?;
    let mut params = params.clone();
    if let Some(p) = params.as_object_mut() {
        p.remove("background");
        // Export PDF looks for the files itself, before it makes them.
        if pdf {
            // Checked above: the job doesn't check the document again.
            p.remove("preflight");
        } else {
            p.remove("overwrite");
        }
    }
    let open = open_files(s);
    let jobs = &mut s.export_jobs;
    jobs.last += 1;
    {
        let mut files = lock(&jobs.files);
        files.open = open;
        files.named = None;
        files.take(jobs.last, Path::new(&path)).map_err(|e| bad(id, e))?;
    }
    let info = JobInfo {
        id: jobs.last,
        command: spec.id,
        format: format.id,
        title: Path::new(&path).file_name().map_or_else(|| path.clone(), |n| n.to_string_lossy().into_owned()),
        document_uid: 0,
        state: JobState::Queued,
        cancelling: false,
        progress: JobProgress::at(Step::Preparing),
        path,
        bytes: None,
        warnings: Vec::new(),
        error: None,
        failed_page: None,
        failed_page_name: None,
        failed_item: None,
        hints: Vec::new(),
        started_at: None,
        finished_at: None,
        needs_decision: false,
        result: None,
    };
    let info = JobInfo { document_uid: snapshot.uid(), ..info };
    let shared = Arc::new(Shared(Mutex::new(info)));
    let job = Job {
        shared: shared.clone(),
        files: jobs.files.clone(),
        run: spec.run,
        params,
        replace,
        warning,
        colour: designcraft_color::cms::Context::for_document(&snapshot.document().color_profiles),
        roots: crate::file_access::current(),
        snapshot,
    };
    jobs.list.push(shared);
    jobs.drop_old();
    let id = jobs.last;
    let queue = jobs.queue.clone();
    let start = {
        let mut waiting = queue.lock();
        waiting.jobs.push_back(job);
        !std::mem::replace(&mut waiting.busy, true)
    };
    if start {
        start_next(&queue);
    }
    Ok(json!({"job": id}))
}

/// One job, seen for as long as this is held, also after it was dismissed from the session.
#[derive(Clone)]
pub struct JobWatch(Arc<Shared>);

impl JobWatch {
    pub fn info(&self) -> JobInfo {
        self.0.lock().clone()
    }
}

impl Session {
    pub fn watch_export(&self, id: u64) -> Option<JobWatch> {
        self.export_jobs.find(id).cloned().map(JobWatch)
    }

    /// Every background export the session remembers, oldest first.
    pub fn export_jobs(&self) -> Vec<JobInfo> {
        self.export_jobs.list.iter().map(|s| s.lock().clone()).collect()
    }

    /// The number of the export started last, 0 before the first.
    pub fn last_export_job(&self) -> u64 {
        self.export_jobs.last
    }

    pub fn export_job(&self, id: u64) -> Option<JobInfo> {
        self.export_jobs.find(id).map(|s| s.lock().clone())
    }

    /// Whether an export is queued, running or saving (of document `uid`, when given).
    pub fn exporting(&self, uid: Option<u64>) -> bool {
        self.export_jobs.list.iter().any(|s| {
            let info = s.lock();
            !info.state.finished() && uid.is_none_or(|uid| info.document_uid == uid)
        })
    }

    /// Cancels every export that can still be cancelled (of document `uid`, when given).
    pub fn cancel_exports(&mut self, uid: Option<u64>) {
        for shared in &self.export_jobs.list {
            if uid.is_none_or(|uid| shared.lock().document_uid == uid) {
                self.export_jobs.cancel_shared(shared);
            }
        }
    }

    /// Waits until no export is queued or running: for the CLI, which ends with its session.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn wait_for_exports(&self) {
        let queue = &self.export_jobs.queue;
        let mut waiting = queue.lock();
        while waiting.busy {
            waiting = queue.idle.wait(waiting).unwrap_or_else(PoisonError::into_inner);
        }
    }
}

// ---------- commands ----------

fn id_param(cmd: &str, p: &Value) -> Result<u64> {
    p.get("id").and_then(Value::as_u64).ok_or_else(|| bad(cmd, "`id`: the number an export with `background` returned as `job`"))
}

fn found<'a>(s: &'a Session, cmd: &str, id: u64) -> Result<&'a Arc<Shared>> {
    s.export_jobs.find(id).ok_or_else(|| bad(cmd, format!("no such export job {id}")))
}

fn value(shared: &Shared) -> Result<Value> {
    serde_json::to_value(&*shared.lock()).map_err(|e| EngineError::Other(e.to_string()))
}

pub(super) fn list_cmd(s: &mut Session, _: &Value) -> Result<Value> {
    let jobs = s.export_jobs.list.iter().map(|shared| value(shared)).collect::<Result<Vec<_>>>()?;
    Ok(json!({"jobs": jobs}))
}

pub(super) fn job_cmd(s: &mut Session, p: &Value) -> Result<Value> {
    const ID: &str = "file.export.job";
    value(found(s, ID, id_param(ID, p)?)?)
}

pub(super) fn cancel_cmd(s: &mut Session, p: &Value) -> Result<Value> {
    const ID: &str = "file.export.cancel";
    let id = id_param(ID, p)?;
    let shared = found(s, ID, id)?;
    if s.export_jobs.cancel_shared(shared) {
        return Ok(json!({"cancelled": true}));
    }
    let why = if shared.lock().state.finished() { "is finished" } else { "is already saving" };
    Err(bad(ID, format!("export {id} {why}")))
}

pub(super) fn dismiss_cmd(s: &mut Session, p: &Value) -> Result<Value> {
    const ID: &str = "file.export.dismiss";
    let ids = match p.get("ids").and_then(Value::as_array) {
        Some(ids) => ids.iter().map(|v| v.as_u64().ok_or_else(|| bad(ID, "`ids`: job numbers"))).collect::<Result<Vec<_>>>()?,
        None => vec![id_param(ID, p)?],
    };
    // All or none.
    for &id in &ids {
        if !found(s, ID, id)?.lock().state.finished() {
            return Err(bad(ID, format!("export {id} is not finished")));
        }
    }
    s.export_jobs.list.retain(|shared| !ids.contains(&shared.lock().id));
    Ok(json!({"dismissed": ids.len()}))
}

/// Lets a test hold a job at one of its steps, also a test of another crate.
#[cfg(any(test, feature = "testing"))]
pub mod gate {
    use super::{Arc, Condvar, Mutex, PoisonError, Step};

    /// (the job has arrived, it may go on)
    type State = Arc<(Mutex<(bool, bool)>, Condvar)>;
    static GATES: Mutex<Vec<(String, Step, State)>> = Mutex::new(Vec::new());

    /// The job writing `path` stops at `step` until this is dropped.
    pub struct Gate(State);

    impl Gate {
        pub fn hold(path: &str, step: Step) -> Gate {
            let state = State::default();
            GATES.lock().unwrap_or_else(PoisonError::into_inner).push((path.into(), step, state.clone()));
            Gate(state)
        }

        /// Waits until the job has stopped here.
        pub fn reached(&self) {
            let (lock, signal) = &*self.0;
            let state = lock.lock().unwrap_or_else(PoisonError::into_inner);
            let (state, _) = signal.wait_timeout_while(state, std::time::Duration::from_secs(60), |s| !s.0).unwrap_or_else(PoisonError::into_inner);
            assert!(state.0, "the job never got to the step");
        }
    }

    impl Drop for Gate {
        fn drop(&mut self) {
            self.0.0.lock().unwrap_or_else(PoisonError::into_inner).1 = true;
            self.0.1.notify_all();
        }
    }

    pub(super) fn pass(path: &str, step: Step) {
        let state = {
            let mut gates = GATES.lock().unwrap_or_else(PoisonError::into_inner);
            let Some(at) = gates.iter().position(|(p, s, _)| p == path && *s == step) else { return };
            gates.remove(at).2
        };
        let mut open = state.0.lock().unwrap_or_else(PoisonError::into_inner);
        open.0 = true;
        state.1.notify_all();
        while !open.1 {
            open = state.1.wait(open).unwrap_or_else(PoisonError::into_inner);
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
#[cfg(test)]
mod tests;
