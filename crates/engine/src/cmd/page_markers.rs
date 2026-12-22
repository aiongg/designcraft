//! The page number and section markers of a story as they show, for agents and scripts: they are
//! derived when the story is composed, so its text doesn't hold them.

use std::collections::HashMap;

use designcraft_compose::{ComposedStory, FrameText};
use designcraft_doc::{FOOTNOTE_REF, ItemId, StoryId, story};
use serde_json::{Value, json};

use super::marks::uint;
use super::{CommandSpec, bad, cmd, has_doc};
use crate::{Result, Session};

const ID: &str = "story.pageMarkers";

pub fn specs() -> Vec<CommandSpec> {
    vec![cmd!(
        query "story.pageMarkers",
        "Page Markers",
        [],
        None,
        "{story?: id (default the story of `frame`, else of the text selection), frame?: id (only the markers set in this frame), page?: page index (a parent page's story: as this page shows it)} → {markers: [{story, frame, pos, kind: \"current\"|\"next\"|\"previous\"|\"section\", text (as shown, empty when nothing shows), tracked: the frame whose neighbour a next or previous marker shows, or null, cell?: {table, row, col}, note?: id (`pos` is in this cell's or footnote's text)}]}, in text order; markers in overset text are left out",
        has_doc,
        page_markers
    )]
}

/// A marker as it is set, in the text of the story, a cell or a footnote.
struct Shown {
    kind: &'static str,
    pos: usize,
    text: String,
    cell: Option<Value>,
    note: Option<u64>,
}

fn kind(c: char) -> Option<&'static str> {
    match c {
        story::PAGE_NUMBER => Some("current"),
        story::NEXT_PAGE_NUMBER => Some("next"),
        story::PREV_PAGE_NUMBER => Some("previous"),
        story::SECTION_MARKER => Some("section"),
        _ => None,
    }
}

fn page_markers(s: &mut Session, p: &Value) -> Result<Value> {
    let st = s.doc()?;
    let d = &st.doc;
    let frame = uint(ID, p, "frame")?.map(ItemId);
    let sid = match (uint(ID, p, "story")?, frame) {
        (Some(id), _) => StoryId(id),
        (None, Some(f)) => {
            let item = d.item(f).or_else(|| d.anchored_item(f));
            item.and_then(|it| it.text_frame()).map(|tf| tf.story).ok_or_else(|| bad(ID, "no such frame"))?
        }
        (None, None) => st.selection.text.map(|t| t.story).ok_or_else(|| bad(ID, "no story"))?,
    };
    let story = d.story(sid).ok_or_else(|| bad(ID, "no story"))?;
    if frame.is_some_and(|f| !story.frames.contains(&f)) {
        return Err(bad(ID, "no such frame"));
    }
    let page = uint(ID, p, "page")?.map(|v| usize::try_from(v).unwrap_or(usize::MAX));
    if page.is_some_and(|page| page >= d.page_count()) {
        return Err(bad(ID, "no such page"));
    }
    let composed = s.cache.get(d, sid, page);
    let mut tracked: HashMap<ItemId, Option<ItemId>> = HashMap::new();
    let mut markers = Vec::new();
    for ft in composed.frames.iter().filter(|ft| frame.is_none_or(|f| ft.frame == f)) {
        for (_, m) in shown_in(ft, &story.text) {
            let follows = matches!(m.kind, "next" | "previous") && page.is_none();
            let tracked = if follows { *tracked.entry(ft.frame).or_insert_with(|| s.cache.tracked_frame(d, sid, ft.frame)) } else { None };
            let mut v = json!({"story": sid.0, "frame": ft.frame.0, "pos": m.pos, "kind": m.kind, "text": m.text, "tracked": tracked.map(|f| f.0)});
            if let Some(cell) = m.cell {
                v["cell"] = cell;
            }
            if let Some(note) = m.note {
                v["note"] = json!(note);
            }
            markers.push(v);
        }
    }
    Ok(json!({ "markers": markers }))
}

/// The markers set in `ft`, a frame of the text `text`, its tables and footnotes included, in
/// text order, each with the offset in `text` it is at (a table's or footnote's: its anchor).
fn shown_in(ft: &FrameText, text: &str) -> Vec<(usize, Shown)> {
    let mut out: Vec<(usize, Shown)> = Vec::new();
    for g in ft.lines.iter().flat_map(|l| &l.glyphs).filter(|g| !g.hidden_text) {
        let shown = g.generated_text.as_deref().unwrap_or_default();
        // A marker's first glyph has the length of its character, the rest have none. A list or
        // footnote label before it is at the same offset, without a length.
        if g.len == 0 {
            if let Some((pos, last)) = out.last_mut()
                && *pos == g.byte
            {
                last.text.push_str(shown);
            }
        } else if let Some(kind) = text.get(g.byte..).and_then(|t| t.chars().next()).and_then(kind) {
            out.push((g.byte, Shown { kind, pos: g.byte, text: shown.to_owned(), cell: None, note: None }));
        }
    }
    for t in &ft.tables {
        for c in &t.cells {
            let cell = json!({"table": t.table, "row": c.row, "col": c.col});
            out.extend(inside(&c.text, &c.source).map(|m| (t.anchor, Shown { cell: m.cell.or_else(|| Some(cell.clone())), ..m })));
        }
    }
    let refs: Vec<usize> = if ft.notes.is_empty() { Vec::new() } else { text.match_indices(FOOTNOTE_REF).map(|(i, _)| i).collect() };
    for n in &ft.notes {
        let at = refs.get(n.index).copied().unwrap_or(text.len());
        out.extend(inside(&n.text, &n.source).map(|m| (at, Shown { note: m.note.or(Some(n.id)), ..m })));
    }
    out.sort_by_key(|(at, _)| *at);
    out
}

/// The markers of a cell's or footnote's composed text.
fn inside<'a>(composed: &'a ComposedStory, text: &'a str) -> impl Iterator<Item = Shown> + 'a {
    composed.frames.iter().flat_map(move |ft| shown_in(ft, text)).map(|(_, m)| m)
}
