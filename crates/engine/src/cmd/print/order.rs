//! Which pages of a job print and in what order: `sequence` and `reverseOrder`.

use designcraft_doc::Document;
use designcraft_doc::page_range::{PageNumbering, format_page_range};
use serde_json::Value;

use super::bool_opt;
use crate::Result;
use crate::cmd::bad;

/// How the refusal of a job starts whose pages have no odd, or no even, one among them.
const NO_ODD_PAGE: &str = "Odd pages only leaves no page";
const NO_EVEN_PAGE: &str = "Even pages only leaves no page";
/// Follows them where a blank page may have been the one looked for.
const LEFT_OUT_BLANK: &str = " Blank pages are left out.";

/// Whether `refusal`, of `file.print` or its summary or layout, says that `sequence` leaves no page.
pub fn is_sequence_refusal(refusal: &str) -> bool {
    refusal.starts_with(NO_ODD_PAGE) || refusal.starts_with(NO_EVEN_PAGE)
}

/// The most characters of a page list that the refusal shows.
const SHOWN_LIST: usize = 60;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PageSequence {
    All,
    Odd,
    Even,
}

impl PageSequence {
    fn matches(self, zero_based_page: usize) -> bool {
        match self {
            Self::All => true,
            Self::Odd => zero_based_page.is_multiple_of(2),
            Self::Even => !zero_based_page.is_multiple_of(2),
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::All => "all",
            Self::Odd => "odd",
            Self::Even => "even",
        }
    }
}

/// What [`PageOrder::job_pages`] leaves of a job's pages.
pub(super) struct JobPages {
    /// The pages (0-based) in print order, possibly none; `None`: the whole document as it is.
    pub(super) pages: Option<Vec<usize>>,
    /// How many pages were left out because their spread is hidden.
    pub(super) hidden: usize,
    /// The other pages left out because they are blank.
    pub(super) blank: Vec<usize>,
    /// The pages (0-based) there are to print, when `sequence` takes none of them.
    pub(super) unmatched: Option<Vec<usize>>,
}

impl JobPages {
    /// Whether nothing is left to print, whatever took the pages.
    pub(super) fn is_empty(&self) -> bool {
        self.pages.as_ref().is_some_and(Vec::is_empty)
    }
}

pub(crate) struct PageOrder {
    sequence: PageSequence,
    reverse_order: bool,
}

impl PageOrder {
    pub(crate) fn parse(id: &str, p: &Value, spreads: bool) -> Result<Self> {
        let sequence = match p.get("sequence") {
            None | Some(Value::Null) => PageSequence::All,
            Some(Value::String(s)) => match s.as_str() {
                "all" => PageSequence::All,
                "odd" => PageSequence::Odd,
                "even" => PageSequence::Even,
                _ => return Err(bad(id, format!("unknown `sequence` `{s}` (all, odd, even)"))),
            },
            Some(_) => return Err(bad(id, "`sequence` must be a string (all, odd, even)")),
        };
        if spreads && sequence != PageSequence::All {
            return Err(bad(id, format!("`sequence` \"{}\" cannot be combined with `spreads`", sequence.label())));
        }
        let reverse_order = bool_opt(id, p, "reverseOrder", false)?;
        Ok(Self { sequence, reverse_order })
    }

    /// `sequence` as the Print dialog names it.
    pub(super) fn sequence_label(&self) -> &'static str {
        match self.sequence {
            PageSequence::All => "All",
            PageSequence::Odd => "Odd Pages",
            PageSequence::Even => "Even Pages",
        }
    }

    pub(super) fn reversed(&self) -> bool {
        self.reverse_order
    }

    /// Whether `sequence` takes the page at `position` (from 0) of the job.
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn takes(&self, position: usize) -> bool {
        self.sequence.matches(position)
    }

    /// The refusal of a print of several documents of whose pages `sequence` takes none. `blank` says that blank pages were left
    /// out before.
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn none_taken(&self, blank: bool) -> crate::EngineError {
        let (lead, word) = if self.sequence == PageSequence::Even { (NO_EVEN_PAGE, "even") } else { (NO_ODD_PAGE, "odd") };
        let left_out = if blank { LEFT_OUT_BLANK } else { "" };
        bad("file.print", format!("{lead}: the chosen documents contain no {word} page.{left_out}"))
    }

    /// The pages of a job that asks for `base` (0-based; every page without a list), in print order, without those on hidden
    /// spreads and those `is_blank`. Odd and even go by a page's place among the document's visible pages, whatever `base`
    /// asks for and blank ones counted, so leaving a blank page out moves no other page; parent pages laid out to print are
    /// counted among themselves.
    pub(super) fn job_pages(&self, d: &Document, base: Option<&[usize]>, mut is_blank: impl FnMut(usize) -> bool) -> JobPages {
        let (visible, hidden_in_all) = d.visible_pages(None);
        let (shown, hidden) = d.visible_pages(base);
        let (blank, shown): (Vec<usize>, Vec<usize>) = shown.into_iter().partition(|&page| is_blank(page));
        let parents = d.laid_parent_pages();
        let pages = if hidden_in_all == 0 && blank.is_empty() && parents.is_empty() {
            self.take(base, d.page_count(), |page| page)
        } else {
            // The visible pages are in document order.
            let position = |page| if page >= parents.start { page - parents.start } else { visible.partition_point(|&before| before < page) };
            self.take(Some(&shown), d.page_count(), position)
        };
        let left_out = shown.is_empty() && (hidden > 0 || !blank.is_empty());
        let mut out = JobPages { pages, hidden, blank, unmatched: None };
        out.unmatched = (out.is_empty() && !left_out).then_some(shown);
        out
    }

    /// The refusal of a print of the pages `selected` (0-based) of `d`, of which `sequence` takes none. They are given by
    /// position, as odd and even go by it, not by a page's name. `blank` says that blank pages were left out before.
    pub(super) fn no_page_left(&self, d: &Document, selected: &[usize], blank: bool) -> crate::EngineError {
        let (lead, word) = match self.sequence {
            _ if selected.is_empty() => return bad("file.print", "there are no pages to print"),
            PageSequence::All => return bad("file.print", "none of the pages can be printed"),
            PageSequence::Odd => (NO_ODD_PAGE, "odd"),
            PageSequence::Even => (NO_EVEN_PAGE, "even"),
        };
        let hidden = d.visible_pages(None).1 > 0;
        let selected = if !d.laid_parent_pages().is_empty() {
            "all parent pages".to_owned()
        } else if selected.len() == d.page_count() {
            "all pages".to_owned()
        } else {
            let list = format_page_range(d, selected, PageNumbering::Absolute);
            match list.char_indices().nth(SHOWN_LIST) {
                Some((at, _)) => format!("{}, \u{2026}", list[..at].rsplit_once(',').map_or(&list[..at], |(whole, _)| whole)),
                None => list,
            }
        };
        let counted = if hidden { ", not counting pages on hidden spreads" } else { "" };
        let left_out = if blank { LEFT_OUT_BLANK } else { "" };
        bad("file.print", format!("{lead}: the selected pages ({selected}) contain no {word} page{counted}.{left_out}"))
    }

    /// The sheets or pages `base` (0-based; all `count` without a list) in print order, odd and even
    /// by their own positions. `None` is all of them, unchanged.
    pub(crate) fn apply(&self, base: Option<&[usize]>, count: usize) -> Result<Option<Vec<usize>>> {
        let taken = self.take(base, count, |at| at);
        if taken.as_ref().is_some_and(Vec::is_empty) {
            return Err(bad("file.print", format!("no pages match `sequence` \"{}\"", self.sequence.label())));
        }
        Ok(taken)
    }

    /// The pages of `base` that `sequence` takes by `position` (0-based), in print order. `None`
    /// is every page, unchanged.
    fn take(&self, base: Option<&[usize]>, page_count: usize, position: impl Fn(usize) -> usize) -> Option<Vec<usize>> {
        if base.is_none() && self.sequence == PageSequence::All && !self.reverse_order {
            return None;
        }
        let taken = |&page: &usize| self.sequence.matches(position(page));
        let mut pages: Vec<usize> = match base {
            Some(list) => list.iter().copied().filter(taken).collect(),
            None => (0..page_count).filter(taken).collect(),
        };
        if self.reverse_order {
            pages.reverse();
        }
        Some(pages)
    }
}
