//! `links.goTo`: select where a link shows, on a page or in text.

use std::sync::Arc;

use designcraft_compose::{Cache, FrameText};
use designcraft_doc::{AnchoredObject, AnchoredSel, AssetId, CellAddr, Document, ItemId, Selection, Story, StoryId, TABLE_LOOKUP_DEPTH};
use serde_json::{Value, json};

use super::{LinkSelector, anchored_host, laid_out_in, link_selector, shown, uses};
use crate::cmd::{anchored::check_unlocked, bad};
use crate::{Result, Session};

const ID: &str = "links.goTo";

/// Anchoring can't loop; the limit only bounds a damaged document.
const MAX_HOSTS: usize = 64;

/// What Go To selects.
struct Target {
    selection: Selection,
    ids: Vec<ItemId>,
    /// The frame an anchored object shows in.
    frame: Option<ItemId>,
    overset: bool,
}

impl Target {
    fn items(ids: Vec<ItemId>) -> Self {
        Target { selection: Selection::items(ids.clone()), ids, frame: None, overset: false }
    }
}

pub(super) fn go_to(s: &mut Session, p: &Value) -> Result<Value> {
    let selector = link_selector(p, ID)?;
    let d = &s.doc()?.doc;
    let target = match selector {
        LinkSelector::Story(sid) => Target::items(d.story(sid).ok_or_else(|| bad(ID, "no such story"))?.frames.clone()),
        LinkSelector::Item(id) => {
            let on_spread = d.item(id);
            let it = on_spread.or_else(|| d.anchored_item(id)).ok_or_else(|| bad(ID, "no such item"))?;
            if it.graphic().is_none() {
                return Err(bad(ID, "item is not a placed graphic"));
            }
            if on_spread.is_some() { Target::items(vec![id]) } else { in_text(s, id)? }
        }
        LinkSelector::Asset(aid) => match uses(d, aid) {
            ids if !ids.is_empty() => Target::items(ids),
            _ => in_text(s, first_in_text(d, &s.cache, aid).ok_or_else(|| bad(ID, "the graphic isn't placed"))?)?,
        },
    };
    if target.ids.is_empty() {
        return Err(bad(ID, "the graphic isn't placed"));
    }
    let mut out = json!({"ids": target.ids.iter().map(|i| i.0).collect::<Vec<_>>()});
    if let Some(frame) = target.frame {
        out["frame"] = json!(frame.0);
    }
    if target.overset {
        out["overset"] = Value::Bool(true);
    }
    let st = s.doc_mut()?;
    st.selection = target.selection;
    st.bump_revision();
    Ok(out)
}

/// The placement in text to go to for a graphic that is on no spread: the first one laid out,
/// else the first.
fn first_in_text(d: &Document, cache: &Cache, aid: AssetId) -> Option<ItemId> {
    let shown = shown(d, cache, aid);
    let laid_out = shown.iter().find(|u| u.page.is_some()).or(shown.first()).map(|u| u.item.id);
    // Those in table cells and notes.
    laid_out.or_else(|| d.anchored_items().into_iter().find_map(|(_, it)| it.graphic().is_some_and(|g| g.asset == aid).then_some(it.id)))
}

/// What to select for the graphic `id` anchored in text: the anchored object itself, or where the
/// Selection tool couldn't have selected that, the frame on a spread that shows it. In overset
/// text, a frame of its story.
fn in_text(s: &Session, id: ItemId) -> Result<Target> {
    let d = &s.doc()?.doc;
    let sel = anchored_sel(d, id);
    if let Some(sel) = sel
        && let Some(host) = host_of(d, &s.cache, sel)
        && let Some(frame) = spread_frame(d, &s.cache, host)
    {
        let footnote = sel.cell.is_some_and(|c| c.footnote_id().is_some());
        if frame == host && !footnote && check_unlocked(s, sel, ID).is_ok() {
            let selection = Selection { anchored: Some(sel), ..Default::default() };
            return Ok(Target { selection, ids: vec![id], frame: Some(frame), overset: false });
        }
        return Ok(Target::items(vec![frame]));
    }
    let story = match sel {
        Some(sel) => Some(sel.story),
        None => d.anchored_items().into_iter().find_map(|(owner, it)| (it.id == id).then_some(owner)),
    };
    let frame = story.and_then(|sid| story_frame(d, &s.cache, sid)).ok_or_else(|| bad(ID, "the graphic's text is in no frame"))?;
    // Without a place in the text there is nothing to say whether that is laid out.
    Ok(Target { overset: sel.is_some(), ..Target::items(vec![frame]) })
}

/// The anchored object that is item `id` or a group holding it.
fn anchored_sel(d: &Document, id: ItemId) -> Option<AnchoredSel> {
    d.stories.iter().find_map(|(story, st)| {
        let (cell, index) = object_in(st, id, 0)?;
        Some(AnchoredSel { story: *story, index, cell })
    })
}

/// Where in `st` that object is: its cell or footnote, if any, and its index there.
fn object_in(st: &Story, id: ItemId, depth: usize) -> Option<(Option<CellAddr>, usize)> {
    let index_in = |objects: &[Arc<AnchoredObject>]| {
        objects.iter().position(|o| {
            let mut found = false;
            o.item.walk(&mut |i| found |= i.id == id);
            found
        })
    };
    if let Some(k) = index_in(&st.objects) {
        return Some((None, k));
    }
    if depth >= TABLE_LOOKUP_DEPTH {
        return None;
    }
    let in_cells = st.tables.iter().find_map(|(table, t)| {
        (0..t.nrows()).flat_map(|row| (0..t.ncols()).map(move |col| (row, col))).find_map(|(row, col)| {
            let (inner, k) = object_in(&t.cell(row, col)?.text, id, depth + 1)?;
            Some((Some(inner.unwrap_or(CellAddr { table: *table, row, col })), k))
        })
    });
    // A footnote is addressed in its story, not in a cell of it.
    let notes = if depth == 0 { st.notes.as_slice() } else { &[] };
    in_cells.or_else(|| notes.iter().find_map(|n| Some((Some(CellAddr::footnote(n.id)), index_in(&n.text.objects)?))))
}

/// The frame laying out the anchored object `sel`; `None` when it is overset.
fn host_of(d: &Document, cache: &Cache, sel: AnchoredSel) -> Option<ItemId> {
    let cs = cache.get(d, sel.story, None);
    let Some(cell) = sel.cell else { return laid_out_in(&cs, sel.index).map(|(frame, _)| frame) };
    let shows = |ft: &&FrameText| match cell.footnote_id() {
        Some(note) => ft.notes.iter().any(|n| n.id == note && laid_out_in(&n.text, sel.index).is_some()),
        None => cell_shows(ft, cell, sel.index, 0),
    };
    cs.frames.iter().find(shows).map(|ft| ft.frame)
}

/// Whether a table in `ft`, or one nested in its cells, shows object `index` of `cell`.
fn cell_shows(ft: &FrameText, cell: CellAddr, index: usize, depth: usize) -> bool {
    depth < TABLE_LOOKUP_DEPTH
        && ft.tables.iter().any(|t| {
            t.cells.iter().filter(|c| c.graphic.is_none()).any(|c| {
                let here = (t.table, c.row, c.col) == (cell.table, cell.row, cell.col);
                c.text
                    .frames
                    .first()
                    .is_some_and(|inner| (here && inner.objects.iter().any(|o| o.index == index)) || cell_shows(inner, cell, index, depth + 1))
            })
        })
}

/// The frame on a spread that shows `frame`: itself, or through any number of anchored hosts;
/// `None` when one of those is overset.
fn spread_frame(d: &Document, cache: &Cache, frame: ItemId) -> Option<ItemId> {
    let mut id = frame;
    for _ in 0..MAX_HOSTS {
        if d.item(id).is_some() {
            return Some(id);
        }
        id = anchored_host(d, cache, id)?;
    }
    None
}

/// The last frame of `story` that shows on a spread, which its overset text would follow; for a
/// story whose frames are themselves in overset text, one of the story that holds them.
fn story_frame(d: &Document, cache: &Cache, story: StoryId) -> Option<ItemId> {
    let mut sid = story;
    for _ in 0..MAX_HOSTS {
        let frames = &d.story(sid)?.frames;
        if let Some(frame) = frames.iter().rev().find_map(|f| spread_frame(d, cache, *f)) {
            return Some(frame);
        }
        let last = *frames.last()?;
        sid = d.anchored_items().into_iter().find_map(|(owner, it)| (it.id == last).then_some(owner))?;
    }
    None
}
