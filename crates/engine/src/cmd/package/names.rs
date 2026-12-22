//! The names of the files in a package, portable to every platform.

use std::collections::HashMap;

use designcraft_doc::AssetId;

const MAX_OUTPUT_COMPONENT_BYTES: usize = 200;

pub(super) fn is_reserved_windows_name(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or(name).trim_end_matches([' ', '.']);
    ["con", "prn", "aux", "nul"].into_iter().any(|reserved| caseless::compatibility_caseless_match_str(stem, reserved))
        || (1..=9).any(|n| {
            caseless::compatibility_caseless_match_str(stem, &format!("com{n}"))
                || caseless::compatibility_caseless_match_str(stem, &format!("lpt{n}"))
        })
}

pub(super) fn portable_names_equal(a: &str, b: &str) -> bool {
    caseless::canonical_caseless_match_str(a, b)
}

/// A portable single path component made from document metadata.
pub(in crate::cmd) fn safe_component(name: &str, fallback: &str) -> String {
    let leaf = name.rsplit(['/', '\\']).find(|part| !part.is_empty()).unwrap_or("");
    let mut safe = String::new();
    for ch in leaf.trim().chars() {
        let replacement = ch.is_control() || matches!(ch, '<' | '>' | ':' | '"' | '|' | '?' | '*' | '/' | '\\');
        let ch = if replacement { '_' } else { ch };
        if safe.len() + ch.len_utf8() > MAX_OUTPUT_COMPONENT_BYTES {
            break;
        }
        safe.push(ch);
    }
    safe.truncate(safe.trim_end_matches([' ', '.']).len());
    if safe.is_empty() || safe == "." || safe == ".." {
        safe = fallback.to_string();
    }
    if is_reserved_windows_name(&safe) {
        safe.insert(0, '_');
    }
    safe
}

/// [`safe_component`] of a file name: one that is too long keeps its extension.
pub(super) fn safe_file_name(name: &str, fallback: &str) -> String {
    let safe = safe_component(name, fallback);
    let ext = std::path::Path::new(name.trim()).extension().and_then(|e| e.to_str()).filter(|e| e.len() <= 16);
    let Some(ext) = ext.map(|e| safe_component(e, "")).filter(|e| !e.is_empty()) else { return safe };
    let ext = format!(".{ext}");
    if safe.ends_with(&ext) {
        return safe;
    }
    let mut end = safe.len().min(MAX_OUTPUT_COMPONENT_BYTES - ext.len());
    while !safe.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}{ext}", &safe[..end])
}

/// A portable single path component made from a name someone typed: a separator in it is a
/// character like the others, where the name of a file is what follows the last one.
pub(super) fn typed_component(name: &str, fallback: &str) -> String {
    safe_component(&name.replace(['/', '\\'], "_"), fallback)
}

/// A file name for asset `a` in a Links folder, unique among `taken`.
pub(super) fn link_name(name: &str, id: AssetId, taken: &mut Taken) -> String {
    let fallback = format!("asset-{}", id.0);
    unique_name(safe_file_name(name, &fallback), taken)
}

/// The names given out so far, and the next number to try for each base name (so a thousand
/// `logo.png` don't try `logo 2.png` a thousand times each).
#[derive(Default)]
pub(super) struct Taken {
    names: Vec<String>,
    next: HashMap<String, usize>,
}

/// `base`, or `base` numbered ("logo 2.png"), unique under portable Unicode normalization and
/// case-insensitive comparison.
pub(super) fn unique_name(base: String, taken: &mut Taken) -> String {
    let (stem, ext) = match base.rsplit_once('.') {
        Some((s, e)) => (s.to_string(), format!(".{e}")),
        None => (base.clone(), String::new()),
    };
    let mut n = base.clone();
    let mut k = taken.next.get(&base).copied().unwrap_or(2);
    while taken.names.iter().any(|t| portable_names_equal(t, &n)) {
        n = format!("{stem} {k}{ext}");
        k += 1;
    }
    taken.next.insert(base, k);
    taken.names.push(n.clone());
    n
}

/// `base`, or `base` numbered ("Chapter 2"), such that no document of the package has it
/// (`documents`: the document file names given out).
pub(super) fn unique_base(base: &str, documents: &mut Taken) -> String {
    let file = unique_name(format!("{base}.designcraft"), documents);
    file.strip_suffix(".designcraft").map_or_else(|| base.to_string(), str::to_string)
}

/// The report's file name: `name` as typed, with one `.txt`.
pub(super) fn report_name(name: &str) -> String {
    let name = name.trim();
    let stem = name.len().checked_sub(4).filter(|at| name.get(*at..).is_some_and(|ext| ext.eq_ignore_ascii_case(".txt"))).map_or(name, |at| &name[..at]);
    format!("{}.txt", typed_component(stem, "Instructions"))
}

/// `name` with a font extension when it has none: font services name their files as they like,
/// and a package's `Document Fonts` load only .ttf, .otf, .ttc and .otc files. The extension
/// comes from the file's first four bytes; a leading dot (a hidden file) is dropped.
pub(super) fn font_file_name(name: String, data: &[u8]) -> String {
    let ext = name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase());
    if matches!(ext.as_deref(), Some("ttf" | "otf" | "ttc" | "otc")) {
        return name;
    }
    let add = match data.get(..4) {
        Some(b"OTTO") => "otf",
        Some(b"ttcf") => "ttc",
        Some([0, 1, 0, 0] | b"true") => "ttf",
        _ => return name,
    };
    let stem = name.trim_start_matches('.');
    format!("{}.{add}", if stem.is_empty() { "font" } else { stem })
}
