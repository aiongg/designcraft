//! `text.substitutedGlyphs`: the characters a fallback font draws because the text's own font
//! lacks them, which Preferences › Composition › Substituted Glyphs highlights on screen.

use designcraft_compose::{ComposedStory, FrameText};
use designcraft_doc::{CellAddr, ItemId, StoryId};
use serde_json::{Value, json};

use super::format::format_targets;
use crate::cmd::bad;
use crate::{Result, Session};

const CMD: &str = "text.substitutedGlyphs";

/// Tables nest only so deep.
const MAX_DEPTH: usize = 16;

/// A stretch of one text (a story's, or a cell's or footnote's in it) drawn by one fallback font.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Run {
    cell: Option<(u64, usize, usize)>,
    start: usize,
    end: usize,
    font: String,
    fallback: String,
}

/// Where to look: a whole text, or the part of it in a selection.
struct Scope {
    story: StoryId,
    /// Only what this frame shows.
    frame: Option<ItemId>,
    /// Only this cell or footnote.
    cell: Option<CellAddr>,
    /// Only characters that begin in it.
    range: Option<std::ops::Range<usize>>,
}

fn id(p: &Value, key: &str) -> Result<Option<u64>> {
    match p.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => v.as_u64().map(Some).ok_or_else(|| bad(CMD, format!("`{key}` must be an id"))),
    }
}

fn scopes(s: &Session, p: &Value) -> Result<Vec<Scope>> {
    let d = &s.doc()?.doc;
    let (story, frame) = (id(p, "story")?.map(StoryId), id(p, "frame")?.map(ItemId));
    if let Some(fid) = frame {
        let item = d.item(fid).or_else(|| d.anchored_item(fid));
        let of = item.and_then(|it| it.text_frame()).map(|tf| tf.story).ok_or_else(|| bad(CMD, "`frame` is not a text frame"))?;
        if story.is_some_and(|sid| sid != of) {
            return Err(bad(CMD, "`frame` does not show `story`"));
        }
        return Ok(vec![Scope { story: of, frame, cell: None, range: None }]);
    }
    if let Some(story) = story {
        d.story(story).ok_or(designcraft_doc::DocError::NoStory(story))?;
        return Ok(vec![Scope { story, frame: None, cell: None, range: None }]);
    }
    // Selected text or cells are looked at alone; a caret, and a selected frame, stand for the whole text.
    let selected = |t: super::format::Target| Scope {
        story: t.story,
        frame: None,
        range: s.active().is_some_and(|st| st.selection.text.is_some()).then_some(t.range).filter(|r| !r.is_empty()),
        cell: t.cell,
    };
    Ok(format_targets(s).into_iter().map(selected).collect())
}

/// Adds the marked glyphs of `ft`, text of `cell` composed in `cs`, and of its cells and footnotes.
fn collect(cs: &ComposedStory, ft: &FrameText, cell: Option<CellAddr>, scope: &Scope, depth: usize, out: &mut Vec<Run>) {
    // A stretch of text or a cell is looked at alone, a whole text with its cells and footnotes.
    if cell == scope.cell || (scope.cell.is_none() && scope.range.is_none()) {
        for g in ft.lines.iter().flat_map(|l| &l.glyphs) {
            // A list label is not in the text: its run is empty, at the paragraph's start. The later glyphs of a
            // character add nothing to its first.
            if (g.len == 0 && !g.list_label) || scope.range.as_ref().is_some_and(|r| !r.contains(&g.byte)) {
                continue;
            }
            let Some(font) = cs.substituted_for(g) else { continue };
            out.push(Run {
                cell: cell.map(|c| (c.table, c.row, c.col)),
                start: g.byte,
                end: g.byte + g.len,
                font: font.family.clone(),
                fallback: g.face.family.clone(),
            });
        }
    }
    if depth >= MAX_DEPTH {
        return;
    }
    let mut inside = |text: &ComposedStory, at: CellAddr| {
        for ft in &text.frames {
            collect(text, ft, Some(at), scope, depth + 1, out);
        }
    };
    for t in &ft.tables {
        for c in t.cells.iter().filter(|c| !c.repeated) {
            inside(&c.text, CellAddr { table: t.table, row: c.row, col: c.col });
        }
    }
    for n in &ft.notes {
        inside(&n.text, CellAddr::footnote(n.id));
    }
}

/// `runs` in reading order, each stretch by one font one run.
fn joined(mut runs: Vec<Run>) -> Vec<Run> {
    runs.sort();
    runs.dedup();
    let mut out: Vec<Run> = Vec::new();
    for r in runs {
        match out.last_mut() {
            Some(last)
                if last.end == r.start
                    && last.end > last.start
                    && r.end > r.start
                    && (&last.cell, &last.font, &last.fallback) == (&r.cell, &r.font, &r.fallback) =>
            {
                last.end = r.end;
            }
            _ => out.push(r),
        }
    }
    out
}

pub(super) fn substituted_glyphs(s: &mut Session, p: &Value) -> Result<Value> {
    let mut runs = Vec::new();
    for scope in scopes(s, p)? {
        let cs = s.cache.get(&s.doc()?.doc, scope.story, None);
        let mut found = Vec::new();
        for ft in cs.frames.iter().filter(|ft| scope.frame.is_none_or(|f| f == ft.frame)) {
            collect(&cs, ft, None, &scope, 0, &mut found);
        }
        runs.extend(joined(found).into_iter().map(|r| {
            let mut run = json!({"story": scope.story.0, "start": r.start, "end": r.end, "font": r.font, "fallbackFont": r.fallback});
            if let Some((table, row, col)) = r.cell {
                run["cell"] = json!(CellAddr { table, row, col });
            }
            run
        }));
    }
    Ok(json!({ "runs": runs }))
}
