//! Where a page shows its parent's items: moved from the parent's own place, on that page alone.

use std::sync::Arc;

use designcraft_doc::Document;

use super::adjust::parse_bool_param;
use super::{CommandSpec, Result, Session, Value, bad, cmd, has_doc, json};

const ID: &str = "layout.parentOffset";

/// The farthest a page's parent items may be moved along either axis, in points.
const MAX_OFFSET: f64 = 100_000.0;

pub(super) fn specs() -> Vec<CommandSpec> {
    vec![cmd!(
        "layout.parentOffset",
        "Parent Position",
        [],
        None,
        "{pages: [1-based], x?: pt, y?: pt (where the parent's items show, right of and below their place on the parent), dx?: pt, dy?: pt (from where they show now), reset?: bool (back to their place)} → {pages: how many, offsets: [[x, y] of each page]} — moves everything the pages show of their parent, on these pages alone; the parent and its other pages stay as they are; ±100000 pt; refused for a page without a parent, except to reset it",
        has_doc,
        parent_offset
    )]
}

/// What happens to the offset along one axis.
#[derive(Clone, Copy)]
enum Move {
    Keep,
    To(f64),
    By(f64),
}

impl Move {
    fn parse(p: &Value, to: &str, by: &str) -> Result<Move> {
        let number = |key: &str| match p.get(key) {
            None | Some(Value::Null) => Ok(None),
            Some(v) => v.as_f64().filter(|n| n.is_finite()).map(Some).ok_or_else(|| bad(ID, format!("{key}: a number of points"))),
        };
        match (number(to)?, number(by)?) {
            (Some(_), Some(_)) => Err(bad(ID, format!("give {to} or {by}, not both"))),
            (Some(v), None) => Ok(Move::To(v)),
            (None, Some(v)) => Ok(Move::By(v)),
            (None, None) => Ok(Move::Keep),
        }
    }

    fn applied_to(self, now: f64) -> f64 {
        match self {
            Move::Keep => now,
            Move::To(v) => v,
            Move::By(v) => now + v,
        }
    }
}

fn parent_offset(s: &mut Session, p: &Value) -> Result<Value> {
    let d = &s.doc()?.doc;
    let count = d.page_count();
    let list = p.get("pages").and_then(Value::as_array).filter(|a| !a.is_empty()).ok_or_else(|| bad(ID, "pages: a list of page numbers from 1"))?;
    let mut pages = Vec::with_capacity(list.len());
    for v in list {
        let page = v.as_u64().and_then(|n| usize::try_from(n).ok()).filter(|n| (1..=count).contains(n));
        let page = page.ok_or_else(|| bad(ID, format!("pages: no page {v} (1 to {count})")))?;
        if !pages.contains(&(page - 1)) {
            pages.push(page - 1);
        }
    }
    let axes = [Move::parse(p, "x", "dx")?, Move::parse(p, "y", "dy")?];
    let reset = parse_bool_param(ID, p, "reset")?.unwrap_or(false);
    let moves = axes.iter().any(|m| !matches!(m, Move::Keep));
    if reset == moves {
        return Err(bad(ID, if reset { "reset takes no x, y, dx or dy" } else { "give x, y, dx, dy or reset" }));
    }
    let mut offsets = Vec::with_capacity(pages.len());
    for &page in &pages {
        let Some(pg) = d.page(page) else { continue };
        if !reset && pg.parent.and_then(|id| d.parent_index(id)).is_none() {
            return Err(bad(ID, format!("page {} has no parent page", s.page_label(page))));
        }
        let now = pg.parent_shift();
        let to = if reset { [0.0; 2] } else { [axes[0].applied_to(now.x), axes[1].applied_to(now.y)] };
        if to.iter().any(|v| v.abs() > MAX_OFFSET) {
            return Err(bad(ID, format!("page {}: a parent's items move at most {MAX_OFFSET} pt", s.page_label(page))));
        }
        offsets.push(to);
    }
    s.edit(|d, _| {
        for (&page, &offset) in pages.iter().zip(&offsets) {
            set_parent_offset(d, page, offset);
        }
        Ok(json!({"pages": pages.len(), "offsets": offsets}))
    })
}

/// Moves what page `page` shows of its parent to `offset`. Everything that depends on where a page shows its parent's
/// items changes here.
fn set_parent_offset(d: &mut Document, page: usize, offset: [f64; 2]) {
    let Some((si, pi)) = d.page_loc(page) else { return };
    if let Some(pg) = d.spreads.get_mut(si).map(Arc::make_mut).and_then(|sp| sp.pages.get_mut(pi)) {
        pg.parent_offset = offset;
    }
}
