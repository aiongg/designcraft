//! Object Layer Options for a placed PSD: its picture with the layers chosen for a graphic, as a flat
//! copy of the file ([`LayeredPicture::draw`]). The copies are kept with the layer variants of PDFs
//! ([`crate::pdf_layers`]), by the source's bytes and the choice.
//!
//! Drawing one can take long and gigabytes of memory, so one at a time runs in the whole process
//! ([`Turn`]) and each has a time limit. Without a copy, the picture saved in the file is drawn.

use std::collections::HashSet;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::time::Duration;

use designcraft_doc::{Asset, AssetData, SourceKey};
use designcraft_images::{FlatPicture, LayerProblem, LayeredPicture};
use web_time::Instant;

use crate::pdf_layers::{Found, Inexact, Key, NoVariant, find, find_from, remember};
use crate::prepare::{Queued, draw_later, job_key};

/// How long the canvas and the import dialog draw. A browser draws on the thread that answers the user.
pub(crate) const SCREEN_LIMIT: Duration = Duration::from_secs(if cfg!(target_arch = "wasm32") { 5 } else { 20 });
/// How long an export draws: it can't be cancelled.
const EXPORT_LIMIT: Duration = Duration::from_secs(if cfg!(target_arch = "wasm32") { 5 } else { 300 });

/// How often a drawing that waits for its turn asks whether it is still wanted.
const ASK: Duration = Duration::from_millis(50);

/// The right to draw, which one drawing in the process has at a time. It is given back when dropped,
/// by a drawing that panicked too.
pub(crate) struct Turn;

static TAKEN: (Mutex<bool>, Condvar) = (Mutex::new(false), Condvar::new());

impl Turn {
    /// Waits for the turn; `None` once `cancelled` says so.
    fn take(cancelled: &dyn Fn() -> bool) -> Option<Turn> {
        let (taken, free) = &TAKEN;
        let mut taken = taken.lock().unwrap_or_else(PoisonError::into_inner);
        loop {
            // One thread can't wait for itself.
            if cancelled() || (*taken && cfg!(target_arch = "wasm32")) {
                return None;
            }
            if !*taken {
                *taken = true;
                return Some(Turn);
            }
            taken = free.wait_timeout(taken, ASK).unwrap_or_else(PoisonError::into_inner).0;
        }
    }
}

impl Drop for Turn {
    fn drop(&mut self) {
        let (taken, free) = &TAKEN;
        *taken.lock().unwrap_or_else(PoisonError::into_inner) = false;
        free.notify_one();
    }
}

/// Why nothing was drawn.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Undrawn {
    No(NoVariant),
    /// The caller didn't want it any more.
    Cancelled,
}

impl From<LayerProblem> for Undrawn {
    fn from(problem: LayerProblem) -> Self {
        Undrawn::No(NoVariant::Stored(problem))
    }
}

/// The picture `read` gives with the layers `hidden` hidden and the others shown, for at most `limit`
/// from when it is this drawing's turn, or until `cancelled` says so. The turn comes with it, so that
/// a copy can be remembered before the next drawing starts.
pub(crate) fn draw(
    read: impl FnOnce() -> Result<Option<LayeredPicture>, LayerProblem>,
    hidden: &[String],
    limit: Duration,
    cancelled: &dyn Fn() -> bool,
) -> Result<(FlatPicture, Turn), Undrawn> {
    let drawn = catch_unwind(AssertUnwindSafe(|| -> Result<(FlatPicture, Turn), Undrawn> {
        // Telling that there is nothing to draw needs no turn.
        let Some(picture) = read()?.filter(|p| !p.is_as_saved(hidden)) else { return Err(Undrawn::No(NoVariant::AsSaved)) };
        if let Some(problem) = picture.problem() {
            return Err(problem.into());
        }
        let turn = Turn::take(cancelled).ok_or(Undrawn::Cancelled)?;
        let start = Instant::now();
        match picture.draw(hidden, &|| cancelled() || start.elapsed() > limit) {
            Ok(Some(flat)) => Ok((flat, turn)),
            Ok(None) => Err(Undrawn::No(NoVariant::AsSaved)),
            Err(LayerProblem::TooLong) if cancelled() => Err(Undrawn::Cancelled),
            Err(problem) => Err(problem.into()),
        }
    }));
    drawn.unwrap_or_else(|_| Err(LayerProblem::Damaged.into()))
}

/// Draw the copy `key` names from its source's `bytes`, with the hash `source`, and remember what came
/// of it.
fn make(key: Key, bytes: &Arc<Vec<u8>>, source: u64, limit: Duration) -> Found {
    let (made, _turn) = match draw(|| LayeredPicture::read_shared(Arc::clone(bytes)), &key.1, limit, &|| false) {
        Ok((flat, turn)) => (Ok((flat.psd, Inexact { approximated: flat.approximated, unreadable: flat.unreadable })), Some(turn)),
        Err(Undrawn::No(why)) => (Err(why), None),
        Err(Undrawn::Cancelled) => (Err(NoVariant::Stored(LayerProblem::TooLong)), None),
    };
    remember(key, source, made)
}

/// What the canvas draws for a placed PSD with a choice of layers.
pub(crate) enum Chosen {
    /// The copy.
    Copy(AssetData),
    /// Being drawn in the background, or not needed: what is cached of an earlier copy of it
    /// (decodes under this key) is drawn meanwhile.
    Making(Option<SourceKey>),
    /// What a graphic without a choice draws: the choice is what the file shows, the copy can't be
    /// drawn ([`take_layer_notes`]), or the linked file can't be had.
    AsFile,
}

/// The copy of `asset` (a placed PSD) with the layers `hidden` hidden. One made before that is gone isn't
/// drawn again while what is cached of it (decodes under its key) is `covered` enough to draw. Else it
/// is drawn: with `wait` here (reading a linked file), without on a thread of its own.
pub(crate) fn chosen(asset: &Asset, hidden: &[String], wait: bool, covered: impl Fn(SourceKey) -> bool) -> Chosen {
    let data = &asset.data;
    let key: Key = (data.key(), hidden.to_vec());
    let noted = job_key(("picture layers", &key));
    let settled = |found: Found| match found {
        Found::Ready(copy, _) => Chosen::Copy(copy),
        Found::No(NoVariant::Stored(problem)) => {
            note(noted, &asset.name, problem);
            Chosen::AsFile
        }
        Found::No(_) | Found::Gone(_) | Found::Unknown => Chosen::AsFile,
    };
    let gone = match find(&key) {
        Found::Gone(id) => Some(id),
        Found::Unknown => None,
        found => return settled(found),
    };
    if crate::images::unavailable(data).is_some() {
        return Chosen::AsFile;
    }
    if gone.is_some_and(&covered) {
        return Chosen::Making(gone);
    }
    if wait {
        let Some(bytes) = crate::images::load_bytes(data, false) else { return Chosen::AsFile };
        return settled(make(key, &bytes, job_key(bytes.as_slice()), SCREEN_LIMIT));
    }
    let (source, job) = (data.clone(), key.clone());
    let queued = draw_later(noted, data.key().0, move || {
        if let Some(bytes) = crate::images::load_bytes(&source, true) {
            make(job, &bytes, job_key(bytes.as_slice()), SCREEN_LIMIT);
        }
    });
    match queued {
        Queued::Yes => Chosen::Making(gone),
        Queued::Ran => settled(find(&key)),
    }
}

/// What an export draws for a placed PSD with a choice of layers.
#[derive(Clone, Debug)]
pub enum PictureLayers {
    /// The file as it is: the choice is what it shows, it has no layers or is no PSD, or it can't be
    /// had, which the export finds itself.
    AsSaved,
    /// A flat copy for this export alone: it isn't the placed file, so it belongs in no document,
    /// package or link.
    Drawn {
        data: AssetData,
        /// How many visible layers are not drawn exactly.
        approximated: usize,
        /// How many visible layers are left out because they are damaged.
        unreadable: usize,
    },
    /// The file as it is, because its layers can't be drawn as chosen.
    Stored(LayerProblem),
}

/// For an export: the placed PSD `data` with the layers whose keys are in `hidden` hidden and the others
/// shown. A copy the canvas has is used; else it is drawn here, for up to 5 minutes from when no other
/// drawing runs. A linked file that has changed is drawn as it is now, as exports use it.
pub fn picture_layers(data: &AssetData, hidden: &[String]) -> PictureLayers {
    let Ok((bytes, changed)) = data.load_for_output() else { return PictureLayers::AsSaved };
    // Bytes that aren't the ones placed get a key of their own.
    let id = if changed { SourceKey::fresh() } else { data.key() };
    let key: Key = (id, hidden.to_vec());
    let source = job_key(bytes.as_slice());
    let known = || match find_from(&key, source) {
        // The canvas gave up earlier than an export does.
        Found::No(NoVariant::Stored(LayerProblem::TooLong)) | Found::Gone(_) | Found::Unknown => None,
        found => Some(found),
    };
    let known = known().or_else(|| {
        // The drawing that has the turn may be this one.
        drop(Turn::take(&|| false));
        known()
    });
    match known.unwrap_or_else(|| make(key, &bytes, source, EXPORT_LIMIT)) {
        Found::Ready(data, inexact) => PictureLayers::Drawn { data, approximated: inexact.approximated, unreadable: inexact.unreadable },
        Found::No(NoVariant::Stored(problem)) => PictureLayers::Stored(problem),
        Found::No(_) | Found::Gone(_) | Found::Unknown => PictureLayers::AsSaved,
    }
}

/// Whether the canvas is still drawing the layers chosen for a graphic. A render that waits for its images
/// ([`crate::RenderOptions::defer_images`] off) would wait for that too, up to the time limit of a drawing.
pub fn drawing_layers() -> bool {
    crate::prepare::drawing()
}

/// Notes remembered as told; all are forgotten beyond this.
const MAX_TOLD: usize = 4096;

#[derive(Default)]
struct Notes {
    untold: Vec<(String, LayerProblem)>,
    /// The sources and choices noted.
    told: HashSet<u64>,
}

static NOTES: Mutex<Option<Notes>> = Mutex::new(None);

fn note(key: u64, name: &str, problem: LayerProblem) {
    let mut notes = NOTES.lock().unwrap_or_else(PoisonError::into_inner);
    let notes = notes.get_or_insert_with(Notes::default);
    if notes.told.len() >= MAX_TOLD {
        notes.told.clear();
        notes.untold.clear();
    }
    if notes.told.insert(key) {
        notes.untold.push((name.to_string(), problem));
    }
}

/// What the canvas could not draw as chosen since this was asked last: the graphic's name and why.
/// Each source and choice is told once.
pub fn take_layer_notes() -> Vec<(String, LayerProblem)> {
    let mut notes = NOTES.lock().unwrap_or_else(PoisonError::into_inner);
    notes.as_mut().map(|n| std::mem::take(&mut n.untold)).unwrap_or_default()
}

#[cfg(test)]
mod tests;
