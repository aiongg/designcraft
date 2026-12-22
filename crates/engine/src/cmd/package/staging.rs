//! Where a package goes. It is written into a staging folder beside its place, or inside the
//! folder it is added to, and moved into place once it is complete. A failure at any step, or
//! Cancel, leaves the chosen folder as it was: nothing that was there is deleted or replaced,
//! except the folder an `overwrite` replaces. That one goes only after the package is on the disk
//! and has its place, and only while it holds what it held at the start and nothing in use
//! ([`super::guard`]).

use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use super::disk;
use super::guard::{Contents, Guard};
use super::names::{portable_names_equal, typed_component};
use super::output::{OutputRoot, is_redirect, path_error};
use crate::cmd::bad;
use crate::{EngineError, Result};

/// What the names of staging folders begin with; [`RANDOM`] letters and digits follow.
const PREFIX: &str = ".designcraft-package-";
/// What the name of a folder begins with while the package takes its place. It may be the only
/// copy of what the user had there, so [`sweep`] never takes one for a leftover.
const PREFIX_OLD: &str = ".designcraft-package-old-";
const RANDOM: usize = 12;
/// How long a staging folder has to be untouched to be a leftover: longer than any package goes
/// without writing.
const LEFTOVER: Duration = Duration::from_secs(24 * 60 * 60);
/// Entries of a staging folder looked at for their time. One with more is left.
const MAX_SWEPT: usize = 200_000;

/// How the package takes its place.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Place {
    /// Nothing is there: the staging folder is renamed to it.
    New,
    /// The folder is there: what the package holds is moved into it, beside what it has.
    Into,
    /// The folder is there with something in it, and may be replaced.
    Replace,
}

/// The folder a package is to be, looked up but not touched.
#[derive(Clone, Debug)]
pub(super) struct Destination {
    path: PathBuf,
    place: Place,
}

/// The folder that holds `path`.
fn parent_of(path: &Path) -> PathBuf {
    match path.parent() {
        Some(p) if !p.as_os_str().is_empty() => p.to_path_buf(),
        _ => PathBuf::from("."),
    }
}

/// What is at `path` itself, a link not followed; `None`: nothing.
fn at(path: &Path) -> Result<Option<std::fs::Metadata>> {
    match std::fs::symlink_metadata(path) {
        Ok(m) => Ok(Some(m)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(path_error(path, e)),
    }
}

impl Destination {
    /// The place of the package command `cmd` makes with `dir`, `folderName` and `overwrite`, or
    /// why it can't be there. Nothing is written.
    pub(super) fn find(cmd: &str, dir: &Path, folder: Option<&str>, overwrite: bool) -> Result<Self> {
        let check = |path: &Path| crate::file_access::check_write(path).map_err(EngineError::Other);
        let Some(folder) = folder else {
            if overwrite {
                return Err(bad(cmd, "`overwrite` needs a `folderName`"));
            }
            check(dir)?;
            let place = match at(dir)? {
                None => {
                    existing_ancestor(dir)?;
                    Place::New
                }
                Some(m) if is_redirect(&m) => return Err(path_error(dir, "refusing a redirected output directory")),
                Some(m) if !m.is_dir() => return Err(path_error(dir, "output path is not a directory")),
                Some(_) => Place::Into,
            };
            return Ok(Self { path: dir.to_path_buf(), place });
        };
        check(dir)?;
        // The location may be reached through a link, as `/tmp` is on macOS.
        if !std::fs::metadata(dir).map_err(|e| path_error(dir, e))?.is_dir() {
            return Err(path_error(dir, "the location is not a folder"));
        }
        let name = typed_component(folder, "Package");
        // One that looks like a leftover would be swept some day.
        if name.starts_with(PREFIX) {
            return Err(bad(cmd, format!("`folderName` can't begin with {PREFIX}")));
        }
        let path = dir.join(name);
        check(&path)?;
        let place = match at(&path)? {
            None => Place::New,
            Some(m) if is_redirect(&m) || !m.is_dir() => {
                return Err(path_error(&path, "it already exists and is not a folder; choose another folder name"));
            }
            Some(_) if std::fs::read_dir(&path).map_err(|e| path_error(&path, e))?.next().is_none() => Place::Into,
            Some(_) if !overwrite => {
                let shown = path.display();
                return Err(EngineError::Other(format!(
                    "`{shown}` already exists and is not empty; choose another folder name or allow replacing it"
                )));
            }
            Some(_) => {
                crate::file_access::check_replace(&path).map_err(EngineError::Other)?;
                Place::Replace
            }
        };
        Ok(Self { path, place })
    }

    pub(super) fn path(&self) -> &Path {
        &self.path
    }

    /// The folder the staging folder is made in.
    fn stage_in(&self) -> PathBuf {
        match self.place {
            Place::Into => self.path.clone(),
            Place::New | Place::Replace => parent_of(&self.path),
        }
    }

    /// Refuses names the folder has already, in any case and Unicode form: the package can go to
    /// a system that doesn't tell them apart.
    pub(super) fn refuse_clashes<'a>(&self, names: impl IntoIterator<Item = &'a str>) -> Result<()> {
        if self.place != Place::Into {
            return Ok(());
        }
        let entries = std::fs::read_dir(&self.path).and_then(Iterator::collect::<io::Result<Vec<_>>>).map_err(|e| path_error(&self.path, e))?;
        let there: Vec<String> = entries.iter().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        for name in names {
            if there.iter().any(|t| portable_names_equal(t, name)) {
                return Err(EngineError::Other(format!("`{name}` already exists in {}; choose another folder name", self.path.display())));
            }
        }
        Ok(())
    }

    /// The guard of the folder the package replaces; `None` when it replaces none.
    pub(super) fn guard(&self) -> Result<Option<Guard>> {
        (self.place == Place::Replace).then(|| Guard::new(&self.path)).transpose()
    }

    /// Whether the package replaces a folder.
    pub(super) fn replaces(&self) -> bool {
        self.place == Place::Replace
    }

    /// The free space where the package is staged, in bytes, where the system says.
    pub(super) fn free_space(&self) -> Option<u64> {
        #[cfg(unix)]
        {
            let folder = existing_ancestor(&self.stage_in()).ok()?;
            let found = rustix::fs::statvfs(folder.as_path()).ok()?;
            Some(found.f_bavail.saturating_mul(found.f_frsize))
        }
        #[cfg(not(unix))]
        None
    }

    /// Makes the staging folder, after clearing away those that earlier runs left behind.
    pub(super) fn stage(self) -> Result<Staging> {
        let within = self.stage_in();
        crate::file_access::check_write(&within).map_err(EngineError::Other)?;
        let mut made = Vec::new();
        let staging = make_folders(&within, &mut made).and_then(|()| {
            sweep(&within, SystemTime::now());
            fresh_folder(&within, PREFIX)
        });
        let undo = |made: &[PathBuf]| made.iter().rev().for_each(|dir| drop(disk::twice(|| disk::remove_empty_dir(dir))));
        let folder = match staging {
            Ok(folder) => folder,
            Err(e) => {
                undo(&made);
                return Err(e);
            }
        };
        match OutputRoot::new(folder.clone()) {
            Ok(root) => {
                let root = root.durable(self.place == Place::Replace);
                Ok(Staging { root, folder, destination: self, made, placed: false })
            }
            Err(e) => {
                drop(disk::twice(|| disk::remove_tree(&folder)));
                undo(&made);
                Err(e)
            }
        }
    }
}

/// `path`, or the nearest folder above it that is there.
fn existing_ancestor(path: &Path) -> Result<PathBuf> {
    let mut path = path.to_path_buf();
    loop {
        match std::fs::metadata(&path) {
            Ok(m) if m.is_dir() => return Ok(path),
            Ok(_) => return Err(path_error(&path, "output path is not a directory")),
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                // A link that leads nowhere is in the way of a folder.
                if at(&path)?.is_some() {
                    return Err(path_error(&path, "refusing a redirected output directory"));
                }
                let parent = parent_of(&path);
                if parent == path {
                    return Err(path_error(&path, e));
                }
                path = parent;
            }
            Err(e) => return Err(path_error(&path, e)),
        }
    }
}

/// Makes the folders of `path` that are missing, listing them in `made`, the outermost first.
fn make_folders(path: &Path, made: &mut Vec<PathBuf>) -> Result<()> {
    let there = existing_ancestor(path)?;
    let mut missing: Vec<PathBuf> = Vec::new();
    let mut p = path.to_path_buf();
    while p != there {
        let parent = parent_of(&p);
        missing.push(p);
        p = parent;
    }
    for dir in missing.into_iter().rev() {
        match disk::create_dir(&dir) {
            Ok(()) => made.push(dir),
            // Another program made it meanwhile, so it is not ours to remove.
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists && dir.is_dir() => {}
            Err(e) => return Err(path_error(&dir, e)),
        }
    }
    Ok(())
}

/// A new, empty folder in `within`.
fn fresh_folder(within: &Path, prefix: &str) -> Result<PathBuf> {
    disk::step("create the staging folder").map_err(|e| path_error(within, e))?;
    let folder = tempfile::Builder::new().prefix(prefix).rand_bytes(RANDOM).tempdir_in(within).map_err(|e| path_error(within, e))?;
    Ok(folder.keep())
}

/// A name in `within` that nothing has.
fn fresh_name(within: &Path, prefix: &str) -> Result<PathBuf> {
    // Made and removed again, so it is this program's.
    let folder = fresh_folder(within, prefix)?;
    disk::twice(|| disk::remove_empty_dir(&folder)).map_err(|e| path_error(&folder, e))?;
    Ok(folder)
}

/// Whether `name` is one [`fresh_folder`] gives a staging folder.
fn is_staging_name(name: &str) -> bool {
    name.strip_prefix(PREFIX).is_some_and(|rest| rest.len() == RANDOM && rest.bytes().all(|b| b.is_ascii_alphanumeric()))
}

/// The newest time in the folder `path`, itself included, links not followed; `None` when it
/// can't be told.
fn newest(path: &Path) -> Option<SystemTime> {
    let mut newest = std::fs::symlink_metadata(path).ok()?.modified().ok()?;
    let (mut left, mut folders) = (MAX_SWEPT, vec![path.to_path_buf()]);
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(&folder).ok()? {
            left = left.checked_sub(1)?;
            let entry = entry.ok()?;
            // `DirEntry::metadata` doesn't follow links.
            let m = entry.metadata().ok()?;
            newest = newest.max(m.modified().ok()?);
            if m.is_dir() {
                folders.push(entry.path());
            }
        }
    }
    Some(newest)
}

/// Removes the staging folders right in `within` that a run which was cut short left there more
/// than [`LEFTOVER`] before `now`. One that can't be removed is left.
pub(super) fn sweep(within: &Path, now: SystemTime) {
    let Ok(entries) = std::fs::read_dir(within) else { return };
    for entry in entries.flatten() {
        // The type of the entry itself: a link is not a folder.
        if !entry.file_name().to_str().is_some_and(is_staging_name) || !entry.file_type().is_ok_and(|t| t.is_dir()) {
            continue;
        }
        let path = entry.path();
        if newest(&path).and_then(|t| now.duration_since(t).ok()).is_some_and(|age| age > LEFTOVER) {
            drop(disk::remove_tree(&path));
        }
    }
}

/// A package being written. Dropped before [`Staging::finish`] it leaves nothing.
pub(super) struct Staging {
    pub(super) root: OutputRoot,
    folder: PathBuf,
    destination: Destination,
    /// The folders made to hold the package, the outermost first.
    made: Vec<PathBuf>,
    placed: bool,
}

impl Staging {
    /// The folder the package is written into.
    pub(super) fn path(&self) -> &Path {
        &self.folder
    }

    /// Moves the package into place → what is left to tell about it. An error leaves the place as
    /// it was. `before` is what a folder that is replaced held ([`Guard::contents`]).
    pub(super) fn finish(mut self, before: Option<&Contents>) -> Result<Vec<String>> {
        let to = self.destination.path.clone();
        let left = match self.destination.place {
            Place::New => {
                disk::rename_dir(&self.folder, &to).map_err(|e| path_error(&to, e))?;
                None
            }
            Place::Into => self.move_in(&to)?,
            Place::Replace => {
                let before = before.ok_or_else(|| path_error(&to, "it was not looked through, so it is not replaced"))?;
                self.replace(&to, before)?
            }
        };
        self.placed = true;
        Ok(left.into_iter().collect())
    }

    /// The entries of the staging folder, by name.
    fn entries(&self) -> Result<Vec<(String, bool)>> {
        let read = || -> io::Result<Vec<(String, bool)>> {
            std::fs::read_dir(&self.folder)?
                .map(|e| e.and_then(|e| Ok((e.file_name().to_string_lossy().into_owned(), e.file_type()?.is_dir()))))
                .collect()
        };
        let mut entries = read().map_err(|e| path_error(&self.folder, e))?;
        entries.sort();
        Ok(entries)
    }

    fn move_in(&self, to: &Path) -> Result<Option<String>> {
        let entries = self.entries()?;
        self.destination.refuse_clashes(entries.iter().map(|(name, _)| name.as_str()))?;
        let shift = |from: &Path, to: &Path, dir: bool| if dir { disk::rename_dir(from, to) } else { disk::move_file(from, to) };
        for (n, (name, dir)) in entries.iter().enumerate() {
            let Err(e) = shift(&self.folder.join(name), &to.join(name), *dir) else { continue };
            let mut error = path_error(&to.join(name), e).to_string();
            for (name, dir) in entries[..n].iter().rev() {
                if let Err(e) = disk::twice(|| shift(&to.join(name), &self.folder.join(name), *dir)) {
                    error += &format!("; {} is left there: {e}", to.join(name).display());
                }
            }
            return Err(EngineError::Other(error));
        }
        let left = disk::twice(|| disk::remove_empty_dir(&self.folder)).err();
        Ok(left.map(|e| format!("the empty folder {} could not be deleted: {e}", self.folder.display())))
    }

    /// Has the names of the package's files put on the disk; the files are.
    fn sync(&self) -> Result<()> {
        let folders = self.entries()?.into_iter().filter(|(_, dir)| *dir).map(|(name, _)| self.folder.join(name));
        folders.chain([self.folder.clone()]).try_for_each(|folder| disk::sync_dir(&folder).map_err(|e| path_error(&folder, e)))
    }

    fn replace(&self, to: &Path, before: &Contents) -> Result<Option<String>> {
        self.sync()?;
        let within = parent_of(to);
        let old = fresh_name(&within, PREFIX_OLD)?;
        disk::rename_dir(to, &old).map_err(|e| path_error(to, e))?;
        let put_back = |e: EngineError| {
            let mut error = e.to_string();
            if let Err(e) = disk::twice(|| disk::rename_dir(&old, to)) {
                error += &format!("; the folder that was there is now {}: {e}", old.display());
            }
            EngineError::Other(error)
        };
        // Looked at where no path in use leads any more, so nothing is added after this.
        before.check(&old, to).map_err(&put_back)?;
        disk::rename_dir(&self.folder, to).map_err(|e| put_back(path_error(to, e)))?;
        if let Err(e) = disk::sync_dir(&within) {
            // The package may not outlast a power cut, so what it replaced stays.
            return Ok(Some(format!("the folder that was replaced was kept; it is {}: {e}", old.display())));
        }
        // It is not needed any more. A staging name lets a later run finish what this one can't.
        let old = match fresh_name(&within, PREFIX).and_then(|name| disk::rename_dir(&old, &name).map(|()| name).map_err(|e| path_error(&old, e))) {
            Ok(name) => name,
            Err(_) => old,
        };
        let left = disk::twice(|| disk::remove_tree(&old)).err();
        Ok(left.map(|e| format!("the folder that was replaced could not be deleted; it is {}: {e}", old.display())))
    }
}

impl Drop for Staging {
    fn drop(&mut self) {
        if self.placed {
            return;
        }
        if let Err(e) = disk::twice(|| disk::remove_tree(&self.folder))
            && self.folder.exists()
        {
            log::warn!("{} could not be deleted: {e}", self.folder.display());
        }
        for dir in self.made.iter().rev() {
            // One that something else was put into stays.
            drop(disk::twice(|| disk::remove_empty_dir(dir)));
        }
    }
}
