//! File names of an export that writes several files: one rule for PDF, image and book exports.

use std::collections::{HashMap, HashSet};
use std::path::Path;

use unicode_normalization::UnicodeNormalization as _;

/// What the tokens of a suffix pattern stand for in one file's name.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NameParts {
    /// `^P`: the page as the page box names it (`3`, `iv`, `App:2`), or a spread's pages (`2-3`).
    pub page: String,
    /// `^S`: the size of the exported area with its unit (`210x297mm`).
    pub size: String,
}

/// The paths of the files an export writes beside `path`, one per entry of `files`, in order.
///
/// A name is the stem of `path`, then `pattern` with `^P` (page), `^#` (the file's number, padded
/// to the width of the file count) and `^S` (size) filled in, then the extension of `path`. A
/// single file keeps `path` as it is. A pattern without a token gets `-^#`, so the names differ.
/// With `pad_pages`, page names made of digits are padded to the widest of them. What a file name
/// can't be on one of the systems files are shared between is changed ([`file_name`]); names that
/// one of them takes for the same ([`same_name`]) get `-2`, `-3`.
pub fn file_names(path: &str, pattern: &str, files: &[NameParts], pad_pages: bool) -> Vec<String> {
    if files.len() <= 1 {
        return files.iter().map(|_| path.to_owned()).collect();
    }
    let pattern = match ["^P", "^#", "^S"].iter().any(|token| pattern.contains(token)) {
        true => pattern.to_owned(),
        false => format!("{pattern}-^#"),
    };
    let count_width = files.len().to_string().len();
    let page_width = if pad_pages { files.iter().map(|f| f.page.as_str()).filter(|p| is_number(p)).map(str::len).max().unwrap_or(0) } else { 0 };

    // The host's path rules: a backslash is a file name character on Unix and a separator on
    // Windows, and a dot in a folder name is no extension.
    let file = Path::new(path);
    let stem = match clean(&file.file_stem().unwrap_or_default().to_string_lossy()) {
        stem if stem.is_empty() => "export".to_owned(),
        stem => stem,
    };
    let extension = match file.extension().map(|e| clean(&e.to_string_lossy())) {
        Some(e) if !e.trim_end_matches(ENDINGS).is_empty() => format!(".{}", e.trim_end_matches(ENDINGS)),
        _ => String::new(),
    };

    let mut distinct = Distinct::default();
    files
        .iter()
        .enumerate()
        .map(|(at, parts)| {
            let base = format!("{stem}{}", expand(&pattern, parts, at + 1, count_width, page_width));
            let name = distinct.name(file_name(&base));
            file.with_file_name(format!("{name}{extension}")).to_string_lossy().into_owned()
        })
        .collect()
}

/// The file in `folder` for each of `names`, with `extension`, under the rules of [`file_names`]
/// and [`check_lengths`].
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn files_in(folder: &Path, names: &[String], extension: &str) -> Result<Vec<std::path::PathBuf>, String> {
    let mut distinct = Distinct::default();
    let files: Vec<_> = names.iter().map(|name| folder.join(format!("{}.{extension}", distinct.name(file_name(name))))).collect();
    check_lengths(&files)?;
    Ok(files)
}

/// The longest file name common file systems take: in UTF-16 units on Windows, in bytes elsewhere.
const MAX_NAME: usize = 255;

/// Refuses a file whose name is too long to be written: before the work of making it.
pub(crate) fn check_lengths(files: &[impl AsRef<Path>]) -> Result<(), String> {
    for file in files {
        let name = file.as_ref().file_name().unwrap_or_default().to_string_lossy();
        let (length, unit) = if cfg!(windows) { (name.encode_utf16().count(), "UTF-16 units") } else { (name.len(), "bytes") };
        if length > MAX_NAME {
            let start: String = name.chars().take(40).collect();
            return Err(format!("the file name \"{start}…\" is too long: it can have {MAX_NAME} {unit} and has {length}"));
        }
    }
    Ok(())
}

/// What file systems take for the same name has the same text here: they ignore case, and whether
/// an accented letter is one character or a letter and its accent.
fn same_name(name: &str) -> String {
    caseless::default_case_fold_str(&name.nfd().collect::<String>()).nfd().collect()
}

/// Gives names that are the same ([`same_name`]) a number: `-2`, `-3`.
#[derive(Default)]
struct Distinct {
    used: HashSet<String>,
    next: HashMap<String, usize>,
}

impl Distinct {
    fn name(&mut self, base: String) -> String {
        let mut name = base.clone();
        while !self.used.insert(same_name(&name)) {
            let n = self.next.entry(same_name(&base)).or_insert(1);
            *n += 1;
            name = format!("{base}-{n}");
        }
        name
    }
}

fn is_number(page: &str) -> bool {
    !page.is_empty() && page.bytes().all(|b| b.is_ascii_digit())
}

/// `pattern` with its tokens filled in, in one pass: a caret in a page's name is no token.
fn expand(pattern: &str, parts: &NameParts, number: usize, count_width: usize, page_width: usize) -> String {
    let mut out = String::new();
    let mut rest = pattern;
    while let Some(at) = rest.find('^') {
        let (before, token) = rest.split_at(at);
        out.push_str(before);
        rest = if let Some(after) = token.strip_prefix("^P") {
            if is_number(&parts.page) {
                out.push_str(&format!("{:0>page_width$}", parts.page));
            } else {
                out.push_str(&parts.page);
            }
            after
        } else if let Some(after) = token.strip_prefix("^#") {
            out.push_str(&format!("{number:0count_width$}"));
            after
        } else if let Some(after) = token.strip_prefix("^S") {
            out.push_str(&parts.size);
            after
        } else {
            // Doubled, a caret stands for itself; alone before anything else, it does too.
            out.push('^');
            let after = &token[1..];
            after.strip_prefix('^').unwrap_or(after)
        };
    }
    out.push_str(rest);
    out
}

/// What Windows drops from the end of a name, which would make it another file's.
const ENDINGS: [char; 2] = ['.', ' '];

/// `name`, to be followed by an extension, as a file name every system takes: only characters all
/// of them allow, no dot or space at the end, and not the name of a Windows device (`CON`, `COM1`),
/// which it is whatever follows its first dot.
pub fn file_name(name: &str) -> String {
    let name = clean(name);
    let name = name.trim_end_matches(ENDINGS);
    if name.is_empty() {
        "export".to_owned()
    } else if crate::cmd::package::is_reserved_windows_name(name) {
        format!("_{name}")
    } else {
        name.to_owned()
    }
}

/// `name` without the characters one of the systems files are shared between refuses.
fn clean(name: &str) -> String {
    name.chars()
        .filter(|c| !c.is_control())
        .map(|c| if matches!(c, '"' | '\\' | '/' | ':' | '*' | '?' | '<' | '>' | '|') { '-' } else { c })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::{NameParts, check_lengths, file_names, files_in};
    use std::path::Path;

    fn names(pattern: &str, pages: &[&str], pad: bool) -> Vec<String> {
        let files: Vec<NameParts> = pages.iter().map(|p| NameParts { page: (*p).to_owned(), size: "210x297mm".to_owned() }).collect();
        let dir = std::path::Path::new("out.d");
        file_names(&dir.join("Report.pdf").to_string_lossy(), pattern, &files, pad)
            .iter()
            .map(|p| {
                let p = std::path::Path::new(p);
                assert_eq!(p.parent(), Some(dir), "a page's name never leaves the chosen folder: {p:?}");
                p.file_name().unwrap().to_string_lossy().into_owned()
            })
            .collect()
    }

    #[test]
    fn names_follow_the_pattern_and_stay_distinct() {
        assert_eq!(names("_^P", &["7"], true), ["Report.pdf"], "one file keeps its name");
        assert_eq!(names("_^P", &["9", "10", "iv"], true), ["Report_09.pdf", "Report_10.pdf", "Report_iv.pdf"]);
        assert_eq!(names("-^P", &["9", "10"], false), ["Report-9.pdf", "Report-10.pdf"]);
        assert_eq!(names("-draft", &["1", "2"], false), ["Report-draft-1.pdf", "Report-draft-2.pdf"], "no token: numbered");
        // Equal names, names equal but for case, and a page already named as the clash would be.
        assert_eq!(names("-^P", &["a", "A", "a", "a-2"], false), ["Report-a.pdf", "Report-A-2.pdf", "Report-a-3.pdf", "Report-a-2-2.pdf"]);
        assert_eq!(names("-^S", &["1", "2"], false), ["Report-210x297mm.pdf", "Report-210x297mm-2.pdf"]);
        assert_eq!(names("-^^S^x^P", &["1", "2"], false), ["Report-^S^x1.pdf", "Report-^S^x2.pdf"], "a doubled caret is text");
        // A page's name is text: no folders, and no tokens of its own.
        assert_eq!(names("-^P", &["../x\u{7}", "^#"], false), ["Report-..-x.pdf", "Report-^#.pdf"]);
    }

    /// Two names one file system takes for one file never go to two pages: the second would
    /// replace the first.
    #[test]
    fn names_a_file_system_takes_for_the_same_are_told_apart() {
        for [a, b] in
            [["\u{e9}", "e\u{301}"], ["\u{c9}", "e\u{301}"], ["ΟΣ", "ος"], ["STRASSE", "straße"], ["a", "a."], ["a", "a ."], ["\u{212a}", "k"]]
        {
            let out = names("-^P", &[a, b], false);
            assert!(!out[0].ends_with("-2.pdf") && out[1].ends_with("-2.pdf"), "{a:?} / {b:?}: {out:?}");
        }
    }

    /// The name is the chosen one with the page before its extension, whatever the path looks like.
    #[test]
    fn a_path_without_an_extension_or_a_stem_still_gives_names() {
        let two = |path: &str| {
            let files = ["1", "2"].map(|p| NameParts { page: p.to_owned(), ..Default::default() });
            file_names(path, "-^P", &files, false).remove(1)
        };
        assert_eq!(two("out"), "out-2");
        assert_eq!(two("dir.v2/out"), Path::new("dir.v2").join("out-2").to_string_lossy());
        assert_eq!(two("dir/.png"), Path::new("dir").join(".png-2").to_string_lossy(), "only an extension: it is the stem");
        assert_eq!(two("out.png."), "out.png-2", "no dot at the end");
        #[cfg(unix)]
        assert_eq!(two("weird\\.png"), "weird--2.png", "a backslash is a character of the name on Unix, and none that is shared");
    }

    /// Book exports name their files by the documents: no device names, no endings Windows drops,
    /// and a name no file system takes is refused.
    #[test]
    #[cfg(not(target_arch = "wasm32"))]
    fn files_named_by_documents_can_be_written_everywhere() {
        let dir = Path::new("out");
        let named = |names: &[&str]| files_in(dir, &names.iter().map(|n| (*n).to_owned()).collect::<Vec<_>>(), "idml");
        let files = named(&["nul", "Com1.draft", "COM10", "Part 1. ", "...", "a:b"]).unwrap();
        let files: Vec<_> = files.iter().map(|f| f.file_name().unwrap().to_string_lossy().into_owned()).collect();
        assert_eq!(files, ["_nul.idml", "_Com1.draft.idml", "COM10.idml", "Part 1.idml", "export.idml", "a-b.idml"]);
        // With ".idml". An é is two bytes and one UTF-16 unit.
        let longest = if cfg!(windows) { 250 } else { 125 };
        assert!(named(&[&"é".repeat(longest)]).is_ok());
        assert!(named(&[&"é".repeat(longest + 1)]).unwrap_err().contains("too long"));
        assert!(check_lengths(&[Path::new(&"d".repeat(300)).join("a.idml")]).is_ok(), "the folder is not part of the name");
    }
}
