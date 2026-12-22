//! What Job Check says of the placed files and the spot inks they bring, read on a thread of its own: a
//! file on a share that doesn't answer must not hold the dialog.
//!
//! What was found stays until other files are placed, one is linked anew or updated, or Check Job asks
//! again, so a missing file isn't tried after every edit.

#[cfg(not(target_arch = "wasm32"))]
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
    mpsc::{Receiver, TryRecvError, channel},
};

use designcraft_engine::cmd::{LinkListChecks, PlacedFiles};
use serde_json::{Value, json};

/// Reads at once, counting replaced ones that a share still blocks.
#[cfg(not(target_arch = "wasm32"))]
const MAX_READS: usize = 4;

#[derive(Default)]
pub(crate) struct State {
    /// The files, as their document and [`PlacedFiles::key`] name them, and the notes about them.
    found: Option<(Value, Vec<Value>)>,
    #[cfg(not(target_arch = "wasm32"))]
    reading: Option<(Value, Receiver<(Vec<Value>, LinkListChecks)>)>,
    /// What earlier reads remember of files.
    checks: LinkListChecks,
    #[cfg(not(target_arch = "wasm32"))]
    live: Arc<AtomicUsize>,
}

/// Counts a read until its thread ends, also by a panic.
#[cfg(not(target_arch = "wasm32"))]
struct Alive(Arc<AtomicUsize>);

#[cfg(not(target_arch = "wasm32"))]
impl Drop for Alive {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::Relaxed);
    }
}

fn failed() -> Vec<Value> {
    vec![json!({"kind": "unreadableGraphic", "severity": "warning", "message": "The placed graphics could not be checked."})]
}

impl State {
    /// Asks for the notes about `files`, which `key` names with their document, and has their inks found
    /// ([`PlacedFiles::find_inks`]). Notes already found for them stand unless `again`. A read of other
    /// files goes on, and what it finds is dropped.
    pub(super) fn ask(&mut self, ctx: &egui::Context, key: Value, files: PlacedFiles, again: bool) {
        if !again && (self.found.as_ref().is_some_and(|(of, _)| *of == key) || self.is_reading(&key)) {
            return;
        }
        self.found = None;
        #[cfg(target_arch = "wasm32")]
        {
            let _ = ctx;
            self.found = Some((key, files.notes(&mut self.checks)));
            files.find_inks();
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.reading = None;
            if files.is_empty() {
                self.found = Some((key, Vec::new()));
                return;
            }
            if self.live.load(Ordering::Relaxed) >= MAX_READS {
                self.found = Some((key, failed()));
                return;
            }
            self.live.fetch_add(1, Ordering::Relaxed);
            let alive = Alive(Arc::clone(&self.live));
            let (done, reading) = channel();
            let (mut checks, ctx) = (std::mem::take(&mut self.checks), ctx.clone());
            let read = move || {
                let _alive = alive;
                let notes = files.notes(&mut checks);
                files.find_inks();
                let _ = done.send((notes, checks));
                ctx.request_repaint();
            };
            match std::thread::Builder::new().name("designcraft-job-check".into()).spawn(read) {
                Ok(_) => self.reading = Some((key, reading)),
                Err(_) => self.found = Some((key, failed())),
            }
        }
    }

    /// Whether the files `key` names are being read.
    fn is_reading(&self, key: &Value) -> bool {
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.reading.as_ref().is_some_and(|(of, _)| of == key)
        }
        #[cfg(target_arch = "wasm32")]
        {
            let _ = key;
            false
        }
    }

    /// The notes about the files `key` names; `None` while they are being read.
    pub(super) fn notes(&mut self, key: &Value) -> Option<&[Value]> {
        #[cfg(not(target_arch = "wasm32"))]
        if let Some((of, reading)) = &self.reading {
            let found = match reading.try_recv() {
                Ok((notes, checks)) => {
                    self.checks = checks;
                    Some(notes)
                }
                Err(TryRecvError::Disconnected) => Some(failed()),
                Err(TryRecvError::Empty) => None,
            };
            if let Some(notes) = found {
                self.found = Some((of.clone(), notes));
                self.reading = None;
            }
        }
        self.found.as_ref().filter(|(of, _)| of == key).map(|(_, notes)| notes.as_slice())
    }
}
