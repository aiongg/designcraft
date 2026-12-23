//! Which pages of a book's documents a print holds: what each document has ([`MemberPages`]), and the jobs they make
//! together ([`make_plan`]). The jobs are worked out from page numbers alone, so no document is open while they are.

use std::collections::HashMap;
use std::sync::Arc;

use designcraft_compose::Cache;
use designcraft_doc::Document;
use designcraft_pdf::{BlankCheck, PdfOptions};
use serde_json::{Value, json};

use super::super::PageOrder;
use super::super::pdf_file::linked_paths;
use super::super::selection::{self, PageSize, ParentPages};
use crate::Result;
use crate::cmd::bad;

/// A page a document can print.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct MemberPage {
    /// Its position (from 0) in the document [`selection::printed_document`] gives.
    pub(super) page: usize,
    /// The number (from 1) a print reports it by.
    pub(super) number: usize,
    pub(super) spread: usize,
    /// Its size, an index into [`MemberPages::sizes`].
    pub(super) size: usize,
    pub(super) hidden: bool,
    /// Nothing prints on it, and blank pages don't print.
    pub(super) blank: bool,
}

/// What a document of a book has for a print.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct MemberPages {
    /// The document's pages in order, or the parent pages the print asks it for: none when it has none of those.
    pub(super) pages: Vec<MemberPage>,
    /// The sizes of its pages in points, and as the document's ruler unit writes them.
    pub(super) sizes: Vec<(f64, f64, String)>,
    /// The [`selection::parent_keys`] of its parent pages.
    pub(super) parents: Vec<String>,
    pub(super) has_bleed: bool,
    /// It holds an Entire Book table of contents.
    pub(super) book_toc: bool,
    /// The [`linked_paths`] of the document.
    pub(super) linked: Vec<String>,
}

impl MemberPages {
    /// What `doc` has for a print with the parameters `p` and their PDF options `opts`. To leave blank pages out, `doc` needs
    /// its fonts: which text shows depends on them.
    pub(super) fn read(doc: &Arc<Document>, p: &Value, opts: &PdfOptions) -> Result<Self> {
        let mut out = Self {
            parents: selection::parent_keys(doc),
            has_bleed: doc.settings.bleed.iter().any(|side| *side > 0.0),
            book_toc: crate::cmd::toc::book_toc(doc).is_some(),
            linked: linked_paths(doc),
            ..Self::default()
        };
        let Some(own) = own_params(p, &out.parents)? else { return Ok(out) };
        let d = &*selection::printed_document(doc, &own)?;
        let scoped = opts.scope.document(d);
        // The text is composed only to find the blank pages.
        let cache = Cache::new();
        let mut check = BlankCheck::new(&scoped, &cache);
        let keep_blank = selection::keeps_blank(p)?;
        let laid = d.laid_parent_pages();
        let printed: Vec<usize> = if laid.is_empty() { (0..d.page_count()).collect() } else { laid.collect() };
        let mut size_of = HashMap::new();
        for size in selection::page_sizes(d, Some(&printed), opts.spreads) {
            size_of.extend(size.pages.iter().map(|&page| (page, out.sizes.len())));
            out.sizes.push((size.width, size.height, size.label(d)));
        }
        let first = printed.first().copied().unwrap_or(0);
        let on_spreads = d.spreads.iter().enumerate().flat_map(|(si, spread)| spread.pages.iter().map(move |_| (si, spread.hidden)));
        for (page, (spread, hidden)) in on_spreads.enumerate().skip(first) {
            out.pages.push(MemberPage {
                page,
                number: page - first + 1,
                spread,
                size: size_of.get(&page).copied().unwrap_or(0),
                hidden,
                blank: !hidden && !keep_blank && selection::prints_blank(&mut check, &scoped, page, opts),
            });
        }
        Ok(out)
    }
}

/// `p` for one document of the book, whose parents have the keys `parents`: with the names of `parentPages` it has. `None`
/// when it has no parent page the print asks for.
pub(super) fn own_params(p: &Value, parents: &[String]) -> Result<Option<Value>> {
    let names = match ParentPages::parse(p)? {
        ParentPages::Off => return Ok(Some(p.clone())),
        ParentPages::All => return Ok((!parents.is_empty()).then(|| p.clone())),
        ParentPages::Named(names) => names,
    };
    let own: Vec<String> = names.into_iter().filter(|name| parents.contains(&selection::parent_key(name))).collect();
    if own.is_empty() {
        return Ok(None);
    }
    let mut p = p.clone();
    p["parentPages"] = json!(own);
    Ok(Some(p))
}

/// Refuses parent pages that no document of the book has.
pub(super) fn check_parents(p: &Value, members: &[Arc<MemberPages>]) -> Result<()> {
    match ParentPages::parse(p)? {
        ParentPages::Off => Ok(()),
        ParentPages::All if members.iter().all(|member| member.parents.is_empty()) => {
            Err(bad(super::ID, "`parentPages`: none of the documents has parent pages"))
        }
        ParentPages::All => Ok(()),
        ParentPages::Named(names) => {
            let known = |name: &String| members.iter().any(|member| member.parents.contains(&selection::parent_key(name)));
            match names.iter().find(|name| !known(name)) {
                Some(name) => Err(bad(super::ID, format!("`parentPages`: none of the documents has a parent page `{name}`"))),
                None => Ok(()),
            }
        }
    }
}

/// Pages of one document that follow each other in a job.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Run {
    /// The document, by its place in the print.
    pub(super) member: usize,
    /// Its pages ([`MemberPage::page`]) in print order; with spreads every page of each.
    pub(super) pages: Vec<usize>,
}

/// One job.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct BookJob {
    /// What its title says after the book's name.
    pub(super) suffix: String,
    pub(super) runs: Vec<Run>,
}

/// The pages a print leaves out of one document.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct LeftOut {
    pub(super) hidden: usize,
    /// The [`MemberPage::number`] of each page left out because it is blank.
    pub(super) blank: Vec<usize>,
}

/// The jobs of a print.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Plan {
    pub(super) jobs: Vec<BookJob>,
    /// For each document of the print.
    pub(super) left_out: Vec<LeftOut>,
    /// How many different sizes the printed pages have.
    pub(super) sizes: usize,
    /// Whether one job holds pages of several sizes.
    pub(super) mixed: bool,
    /// How many pages, or spreads when they print whole, the jobs have together.
    pub(super) sheets: usize,
}

impl Plan {
    /// Whether the document at `member` has a page in a job.
    pub(super) fn prints(&self, member: usize) -> bool {
        self.jobs.iter().flat_map(|job| &job.runs).any(|run| run.member == member)
    }
}

/// How the pages of a print go into jobs.
pub(super) struct Grouping<'a> {
    pub(super) order: &'a PageOrder,
    pub(super) spreads: bool,
    /// A job for each page size.
    pub(super) by_size: bool,
    /// The most document pages in a job.
    pub(super) per_job: Option<usize>,
}

/// A page, or a spread that prints whole.
struct Sheet {
    member: usize,
    pages: Vec<usize>,
    /// Its size, an index into the sizes of the print.
    size: usize,
}

/// The jobs that print `members` in this order. Pages on hidden spreads and blank ones leave first. Odd and even count the
/// visible pages of all the documents, blank ones too, as `file.print` counts those of one. Reverse order turns the whole
/// print over, so the last document comes first. A print with no page left is refused.
pub(super) fn make_plan(members: &[Arc<MemberPages>], how: &Grouping<'_>) -> Result<Plan> {
    let mut left_out = vec![LeftOut::default(); members.len()];
    let mut sizes: Vec<PageSize> = Vec::new();
    let mut labels: Vec<&str> = Vec::new();
    let mut sheets: Vec<Sheet> = Vec::new();
    let (mut position, mut asked) = (0usize, 0usize);
    for (at, (member, left)) in members.iter().zip(&mut left_out).enumerate() {
        // The spread of the last sheet, when it is of this document.
        let mut open = None;
        for page in &member.pages {
            if page.hidden {
                left.hidden += 1;
                continue;
            }
            let here = position;
            position += 1;
            if page.blank {
                left.blank.push(page.number);
                continue;
            }
            asked += 1;
            if !how.order.takes(here) {
                continue;
            }
            if how.spreads
                && open == Some(page.spread)
                && let Some(sheet) = sheets.last_mut()
            {
                sheet.pages.push(page.page);
                continue;
            }
            open = Some(page.spread);
            let (width, height, label) = member.sizes.get(page.size).map_or((0.0, 0.0, ""), |(w, h, label)| (*w, *h, label.as_str()));
            let size = sizes.iter().position(|size| size.is(width, height)).unwrap_or_else(|| {
                sizes.push(PageSize { width, height, pages: Vec::new() });
                labels.push(label);
                sizes.len() - 1
            });
            sheets.push(Sheet { member: at, pages: vec![page.page], size });
        }
    }
    if sheets.is_empty() {
        return Err(nothing_left(&left_out, asked, how.order));
    }
    let count = sheets.len();
    if how.order.reversed() {
        sheets.reverse();
    }
    let sized = how.by_size && sizes.len() > 1;
    let mut jobs = Vec::new();
    for group in by_size(sheets, sized) {
        let suffix = group.first().filter(|_| sized).and_then(|sheet| labels.get(sheet.size)).map(|label| format!(" - {label}"));
        jobs.extend(in_parts(group, &suffix.unwrap_or_default(), how.per_job));
    }
    Ok(Plan { jobs, left_out, sizes: sizes.len(), mixed: !sized && sizes.len() > 1, sheets: count })
}

/// The refusal of a print of no page: `asked` pages were left before `sequence` took its own.
fn nothing_left(left_out: &[LeftOut], asked: usize, order: &PageOrder) -> crate::EngineError {
    let (hidden, blank) = (left_out.iter().any(|left| left.hidden > 0), left_out.iter().any(|left| !left.blank.is_empty()));
    if asked > 0 {
        return order.none_taken(blank);
    }
    bad(
        super::ID,
        match (hidden, blank) {
            (false, true) => selection::ALL_BLANK,
            (true, true) => selection::ALL_BLANK_OR_HIDDEN,
            (true, false) => selection::ALL_HIDDEN,
            (false, false) => "the documents have no pages to print",
        },
    )
}

/// `sheets` in groups of one size, in the order each size first comes; one group unless `sized`.
fn by_size(sheets: Vec<Sheet>, sized: bool) -> Vec<Vec<Sheet>> {
    if !sized {
        return vec![sheets];
    }
    let mut groups: Vec<Vec<Sheet>> = Vec::new();
    for sheet in sheets {
        match groups.iter_mut().find(|group| group.first().is_some_and(|first| first.size == sheet.size)) {
            Some(group) => group.push(sheet),
            None => groups.push(vec![sheet]),
        }
    }
    groups
}

/// The jobs of `sheets` with at most `per_job` document pages each; a spread stays whole, also when it alone has more.
/// Page names can repeat in a book, so the titles number the parts.
fn in_parts(sheets: Vec<Sheet>, suffix: &str, per_job: Option<usize>) -> Vec<BookJob> {
    let mut parts: Vec<(usize, Vec<Run>)> = Vec::new();
    for sheet in sheets {
        let more = sheet.pages.len();
        if parts.last().is_none_or(|(held, _)| per_job.is_some_and(|limit| held + more > limit)) {
            parts.push((0, Vec::new()));
        }
        let Some((held, runs)) = parts.last_mut() else { continue };
        *held += more;
        match runs.last_mut() {
            Some(run) if run.member == sheet.member => run.pages.extend(sheet.pages),
            _ => runs.push(Run { member: sheet.member, pages: sheet.pages }),
        }
    }
    let count = parts.len();
    let title = |at: usize| if count == 1 { suffix.to_owned() } else { format!("{suffix} (part {} of {count})", at + 1) };
    parts.into_iter().enumerate().map(|(at, (_, runs))| BookJob { suffix: title(at), runs }).collect()
}
