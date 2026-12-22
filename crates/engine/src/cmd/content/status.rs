//! What each link of linked content says: is the parent there, has it changed since, and what was
//! edited in the child here.
//!
//! An open parent is read as its window shows it, saved or not. A closed one is read from its
//! file, once for each state of the file: what the links need of it is kept
//! ([`ContentCache`]), never the document.

use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};

use designcraft_doc::{
    ContentLink, ContentParent, Document, Fingerprint, ItemId, LinkOptions, LinkPart, LinkedObject, PartStamps, SpreadRef, StoryId,
};
use serde_json::{Value, json};

use super::identity::{Found, find_document, item_label, story_label};
use super::stamp::{AssetHashes, part_stamps, whole};
use crate::Session;

/// A longer parent file isn't read to check a link.
const MAX_PARENT_BYTES: u64 = 256 << 20;

/// More stamps than this aren't kept: a new list starts.
const MAX_STAMPS: usize = 8192;

/// How much of a story's text names it.
const LABEL_CHARS: usize = 30;

/// What a session remembers of linked content between checks.
#[derive(Default)]
pub struct ContentCache {
    pub(super) assets: AssetHashes,
    /// The stamps of an object of an open document (its uid), with the revision they are of.
    stamps: HashMap<(u64, LinkedObject), (u64, Option<PartStamps>)>,
    files: HashMap<PathBuf, ParentFile>,
    /// Whether the file of a placed page, by the path the page records, was there when a window's worker looked.
    placed: HashMap<String, bool>,
    /// Links made or updated by the running command, whose child stamps are taken when it ends
    /// ([`super::settle`]).
    pub(super) unsettled: bool,
}

/// What links need to know of a parent.
#[derive(Clone, Debug, Default)]
pub struct ParentFacts {
    stamp: String,
    label: String,
    /// The page it is on, as the document names it.
    page: Option<String>,
}

/// What a closed parent's file says, for the objects asked for.
#[derive(Clone, Debug)]
pub struct ParentFile {
    /// `None`: there is no file.
    print: Option<Fingerprint>,
    /// Whether an equal size and time say that the file is the same: not for one that was written
    /// just before it was read.
    settled: bool,
    id: String,
    objects: HashMap<LinkedObject, Option<ParentFacts>>,
    /// Why the file couldn't be read.
    error: Option<String>,
}

/// A link's state towards its parent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Status {
    Ok,
    Modified,
    Missing,
    Checking,
}

impl Status {
    pub(super) fn id(self) -> &'static str {
        match self {
            Status::Ok => "ok",
            Status::Modified => "modified",
            Status::Missing => "missing",
            Status::Checking => "checking",
        }
    }
}

/// Where a parent's content can be read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Source {
    Open(usize),
    File(PathBuf),
}

/// A link with the state of both its ends.
pub(super) struct Checked {
    pub link: ContentLink,
    /// A link of a build before links between documents ([`designcraft_doc::Story::link`] alone).
    pub legacy: bool,
    pub status: Status,
    /// Why the parent is missing.
    pub reason: Option<String>,
    /// The file at the recorded place, when it is another document.
    pub other_document: Option<PathBuf>,
    pub facts: Option<ParentFacts>,
    pub source: Option<Source>,
    /// What was edited here since the latest update.
    pub edits: Vec<LinkPart>,
}

/// The link of `child`, an object or story of `d`. One made before links between documents reads as
/// a link to a story of this document; the second value is the revision it copied.
pub(super) fn link_of(d: &Document, child: LinkedObject) -> Option<(ContentLink, Option<u64>)> {
    match child {
        LinkedObject::Item(id) => {
            let it = d.item(id).or_else(|| d.anchored_item(id))?;
            it.content_link.as_deref().map(|l| (l.clone(), None))
        }
        LinkedObject::Story(id) => {
            let st = d.story(id)?;
            match (&st.content_link, st.link) {
                (Some(l), _) => Some((ContentLink::clone(l), None)),
                (None, Some((parent, rev))) => {
                    let label = d.story(parent).map(|p| story_label(p, LABEL_CHARS)).unwrap_or_default();
                    let parent = ContentParent { doc: None, object: LinkedObject::Story(parent), label };
                    let link = ContentLink {
                        parent,
                        parent_stamp: String::new(),
                        child_stamps: PartStamps::default(),
                        updated_at: 0,
                        options: LinkOptions::default(),
                        renamed_styles: Vec::new(),
                    };
                    Some((link, Some(rev)))
                }
                (None, None) => None,
            }
        }
    }
}

/// Every linked object and story of `d`, objects first, each once.
pub(super) fn children(d: &Document) -> Vec<LinkedObject> {
    let mut seen = BTreeSet::new();
    let items = d.placed_items().into_iter().filter(|it| it.content_link.is_some()).map(|it| LinkedObject::Item(it.id));
    let stories = d.stories.values().filter(|st| st.is_linked()).map(|st| LinkedObject::Story(st.id));
    items.chain(stories).filter(|c| seen.insert(*c)).collect()
}

/// The parts of `child` that can be edited apart.
pub(super) fn parts_of(child: LinkedObject) -> &'static [LinkPart] {
    match child {
        LinkedObject::Item(_) => &LinkPart::ALL,
        LinkedObject::Story(_) => &[LinkPart::FrameContent],
    }
}

/// The page that shows item `id` of a document spread, from 0.
pub(super) fn page_of(d: &Document, id: ItemId) -> Option<usize> {
    let loc = d.find(id)?;
    let SpreadRef::Doc(si) = loc.spread else { return None };
    let spread = d.spreads.get(si)?;
    let bounds = d.item_at(&loc)?.transform_bounds_under(d.parent_xf(&loc));
    let before: usize = d.spreads.iter().take(si).map(|sp| sp.pages.len()).sum();
    Some(before + spread.page_at_x(bounds.center().x).unwrap_or(0))
}

/// The page of a linked object or of the first frame of a linked story.
fn page_of_object(d: &Document, object: LinkedObject) -> Option<usize> {
    match object {
        LinkedObject::Item(id) => page_of(d, id),
        LinkedObject::Story(id) => d.story(id)?.frames.iter().find_map(|f| page_of(d, *f)),
    }
}

/// How `object` of `d` is named.
pub(super) fn label_of(d: &Document, object: LinkedObject) -> Option<String> {
    match object {
        LinkedObject::Item(id) => d.item(id).or_else(|| d.anchored_item(id)).map(|it| item_label(d, it)),
        LinkedObject::Story(id) => d.story(id).map(|st| story_label(st, LABEL_CHARS)),
    }
}

/// What links say of `object` of `d`; `None` when it isn't there.
fn facts_of(d: &Document, object: LinkedObject, parts: Option<&PartStamps>) -> Option<ParentFacts> {
    Some(ParentFacts { stamp: whole(object, parts?), label: label_of(d, object)?, page: page_of_object(d, object).map(|p| d.page_name(p)) })
}

/// The stamps of `object` in open document `i`, taken once for each state of the document.
pub(super) fn stamps_in(s: &mut Session, i: usize, object: LinkedObject) -> Option<PartStamps> {
    let st = s.docs.get(i)?;
    let key = (st.uid, object);
    if let Some((revision, stamps)) = s.content.stamps.get(&key)
        && *revision == st.revision
    {
        return stamps.clone();
    }
    let stamps = part_stamps(&st.doc, object, &mut s.content.assets);
    if s.content.stamps.len() >= MAX_STAMPS {
        s.content.stamps.clear();
    }
    s.content.stamps.insert(key, (st.revision, stamps.clone()));
    stamps
}

/// The stamp of the whole of `object` in open document `i`.
pub(super) fn stamp_in(s: &mut Session, i: usize, object: LinkedObject) -> Option<String> {
    stamps_in(s, i, object).map(|parts| whole(object, &parts))
}

/// The objects that links of the open documents name in the document `id`.
fn wanted(s: &Session, id: &str) -> Vec<LinkedObject> {
    let mut out = BTreeSet::new();
    let mut add = |l: &ContentLink| {
        if l.parent.doc.as_ref().is_some_and(|r| r.id == id) {
            out.insert(l.parent.object);
        }
    };
    for st in &s.docs {
        st.doc.placed_items().iter().filter_map(|it| it.content_link.as_deref()).for_each(&mut add);
        st.doc.stories.values().filter_map(|st| st.content_link.as_deref()).for_each(&mut add);
    }
    out.into_iter().collect()
}

/// A parent's file a window's worker reads ([`read_parent_file`]).
#[derive(Clone, Debug)]
pub struct ParentToRead {
    pub path: PathBuf,
    pub objects: Vec<LinkedObject>,
    /// What is known of it: read again only when the file has changed.
    pub known: Option<ParentFile>,
}

/// The files of the closed parents that links of the active document name. Nothing is asked of the
/// disk.
pub fn parents_to_read(s: &Session) -> Vec<ParentToRead> {
    let (Some(i), Some(st)) = (s.active_index(), s.active()) else { return Vec::new() };
    let mut out: Vec<ParentToRead> = Vec::new();
    for child in children(&st.doc) {
        let Some((link, _)) = link_of(&st.doc, child) else { continue };
        let Some(r) = link.parent.doc.as_ref() else { continue };
        let Found::Files(files) = find_document(s, i, Some(r)) else { continue };
        for path in files {
            if !out.iter().any(|p| p.path == path) {
                out.push(ParentToRead { known: s.content.files.get(&path).cloned(), objects: wanted(s, &r.id), path });
            }
        }
    }
    out
}

/// Reads the parent file `of` names, on any thread. `None`: what is known of it still holds.
pub fn read_parent_file(of: &ParentToRead) -> Option<ParentFile> {
    let Some(meta) = crate::io::file_metadata(&of.path) else {
        let gone = of.known.as_ref().is_some_and(|known| known.print.is_none());
        let none = || ParentFile { print: None, settled: false, id: String::new(), objects: HashMap::new(), error: Some(no_file(&of.path)) };
        return (!gone).then(none);
    };
    let print = crate::asset_io::fingerprint_from(&meta);
    let holds = |known: &ParentFile| {
        known.settled && known.print == Some(print) && (known.error.is_some() || of.objects.iter().all(|o| known.objects.contains_key(o)))
    };
    if of.known.as_ref().is_some_and(holds) {
        return None;
    }
    let settled = crate::cmd::links::settled(&print);
    let failed = |error: String| ParentFile { print: Some(print), settled, id: String::new(), objects: HashMap::new(), error: Some(error) };
    if print.size > MAX_PARENT_BYTES {
        return Some(failed("the parent file is too large to check".into()));
    }
    let read = crate::io::read_file(&of.path).and_then(|bytes| crate::cmd::file_from(&bytes).map_err(|e| e.to_string()));
    let mut d = match read {
        Ok(d) => d,
        Err(e) => return Some(failed(format!("the parent file can't be read: {e}"))),
    };
    crate::cmd::native_links::absolute_links(&mut d, Some(&of.path));
    let mut assets = AssetHashes::new();
    let objects = of.objects.iter().map(|o| (*o, facts_of(&d, *o, part_stamps(&d, *o, &mut assets).as_ref()))).collect();
    Some(ParentFile { print: Some(print), settled, id: d.link_id, objects, error: None })
}

fn no_file(path: &Path) -> String {
    format!("there is no file at {}", path.display())
}

impl Session {
    /// Keeps what a worker read of a parent's file, for the links that name it.
    pub fn keep_parent_file(&mut self, path: PathBuf, file: ParentFile) {
        self.content.files.insert(path, file);
    }

    /// Keeps whether a worker found the file of a placed page ([`super::placed_files`]), and says whether that is news.
    pub fn keep_placed_file(&mut self, path: String, there: bool) -> bool {
        self.content.placed.insert(path, there) != Some(there)
    }

    /// The rows of the active document's linked content, as `content.links {read: false}` gives them: no file is asked for.
    pub fn content_link_rows(&mut self) -> Vec<Value> {
        rows(self, false)
    }

    /// The rows of the active document's placed pages, whose links are among `files`, the rows of its links to files. No file
    /// is asked for: a page whose file nobody looked for yet is `checking`.
    pub fn placed_page_link_rows(&self, files: &[Value]) -> Vec<Value> {
        super::placed_page_rows(self, files, false)
    }
}

impl ContentCache {
    /// Whether the file of a placed page was there, `None` when no worker has looked.
    pub(super) fn placed_file(&self, path: &str) -> Option<bool> {
        self.placed.get(path).copied()
    }
}

/// What the file of a closed parent says of `object`.
enum InFile {
    /// Nothing was asked of the disk yet.
    Unread,
    /// None of the files is there, or none is the document.
    Gone(String),
    Read(PathBuf, Option<ParentFacts>),
}

/// Looks for `object` of the document `id` in `files`. With `read`, a file that has changed is read;
/// without, only what is known counts.
fn in_files(s: &mut Session, files: Vec<PathBuf>, id: &str, object: LinkedObject, read: bool) -> InFile {
    let mut gone = None;
    for path in files {
        if read {
            let mut of = ParentToRead { objects: wanted(s, id), known: s.content.files.get(&path).cloned(), path };
            if !of.objects.contains(&object) {
                of.objects.push(object);
            }
            if !crate::io::is_file(&of.path) {
                s.content.files.remove(&of.path);
                gone.get_or_insert_with(|| no_file(&of.path));
                continue;
            }
            if let Some(file) = read_parent_file(&of) {
                s.content.files.insert(of.path.clone(), file);
            }
            match in_file(s, &of.path, id, object) {
                Ok(facts) => return InFile::Read(of.path, facts),
                Err(why) => gone = Some(why),
            }
        } else if s.content.files.contains_key(&path) {
            match in_file(s, &path, id, object) {
                Ok(facts) => return InFile::Read(path, facts),
                Err(why) => gone = Some(why),
            }
        } else {
            return InFile::Unread;
        }
    }
    InFile::Gone(gone.unwrap_or_else(|| "the parent document isn't open and has no file".into()))
}

/// What the file read from `path` says of `object`, when it is the document `id`.
fn in_file(s: &Session, path: &Path, id: &str, object: LinkedObject) -> Result<Option<ParentFacts>, String> {
    let file = s.content.files.get(path).ok_or_else(|| format!("{} can't be read", path.display()))?;
    match &file.error {
        Some(e) => Err(e.clone()),
        None if id.is_empty() || file.id != id => Err(format!("{} is a different document", path.display())),
        None => Ok(file.objects.get(&object).cloned().flatten()),
    }
}

/// The state of the link of `child`, an object of open document `i`; `None` when it has none. With
/// `read`, a closed parent's file is read when it has changed; without, nothing is asked of the disk
/// and a parent never read is [`Status::Checking`].
pub(super) fn check(s: &mut Session, i: usize, child: LinkedObject, read: bool) -> Option<Checked> {
    let (link, legacy) = link_of(&s.docs.get(i)?.doc, child)?;
    let edits = local_edits(s, i, child, &link);
    let object = link.parent.object;
    let mut out =
        Checked { legacy: legacy.is_some(), status: Status::Missing, reason: None, other_document: None, facts: None, source: None, edits, link };
    let gone = |label: &str, name: &str| format!("{label} isn't in {name}");
    match find_document(s, i, out.link.parent.doc.as_ref()) {
        Found::Open(at) => {
            out.source = Some(Source::Open(at));
            let parts = stamps_in(s, at, object);
            let st = s.docs.get(at)?;
            out.facts = facts_of(&st.doc, object, parts.as_ref());
            if out.facts.is_none() {
                out.reason = Some(gone(&out.link.parent.label, &st.title()));
            }
        }
        Found::Files(files) => {
            let id = out.link.parent.doc.as_ref().map(|r| r.id.clone()).unwrap_or_default();
            let known = files.clone();
            match in_files(s, files, &id, object, read) {
                InFile::Unread => {
                    out.status = Status::Checking;
                    return Some(out);
                }
                InFile::Gone(why) => {
                    let other = |p: &PathBuf| s.content.files.get(p).is_some_and(|f| f.error.is_none() && f.id != id);
                    out.other_document = known.into_iter().find(other);
                    out.reason = Some(why);
                }
                InFile::Read(path, facts) => {
                    if facts.is_none() {
                        out.reason = Some(gone(&out.link.parent.label, &path.display().to_string()));
                    }
                    out.source = Some(Source::File(path));
                    out.facts = facts;
                }
            }
        }
        Found::Nowhere => out.reason = Some("the parent document was never saved and isn't open".into()),
    }
    if let Some(facts) = &out.facts {
        let same = match (legacy, object) {
            (Some(rev), LinkedObject::Story(id)) => s.docs.get(i)?.doc.story(id).is_some_and(|st| st.rev == rev),
            _ => facts.stamp == out.link.parent_stamp,
        };
        out.status = if same { Status::Ok } else { Status::Modified };
    }
    Some(out)
}

/// The parts of `child` whose content isn't what the latest update left.
pub(super) fn local_edits(s: &mut Session, i: usize, child: LinkedObject, link: &ContentLink) -> Vec<LinkPart> {
    let Some(now) = stamps_in(s, i, child) else { return Vec::new() };
    let edited = |p: &LinkPart| !link.child_stamps.of(*p).is_empty() && link.child_stamps.of(*p) != now.of(*p);
    parts_of(child).iter().copied().filter(edited).collect()
}

/// The key of a changed part in a result: a story has its text alone.
fn edit_id(child: LinkedObject, part: LinkPart) -> &'static str {
    if matches!(child, LinkedObject::Story(_)) { "text" } else { part.id() }
}

/// The status in words, as the panels show it.
fn status_text(c: &Checked, child: LinkedObject) -> &'static str {
    match (c.status, c.edits.is_empty(), child) {
        (Status::Checking, ..) => "Checking…",
        (Status::Missing, ..) => "Missing Parent",
        (Status::Modified, ..) => "Modified",
        (Status::Ok, true, _) => "Up to Date",
        (Status::Ok, false, LinkedObject::Story(_)) => "Text Modified",
        (Status::Ok, false, LinkedObject::Item(_)) => "Edited Locally",
    }
}

/// `object` as `{"item": id}` or `{"story": id}`.
pub(super) fn object_json(object: LinkedObject) -> Value {
    match object {
        LinkedObject::Item(ItemId(id)) => json!({"item": id}),
        LinkedObject::Story(StoryId(id)) => json!({"story": id}),
    }
}

/// The row of the link of `child` in `content.links` and the Links panel; `None` when it has none.
pub(super) fn row(s: &mut Session, i: usize, child: LinkedObject, read: bool) -> Option<Value> {
    let c = check(s, i, child, read)?;
    let d = &s.docs.get(i)?.doc;
    let page = page_of_object(d, child);
    let layer = match child {
        LinkedObject::Item(id) => d.item(id).or_else(|| d.anchored_item(id)).map(|it| it.layer),
        LinkedObject::Story(id) => d.story(id).and_then(|st| st.frames.first()).and_then(|f| d.item(*f)).map(|it| it.layer),
    };
    let stored = &c.link.parent;
    let known = c.facts.as_ref();
    let mut row = json!({
        "contentLink": true,
        "type": if matches!(child, LinkedObject::Story(_)) { "Linked Story" } else { "Linked Object" },
        "name": label_of(d, child),
        "status": c.status.id(),
        "statusText": status_text(&c, child),
        "localEdits": c.edits.iter().map(|p| edit_id(child, *p)).collect::<Vec<_>>(),
        "page": page.map(|p| d.page_name(p)),
        "pageIndex": page,
        "layer": layer.and_then(|l| d.layer(l)).map(|l| l.name.clone()),
        "updatedAt": c.link.updated_at,
        "options": c.link.options,
        "parent": {
            "document": stored.doc.as_ref().map(|r| r.name.clone()),
            "documentId": stored.doc.as_ref().map(|r| r.id.clone()),
            "path": stored.doc.as_ref().and_then(|r| r.path.clone()),
            "object": object_json(stored.object),
            "label": known.map_or_else(|| stored.label.clone(), |f| f.label.clone()),
            "page": known.and_then(|f| f.page.clone()),
        },
        // The parent's facts are those recorded with the link: it can't be read now.
        "lastKnown": known.is_none(),
    });
    match child {
        LinkedObject::Item(id) => row["item"] = json!(id.0),
        LinkedObject::Story(id) => {
            row["story"] = json!(id.0);
            let frames = d.story(id).map(|st| st.frames.iter().map(|f| f.0).collect::<Vec<_>>());
            row["frames"] = json!(frames.unwrap_or_default());
        }
    }
    if let Some(reason) = c.reason {
        row["reason"] = json!(reason);
    }
    if c.legacy {
        row["legacy"] = json!(true);
    }
    Some(row)
}

/// The rows of every content link of the active document.
pub(crate) fn rows(s: &mut Session, read: bool) -> Vec<Value> {
    let (Some(i), Some(st)) = (s.active_index(), s.active()) else { return Vec::new() };
    let children = children(&st.doc);
    children.into_iter().filter_map(|c| row(s, i, c, read)).collect()
}
