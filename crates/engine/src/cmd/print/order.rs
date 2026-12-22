//! Which pages of a job print and in what order: `sequence` and `reverseOrder`.

use designcraft_doc::Document;
use serde_json::Value;

use super::bool_opt;
use crate::cmd::bad;
use crate::{EngineError, Result};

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
    /// The pages (0-based) in print order, none when every one was left out; `None`: the whole document as it is.
    pub(super) pages: Option<Vec<usize>>,
    /// How many pages were left out because their spread is hidden.
    pub(super) hidden: usize,
    /// The other pages left out because they are blank.
    pub(super) blank: Vec<usize>,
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

    /// The refusal of a job of which `sequence` takes no page.
    pub(super) fn none_taken(&self) -> EngineError {
        bad("file.print", format!("no pages match `sequence` \"{}\"", self.sequence.label()))
    }

    /// The pages of a job that asks for `base` (0-based; every page without a list), in print order, without those on hidden
    /// spreads and those `is_blank`. Odd and even count the document's visible pages, blank ones too, so leaving a blank page
    /// out moves no other page; among parent pages laid out to print they count those alone.
    pub(super) fn job_pages(&self, d: &Document, base: Option<&[usize]>, is_blank: impl Fn(usize) -> bool) -> Result<JobPages> {
        let (shown, hidden) = d.visible_pages(base);
        let (blank, shown): (Vec<usize>, Vec<usize>) = shown.into_iter().partition(|&page| is_blank(page));
        let parents = d.laid_parent_pages();
        if hidden == 0 && blank.is_empty() && parents.is_empty() {
            return Ok(JobPages { pages: self.take(base, d.page_count(), |page| page)?, hidden, blank });
        }
        if shown.is_empty() {
            return Ok(JobPages { pages: Some(shown), hidden, blank });
        }
        let visible = d.visible_pages(None).0;
        // The visible pages are in document order.
        let position = |page| if page >= parents.start { page - parents.start } else { visible.partition_point(|&before| before < page) };
        Ok(JobPages { pages: self.take(Some(&shown), d.page_count(), position)?, hidden, blank })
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
            return Err(self.none_taken());
        }
        if self.reverse_order {
            pages.reverse();
        }
        Ok(Some(pages))
    }
}
