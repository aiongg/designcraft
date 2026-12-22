//! File names of an export that writes several files: one rule for PDF, image and book exports.

use std::collections::{HashMap, HashSet};
use std::path::Path;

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
/// With `pad_pages`, page names made of digits are padded to the widest of them. Characters file
/// systems refuse become `-` and control characters go away; names that are still equal, whatever
/// their case, get `-2`, `-3`.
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
    let extension = file.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();

    let mut distinct = Distinct::default();
    files
        .iter()
        .enumerate()
        .map(|(at, parts)| {
            let base = format!("{stem}{}", clean(&expand(&pattern, parts, at + 1, count_width, page_width)));
            let name = distinct.name(base);
            file.with_file_name(format!("{name}{extension}")).to_string_lossy().into_owned()
        })
        .collect()
}

/// The file in `folder` for each of `names`, with `extension`, under the rules of [`file_names`]:
/// no character a file system refuses, and no two files of one name.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn files_in(folder: &Path, names: &[String], extension: &str) -> Vec<std::path::PathBuf> {
    let mut distinct = Distinct::default();
    names
        .iter()
        .map(|name| match clean(name) {
            name if name.is_empty() => "export".to_owned(),
            name => name,
        })
        .map(|name| folder.join(format!("{}.{extension}", distinct.name(name))))
        .collect()
}

/// Gives names that are equal, whatever their case, a number: `-2`, `-3`.
#[derive(Default)]
struct Distinct {
    used: HashSet<String>,
    next: HashMap<String, usize>,
}

impl Distinct {
    fn name(&mut self, base: String) -> String {
        let mut name = base.clone();
        while !self.used.insert(name.to_lowercase()) {
            let n = self.next.entry(base.to_lowercase()).or_insert(1);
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
            out.push('^');
            token.strip_prefix('^').unwrap_or_default()
        };
    }
    out.push_str(rest);
    out
}

/// `name` without what a file name can't hold on one of the systems files are shared between.
fn clean(name: &str) -> String {
    name.chars()
        .filter(|c| !c.is_control())
        .map(|c| if matches!(c, '"' | '\\' | '/' | ':' | '*' | '?' | '<' | '>' | '|') { '-' } else { c })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::{NameParts, file_names};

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
        // A page's name is text: no folders, and no tokens of its own.
        assert_eq!(names("-^P", &["../x\u{7}", "^#"], false), ["Report-..-x.pdf", "Report-^#.pdf"]);
    }
}
