//! Type › Insert Special Character › Markers › Jump Line: a small text frame at the edge of a
//! threaded frame that says on which page its story goes on or comes from.
//!
//! The frame holds the page-number marker of the next or previous frame, never a number. What the
//! marker shows, and which story it follows, is composition's business: the frame touches the one it
//! tells about, and that is all this command arranges.

use designcraft_doc::story::{NEXT_PAGE_NUMBER, PREV_PAGE_NUMBER};
use designcraft_doc::{Align, Document, ItemId, LayerId, ParaAttrs, ParaFormat, Selection, SpreadRef, TextFrameOptions};
use designcraft_geom::{Rect, shapes};
use serde_json::{Value, json};

use super::{CommandSpec, bad, cmd, has_doc, id_param, str_param};
use crate::{Result, Session};

const CMD: &str = "text.jumpLine";

pub fn specs() -> Vec<CommandSpec> {
    vec![cmd!(
        "text.jumpLine",
        "Jump Line",
        [],
        None,
        "{kind: on|from, frame?: id, text?} — makes a jump line for a threaded text frame (default: the selected one): a text frame that touches it and holds `text` (default: Continued on page, Continued from page) and the Next Page Number marker (`on`: under the frame, at its right edge) or the Previous Page Number marker (`from`: over the frame, at its left edge). Where the page has no room there, it goes just inside the frame's edge. It takes the document's default paragraph style, is not threaded and becomes the selection. Fails on a frame with no next (`on`) or previous (`from`) frame. → {id, story}",
        has_doc,
        jump_line
    )]
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    On,
    From,
}

fn jump_line(s: &mut Session, p: &Value) -> Result<Value> {
    let kind = match p.get("kind").and_then(Value::as_str) {
        Some("on") => Kind::On,
        Some("from") => Kind::From,
        _ => return Err(bad(CMD, "kind must be on or from")),
    };
    let st = s.doc()?;
    let selected = || <[ItemId; 1]>::try_from(st.selection.items.as_slice()).ok().map(|[id]| id);
    let frame = id_param(p, "frame").or_else(selected);
    let (spread, layer, tracked) = tracked(&st.doc, frame, kind)?;
    // Payload markers mean nothing without the story they come from.
    let typed = str_param(p, "text").map(|t| t.chars().filter(|c| !c.is_control() && !designcraft_doc::is_story_marker(*c)).collect::<String>());
    let text = match kind {
        Kind::On => format!("{}{NEXT_PAGE_NUMBER}", typed.as_deref().unwrap_or("Continued on page ")),
        Kind::From => format!("{}{PREV_PAGE_NUMBER}", typed.as_deref().unwrap_or("Continued from page ")),
    };
    s.edit(|d, sel| {
        let para = ParaFormat {
            style: d.styles.default_paragraph.clone(),
            para: ParaAttrs { align: Some(if kind == Kind::On { Align::Right } else { Align::Left }), ..Default::default() },
            ..Default::default()
        };
        // Set as wide as the tracked frame with height to spare, then cut to the text.
        let widest = tracked.width();
        let place = |w: f64, h: f64| jump_rect(d, spread, tracked, kind, w, h);
        let (first, tall) = (place(widest, MEASURING_HEIGHT), place(widest, MIN_HEIGHT));
        let (id, story) = d.add_text_frame(spread, first, layer, &text, para)?;
        if let Some(it) = d.item_mut(id)
            && let Some(tf) = it.text_frame_mut()
        {
            // Not the insets, columns or auto-size the default text frame style may set.
            tf.options = TextFrameOptions::default();
        }
        let r = size_of_text(d, id, story, widest).map_or(tall, |(w, h)| jump_rect(d, spread, tracked, kind, w, h));
        if let Some(it) = d.item_mut(id) {
            it.path = shapes::rectangle(r);
        }
        *sel = Selection::items(vec![id]);
        Ok(json!({"id": id.0, "story": story.0}))
    })
}

/// Height the text is composed in to measure it: more than any line of type takes.
const MEASURING_HEIGHT: f64 = 4000.0;
/// The least height, also of a line whose font can't be set.
const MIN_HEIGHT: f64 = 12.0;

/// The spread and layer of the frame the jump line is for, and its bounds there. Refuses one the
/// story doesn't go on from, or come to, as `kind` asks.
fn tracked(d: &Document, frame: Option<ItemId>, kind: Kind) -> Result<(SpreadRef, LayerId, Rect)> {
    let none = || bad(CMD, "select a text frame");
    let id = frame.ok_or_else(none)?;
    let it = d.item(id).filter(|it| it.is_text_frame()).ok_or_else(none)?;
    let loc = d.find(id).ok_or_else(none)?;
    let (next, prev) = (d.next_frame(id), d.prev_frame(id));
    if next.is_none() && prev.is_none() {
        return Err(bad(CMD, "the frame is not threaded to another frame"));
    }
    match kind {
        Kind::On if next.is_none() => return Err(bad(CMD, "no frame follows this one")),
        Kind::From if prev.is_none() => return Err(bad(CMD, "no frame comes before this one")),
        _ => {}
    }
    if d.layer(it.layer).is_none_or(|l| l.locked || !l.visible) {
        return Err(bad(CMD, "the layer is locked or hidden"));
    }
    let bounds = (d.parent_xf(&loc) * it.xf).transform_rect_bbox(it.inner_bounds());
    Ok((loc.spread, it.layer, super::finite_rect(CMD, bounds)?))
}

/// A frame of `w` × `h` at the edge of `tracked`: under its bottom edge at the right (`On`) or
/// over its top edge at the left (`From`). Without room for it on the page, inside that edge.
fn jump_rect(d: &Document, spread: SpreadRef, tracked: Rect, kind: Kind, w: f64, h: f64) -> Rect {
    let page_height = d.spread(spread).and_then(|sp| sp.pages.get(sp.page_at_x(tracked.center().x)?)).map_or(f64::INFINITY, |pg| pg.height);
    match kind {
        Kind::On => {
            let y = if tracked.y1 + h <= page_height { tracked.y1 } else { tracked.y1 - h };
            Rect::new(tracked.x1 - w, y, tracked.x1, y + h)
        }
        Kind::From => {
            let y = if tracked.y0 - h >= 0.0 { tracked.y0 - h } else { tracked.y0 };
            Rect::new(tracked.x0, y, tracked.x0 + w, y + h)
        }
    }
}

/// Width and height the text of `frame` needs, at most `widest` wide. The width leaves room for a
/// page number that grows by a digit or two. `None` when no line fits even there.
fn size_of_text(d: &Document, frame: ItemId, story: designcraft_doc::StoryId, widest: f64) -> Option<(f64, f64)> {
    let cs = designcraft_compose::compose_story(d, story, &Default::default());
    let ft = cs.frame(frame).filter(|_| !cs.is_overset())?;
    let line_width = |l: &designcraft_compose::Line| l.end_x - l.glyphs.iter().map(|g| g.x).fold(l.end_x, f64::min);
    let text = ft.lines.iter().map(line_width).fold(0.0, f64::max);
    let spare = ft.lines.iter().map(|l| l.ascent).fold(0.0, f64::max);
    let height = (ft.content_height + 0.5).max(MIN_HEIGHT);
    let width = if ft.lines.len() > 1 { widest } else { (text + spare).min(widest) };
    (width.is_finite() && height.is_finite() && width > 0.0).then_some((width, height))
}
