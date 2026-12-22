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

/// A file name for asset `a` in a Links folder, unique among `taken`.
pub(super) fn link_name(name: &str, id: AssetId, taken: &mut Taken) -> String {
    let fallback = format!("asset-{}", id.0);
    unique_name(safe_component(name, &fallback), taken)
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
