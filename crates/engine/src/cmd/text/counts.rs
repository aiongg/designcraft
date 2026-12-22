//! `story.counts`: the characters, words, lines and paragraphs of a story, of one of its table
//! cells or footnotes, or of a range in one of them.

use std::collections::HashMap;
use std::ops::Range;
use std::sync::Arc;

use designcraft_doc::story::{COLUMN_BREAK, EVEN_PAGE_BREAK, FORCED_LINE_BREAK, FRAME_BREAK, ODD_PAGE_BREAK, PAGE_BREAK, RIGHT_INDENT_TAB};
use designcraft_doc::vars::{VarKind, var_index};
use designcraft_doc::{ChangeMark, Document, SpreadRef, Story, TABLE_ANCHOR, TABLE_LOOKUP_DEPTH, is_story_marker};
use unicode_segmentation::UnicodeSegmentation;

use super::{CellAddr, Result, Session, StoryId, Value, bad, cell_param, check_cell, compose, floor_char_boundary, json};
use crate::cmd::variables::table_anchor;

const ID: &str = "story.counts";

/// What [`Session::story_counts`] counts.
///
/// `characters` and `words` are of the text as it reads: without paragraph returns, breaks, story
/// markers, tracked deletions and text hidden by its conditions; with a text variable as the text
/// it shows and a table as the text of its cells. Footnote and note text isn't part of the text
/// that refers to it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct StoryCounts {
    pub characters: usize,
    /// Words by the Unicode rules (UAX 29): the segments that hold a letter or a digit.
    pub words: usize,
    /// Composed lines of the text itself: a table in it is one line for each part it is split into.
    pub lines: usize,
    /// Paragraphs of the text itself, table cells not included.
    pub paragraphs: usize,
    /// How many of `characters` don't fit the frames.
    pub overset_characters: usize,
    /// The 1-based character position of the caret or the end of the range, by the rules of
    /// `characters`; `None` when no range was given.
    pub position: Option<usize>,
    /// The counts are of a range, not of the whole text.
    pub selection: bool,
}

impl Session {
    /// Counts the text of `story`, or of its table cell or footnote `cell`, in the active
    /// document. A `range` (byte offsets, clamped to the text and its characters, either way
    /// round) counts that stretch; an empty one is a caret and counts the whole text. `None` when
    /// there is no such story, cell or footnote, or the cell holds a graphic.
    ///
    /// This reads all of the counted text and the text before the end of `range`, once each, so a
    /// caller that draws every frame should keep the result until the document or the range changes.
    pub fn story_counts(&self, story: StoryId, cell: Option<CellAddr>, range: Option<Range<usize>>) -> Option<StoryCounts> {
        let doc: &Document = &self.active()?.doc;
        let host = doc.story(story)?;
        if let Some(c) = cell {
            check_cell(ID, doc, story, c).ok()?;
        }
        let st = doc.text_story(story, cell)?;
        let cs = self.cache.get(doc, story, None);
        let mut counter = Counter::new(doc, &self.cache, &cs);
        let shown = counter.target(host, cell);
        let range = range.map(|r| {
            let (a, b) = (floor_char_boundary(&st.text, r.start), floor_char_boundary(&st.text, r.end));
            a.min(b)..a.max(b)
        });
        let selected = range.clone().filter(|r| !r.is_empty());
        let whole = 0..st.text.len();

        let counted = selected.clone().unwrap_or(whole);
        let text = st.text.get(counted.clone()).unwrap_or("");
        // A selection that ends with a return doesn't touch the paragraph after it.
        let returns = if selected.is_some() { text.strip_suffix('\n').unwrap_or(text) } else { text };
        let mut out = StoryCounts {
            paragraphs: returns.matches('\n').count() + 1,
            lines: shown.text.map_or(0, |cs| lines(cs, selected.as_ref())),
            selection: selected.is_some(),
            ..StoryCounts::default()
        };
        let mut sum = Tally { words: Some(0), ..Tally::default() };
        counter.add(st, counted, shown, 0, &mut sum);
        (out.characters, out.words, out.overset_characters) = (sum.characters, sum.words.unwrap_or(0), sum.overset);
        out.position = range.map(|r| {
            let mut before = Tally::default();
            counter.add(st, 0..r.end, shown, 0, &mut before);
            before.characters + 1
        });
        Some(out)
    }
}

/// The composed lines of `cs`, or those `range` touches. A paragraph's last line holds its return.
fn lines(cs: &compose::ComposedStory, range: Option<&Range<usize>>) -> usize {
    let Some(r) = range else { return cs.line_count() };
    let touched = |l: &&compose::Line| l.range.start < r.end && l.range.end + usize::from(l.last_in_para) > r.start;
    cs.frames.iter().flat_map(|f| &f.lines).filter(touched).count()
}

/// Whether `c` ends a line or stands for a tab. It isn't counted, but the text before and after
/// it isn't one word, as it is around the other story markers.
fn separates(c: char) -> bool {
    matches!(c, '\n' | FORCED_LINE_BREAK | COLUMN_BREAK | FRAME_BREAK | PAGE_BREAK | ODD_PAGE_BREAK | EVEN_PAGE_BREAK | RIGHT_INDENT_TAB)
}

/// The stretches of `st` that don't count, sorted by where they start: hidden by a condition or
/// deleted by a tracked change.
fn left_out(doc: &Document, st: &Story) -> Vec<Range<usize>> {
    let mut out = doc.hidden_ranges(st);
    out.extend(st.attr_spans(0..st.text.len()).filter(|s| s.change == ChangeMark::Deleted).map(|s| s.range));
    out.sort_unstable_by_key(|r| r.start);
    out
}

#[derive(Default)]
struct Tally {
    characters: usize,
    /// `None` leaves words uncounted: finding them is most of the work.
    words: Option<usize>,
    overset: usize,
}

/// How a text is composed.
#[derive(Clone, Copy)]
struct Shown<'a> {
    /// Its composition; `None` when no frame shows it.
    text: Option<&'a compose::ComposedStory>,
    /// The frame of the story a cell or footnote is in; `None` for the story's own text, whose
    /// frame depends on the place in it ([`Counter::frame_at`]).
    frame: Option<usize>,
    /// The byte its overset text starts at, `usize::MAX` when it all fits.
    overset_from: usize,
}

fn overset_from(overset: bool) -> usize {
    if overset { 0 } else { usize::MAX }
}

/// The text of a placed table cell.
#[derive(Clone, Copy)]
struct PlacedText<'a> {
    frame: usize,
    text: &'a compose::ComposedStory,
    /// In a repeated header or footer row, which a later frame shows again.
    repeated: bool,
}

/// Table id, row and column.
type CellKey = (u64, usize, usize);

/// Adds the placed cells of `ft`'s tables and of the tables nested in them to `out`: for each
/// cell the first placement that isn't a repeat, else the first.
fn placed_cells<'a>(ft: &'a compose::FrameText, frame: usize, repeated: bool, depth: usize, out: &mut HashMap<CellKey, PlacedText<'a>>) {
    for t in &ft.tables {
        for c in &t.cells {
            let here = PlacedText { frame, text: c.text.as_ref(), repeated: repeated || c.repeated };
            let first = out.entry((t.table, c.row, c.col)).or_insert(here);
            if first.repeated && !here.repeated {
                *first = here;
            }
            if depth < TABLE_LOOKUP_DEPTH
                && let Some(inner) = here.text.frames.first()
            {
                placed_cells(inner, frame, here.repeated, depth + 1, out);
            }
        }
    }
}

/// Counts text of one story. What it looks up on the way (the placed cells, the pages of the
/// frames, the values of the variables) is found once, so each character costs the same however
/// many markers the text has.
struct Counter<'a> {
    doc: &'a Document,
    cache: &'a compose::Cache,
    /// The composed story, its frames and all that is in them.
    cs: &'a compose::ComposedStory,
    /// Where the text of each frame that shows any ends, with the frame's index.
    ends: Vec<(usize, usize)>,
    cells: Option<HashMap<CellKey, PlacedText<'a>>>,
    running: Option<Arc<compose::vars::RunningIndex>>,
    /// By frame index: its page, and whether it is on a parent page.
    pages: HashMap<usize, (Option<usize>, bool)>,
    /// What each variable shows on a page, or on a parent page.
    values: HashMap<(usize, Option<usize>, bool), String>,
}

impl<'a> Counter<'a> {
    fn new(doc: &'a Document, cache: &'a compose::Cache, cs: &'a compose::ComposedStory) -> Self {
        let ends = cs.frames.iter().enumerate().filter(|(_, f)| !f.lines.is_empty()).map(|(i, f)| (f.range.end, i)).collect();
        Counter { doc, cache, cs, ends, cells: None, running: None, pages: HashMap::new(), values: HashMap::new() }
    }

    /// How the text of `host`, or of its table cell or footnote `cell`, is shown.
    fn target(&mut self, host: &Story, cell: Option<CellAddr>) -> Shown<'a> {
        let cs = self.cs;
        // A story in no frame is overset from its start.
        let from = if cs.frames.is_empty() { 0 } else { cs.overset_at.unwrap_or(usize::MAX) };
        let Some(c) = cell else { return Shown { text: Some(cs), frame: None, overset_from: from } };
        // Text no frame shows goes with the last one, as a story's overset text does.
        let last = cs.frames.len().checked_sub(1);
        let anchor_overset = |at: Option<usize>| at.is_some_and(|at| at >= from);
        if let Some(id) = c.footnote_id() {
            return match compose::find_note(cs, id) {
                Some((fi, n)) => placed(fi, n.text.as_ref()),
                None => Shown { text: None, frame: last, overset_from: overset_from(anchor_overset(host.note_anchor(id))) },
            };
        }
        match self.cell((c.table, c.row, c.col)) {
            Some(p) => placed(p.frame, p.text),
            None => {
                // A nested table that isn't placed is past what its own cell shows.
                let nested = host.table_depth(c.table).is_some_and(|n| n > 1);
                let anchor = host.outer_table(c.table).and_then(|t| table_anchor(host, t));
                Shown { text: None, frame: last, overset_from: overset_from(nested || anchor_overset(anchor)) }
            }
        }
    }

    /// Adds what `range` of `st` counts to `sum`.
    fn add(&mut self, st: &'a Story, range: Range<usize>, shown: Shown<'a>, depth: usize, sum: &mut Tally) {
        let gone = left_out(self.doc, st);
        let mut k = gone.partition_point(|r| r.end <= range.start);
        let mut para = st.para_at(range.start);
        // The text as it reads, to find the words in.
        let mut read = String::new();
        for (i, c) in st.text.get(range.clone()).unwrap_or("").char_indices() {
            let at = range.start + i;
            if separates(c) {
                read.push('\n');
                para += usize::from(c == '\n');
                continue;
            }
            while gone.get(k).is_some_and(|r| r.end <= at) {
                k += 1;
            }
            if gone.get(k).is_some_and(|r| r.start <= at) {
                continue;
            }
            if c == TABLE_ANCHOR {
                self.add_table(st, para, at, shown, depth, sum);
                continue;
            }
            let before = sum.characters;
            if let Some(v) = var_index(c) {
                for c in self.value(v, shown, at).chars() {
                    if separates(c) {
                        read.push('\n');
                    } else if !is_story_marker(c) {
                        read.push(c);
                        sum.characters += 1;
                    }
                }
            } else if !is_story_marker(c) {
                read.push(c);
                sum.characters += 1;
            }
            if at >= shown.overset_from {
                sum.overset += sum.characters - before;
            }
        }
        if let Some(words) = &mut sum.words {
            *words += read.unicode_words().count();
        }
    }

    /// Adds the cells of the table anchored at byte `at` of `st`, in paragraph `para`, each merged
    /// cell once.
    fn add_table(&mut self, st: &'a Story, para: usize, at: usize, shown: Shown<'a>, depth: usize, sum: &mut Tally) {
        let Some(id) = st.paras.get(para).and_then(|p| p.table) else { return };
        let Some(table) = st.tables.get(&id).filter(|_| depth < TABLE_LOOKUP_DEPTH) else { return };
        let frame = shown.frame.or_else(|| self.frame_at(at));
        for ((row, col), owner) in table.positions().zip(table.owners()) {
            let Some(cell) = table.cell(row, col).filter(|c| owner == (row, col) && c.graphic.is_none()) else { continue };
            let inner = match self.cell((id, row, col)) {
                Some(p) => placed(p.frame, p.text),
                // Not shown, but not overset either when the table fits: a header or footer row
                // the table's options skip.
                None => Shown { text: None, frame, overset_from: overset_from(at >= shown.overset_from) },
            };
            self.add(&cell.text, 0..cell.text.len(), inner, depth + 1, sum);
        }
    }

    fn cell(&mut self, key: CellKey) -> Option<PlacedText<'a>> {
        let cs = self.cs;
        let cells = self.cells.get_or_insert_with(|| {
            let mut out = HashMap::new();
            for (fi, ft) in cs.frames.iter().enumerate() {
                placed_cells(ft, fi, false, 0, &mut out);
            }
            out
        });
        cells.get(&key).copied()
    }

    /// The frame showing byte `at` of the story's own text, for overset text the last one.
    fn frame_at(&self, at: usize) -> Option<usize> {
        let i = self.ends.partition_point(|&(end, _)| end <= at);
        self.ends.get(i).map(|&(_, fi)| fi).or_else(|| self.cs.frames.len().checked_sub(1))
    }

    /// What variable `i` shows at byte `at` of a text shown as `shown`.
    fn value(&mut self, i: usize, shown: Shown<'a>, at: usize) -> &str {
        let (doc, cs, cache) = (self.doc, self.cs, self.cache);
        let frame = shown.frame.or_else(|| self.frame_at(at)).and_then(|fi| Some((fi, cs.frames.get(fi)?.frame)));
        let (page, parent) = frame.map_or((None, false), |(fi, id)| {
            *self.pages.entry(fi).or_insert_with(|| {
                let parent = doc.find(id).is_some_and(|loc| matches!(loc.spread, SpreadRef::Parent(_)));
                (doc.page_of_item(id), parent)
            })
        });
        let running = &mut self.running;
        self.values.entry((i, page, parent)).or_insert_with(|| {
            if !matches!(doc.text_variables.get(i).map(|v| &v.kind), Some(VarKind::RunningHeader { .. })) {
                return doc.variable_value(i, page).unwrap_or_default();
            }
            let index: &compose::vars::RunningIndex = running.get_or_insert_with(|| cache.running_index(doc));
            compose::vars::values_shown(doc, page, parent, Some(index)).into_iter().nth(i).unwrap_or_default()
        })
    }
}

/// A cell's or footnote's composed text in frame `frame`.
fn placed(frame: usize, text: &compose::ComposedStory) -> Shown<'_> {
    Shown { text: Some(text), frame: Some(frame), overset_from: text.overset_at.unwrap_or(usize::MAX) }
}

pub(super) fn counts(s: &mut Session, p: &Value) -> Result<Value> {
    let uint = |key: &str| match p.get(key).filter(|v| !v.is_null()) {
        None => Ok(None),
        Some(v) => v.as_u64().map(Some).ok_or_else(|| bad(ID, format!("`{key}` must be an unsigned integer"))),
    };
    let offset = |v: u64| usize::try_from(v).unwrap_or(usize::MAX);
    let st = s.doc()?;
    let sel = st.selection.text;
    let named = uint("story")?.map(StoryId);
    let story = named.or(sel.map(|t| t.story)).filter(|sid| st.doc.story(*sid).is_some()).ok_or_else(|| bad(ID, "no story"))?;
    // A story named without a cell is its own text, wherever the caret is.
    let cell = cell_param(ID, p)?.or_else(|| sel.filter(|_| named.is_none()).and_then(|t| t.cell));
    if let Some(c) = cell {
        check_cell(ID, &st.doc, story, c)?;
    }
    let range = match (uint("from")?, uint("to")?) {
        (None, None) => sel.filter(|t| t.story == story && t.cell == cell).map(|t| t.range()),
        (from, to) => Some(from.map_or(0, offset)..to.map_or(usize::MAX, offset)),
    };
    let c = s.story_counts(story, cell, range).ok_or_else(|| bad(ID, "no story"))?;
    Ok(json!({
        "characters": c.characters,
        "words": c.words,
        "lines": c.lines,
        "paragraphs": c.paragraphs,
        "oversetCharacters": c.overset_characters,
        "position": c.position,
        "scope": if c.selection { "selection" } else { "story" },
    }))
}
