//! Each scenario's own folder: `$out` is `<out>/<id>` while it runs, so no scenario sees or
//! changes another's files, whatever runs beside it or before it. Its screenshots and dumps move
//! to `<out>/shots` and `<out>/dumps` afterwards, where the report links them; everything else
//! it wrote stays in its folder.

use std::path::{Path, PathBuf};

/// Folders under a scenario's `$out` that move up to the run's folder.
const SHARED: [&str; 2] = ["shots", "dumps"];

/// The folder of scenario `id` under `out`, emptied of an earlier run's files.
pub fn prepare(out: &Path, id: &str) -> Result<PathBuf, String> {
    let dir = out.join(id);
    if dir.exists() {
        std::fs::remove_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    std::fs::create_dir_all(dir.join("shots")).map_err(|e| format!("{}: {e}", dir.display()))?;
    Ok(dir)
}

/// Moves the scenario's screenshots and dumps from its folder `dir` to `out`. Their names start
/// with the scenario's id, so they never meet another scenario's.
pub fn collect(dir: &Path, out: &Path) -> Result<(), String> {
    for name in SHARED {
        let from = dir.join(name);
        let Ok(entries) = std::fs::read_dir(&from) else { continue };
        let to = out.join(name);
        std::fs::create_dir_all(&to).map_err(|e| format!("{}: {e}", to.display()))?;
        for entry in entries.flatten() {
            let dst = to.join(entry.file_name());
            std::fs::rename(entry.path(), &dst).map_err(|e| format!("{}: {e}", dst.display()))?;
        }
        // Left only when the scenario put something else there.
        let _ = std::fs::remove_dir(&from);
    }
    // A scenario that wrote nothing (one not scriptable) leaves no folder.
    let _ = std::fs::remove_dir(dir);
    Ok(())
}
