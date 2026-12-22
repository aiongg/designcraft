//! Reading and writing the files a command names by path.
//!
//! Every such read and write goes through this module, so the automation roots
//! ([`crate::file_access`]) are checked in one place. A command module that called `std::fs`
//! itself would bypass them: a test in `file_access` keeps that from happening.
//!
//! A path the roots refuse reads as a file that isn't there where the caller only asks whether
//! it is ([`is_file`], [`is_dir`], [`exists`], [`metadata`]), and as the roots' own message where
//! it asks for the bytes.

pub use craft_docpath::Refused;
pub use std::fs::Metadata;
use std::path::{Path, PathBuf};

/// The path to open for a path stored in a document (a link, a data source, a book chapter),
/// resolved against `document`, the path of the file it came from, when there is one.
///
/// Paths to other computers (other than the document's own network share), devices and URLs are
/// refused, and so is a result that isn't absolute: without a document, a relative path would
/// depend on the working directory, and a Windows path names no file on other platforms. A
/// refused path is never handed to the file system; callers treat it as a missing file.
pub fn document_path(stored: &str, document: Option<&Path>) -> Result<PathBuf, Refused> {
    let document = document.map(|d| std::path::absolute(d).unwrap_or_else(|_| d.to_path_buf()));
    craft_docpath::resolve_absolute(stored, document.as_deref())
}

/// [`document_path`] for a path stored in a file inside `folder` (a data file's image names).
pub fn folder_path(stored: &str, folder: &Path) -> Result<PathBuf, Refused> {
    // Resolved against a document in the folder: only the document's folder is used.
    document_path(stored, Some(&folder.join("-")))
}

#[cfg(test)]
thread_local! {
    static TOUCHED: std::cell::RefCell<Option<Vec<PathBuf>>> = const { std::cell::RefCell::new(None) };
}

/// Run `f` and list every path it handed to this module, in order (on this thread).
#[cfg(test)]
pub(crate) fn touched<T>(f: impl FnOnce() -> T) -> (T, Vec<PathBuf>) {
    let previous = TOUCHED.with(|t| t.replace(Some(Vec::new())));
    let out = f();
    let seen = TOUCHED.with(|t| t.replace(previous)).unwrap_or_default();
    (out, seen)
}

fn touch(path: &Path) {
    #[cfg(test)]
    TOUCHED.with(|t| {
        if let Some(seen) = t.borrow_mut().as_mut() {
            seen.push(path.to_path_buf());
        }
    });
    #[cfg(not(test))]
    let _ = path;
}

/// The most a whole file read in one piece ([`read_file`], [`read`], [`read_to_string`]) may
/// hold: the format's own limit on what a document unpacks to. What is opened must be a regular
/// file: a device or a pipe (`/dev/zero`, a FIFO) has no end, and reading it to the end would
/// take all the memory there is.
pub const MAX_FILE_BYTES: u64 = 4 << 30;

/// `File::open` for reading that never blocks in the open or the reads: a FIFO with no writer would
/// otherwise hang the open, and a stream-backed pseudo-file that reports as regular (a tracefs
/// `trace_pipe`) would hang the read. A read that would block is a `WouldBlock` error. Regular
/// files are unaffected by the flag. Elsewhere (Windows, wasm) it is a plain open.
fn open_read(path: &Path) -> std::io::Result<std::fs::File> {
    let mut options = std::fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        // `O_NONBLOCK` differs by OS and architecture; std exposes no constant for it.
        #[cfg(any(target_os = "linux", target_os = "android"))]
        const O_NONBLOCK: i32 = if cfg!(any(target_arch = "mips", target_arch = "mips64")) {
            0x80
        } else if cfg!(any(target_arch = "sparc", target_arch = "sparc64")) {
            0x4000
        } else {
            0o4000
        };
        #[cfg(not(any(target_os = "linux", target_os = "android")))]
        const O_NONBLOCK: i32 = 0x4; // macOS, iOS and the BSDs
        options.custom_flags(O_NONBLOCK);
    }
    options.open(path)
}

/// The whole of the regular file at `path`, at most [`MAX_FILE_BYTES`] (the path checked already).
fn read_whole(path: &Path) -> std::io::Result<Vec<u8>> {
    use std::io::Read;
    if !std::fs::metadata(path)?.is_file() {
        return Err(std::io::Error::new(std::io::ErrorKind::InvalidInput, "not a regular file"));
    }
    let file = open_read(path)?;
    let meta = file.metadata()?;
    if !meta.is_file() {
        return Err(std::io::Error::new(std::io::ErrorKind::InvalidInput, "not a regular file"));
    }
    if meta.len() > MAX_FILE_BYTES {
        return Err(std::io::Error::new(std::io::ErrorKind::InvalidData, format!("longer than {MAX_FILE_BYTES} bytes")));
    }
    let mut bytes = Vec::new();
    file.take(MAX_FILE_BYTES + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_FILE_BYTES {
        return Err(std::io::Error::new(std::io::ErrorKind::InvalidData, format!("longer than {MAX_FILE_BYTES} bytes")));
    }
    Ok(bytes)
}

/// The bytes of the file at `path`, inside the automation read root when there is one.
pub fn read_file(path: impl AsRef<Path>) -> Result<Vec<u8>, String> {
    let path = path.as_ref();
    read(path).map_err(|e| format!("{}: {e}", path.display()))
}

/// [`read_file`] with the file system's own error, for callers that tell "missing" from other
/// failures. A refused path is a `PermissionDenied` error carrying the roots' message.
pub fn read(path: impl AsRef<Path>) -> std::io::Result<Vec<u8>> {
    let path = path.as_ref();
    touch(path);
    crate::file_access::check_read(path).map_err(|e| std::io::Error::new(std::io::ErrorKind::PermissionDenied, e))?;
    read_whole(path)
}

/// [`read`] that stops past `cap` bytes: at most `cap + 1` bytes are read, so a device or a file
/// that grows while it is read can't exhaust memory. The caller compares the length with `cap`.
pub fn read_capped(path: impl AsRef<Path>, cap: u64) -> std::io::Result<Vec<u8>> {
    use std::io::Read;
    let path = path.as_ref();
    touch(path);
    crate::file_access::check_read(path).map_err(|e| std::io::Error::new(std::io::ErrorKind::PermissionDenied, e))?;
    let mut b = Vec::new();
    open_read(path)?.take(cap.saturating_add(1)).read_to_end(&mut b)?;
    Ok(b)
}

/// The file at `path` opened for reading, inside the automation read root when there is one, for
/// callers that read only part of it. A refused path is a `PermissionDenied` error carrying the
/// roots' message.
pub fn open(path: impl AsRef<Path>) -> std::io::Result<std::fs::File> {
    let path = path.as_ref();
    touch(path);
    crate::file_access::check_read(path).map_err(|e| std::io::Error::new(std::io::ErrorKind::PermissionDenied, e))?;
    open_read(path)
}

/// The text of the file at `path`, inside the automation read root when there is one.
pub fn read_to_string(path: impl AsRef<Path>) -> Result<String, String> {
    let path = path.as_ref();
    let bytes = read_file(path)?;
    String::from_utf8(bytes).map_err(|_| format!("{}: stream did not contain valid UTF-8", path.display()))
}

/// Make the folder at `path` and the folders above it, inside the automation write root when
/// there is one.
#[cfg(not(target_arch = "wasm32"))]
pub fn create_dir_all(path: impl AsRef<Path>) -> Result<(), String> {
    let path = path.as_ref();
    crate::file_access::check_write(path)?;
    if crate::cmd::export_jobs::stage_folder(path) {
        return Ok(());
    }
    std::fs::create_dir_all(path).map_err(|e| format!("{}: {e}", path.display()))
}

/// Write `bytes` to the file at `path`, inside the automation write root when there is one.
pub fn write_file(path: impl AsRef<Path>, bytes: &[u8]) -> Result<(), String> {
    let path = path.as_ref();
    touch(path);
    crate::file_access::check_write(path)?;
    #[cfg(not(target_arch = "wasm32"))]
    if let Some(staged) = crate::cmd::export_jobs::stage(path, bytes) {
        return staged;
    }
    // Replaced atomically where there is a real file system (see `atomic`).
    #[cfg(not(target_arch = "wasm32"))]
    let written = crate::atomic::write_atomic(path, bytes);
    #[cfg(target_arch = "wasm32")]
    let written = std::fs::write(path, bytes);
    written.map_err(|e| format!("{}: {e}", path.display()))
}

/// What an export writes, kept aside until the export has succeeded.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) enum Staged {
    /// A folder to make.
    Folder(PathBuf),
    /// A temporary file, deleted when this is dropped, and where its contents go.
    File(PathBuf, tempfile::TempPath),
}

#[cfg(not(target_arch = "wasm32"))]
impl Staged {
    /// `bytes` in a temporary file beside `path` (which the caller has checked), or in the nearest
    /// folder above it that exists.
    pub(crate) fn file(path: &Path, bytes: &[u8]) -> Result<Staged, String> {
        use std::io::Write;
        let folder = path.ancestors().skip(1).find(|f| f.is_dir()).unwrap_or(Path::new("."));
        let mut builder = tempfile::Builder::new();
        builder.prefix(".designcraft-export-");
        // It may be renamed into place: like any new file, not private to the user.
        #[cfg(unix)]
        builder.permissions(std::os::unix::fs::PermissionsExt::from_mode(0o666));
        let write = || -> std::io::Result<tempfile::TempPath> {
            let mut file = builder.tempfile_in(folder)?;
            file.write_all(bytes)?;
            file.flush()?;
            Ok(file.into_temp_path())
        };
        write().map(|file| Staged::File(path.to_path_buf(), file)).map_err(|e| format!("{}: {e}", path.display()))
    }
}

/// Renames `staged` to `path`, where nothing may be. Gives it back when that can't be done.
#[cfg(not(target_arch = "wasm32"))]
fn place_new(path: &Path, staged: tempfile::TempPath) -> Result<(), tempfile::TempPath> {
    touch(path);
    let free = std::fs::symlink_metadata(path).is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound);
    let on_disk = || std::fs::OpenOptions::new().write(true).open(&staged).and_then(|file| file.sync_all());
    if !free || crate::file_access::check_write(path).is_err() || on_disk().is_err() {
        return Err(staged);
    }
    staged.persist_noclobber(path).map_err(|e| e.path)
}

/// Would a file written to `path` replace something? Asked under the write authority, so a file the
/// automation read roots don't cover counts, and so does what the file system won't tell about.
#[cfg(not(target_arch = "wasm32"))]
pub fn would_replace(path: impl AsRef<Path>) -> Result<bool, String> {
    let path = path.as_ref();
    touch(path);
    crate::file_access::check_write(path)?;
    Ok(!std::fs::symlink_metadata(path).is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound))
}

/// Can a file be put at `path`, over the one that is there or as a new one? Not over a folder or a
/// device, nor over a file that can't be opened for writing (read-only, or locked by a program).
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn check_replaceable(path: impl AsRef<Path>) -> Result<(), String> {
    let path = path.as_ref();
    crate::file_access::check_write(path)?;
    match std::fs::metadata(path) {
        Ok(meta) if !meta.is_file() => Err(format!("{}: what is there is not a file, so it can't be replaced", path.display())),
        Ok(_) => writable(path).map_err(|e| format!("{}: {e}", path.display())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(format!("{}: {e}", path.display())),
    }
}

/// Which files that are there an export may replace.
#[cfg(not(target_arch = "wasm32"))]
#[derive(Clone, Copy, Debug)]
pub(crate) enum Replace<'a> {
    /// Whatever is there.
    Any,
    /// These, which the user or the script agreed to; they are told by the file they lead to. So
    /// agreeing to a file also covers another hard link to its contents.
    Only(&'a [PathBuf]),
}

#[cfg(not(target_arch = "wasm32"))]
impl Replace<'_> {
    pub(crate) fn agreed(self) -> Agreed {
        match self {
            Replace::Any => Agreed(None),
            Replace::Only(files) => Agreed(Some(files.iter().filter_map(|file| write_target(file).ok()).collect())),
        }
    }
}

/// The files of a [`Replace`], found.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) struct Agreed(Option<Vec<WriteTarget>>);

#[cfg(not(target_arch = "wasm32"))]
impl Agreed {
    pub(crate) fn covers(&self, target: &WriteTarget) -> bool {
        let Some(files) = &self.0 else { return true };
        files.iter().any(|file| file.path == target.path) || files.iter().any(|file| same_existing_write_file(file, target))
    }
}

/// Puts all of `files` in place, or none of them. A file that is there is replaced only when
/// `replace` covers it, whenever it came there; the old one is kept until the last file is in
/// place, and put back when one fails. When it can't be put back, the error says where it is.
/// `folder` and the folders among `files` are made first if they aren't there, and removed again on
/// a failure; an empty `folder` stands for none.
///
/// A process that is killed in between leaves hidden `.designcraft-export-*` files: old ones that
/// were kept, and new ones that were not in place yet.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn put_all(folder: &Path, files: Vec<Staged>, replace: Replace) -> Result<(), String> {
    put_all_with(folder, files, replace, &|path, staged| replace_with(path, staged))
}

/// [`put_all`] with the writer that replaces the file at a path with a staged one.
#[cfg(not(target_arch = "wasm32"))]
fn put_all_with(folder: &Path, files: Vec<Staged>, replace: Replace, write: &dyn Fn(&Path, &Path) -> std::io::Result<()>) -> Result<(), String> {
    let mut folders = Vec::new();
    let mut staged = Vec::with_capacity(files.len());
    if !folder.as_os_str().is_empty() {
        folders.push(folder.to_path_buf());
    }
    for file in files {
        match file {
            Staged::Folder(path) => folders.push(path),
            Staged::File(path, file) => staged.push((path, file)),
        }
    }
    let missing = |f: &&Path| !f.as_os_str().is_empty() && !f.exists();
    let mut made: Vec<PathBuf> = folders.iter().flat_map(|folder| folder.ancestors().take_while(missing)).map(Path::to_path_buf).collect();
    // The inner ones first.
    made.sort_by_key(|folder| std::cmp::Reverse(folder.components().count()));
    let make = |folder: &PathBuf| {
        // Not `create_dir_all`: a job on this thread would keep the folder aside again.
        crate::file_access::check_write(folder)?;
        std::fs::create_dir_all(folder).map_err(|e| format!("{}: {e}", folder.display()))
    };
    let result = folders.iter().try_for_each(make).and_then(|()| put_files(staged, &replace.agreed(), write));
    if result.is_err() {
        for folder in &made {
            // One that something else was put in stays.
            let _ = std::fs::remove_dir(folder);
        }
    }
    result
}

#[cfg(not(target_arch = "wasm32"))]
fn put_files(files: Vec<(PathBuf, tempfile::TempPath)>, agreed: &Agreed, write: &dyn Fn(&Path, &Path) -> std::io::Result<()>) -> Result<(), String> {
    let unchanged = |failure: String| format!("{failure}; no file was written");
    // All of them before the first is touched.
    let mut targets = std::collections::HashSet::new();
    let mut there = Vec::new();
    for (path, _) in &files {
        check_replaceable(path).map_err(unchanged)?;
        let target = write_target(path).map_err(unchanged)?;
        // A link that leads nowhere is there too: its file would be made.
        if would_replace(path).map_err(unchanged)? && !agreed.covers(&target) {
            return Err(unchanged(not_agreed(path)));
        }
        if !targets.insert(target.path.clone()) {
            return Err(unchanged(written_twice(path)));
        }
        if target.existed {
            there.push(target);
        }
    }
    if let Some(twice) = same_file_twice(&there) {
        return Err(unchanged(written_twice(twice)));
    }
    let mut started = Vec::with_capacity(files.len());
    for (path, file) in files {
        if let Err(mut failure) = put_file(&path, file, agreed, write, &mut started) {
            let mut clean = true;
            for old in started.into_iter().rev() {
                if let Err(e) = Replaced::put_back(old) {
                    clean = false;
                    failure = format!("{failure}; {e}");
                }
            }
            return Err(if clean { unchanged(failure) } else { failure });
        }
    }
    Ok(())
}

/// Puts one file in place. What it replaces goes into `started` before it is written, as a write can
/// fail after the new file is in place; what someone else put there never does.
#[cfg(not(target_arch = "wasm32"))]
fn put_file(
    path: &Path,
    staged: tempfile::TempPath,
    agreed: &Agreed,
    write: &dyn Fn(&Path, &Path) -> std::io::Result<()>,
    started: &mut Vec<Replaced>,
) -> Result<(), String> {
    let mut staged = staged;
    let mut target = write_target(path)?;
    if !target.existed {
        match place_new(path, staged) {
            Ok(()) => {
                started.push(Replaced::Nothing(target.path));
                return Ok(());
            }
            Err(back) => staged = back,
        }
        // Something came there since, or this file system can't rename without replacing.
        target = write_target(path)?;
        // One of these files, where names differ only in what the file system takes as the same.
        if started.iter().any(|placed| placed.is(&target)) {
            return Err(written_twice(path));
        }
    }
    if would_replace(path)? && !agreed.covers(&target) {
        return Err(not_agreed(path));
    }
    if target.existed {
        check_replaceable(path)?;
        started.push(Replaced::keep(target.path)?);
    } else {
        started.push(Replaced::Nothing(target.path));
    }
    write(path, &staged).map_err(|e| format!("{}: {e}", path.display()))
}

#[cfg(not(target_arch = "wasm32"))]
fn not_agreed(path: &Path) -> String {
    format!("{}: a file of this name is there, and nobody agreed to replace it", path.display())
}

#[cfg(not(target_arch = "wasm32"))]
fn written_twice(path: &Path) -> String {
    format!("{}: two of the files would be written to it", path.display())
}

/// The path of a file that is among `files` twice, under two names.
#[cfg(all(unix, not(target_arch = "wasm32")))]
fn same_file_twice(files: &[WriteTarget]) -> Option<&Path> {
    use std::os::unix::fs::MetadataExt;
    let mut seen = std::collections::HashSet::new();
    let twice = |file: &&WriteTarget| std::fs::metadata(&file.path).is_ok_and(|meta| !seen.insert((meta.dev(), meta.ino())));
    files.iter().find(twice).map(|file| file.path.as_path())
}

/// The path of a file that is among `files` twice, under two names.
#[cfg(all(not(unix), not(target_arch = "wasm32")))]
fn same_file_twice(files: &[WriteTarget]) -> Option<&Path> {
    let twice = |(i, file): &(usize, &WriteTarget)| files[..*i].iter().any(|other| same_existing_write_file(other, file));
    files.iter().enumerate().find(twice).map(|(_, file)| file.path.as_path())
}

/// What a file put in place replaced, so it can be put back.
#[cfg(not(target_arch = "wasm32"))]
enum Replaced {
    /// There was no file at this path.
    Nothing(PathBuf),
    /// The file at this path, and a second name or a copy of the old one.
    File(PathBuf, tempfile::TempPath),
}

#[cfg(not(target_arch = "wasm32"))]
impl Replaced {
    /// Keeps the file at `path` (links resolved) under a second name in its folder. The writer
    /// renames over a file and never writes into it, so a second name keeps the old contents.
    fn keep(path: PathBuf) -> Result<Replaced, String> {
        let kept = tempfile::Builder::new().prefix(".designcraft-export-").make_in(path.parent().unwrap_or(Path::new(".")), |kept| {
            match std::fs::hard_link(&path, kept) {
                // The name is taken: another one is tried.
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => Err(e),
                // Not every file system has second names.
                Err(_) => std::fs::copy(&path, kept).map(drop).inspect_err(|_| {
                    let _ = std::fs::remove_file(kept);
                }),
                Ok(()) => Ok(()),
            }
        });
        match kept {
            Ok(kept) => Ok(Replaced::File(path, kept.into_temp_path())),
            Err(e) => Err(format!("{}: {e}", path.display())),
        }
    }

    /// Is `target` the file this one is about?
    fn is(&self, target: &WriteTarget) -> bool {
        let (Replaced::Nothing(path) | Replaced::File(path, _)) = self;
        *path == target.path || same_existing_write_file(&WriteTarget { path: path.clone(), existed: true }, target)
    }

    fn put_back(self) -> Result<(), String> {
        match self {
            // The write may have failed before there was a file.
            Replaced::Nothing(path) => match std::fs::remove_file(&path) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(format!("{} could not be removed again: {e}", path.display())),
                _ => Ok(()),
            },
            Replaced::File(path, old) => {
                let second_name = old.to_path_buf();
                old.persist(&path).map_err(|e| {
                    let why = e.error.to_string();
                    match e.path.keep() {
                        Ok(kept) => format!("{} was replaced, and its old contents are in {}: {why}", path.display(), kept.display()),
                        Err(_) => format!("{} was replaced: {why}", path.display()),
                    }
                })?;
                // When the old file is still in place, both names are of one file: renaming one to
                // the other then does nothing on Unix and leaves both.
                let _ = std::fs::remove_file(second_name);
                Ok(())
            }
        }
    }
}

/// Atomically replace the file at `path` with the contents of `staged`, a private temporary file
/// the engine made itself (so it is not checked), inside the automation write root when there is
/// one.
#[cfg(not(target_arch = "wasm32"))]
pub fn replace_with(path: impl AsRef<Path>, staged: impl AsRef<Path>) -> std::io::Result<()> {
    let path = path.as_ref();
    touch(path);
    crate::file_access::check_write(path).map_err(|e| std::io::Error::new(std::io::ErrorKind::PermissionDenied, e))?;
    copy_staged(path, staged.as_ref(), || Ok(()))
}

/// [`replace_with`], replacing the file only when `verify` passes. `verify` runs after staging,
/// just before the flush and rename, with the cross-session write lock on `path` held through both
/// (#4290).
#[cfg(not(target_arch = "wasm32"))]
pub fn replace_checked(path: impl AsRef<Path>, staged: impl AsRef<Path>, verify: impl FnOnce() -> Result<(), String>) -> std::io::Result<()> {
    let path = path.as_ref();
    touch(path);
    crate::file_access::check_write(path).map_err(|e| std::io::Error::new(std::io::ErrorKind::PermissionDenied, e))?;
    let _lock = write_lock(path);
    copy_staged(path, staged.as_ref(), verify)
}

/// The cross-session write lock on `path`, shared by every DesignCraft process of this user, so a
/// second writer's check runs only after the first has renamed. `None` when it can't be taken
/// (no lock folder, or no file locks on this system): the write then goes ahead unlocked, as
/// `craft_atomic::atomic_write_checked_locked` does.
#[cfg(not(target_arch = "wasm32"))]
fn write_lock(path: &Path) -> Option<craft_atomic::WriteLock> {
    craft_atomic::WriteLock::hold(&locks_dir()?, path).ok()
}

/// Beside the recovery folder; tests keep their locks out of the home folder.
#[cfg(not(target_arch = "wasm32"))]
fn locks_dir() -> Option<std::path::PathBuf> {
    if cfg!(test) {
        return Some(std::env::temp_dir().join("designcraft-test-locks"));
    }
    crate::recovery::default_dir().map(|d| d.with_file_name("locks"))
}

#[cfg(not(target_arch = "wasm32"))]
fn copy_staged(path: &Path, staged: &Path, verify: impl FnOnce() -> Result<(), String>) -> std::io::Result<()> {
    let mut input = std::fs::File::open(staged)?;
    crate::atomic::write_atomic_with(path, |file| {
        std::io::copy(&mut input, file)?;
        verify().map_err(std::io::Error::other)
    })
}

/// Could the file at `path` be opened for writing (without truncating it)? Inside the automation
/// write root when there is one.
pub fn writable(path: impl AsRef<Path>) -> std::io::Result<()> {
    let path = path.as_ref();
    touch(path);
    crate::file_access::check_write(path).map_err(|e| std::io::Error::new(std::io::ErrorKind::PermissionDenied, e))?;
    std::fs::OpenOptions::new().write(true).open(path).map(drop)
}

/// The canonical form of `path` (links resolved), inside the automation read root when there is
/// one.
pub fn canonicalize(path: impl AsRef<Path>) -> std::io::Result<std::path::PathBuf> {
    let path = path.as_ref();
    touch(path);
    crate::file_access::check_read(path).map_err(|e| std::io::Error::new(std::io::ErrorKind::PermissionDenied, e))?;
    std::fs::canonicalize(path)
}

/// What the file system says about `path` (links followed), inside the automation read root when
/// there is one. A refused path is a `PermissionDenied` error carrying the roots' message.
pub fn metadata(path: impl AsRef<Path>) -> std::io::Result<Metadata> {
    let path = path.as_ref();
    touch(path);
    crate::file_access::check_read(path).map_err(|e| std::io::Error::new(std::io::ErrorKind::PermissionDenied, e))?;
    std::fs::metadata(path)
}

/// [`metadata`] of the regular file at `path`: `None` when there is none automation may read.
pub fn file_metadata(path: impl AsRef<Path>) -> Option<Metadata> {
    metadata(path).ok().filter(Metadata::is_file)
}

/// Is there a file at `path` that automation may read?
pub fn is_file(path: impl AsRef<Path>) -> bool {
    file_metadata(path).is_some()
}

/// Is there a folder at `path` that automation may read?
pub fn is_dir(path: impl AsRef<Path>) -> bool {
    metadata(path).is_ok_and(|m| m.is_dir())
}

/// Is there anything at `path` that automation may read?
pub fn exists(path: impl AsRef<Path>) -> bool {
    metadata(path).is_ok()
}

/// Is there a folder at `path`, for files to be written to? Asked under the write authority, so a folder the automation
/// read roots don't cover counts.
pub fn is_write_dir(path: impl AsRef<Path>) -> Result<bool, String> {
    let path = path.as_ref();
    touch(path);
    crate::file_access::check_write(path)?;
    Ok(std::fs::metadata(path).is_ok_and(|m| m.is_dir()))
}

/// One spelling for a file: links followed as far as it exists. Not checked against the automation roots: it is for
/// comparing files only, and messages show the path that was given, never this one.
pub(crate) fn real_path(path: &Path) -> PathBuf {
    let absolute = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
    let real = |p: &Path| std::fs::canonicalize(p).ok();
    real(&absolute).or_else(|| Some(real(absolute.parent()?)?.join(absolute.file_name()?))).unwrap_or(absolute)
}

/// The entries of the folder at `path`, inside the automation read root when there is one.
pub fn read_dir(path: impl AsRef<Path>) -> std::io::Result<std::fs::ReadDir> {
    let path = path.as_ref();
    touch(path);
    crate::file_access::check_read(path).map_err(|e| std::io::Error::new(std::io::ErrorKind::PermissionDenied, e))?;
    std::fs::read_dir(path)
}

/// Canonical destination identity, including whether its name existed during resolution.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) struct WriteTarget {
    pub path: PathBuf,
    pub existed: bool,
}

/// Check file identity after both paths have passed destination resolution under write authority.
/// On case-folding filesystems, canonical path strings can retain different case spellings.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn same_existing_write_file(original: &WriteTarget, target: &WriteTarget) -> bool {
    if !original.existed || !target.existed {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        std::fs::metadata(&original.path)
            .ok()
            .zip(std::fs::metadata(&target.path).ok())
            .is_some_and(|(original, target)| original.dev() == target.dev() && original.ino() == target.ino())
    }
    #[cfg(windows)]
    {
        same_file::is_same_file(&original.path, &target.path).unwrap_or(false)
    }
    #[cfg(not(any(unix, windows)))]
    {
        // Without a supported file-identity API, do not infer aliasing from matching contents.
        false
    }
}

/// Resolve using write authority only. Genuine Save As need not read an existing destination
/// outside the read roots; own-file verification separately requires write authority.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn write_target(path: impl AsRef<Path>) -> Result<WriteTarget, String> {
    let path = path.as_ref();
    touch(path);
    crate::file_access::check_write(path)?;
    let resolve = || -> std::io::Result<WriteTarget> {
        let resolved = follow_write_links(path)?;
        let path = resolved.as_path();
        match std::fs::canonicalize(path) {
            Ok(found) => Ok(WriteTarget { path: found, existed: true }),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                let parent = path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or_else(|| Path::new("."));
                let name = path.file_name().ok_or_else(|| std::io::Error::new(std::io::ErrorKind::InvalidInput, "missing file name"))?;
                let parent = std::fs::canonicalize(parent).map_err(|error| {
                    if error.kind() == std::io::ErrorKind::NotFound {
                        std::io::Error::new(error.kind(), format!("cannot save: the folder {} does not exist", parent.display()))
                    } else {
                        error
                    }
                })?;
                Ok(WriteTarget { path: parent.join(name), existed: false })
            }
            Err(e) => Err(e),
        }
    };
    resolve().map_err(|e| format!("{}: {e}", path.display()))
}

/// Match the atomic writer's treatment of a final symbolic link, including a dangling link
/// whose target will be created. Canonicalizing only its parent would mistake that alias for a
/// genuinely different Save As destination. Every hop stays inside the write authority.
#[cfg(not(target_arch = "wasm32"))]
fn follow_write_links(path: &Path) -> std::io::Result<PathBuf> {
    let mut target = path.to_path_buf();
    for _ in 0..40 {
        match std::fs::symlink_metadata(&target) {
            Ok(metadata) if metadata.file_type().is_symlink() => {
                let next = std::fs::read_link(&target)?;
                target = if next.is_relative() { target.parent().unwrap_or_else(|| Path::new(".")).join(next) } else { next };
                crate::file_access::check_write(&target).map_err(|e| std::io::Error::new(std::io::ErrorKind::PermissionDenied, e))?;
            }
            Ok(_) => return Ok(target),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(target),
            Err(e) => return Err(e),
        }
    }
    Err(std::io::Error::new(std::io::ErrorKind::InvalidInput, "too many levels of symbolic links"))
}

/// Compare a known document version before replacing a writable destination. This internal
/// check reveals neither file bytes nor its digest and grants no ordinary read authority.
/// Metadata alone cannot detect another writer preserving the size and modification time.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn file_matches_for_write(path: impl AsRef<Path>, expected: &[u8; 32]) -> std::io::Result<bool> {
    let target = write_target(path).map_err(std::io::Error::other)?;
    let path = target.path.as_path();
    if !std::fs::metadata(path)?.is_file() {
        return Err(std::io::Error::new(std::io::ErrorKind::InvalidInput, "not a regular file"));
    }
    let file = open_read(path)?;
    let metadata = file.metadata()?;
    if !metadata.is_file() || metadata.len() > MAX_FILE_BYTES {
        return Err(std::io::Error::new(std::io::ErrorKind::InvalidInput, "not a bounded regular file"));
    }
    digest_stream(file).map(|actual| actual == *expected)
}

/// Hash a bounded stream already opened by its caller.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn digest_stream(input: impl std::io::Read) -> std::io::Result<[u8; 32]> {
    use sha2::{Digest, Sha256};
    use std::io::Read;
    let mut input = input.take(MAX_FILE_BYTES + 1);
    let mut hash = Sha256::new();
    let mut buffer = [0u8; 64 * 1024];
    let mut total = 0u64;
    loop {
        let n = match input.read(&mut buffer) {
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
            result => result?,
        };
        if n == 0 {
            break;
        }
        total += n as u64;
        if total > MAX_FILE_BYTES {
            return Err(std::io::Error::new(std::io::ErrorKind::InvalidData, "file grew beyond the read limit"));
        }
        hash.update(&buffer[..n]);
    }
    Ok(hash.finalize().into())
}

/// Stage a document, then verify its known disk version before the atomic writer flushes and
/// replaces it, holding the cross-session write lock through both. A refused check cleans up
/// staging and never replaces the destination.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn write_file_checked(path: impl AsRef<Path>, bytes: &[u8], verify: impl FnOnce() -> Result<(), String>) -> Result<(), String> {
    use std::io::Write;
    let path = path.as_ref();
    touch(path);
    crate::file_access::check_write(path)?;
    // A job doesn't write a document's own file, which is what `verify` is about: `jobs::start`.
    if let Some(staged) = crate::cmd::export_jobs::stage(path, bytes) {
        return verify().and(staged);
    }
    let _lock = write_lock(path);
    crate::atomic::write_atomic_with(path, |file| {
        file.write_all(bytes)?;
        verify().map_err(std::io::Error::other)
    })
    .map_err(|e| format!("{}: {e}", path.display()))
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod put_tests {
    use super::*;

    /// A file that can't be put in place after others were: the folder is as it was, whether the
    /// others replaced a file or were new, and a folder made for them is gone.
    #[test]
    fn files_are_put_in_place_together_or_not_at_all() {
        let dir = tempfile::tempdir().unwrap();
        let state = |dir: &Path| {
            let mut all: Vec<_> =
                std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().path()).map(|p| (p.clone(), std::fs::read(&p).unwrap_or_default())).collect();
            all.sort();
            all
        };
        let staged = |folder: &Path, broken: &str| -> Vec<Staged> {
            ["a", "b", "c"]
                .iter()
                .map(|name| {
                    let file = Staged::file(&folder.join(name), b"new").unwrap();
                    if let Staged::File(_, kept) = &file
                        && *name == broken
                    {
                        std::fs::remove_file(kept).unwrap();
                    }
                    file
                })
                .collect()
        };
        std::fs::write(dir.path().join("a"), b"old a").unwrap();
        std::fs::write(dir.path().join("c"), b"old c").unwrap();
        let before = state(dir.path());
        put_all(dir.path(), staged(dir.path(), "c"), Replace::Any).unwrap_err();
        assert_eq!(state(dir.path()), before);
        put_all(&dir.path().join("made/deep"), staged(&dir.path().join("made/deep"), "b"), Replace::Any).unwrap_err();
        assert_eq!(state(dir.path()), before);
        let with_folder = |broken: &str| {
            let folder = dir.path().join("made/deep");
            let files = staged(&folder, broken);
            std::iter::once(Staged::Folder(folder)).chain(files).collect()
        };
        put_all(Path::new(""), with_folder("b"), Replace::Any).unwrap_err();
        assert_eq!(state(dir.path()), before);
        put_all(Path::new(""), with_folder(""), Replace::Any).unwrap();
        assert_eq!(state(&dir.path().join("made/deep")).len(), 3);
        std::fs::remove_dir_all(dir.path().join("made")).unwrap();

        put_all(dir.path(), staged(dir.path(), ""), Replace::Any).unwrap();
        assert!(state(dir.path()).len() == 3 && state(dir.path()).iter().all(|(_, bytes)| bytes == b"new"), "nothing kept is left");
    }

    fn names(dir: &Path) -> Vec<String> {
        let mut names: Vec<_> =
            std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        names.sort();
        names
    }

    /// A write that fails is undone whether the new file was in place by then or not, and nothing
    /// kept is left either way.
    #[test]
    fn a_write_that_fails_late_is_undone_too() {
        for late in [true, false] {
            let dir = tempfile::tempdir().unwrap();
            let (first, second) = (dir.path().join("a"), dir.path().join("b"));
            std::fs::write(&first, b"old a").unwrap();
            std::fs::write(&second, b"old b").unwrap();
            let files = [&first, &second].map(|path| Staged::file(path, b"new").unwrap());
            let write = |path: &Path, staged: &Path| {
                let fails = path.ends_with("b");
                if late || !fails {
                    replace_with(path, staged)?;
                }
                if fails { Err(std::io::Error::other("the folder can't be flushed")) } else { Ok(()) }
            };
            let e = put_all_with(dir.path(), files.into(), Replace::Any, &write).unwrap_err();
            assert!(e.contains("can't be flushed"), "{e}");
            assert_eq!((std::fs::read(&first).unwrap(), std::fs::read(&second).unwrap()), (b"old a".to_vec(), b"old b".to_vec()), "late: {late}");
            assert_eq!(names(dir.path()), ["a", "b"], "late: {late}");
        }
    }

    /// Only files that were agreed to are replaced, by whatever path they were named; one that came
    /// there since stops the export and stays, also when it comes between two files.
    #[test]
    fn a_file_nobody_agreed_to_is_not_replaced() {
        let dir = tempfile::tempdir().unwrap();
        let path = |name: &str| dir.path().join(name);
        let staged = |names: &[&str]| names.iter().map(|name| Staged::file(&path(name), b"new").unwrap()).collect::<Vec<_>>();
        std::fs::write(path("a"), b"old").unwrap();
        std::fs::write(path("b"), b"theirs").unwrap();
        std::fs::create_dir(path("sub")).unwrap();
        let agreed = [dir.path().join("sub/../a")];
        put_all(dir.path(), staged(&["a", "b"]), Replace::Only(&agreed)).unwrap_err();
        assert_eq!((std::fs::read(path("a")).unwrap(), std::fs::read(path("b")).unwrap()), (b"old".to_vec(), b"theirs".to_vec()));
        put_all(dir.path(), staged(&["a"]), Replace::Only(&agreed)).unwrap();
        assert_eq!(std::fs::read(path("a")).unwrap(), b"new");

        // While `a` is written, someone else makes `c`.
        std::fs::write(path("a"), b"old").unwrap();
        let write = |to: &Path, staged: &Path| {
            std::fs::write(path("c"), b"theirs")?;
            replace_with(to, staged)
        };
        put_all_with(dir.path(), staged(&["a", "c"]), Replace::Only(&agreed), &write).unwrap_err();
        assert_eq!((std::fs::read(path("a")).unwrap(), std::fs::read(path("c")).unwrap()), (b"old".to_vec(), b"theirs".to_vec()));
        assert_eq!(names(dir.path()), ["a", "b", "c", "sub"]);
    }

    /// A link that leads nowhere is written through only when it was agreed to.
    #[cfg(unix)]
    #[test]
    fn a_link_that_leads_nowhere_is_asked_about() {
        let dir = tempfile::tempdir().unwrap();
        let (link, file) = (dir.path().join("link"), dir.path().join("file"));
        std::os::unix::fs::symlink("file", &link).unwrap();
        let staged = || vec![Staged::file(&link, b"new").unwrap()];
        put_all(dir.path(), staged(), Replace::Only(&[])).unwrap_err();
        assert!(!file.exists());
        put_all(dir.path(), staged(), Replace::Only(std::slice::from_ref(&link))).unwrap();
        assert_eq!(std::fs::read(&file).unwrap(), b"new");
    }

    /// A link and the file it leads to are one target, and so are two names of one file.
    #[cfg(unix)]
    #[test]
    fn two_names_of_one_file_are_refused() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("b"), b"old").unwrap();
        std::os::unix::fs::symlink("b", dir.path().join("a")).unwrap();
        std::fs::hard_link(dir.path().join("b"), dir.path().join("c")).unwrap();
        for two in [["a", "b"], ["b", "c"]] {
            let files = two.map(|name| Staged::file(&dir.path().join(name), b"new").unwrap());
            let e = put_all(dir.path(), files.into(), Replace::Any).unwrap_err();
            assert!(e.contains("two of the files") && e.contains("no file was written"), "{e}");
            assert_eq!(std::fs::read(dir.path().join("b")).unwrap(), b"old");
        }
    }
}

#[cfg(test)]
mod read_tests {
    use super::*;

    /// A device has no end: a whole-file read refuses it instead of reading until memory runs out.
    #[cfg(unix)]
    #[test]
    fn whole_file_reads_refuse_devices() {
        let e = read_file("/dev/zero").unwrap_err();
        assert!(e.contains("not a regular file"), "{e}");
        assert!(read("/dev/zero").is_err());
        assert!(read_to_string("/dev/zero").is_err());
        assert!(read_capped("/dev/zero", 16).is_ok_and(|b| b.len() == 17), "a capped read stops by itself");
        assert!(read_file("/dev/null/missing").is_err());
    }

    #[test]
    fn whole_file_reads_read_whole_files() {
        let dir = std::env::temp_dir().join(format!("dc-io-read-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("a.txt");
        std::fs::write(&path, "héllo").unwrap();
        assert_eq!(read_file(&path).unwrap(), "héllo".as_bytes());
        assert_eq!(read_to_string(&path).unwrap(), "héllo");
        std::fs::write(&path, [0xff, 0xfe]).unwrap();
        assert!(read_to_string(&path).unwrap_err().contains("UTF-8"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    /// A FIFO nobody writes to must not hang a read (the open used to block forever).
    #[test]
    fn fifo_without_a_writer_does_not_block() {
        let dir = std::env::temp_dir().join(format!("dc-fifo-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let fifo = dir.join("f");
        if !std::process::Command::new("mkfifo").arg(&fifo).status().is_ok_and(|s| s.success()) {
            return; // no mkfifo on this host
        }
        let (tx, rx) = std::sync::mpsc::channel();
        let p = fifo.clone();
        std::thread::spawn(move || {
            let capped = read_capped(&p, 9).map_err(|e| e.kind());
            let _ = tx.send((read_whole(&p).is_err(), capped));
        });
        let got = rx.recv_timeout(std::time::Duration::from_secs(10));
        let _ = std::fs::remove_dir_all(&dir);
        // The whole-file read refuses a FIFO. The capped read returns too: empty where a FIFO with
        // no writer reads as ended (Linux, macOS), a `WouldBlock` error where it doesn't (FreeBSD).
        // Either is fine; what it must not do is hang.
        assert!(
            matches!(&got, Ok((true, Ok(bytes))) if bytes.is_empty()) || matches!(&got, Ok((true, Err(std::io::ErrorKind::WouldBlock)))),
            "reads of a FIFO must return, empty or as a would-block error: {got:?}"
        );
    }
}
