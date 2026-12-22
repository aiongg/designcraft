//! The artwork of an EPS as vectors: craft-ps runs its PostScript and writes what it paints as a
//! PDF page the size of the bounding box, which is then drawn and exported as a placed PDF is.
//!
//! Every reader asks here, so all of them show the same picture: the artwork when there is some,
//! else the file's stand-in ([`crate::eps_proxy`]). A file is converted once per content. It can
//! take seconds and a file may be hostile, so callers that must not wait ask [`eps_facts`].

use std::cell::RefCell;
use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::{Arc, Mutex, PoisonError};

use craft_ps::read::{Limits, eps_to_pdf};

/// The most PostScript operations one file may run, on the desktop.
const MAX_STEPS: u64 = 50_000_000;
/// The most memory one conversion may take on the desktop. It leaves room beside the document, its
/// decoded images and the render cache; craft-ps's own limit is twice as much.
const MAX_MEMORY: usize = 512 << 20;
/// The stack of the thread a file is converted on, whichever thread asks: PostScript nests deeply.
#[cfg(not(target_arch = "wasm32"))]
const STACK: usize = 64 << 20;

/// Files whose outcome is remembered; the ones asked for longest ago are forgotten beyond this.
const MAX_FILES: usize = 1024;
/// The converted pages kept, in number and in bytes. A file whose page was dropped is converted
/// again when it is drawn; what was found about it stays.
const MAX_PAGES: usize = 64;
const MAX_PAGE_BYTES: usize = 128 << 20;

/// The fonts and warnings listed for one file, and the characters of a text the file itself gives.
const MAX_LISTED: usize = 50;
const MAX_TEXT: usize = 120;

/// The smallest side of artwork that can be converted, in points: craft-ps makes no smaller page.
const MIN_SIDE: f64 = 1.0;

/// An EPS's artwork as a PDF of one page, the size of its bounding box.
#[derive(Clone, Debug)]
pub struct VectorEps {
    pub pdf: Arc<Vec<u8>>,
    pub notes: Arc<EpsNotes>,
}

/// What a conversion has to say about the artwork it made.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct EpsNotes {
    /// What isn't drawn as the file describes it, in English: a sentence for each of
    /// `substituted_fonts`, in their order, then the others.
    pub warnings: Vec<String>,
    /// The fonts the file names but doesn't hold, in the order it first asks for them.
    pub substituted_fonts: Vec<String>,
}

/// Why an EPS has no artwork to draw: a sentence in English.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EpsError {
    reason: String,
    /// The file shows something without its artwork.
    has_picture: bool,
}

impl EpsError {
    fn new(reason: impl Into<String>) -> Self {
        EpsError { reason: reason.into(), has_picture: false }
    }

    fn unreadable() -> Self {
        Self::new("The file contains no readable artwork.")
    }
}

impl std::fmt::Display for EpsError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.reason)
    }
}

impl std::error::Error for EpsError {}

/// What an EPS is drawn from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EpsMode {
    /// Its artwork, all of it as the file describes it.
    Vector,
    /// Its artwork, with something replaced or missing.
    VectorWarnings,
    /// The picture that can be had without its artwork.
    Preview,
    /// A grey box with a cross.
    Placeholder,
}

impl EpsMode {
    pub fn as_str(self) -> &'static str {
        match self {
            EpsMode::Vector => "vector",
            EpsMode::VectorWarnings => "vectorWarnings",
            EpsMode::Preview => "preview",
            EpsMode::Placeholder => "placeholder",
        }
    }
}

/// How an EPS is drawn and why ([`eps_facts`]).
#[derive(Clone, Debug)]
pub struct EpsFacts {
    pub mode: EpsMode,
    /// Its artwork hasn't been converted yet: it is drawn from its stand-in meanwhile.
    pub pending: bool,
    /// Why it isn't drawn from its artwork; `None` when it is, and while it is pending.
    pub reason: Option<String>,
    pub notes: Arc<EpsNotes>,
}

/// The artwork of an EPS as a PDF. Converting can take seconds, and other conversions go first:
/// never call it on a thread that has to stay responsive.
pub fn eps_vector_pdf(bytes: &[u8]) -> Result<VectorEps, EpsError> {
    if !crate::is_eps(bytes) || crate::eps_size(bytes).is_none() {
        return Err(EpsError::unreadable());
    }
    // One at a time, so the memory limit holds for the process and equal files wait for one
    // conversion.
    static CONVERTING: Mutex<()> = Mutex::new(());
    let key = Key::of(bytes);
    if let Some(known) = with(|c| c.page(key)) {
        return known;
    }
    let _turn = CONVERTING.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(known) = with(|c| c.page(key)) {
        return known;
    }
    let made = convert_apart(bytes).map_err(|e| EpsError { has_picture: crate::eps::has_picture(bytes), ..e });
    with(|c| c.keep(key, &made));
    made
}

/// How the EPS `bytes` is drawn; `None` for another file. With `wait` it is converted first when it
/// has to be ([`eps_vector_pdf`]), else a file not converted yet is `pending`.
pub fn eps_facts(bytes: &[u8], wait: bool) -> Option<EpsFacts> {
    if !crate::is_eps(bytes) {
        return None;
    }
    let known = match crate::eps_size(bytes) {
        Some(_) => with(|c| c.notes(Key::of(bytes))),
        None => Some(Err(EpsError::unreadable())),
    };
    let known = known.or_else(|| wait.then(|| eps_vector_pdf(bytes).map(|made| made.notes)));
    let pending = known.is_none();
    let (mode, reason, notes) = match known {
        Some(Ok(notes)) if notes.warnings.is_empty() => (EpsMode::Vector, None, notes),
        Some(Ok(notes)) => (EpsMode::VectorWarnings, None, notes),
        Some(Err(e)) => (if e.has_picture { EpsMode::Preview } else { EpsMode::Placeholder }, Some(e.reason), Arc::default()),
        None => (EpsMode::Preview, None, Arc::default()),
    };
    Some(EpsFacts { mode, pending, reason, notes })
}

/// What an export says about the EPS `name` that it shows without its artwork.
pub fn eps_stand_in_warning(name: &str, bytes: &[u8]) -> String {
    if crate::eps::has_picture(bytes) { format!("{name}: EPS drawn from its preview.") } else { format!("{name}: EPS drawn as a placeholder.") }
}

/// Names a file by its content.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct Key(u64, usize);

impl Key {
    fn of(bytes: &[u8]) -> Self {
        let mut hasher = DefaultHasher::new();
        bytes.hash(&mut hasher);
        Key(hasher.finish(), bytes.len())
    }
}

/// The outcome of a conversion.
struct Known {
    notes: Result<Arc<EpsNotes>, EpsError>,
    /// `None` for a file without artwork, and once it made room for others.
    pdf: Option<Arc<Vec<u8>>>,
    /// When it was last asked for.
    stamp: u64,
}

#[derive(Default)]
struct Cache {
    files: HashMap<Key, Known>,
    clock: u64,
}

fn with<R>(f: impl FnOnce(&mut Cache) -> R) -> R {
    static CACHE: Mutex<Option<Cache>> = Mutex::new(None);
    let mut cache = CACHE.lock().unwrap_or_else(PoisonError::into_inner);
    f(cache.get_or_insert_with(Cache::default))
}

impl Cache {
    fn asked(&mut self, key: Key) -> Option<&Known> {
        self.clock += 1;
        let known = self.files.get_mut(&key)?;
        known.stamp = self.clock;
        Some(known)
    }

    fn notes(&mut self, key: Key) -> Option<Result<Arc<EpsNotes>, EpsError>> {
        self.asked(key).map(|known| known.notes.clone())
    }

    /// `None` for a file that has to be converted (again).
    fn page(&mut self, key: Key) -> Option<Result<VectorEps, EpsError>> {
        let known = self.asked(key)?;
        match &known.notes {
            Ok(notes) => known.pdf.as_ref().map(|pdf| Ok(VectorEps { pdf: Arc::clone(pdf), notes: Arc::clone(notes) })),
            Err(e) => Some(Err(e.clone())),
        }
    }

    fn keep(&mut self, key: Key, made: &Result<VectorEps, EpsError>) {
        self.clock += 1;
        let (notes, pdf) = match made {
            Ok(made) => (Ok(Arc::clone(&made.notes)), Some(Arc::clone(&made.pdf))),
            Err(e) => (Err(e.clone()), None),
        };
        self.files.insert(key, Known { notes, pdf, stamp: self.clock });
        self.make_room(key);
    }

    /// Drops the pages, then the files, asked for longest ago, never those of `newest`.
    fn make_room(&mut self, newest: Key) {
        loop {
            let pages = self.files.values().filter_map(|known| known.pdf.as_ref());
            let (count, bytes) = pages.fold((0usize, 0usize), |(n, sum), pdf| (n + 1, sum.saturating_add(pdf.len())));
            if count <= MAX_PAGES && bytes <= MAX_PAGE_BYTES {
                break;
            }
            let held = self.files.iter_mut().filter(|(key, known)| **key != newest && known.pdf.is_some());
            let Some((_, oldest)) = held.min_by_key(|(_, known)| known.stamp) else { break };
            oldest.pdf = None;
        }
        while self.files.len() > MAX_FILES {
            let others = self.files.iter().filter(|(key, _)| **key != newest);
            let Some(oldest) = others.min_by_key(|(_, known)| known.stamp).map(|(key, _)| *key) else { break };
            self.files.remove(&oldest);
        }
    }
}

/// [`convert`] on a thread of its own, whose stack is the same whoever asks. A panic there is a
/// file that can't be read.
#[cfg(not(target_arch = "wasm32"))]
fn convert_apart(bytes: &[u8]) -> Result<VectorEps, EpsError> {
    std::thread::scope(|scope| {
        let work = std::thread::Builder::new().name("designcraft-eps".into()).stack_size(STACK).spawn_scoped(scope, || convert(bytes));
        match work {
            Ok(work) => work.join().unwrap_or_else(|_| Err(EpsError::unreadable())),
            Err(e) => {
                log::warn!("converting an EPS without a thread of its own: {e}");
                convert(bytes)
            }
        }
    })
}

/// The web has no threads.
#[cfg(target_arch = "wasm32")]
fn convert_apart(bytes: &[u8]) -> Result<VectorEps, EpsError> {
    convert(bytes)
}

fn limits() -> Limits {
    let defaults = Limits::default();
    // The web keeps craft-ps's own, smaller ones.
    let (steps, memory) = if cfg!(target_arch = "wasm32") { (defaults.steps, defaults.memory) } else { (MAX_STEPS, MAX_MEMORY) };
    Limits { steps, memory, fallback_font: Some(stand_in_font), ..defaults }
}

thread_local! {
    /// The fonts the conversion on this thread asked [`stand_in_font`] for: the callback is a plain
    /// function and can hold nothing itself.
    static ASKED: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

/// The default document font, for the font `name` an EPS doesn't hold.
fn stand_in_font(name: &[u8]) -> Option<&'static [u8]> {
    let name = file_text(&String::from_utf8_lossy(name));
    ASKED.with(|asked| {
        if let Ok(mut asked) = asked.try_borrow_mut()
            && asked.len() < MAX_LISTED
            && !asked.contains(&name)
        {
            asked.push(name);
        }
    });
    Some(designcraft_fonts::default_font_data())
}

fn convert(bytes: &[u8]) -> Result<VectorEps, EpsError> {
    let (w, h) = crate::eps_size(bytes).ok_or_else(EpsError::unreadable)?;
    if w < MIN_SIDE || h < MIN_SIDE {
        return Err(EpsError::new("The artwork is less than 1 point wide or high."));
    }
    ASKED.with(RefCell::take);
    let converted = eps_to_pdf(bytes, limits());
    let substituted_fonts = ASKED.with(RefCell::take);
    let converted = converted.map_err(|e| refusal(&e))?;
    if blank_page(converted.bbox).is_some_and(|blank| blank == converted.pdf) {
        // What it skipped, or ran into, tells more than that nothing came of it.
        return Err(converted.warnings.last().map_or_else(EpsError::unreadable, |w| refusal(w)));
    }
    let default = designcraft_fonts::DEFAULT_FAMILY;
    let mut warnings: Vec<String> = substituted_fonts.iter().map(|name| format!("Font {name} is not in the file; {default} is used.")).collect();
    for warning in converted.warnings.iter().map(|w| warning_text(w)) {
        if warnings.len() >= substituted_fonts.len() + MAX_LISTED {
            break;
        }
        if !warnings.contains(&warning) {
            warnings.push(warning);
        }
    }
    Ok(VectorEps { pdf: Arc::new(older(converted.pdf)), notes: Arc::new(EpsNotes { warnings, substituted_fonts }) })
}

/// `pdf` marked as PDF 1.4, so that exports of that version take it: craft-ps marks it 1.5 for the
/// text it attaches to glyphs, which readers of 1.4 skip, and uses nothing else newer.
fn older(mut pdf: Vec<u8>) -> Vec<u8> {
    if let Some(version) = pdf.first_chunk_mut::<8>()
        && version == b"%PDF-1.5"
    {
        *version = *b"%PDF-1.4";
    }
    pdf
}

/// The PDF of an EPS with this bounding box that paints nothing: craft-ps writes the same bytes for
/// every such file, and doesn't say otherwise that it painted nothing.
fn blank_page([x0, y0, x1, y1]: [f64; 4]) -> Option<Vec<u8>> {
    let boxed = format!("{x0} {y0} {x1} {y1}");
    let empty = format!("%!PS-Adobe-3.0 EPSF-3.0\n%%BoundingBox: {boxed}\n%%HiResBoundingBox: {boxed}\n%%EOF\n");
    eps_to_pdf(empty.as_bytes(), Limits::default()).ok().map(|blank| blank.pdf)
}

/// Whether craft-ps's `message` says that the file ran into a limit.
fn over_limit(message: &str) -> bool {
    const LIMITS: [&str; 5] = [
        "the program runs too long",
        "out of memory",
        "the program reads too much data",
        "executable name resolution limit",
        "PostScript (path limit)",
    ];
    // An error of a program that nests or repeats without end, too.
    const ERRORS: [&str; 5] = ["limitcheck", "VMerror", "stackoverflow", "execstackoverflow", "dictstackoverflow"];
    LIMITS.contains(&message) || postscript_error(message).is_some_and(|error| ERRORS.iter().any(|e| error.starts_with(e)))
}

/// "undefined in glorp" from the error that ended a program, which craft-ps gives with the stack and
/// the names run before it.
fn postscript_error(message: &str) -> Option<String> {
    let error = message.strip_prefix("PostScript error ")?;
    let error = error.split_once("; after ").map_or(error, |(error, _)| error);
    let error = error.trim_end();
    Some(file_text(error.strip_suffix(" in").unwrap_or(error)))
}

/// Why a file that ended with `message` has nothing to show.
fn refusal(message: &str) -> EpsError {
    if over_limit(message) {
        return EpsError::new("The file used too much time or memory.");
    }
    match postscript_error(message) {
        Some(error) => EpsError::new(format!("The file contains no readable artwork ({error}).")),
        None => EpsError::unreadable(),
    }
}

/// craft-ps's `message` about artwork that was drawn, as a sentence.
fn warning_text(message: &str) -> String {
    if over_limit(message) {
        return "Drawing stopped at the time or memory limit; the rest of the file is missing.".into();
    }
    match postscript_error(message) {
        Some(error) => format!("Drawing stopped at an error in the file ({error}); the rest of the file is missing."),
        None => format!("Not drawn as the file describes it: {}.", file_text(message)),
    }
}

/// `text` from a file as one short line.
fn file_text(text: &str) -> String {
    let mut out: String = text.chars().map(|c| if c.is_control() { ' ' } else { c }).take(MAX_TEXT).collect();
    if text.chars().nth(MAX_TEXT).is_some() {
        out.push('…');
    }
    out
}
