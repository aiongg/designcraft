//! File actions (`fs = "<op>"`) and the `file` reader, confined to the scenario's output folder (`$out`).
//!
//! Every path is taken relative to the output folder when it isn't absolute, `..` is resolved by
//! name, and the folders it passes through are followed through their links: the result must lie
//! inside the output folder, or the step is refused. An action on a link itself (remove, move, the
//! `file` reader) doesn't follow its last component; one that writes through it (write, chmod, the
//! destination of copy) does, so a link inside the folder can't lead a write outside it.

#[cfg(not(unix))]
use crate::driver::NOT_SCRIPTABLE;
use serde_json::{Value, json};
use sha2::Digest;
use std::path::{Component, Path, PathBuf};

/// Most bytes of a file the reader returns as `text`.
const MAX_TEXT: u64 = 16 << 20;

/// The file operations `fs` takes.
pub const OPS: &[&str] = &["remove", "move", "copy", "mkdir", "write", "symlink", "mkfifo", "chmod"];

/// Runs file operation `op` with `p` inside `out` (absolute, links followed). Returns `{path}`,
/// the absolute path acted on (the destination for move and copy).
pub fn action(op: &str, p: &Value, out: &Path) -> Result<Value, String> {
    let s = |k: &str| p.get(k).and_then(Value::as_str).ok_or_else(|| format!("fs {op} needs `{k}` (a path)"));
    let done = |path: &Path| Ok(json!({"path": path.to_string_lossy()}));
    match op {
        "remove" => {
            let path = resolve(s("path")?, out, false)?;
            if path == out {
                return Err("fs remove: the output folder itself can't be removed".into());
            }
            let meta = std::fs::symlink_metadata(&path).map_err(|e| format!("fs remove {}: {e}", path.display()))?;
            if meta.is_dir() { std::fs::remove_dir_all(&path) } else { std::fs::remove_file(&path) }
                .map_err(|e| format!("fs remove {}: {e}", path.display()))?;
            done(&path)
        }
        "move" => {
            let from = resolve(s("from")?, out, false)?;
            let to = resolve(s("to")?, out, false)?;
            if from == out {
                return Err("fs move: the output folder itself can't be moved".into());
            }
            make_parent(&to)?;
            std::fs::rename(&from, &to).map_err(|e| format!("fs move {} → {}: {e}", from.display(), to.display()))?;
            done(&to)
        }
        "copy" => {
            let from = resolve(s("from")?, out, true)?;
            let to = resolve(s("to")?, out, true)?;
            if to.starts_with(&from) && from.is_dir() {
                return Err(format!("fs copy: {} is inside the folder it copies", to.display()));
            }
            make_parent(&to)?;
            copy(&from, &to)?;
            done(&to)
        }
        "mkdir" => {
            let path = resolve(s("path")?, out, true)?;
            std::fs::create_dir_all(&path).map_err(|e| format!("fs mkdir {}: {e}", path.display()))?;
            done(&path)
        }
        "write" => {
            let path = resolve(s("path")?, out, true)?;
            let bytes = match (p.get("text").and_then(Value::as_str), p.get("base64").and_then(Value::as_str)) {
                (Some(t), None) => t.as_bytes().to_vec(),
                (None, Some(b)) => base64(b)?,
                _ => return Err("fs write needs exactly one of `text` and `base64`".into()),
            };
            make_parent(&path)?;
            std::fs::write(&path, &bytes).map_err(|e| format!("fs write {}: {e}", path.display()))?;
            done(&path)
        }
        "symlink" => {
            let path = resolve(s("path")?, out, false)?;
            let to = s("to")?;
            // The link may lead nowhere (a dangling link) or to another link, but only to a place
            // inside the output folder.
            let parent = path.parent().unwrap_or(out);
            let target = if Path::new(to).is_absolute() { PathBuf::from(to) } else { parent.join(to) };
            let target = normalize(&target).ok_or_else(|| format!("fs symlink: `{to}` climbs above the file system's root"))?;
            if !target.starts_with(out) {
                return Err(format!("fs symlink: `{to}` leads outside the output folder {}", out.display()));
            }
            make_parent(&path)?;
            symlink(to, &path)?;
            done(&path)
        }
        "mkfifo" => {
            let path = resolve(s("path")?, out, false)?;
            make_parent(&path)?;
            mkfifo(&path)?;
            done(&path)
        }
        "chmod" => {
            let path = resolve(s("path")?, out, true)?;
            let mode = match p.get("mode") {
                Some(Value::String(m)) => {
                    u32::from_str_radix(m.trim_start_matches("0o"), 8).map_err(|_| format!("fs chmod: mode `{m}` is not octal"))?
                }
                _ => return Err("fs chmod needs `mode`, an octal string such as \"644\"".into()),
            };
            chmod(&path, mode)?;
            done(&path)
        }
        other => Err(format!("fs: unknown operation `{other}` (known: {})", OPS.join(", "))),
    }
}

/// Standard or URL-safe base64, padding and whitespace ignored; any other character is an error.
fn base64(text: &str) -> Result<Vec<u8>, String> {
    let mut out = Vec::with_capacity(text.len() * 3 / 4);
    let (mut buf, mut bits) = (0u32, 0);
    for (i, b) in text.bytes().enumerate() {
        let v = match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            b'=' | b' ' | b'\n' | b'\r' | b'\t' => continue,
            _ => return Err(format!("fs write: base64 has a stray byte {b:#04x} at {i}")),
        };
        buf = (buf << 6 | u32::from(v)) & 0xff_ffff;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((buf >> bits) as u8);
        }
    }
    Ok(out)
}

/// `file {path}`: what is at `path` (its last link not followed): `exists`, `kind` (file, dir,
/// symlink, fifo, other), `size` and `sha256` (files), `text` (a file of UTF-8 text up to 16 MiB),
/// `entries` (a folder's names, sorted), `target` (a link's text), `mode` (unix permissions, octal).
pub fn read(p: &Value, out: &Path) -> Result<Value, String> {
    let given = p.get("path").and_then(Value::as_str).ok_or("file needs params.path")?;
    let path = resolve(given, out, false)?;
    let Ok(meta) = std::fs::symlink_metadata(&path) else {
        return Ok(json!({"path": path.to_string_lossy(), "exists": false}));
    };
    let kind = if meta.is_symlink() {
        "symlink"
    } else if meta.is_dir() {
        "dir"
    } else if meta.is_file() {
        "file"
    } else if is_fifo(&meta) {
        "fifo"
    } else {
        "other"
    };
    let mut v = json!({"path": path.to_string_lossy(), "exists": true, "kind": kind, "mode": mode(&meta)});
    match kind {
        "file" => {
            let bytes = std::fs::read(&path).map_err(|e| format!("file {}: {e}", path.display()))?;
            v["size"] = json!(bytes.len());
            v["sha256"] = json!(format!("{:x}", sha2::Sha256::digest(&bytes)));
            v["text"] = if meta.len() <= MAX_TEXT { String::from_utf8(bytes).map_or(Value::Null, Value::String) } else { Value::Null };
        }
        "dir" => {
            let mut names: Vec<String> = std::fs::read_dir(&path)
                .map_err(|e| format!("file {}: {e}", path.display()))?
                .filter_map(|e| e.ok().map(|e| e.file_name().to_string_lossy().into_owned()))
                .collect();
            names.sort();
            v["entries"] = json!(names);
        }
        "symlink" => {
            v["target"] = std::fs::read_link(&path).map_or(Value::Null, |t| json!(t.to_string_lossy()));
            v["dangling"] = json!(std::fs::metadata(&path).is_err());
        }
        _ => {}
    }
    Ok(v)
}

/// `given` as an absolute path inside `out`, or why not. Relative paths are taken from `out`. The
/// folders on the way are followed through their links; the last component too when `follow`.
fn resolve(given: &str, out: &Path, follow: bool) -> Result<PathBuf, String> {
    let joined = if Path::new(given).is_absolute() { PathBuf::from(given) } else { out.join(given) };
    let plain = normalize(&joined).ok_or_else(|| format!("`{given}` climbs above the file system's root"))?;
    let (base, last) = match (follow, plain.file_name()) {
        (false, Some(name)) => (plain.parent().unwrap_or(Path::new("/")).to_path_buf(), Some(name.to_os_string())),
        _ => (plain.clone(), None),
    };
    // The nearest part of `base` that exists, with its links followed, and the names below it.
    let mut existing = base.as_path();
    let mut rest = Vec::new();
    while std::fs::symlink_metadata(existing).is_err() {
        rest.push(existing.file_name().map(|n| n.to_os_string()).unwrap_or_default());
        existing = existing.parent().ok_or_else(|| format!("`{given}`: no part of it exists"))?;
    }
    let mut real = std::fs::canonicalize(existing).map_err(|e| format!("`{given}`: {} can't be followed: {e}", existing.display()))?;
    real.extend(rest.iter().rev());
    real.extend(last);
    if real.starts_with(out) { Ok(real) } else { Err(format!("`{given}` is outside the output folder {}: refused", out.display())) }
}

/// `p` with `.` and `..` resolved by name; `None` when `..` climbs above the root.
fn normalize(p: &Path) -> Option<PathBuf> {
    let mut out = PathBuf::new();
    for c in p.components() {
        match c {
            Component::ParentDir => {
                if !out.pop() || out.as_os_str().is_empty() {
                    return None;
                }
            }
            Component::CurDir => {}
            other => out.push(other),
        }
    }
    Some(out)
}

fn make_parent(path: &Path) -> Result<(), String> {
    match path.parent() {
        Some(dir) => std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display())),
        None => Ok(()),
    }
}

/// Copies a file, or a folder with everything in it; links inside a folder are copied as links.
fn copy(from: &Path, to: &Path) -> Result<(), String> {
    let meta = std::fs::symlink_metadata(from).map_err(|e| format!("fs copy {}: {e}", from.display()))?;
    if meta.is_dir() {
        std::fs::create_dir_all(to).map_err(|e| format!("fs copy {}: {e}", to.display()))?;
        for entry in std::fs::read_dir(from).map_err(|e| format!("fs copy {}: {e}", from.display()))? {
            let entry = entry.map_err(|e| e.to_string())?;
            copy(&entry.path(), &to.join(entry.file_name()))?;
        }
        Ok(())
    } else if meta.is_symlink() {
        let target = std::fs::read_link(from).map_err(|e| format!("fs copy {}: {e}", from.display()))?;
        symlink(&target.to_string_lossy(), to)
    } else if meta.is_file() {
        std::fs::copy(from, to).map(drop).map_err(|e| format!("fs copy {} → {}: {e}", from.display(), to.display()))
    } else {
        Err(format!("fs copy: {} is neither a file, a folder nor a link", from.display()))
    }
}

#[cfg(unix)]
fn symlink(to: &str, path: &Path) -> Result<(), String> {
    std::os::unix::fs::symlink(to, path).map_err(|e| format!("fs symlink {}: {e}", path.display()))
}

#[cfg(unix)]
fn mkfifo(path: &Path) -> Result<(), String> {
    // std has no mkfifo and the workspace forbids `unsafe`: the system's tool makes it.
    let status = std::process::Command::new("mkfifo").arg(path).status().map_err(|e| format!("fs mkfifo: {e}"))?;
    if status.success() { Ok(()) } else { Err(format!("fs mkfifo {}: {status}", path.display())) }
}

#[cfg(unix)]
fn chmod(path: &Path, mode: u32) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).map_err(|e| format!("fs chmod {}: {e}", path.display()))
}

#[cfg(unix)]
fn is_fifo(meta: &std::fs::Metadata) -> bool {
    use std::os::unix::fs::FileTypeExt;
    meta.file_type().is_fifo()
}

#[cfg(unix)]
fn mode(meta: &std::fs::Metadata) -> Value {
    use std::os::unix::fs::PermissionsExt;
    json!(format!("{:o}", meta.permissions().mode() & 0o7777))
}

#[cfg(not(unix))]
fn unix_only(what: &str) -> String {
    format!("{NOT_SCRIPTABLE}: fs {what} works on unix only")
}

#[cfg(not(unix))]
fn symlink(_to: &str, _path: &Path) -> Result<(), String> {
    Err(unix_only("symlink"))
}

#[cfg(not(unix))]
fn mkfifo(_path: &Path) -> Result<(), String> {
    Err(unix_only("mkfifo"))
}

#[cfg(not(unix))]
fn chmod(_path: &Path, _mode: u32) -> Result<(), String> {
    Err(unix_only("chmod"))
}

#[cfg(not(unix))]
fn is_fifo(_meta: &std::fs::Metadata) -> bool {
    false
}

#[cfg(not(unix))]
fn mode(_meta: &std::fs::Metadata) -> Value {
    Value::Null
}
