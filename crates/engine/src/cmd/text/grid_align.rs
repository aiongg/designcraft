//! Align to Baseline Grid: Type › Align to Grid, and what is reported where no grid reaches the
//! paragraphs. Setting the attribute is valid there and stays in the file; the lines keep their own
//! leading until the paragraph moves to where a grid reaches it.

use std::collections::BTreeMap;

use designcraft_compose::GridRefusal;
use designcraft_doc::{CellAddr, Document, GridAlign, ItemId, StoryId};
use designcraft_geom::Affine;
use serde_json::{Value, json};

use super::asian::bool_param;
use super::format::{Target, format_paras, format_targets, para_values};
use crate::{Result, Session};

/// Why aligned text in a cell or a footnote is not on the grid: composition gives neither one.
fn refused_in(cell: CellAddr) -> &'static str {
    if cell.footnote_id().is_some() { "footnote" } else { "table cell" }
}

fn reason(refusal: GridRefusal) -> &'static str {
    match refusal {
        GridRefusal::Turned => "frame is rotated",
        GridRefusal::Vertical => "vertical text",
    }
}

/// How each paragraph of `t` aligns to the grid.
fn alignments(d: &Document, t: &Target) -> Vec<(usize, GridAlign)> {
    para_values(d, t, |p| p.grid_align, |p| p.grid_align)
}

impl Session {
    /// Whether every paragraph `type.para` writes aligns to the baseline grid, with all its lines
    /// or its first: Type › Align to Grid shows a check.
    pub fn selection_grid_aligned(&self) -> bool {
        self.selection_aligns(|align| align != GridAlign::None)
    }

    /// Whether the alignment of every selected paragraph passes `f`; false with none.
    fn selection_aligns(&self, f: impl Fn(GridAlign) -> bool) -> bool {
        let Some(st) = self.active() else { return false };
        let targets = format_targets(self);
        !targets.is_empty() && targets.iter().flat_map(|t| alignments(&st.doc, t)).all(|(_, align)| f(align))
    }

    /// Why the selected paragraphs that align to the baseline grid are not aligned where they are,
    /// each reason with how many paragraphs it holds back; empty when a grid reaches them all. A
    /// paragraph that runs through several frames counts once, by the first of them no grid reaches.
    pub fn grid_not_applied(&self) -> Vec<(&'static str, usize)> {
        let Some(st) = self.active() else { return Vec::new() };
        let mut counts: Vec<(&'static str, usize)> = Vec::new();
        let mut add = |why: &'static str, n: usize| match counts.iter_mut().find(|c| c.0 == why) {
            Some(c) => c.1 += n,
            None => counts.push((why, n)),
        };
        for t in format_targets(self) {
            let aligned = alignments(&st.doc, &t).into_iter().filter(|(_, align)| *align != GridAlign::None);
            let paras: Vec<usize> = aligned.map(|(i, _)| i).collect();
            if paras.is_empty() {
                continue;
            }
            match t.cell {
                Some(cell) => add(refused_in(cell), paras.len()),
                None => self.refused_by_frames(&st.doc, t.story, &paras).into_values().for_each(|why| add(why, 1)),
            }
        }
        counts
    }

    /// Of the paragraphs `paras` (ascending) of `story`, those with a line in a frame no grid reaches.
    fn refused_by_frames(&self, d: &Document, story: StoryId, paras: &[usize]) -> BTreeMap<usize, &'static str> {
        let mut out = BTreeMap::new();
        for ft in &self.cache.get(d, story, None).frames {
            let held: Vec<usize> = ft.lines.iter().map(|l| l.para).filter(|p| paras.binary_search(p).is_ok()).collect();
            if held.is_empty() {
                continue;
            }
            if let Some(why) = self.frame_refusal(d, story, ft.frame) {
                for p in held {
                    out.entry(p).or_insert(reason(why));
                }
            }
        }
        out
    }

    fn frame_refusal(&self, d: &Document, story: StoryId, frame: ItemId) -> Option<GridRefusal> {
        let (parent, item) = match d.find(frame) {
            Some(at) => (d.parent_xf(&at), d.item_at(&at)?),
            // Anchored in another story: turned as that story's frame turns it.
            None => (self.cache.placement(d, story, frame).map_or(Affine::IDENTITY, |p| p.xf), d.anchored_item(frame)?),
        };
        designcraft_compose::grid_refusal(d, item, parent * item.xf)
    }
}

/// `result` with `notApplied: [{reason, count}]` where no grid reaches some of the paragraphs.
fn with_not_applied(s: &Session, mut result: Value) -> Value {
    let refused: Vec<Value> = s.grid_not_applied().into_iter().map(|(reason, count)| json!({"reason": reason, "count": count})).collect();
    if !refused.is_empty() {
        if !result.is_object() {
            result = json!({});
        }
        result["notApplied"] = json!(refused);
    }
    result
}

/// The result of a command that set the paragraph attributes `attrs`: with `notApplied` when the
/// grid alignment is one of them.
pub(super) fn report(s: &Session, attrs: &Value, result: Value) -> Value {
    let grid = |key: &String| key.chars().filter(|c| *c != '_').collect::<String>().eq_ignore_ascii_case("gridAlign");
    if attrs.as_object().is_some_and(|o| o.keys().any(grid)) { with_not_applied(s, result) } else { result }
}

/// Type › Align to Grid. A selection that is aligned throughout, First Line Only included, is set
/// free; any other is aligned.
pub(super) fn toggle_cmd(s: &mut Session, p: &Value) -> Result<Value> {
    let on = bool_param(p, "on", "type.toggleGridAlign")?.unwrap_or_else(|| !s.selection_grid_aligned());
    let want = if on { GridAlign::AllLines } else { GridAlign::None };
    // Paragraphs that already are as asked take no undo step.
    if !s.selection_aligns(|align| align == want) {
        format_paras(s, &json!({ "gridAlign": want }))?;
    }
    let d = &s.doc()?.doc;
    let paragraphs: usize = format_targets(s).iter().map(|t| alignments(d, t).len()).sum();
    Ok(with_not_applied(s, json!({ "aligned": on, "paragraphs": paragraphs })))
}
