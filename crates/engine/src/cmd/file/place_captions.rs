//! The captions File › Place makes: at once beside each picture, or with a click of their own after the picture's.

use designcraft_doc::{Document, ItemId, LayerId, Selection, SpreadRef};
use designcraft_geom::Rect;
use serde_json::{Value, json};

use super::{bad, ok};
use crate::cmd::captions::{self, Setup};
use crate::place_cursor::PendingCaption;
use crate::{Result, Session};

/// What to do about a caption for a picture placed.
#[derive(Clone, Debug)]
pub(super) enum Caption {
    None,
    /// Beside the picture, in its undo step.
    Now(Setup),
    /// The next click places it.
    OnClick,
}

impl Caption {
    /// The `caption` parameter of `p`: true or `{text?, position?, …}`, `"click"`, or false; `absent` without it.
    pub(super) fn param(s: &Session, p: &Value, absent: Caption, command: &str) -> Result<Self> {
        let d = &s.doc()?.doc;
        Ok(match p.get("caption") {
            None | Some(Value::Null) => absent,
            Some(Value::Bool(false)) => Caption::None,
            Some(Value::Bool(true)) => Caption::Now(captions::default_setup(d)),
            Some(Value::String(how)) if how == "click" => Caption::OnClick,
            Some(options @ Value::Object(_)) => Caption::Now(captions::setup_param(d, options, command)?),
            Some(_) => return Err(bad(command, "`caption` must be true, false, \"click\" or an object of caption options")),
        })
    }

    /// The caption to add with the picture, and whether the next click places one.
    pub(super) fn split(self) -> (Option<Setup>, bool) {
        match self {
            Caption::None => (None, false),
            Caption::Now(setup) => (Some(setup), false),
            Caption::OnClick => (None, true),
        }
    }

    pub(super) fn wanted(&self) -> bool {
        !matches!(self, Caption::None)
    }

    /// Whether a picture loaded into the place cursor asks for its caption. The cursor keeps no caption options, so
    /// they are refused rather than forgotten.
    pub(super) fn for_cursor(&self, p: &Value, command: &str) -> Result<bool> {
        if p.get("caption").is_some_and(Value::is_object) {
            return Err(bad(command, "caption options apply to a picture placed at once; for one in the place cursor, give them to place.drop"));
        }
        Ok(self.wanted())
    }

    /// Captions that go in with the pictures: a grid has no click for each.
    pub(super) fn at_once(self, d: &Document) -> Option<Setup> {
        match self {
            Caption::None => None,
            Caption::Now(setup) => Some(setup),
            Caption::OnClick => Some(captions::default_setup(d)),
        }
    }
}

/// Adds the captions of `pictures`; their ids.
pub(super) fn add_beside(d: &mut Document, pictures: &[ItemId], setup: &Setup, layer: LayerId, command: &str) -> Result<Vec<ItemId>> {
    let mut made = Vec::with_capacity(pictures.len());
    for id in pictures {
        made.extend(captions::add(d, *id, setup, layer, None, command)?);
    }
    Ok(made)
}

/// What the status line and the result say when a caption in `made` lies over one of `pictures`.
pub(super) fn overlap_note(d: &Document, pictures: &[ItemId], made: &[ItemId]) -> Option<&'static str> {
    let bounds = |ids: &[ItemId]| -> Vec<(SpreadRef, Rect)> { ids.iter().filter_map(|id| captions::object_bounds(d, *id)).collect() };
    let pictures = bounds(pictures);
    bounds(made)
        .iter()
        .any(|(spread, caption)| {
            pictures.iter().any(|(on, picture)| {
                let shared = caption.intersect(*picture);
                on == spread && shared.width() > 0.01 && shared.height() > 0.01
            })
        })
        .then_some("Some captions overlap the next pictures. Use a larger gutter to keep them apart.")
}

/// Has the next click place the caption of picture `id`.
pub(super) fn offer(s: &mut Session, id: ItemId) {
    let Ok(st) = s.doc() else { return };
    let Some((_, b)) = captions::object_bounds(&st.doc, id) else { return };
    let name = st.doc.item(id).and_then(|it| it.graphic()).and_then(|g| st.doc.assets.get(&g.asset)).map(|a| a.name.clone()).unwrap_or_default();
    let height = captions::default_setup(&st.doc).height;
    s.pending_caption = Some(PendingCaption { doc: st.uid, item: id, name, size: (b.width(), height) });
    s.set_tool("placeGun");
}

pub(super) fn pending(s: &Session) -> std::result::Result<(), String> {
    s.waiting_caption().map(|_| ()).ok_or_else(|| "no caption is waiting to be placed".into())
}

/// `place.caption`: the waiting caption in `rect`, or as wide as its picture from x/y, or beside the picture.
pub(super) fn place_caption(s: &mut Session, p: &Value) -> Result<Value> {
    const ID: &str = "place.caption";
    let waiting = s.waiting_caption().cloned().ok_or_else(|| bad(ID, "no caption is waiting to be placed"))?;
    let point = |key: &str| p.get(key).and_then(Value::as_f64);
    let drawn =
        crate::cmd::rect_param(p, "rect").filter(|r| r.width() > designcraft_tools::PLACE_DRAG_MIN && r.height() > designcraft_tools::PLACE_DRAG_MIN);
    let rect = drawn.or_else(|| point("x").zip(point("y")).map(|(x, y)| Rect::new(x, y, x + waiting.size.0, y + waiting.size.1)));
    let spread = crate::cmd::spread_param(p, ID)?;
    let st = s.doc()?;
    if rect.is_some() && st.doc.spread(spread).is_none() {
        return Err(bad(ID, "no such spread"));
    }
    let (layer, setup) = (st.active_layer, captions::default_setup(&st.doc));
    let id = s.edit(|d, sel| {
        let id = captions::add(d, waiting.item, &setup, layer, rect.map(|r| (spread, r)), ID)?.ok_or_else(|| bad(ID, "the picture is gone"))?;
        *sel = Selection::items(vec![id]);
        Ok(id)
    })?;
    s.end_caption();
    Ok(json!({"id": id.0}))
}

/// `place.cancelCaption`: the picture keeps no caption, and the next file is loaded.
pub(super) fn cancel_caption(s: &mut Session, _p: &Value) -> Result<Value> {
    s.end_caption();
    ok()
}
