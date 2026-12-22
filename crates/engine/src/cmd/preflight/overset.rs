//! What a story's frames have no room for, and the text that is therefore, or for being hidden,
//! not on any page: no other rule looks at it.

use std::collections::{HashMap, HashSet};
use std::ops::Range;

use designcraft_compose::{Cache, ComposedStory, TableFrag};
use designcraft_doc::{Document, FOOTNOTE_REF, ItemId, Story, TABLE_ANCHOR, Table};

use super::hyphenation::StoryText;

/// A table whose last rows are not set.
struct CutTable {
    id: u64,
    /// The rows on no page (0-based). Header and footer rows a page shows are not among them.
    lost: Range<usize>,
    rows: usize,
}

/// The rows of `table` that none of `placed`, its fragments, shows; empty when it is whole. Its
/// body rows decide: header and footer rows repeat, so a cut table can show its last row.
fn lost_rows(table: &Table, placed: &[&TableFrag]) -> Range<usize> {
    if placed.is_empty() {
        return 0..table.nrows();
    }
    let body = table.body_rows();
    let set = placed.iter().flat_map(|t| &t.rows).map(|(row, ..)| *row).filter(|row| body.contains(row)).max();
    let first = set.map_or(body.start, |row| row + 1);
    if first >= body.end {
        return first..first;
    }
    let footer_shown = placed.iter().flat_map(|t| t.rows.iter().chain(&t.repeated_rows)).any(|(row, ..)| *row >= body.end);
    first..if footer_shown { body.end } else { table.nrows() }
}

/// The tables of `story` that `cs`, its composition, sets without their last rows, in order.
fn cut_tables(d: &Document, story: &Story, cs: &ComposedStory) -> Vec<CutTable> {
    let Some(end) = cs.overset_at else { return Vec::new() };
    if story.tables.is_empty() {
        return Vec::new();
    }
    let ranges = story.para_ranges();
    let deleted = story.deleted_paras(&ranges);
    let mut out = Vec::new();
    for (pi, (range, format)) in ranges.iter().zip(&story.paras).enumerate() {
        let Some((id, table)) = format.table.and_then(|id| Some((id, story.tables.get(&id)?))) else { continue };
        let placed: Vec<_> = cs.frames.iter().flat_map(|f| &f.tables).filter(|t| t.table == id).collect();
        let lost = lost_rows(table, &placed);
        // One with no row on a page is cut when the text ends before it; otherwise it is hidden.
        let hidden = || deleted.get(pi) == Some(&true) || d.hides_run(&d.styles.resolve_para(format).1, story.char_format_of(range.start));
        if !lost.is_empty() && (!placed.is_empty() || range.end >= end) && !hidden() {
            out.push(CutTable { id, lost, rows: table.nrows() });
        }
    }
    out
}

/// The part of a story its frames have no room for.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct Overset {
    /// The first table cut short: its first and last row left out and its rows in all, counted
    /// from 1.
    table: Option<(usize, usize, usize)>,
    /// How many more tables are cut short or left out.
    more_tables: usize,
    /// The characters left out, a table being one; when a table is cut, those outside tables.
    pub(super) characters: usize,
}

impl Overset {
    /// `None` when all of `story` fits.
    pub(super) fn of(d: &Document, story: &Story, cs: &ComposedStory) -> Option<Self> {
        let end = cs.overset_at?;
        let rest = story.text.get(end..).unwrap_or_default();
        let tables = cut_tables(d, story, cs);
        let Some(first) = tables.first() else {
            return Some(Overset { table: None, more_tables: 0, characters: rest.chars().count() });
        };
        // A table is one character of the text, with a paragraph of its own.
        let paragraphs = rest.split('\n').filter(|p| p.is_empty() || p.chars().any(|c| c != TABLE_ANCHOR));
        let (characters, paragraphs) = paragraphs.fold((0, 0), |(n, k), p| (n + p.chars().filter(|c| *c != TABLE_ANCHOR).count(), k + 1));
        // Paragraph marks alone are nothing a reader misses.
        let characters = if characters == 0 { 0 } else { characters + usize::saturating_sub(paragraphs, 1) };
        Some(Overset { table: Some((first.lost.start + 1, first.lost.end, first.rows)), more_tables: tables.len() - 1, characters })
    }

    /// Whether anything is left out: a story can end in a line that has no room and no text.
    pub(super) fn loses_text(&self) -> bool {
        self.table.is_some() || self.characters > 0
    }

    /// "Overset text: 12 characters", "Overset table: rows 6 to 7 of 7 do not fit".
    pub(super) fn message(&self) -> String {
        let Some((first, last, rows)) = self.table else { return format!("Overset text: {} characters", self.characters) };
        let mut out = if first == last {
            format!("Overset table: row {first} of {rows} does not fit")
        } else {
            format!("Overset table: rows {first} to {last} of {rows} do not fit")
        };
        match self.more_tables {
            0 => {}
            1 => out.push_str(" and 1 more table"),
            n => out.push_str(&format!(" and {n} more tables")),
        }
        if self.characters > 0 {
            out.push_str(&format!(" and {} characters", self.characters));
        }
        out
    }

    /// What an export says about it: `at` names the pages ("page 3"), `None` when the text has
    /// none, and `item` is the frame the text runs out of.
    pub(super) fn warning(&self, at: Option<&str>, item: Option<ItemId>) -> String {
        let n = self.characters;
        let place = at.map(|at| format!("{at}: ")).unwrap_or_default();
        match (item, at) {
            (Some(item), _) if self.table.is_some() => format!("{place}{} (frame {}): not in the export", self.message(), item.0),
            (None, _) if self.table.is_some() => format!("{place}{}: not in the export", self.message()),
            (Some(item), Some(_)) => format!("{place}{n} character(s) of the story in frame {} do not fit it and are not in the export", item.0),
            (Some(item), None) => format!("the story in frame {}: {n} character(s) do not fit and are not in the export", item.0),
            (None, _) => format!("{place}{n} character(s) of a story do not fit their frame and are not in the export"),
        }
    }
}

/// The text of a document that its pages show, but for conditions and tracked deletions inside a
/// story ([`Document::hides_run`]). Overset text, notes whose reference doesn't show, and the
/// tables of deleted paragraphs are out, with everything in them. A story no frame shows is in: it
/// is reported as such, and its text is still to be placed.
pub(super) struct Shown {
    /// Where the text that fits ends, for the stories with more.
    ends: HashMap<*const Story, usize>,
    out: HashSet<*const Story>,
}

impl Shown {
    pub(super) fn new(d: &Document, cache: &Cache) -> Self {
        let mut shown = Shown { ends: HashMap::new(), out: HashSet::new() };
        // The cells of rows left out.
        for story in d.stories.values().map(AsRef::as_ref).filter(|s: &&Story| !s.frames.is_empty()) {
            let cs = cache.get(d, story.id, None);
            let Some(end) = cs.overset_at else { continue };
            shown.ends.insert(std::ptr::from_ref(story), end);
            for cut in cut_tables(d, story, &cs) {
                let Some(table) = story.tables.get(&cut.id) else { continue };
                let cells = table.cells.iter().skip(cut.lost.start.saturating_mul(table.ncols())).take(cut.lost.len().saturating_mul(table.ncols()));
                shown.out.extend(cells.map(|c| std::ptr::from_ref(&c.text)));
            }
        }
        // A story is walked before those it holds.
        crate::cmd::fonts::for_each_story(d, &mut |story| {
            if shown.out.contains(&std::ptr::from_ref(story)) {
                let cells = story.tables.values().flat_map(|t| t.cells.iter().map(|c| &c.text));
                shown.out.extend(cells.chain(story.notes.iter().chain(&story.endnotes).map(|n| &n.text)).map(std::ptr::from_ref));
                return;
            }
            shown.out.extend(StoryText::new(d, story).unshown_notes().map(std::ptr::from_ref));
            if let Some(end) = shown.ends.get(&std::ptr::from_ref(story)) {
                let anchors = story.text.match_indices(FOOTNOTE_REF).map(|(at, _)| at);
                let late = story.notes.iter().zip(anchors).filter(|(_, at)| at >= end);
                shown.out.extend(late.map(|(n, _)| std::ptr::from_ref(&n.text)));
            }
            // Composition skips paragraphs that tracked changes delete, with their tables.
            let deleted = story.deleted_paras(&story.para_ranges());
            let tables = deleted.iter().enumerate().filter(|(_, gone)| **gone).filter_map(|(pi, _)| story.para_table(pi));
            shown.out.extend(tables.flat_map(|t| t.cells.iter().map(|c| std::ptr::from_ref(&c.text))));
        });
        shown
    }

    /// Where the text of `story` that is shown ends; `None` when none of it is.
    pub(super) fn end(&self, story: &Story) -> Option<usize> {
        let at = std::ptr::from_ref(story);
        (!self.out.contains(&at)).then(|| self.ends.get(&at).copied().unwrap_or(story.text.len()))
    }
}
