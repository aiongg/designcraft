//! Preflight Book: checks the documents of the open book one after another, keeps what was found
//! for each of them while the book is open, and tells when a result no longer holds.
//!
//! [`begin`] takes what the check needs out of the session, so a [`BookRun`] can go on on another
//! thread; [`store`] and [`finish`] put its results in the book that is still open. `book.preflight`
//! does all of it at once.

use std::collections::HashSet;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::SystemTime;

use designcraft_compose::Cache;
use designcraft_doc::presets::same_name;
use designcraft_doc::{Document, UserDictionaries};
use serde_json::{Value, json};

use super::{Book, MAX_BATCH_CHAPTERS, chapter, identity, load_in, member_name, member_status, no_book, real_location, regular_file, targets};
use crate::cmd::preflight::report::{Format, Found, Part, Report, profile_fact, scope_facts, utc};
use crate::cmd::preflight::{Gate, Issue, Kept, Profiles, Resolved, Scope, counts, full_check_with, in_window, profile_json, scope_params};
use crate::cmd::{LinkListChecks, bad};
use crate::file_access::AutomationRoots;
use crate::{DocState, EngineError, FontScope, Result, Session};

const CMD: &str = "book.preflight";
/// Why a result no longer holds.
const CHANGED: &str = "changed since it was checked";
/// Why a document of a stopped run has no result.
const STOPPED: &str = "the preflight was stopped before this document";
/// Documents a refusal names before "and N more".
const NAMED: usize = 10;

/// A file as the member cache tells one version of it from another.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Stamp {
    len: u64,
    modified: Option<SystemTime>,
}

impl Stamp {
    /// `None` when there is no file at `path` this session may read.
    fn of(path: &str) -> Option<Self> {
        crate::io::file_metadata(path).map(|m| Stamp { len: m.len(), modified: m.modified().ok() })
    }
}

/// What a result was made from.
#[derive(Clone, Copy, Debug)]
enum Source {
    /// Nothing: the stored path names no file that may be opened, so none is looked at.
    Refused,
    /// The member's file; `None`: there was none.
    File(Option<Stamp>),
    /// The document open in this session. `file` is its file, when it held the same.
    Open { uid: u64, revision: u64, file: Option<Stamp> },
}

impl Source {
    /// Whether the member at `path`, open as `open`, is still what was checked. A document opened
    /// after the check and not changed is.
    fn holds(self, path: &str, open: Option<&DocState>) -> bool {
        let file = match self {
            Source::Refused => return true,
            Source::Open { uid, revision, .. } if open.is_some_and(|st| st.uid == uid) => {
                return open.is_some_and(|st| st.revision == revision);
            }
            Source::Open { file: None, .. } => return false,
            Source::Open { file, .. } | Source::File(file) => file,
        };
        open.is_none_or(|st| !st.is_dirty()) && Stamp::of(path) == file
    }
}

/// What was found in one document.
#[derive(Clone, Debug)]
pub struct Checked {
    /// The member's file, by which its result stays with it when the book's order changes.
    file: String,
    source: Source,
    /// The errors and warnings, or why the document was not checked.
    found: std::result::Result<(usize, usize), String>,
    profile: Option<Resolved>,
    kept: Kept,
}

impl Checked {
    /// The errors and warnings; `None` when the document was not checked.
    pub fn counts(&self) -> Option<(usize, usize)> {
        self.found.as_ref().ok().copied()
    }
}

/// The book's latest preflight.
#[derive(Clone, Debug)]
pub struct BookPreflight {
    run: u64,
    /// The profile every document is checked with; `None`: each one's own.
    profile: Option<Resolved>,
    scope: Scope,
    /// The files to check, in book order, and whether each path is refused.
    files: Vec<(String, bool)>,
    results: Vec<Checked>,
    /// When it ended, in seconds after 1970; `None` while it runs.
    finished: Option<i64>,
    stopped: bool,
}

impl BookPreflight {
    fn of(&self, file: &str) -> Option<&Checked> {
        self.results.iter().find(|c| c.file == file)
    }
}

/// The document of a member that is open in the session, as it was when the run began.
struct OpenMember {
    doc: Arc<Document>,
    path: Option<String>,
    cache: Arc<Cache>,
    /// Keeps the document's own fonts loaded should it be closed during the run.
    _fonts: Option<Arc<FontScope>>,
    source: Source,
    profile: Resolved,
}

struct Member {
    file: String,
    /// The name the Book panel shows.
    name: String,
    /// Why the stored path names no file that can be read.
    refused: Option<String>,
    open: Option<OpenMember>,
}

/// The report a run writes, and what it has to say so far.
struct ReportFile {
    format: Format,
    path: Option<String>,
    /// The book's file.
    book: String,
    /// How many documents the book has.
    documents: usize,
    /// Pages are named by their position, not by their section's numbers.
    absolute_pages: bool,
    parts: Vec<Part>,
    /// Documents checked, those with errors, errors, warnings.
    tally: [usize; 4],
}

/// A preflight of the open book's documents, one [`BookRun::check_next`] at a time. It holds one
/// closed document at most.
pub struct BookRun {
    id: u64,
    profile: Option<Resolved>,
    scope: Scope,
    profiles: Profiles,
    dictionaries: Arc<UserDictionaries>,
    roots: Option<Arc<AutomationRoots>>,
    links: LinkListChecks,
    members: Vec<Member>,
    next: usize,
    report: Option<ReportFile>,
}

impl BookRun {
    /// Names the run for [`store`] and [`finish`].
    pub fn id(&self) -> u64 {
        self.id
    }

    pub fn len(&self) -> usize {
        self.members.len()
    }

    pub fn is_empty(&self) -> bool {
        self.members.is_empty()
    }

    /// The document [`BookRun::check_next`] checks: its place in the run, from 0, and name.
    pub fn upcoming(&self) -> Option<(usize, &str)> {
        self.members.get(self.next).map(|m| (self.next, m.name.as_str()))
    }

    /// Checks the next document; `None` after the last. One that can't be checked is a result too.
    pub fn check_next(&mut self) -> Option<Checked> {
        let member = self.members.get(self.next)?;
        self.next += 1;
        let (one, scope, profiles, links) = (self.profile.as_ref(), self.scope, &self.profiles, &mut self.links);
        let dictionaries = &self.dictionaries;
        // The issues themselves are kept for the report only.
        let absolute = self.report.as_ref().map(|r| r.absolute_pages);
        let mut listed = None;
        let mut list = |d: &Document, issues: Vec<Issue>| {
            let n = counts(&issues);
            if let Some(absolute) = absolute {
                let page_name = |page: usize| if absolute { (page + 1).to_string() } else { d.page_name(page) };
                listed = Some(Found::new(d, issues, true, page_name));
            }
            n
        };
        let mut out = Checked { file: member.file.clone(), source: Source::Refused, found: Err(String::new()), profile: None, kept: Kept::default() };
        out.found = crate::file_access::confine(self.roots.as_ref(), || {
            if let Some(why) = &member.refused {
                return Err(why.clone());
            }
            // Taken before the file is read: one that changes meanwhile no longer matches its result.
            out.source = member.open.as_ref().map_or_else(|| Source::File(Stamp::of(&member.file)), |open| open.source);
            let checked = catch_unwind(AssertUnwindSafe(|| match &member.open {
                Some(open) => {
                    out.kept = Kept::of(&open.doc);
                    let used = one.unwrap_or(&open.profile);
                    out.profile = Some(used.clone());
                    // Reads the window's compositions and never changes them.
                    let cache = Cache::over(Arc::clone(&open.cache));
                    let path = open.path.as_deref().map(Path::new);
                    full_check_with(&open.doc, &cache, path, &used.profile, scope, links)
                        .map(|issues| list(&open.doc, issues))
                        .map_err(|e| e.to_string())
                }
                None => {
                    let (d, _fonts) = read_member(&member.file, dictionaries)?;
                    out.kept = Kept::of(&d);
                    let used = one.cloned().unwrap_or_else(|| profiles.opening(&out.kept));
                    let found = full_check_with(&d, &Cache::new(), Some(Path::new(&member.file)), &used.profile, scope, links);
                    out.profile = Some(used);
                    found.map(|issues| list(&d, issues)).map_err(|e| e.to_string())
                }
            }));
            match checked {
                Ok(found) => found,
                Err(payload) => Err(format!("internal error: {}", crate::guard::panic_message(payload.as_ref()))),
            }
        });
        if let Some(report) = &mut self.report {
            report.add(&member.name, &out, listed);
        }
        Some(out)
    }

    /// Writes the report on what was checked, when one was asked for: `{path, bytes}`, or
    /// `{base64, fileName}` without a path. Documents the run did not reach are in it as such.
    pub fn write_report(&mut self) -> Option<Result<Value>> {
        let mut file = self.report.take()?;
        let left = self.members.get(self.next..).unwrap_or_default();
        for member in left {
            file.parts.push(Part { heading: Some(member.name.clone()), facts: vec![fact("Not checked", STOPPED)], found: None });
        }
        let stopped = left.first().map(|m| m.name.as_str());
        let report = file.report(self.members.len(), self.profile.as_ref(), self.scope, stopped);
        Some(crate::file_access::confine(self.roots.as_ref(), || {
            let bytes = report.bytes(file.format)?;
            match &file.path {
                Some(path) => {
                    crate::io::write_file(path, &bytes).map_err(EngineError::Other)?;
                    Ok(json!({"path": path, "bytes": bytes.len()}))
                }
                None => {
                    let name = format!("{} preflight.{}", stem(&file.book), file.format.id());
                    Ok(json!({"base64": crate::cmd::base64_encode(&bytes), "fileName": name}))
                }
            }
        }))
    }
}

fn fact(name: &str, value: impl Into<String>) -> (String, String) {
    (name.to_owned(), value.into())
}

/// The name of the file at `path` without its extension.
fn stem(path: &str) -> String {
    Path::new(path).file_stem().map_or_else(|| "Book".to_owned(), |name| name.to_string_lossy().into_owned())
}

impl ReportFile {
    /// The `report` of `p`, for a report on the open book `b`. A report never takes the place of
    /// the book or one of its documents.
    fn read(s: &Session, b: &Book, p: &Value) -> Result<Option<Self>> {
        let given = match p.get("report") {
            None | Some(Value::Null) => return Ok(None),
            Some(Value::Object(given)) => given,
            Some(_) => return Err(bad(CMD, "`report` is an object: {format?: txt|pdf, path?}")),
        };
        let path = match given.get("path") {
            None | Some(Value::Null) => None,
            Some(Value::String(path)) if !path.is_empty() => Some(path.clone()),
            Some(_) => return Err(bad(CMD, "`report.path` is a file path")),
        };
        let format = match given.get("format") {
            None | Some(Value::Null) => {
                let extension = path.as_deref().and_then(|path| Path::new(path).extension()).and_then(|e| e.to_str());
                extension.and_then(|e| Format::from_id(&e.to_ascii_lowercase())).unwrap_or(Format::Text)
            }
            Some(v) => v.as_str().and_then(Format::from_id).ok_or_else(|| bad(CMD, "`report.format`: txt or pdf"))?,
        };
        if let Some(path) = &path {
            crate::file_access::check_write(path).map_err(EngineError::Other)?;
            let target = real_location(Path::new(path));
            let mut taken = b.documents.iter().filter_map(|stored| chapter(b, stored).ok()).chain([b.path.clone()]);
            if taken.any(|file| real_location(Path::new(&file)) == target) {
                return Err(bad(CMD, format!("{path} belongs to the book; choose another name for the report")));
            }
        }
        Ok(Some(ReportFile {
            format,
            path,
            book: b.path.clone(),
            documents: b.documents.len(),
            absolute_pages: s.prefs.absolute_page_numbers,
            parts: Vec::new(),
            tally: [0; 4],
        }))
    }

    fn add(&mut self, name: &str, checked: &Checked, found: Option<Found>) {
        let mut facts = vec![fact("File", checked.file.as_str())];
        if let Some(used) = &checked.profile {
            facts.push(fact("Profile", profile_fact(used)));
        }
        if matches!(checked.source, Source::Open { .. }) {
            facts.push(fact("Checked", "as it is open, with its unsaved changes"));
        }
        match &checked.found {
            Ok((errors, warnings)) => {
                facts.push(fact("Errors", errors.to_string()));
                facts.push(fact("Warnings", warnings.to_string()));
                self.tally[0] += 1;
                self.tally[1] += usize::from(*errors > 0);
                self.tally[2] += errors;
                self.tally[3] += warnings;
            }
            Err(why) => facts.push(fact("Not checked", why.as_str())),
        }
        let found = found.filter(|_| checked.found.is_ok());
        self.parts.push(Part { heading: Some(name.to_owned()), facts, found });
    }

    /// The report on `asked` documents. `stopped`: the first document a stopped run did not reach.
    fn report(&mut self, asked: usize, profile: Option<&Resolved>, scope: Scope, stopped: Option<&str>) -> Report {
        let mut facts = vec![
            fact("Book", self.book.as_str()),
            fact("Documents", if asked < self.documents { format!("{asked} of {}", self.documents) } else { "all".to_owned() }),
            fact("Profile", profile.map_or_else(|| "each document's own".to_owned(), profile_fact)),
        ];
        facts.extend(utc(designcraft_doc::vars::now()).map(|time| fact("Checked", time)));
        facts.extend(stopped.map(|name| fact("Stopped", format!("before {name}"))));
        facts.extend(scope_facts(scope, None));
        let [checked, faulty, errors, warnings] = self.tally;
        let statistics = [
            ("Documents checked", checked),
            ("Documents not checked", asked.saturating_sub(checked)),
            ("Documents with errors", faulty),
            ("Errors", errors),
            ("Warnings", warnings),
        ];
        Report {
            title: format!("Preflight report: {}", stem(&self.book)),
            facts,
            statistics: statistics.map(|(name, n)| fact(name, n.to_string())).to_vec(),
            parts: std::mem::take(&mut self.parts),
        }
    }
}

/// The document in the member file at `path` as it is once open, with its own fonts, but not
/// opened: linked files are found from the file's folder, and text is set with `dictionaries`.
pub(crate) fn read_member(path: &str, dictionaries: &Arc<UserDictionaries>) -> std::result::Result<(Document, Option<Arc<FontScope>>), String> {
    regular_file(path).map_err(|status| status.error().unwrap_or_default().to_owned())?;
    let fonts = crate::cmd::file::document_fonts(path).0;
    let scope = fonts.as_ref().map_or(0, |scope| scope.0);
    let mut d = load_in(path, scope).map_err(|e| e.to_string())?;
    d.font_scope = scope;
    d.dictionaries = Arc::clone(dictionaries);
    let file = Some(Path::new(path));
    crate::cmd::interchange::resolve_packaged_links(&mut d, file);
    crate::cmd::native_links::resolve(&mut d, file, false);
    crate::colormgmt::register_unrecorded(&d);
    crate::cmd::alpha_wrap::sync(&mut d);
    if d.has_anchored_items() {
        d.fix_anchored_text_frames();
    }
    Ok((d, fonts))
}

/// The key of the member stored as `stored`: its file, or the path as stored when that names none.
fn member_file(b: &Book, stored: &str) -> String {
    chapter(b, stored).unwrap_or_else(|_| stored.to_owned())
}

/// The session's open documents by the file each one is.
fn open_documents(s: &Session) -> Vec<(PathBuf, &DocState)> {
    s.documents().iter().filter_map(|st| Some((identity(st.path.as_deref()?).ok()?, st))).collect()
}

fn open_at<'a>(open: &[(PathBuf, &'a DocState)], file: &str) -> Option<&'a DocState> {
    if open.is_empty() {
        return None;
    }
    let file = identity(file).ok()?;
    open.iter().find(|(path, _)| *path == file).map(|(_, st)| *st)
}

/// Starts `book.preflight` with parameters `p`: refuses what can't run, then makes it the book's
/// latest preflight, with no results yet.
pub fn begin(s: &mut Session, p: &Value) -> Result<BookRun> {
    let documents = targets(s.book.as_ref().ok_or_else(no_book)?, p, CMD)?;
    let profiles = Profiles::of(s);
    let own = match p.get("useEmbedded") {
        None | Some(Value::Null) => false,
        Some(v) => v.as_bool().ok_or_else(|| bad(CMD, "`useEmbedded`: true or false"))?,
    };
    let profile = match p.get("profile") {
        _ if own => None,
        None | Some(Value::Null) => Some(profiles.working()),
        Some(Value::String(name)) => Some(profiles.named(CMD, name)?),
        Some(_) => return Err(bad(CMD, "`profile` is a profile's name")),
    };
    let scope = scope_params(CMD, p, s.prefs.preflight.scope())?;
    let report = ReportFile::read(s, s.book.as_ref().ok_or_else(no_book)?, p)?;
    let mut run = start(s, CMD, &documents, profile, scope, profiles, true)?;
    run.report = report;
    Ok(run)
}

/// Starts a run over `documents`. `live`: a member open in the session is checked as it is there,
/// not as its file is.
fn start(
    s: &mut Session,
    cmd: &str,
    documents: &[usize],
    profile: Option<Resolved>,
    scope: Scope,
    profiles: Profiles,
    live: bool,
) -> Result<BookRun> {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    let b = s.book.as_ref().ok_or_else(no_book)?;
    if documents.is_empty() {
        return Err(bad(cmd, "the book has no documents"));
    }
    if documents.len() > MAX_BATCH_CHAPTERS {
        return Err(bad(cmd, format!("a book preflight checks at most {MAX_BATCH_CHAPTERS} documents")));
    }
    let open = if live { open_documents(s) } else { Vec::new() };
    // A file the book lists twice is checked once.
    let mut seen = HashSet::new();
    let mut members = Vec::with_capacity(documents.len());
    for stored in documents.iter().filter_map(|i| b.documents.get(*i)) {
        let file = member_file(b, stored);
        if !seen.insert(file.clone()) {
            continue;
        }
        let refused = chapter(b, stored).err().map(|e| e.to_string());
        let window = if refused.is_none() { open_at(&open, &file) } else { None };
        let open = window.map(|st| OpenMember {
            doc: Arc::clone(&st.doc),
            path: st.path.clone(),
            cache: Arc::clone(&s.cache),
            _fonts: st.fonts.clone(),
            source: Source::Open { uid: st.uid, revision: st.revision, file: if st.is_dirty() { None } else { Stamp::of(&file) } },
            profile: in_window(s, st),
        });
        members.push(Member { name: member_name(stored).to_owned(), file, refused, open });
    }
    let run = BookRun {
        id: NEXT.fetch_add(1, Ordering::Relaxed),
        profile,
        scope,
        profiles,
        dictionaries: Arc::clone(s.user_dictionaries()),
        roots: crate::file_access::current(),
        links: LinkListChecks::default(),
        members,
        next: 0,
        report: None,
    };
    let record = BookPreflight {
        run: run.id,
        profile: run.profile.clone(),
        scope,
        files: run.members.iter().map(|m| (m.file.clone(), m.refused.is_some())).collect(),
        results: Vec::new(),
        finished: None,
        stopped: false,
    };
    if let Some(b) = s.book.as_mut() {
        b.preflight = Some(Arc::new(record));
    }
    Ok(run)
}

/// The record of run `run`, unless its book was closed or another run began.
fn record(s: &mut Session, run: u64) -> Option<&mut BookPreflight> {
    s.book.as_mut()?.preflight.as_mut().filter(|r| r.run == run).map(Arc::make_mut)
}

/// Keeps a result of run `run`. False when nothing waits for it any more: its book was closed or
/// another run began.
pub fn store(s: &mut Session, run: u64, checked: Checked) -> bool {
    let Some(record) = record(s, run) else { return false };
    record.results.retain(|c| c.file != checked.file);
    record.results.push(checked);
    true
}

/// Ends run `run`. The documents it did not reach are not known.
pub fn finish(s: &mut Session, run: u64) {
    let Some(record) = record(s, run) else { return };
    let left: Vec<(String, bool)> = record.files.iter().filter(|(file, _)| record.of(file).is_none()).cloned().collect();
    record.stopped = !left.is_empty();
    record.results.extend(left.into_iter().map(|(file, refused)| Checked {
        source: if refused { Source::Refused } else { Source::File(Stamp::of(&file)) },
        file,
        found: Err(STOPPED.to_owned()),
        profile: None,
        kept: Kept::default(),
    }));
    record.finished = Some(designcraft_doc::vars::now());
}

/// Whether run `run` still waits for results: its book is open and no other run began.
pub fn running(s: &Session, run: u64) -> bool {
    s.book.as_ref().and_then(|b| b.preflight.as_ref()).is_some_and(|r| r.run == run && r.finished.is_none())
}

/// The book's latest run, going on or ended.
pub fn latest(s: &Session) -> Option<u64> {
    Some(s.book.as_ref()?.preflight.as_ref()?.run)
}

/// Checks everything `run` has left and keeps the results.
fn complete(s: &mut Session, run: &mut BookRun) -> Vec<(String, Checked)> {
    let mut out = Vec::with_capacity(run.len());
    while let Some((_, name)) = run.upcoming() {
        let name = name.to_owned();
        let Some(checked) = run.check_next() else { break };
        store(s, run.id, checked.clone());
        out.push((name, checked));
    }
    finish(s, run.id);
    out
}

/// `book.preflight`.
pub(super) fn run(s: &mut Session, p: &Value) -> Result<Value> {
    let mut run = begin(s, p)?;
    complete(s, &mut run);
    let written = run.write_report().transpose();
    let written =
        written.map_err(|e| EngineError::Other(format!("the documents were checked (book.preflightResult), but there is no report: {e}")))?;
    let mut out = result(s)?;
    if let Some(written) = written {
        out["report"] = written;
    }
    Ok(out)
}

/// The latest preflight's result for one member, as it stands now.
struct Standing<'a> {
    checked: &'a Checked,
    stale: bool,
    /// The profile the document has now, or opens with, when it is not the one it was checked with.
    opens_with: Option<Resolved>,
}

impl Standing<'_> {
    fn counts(&self) -> Option<(usize, usize)> {
        self.checked.counts().filter(|_| !self.stale)
    }

    fn json(&self) -> Value {
        let counts = self.counts();
        let status = match counts {
            None => "unknown",
            Some((0, _)) => "clean",
            Some(_) => "errors",
        };
        let mut v = json!({
            "status": status, "errors": counts.map(|c| c.0), "warnings": counts.map(|c| c.1), "stale": self.stale,
            "profile": self.checked.profile.as_ref().map(profile_json), "profileDiffers": self.opens_with.is_some(),
            "usedOpenDocument": matches!(self.checked.source, Source::Open { .. })
        });
        if let Some(now) = &self.opens_with {
            v["opensWith"] = profile_json(now);
        }
        match &self.checked.found {
            _ if self.stale => v["error"] = json!(CHANGED),
            Err(why) => v["error"] = json!(why),
            Ok(_) => {}
        }
        v
    }
}

/// Looks up how the book's latest preflight stands for each member.
pub(super) struct Standings<'a> {
    s: &'a Session,
    record: &'a BookPreflight,
    open: Vec<(PathBuf, &'a DocState)>,
}

impl<'a> Standings<'a> {
    /// `None` when the open book was not checked.
    pub(super) fn new(s: &'a Session) -> Option<Self> {
        let record = s.book.as_ref()?.preflight.as_deref()?;
        Some(Standings { s, record, open: open_documents(s) })
    }

    fn of(&self, file: &str) -> Option<Standing<'a>> {
        let checked = self.record.of(file)?;
        let open = if matches!(checked.source, Source::Refused) { None } else { open_at(&self.open, file) };
        let stale = !checked.source.holds(file, open);
        let differs = |used: &Resolved| {
            let now = open.map_or_else(|| checked.kept.resolved(self.s), |st| in_window(self.s, st));
            (!same_name(&now.name, &used.name) || now.profile != used.profile).then_some(now)
        };
        // Only counts depend on the profile.
        let opens_with = checked.profile.as_ref().filter(|_| !stale && checked.found.is_ok()).and_then(differs);
        Some(Standing { checked, stale, opens_with })
    }

    /// The `preflight` of the document at `file` in `book.list`: null when it was not checked.
    pub(super) fn row(&self, file: &str) -> Value {
        self.of(file).map_or(Value::Null, |standing| standing.json())
    }
}

/// `book.preflightResult`: the latest preflight as it stands now, null before the first.
pub(super) fn result(s: &Session) -> Result<Value> {
    let b = s.book.as_ref().ok_or_else(no_book)?;
    let Some(standings) = Standings::new(s) else { return Ok(Value::Null) };
    let record = standings.record;
    let (mut checked, mut unknown, mut errors, mut warnings) = (0usize, 0usize, 0usize, 0usize);
    let mut members = Vec::new();
    let mut seen = HashSet::new();
    for (index, stored) in b.documents.iter().enumerate() {
        let file = member_file(b, stored);
        let Some(standing) = standings.of(&file) else { continue };
        let mut row = standing.json();
        row["index"] = json!(index);
        row["path"] = json!(stored);
        row["file"] = json!(file);
        members.push(row);
        // A file listed twice counts once.
        if !seen.insert(file) {
            continue;
        }
        match standing.counts() {
            Some((e, w)) => {
                checked += 1;
                errors += e;
                warnings += w;
            }
            None => unknown += 1,
        }
    }
    let mut v = json!({
        "checked": checked, "unknown": unknown, "errors": errors, "warnings": warnings, "members": members,
        "useEmbedded": record.profile.is_none(), "layers": record.scope.layers, "nonPrinting": record.scope.non_printing,
        "pasteboard": record.scope.pasteboard, "running": record.finished.is_none(), "stopped": record.stopped
    });
    if let Some(profile) = &record.profile {
        v["profile"] = profile_json(profile);
    }
    if let Some(at) = record.finished.and_then(utc) {
        v["finished"] = json!(at);
    }
    Ok(v)
}

/// `names`, cut short after [`NAMED`].
fn listed(names: &[&str]) -> String {
    let more = names.len().saturating_sub(NAMED);
    let shown = names.iter().take(NAMED).copied().collect::<Vec<_>>().join(", ");
    if more > 0 { format!("{shown} and {more} more") } else { shown }
}

/// Does what `p`, the parameters of output command `cmd`, asks for with `preflight`, as
/// `cmd::preflight::gate` does for one document: checks the book's `documents` (indices) before
/// anything is written, with the scope of the Preflight Options. `live` says what the output takes,
/// so that the same is checked: false, every document's file, with the profile it opens with; true,
/// a document open in the session as it is there, unsaved changes included, with the profile it has
/// in its window, and the others' files. A document that can't be
/// checked refuses like an error. The result becomes the book's latest preflight. Returns the
/// warning for the command's result.
pub(crate) fn book_preflight_gate(s: &mut Session, cmd: &str, p: &Value, documents: &[usize], live: bool) -> Result<Option<String>> {
    let gate = Gate::read(cmd, p)?;
    if gate == Gate::Off || documents.is_empty() {
        return Ok(None);
    }
    let (scope, profiles) = (s.prefs.preflight.scope(), Profiles::of(s));
    let mut run = start(s, cmd, documents, None, scope, profiles, live)?;
    let results = complete(s, &mut run);
    let (mut errors, mut warnings) = (0, 0);
    let (mut faulty, mut names, mut unknown) = (Vec::new(), Vec::new(), Vec::new());
    for (name, checked) in &results {
        match &checked.found {
            Ok((e, w)) => {
                errors += e;
                warnings += w;
                if *e > 0 {
                    faulty.push(name.as_str());
                }
                if let Some(used) = checked.profile.as_ref().map(|r| r.name.as_str())
                    && !names.contains(&used)
                {
                    names.push(used);
                }
            }
            Err(_) => unknown.push(name.as_str()),
        }
    }
    let mut profile = listed(&names);
    if !faulty.is_empty() {
        profile = format!("{profile}; errors in {}", listed(&faulty));
    }
    let found = gate.settle(errors, warnings, &profile)?;
    if unknown.is_empty() {
        return Ok(found);
    }
    let first = results.iter().find_map(|(_, c)| c.found.as_ref().err()).map_or("", String::as_str);
    let unknown = format!("Preflight could not check {} ({first})", listed(&unknown));
    match gate {
        Gate::Block => Err(EngineError::Other(format!("{unknown}; replace or remove it, or pass preflight \"warn\""))),
        _ => Ok(Some(found.map_or(unknown.clone(), |found| format!("{found}. {unknown}")))),
    }
}

/// [`book_preflight_gate`] of `book.exportPdf`: the documents that the pages of `p` come from.
pub(super) fn export_gate(s: &mut Session, p: &Value) -> Result<Option<String>> {
    const CMD: &str = "book.exportPdf";
    if Gate::read(CMD, p)? == Gate::Off {
        return Ok(None);
    }
    let all: Vec<usize> = (0..s.book.as_ref().ok_or_else(no_book)?.documents.len()).collect();
    let counts = all.iter().map(|i| member_status(s, *i).map(|status| status.info().map(|m| m.pages))).collect::<Result<Option<Vec<_>>>>()?;
    // Without every page count the range can't be placed: the check names the document at fault.
    let documents = match counts {
        Some(counts) => super::export_parts(&counts, p)?.into_iter().map(|(i, _)| i).collect(),
        None => all,
    };
    // The export reads the files.
    book_preflight_gate(s, CMD, p, &documents, false)
}
