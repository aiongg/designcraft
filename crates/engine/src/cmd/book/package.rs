//! Package Book: the documents of the open book in one folder, with one `Links`, one
//! `Document Fonts`, one report, and a book file that lists them.

use serde_json::Value;

use super::preflight::BookGate;
use super::{Book, MAX_BATCH_CHAPTERS, chapter, identity, member_name, no_book, refuse_unavailable, targets};
use crate::cmd::bad;
use crate::cmd::package::inventory::{InventoryJob, Listed as Entry};
use crate::cmd::package::job::{BookFile, Held, Member, OpenDocument, base_name};
use crate::cmd::package::options::{Contents, Options};
use crate::cmd::package::{INVENTORY, PackageJob, run_or_defer};
use crate::{EngineError, Result, Session};

const CMD: &str = "book.package";

/// A document of the book, once however often the book lists it.
struct Listed {
    /// Its places in the book.
    indices: Vec<usize>,
    file: String,
    name: String,
}

/// The documents at `indices`, all of which must be there. None is read yet.
fn listed(s: &Session, cmd: &str, indices: &[usize]) -> Result<Vec<Listed>> {
    if indices.is_empty() {
        return Err(bad(cmd, "the book has no documents"));
    }
    if indices.len() > MAX_BATCH_CHAPTERS {
        return Err(bad(cmd, format!("it takes at most {MAX_BATCH_CHAPTERS} documents")));
    }
    refuse_unavailable(s, cmd, indices, "packaging")?;
    let b = s.book.as_ref().ok_or_else(no_book)?;
    let mut out: Vec<Listed> = Vec::with_capacity(indices.len());
    let mut files = Vec::with_capacity(indices.len());
    for &index in indices {
        let stored = b.documents.get(index).ok_or_else(|| bad(cmd, format!("no document {index}")))?;
        let name = member_name(stored).to_owned();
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

/// The document whose file is `file`: as it is in its window when it is open.
fn held(s: &Session, file: &str) -> Held {
    let at = identity(file).ok();
    let open = s.documents().iter().find(|st| at.is_some() && st.path.as_deref().and_then(|p| identity(p).ok()) == at);
    open.map_or_else(|| Held::File(file.to_owned()), |st| Held::Open(Box::new(OpenDocument::of(s, st))))
}

/// `book.package`.
pub(super) fn run(s: &mut Session, p: &Value) -> Result<Value> {
    let indices = targets(s.book.as_ref().ok_or_else(no_book)?, p, CMD)?;
    let mut options = Options::read(CMD, p)?;
    let book = s.book.clone().ok_or_else(no_book)?;
    let base = base_name(Some(&book.path), "Book");
    options.folder = options.folder.map(|f| if f.trim().is_empty() { format!("{base} Folder") } else { f });
    let documents = listed(s, CMD, &indices)?;
    let job = PackageJob::new(s, CMD, p, options, base.clone())?;
    // An open document is packaged as it is in its window, so that is what is checked.
    let gate = BookGate::new(s, CMD, p, &indices, true)?;
    let members =
        documents.iter().map(|d| Member { name: d.name.clone(), base: base_name(Some(&d.file), "Untitled"), held: held(s, &d.file) }).collect();
    let places: Vec<Vec<usize>> = documents.into_iter().map(|d| d.indices).collect();
    let write = Box::new(move |names: &[String]| manifest(book, &places, names));
    run_or_defer(s, job.with(members, BookFile { base, write }, gate))
}

/// The files of all the documents of the book.
pub(in crate::cmd) fn document_files(b: &Book) -> Vec<String> {
    b.documents.iter().filter_map(|stored| chapter(b, stored).ok()).collect()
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
pub(in crate::cmd) fn inventory(s: &Session, p: &Value) -> Result<InventoryJob> {
    let contents = Contents::read(INVENTORY, p)?;
    let indices = targets(s.book.as_ref().ok_or_else(no_book)?, p, INVENTORY)?;
    let documents = listed(s, INVENTORY, &indices)?.into_iter().map(|d| Entry {
        index: d.indices.first().copied(),
        held: held(s, &d.file),
        file: Some(d.file),
        title: d.name,
    });
    let scope = if p.get("documents").is_some() { "selection" } else { "book" };
    Ok(InventoryJob::new(s, scope, contents, documents.collect()))
}
