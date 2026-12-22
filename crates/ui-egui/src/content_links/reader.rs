//! Asks the files of closed parents and of placed pages on a thread, one look at a time: at once when a document names
//! others, and again now and then, for a file changed by another program.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::{Duration, Instant};

use designcraft_doc::LinkedObject;
use designcraft_engine::cmd::content::{ParentFile, ParentToRead, PlacedFile, parents_to_read, placed_files, read_parent_file};

use crate::DesignApp;
use crate::list_select::DocKey;

const AGAIN_MIN: Duration = Duration::from_secs(2);
const AGAIN_MAX: Duration = Duration::from_secs(5 * 60);
/// Until the next try when no thread could be started.
const AFTER_FAILURE: Duration = Duration::from_secs(30);
/// Threads alive at once, those left waiting for a share that doesn't answer included.
const MAX_THREADS: usize = 4;

/// What a look asks for, to tell whether an edit changed it.
#[derive(Debug, Default, PartialEq, Eq)]
struct Asked {
    active: Option<DocKey>,
    parents: Vec<(PathBuf, Vec<LinkedObject>)>,
    pages: Vec<PlacedFile>,
}

struct Answer {
    /// Only what is news about each parent.
    parents: Vec<(PathBuf, ParentFile)>,
    pages: Vec<(String, bool)>,
    took: Duration,
}

#[derive(Default)]
pub(super) struct Reader {
    asked: Asked,
    /// The uid and revision of each document when `asked` was worked out.
    of: Vec<(u64, u64)>,
    pending: Option<Receiver<Answer>>,
    due: Option<Instant>,
    focused: bool,
    alive: Arc<AtomicUsize>,
}

#[cfg(test)]
impl Reader {
    /// The next pass asks the files again, as when the window comes back to the front.
    pub(super) fn look_again(&mut self) {
        self.due = Some(Instant::now());
    }
}

/// Counts a thread as alive until it ends, however it ends.
struct Alive(Arc<AtomicUsize>);

impl Drop for Alive {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::Relaxed);
    }
}

fn read(parents: Vec<ParentToRead>, pages: Vec<PlacedFile>) -> Answer {
    let started = Instant::now();
    let parents = parents.into_iter().filter_map(|of| Some((of.path.clone(), read_parent_file(&of)?))).collect();
    let pages = pages.into_iter().map(|file| (file.path.clone(), file.is_there())).collect();
    Answer { parents, pages, took: started.elapsed() }
}

/// Takes a finished look's answer into the session, and starts the next look when one is due.
pub(super) fn look(app: &mut DesignApp, ctx: &egui::Context) {
    take(app);
    let focused = ctx.input(|i| i.viewport().focused).unwrap_or(true);
    let reader = &mut app.content_links.reader;
    // A window that comes back may find files another program changed.
    let returned = focused && !std::mem::replace(&mut reader.focused, focused);
    let due = returned || reader.due.is_some_and(|at| Instant::now() >= at);
    let of: Vec<(u64, u64)> = app.session.documents().iter().map(|st| (st.uid, st.revision)).collect();
    let active = app.session.active().map(|st| (st.uid, st.identity_epoch));
    let reader = &mut app.content_links.reader;
    if due || reader.of != of || reader.asked.active != active {
        let parents = parents_to_read(&app.session);
        let pages = placed_files(&app.session);
        let asked = Asked { active, parents: parents.iter().map(|p| (p.path.clone(), p.objects.clone())).collect(), pages: pages.clone() };
        let reader = &mut app.content_links.reader;
        reader.of = of;
        if asked != reader.asked || due {
            // A look for the same document still runs: the next one starts when it has answered.
            if reader.pending.is_some() && (reader.asked.active == active || reader.alive.load(Ordering::Relaxed) >= MAX_THREADS) {
                reader.due = Some(Instant::now());
                reader.of.clear();
                return;
            }
            let nothing = parents.is_empty() && pages.is_empty();
            reader.asked = asked;
            (reader.pending, reader.due) = (None, None);
            if !nothing {
                start(reader, ctx.clone(), parents, pages);
            }
        }
    }
    let reader = &app.content_links.reader;
    if let Some(at) = reader.due.filter(|_| reader.pending.is_none()) {
        ctx.request_repaint_after(at.saturating_duration_since(Instant::now()));
    }
}

fn start(reader: &mut Reader, ctx: egui::Context, parents: Vec<ParentToRead>, pages: Vec<PlacedFile>) {
    let (tx, rx) = channel();
    reader.alive.fetch_add(1, Ordering::Relaxed);
    let alive = Alive(Arc::clone(&reader.alive));
    let thread = std::thread::Builder::new().name("designcraft-content-links".into()).spawn(move || {
        let _alive = alive;
        // Nobody waits for it any more when another document was shown meanwhile.
        if tx.send(read(parents, pages)).is_ok() {
            ctx.request_repaint();
        }
    });
    match thread {
        Ok(_) => reader.pending = Some(rx),
        Err(_) => reader.due = Some(Instant::now() + AFTER_FAILURE),
    }
}

fn take(app: &mut DesignApp) {
    let Some(pending) = &app.content_links.reader.pending else { return };
    let answer = match pending.try_recv() {
        Ok(answer) => answer,
        Err(TryRecvError::Empty) => return,
        Err(TryRecvError::Disconnected) => {
            let reader = &mut app.content_links.reader;
            (reader.pending, reader.due) = (None, Some(Instant::now() + AFTER_FAILURE));
            return;
        }
    };
    let mut news = !answer.parents.is_empty();
    for (path, file) in answer.parents {
        app.session.keep_parent_file(path, file);
    }
    for (path, there) in answer.pages {
        news |= app.session.keep_placed_file(path, there);
    }
    app.content_links.found += u64::from(news);
    let reader = &mut app.content_links.reader;
    // An edit during the look asked for another one at once.
    let next = Instant::now() + answer.took.clamp(AGAIN_MIN, AGAIN_MAX);
    (reader.pending, reader.due) = (None, Some(reader.due.map_or(next, |due| due.min(next))));
}
