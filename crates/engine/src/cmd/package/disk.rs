//! Every call of a package that changes the disk, one function for each. A test can make any of
//! them fail ([`faults`]) and look at what is left.

use std::io;
use std::path::Path;

use craft_atomic::{RenameRetry, retry_rename};

/// Says that a step is about to change the disk; fails when a test asked for it.
pub(super) fn step(_what: &'static str) -> io::Result<()> {
    #[cfg(test)]
    faults::step(_what)?;
    Ok(())
}

/// Makes the folder `path`, which must not be there.
pub(super) fn create_dir(path: &Path) -> io::Result<()> {
    step("create a folder")?;
    std::fs::create_dir(path)
}

/// Renames the folder `from`. A folder at `to` that holds something is an error, never replaced.
pub(super) fn rename_dir(from: &Path, to: &Path) -> io::Result<()> {
    step("rename a folder")?;
    retry_rename(RenameRetry::platform(), || std::fs::rename(from, to))
}

/// Moves the file `from` to `to`, on the same volume. Anything at `to` is an error, never replaced.
pub(super) fn move_file(from: &Path, to: &Path) -> io::Result<()> {
    step("move a file")?;
    let mut staged = tempfile::TempPath::try_from_path(from)?;
    // A file that could not be moved is still the caller's.
    staged.disable_cleanup(true);
    let Err(refused) = staged.persist_noclobber(to) else { return Ok(()) };
    // Some volumes (exFAT and network ones on macOS) can't move without replacing in one step:
    // there the name is looked up first.
    let one_step = !matches!(refused.error.kind(), io::ErrorKind::Unsupported | io::ErrorKind::PermissionDenied | io::ErrorKind::InvalidInput);
    if one_step || std::fs::symlink_metadata(to).map_or_else(|e| e.kind() != io::ErrorKind::NotFound, |_| true) {
        return Err(refused.error);
    }
    std::fs::rename(from, to)
}

/// Has what was written to `file` put on the disk.
pub(super) fn sync_file(file: &std::fs::File) -> io::Result<()> {
    step("sync a file")?;
    craft_atomic::sync_file(file)
}

/// Has the names in the folder `path` put on the disk, where the system can: Windows and some
/// network volumes keep them in their own time.
pub(super) fn sync_dir(path: &Path) -> io::Result<()> {
    step("sync a folder")?;
    #[cfg(unix)]
    if let Err(e) = std::fs::File::open(path).and_then(|folder| craft_atomic::sync_file(&folder))
        && !matches!(e.kind(), io::ErrorKind::Unsupported | io::ErrorKind::InvalidInput | io::ErrorKind::PermissionDenied)
    {
        return Err(e);
    }
    #[cfg(not(unix))]
    let _ = path;
    Ok(())
}

/// Deletes the folder `path` with everything in it, links in it but not what they lead to.
pub(super) fn remove_tree(path: &Path) -> io::Result<()> {
    step("delete a folder")?;
    std::fs::remove_dir_all(path)
}

/// Deletes the empty folder `path`.
pub(super) fn remove_empty_dir(path: &Path) -> io::Result<()> {
    step("delete an empty folder")?;
    std::fs::remove_dir(path)
}

/// The free bytes of the volume that holds `folder`; `None` when it doesn't say.
pub(super) fn free_space(folder: &Path) -> Option<u64> {
    #[cfg(test)]
    if let Some(free) = faults::free() {
        return free;
    }
    #[cfg(unix)]
    {
        let found = rustix::fs::statvfs(folder).ok()?;
        // A volume without blocks doesn't tell its size.
        (found.f_blocks > 0).then(|| found.f_bavail.saturating_mul(found.f_frsize))
    }
    #[cfg(not(unix))]
    {
        let _ = folder;
        None
    }
}

/// `f`, once more when it fails: a folder a scanner or a file manager holds for a moment.
pub(super) fn twice(mut f: impl FnMut() -> io::Result<()>) -> io::Result<()> {
    f().or_else(|_| f())
}

/// Failures a test asks for, on its own thread.
#[cfg(test)]
pub(super) mod faults {
    use std::cell::RefCell;
    use std::io;

    /// Which steps fail, counted from 0.
    #[derive(Clone, Copy, Debug, Default, PartialEq)]
    pub(in crate::cmd::package) enum Fail {
        #[default]
        None,
        /// This one.
        At(usize),
        /// This one and every one after it: a disk that went away.
        From(usize),
    }

    #[derive(Default)]
    struct State {
        fail: Fail,
        seen: Vec<&'static str>,
        /// Called before each step, for what another program does meanwhile.
        meanwhile: Option<Box<dyn FnMut(usize)>>,
    }

    thread_local!(static STATE: RefCell<State> = RefCell::default());
    thread_local!(static FREE: std::cell::Cell<Option<Option<u64>>> = const { std::cell::Cell::new(None) });

    pub(super) fn free() -> Option<Option<u64>> {
        FREE.get()
    }

    /// Runs `f` on a volume that says it has `free` bytes left, or doesn't say.
    pub(in crate::cmd::package) fn with_free<T>(free: Option<u64>, f: impl FnOnce() -> T) -> T {
        FREE.set(Some(free));
        let out = f();
        FREE.set(None);
        out
    }

    pub(super) fn step(what: &'static str) -> io::Result<()> {
        let (at, meanwhile) = STATE.with_borrow_mut(|s| {
            s.seen.push(what);
            (s.seen.len() - 1, s.meanwhile.take())
        });
        if let Some(mut f) = meanwhile {
            f(at);
            STATE.with_borrow_mut(|s| s.meanwhile = Some(f));
        }
        let fails = STATE.with_borrow(|s| match s.fail {
            Fail::None => false,
            Fail::At(n) => at == n,
            Fail::From(n) => at >= n,
        });
        if fails { Err(io::Error::other(format!("test failure: {what}"))) } else { Ok(()) }
    }

    /// Runs `f` with `fail` and returns what it did and the steps it took.
    pub(in crate::cmd::package) fn with<T>(fail: Fail, meanwhile: Option<Box<dyn FnMut(usize)>>, f: impl FnOnce() -> T) -> (T, Vec<&'static str>) {
        STATE.with_borrow_mut(|s| *s = State { fail, seen: Vec::new(), meanwhile });
        let out = f();
        let seen = STATE.with_borrow_mut(std::mem::take).seen;
        (out, seen)
    }
}
