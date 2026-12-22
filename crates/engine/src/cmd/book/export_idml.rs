//! `book.exportIdml`: the book's documents as IDML files in a folder, one each. IDML has no form
//! for a book, so the book itself is not written.

use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use super::{bad, chapter, identity, load_in, member_name, no_book, refuse_unavailable, str_param, targets, within_batch_limit};
use crate::cmd::export::jobs::{Step, step};
use crate::cmd::file::{idml_losses_json, idml_losses_text};
use crate::io::{Replace, Staged, WriteTarget};
use crate::{EngineError, Result, Session};

const ID: &str = "book.exportIdml";

/// Every file is made and kept aside before the first one is put in the folder, and all are put
/// there or none, so a refusal, a document that fails, a file that can't be replaced or a cancel
/// leaves the folder as it was.
pub(super) fn export_idml(s: &Session, p: &Value) -> Result<Value> {
    let flag = |key: &str| p.get(key).and_then(Value::as_bool);
    let dir = str_param(p, "dir").filter(|d| !d.trim().is_empty()).ok_or_else(|| bad(ID, "missing `dir`, the folder for the files"))?;
    crate::file_access::check_write(Path::new(dir)).map_err(EngineError::Other)?;
    let opts = designcraft_idml::ExportOptions {
        embed_images: flag("embedImages").unwrap_or(true),
        version: crate::cmd::interchange::idml_version(ID, p)?,
        ..Default::default()
    };
    let (documents, files) = planned(s, p, Path::new(dir))?;
    let b = s.book.as_ref().ok_or_else(no_book)?;
    within_batch_limit(documents.len(), ID)?;
    refuse_unavailable(s, ID, &documents, "exporting")?;
    // A document that is not exported may be out of reach.
    let paths: Vec<Option<String>> = b.documents.iter().map(|stored| chapter(b, stored).ok()).collect();
    let open: Vec<(WriteTarget, bool)> = s.docs.iter().filter_map(|d| Some((source(d.path.as_deref()?)?, d.is_dirty()))).collect();
    refuse_own_files(paths.iter().flatten(), &open, &files)?;
    let listed = replaceable(p)?;
    let replace = if flag("overwrite") == Some(true) { Replace::Any } else { Replace::Only(&listed) };
    let agreed = replace.agreed();
    let mut clashes = Vec::new();
    for file in &files {
        if crate::io::would_replace(file).map_err(EngineError::Other)? && !crate::io::write_target(file).is_ok_and(|target| agreed.covers(&target)) {
            clashes.push(name_of(file));
        }
    }
    if !clashes.is_empty() {
        let (exist, them) = if clashes.len() == 1 { ("exists", "it") } else { ("exist", "them") };
        return Err(bad(ID, format!("{} already {exist} in {dir}; pass overwrite to replace {them}", clashes.join(", "))));
    }
    // Before the documents are read: a book can take minutes.
    for file in &files {
        crate::io::check_replaceable(file).map_err(EngineError::Other)?;
    }

    let mut warnings = Vec::new();
    if b.numbering_needs_update {
        warnings.push("Numbering is out of date; update it first so the page numbers in the files are right".to_string());
    }
    let mut staged = Vec::with_capacity(files.len());
    let mut written = Vec::with_capacity(files.len());
    // What IDML can't keep, of every document that has some: one answer is asked for all of it.
    let mut refused = Vec::new();
    // One document in memory at a time.
    for (number, (&index, file)) in documents.iter().zip(&files).enumerate() {
        step(Step::Page { number: number + 1, of: files.len() })?;
        let Some((path, name)) = paths.get(index).and_then(Option::as_ref).zip(b.documents.get(index).map(|stored| member_name(stored))) else {
            continue;
        };
        if identity(path).is_ok_and(|id| open.iter().any(|(open, dirty)| *dirty && open.path == id)) {
            warnings.push(format!("{name} has unsaved changes; the export uses the saved file"));
        }
        // The document's own fonts, for this export.
        let fonts = crate::cmd::file::document_fonts(path).0;
        let font_scope = fonts.as_ref().map_or(0, |scope| scope.0);
        let mut d = load_in(path, font_scope)?;
        d.font_scope = font_scope;
        let lost = designcraft_idml::unwritten(&d);
        if !lost.is_empty() && flag("allowLoss") != Some(true) {
            refused.push(format!("{name}: {}", idml_losses_text(&lost)));
        }
        if !refused.is_empty() {
            staged.clear();
            continue;
        }
        let exported = crate::cmd::interchange::write_idml(&d, &opts, true).map_err(|e| EngineError::Other(format!("{name}: {e}")))?;
        crate::file_access::check_write(file).map_err(EngineError::Other)?;
        staged.push(Staged::file(file, &exported.bytes).map_err(EngineError::Other)?);
        written.push(json!({
            "document": name,
            "index": index,
            "path": file.to_string_lossy(),
            "bytes": exported.bytes.len(),
            "targetVersion": exported.version.as_str(),
            "warnings": exported.warnings,
            "losses": idml_losses_json(&lost),
        }));
    }
    if !refused.is_empty() {
        return Err(bad(ID, format!("{}\n{NEEDS_ALLOW_LOSS}", refused.join("\n"))));
    }
    step(Step::Finishing)?;
    crate::io::put_all(Path::new(dir), staged, replace).map_err(EngineError::Other)?;
    Ok(json!({"dir": dir, "files": written, "warnings": warnings}))
}

/// The documents `p` asks for and the file each is written to in `dir`: named as the document is,
/// documents of the same name told apart in book order.
fn planned(s: &Session, p: &Value, dir: &Path) -> Result<(Vec<usize>, Vec<PathBuf>)> {
    let b = s.book.as_ref().ok_or_else(no_book)?;
    let documents = targets(b, p, ID)?;
    if documents.is_empty() {
        return Err(bad(ID, "the book has no documents"));
    }
    let names: Vec<String> = documents
        .iter()
        .filter_map(|&i| b.documents.get(i))
        .map(|stored| Path::new(member_name(stored)).file_stem().unwrap_or_default().to_string_lossy().into_owned())
        .collect();
    let files = crate::cmd::export::files_in(dir, &names, "idml").map_err(|e| bad(ID, e))?;
    Ok((documents, files))
}

/// The files `book.exportIdml` with `p` writes, for a caller that asks before replacing them.
pub fn book_idml_files(s: &Session, p: &Value) -> Result<Vec<PathBuf>> {
    let dir = str_param(p, "dir").unwrap_or_default();
    planned(s, p, Path::new(dir)).map(|(_, files)| files)
}

/// The files `overwrite` lists. `true` or nothing lists none.
fn replaceable(p: &Value) -> Result<Vec<PathBuf>> {
    let list = p.get("overwrite").and_then(Value::as_array).into_iter().flatten();
    list.map(|v| v.as_str().map(PathBuf::from).ok_or_else(|| bad(ID, format!("`overwrite` holds {v}, not a file path")))).collect()
}

/// The last line of the refusal that lists, a line for each document, what IDML can't keep.
const NEEDS_ALLOW_LOSS: &str = "Pass allowLoss to export anyway";

/// When `error` refused `book.exportIdml` for what IDML can't keep: a line for each document that
/// loses something.
pub fn book_idml_losses(error: &str) -> Option<Vec<String>> {
    let lines = error.strip_suffix(NEEDS_ALLOW_LOSS)?;
    let lines = lines.split_once(&format!("`{ID}`: ")).map_or(lines, |(_, lines)| lines);
    Some(lines.lines().map(str::to_owned).collect())
}

/// `overwrite` replaces earlier exports, never a document of the book or an open one. Where that
/// can't be told of a file that is there, the export is refused.
fn refuse_own_files<'a>(chapters: impl Iterator<Item = &'a String>, open: &[(WriteTarget, bool)], files: &[PathBuf]) -> Result<()> {
    let chapters: Vec<WriteTarget> = chapters.filter_map(|c| source(c)).collect();
    for file in files {
        if !crate::io::would_replace(file).map_err(EngineError::Other)? {
            continue;
        }
        let target = crate::io::write_target(file).map_err(EngineError::Other)?;
        let is = |own: &WriteTarget| own.path == target.path || crate::io::same_existing_write_file(own, &target);
        if chapters.iter().chain(open.iter().map(|(own, _)| own)).any(is) {
            return Err(bad(ID, format!("{} is a document of the book or open; choose another folder", name_of(file))));
        }
    }
    Ok(())
}

/// The file at `path` for a comparison with the files to write. A document saved in a write root
/// need not be in a read root.
fn source(path: &str) -> Option<WriteTarget> {
    let readable = identity(path).ok().map(|path| WriteTarget { path, existed: true });
    readable.or_else(|| crate::io::write_target(path).ok())
}

fn name_of(file: &Path) -> String {
    file.file_name().unwrap_or_default().to_string_lossy().into_owned()
}

#[cfg(test)]
mod tests {
    use super::super::member_tests::book_of;
    use super::*;

    fn names(dir: &Path) -> Vec<String> {
        let mut names: Vec<String> =
            std::fs::read_dir(dir).map(|all| all.map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect()).unwrap_or_default();
        names.sort();
        names
    }

    /// The whole book and a part of it; each file opens as its document.
    #[test]
    fn each_document_becomes_a_file_that_opens_as_it() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = book_of(dir.path(), &[("a.designcraft", 2), ("b.designcraft", 3), ("c.designcraft", 1)]).unwrap();
        let out = dir.path().join("new/out");
        let r = s.execute(ID, &json!({"dir": out})).unwrap();
        assert_eq!(names(&out), ["a.idml", "b.idml", "c.idml"]);
        assert_eq!(r["files"].as_array().unwrap().iter().map(|f| f["index"].as_u64().unwrap()).collect::<Vec<_>>(), [0, 1, 2]);
        s.execute("file.openIdml", &json!({"path": out.join("b.idml")})).unwrap();
        assert_eq!(s.doc().unwrap().doc.page_count(), 3);
        let part = dir.path().join("part");
        s.execute(ID, &json!({"dir": part, "documents": [2, 1, 2]})).unwrap();
        assert_eq!(names(&part), ["b.idml", "c.idml"]);
    }

    /// Whatever stops an export, the folder is as it was: no file, no half of the files and none
    /// of the ones kept aside.
    #[test]
    fn a_refused_export_changes_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = book_of(dir.path(), &[("a.designcraft", 1), ("b.designcraft", 1), ("c.designcraft", 1)]).unwrap();
        let out = dir.path().join("out");
        std::fs::create_dir(&out).unwrap();
        std::fs::write(out.join("a.idml"), b"mine").unwrap();
        let refused = |s: &mut Session, mut p: Value, why: &str| {
            p["dir"] = json!(out);
            let e = s.execute(ID, &p).unwrap_err().to_string();
            assert!(e.contains(why), "{p}: {e}");
            assert_eq!((names(&out), std::fs::read(out.join("a.idml")).unwrap()), (vec!["a.idml".to_string()], b"mine".to_vec()), "{p}");
        };
        refused(&mut s, json!({}), "a.idml");
        refused(&mut s, json!({"documents": []}), "empty");
        refused(&mut s, json!({"documents": [9]}), "no document 9");
        // A loss found in the last document, after the first ones were made.
        s.execute("file.open", &json!({"path": dir.path().join("c.designcraft")})).unwrap();
        s.execute("hyphenation.addException", &json!({"word": "ex~ample"})).unwrap();
        s.execute("file.save", &json!({})).unwrap();
        refused(&mut s, json!({"overwrite": true}), "c.designcraft: IDML does not keep 1 hyphenation exception");
        // Every document's losses are in the one refusal.
        s.execute("file.open", &json!({"path": dir.path().join("a.designcraft")})).unwrap();
        s.execute("bookmark.add", &json!({"name": "One", "page": 0})).unwrap();
        s.execute("file.save", &json!({})).unwrap();
        let e = s.execute(ID, &json!({"dir": out, "overwrite": true})).unwrap_err().to_string();
        let lines = book_idml_losses(&e).unwrap();
        assert!(lines.len() == 2 && lines[0].starts_with("a.designcraft: ") && lines[1].starts_with("c.designcraft: "), "{lines:?}");
        // A file that can't be replaced stops the export before any other is.
        std::fs::create_dir_all(out.join("c.idml/inside")).unwrap();
        let e = s.execute(ID, &json!({"dir": out, "overwrite": true, "allowLoss": true})).unwrap_err().to_string();
        assert!(e.contains("c.idml") && std::fs::read(out.join("a.idml")).unwrap() == b"mine", "{e}");
        std::fs::remove_dir_all(out.join("c.idml")).unwrap();
        std::fs::remove_file(dir.path().join("b.designcraft")).unwrap();
        refused(&mut s, json!({"overwrite": true, "allowLoss": true}), "b.designcraft is missing");
        assert!(!names(dir.path()).iter().any(|n| n.starts_with(".designcraft-export")), "{:?}", names(dir.path()));

        // A list of files covers those alone.
        std::fs::write(out.join("c.idml"), b"theirs").unwrap();
        let some = json!({"dir": out, "documents": [0, 2], "overwrite": [out.join("a.idml")], "allowLoss": true});
        let e = s.execute(ID, &some).unwrap_err().to_string();
        assert!(e.contains("c.idml already exists") && std::fs::read(out.join("a.idml")).unwrap() == b"mine", "{e}");
        std::fs::remove_file(out.join("c.idml")).unwrap();
        let r = s.execute(ID, &some).unwrap();
        assert_eq!(names(&out), ["a.idml", "c.idml"]);
        assert_eq!(r["files"][1]["losses"]["hyphenationExceptions"], 1);
        assert!(designcraft_idml::is_idml(&std::fs::read(out.join("a.idml")).unwrap()), "replaced");
    }

    /// The saved file is exported and an open document's unsaved change is named; documents of one
    /// name get names of their own; an open document's own file is never replaced.
    #[test]
    fn unsaved_changes_same_names_and_own_files() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("two")).unwrap();
        let mut s = book_of(dir.path(), &[("a.designcraft", 1), ("two/a.designcraft", 2)]).unwrap();
        s.execute("file.open", &json!({"path": dir.path().join("a.designcraft")})).unwrap();
        s.execute("frame.create", &json!({"rect": [72, 72, 200, 120], "content": "text", "text": "Not saved"})).unwrap();
        let out = dir.path().join("out");
        let r = s.execute(ID, &json!({"dir": out})).unwrap();
        assert_eq!(names(&out), ["a-2.idml", "a.idml"]);
        assert!(r["warnings"].to_string().contains("a.designcraft has unsaved changes"), "{r}");
        s.execute("file.openIdml", &json!({"path": out.join("a.idml")})).unwrap();
        assert_eq!(s.doc().unwrap().doc.stories.values().len(), 0, "the saved file, not the open document");

        s.execute("file.saveAs", &json!({"path": out.join("a.idml")})).unwrap();
        let before = std::fs::read(out.join("a.idml")).unwrap();
        let e = s.execute(ID, &json!({"dir": out, "overwrite": true})).unwrap_err().to_string();
        assert!(e.contains("a.idml is a document of the book or open"), "{e}");
        assert_eq!(std::fs::read(out.join("a.idml")).unwrap(), before);
    }
}
