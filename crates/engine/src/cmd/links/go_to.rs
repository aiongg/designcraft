//! `links.goTo`: select where a link shows, on a page or in text.

use std::sync::Arc;

use designcraft_doc::{AnchoredObject, AnchoredSel, AssetId, CellAddr, Document, ItemId, Selection, Story, StoryId, TABLE_LOOKUP_DEPTH};
use serde_json::{Value, json};

use super::places::Places;
use super::{LinkSelector, link_selector, uses};
use crate::cmd::{anchored::check_unlocked, bad};
use crate::{Result, Session};

const ID: &str = "links.goTo";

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
            if on_spread.is_some() { Target::items(vec![id]) } else { in_text(s, &mut Places::of(d, &s.cache), id)? }
        }
        LinkSelector::Asset(aid) => match uses(d, aid) {
            ids if !ids.is_empty() => Target::items(ids),
            _ => first_in_text(s, aid)?,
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

/// Where to go for a graphic that is on no spread: its first placement in text that is laid out,
/// else the first. The picture of a graphic cell can't be selected: the frame showing it is.
fn first_in_text(s: &Session, aid: AssetId) -> Result<Target> {
    let places = &mut Places::of(&s.doc()?.doc, &s.cache);
    let shown = places.shown(aid);
    let Some(u) = shown.iter().find(|u| u.on_spread.is_some()).or(shown.first()) else { return Err(bad(ID, "the graphic isn't placed")) };
    match (u.item, u.on_spread) {
        (Some(it), _) => in_text(s, places, it.id),
        (None, Some(frame)) => Ok(Target::items(vec![frame])),
        (None, None) => overset(places, u.story),
    }
}

/// What to select for the graphic `id` anchored in text: the anchored object itself, or where the
/// Selection tool couldn't have selected that, the frame on a spread that shows it. In overset
/// text, a frame of its story.
fn in_text(s: &Session, places: &mut Places, id: ItemId) -> Result<Target> {
    let host = places.host_of(id).map(|(host, _)| host);
    let Some((host, frame)) = host.and_then(|host| Some((host, places.on_spread(host)?.0))) else {
        let owners = places.owners(id);
        return overset(places, owners);
    };
    let selectable = |sel: &AnchoredSel| frame == host && sel.cell.is_none_or(|c| c.footnote_id().is_none());
    if let Some(sel) = anchored_sel(&s.doc()?.doc, id).filter(selectable)
        && check_unlocked(s, sel, ID).is_ok()
    {
        let selection = Selection { anchored: Some(sel), ..Default::default() };
        return Ok(Target { selection, ids: vec![id], frame: Some(frame), overset: false });
    }
    Ok(Target::items(vec![frame]))
}

/// A frame of one of `stories`, for a graphic their text holds without laying it out.
fn overset(places: &mut Places, stories: impl IntoIterator<Item = StoryId>) -> Result<Target> {
    let frame = stories.into_iter().find_map(|sid| places.story_frame(sid));
    let frame = frame.ok_or_else(|| bad(ID, "the graphic's text is in no frame"))?;
    Ok(Target { overset: true, ..Target::items(vec![frame]) })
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
