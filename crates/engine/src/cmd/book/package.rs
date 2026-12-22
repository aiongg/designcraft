//! Package Book: the documents of the open book in one folder, with one `Links`, one
//! `Document Fonts`, one report, and a book file that lists them.

use std::collections::HashSet;
use std::path::Path;
use std::sync::Arc;

use designcraft_compose::Cache;
use serde_json::{Value, json};

use super::preflight::{book_preflight_gate, read_member};
use super::{Book, MAX_BATCH_CHAPTERS, chapter, identity, member_name, member_status, no_book, targets};
use crate::cmd::package::inventory::{look, preflight_json};
use crate::cmd::package::job::{BookFile, Held, Member, OpenDocument, base_name};
use crate::cmd::package::options::{Contents, Options};
use crate::cmd::package::{INVENTORY, PackageJob, run_or_defer};
use crate::cmd::preflight::{Kept, Profiles, in_window};
use crate::cmd::{LinkListChecks, bad, list_document_links};
use crate::{DocState, EngineError, Result, Session};

const CMD: &str = "book.package";

/// A document of the book, once however often the book lists it.
struct Listed {
    /// Its places in the book.
    indices: Vec<usize>,
    file: String,
    name: String,
}

/// The documents at `indices`, all of which must be there to be read. `before` ends the refusal.
fn listed(s: &mut Session, cmd: &str, indices: &[usize], before: &str) -> Result<Vec<Listed>> {
    if indices.is_empty() {
        return Err(bad(cmd, "the book has no documents"));
    }
    if indices.len() > MAX_BATCH_CHAPTERS {
        return Err(bad(cmd, format!("it takes at most {MAX_BATCH_CHAPTERS} documents")));
    }
    let mut out: Vec<Listed> = Vec::with_capacity(indices.len());
    let mut files = Vec::with_capacity(indices.len());
    for &index in indices {
        let available = member_status(s, index)?.info().is_some();
        let b = s.book.as_ref().ok_or_else(no_book)?;
        let stored = b.documents.get(index).ok_or_else(|| bad(cmd, format!("no document {index}")))?;
        let name = member_name(stored).to_owned();
        if !available {
            return Err(bad(cmd, format!("{name} is missing or can't be read; replace or remove it before {before}")));
        }
        let file = chapter(b, stored)?;
        let id = identity(&file)?;
        match files.iter().position(|known| *known == id) {
            Some(at) => out[at].indices.push(index),
            None => {
                files.push(id);
                out.push(Listed { indices: vec![index], file, name });
            }
        }
    }
    Ok(out)
}

/// The open document whose file is `file`.
fn open<'a>(s: &'a Session, file: &str) -> Option<&'a DocState> {
    let file = identity(file).ok()?;
    s.documents().iter().find(|st| st.path.as_deref().is_some_and(|p| identity(p).is_ok_and(|p| p == file)))
}

/// `book.package`.
pub(super) fn run(s: &mut Session, p: &Value) -> Result<Value> {
    let indices = targets(s.book.as_ref().ok_or_else(no_book)?, p, CMD)?;
    let mut options = Options::read(CMD, p)?;
    let book = s.book.clone().ok_or_else(no_book)?;
    let base = base_name(Some(&book.path), "Book");
    options.folder = options.folder.map(|f| if f.trim().is_empty() { format!("{base} Folder") } else { f });
    let documents = listed(s, CMD, &indices, "packaging")?;
    let job = PackageJob::new(s, CMD, p, options, base.clone())?;
    // An open document is packaged as it is in its window, so that is what is checked.
    let preflight = book_preflight_gate(s, CMD, p, &indices, true)?;
    let members = documents
        .iter()
        .map(|d| {
            let held = open(s, &d.file).map_or_else(|| Held::File(d.file.clone()), |st| Held::Open(Box::new(OpenDocument::of(s, st))));
            Member { name: d.name.clone(), base: base_name(Some(&d.file), "Untitled"), held }
        })
        .collect();
    let places: Vec<Vec<usize>> = documents.into_iter().map(|d| d.indices).collect();
    let files = documents_beside(&book);
    let write = Box::new(move |names: &[String]| manifest(book, &places, names));
    run_or_defer(s, job.with(members, BookFile { base, write }, preflight, files))
}

/// Every file the book lists, the documents left out of a selection too.
fn documents_beside(b: &Book) -> Vec<std::path::PathBuf> {
    b.documents.iter().filter_map(|stored| chapter(b, stored).ok()).map(Into::into).collect()
}

/// The book file of a package: `book` with only the documents packaged, each at its `places` in
/// the book and named `names` beside the file.
fn manifest(book: Book, places: &[Vec<usize>], names: &[String]) -> Result<Vec<u8>> {
    let mut entries: Vec<(usize, &String)> = places.iter().zip(names).flat_map(|(at, name)| at.iter().map(move |i| (*i, name))).collect();
    entries.sort_unstable_by_key(|(i, _)| *i);
    // The first document stands in for a style source that is left out.
    let style_source = entries.iter().position(|(i, _)| *i == book.style_source).unwrap_or(0);
    // What is known of an Entire Book table of contents is about the files it was made from. The
    // packaged ones are others, and the next update finds it again.
    let book = Book { documents: entries.into_iter().map(|(_, name)| name.clone()).collect(), style_source, toc_state: None, ..book };
    serde_json::to_vec_pretty(&book).map_err(|e| EngineError::Other(e.to_string()))
}

/// `package.inventory` of the book, or of its `documents`.
pub(in crate::cmd) fn inventory(s: &mut Session, p: &Value) -> Result<Value> {
    let contents = Contents::read(INVENTORY, p)?;
    let indices = targets(s.book.as_ref().ok_or_else(no_book)?, p, INVENTORY)?;
    let documents = listed(s, INVENTORY, &indices, "packaging")?;
    let (profiles, scope, never) = (Profiles::of(s), s.prefs.preflight.scope(), std::sync::atomic::AtomicBool::new(false));
    let mut checks = std::mem::take(&mut s.link_checks);
    let (mut listed, mut fonts, mut links, mut inks) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    let (mut errors, mut warnings, mut names, mut unchecked) = (0u64, 0u64, Vec::new(), Vec::new());
    let mut seen_inks = HashSet::new();
    let mut read = || -> Result<()> {
        for d in &documents {
            let index = d.indices.first().copied().unwrap_or_default();
            let (doc, fonts_scope, cache, path, profile) = match open(s, &d.file) {
                Some(st) => (Arc::clone(&st.doc), st.fonts.clone(), Cache::over(Arc::clone(&s.cache)), st.path.clone(), in_window(s, st)),
                None => {
                    let (doc, scope) = read_member(&d.file, s.user_dictionaries()).map_err(EngineError::Other)?;
                    let profile = profiles.opening(&Kept::of(&doc));
                    (Arc::new(doc), scope, Cache::new(), Some(d.file.clone()), profile)
                }
            };
            let path = path.as_deref().map(Path::new);
            let rows = list_document_links(&doc, &cache, path, &mut checks, &never).unwrap_or_default();
            let found = look(&doc, &cache, path, rows, &mut checks, (&profile, scope), contents);
            drop(fonts_scope);
            let of_document = |mut row: Value| {
                row["document"] = json!(index);
                row
            };
            fonts.extend(found.fonts.into_iter().map(of_document));
            links.extend(found.links.into_iter().map(of_document));
            inks.extend(found.inks.into_iter().filter(|ink| seen_inks.insert((ink["name"].to_string(), ink["toProcess"] == true))));
            let checked = preflight_json(&found.issues, &profile);
            errors += checked["errors"].as_u64().unwrap_or(0);
            warnings += checked["warnings"].as_u64().unwrap_or(0);
            if found.issues.is_err() {
                unchecked.push(d.name.clone());
            }
            if !names.contains(&profile.name) {
                names.push(profile.name.clone());
            }
            listed.push(json!({"index": index, "file": d.file, "title": d.name, "open": open(s, &d.file).is_some(), "preflight": checked}));
        }
        Ok(())
    };
    let done = read();
    s.link_checks = checks;
    done?;
    let scope = if p.get("documents").is_some() { "selection" } else { "book" };
    Ok(json!({
        "scope": scope, "documents": listed, "fonts": fonts, "links": links, "inks": inks,
        "preflight": {"errors": errors, "warnings": warnings, "profile": names.join(", "), "unchecked": unchecked},
    }))
}
