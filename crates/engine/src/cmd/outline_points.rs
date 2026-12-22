//! The outlines besides an object's own path that the anchor commands edit: its text wrap outline (`wrap: true`,
//! [`super::wrap_path`]) and the clipping path of its placed graphic (`clip: true`). The first edit of a clipping path
//! makes it a user-modified path; the frame keeps its own.

use std::sync::Arc;

use designcraft_doc::{ClippingKind, Content, Document, Item, ItemId, Selection};
use designcraft_geom::{Affine, PathData};
use serde_json::Value;

use super::anchors::selected_wrap_is_edited;
use super::object::path_editable;
use super::wrap_path::{wrap_off_when_empty, wrap_param, wrap_path_mut};
use super::{bad, clipping::NO_CLIP};
use crate::Result;

/// A point of an outline: its item, subpath and position.
type Point = (ItemId, usize, usize);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum OutlineOf {
    /// The text wrap outline; `content` prefers the placed graphic's wrap.
    Wrap { content: bool },
    /// The placed graphic's clipping path.
    Clip,
}

impl OutlineOf {
    /// The outline `wrap` or `clip` of the parameters `p` names; `None` for the object's own path.
    pub fn param(p: &Value, cmd: &str) -> Result<Option<Self>> {
        let clip = match p.get("clip") {
            None | Some(Value::Null) => false,
            Some(v) => v.as_bool().ok_or_else(|| bad(cmd, "`clip` must be a boolean"))?,
        };
        match (wrap_param(p, cmd)?, clip) {
            (Some(_), true) => Err(bad(cmd, "give either `wrap` or `clip`, not both")),
            (Some(content), false) => Ok(Some(Self::Wrap { content })),
            (None, clip) => Ok(clip.then_some(Self::Clip)),
        }
    }

    /// The outline of `id` to edit, and the transform from the spread to its space.
    pub fn path_mut<'a>(self, d: &'a mut Document, id: ItemId, cmd: &str) -> Result<(&'a mut PathData, Affine)> {
        match self {
            Self::Wrap { content } => wrap_path_mut(d, id, content, cmd),
            Self::Clip => {
                path_editable(d, id, cmd)?;
                let to_spread = clip_xf(d, id).ok_or_else(|| bad(cmd, NO_CLIP))?;
                let Some(Content::Graphic(g)) = d.item_mut(id).map(|it| &mut it.content) else { return Err(bad(cmd, NO_CLIP)) };
                let clip = Arc::make_mut(g.clip.as_mut().ok_or_else(|| bad(cmd, NO_CLIP))?);
                clip.kind = ClippingKind::UserModifiedPath;
                Ok((&mut clip.path, to_spread.inverse()))
            }
        }
    }

    /// The selected points of outlines of this kind.
    pub fn selected(self, sel: &mut Selection) -> &mut Vec<Point> {
        match self {
            Self::Wrap { .. } => &mut sel.wrap_anchors,
            Self::Clip => &mut sel.clip_anchors,
        }
    }

    /// The selected points that follow an edit of the outline of `id`; `None` when they are on its other wrap.
    pub fn followers<'a>(self, d: &Document, id: ItemId, sel: &'a mut Selection) -> Option<&'a mut Vec<Point>> {
        let same = match self {
            Self::Wrap { content } => selected_wrap_is_edited(d, id, content, sel.content),
            Self::Clip => true,
        };
        if same { Some(self.selected(sel)) } else { None }
    }

    /// After points of the outline of `id` were deleted: one left with none is gone, and what it did with it.
    pub fn drop_when_empty(self, d: &mut Document, id: ItemId, sel: &mut Selection) {
        match self {
            Self::Wrap { content } => wrap_off_when_empty(d, id, content, sel),
            Self::Clip => {
                let Some(Content::Graphic(g)) = d.item_mut(id).map(|it| &mut it.content) else { return };
                if g.clip.as_ref().is_some_and(|clip| clip.path.is_empty()) {
                    g.clip = None;
                    sel.clip_anchors.retain(|a| a.0 != id);
                }
            }
        }
    }
}

/// The transform from the space of the graphic `id` shows, in which its clipping path lies, to its spread.
pub(super) fn clip_xf(d: &Document, id: ItemId) -> Option<Affine> {
    let loc = d.find(id)?;
    let it = d.item_at(&loc)?;
    Some(d.parent_xf(&loc) * it.xf * it.graphic()?.xf)
}

/// The points of `points` that are on the clipping path of their item's graphic, once each.
pub(super) fn live_clip_anchors(d: &Document, points: impl IntoIterator<Item = Point>) -> Vec<Point> {
    let mut seen = std::collections::HashSet::new();
    let exists = |(id, si, ai): &Point| {
        let clip = d.item(*id).and_then(Item::graphic).and_then(|g| g.clip.as_deref());
        clip.and_then(|clip| clip.path.subpaths.get(*si)).is_some_and(|sp| *ai < sp.anchors.len())
    };
    points.into_iter().filter(|a| exists(a) && seen.insert(*a)).collect()
}

/// `clipAnchors` of `selection.set`.
pub(super) fn clip_anchors_param(d: &Document, p: &Value) -> Vec<Point> {
    let points = p.get("clipAnchors").and_then(Value::as_array).into_iter().flatten().filter_map(|v| {
        let n = |i: usize| v.get(i).and_then(Value::as_u64).and_then(|n| usize::try_from(n).ok());
        Some((ItemId(v.get(0)?.as_u64()?), n(1)?, n(2)?))
    });
    live_clip_anchors(d, points)
}

#[cfg(test)]
mod tests {
    use designcraft_doc::ClippingPath;
    use designcraft_geom::{Point, SubPath};
    use serde_json::json;

    use super::*;
    use crate::Session;

    /// A picture at half its size in a frame, turned, with a square clipping path of its middle.
    fn clipped() -> (Session, ItemId) {
        let mut s = Session::new();
        s.execute("file.new", &json!({})).unwrap();
        let png = designcraft_images::png_from_rgba(40, 40, vec![90; 40 * 40 * 4]).unwrap();
        let id = s.execute("frame.create", &json!({"rect": [100, 100, 120, 120]})).unwrap()["id"].as_u64().unwrap();
        s.execute("file.place", &json!({"base64": crate::cmd::base64_encode(&png), "name": "a.png", "frame": id})).unwrap();
        s.execute("transform.rotate", &json!({"ids": [id], "angle": 30})).unwrap();
        let id = ItemId(id);
        s.edit(|d, _| {
            let Some(Content::Graphic(g)) = d.item_mut(id).map(|it| &mut it.content) else { panic!("no graphic") };
            let (w, h) = g.size;
            let square = [(0.25, 0.25), (0.75, 0.25), (0.75, 0.75), (0.25, 0.75)].map(|(x, y)| Point::new(x * w, y * h));
            g.clip = Some(Arc::new(ClippingPath::new(ClippingKind::DetectEdges, PathData::single(SubPath::polyline(&square, true)))));
            Ok(())
        })
        .unwrap();
        (s, id)
    }

    fn item(s: &Session, id: ItemId) -> Item {
        s.doc().unwrap().doc.item(id).unwrap().clone()
    }

    /// The points of the clipping path on the spread.
    fn points(s: &Session, id: ItemId) -> Vec<Point> {
        let m = clip_xf(&s.doc().unwrap().doc, id).unwrap();
        item(s, id).graphic().unwrap().clip.as_ref().map(|clip| clip.path.anchors().map(|(_, _, a)| m * a.p).collect()).unwrap_or_default()
    }

    /// Moving, adding, converting and deleting points edit the clipping path where it lies on the page, one undo step each;
    /// the frame's own path stays, and the selected points stay the same ones.
    #[test]
    fn anchor_commands_edit_the_clip_and_not_the_frame() {
        let (mut s, id) = clipped();
        let (frame, before) = (item(&s, id).path, points(&s, id));
        s.execute("selection.set", &json!({"clipAnchors": [[id.0, 0, 2], [id.0, 0, 2], [id.0, 0, 9]]})).unwrap();
        let selected = |s: &Session| s.doc().unwrap().selection.clip_anchors.clone();
        assert_eq!((selected(&s), s.doc().unwrap().selection.items.clone()), (vec![(id, 0, 2)], vec![id]));
        s.execute("path.moveAnchors", &json!({"id": id.0, "anchors": [[0, 0]], "dx": 7, "dy": -3, "clip": true})).unwrap();
        let moved = points(&s, id)[0] - before[0];
        assert!((moved.x - 7.0).abs() < 1e-6 && (moved.y + 3.0).abs() < 1e-6, "{moved:?}");
        assert_eq!(item(&s, id).graphic().unwrap().clip.as_ref().unwrap().kind, ClippingKind::UserModifiedPath);
        let middle = before[1].midpoint(before[2]);
        let added = s.execute("path.addAnchor", &json!({"id": id.0, "at": [middle.x, middle.y], "clip": true})).unwrap();
        assert_eq!((added["anchor"].as_u64(), points(&s, id).len(), selected(&s)), (Some(2), 5, vec![(id, 0, 3)]));
        s.execute("path.convertAnchor", &json!({"id": id.0, "subpath": 0, "anchor": 2, "clip": true})).unwrap();
        assert!(item(&s, id).graphic().unwrap().clip.as_ref().unwrap().path.subpaths[0].anchors[2].has_out());
        s.execute("path.deleteAnchor", &json!({"id": id.0, "subpath": 0, "anchor": 2, "clip": true})).unwrap();
        assert_eq!((points(&s, id).len(), selected(&s)), (4, vec![(id, 0, 2)]));
        // Delete takes the selected point, not the object.
        s.execute("edit.clear", &json!({})).unwrap();
        assert_eq!((points(&s, id).len(), item(&s, id).path), (3, frame));
        for _ in 0..5 {
            s.execute("edit.undo", &json!({})).unwrap();
        }
        assert_eq!(points(&s, id), before);
        assert_eq!(item(&s, id).graphic().unwrap().clip.as_ref().unwrap().kind, ClippingKind::DetectEdges);
        // With its last points the clipping path goes, and the picture shows whole.
        let all: Vec<Value> = (0..4).map(|i| json!([id.0, 0, i])).collect();
        s.execute("path.deletePoints", &json!({"points": all, "clip": true})).unwrap();
        assert!(item(&s, id).graphic().unwrap().clip.is_none());
        assert!(s.execute("path.moveAnchors", &json!({"id": id.0, "anchors": [[0, 0]], "dx": 1, "dy": 1, "clip": true})).is_err());
    }
}
