//! What commands say about placed EPS files: whether each is drawn from its artwork, from its preview or
//! as a placeholder, and why ([`designcraft_images::eps_facts`]).
//!
//! Converting a file can take seconds. A session without a window converts the files a command
//! reports on first ([`settle`]); one with a window ([`Session::defer_eps`]) never waits: a file that
//! isn't converted yet is `epsPending` and is converted on a thread of its own, after which
//! [`designcraft_render::images::generation`] advances.

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, PoisonError};

use designcraft_doc::{Asset, AssetData, Document, ItemId, SourceKey};
use designcraft_images::{EpsFacts, EpsMode, EpsNotes};
use serde_json::{Value, json};

use crate::Session;

/// The type of an EPS ([`designcraft_images::mime`]).
const MIME: &str = "application/postscript";

/// What was found about the bytes a key names, kept because linked bytes don't stay in memory. A
/// key is never reused for other bytes.
#[derive(Clone)]
enum Known {
    Facts(EpsFacts),
    /// The linked file couldn't be read when the links last changed
    /// ([`designcraft_doc::asset_data::link_generation`]).
    Unavailable(u64),
}

static KNOWN: Mutex<BTreeMap<SourceKey, Known>> = Mutex::new(BTreeMap::new());

/// Files remembered; beyond this all are forgotten, and found again from their content.
const MAX_KNOWN: usize = 4096;

fn known(key: SourceKey) -> Option<Known> {
    KNOWN.lock().unwrap_or_else(PoisonError::into_inner).get(&key).cloned()
}

fn remember(key: SourceKey, what: Known) {
    let mut known = KNOWN.lock().unwrap_or_else(PoisonError::into_inner);
    if known.len() >= MAX_KNOWN && !known.contains_key(&key) {
        known.clear();
    }
    known.insert(key, what);
}

/// How the EPS in `data` is drawn. With `wait` its file is read and converted when that hasn't been
/// done; otherwise a file nothing is known about yet is `pending`. `None` for another file, and for a
/// linked one that can't be read: it is drawn from the document's proxy.
fn facts(data: &AssetData, wait: bool) -> Option<EpsFacts> {
    // The web converts in place wherever it draws.
    let wait = wait || cfg!(target_arch = "wasm32");
    let generation = designcraft_doc::asset_data::link_generation();
    match known(data.key()) {
        Some(Known::Facts(facts)) => return Some(facts),
        Some(Known::Unavailable(at)) if at == generation => return None,
        _ => {}
    }
    let pending = || EpsFacts { mode: EpsMode::Preview, pending: true, reason: None, notes: Arc::<EpsNotes>::default() };
    if !wait && is_requested(data.key()) {
        return Some(pending());
    }
    let bytes = if wait { data.load().ok() } else { data.resident() };
    let Some(bytes) = bytes else {
        if wait {
            remember(data.key(), Known::Unavailable(generation));
            return None;
        }
        return Some(pending());
    };
    let facts = designcraft_images::eps_facts(&bytes, wait)?;
    if !facts.pending {
        remember(data.key(), Known::Facts(facts.clone()));
    }
    Some(facts)
}

/// How the graphic `a` is drawn, when it is an EPS ([`facts`]); one that is `pending` is converted in
/// the background.
fn asset_facts(a: &Asset) -> Option<EpsFacts> {
    if a.mime != MIME {
        return None;
    }
    let facts = facts(&a.data, false)?;
    if facts.pending {
        request(&a.data);
    }
    Some(facts)
}

/// Whether the graphic `a` is an EPS drawn as vectors, so that its `pixels` say nothing about its
/// resolution. One not converted yet counts as such.
pub(crate) fn is_vector(a: &Asset) -> bool {
    asset_facts(a).is_some_and(|facts| facts.reason.is_none())
}

/// Convert every EPS that `s`'s document uses and isn't converted yet, unless a window waits.
pub(crate) fn settle(s: &Session) {
    if s.defer_eps {
        return;
    }
    let Some(st) = s.active() else { return };
    if !st.doc.assets.values().any(|a| a.mime == MIME) {
        return;
    }
    for a in st.doc.used_assets().iter().filter_map(|id| st.doc.assets.get(id)).filter(|a| a.mime == MIME) {
        facts(&a.data, true);
    }
}

/// Why an EPS isn't drawn from its artwork, as one sentence; `None` when it is.
fn stand_in(facts: &EpsFacts) -> Option<String> {
    let reason = facts.reason.as_deref()?;
    Some(match facts.mode {
        EpsMode::Placeholder => format!("Drawn as a placeholder: no preview and the artwork could not be read: {reason}"),
        _ => format!("Drawn from its preview: {reason}"),
    })
}

/// What placing the graphic `a` has to say about how it is drawn; nothing yet for an EPS that a
/// window converts in the background.
pub(super) fn place_warnings(s: &Session, a: &Asset) -> Vec<String> {
    if a.mime != MIME {
        return Vec::new();
    }
    let facts = if s.defer_eps { asset_facts(a) } else { facts(&a.data, true) };
    facts.map_or_else(Vec::new, |facts| match stand_in(&facts) {
        Some(why) => vec![why],
        None => facts.notes.warnings.clone(),
    })
}

/// Graphic `id` was just placed: a window tells how it is drawn once that is known.
pub(super) fn placed(s: &mut Session, id: ItemId) {
    if !s.defer_eps {
        return;
    }
    let placed = s.active().and_then(|st| {
        let a = st.doc.assets.get(&st.doc.item(id)?.graphic()?.asset).filter(|a| a.mime == MIME)?;
        Some((a.name.clone(), a.data.clone()))
    });
    s.placed_eps.extend(placed);
}

/// How an EPS that was just placed is drawn.
#[derive(Debug)]
pub struct PlacedEps {
    pub name: String,
    /// Why it isn't drawn from its artwork; `None` when it is.
    pub reason: Option<String>,
    /// Whether there is nothing else to show of it either.
    pub placeholder: bool,
    /// How many things about its artwork aren't as the file describes them.
    pub warnings: usize,
}

/// The EPS placed last of those whose artwork has been read since they were placed, for the status
/// line of a window ([`Session::defer_eps`]).
pub fn take_placed_eps(s: &mut Session) -> Option<PlacedEps> {
    let mut last = None;
    s.placed_eps.retain(|(name, data)| {
        let Some(facts) = facts(data, false) else { return false };
        if facts.pending {
            request(data);
            return true;
        }
        let placeholder = facts.mode == EpsMode::Placeholder;
        last = Some(PlacedEps { name: name.clone(), reason: facts.reason, placeholder, warnings: facts.notes.warnings.len() });
        false
    });
    last
}

/// Add how the graphic `a` is drawn to its row of `links.list`, when it is an EPS.
pub(super) fn add_to_row(row: &mut Value, a: &Asset) {
    let Some(facts) = asset_facts(a) else { return };
    let mut say = |key: &str, value: Value| row[key] = value;
    say("epsMode", json!(facts.mode.as_str()));
    say("epsWarnings", json!(facts.notes.warnings));
    say("substitutedFonts", json!(facts.notes.substituted_fonts));
    if facts.pending {
        say("epsPending", json!(true));
    }
    if let Some(reason) = &facts.reason {
        say("epsReason", json!(reason));
    }
}

/// What `import.inspect` says about the EPS file `bytes`; `None` for another file.
pub(super) fn inspect(s: &Session, bytes: &[u8]) -> Option<Vec<(&'static str, Value)>> {
    if !designcraft_images::is_eps(bytes) {
        return None;
    }
    let data = AssetData::embedded(bytes.to_vec());
    let facts = facts(&data, !s.defer_eps)?;
    if facts.pending {
        request(&data);
    }
    let mut vector = json!({"mode": facts.mode.as_str(), "warnings": facts.notes.warnings, "substitutedFonts": facts.notes.substituted_fonts});
    if facts.pending {
        vector["pending"] = json!(true);
    }
    if let Some(reason) = &facts.reason {
        vector["reason"] = json!(reason);
    }
    Some(vec![
        ("format", json!("eps")),
        ("boundingBox", json!(designcraft_images::eps_bounding_box(bytes))),
        ("hasPreview", json!(designcraft_images::eps_preview(bytes).is_some())),
        ("vector", vector),
    ])
}

/// `d` with each EPS it uses as a picture of what it shows, for exports that take no vectors, and
/// what to say about them. An EPS whose file is missing stays: the export has the document's preview.
pub(super) fn with_images(d: &Document) -> (Cow<'_, Document>, Vec<String>) {
    let mut out = Cow::Borrowed(d);
    let mut warnings = Vec::new();
    if !d.assets.values().any(|a| a.mime == MIME) {
        return (out, warnings);
    }
    for id in d.used_assets() {
        let Some(a) = d.assets.get(&id).filter(|a| a.mime == MIME) else { continue };
        let Ok(got) = designcraft_images::output_bytes(a) else { continue };
        if got.proxied {
            continue;
        }
        let Some(image) = designcraft_render::eps_png(&got.bytes) else { continue };
        warnings.extend(got.warning);
        if image.reason.is_some() {
            warnings.push(designcraft_images::eps_stand_in_warning(&a.name, &got.bytes));
        }
        if let Some(a) = out.to_mut().assets.get_mut(&id) {
            let a = Arc::make_mut(a);
            a.mime = "image/png".into();
            a.pixels = designcraft_render::image_size(&image.png);
            a.clear_link();
            a.storage = designcraft_doc::Storage::Embedded;
            a.data = AssetData::embedded(image.png);
        }
    }
    (out, warnings)
}

/// Convert the EPS in `data` in the background, reading its file when it isn't in memory.
fn request(data: &AssetData) {
    #[cfg(not(target_arch = "wasm32"))]
    background::request(data);
    #[cfg(target_arch = "wasm32")]
    let _ = data;
}

/// Whether a [`request`] for the bytes `key` names is still to be done.
fn is_requested(key: SourceKey) -> bool {
    #[cfg(not(target_arch = "wasm32"))]
    {
        background::is_requested(key)
    }
    #[cfg(target_arch = "wasm32")]
    {
        let _ = key;
        false
    }
}

#[cfg(not(target_arch = "wasm32"))]
mod background {
    //! One thread, as conversions run one at a time anyway; it ends when nothing is left to convert.

    use std::collections::VecDeque;
    use std::panic::{AssertUnwindSafe, catch_unwind};
    use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

    use designcraft_doc::{AssetData, SourceKey};

    use crate::file_access::{AutomationRoots, confine, current};

    struct Job {
        data: AssetData,
        /// The folders whoever asked may read.
        roots: Option<Arc<AutomationRoots>>,
    }

    struct Queue {
        jobs: VecDeque<Job>,
        busy: Option<SourceKey>,
        running: bool,
    }

    static QUEUE: Mutex<Queue> = Mutex::new(Queue { jobs: VecDeque::new(), busy: None, running: false });

    fn queue() -> MutexGuard<'static, Queue> {
        QUEUE.lock().unwrap_or_else(PoisonError::into_inner)
    }

    impl Queue {
        fn holds(&self, key: SourceKey) -> bool {
            self.busy == Some(key) || self.jobs.iter().any(|job| job.data.key() == key)
        }
    }

    pub(super) fn is_requested(key: SourceKey) -> bool {
        queue().holds(key)
    }

    pub(super) fn request(data: &AssetData) {
        let key = data.key();
        let mut q = queue();
        if q.holds(key) {
            return;
        }
        q.jobs.push_back(Job { data: data.clone(), roots: current() });
        if !q.running {
            q.running = std::thread::Builder::new().name("designcraft-eps-queue".into()).spawn(run).is_ok();
        }
    }

    fn next() -> Option<Job> {
        let mut q = queue();
        let job = q.jobs.pop_front();
        q.busy = job.as_ref().map(|job| job.data.key());
        q.running = job.is_some();
        job
    }

    fn run() {
        while let Some(Job { data, roots }) = next() {
            // A file that trips a decoder is left as it is.
            let found = catch_unwind(AssertUnwindSafe(|| confine(roots.as_ref(), || super::facts(&data, true))));
            if !matches!(found, Ok(Some(_))) {
                log::warn!("an EPS could not be converted in the background");
            }
            designcraft_render::images::advance();
        }
    }
}
