//! The clipping path of a selected placed graphic as the Direct Selection, Pen and anchor tools edit it, through the
//! anchor commands with `clip: true`, and what tells its points from those of an object's own path and of its text wrap
//! outline. A clipping path takes part only while the graphic itself is selected; the object's own path and its wrap
//! come first wherever they are under the pointer too.

use designcraft_doc::{ItemId, SpreadRef};
use designcraft_geom::{Affine, PathData, Point};
use serde_json::{Value, json};

use crate::ToolContext;
use crate::select::path_anchor_at;
use crate::wrap_anchors::{wrap_anchor_spread_point, wrap_params};

/// Whose points a tool has hold of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PointsOf {
    /// The item's own path.
    Path,
    /// Its text wrap outline ([`crate::wrap_anchors`]).
    Wrap,
    /// The clipping path of the graphic it shows.
    Clip,
}

impl PointsOf {
    /// The selected points of this kind.
    pub fn selected<'a>(self, cx: &ToolContext<'a>) -> &'a [(ItemId, usize, usize)] {
        match self {
            Self::Path => &cx.selection.anchors,
            Self::Wrap => &cx.selection.wrap_anchors,
            Self::Clip => &cx.selection.clip_anchors,
        }
    }

    /// The parameter of `selection.set` that takes them.
    pub fn selection_key(self) -> &'static str {
        match self {
            Self::Path => "anchors",
            Self::Wrap => "wrapAnchors",
            Self::Clip => "clipAnchors",
        }
    }

    /// The anchor commands' parameters `p`, aimed at these points.
    pub fn params(self, cx: &ToolContext, mut p: Value) -> Value {
        match self {
            Self::Path => p,
            Self::Wrap => wrap_params(cx, p),
            Self::Clip => {
                p["clip"] = json!(true);
                p
            }
        }
    }

    /// The spread holding item `id`, and its point (`si`, `ai`) in that spread's coordinates.
    pub fn spread_point(self, cx: &ToolContext, id: u64, si: usize, ai: usize) -> Option<(SpreadRef, Point)> {
        match self {
            Self::Path => crate::select::anchor_spread_point(cx, id, si, ai),
            Self::Wrap => wrap_anchor_spread_point(cx, id, si, ai),
            Self::Clip => {
                let id = ItemId(id);
                let spread = cx.doc.find(id)?.spread;
                let (path, m) = clip_path(cx, id)?;
                Some((spread, cx.layout.xf(spread).inverse() * (m * path.subpaths.get(si)?.anchors.get(ai)?.p)))
            }
        }
    }
}

/// The clipping path of the graphic item `id` shows, while the graphic is what is selected, and the transform from its
/// space to the canvas.
pub fn clip_path<'a>(cx: &ToolContext<'a>, id: ItemId) -> Option<(&'a PathData, Affine)> {
    let it = cx.doc.item(id).filter(|_| cx.selection.content)?;
    let g = it.graphic()?;
    let clip = g.clip.as_ref().filter(|clip| !clip.path.is_empty())?;
    Some((&clip.path, cx.item_canvas_xf(id)? * it.xf * g.xf))
}

/// A clipping path anchor of one of `ids` under canvas point `p`, or a direction handle Direct Selection shows: (item,
/// subpath, anchor, handle).
pub fn clip_anchor_at(cx: &ToolContext, ids: &[ItemId], p: Point) -> Option<(u64, usize, usize, Option<&'static str>)> {
    let tol = cx.tol(5.0);
    ids.iter().find_map(|&id| {
        let (path, m) = clip_path(cx, id)?;
        let (si, ai, h) = path_anchor_at(path, m, p, tol, |si, ai| cx.selection.clip_anchors.contains(&(id, si, ai)))?;
        Some((id.0, si, ai, h))
    })
}

/// The first of `ids` whose clipping path passes within 5 screen pixels of canvas point `p`.
pub fn clip_segment_at(cx: &ToolContext, ids: &[ItemId], p: Point) -> Option<ItemId> {
    ids.iter().copied().find(|&id| {
        let Some((path, m)) = clip_path(cx, id) else { return false };
        path.transformed(m).nearest(p).is_some_and(|n| n.4 <= cx.tol(5.0))
    })
}

/// A point or handle of a text wrap outline of `ids` at `p`, else of a clipping path, and which it is.
pub fn outline_anchor_at(cx: &ToolContext, ids: &[ItemId], p: Point) -> Option<((u64, usize, usize, Option<&'static str>), PointsOf)> {
    let wrap = crate::wrap_anchors::wrap_anchor_at(cx, ids, p).map(|hit| (hit, PointsOf::Wrap));
    wrap.or_else(|| clip_anchor_at(cx, ids, p).map(|hit| (hit, PointsOf::Clip)))
}

/// The first of `ids` whose text wrap outline runs by `p`, else whose clipping path does, and which it is.
pub fn outline_segment_at(cx: &ToolContext, ids: &[ItemId], p: Point) -> Option<(ItemId, PointsOf)> {
    let wrap = crate::wrap_anchors::wrap_segment_at(cx, ids, p).map(|id| (id, PointsOf::Wrap));
    wrap.or_else(|| clip_segment_at(cx, ids, p).map(|id| (id, PointsOf::Clip)))
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use designcraft_compose::Cache;
    use designcraft_doc::build::NewDocument;
    use designcraft_doc::{AssetId, ClippingKind, ClippingPath, Content, Document, Graphic, Item, Selection, Shape};
    use designcraft_geom::{Rect, SubPath, Unit, shapes};

    use super::*;
    use crate::{Action, CanvasLayout, PointerEvent, PointerKind, SnapView, ToolKey, create};

    /// With the graphic itself selected every point tool takes the clipping path's points and segments, and the keys act on
    /// the selected ones; the frame's own path comes first where both are, and is all there is while the frame is selected.
    #[test]
    fn point_tools_edit_the_clip_of_a_selected_graphic() {
        let mut d = Document::new(&NewDocument::default());
        let id = ItemId(d.alloc());
        let mut item = Item::new(id, d.default_layer(), Shape::Rectangle, shapes::rectangle(Rect::new(100.0, 100.0, 300.0, 300.0)));
        // Placed at twice its size; one corner of the clip lies on the frame's own.
        let clip = [(0.0, 0.0), (80.0, 20.0), (80.0, 80.0), (20.0, 80.0)].map(|(x, y)| Point::new(x, y));
        let clip = ClippingPath::new(ClippingKind::DetectEdges, PathData::single(SubPath::polyline(&clip, true)));
        item.content = Content::Graphic(Graphic {
            transparency: Default::default(),
            layer_options: None,
            asset: AssetId(1),
            size: (100.0, 100.0),
            xf: Affine::translate((100.0, 100.0)) * Affine::scale(2.0),
            clip: Some(Arc::new(clip)),
            auto_fit: Default::default(),
            fit_align: 4,
            content_aware: false,
            center_in_frame: false,
            display: Default::default(),
            crop: [0.0; 4],
            wrap: Default::default(),
            fill: Default::default(),
            color: None,
        });
        d.insert_item(SpreadRef::Doc(0), item, None).unwrap();
        let (cache, layout) = (Cache::new(), CanvasLayout::new(&d, false));
        let content = Selection { content: true, ..Selection::items(vec![id]) };
        let frame = Selection::items(vec![id]);
        let cx = |selection| ToolContext {
            doc: &d,
            selection,
            cache: &cache,
            layout: &layout,
            zoom: 1.0,
            layer: d.default_layer(),
            snap: SnapView::OFF,
            unit: Unit::Points,
            stroke_in_front: false,
            loaded: None,
        };
        let off = layout.xf(SpreadRef::Doc(0)).translation();
        let event = |kind, (x, y): (f64, f64)| PointerEvent::new(kind, x + off.x, y + off.y);
        // The point commands of a drag from `at`, each with whether it is about the clip.
        let commands = |tool: &str, selection, at: (f64, f64)| {
            let (mut tool, cx) = (create(tool), cx(selection));
            let mut out = tool.pointer(&cx, &event(PointerKind::Down, at));
            out.extend(tool.pointer(&cx, &event(PointerKind::Drag, (at.0 + 20.0, at.1 + 10.0))));
            out.extend(tool.pointer(&cx, &event(PointerKind::Up, (at.0 + 20.0, at.1 + 10.0))));
            let command = |action: Action| match action {
                Action::Exec(command, p) | Action::Preview(command, p) if command.starts_with("path.") => Some((command, p["clip"] == true)),
                _ => None,
            };
            out.into_iter().filter_map(command).collect::<Vec<(String, bool)>>()
        };
        let (corner, side, shared) = ((260.0, 260.0), (260.0, 200.0), (100.0, 100.0));
        for (tool, at, command) in [
            ("directSelection", corner, "path.moveAnchors"),
            ("deleteAnchor", corner, "path.deleteAnchor"),
            ("convertDirection", corner, "path.convertAnchor"),
            ("addAnchor", side, "path.addAnchor"),
            ("pen", corner, "path.deleteAnchor"),
            ("pen", side, "path.addAnchor"),
        ] {
            assert_eq!(commands(tool, &content, at), [(command.to_string(), true)], "{tool} on {command}");
            assert!(commands(tool, &frame, at).iter().all(|(_, clip)| !clip), "{tool}: the frame is selected");
            assert!(commands(tool, &content, shared).iter().all(|(_, clip)| !clip), "{tool}: the frame's own point is there");
        }
        let points = Selection { clip_anchors: vec![(id, 0, 2)], ..content.clone() };
        let mut tool = create("directSelection");
        let nudged = tool.key(&cx(&points), ToolKey::Right, Default::default());
        assert!(matches!(nudged.as_slice(), [Action::Exec(command, p)] if command == "path.moveAnchors" && p["clip"] == true), "{nudged:?}");
        let deleted = tool.key(&cx(&points), ToolKey::Delete, Default::default());
        assert!(matches!(deleted.as_slice(), [Action::Exec(command, _)] if command == "edit.clear"), "{deleted:?}");
    }
}
