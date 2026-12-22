//! The pages of a placed file as they are typed: `2`, `1, 3-7` or `all`.

/// Most pages placed at once: what the place cursor holds.
pub(crate) const MAX_PAGES: usize = 1000;

/// Why a list of pages can't be used.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PageListError {
    Empty,
    /// Nothing beside a comma.
    EmptyPart,
    /// The part that is no number and no range.
    NotANumber(String),
    NoSuchPage { page: String, count: usize },
    Backwards(String),
    /// More than [`MAX_PAGES`] pages: how many.
    TooMany(u64),
}

impl PageListError {
    /// What to tell the person, in English with `{placeholders}`, and what they stand for. A file with `artboards` has
    /// those instead of pages.
    pub fn text(&self, artboards: bool) -> (&'static str, Vec<(&'static str, String)>) {
        match (self, artboards) {
            (Self::Empty, false) => ("Enter page numbers, such as 1, 3-7.", Vec::new()),
            (Self::Empty, true) => ("Enter artboard numbers, such as 1, 3-7.", Vec::new()),
            (Self::EmptyPart, false) => ("Enter a page number on each side of a comma.", Vec::new()),
            (Self::EmptyPart, true) => ("Enter an artboard number on each side of a comma.", Vec::new()),
            (Self::NotANumber(text), false) => ("\"{text}\" is not a page number.", vec![("text", text.clone())]),
            (Self::NotANumber(text), true) => ("\"{text}\" is not an artboard number.", vec![("text", text.clone())]),
            (Self::NoSuchPage { page, count }, _) => {
                let text = match (artboards, count) {
                    (false, 1) => "Page {page} does not exist; the file has 1 page.",
                    (false, _) => "Page {page} does not exist; the file has {count} pages.",
                    (true, 1) => "Artboard {page} does not exist; the file has 1 artboard.",
                    (true, _) => "Artboard {page} does not exist; the file has {count} artboards.",
                };
                (text, vec![("page", page.clone()), ("count", count.to_string())])
            }
            (Self::Backwards(range), _) => ("{range} runs backwards.", vec![("range", range.clone())]),
            (Self::TooMany(n), false) => ("A range of {n} pages is too many; place at most 1000 at a time.", vec![("n", n.to_string())]),
            (Self::TooMany(n), true) => ("A range of {n} artboards is too many; place at most 1000 at a time.", vec![("n", n.to_string())]),
        }
    }

    /// [`Self::text`] filled in, in English.
    pub fn message(&self, artboards: bool) -> String {
        let (text, values) = self.text(artboards);
        values.into_iter().fold(text.to_string(), |text, (key, value)| text.replace(&format!("{{{key}}}"), &value))
    }
}

/// The pages `text` lists, from 0, of a file of `count` pages: numbers and ranges (`3-7`, also with an en dash)
/// separated by commas, in the order given and as often as given, or `all`. Spaces don't
/// matter, except inside a number, which they break.
///
/// Every part is checked before the pages are counted, and they are counted before the list is made: a range of a
/// million pages costs nothing.
pub fn parse_page_list(text: &str, count: usize) -> Result<Vec<u32>, PageListError> {
    let text = text.trim();
    if text.is_empty() {
        return Err(PageListError::Empty);
    }
    let ranges = if text.eq_ignore_ascii_case("all") {
        vec![(page_number("1", count)?, page_number(&count.to_string(), count)?)]
    } else {
        text.split(',').map(|part| page_range(part.trim(), count)).collect::<Result<Vec<_>, _>>()?
    };
    let total = ranges.iter().fold(0u64, |n, (first, last)| n.saturating_add(u64::from(last.saturating_sub(*first))).saturating_add(1));
    if total > MAX_PAGES as u64 {
        return Err(PageListError::TooMany(total));
    }
    Ok(ranges.into_iter().flat_map(|(first, last)| first..=last).collect())
}

/// The first and last page, from 0, of one part of a list.
fn page_range(part: &str, count: usize) -> Result<(u32, u32), PageListError> {
    if part.is_empty() {
        return Err(PageListError::EmptyPart);
    }
    let Some((first, last)) = part.split_once(['-', '–']) else {
        let page = page_number(part, count)?;
        return Ok((page, page));
    };
    let (first, last) = (first.trim_end(), last.trim_start());
    if !is_number(first) || !is_number(last) {
        return Err(PageListError::NotANumber(shorten(part)));
    }
    let (from, to) = (page_number(first, count)?, page_number(last, count)?);
    if from > to { Err(PageListError::Backwards(format!("{first}-{last}"))) } else { Ok((from, to)) }
}

fn is_number(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit())
}

/// The page `text` names, from 0.
fn page_number(text: &str, count: usize) -> Result<u32, PageListError> {
    if !is_number(text) {
        return Err(PageListError::NotANumber(shorten(text)));
    }
    // "0" and "01" name no page, and neither does a number too long to read.
    let index = if text.starts_with('0') { None } else { text.parse::<usize>().ok().filter(|n| *n <= count) };
    index
        .and_then(|n| n.checked_sub(1))
        .and_then(|n| u32::try_from(n).ok())
        .ok_or_else(|| PageListError::NoSuchPage { page: shorten(text), count })
}

/// `text` as a message quotes it.
fn shorten(text: &str) -> String {
    const LONGEST: usize = 24;
    match text.char_indices().nth(LONGEST) {
        Some((end, _)) => format!("{}…", text.get(..end).unwrap_or_default()),
        None => text.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What a list of a file of `count` pages means, read another way: each part as a row of numbers and dashes.
    fn model(text: &str, count: usize) -> Option<Vec<u32>> {
        let mut pages = Vec::new();
        for part in text.split(',') {
            let mut tokens: Vec<String> = Vec::new();
            let mut joined = false;
            for c in part.chars() {
                match c {
                    ' ' => joined = false,
                    '-' | '–' => {
                        tokens.push("-".into());
                        joined = false;
                    }
                    digit => {
                        match tokens.last_mut().filter(|_| joined) {
                            Some(number) => number.push(digit),
                            None => tokens.push(digit.to_string()),
                        }
                        joined = true;
                    }
                }
            }
            let page = |token: &String| (1..=count).find(|n| n.to_string() == *token);
            let (from, to) = match tokens.as_slice() {
                [one] => (page(one)?, page(one)?),
                [from, dash, to] if dash == "-" => (page(from)?, page(to)?),
                _ => return None,
            };
            if from > to {
                return None;
            }
            pages.extend((from..=to).map(|n| n as u32 - 1));
        }
        Some(pages)
    }

    #[test]
    fn every_short_list_reads_as_the_model_does() {
        const LETTERS: [char; 8] = ['0', '1', '2', '3', ',', '-', ' ', '–'];
        let mut texts = vec![String::new()];
        for _ in 0..5 {
            texts = texts.iter().flat_map(|text| LETTERS.map(|c| format!("{text}{c}"))).collect();
            for text in &texts {
                for count in [1, 3, 12] {
                    assert_eq!(parse_page_list(text, count).ok(), model(text, count), "{text:?} of {count}");
                }
            }
        }
    }

    #[test]
    fn a_list_keeps_its_order_and_a_refusal_says_what_is_wrong() {
        let read = |text: &str, count| parse_page_list(text, count).map_err(|e| e.message(false));
        assert_eq!(read(" 3, 1 – 2,1", 3), Ok(vec![2, 0, 1, 0]));
        assert_eq!(read("All", 3), Ok(vec![0, 1, 2]));
        assert_eq!(read("1-1000", 2000).map(|pages| pages.len()), Ok(1000));
        for (text, count, reason) in [
            ("4", 3, "Page 4 does not exist; the file has 3 pages."),
            ("2", 1, "Page 2 does not exist; the file has 1 page."),
            // The page the file lacks, not how many were asked for.
            ("2-1000000", 3, "Page 1000000 does not exist; the file has 3 pages."),
            ("99999999999999999999", 3, "Page 99999999999999999999 does not exist; the file has 3 pages."),
            ("3-1", 3, "3-1 runs backwards."),
            ("1-600, 1-600", 700, "A range of 1200 pages is too many; place at most 1000 at a time."),
            ("all", 1001, "A range of 1001 pages is too many; place at most 1000 at a time."),
            ("1-", 3, "\"1-\" is not a page number."),
        ] {
            assert_eq!(read(text, count), Err(reason.to_string()), "{text}");
        }
        assert_eq!(parse_page_list("2", 1).unwrap_err().message(true), "Artboard 2 does not exist; the file has 1 artboard.");
        assert!(parse_page_list(&"1-3,".repeat(200_000), 3).is_err());
    }
}
