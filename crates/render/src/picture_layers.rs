//! Object Layer Options for a placed PSD: its picture with the layers chosen for a graphic, as a flat
//! copy of the file ([`LayeredPicture::draw`]). The copies are kept with the layer variants of PDFs
//! ([`crate::pdf_layers`]), by the source's bytes and the choice.
//!
//! Drawing one can take long and gigabytes of memory, so one at a time runs in the whole process
//! ([`Turn`]) and each has a time limit. No render draws one itself: the canvas asks for it in the
//! background ([`chosen`]), and an export has it drawn before it renders ([`picture_layers`]). When
//! it can't be drawn, the picture saved in the file is, and that is told ([`take_layer_notes`],
//! [`crate::Renderer::layers_not_shown`]).

use std::cell::RefCell;
use std::collections::HashSet;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::time::Duration;

use designcraft_doc::{Asset, AssetData, SourceKey, Unavailable};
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
/// from when it is this drawing's turn, or until `cancelled` says so. `wanted` is asked once it is:
/// the drawing that had the turn before may have been the same one. The turn, when it was taken, comes
/// with the outcome, so that this can be remembered before the next drawing starts.
pub(crate) fn draw(
    read: impl FnOnce() -> Result<Option<LayeredPicture>, LayerProblem>,
    hidden: &[String],
    limit: Duration,
    cancelled: &dyn Fn() -> bool,
    wanted: impl FnOnce() -> bool,
) -> (Result<FlatPicture, Undrawn>, Option<Turn>) {
    let mut turn = None;
    let drawn = catch_unwind(AssertUnwindSafe(|| -> Result<FlatPicture, Undrawn> {
        // Telling that there is nothing to draw needs no turn.
        let Some(picture) = read()?.filter(|p| !p.is_as_saved(hidden)) else { return Err(Undrawn::No(NoVariant::AsSaved)) };
        if let Some(problem) = picture.problem() {
            return Err(problem.into());
        }
        turn = Some(Turn::take(cancelled).ok_or(Undrawn::Cancelled)?);
        if !wanted() {
            return Err(Undrawn::Cancelled);
        }
        let start = Instant::now();
        match picture.draw(hidden, &|| cancelled() || start.elapsed() > limit) {
            Ok(Some(flat)) => Ok(flat),
            Ok(None) => Err(Undrawn::No(NoVariant::AsSaved)),
            Err(LayerProblem::TooLong) if cancelled() => Err(Undrawn::Cancelled),
            Err(LayerProblem::TooLong) => Err(Undrawn::No(NoVariant::TooLong(limit))),
            Err(problem) => Err(problem.into()),
        }
    }));
    (drawn.unwrap_or_else(|_| Err(LayerProblem::Damaged.into())), turn)
}

/// What came of drawing the copy `key` names from source bytes with the hash `source`, unless there is
/// a reason to draw it (again): a copy that is gone, or a drawing given up earlier than after `limit`.
fn known(key: &Key, source: u64, limit: Duration) -> Option<Found> {
    match find_from(key, source) {
        Found::Gone(_) | Found::Unknown => None,
        Found::No(NoVariant::TooLong(after)) if after < limit => None,
        found => Some(found),
    }
}

/// Draw the copy `key` names from its source's `bytes`, unless what comes of that is [`known`] by then,
/// and remember it. `None`: `stop` said so first, and nothing is remembered.
fn make(key: Key, bytes: &Arc<Vec<u8>>, limit: Duration, stop: &dyn Fn() -> bool) -> Option<Found> {
    let source = job_key(bytes.as_slice());
    let mut found = known(&key, source, limit);
    if found.is_some() {
        return found;
    }
    let wanted = || {
        found = known(&key, source, limit);
        found.is_none()
    };
    // The turn is given back once the outcome is remembered.
    let (drawn, _turn) = draw(|| LayeredPicture::read_shared(Arc::clone(bytes)), &key.1, limit, stop, wanted);
    let made = match drawn {
        Ok(flat) => Ok((flat.psd, Inexact { approximated: flat.approximated, unreadable: flat.unreadable })),
        Err(Undrawn::No(why)) => Err(why),
        Err(Undrawn::Cancelled) => return found,
    };
    Some(remember(key, source, made))
}

/// What a render draws for a placed PSD with a choice of layers.
pub(crate) enum Chosen {
    /// The copy.
    Copy(AssetData),
    /// Not drawn yet, or not needed: what is cached of an earlier copy of it (decodes under this key)
    /// is drawn meanwhile.
    Making(Option<SourceKey>),
    /// What a graphic without a choice draws: the choice is what the file shows, the copy can't be
    /// drawn, or the linked file can't be had.
    AsFile,
}

/// The copy of `asset` (a placed PSD) with the layers `hidden` hidden. One made before that is gone isn't
/// drawn again while what is cached of it (decodes under its key) is `covered` enough to draw. Else it
/// is drawn on a thread of its own, never here: that takes long, and the turn. With `wait`, for a render
/// that isn't followed by another, it isn't asked for either; only a linked file is read here, to tell
/// one that is missing.
pub(crate) fn chosen(asset: &Asset, hidden: &[String], wait: bool, covered: impl Fn(SourceKey) -> bool) -> Chosen {
    let data = &asset.data;
    let key: Key = (data.key(), hidden.to_vec());
    let job = job_key(("picture layers", &key));
    let as_file = |problem: Option<LayerProblem>| {
        if let Some(problem) = problem {
            note(job_key((job, problem)), &asset.name, problem);
            not_shown(&asset.name, Some(problem));
        }
        Chosen::AsFile
    };
    let settled = |found: Found| match found {
        Found::Ready(copy, _) => Chosen::Copy(copy),
        Found::No(why) => as_file(why.problem()),
        Found::Gone(_) | Found::Unknown => as_file(None),
    };
    let making = |gone: Option<SourceKey>| {
        not_shown(&asset.name, None);
        Chosen::Making(gone)
    };
    let gone = match find(&key) {
        Found::Gone(id) => Some(id),
        Found::Unknown => None,
        found => return settled(found),
    };
    let missing = || crate::images::unavailable(data).map(unavailable_problem);
    if let Some(problem) = missing() {
        return as_file(Some(problem));
    }
    if gone.is_some_and(&covered) {
        return Chosen::Making(gone);
    }
    if wait {
        if crate::images::load_bytes(data, false).is_none() {
            return as_file(missing());
        }
        // The view isn't kept as it is: the copy may be there the next time.
        crate::images::defer();
        return making(gone);
    }
    let (source, drawn) = (data.clone(), key.clone());
    let queued = draw_later(job, data.key().0, move || {
        if let Some(bytes) = crate::images::load_bytes(&source, true) {
            make(drawn, &bytes, SCREEN_LIMIT, &|| false);
        }
    });
    match queued {
        Queued::Yes => making(gone),
        Queued::Ran => match missing() {
            Some(problem) => as_file(Some(problem)),
            None => settled(find(&key)),
        },
    }
}

/// Why the layers of a linked file that can't be had aren't shown as chosen.
fn unavailable_problem(why: Unavailable) -> LayerProblem {
    match why {
        Unavailable::Missing | Unavailable::NoLoader => LayerProblem::Missing,
        Unavailable::Modified => LayerProblem::Changed,
        Unavailable::TooLarge => LayerProblem::TooLarge,
    }
}

/// What an export draws for a placed PSD with a choice of layers.
#[derive(Clone, Debug)]
pub enum PictureLayers {
    /// The file as it is: the choice is what it shows, or it has no layers or is no PSD.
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
    /// The file as it is, because its layers can't be drawn as chosen; or, for
    /// [`LayerProblem::Missing`], what stands in for it.
    Stored(LayerProblem),
    /// The caller's `stop` ended it. Nothing is known of the picture.
    Cancelled,
}

/// For an export: the placed PSD `data` with the layers whose keys are in `hidden` hidden and the others
/// shown. A copy the canvas has is used; else it is drawn here, for up to 5 minutes from when no other
/// drawing runs. One that took longer isn't tried again. A linked file that has changed is drawn as it is
/// now, as exports use it.
///
/// `stop` means that the caller doesn't want the picture any more, and nothing else: it needs no clock.
/// It is asked often, also while another drawing has to end first.
pub fn picture_layers(data: &AssetData, hidden: &[String], stop: &dyn Fn() -> bool) -> PictureLayers {
    let (bytes, changed) = match data.load_for_output() {
        Ok(loaded) => loaded,
        Err(why) => return PictureLayers::Stored(unavailable_problem(why)),
    };
    // Bytes that aren't the ones placed get a key of their own.
    let id = if changed { SourceKey::fresh() } else { data.key() };
    match make((id, hidden.to_vec()), &bytes, EXPORT_LIMIT, stop) {
        None => PictureLayers::Cancelled,
        Some(Found::Ready(data, inexact)) => PictureLayers::Drawn { data, approximated: inexact.approximated, unreadable: inexact.unreadable },
        Some(Found::No(why)) => why.problem().map_or(PictureLayers::AsSaved, PictureLayers::Stored),
        Some(Found::Gone(_) | Found::Unknown) => PictureLayers::AsSaved,
    }
}

/// A placed PSD that a render drew without the layers chosen for it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LayersNotShown {
    /// The graphic's name.
    pub name: String,
    /// Why the picture saved in the file, or its preview, stands in. `None`: the layers aren't drawn yet,
    /// and what is cached of them, or a light box, does.
    pub problem: Option<LayerProblem>,
}

thread_local! {
    /// Those of the render on this thread.
    static NOT_SHOWN: RefCell<Vec<LayersNotShown>> = const { RefCell::new(Vec::new()) };
}

fn not_shown(name: &str, problem: Option<LayerProblem>) {
    NOT_SHOWN.with_borrow_mut(|all| {
        // A graphic is looked at more than once in a render, and can be placed many times.
        if !all.iter().any(|one| one.name == name && one.problem == problem) {
            all.push(LayersNotShown { name: name.to_string(), problem });
        }
    });
}

/// Those noted on this thread since the last call.
pub(crate) fn take_not_shown() -> Vec<LayersNotShown> {
    NOT_SHOWN.take()
}

/// Notes remembered as told; all are forgotten beyond this.
const MAX_TOLD: usize = 4096;

#[derive(Default)]
struct Notes {
    untold: Vec<(String, LayerProblem)>,
    /// The sources and choices noted, each with its problem.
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
/// Each source and choice is told once, and again when the reason is another.
pub fn take_layer_notes() -> Vec<(String, LayerProblem)> {
    let mut notes = NOTES.lock().unwrap_or_else(PoisonError::into_inner);
    notes.as_mut().map(|n| std::mem::take(&mut n.untold)).unwrap_or_default()
}

#[cfg(test)]
mod tests;
