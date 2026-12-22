//! Which pages of a job print and in what order: `sequence` and `reverseOrder`.

use designcraft_doc::Document;
use serde_json::Value;

use super::bool_opt;
use crate::Result;
use crate::cmd::bad;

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
    /// The pages (0-based) in print order, none when all are hidden; `None`: the whole document as
    /// it is.
    pub(super) pages: Option<Vec<usize>>,
    /// How many pages were left out because their spread is hidden.
    pub(super) skipped: usize,
}

impl JobPages {
    /// Whether every page was left out, so there is nothing to print.
    pub(super) fn all_hidden(&self) -> bool {
        self.skipped > 0 && self.pages.as_ref().is_some_and(Vec::is_empty)
    }
}

/// The refusal of a print whose pages are all on hidden spreads.
pub(super) const ALL_HIDDEN: &str = "every page of the range is on a hidden spread";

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

    /// The pages of a job that asks for `base` (0-based; every page without a list), in print
    /// order, without those on hidden spreads. Odd and even go by a page's place among the document's
    /// visible pages, whatever `base` asks for.
    pub(super) fn job_pages(&self, d: &Document, base: Option<&[usize]>) -> Result<JobPages> {
        let (visible, hidden) = d.visible_pages(None);
        if hidden == 0 {
            return Ok(JobPages { pages: self.apply(base, d.page_count())?, skipped: 0 });
        }
        let (shown, skipped) = d.visible_pages(base);
        if shown.is_empty() {
            return Ok(JobPages { pages: Some(shown), skipped });
        }
        // The visible pages are in document order.
        let position = |page| visible.partition_point(|&before| before < page);
        Ok(JobPages { pages: self.take(Some(&shown), d.page_count(), position)?, skipped })
    }

    /// The sheets or pages `base` (0-based; all `count` without a list) in print order, odd and even
    /// by their own positions. `None` is all of them, unchanged.
    pub(crate) fn apply(&self, base: Option<&[usize]>, count: usize) -> Result<Option<Vec<usize>>> {
        self.take(base, count, |at| at)
    }

    /// The pages of `base` that `sequence` takes by `position` (0-based), in print order. `None`
    /// is every page, unchanged.
    fn take(&self, base: Option<&[usize]>, page_count: usize, position: impl Fn(usize) -> usize) -> Result<Option<Vec<usize>>> {
        if base.is_none() && self.sequence == PageSequence::All && !self.reverse_order {
            return Ok(None);
        }
        let taken = |&page: &usize| self.sequence.matches(position(page));
        let mut pages: Vec<usize> = match base {
            Some(list) => list.iter().copied().filter(taken).collect(),
            None => (0..page_count).filter(taken).collect(),
        };
        if pages.is_empty() {
            return Err(bad("file.print", format!("no pages match `sequence` \"{}\"", self.sequence.label())));
        }
        if self.reverse_order {
            pages.reverse();
        }
        Ok(Some(pages))
    }
}
