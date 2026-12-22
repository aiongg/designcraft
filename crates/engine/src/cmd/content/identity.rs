//! What links between documents name a document by, and how the parent's document is found again.
//!
//! A document has a random id ([`Document::link_id`]) that its file keeps. A link records it with
//! the file the document was in. The parent is the open document with that id, else the file at the
//! recorded place when it holds that id; a file with another id is a different document.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use designcraft_doc::{Content, DocRef, Document, Item};

use crate::{DocState, Session};

/// A new [`Document::link_id`]: 32 hex digits no other document has.
pub(crate) fn new_link_id() -> String {
    use std::hash::BuildHasher;
    static MADE: AtomicU64 = AtomicU64::new(0);
    let made = MADE.fetch_add(1, Ordering::Relaxed);
    let time = web_time::SystemTime::now().duration_since(web_time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
    // The hasher's keys are random where the platform has randomness; in a browser build they
    // aren't, and the clock tells two sessions apart.
    let half = |part: u8| std::collections::hash_map::RandomState::new().hash_one((part, made, time));
    format!("{:016x}{:016x}", half(0), half(1))
}

/// Seconds since 1970, in a browser build too.
pub(super) fn now() -> i64 {
    web_time::SystemTime::now().duration_since(web_time::UNIX_EPOCH).ok().and_then(|d| i64::try_from(d.as_secs()).ok()).unwrap_or(0)
}

/// Gives open document `i` a link id when it has none, which leaves it with something to save.
/// → what to tell the user then.
pub(crate) fn ensure_link_id(s: &mut Session, i: usize) -> Option<String> {
    let st = s.docs.get_mut(i)?;
    if !st.doc.link_id.is_empty() {
        return None;
    }
    let id = new_link_id();
    Arc::make_mut(&mut st.doc).link_id.clone_from(&id);
    // A preview's snapshot or template comes back when the preview ends.
    if let Some(open) = st.interaction.as_mut() {
        Arc::make_mut(&mut open.doc).link_id.clone_from(&id);
    }
    if let Some(stash) = st.preview_stash.as_mut() {
        Arc::make_mut(stash).link_id = id;
    }
    st.bump_revision();
    Some(format!("{} needs saving for links to it to last", st.title()))
}

/// The document `st` as a link in another document names it.
pub(crate) fn doc_ref(st: &DocState) -> DocRef {
    let path = st.path.as_deref().map(|p| std::path::absolute(p).map_or_else(|_| p.to_string(), |p| p.to_string_lossy().into_owned()));
    DocRef { id: st.doc.link_id.clone(), name: st.title(), path, path_relative: None }
}

/// Where the document of a link's parent is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Found {
    /// Open, at this index ([`Session::documents`]); the child's own document included.
    Open(usize),
    /// Not open; the files it may be in, the likeliest first. Their id is still to be checked.
    Files(Vec<PathBuf>),
    /// Neither open nor recorded with a file.
    Nowhere,
}

/// Finds the document `doc` names (`None`: document `child` itself, which holds the link).
pub(crate) fn find_document(s: &Session, child: usize, doc: Option<&DocRef>) -> Found {
    let Some(r) = doc else { return Found::Open(child) };
    let places: Vec<&str> = [&r.path, &r.path_relative].into_iter().flatten().map(String::as_str).collect();
    let open: Vec<usize> = s.docs.iter().enumerate().filter(|(_, st)| !r.id.is_empty() && st.doc.link_id == r.id).map(|(i, _)| i).collect();
    let at_place = |i: &usize| s.docs.get(*i).and_then(|st| st.path.as_deref()).is_some_and(|p| places.iter().any(|place| same_path(place, p)));
    // A file copied by the system keeps its id: the recorded place decides between open copies.
    let shown = open.iter().copied().find(at_place).or_else(|| s.active.filter(|a| open.contains(a))).or_else(|| open.last().copied());
    if let Some(i) = shown {
        return Found::Open(i);
    }
    let from = s.docs.get(child).and_then(|st| st.path.as_deref()).map(Path::new);
    let files: Vec<PathBuf> = places.iter().filter_map(|p| crate::io::document_path(p, from).ok()).collect();
    if files.is_empty() { Found::Nowhere } else { Found::Files(files) }
}

/// Do `a` and `b` spell the same file? Compared as text: nothing is looked for on the disk.
pub(super) fn same_path(a: &str, b: &str) -> bool {
    let absolute = |p: &str| std::path::absolute(p).unwrap_or_else(|_| PathBuf::from(p));
    a == b || absolute(a) == absolute(b)
}

/// The two places a record in a document says a file is at.
type Places<'a> = (&'a mut Option<String>, &'a mut Option<String>);

/// Calls `f` with the two paths of every document that links and placed pages of `d` name.
fn each_place(d: &mut Document, f: &mut impl FnMut(Places)) {
    let names_file = |it: &Item| it.placed_page.is_some() || it.content_link.as_ref().is_some_and(|l| l.parent.doc.is_some());
    d.update_placed_items(names_file, |it| {
        if let Some(r) = it.content_link.as_mut().and_then(|l| l.parent.doc.as_mut()) {
            f((&mut r.path, &mut r.path_relative));
        }
        if let Some(page) = &mut it.placed_page {
            let mut path = Some(std::mem::take(&mut page.path));
            f((&mut path, &mut page.path_relative));
            page.path = path.unwrap_or_default();
        }
    });
    for st in d.stories.values_mut() {
        if st.content_link.as_ref().is_some_and(|l| l.parent.doc.is_some())
            && let Some(r) = Arc::make_mut(st).content_link.as_mut().and_then(|l| l.parent.doc.as_mut())
        {
            f((&mut r.path, &mut r.path_relative));
        }
    }
}

/// `d`, read from the file `document`, with the places its links name made absolute: a relative
/// path means something only in the file it was written for.
#[cfg_attr(target_arch = "wasm32", allow(dead_code))]
pub(crate) fn absolute_places(d: &mut Document, document: Option<&Path>) {
    each_place(d, &mut |(path, second)| {
        let resolved = |p: &str| crate::io::document_path(p, document).ok().map(|p| p.to_string_lossy().into_owned());
        let named = path.as_deref().and_then(resolved);
        *second = second.as_deref().and_then(resolved).filter(|second| Some(second) != named.as_ref());
        if named.is_some() {
            *path = named;
        }
    });
}

/// `d` with, for each place its links name, the path from the folder of `destination`, the file it
/// is written to. Only for writing. False when it names none.
#[cfg_attr(target_arch = "wasm32", allow(dead_code))]
pub(crate) fn store_places(d: &mut Document, destination: &Path) {
    each_place(d, &mut |(path, second)| {
        let absolute = |p: &str| Some(PathBuf::from(p)).filter(|p| p.is_absolute());
        // The second place is where the file was found when the document moved with it.
        let file = second.as_deref().and_then(absolute).or_else(|| path.as_deref().and_then(absolute));
        *second = file.and_then(|file| crate::cmd::native_links::relative_to(destination, &file));
    });
}

/// Does `d` name another file through linked content or a placed page?
pub(crate) fn names_places(d: &Document) -> bool {
    let link = |l: &Option<Box<designcraft_doc::ContentLink>>| l.as_ref().is_some_and(|l| l.parent.doc.is_some());
    d.stories.values().any(|st| link(&st.content_link)) || d.placed_items().iter().any(|it| it.placed_page.is_some() || link(&it.content_link))
}

/// The label a link and the panels name `item` by: its name, its script label, else its kind.
pub(in crate::cmd) fn item_label(d: &Document, item: &Item) -> String {
    if !item.name.is_empty() {
        return item.name.clone();
    }
    if !item.label.is_empty() {
        return item.label.clone();
    }
    if let Content::Graphic(g) = &item.content
        && let Some(a) = d.assets.get(&g.asset)
    {
        return a.name.clone();
    }
    item.default_label().trim_matches(|c| c == '<' || c == '>').to_string()
}

/// The first `max` characters of a story's own text on one line, for its label.
pub(in crate::cmd) fn story_label(st: &designcraft_doc::Story, max: usize) -> String {
    let plain: String =
        designcraft_doc::without_markers(&st.text).map(|c| if c.is_control() || c == '\u{2028}' { ' ' } else { c }).take(max).collect();
    let plain = plain.trim();
    if plain.is_empty() { "story".to_string() } else { plain.to_string() }
}

#[cfg(test)]
mod tests {
    use super::new_link_id;

    #[test]
    fn link_ids_are_distinct_hex() {
        let ids: std::collections::HashSet<String> = (0..64).map(|_| new_link_id()).collect();
        assert_eq!(ids.len(), 64);
        assert!(ids.iter().all(|id| id.len() == 32 && id.chars().all(|c| c.is_ascii_hexdigit())));
    }
}
