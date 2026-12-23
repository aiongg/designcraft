//! What a package has to know before it takes the place of a folder with something in it: that no
//! file in the folder is in use, and that the folder still is what was looked through.
//!
//! The one rule: a folder is not replaced while it holds a file that an open document, the open
//! book or one of its documents follows, by whatever way the path leads there. What can't be told
//! counts as in use. The remaining gap is a program that writes to a file it already had open
//! after the last look.
//!
//! Under automation roots the paths in use are looked at only where the roots reach: whoever asks
//! for a package can choose the links of a document and the documents of a book, and whether it is
//! refused must not tell if something is at a path outside.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;

use designcraft_doc::UserDictionaries;

use super::output::path_error;
use super::progress::Progress;
use crate::cmd::links::followed::followed_files;
use crate::{EngineError, Result, Session};

/// The files in use in a session.
#[derive(Clone, Debug, Default)]
pub(super) struct InUse {
    files: BTreeSet<PathBuf>,
    /// The documents of the open book. What they follow is found by reading them.
    members: Vec<String>,
}

impl InUse {
    pub(super) fn of(s: &Session) -> Self {
        let mut out = InUse::default();
        for st in s.documents() {
            let file = st.path.as_deref().map(Path::new);
            out.files.extend(file.map(Path::to_path_buf));
            out.files.extend(followed_files(&st.doc, file));
            // Closed without saving, it is this one again.
            if !Arc::ptr_eq(&st.doc, &st.saved_doc) {
                out.files.extend(followed_files(&st.saved_doc, file));
            }
        }
        if let Some(book) = &s.book {
            out.files.insert(PathBuf::from(&book.path));
            out.members = crate::cmd::book::package::document_files(book);
        }
        out
    }
}

/// An entry of a folder, told from what else could be there without reading it.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Stamp {
    /// What is in it has entries of its own.
    Folder,
    /// Its length, its time, and the time its name, mode or contents changed last.
    Other(u64, Option<SystemTime>, Option<(i64, i64)>),
}

/// Everything in a folder, links not followed.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Contents(BTreeMap<PathBuf, Stamp>);

impl Contents {
    fn of(folder: &Path) -> io::Result<Self> {
        let mut out = BTreeMap::new();
        let mut folders = vec![folder.to_path_buf()];
        while let Some(at) = folders.pop() {
            for entry in std::fs::read_dir(&at)? {
                let path = entry?.path();
                let m = std::fs::symlink_metadata(&path)?;
                let stamp = if m.is_dir() {
                    folders.push(path.clone());
                    Stamp::Folder
                } else {
                    #[cfg(unix)]
                    let changed = {
                        use std::os::unix::fs::MetadataExt as _;
                        Some((m.ctime(), m.ctime_nsec()))
                    };
                    #[cfg(not(unix))]
                    let changed = None;
                    Stamp::Other(m.len(), m.modified().ok(), changed)
                };
                out.insert(path.strip_prefix(folder).unwrap_or(&path).to_path_buf(), stamp);
            }
        }
        Ok(Contents(out))
    }

    /// Refuses when the folder at `now`, which was at `folder` when it was looked through, holds
    /// anything else than it did.
    pub(super) fn check(&self, now: &Path, folder: &Path) -> Result<()> {
        let found = Contents::of(now).map_err(|e| unreadable(folder, e))?;
        let differs = |(path, stamp): (&PathBuf, &Stamp), other: &Contents| (other.0.get(path) != Some(stamp)).then(|| path.clone());
        let changed = found.0.iter().find_map(|e| differs(e, self)).or_else(|| self.0.iter().find_map(|e| differs(e, &found)));
        match changed {
            None => Ok(()),
            Some(path) => {
                Err(EngineError::Other(format!("{} changed while the package was made; {} was not replaced", path.display(), folder.display())))
            }
        }
    }
}

fn unreadable(folder: &Path, e: io::Error) -> EngineError {
    path_error(folder, format!("it can't be looked through ({e}), so it is not replaced; choose another folder name"))
}

/// Guards the folder a package replaces.
pub(super) struct Guard {
    folder: PathBuf,
    contents: Contents,
    /// What must not be in it.
    files: BTreeSet<PathBuf>,
    /// The documents read for what they follow.
    read: BTreeSet<String>,
}

impl Guard {
    /// Looks through `folder`.
    pub(super) fn new(folder: &Path) -> Result<Self> {
        let contents = Contents::of(folder).map_err(|e| unreadable(folder, e))?;
        Ok(Guard { folder: folder.to_path_buf(), contents, files: BTreeSet::new(), read: BTreeSet::new() })
    }

    pub(super) fn contents(&self) -> &Contents {
        &self.contents
    }

    /// Adds `files` to those that must not be in the folder. Refuses when one is.
    pub(super) fn keep(&mut self, files: impl IntoIterator<Item = PathBuf>) -> Result<()> {
        let files: BTreeSet<PathBuf> = files.into_iter().filter(|file| !self.files.contains(file)).collect();
        self.refuse(&files)?;
        self.files.extend(files);
        Ok(())
    }

    /// [`Guard::keep`] with all that is `in_use`. A document of the book is read once.
    pub(super) fn keep_in_use(&mut self, in_use: InUse, dictionaries: &Arc<UserDictionaries>, progress: &Progress) -> Result<()> {
        self.keep(in_use.files.into_iter().chain(in_use.members.iter().map(PathBuf::from)))?;
        for file in in_use.members {
            progress.go_on()?;
            if !self.read.insert(file.clone()) {
                continue;
            }
            // Whether it is there is not told either: the answer is the same.
            if crate::file_access::check_read(&file).is_err() {
                let folder = self.folder.display();
                return Err(EngineError::Other(format!(
                    "{file} of the book is outside the folders automation may read, so {folder} may hold a file it uses; choose another folder name"
                )));
            }
            // One that is not there has no links to lose.
            if std::fs::symlink_metadata(&file).is_err_and(|e| e.kind() == ErrorKind::NotFound) {
                continue;
            }
            let (d, _fonts) = crate::cmd::book::preflight::read_member(&file, dictionaries).map_err(|why| {
                let folder = self.folder.display();
                EngineError::Other(format!(
                    "{file} of the book can't be read ({why}), so {folder} may hold a file it uses; choose another folder name"
                ))
            })?;
            self.keep(followed_files(&d, Some(Path::new(&file))))?;
        }
        Ok(())
    }

    /// Refuses when a file that must not be in the folder is by now: a link may lead elsewhere than before.
    pub(super) fn check(&self) -> Result<()> {
        self.refuse(&self.files)
    }

    fn refuse(&self, files: &BTreeSet<PathBuf>) -> Result<()> {
        let folder = std::fs::canonicalize(&self.folder).map_err(|e| path_error(&self.folder, e))?;
        let mut ways = Ways { shown: std::path::absolute(&self.folder).unwrap_or_else(|_| folder.clone()), folder, known: HashMap::new() };
        match files.iter().find(|file| std::path::absolute(file).map_or(true, |file| ways.lead_in(&file))) {
            None => Ok(()),
            Some(file) => {
                Err(EngineError::Other(format!("`{}` holds {}, which is in use; choose another folder name", self.folder.display(), file.display())))
            }
        }
    }
}

/// Whether the automation roots reach `path`, its links followed.
fn in_reach(path: &Path) -> bool {
    crate::file_access::check_read(path).is_ok() || crate::file_access::check_write(path).is_ok()
}

/// Finds out whether the way to a file goes through a folder: the file is in it, or a link on the
/// way is, which would go with the folder. Under automation roots, a link outside them that leads
/// to a link in the folder which leads out again is not seen.
struct Ways {
    /// The folder with its links followed, and as it was given.
    folder: PathBuf,
    shown: PathBuf,
    known: HashMap<PathBuf, bool>,
}

impl Ways {
    /// Whether the absolute `path` leads through the folder. One that leads nowhere does not.
    fn lead_in(&mut self, path: &Path) -> bool {
        if let Some(known) = self.known.get(path) {
            return *known;
        }
        // Links in a circle lead nowhere.
        self.known.insert(path.to_path_buf(), false);
        let found = path.parent().is_some_and(|parent| self.lead_in(parent) || self.entry(parent, path));
        self.known.insert(path.to_path_buf(), found);
        found
    }

    /// Whether what `path` names in the folder `parent` is in the folder, or a link that leads in.
    fn entry(&mut self, parent: &Path, path: &Path) -> bool {
        // `..` is no entry: what it leads to is seen through the entries after it.
        if path.file_name().is_none() {
            return false;
        }
        let by_name = path.starts_with(&self.folder) || path.starts_with(&self.shown);
        if !in_reach(parent) && !in_reach(path) {
            return by_name;
        }
        let looked = std::fs::symlink_metadata(path).and_then(|m| Ok((m, std::fs::canonicalize(parent)?)));
        match looked {
            Ok((_, parent)) if parent.starts_with(&self.folder) => true,
            Ok((m, _)) if m.is_symlink() => std::fs::read_link(path).map_or(true, |to| self.lead_in(&parent.join(to))),
            Ok(_) => false,
            Err(e) if matches!(e.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) => false,
            // Can't be looked at: its name decides.
            Err(_) => by_name,
        }
    }
}
