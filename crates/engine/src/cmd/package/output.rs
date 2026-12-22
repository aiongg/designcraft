//! The files of a package on disk: every path is checked against the folder it was made for.

use std::fs::Metadata;
use std::path::{Path, PathBuf};

use std::io::Write;

use super::disk;
use crate::{EngineError, Result};

pub(super) fn path_error(path: &Path, message: impl std::fmt::Display) -> EngineError {
    EngineError::Other(format!("{}: {message}", path.display()))
}

fn is_redirect(metadata: &Metadata) -> bool {
    // Rust reports Windows name-surrogate reparse points (including directory junctions) as
    // symlinks, while leaving non-redirecting reparse metadata such as cloud placeholders alone.
    metadata.file_type().is_symlink()
}

fn ensure_real_directory(path: &Path, ancestor: bool) -> Result<()> {
    match std::fs::symlink_metadata(path) {
        Ok(metadata) => {
            if is_redirect(&metadata) {
                // An existing folder above the package may be reached through a link the user
                // set up (`/tmp` on macOS is one); the package folder itself may not.
                if ancestor && std::fs::metadata(path).is_ok_and(|m| m.is_dir()) {
                    return Ok(());
                }
                return Err(path_error(path, "refusing a redirected output directory"));
            }
            if !metadata.is_dir() {
                return Err(path_error(path, "output path is not a directory"));
            }
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            if let Some(parent) = path.parent().filter(|parent| !parent.as_os_str().is_empty())
                && parent != path
            {
                ensure_real_directory(parent, true)?;
            }
            if let Err(e) = disk::create_dir(path)
                && e.kind() != std::io::ErrorKind::AlreadyExists
            {
                return Err(path_error(path, e));
            }
            let metadata = std::fs::symlink_metadata(path).map_err(|e| path_error(path, e))?;
            if is_redirect(&metadata) || !metadata.is_dir() {
                return Err(path_error(path, "output directory was redirected while it was being created"));
            }
        }
        Err(e) => return Err(path_error(path, e)),
    }
    Ok(())
}

/// A selected output directory and its resolved identity. Every package path is checked against
/// it before use. Outputs are staged in the same directory and atomically persisted over an
/// existing regular file, preserving overwrite behavior without following file links.
pub(super) struct OutputRoot {
    path: PathBuf,
    canonical: PathBuf,
    /// Each file is on the disk before it gets its name.
    durable: bool,
}

impl OutputRoot {
    pub(super) fn new(path: PathBuf) -> Result<Self> {
        // Before anything is created: the folder must be inside the automation write root.
        crate::file_access::check_write(&path).map_err(EngineError::Other)?;
        ensure_real_directory(&path, false)?;
        let canonical = std::fs::canonicalize(&path).map_err(|e| path_error(&path, e))?;
        Ok(Self { path, canonical, durable: false })
    }

    /// Has every file put on the disk as it is written, for a package whose place holds something
    /// that is deleted after it.
    pub(super) fn durable(self, durable: bool) -> Self {
        Self { durable, ..self }
    }

    pub(super) fn validate_directory(&self, path: &Path) -> Result<()> {
        if !path.starts_with(&self.path) {
            return Err(path_error(path, "output path is outside the selected directory"));
        }
        ensure_real_directory(path, false)?;
        let canonical = std::fs::canonicalize(path).map_err(|e| path_error(path, e))?;
        if !canonical.starts_with(&self.canonical) {
            return Err(path_error(path, "output directory resolves outside the selected directory"));
        }
        Ok(())
    }

    pub(super) fn child(&self, name: &str) -> Result<PathBuf> {
        let path = self.path.join(name);
        if path.parent() != Some(self.path.as_path()) {
            return Err(path_error(&path, "invalid output directory name"));
        }
        Ok(path)
    }

    fn validate_file_entry(&self, path: &Path) -> Result<bool> {
        let parent = path.parent().ok_or_else(|| path_error(path, "output file has no parent directory"))?;
        self.validate_directory(parent)?;
        if !path.starts_with(&self.path) {
            return Err(path_error(path, "output file is outside the selected directory"));
        }
        match std::fs::symlink_metadata(path) {
            Ok(metadata) => {
                if is_redirect(&metadata) {
                    return Err(path_error(path, "refusing to replace a redirected output file"));
                }
                if !metadata.is_file() {
                    return Err(path_error(path, "output path is not a regular file"));
                }
                Ok(true)
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
            Err(e) => Err(path_error(path, e)),
        }
    }

    fn temporary_file(&self, path: &Path, permissions: Option<std::fs::Permissions>) -> Result<tempfile::NamedTempFile> {
        let parent = path.parent().ok_or_else(|| path_error(path, "output file has no parent directory"))?;
        self.validate_directory(parent)?;
        let mut builder = tempfile::Builder::new();
        builder.prefix(".designcraft-package-").suffix(".tmp");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;

            // Like fs::write for a new output: request 0666 and let the process umask decide the
            // effective mode (0644 with the usual 022, 0664 with 002).
            builder.permissions(std::fs::Permissions::from_mode(0o666)); // NOSONAR
        }
        disk::step("create a file").map_err(|e| path_error(path, e))?;
        let file = builder.tempfile_in(parent).map_err(|e| path_error(path, e))?;
        #[cfg(unix)]
        if let Some(permissions) = permissions {
            // Overwrites retain their prior mode; copied fonts retain their source mode.
            file.as_file().set_permissions(permissions).map_err(|e| path_error(path, e))?;
        }
        #[cfg(not(unix))]
        // The replacement inherits its directory's ACL. Rust's portable permission API cannot
        // reproduce a destination file's Windows DACL without platform-specific code.
        let _ = permissions;
        Ok(file)
    }

    pub(super) fn write(&self, path: &Path, bytes: &[u8]) -> Result<()> {
        let existed = self.validate_file_entry(path)?;
        let permissions = if existed { Some(std::fs::symlink_metadata(path).map_err(|e| path_error(path, e))?.permissions()) } else { None };
        let file = self.temporary_file(path, permissions)?;
        self.persist(file, bytes, path)
    }

    /// Fills `file` with `bytes` and gives it its name.
    fn persist(&self, mut file: tempfile::NamedTempFile, bytes: &[u8], path: &Path) -> Result<()> {
        disk::step("write a file").and_then(|()| file.write_all(bytes)).map_err(|e| path_error(path, e))?;
        if self.durable {
            disk::sync_file(file.as_file()).map_err(|e| path_error(path, e))?;
        }
        // Recheck immediately before replacement. If a name is raced after this check,
        // persist replaces that directory entry rather than following it.
        self.validate_file_entry(path)?;
        disk::step("name a file").map_err(|e| path_error(path, e))?;
        file.persist(path).map_err(|e| path_error(path, e.error))?;
        Ok(())
    }

    /// Write `bytes`, the contents of the file `from` as they were loaded, to `to` with the
    /// permissions of `from`. The file isn't opened again: what is at its path now may be
    /// something else (a link put there since), and the package must hold what the document used.
    pub(super) fn copy(&self, from: &Path, bytes: &[u8], to: &Path) -> Result<()> {
        if self.validate_file_entry(to)?
            && std::fs::canonicalize(to).is_ok_and(|target| std::fs::canonicalize(from).is_ok_and(|source| source == target))
        {
            // The destination is the font's own file: nothing to write while it still holds what
            // was loaded. Overwriting it with the loaded bytes would undo a change made since, and
            // leaving it would package that change instead of the font the document used.
            if same_contents(to, bytes) {
                return Ok(());
            }
            return Err(path_error(to, "the font file changed on disk after it was loaded, and this is that file; package to another folder"));
        }
        // What was loaded is copied even when its file has gone since.
        let permissions = std::fs::metadata(from).ok().map(|m| m.permissions());
        let file = self.temporary_file(to, permissions)?;
        self.persist(file, bytes, to)
    }
}

/// Whether the file at `path` holds exactly `bytes` (read only as far as they go).
fn same_contents(path: &Path, bytes: &[u8]) -> bool {
    use std::io::Read;
    let Ok(mut file) = std::fs::File::open(path) else { return false };
    if file.metadata().map_or(true, |m| m.len() != bytes.len() as u64) {
        return false;
    }
    // Fixed-size chunks: no second font-sized buffer.
    let mut chunk = [0u8; 64 * 1024];
    for expected in bytes.chunks(chunk.len()) {
        let got = &mut chunk[..expected.len()];
        if file.read_exact(got).is_err() || got != expected {
            return false;
        }
    }
    // A file that grew since the length check is not the same.
    let mut extra = [0u8; 1];
    matches!(file.read(&mut extra), Ok(0))
}
