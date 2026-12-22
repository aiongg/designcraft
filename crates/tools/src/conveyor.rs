//! The tools of the Content Conveyor (B). The Content Collector puts copies of what is clicked, or of everything inside a
//! marquee, on it; the Content Placer holds its current item and places it. Neither changes the selection while collecting.

use designcraft_doc::{ItemId, SpreadRef};
use designcraft_geom::{BezPath, Point, Rect};
use serde_json::{Value, json};

use crate::{Action, Cursor, Mods, Overlay, OverlayRole, PointerEvent, PointerKind, Tool, ToolContext, ToolKey};

/// How far (screen pixels) a press moves before it draws a rectangle.
const DRAG_MIN: f64 = 3.0;

/// The rectangle between a press and the pointer, once it is one.
#[derive(Clone, Copy, Debug)]
struct Drag {
    start: Point,
    cur: Point,
    drawn: bool,
}

impl Drag {
    fn at(p: Point) -> Self {
        Drag { start: p, cur: p, drawn: false }
    }

    fn to(&mut self, cx: &ToolContext, p: Point) {
        self.cur = p;
        self.drawn |= (p - self.start).hypot() >= cx.tol(DRAG_MIN);
    }
}

/// The Content Collector.
#[derive(Default)]
pub struct CollectorTool {
    drag: Option<Drag>,
}

/// The top-level objects that `marquee` (canvas) holds whole, in drawing order; what is hidden can't be collected.
fn inside(cx: &ToolContext, marquee: Rect) -> Vec<ItemId> {
    let mut ids = Vec::new();
    for slot in &cx.layout.slots {
        let Some(spread) = cx.doc.spread(slot.spread) else { continue };
        for it in &spread.items {
            let b = slot.xf.transform_rect_bbox(it.bounds());
            let shown = !it.hidden && cx.doc.layer(it.layer).is_none_or(|layer| layer.visible);
            if shown && marquee.x0 <= b.x0 && marquee.y0 <= b.y0 && b.x1 <= marquee.x1 && b.y1 <= marquee.y1 {
                ids.push(it.id);
            }
        }
    }
    ids
}

fn collect(params: Value) -> Vec<Action> {
    vec![Action::Exec("conveyor.collect".into(), params)]
}

impl Tool for CollectorTool {
    fn id(&self) -> &'static str {
        "contentCollector"
    }

    fn pointer(&mut self, cx: &ToolContext, ev: &PointerEvent) -> Vec<Action> {
        match ev.kind {
            PointerKind::Down => self.drag = Some(Drag::at(ev.pos)),
            PointerKind::Drag => {
                if let Some(drag) = &mut self.drag {
                    drag.to(cx, ev.pos);
                }
            }
            PointerKind::Up => {
                let Some(mut drag) = self.drag.take() else { return vec![] };
                drag.to(cx, ev.pos);
                if !drag.drawn {
                    return cx.hit(drag.start).map(|(_, id)| collect(json!({"ids": [id.0]}))).unwrap_or_default();
                }
                let ids: Vec<u64> = inside(cx, Rect::from_points(drag.start, drag.cur)).into_iter().map(|id| id.0).collect();
                if !ids.is_empty() {
                    return collect(json!({"ids": ids, "set": true}));
                }
            }
            _ => {}
        }
        vec![]
    }

    fn key(&mut self, _cx: &ToolContext, key: ToolKey, _mods: Mods) -> Vec<Action> {
        // Escape gives up the marquee. Without one it is the canvas's.
        if key == ToolKey::Escape && self.drag.take().is_some() { vec![Action::Handled] } else { vec![] }
    }

    fn overlays(&self, _cx: &ToolContext) -> Vec<Overlay> {
        self.drag.filter(|drag| drag.drawn).map(|drag| Overlay::Marquee(Rect::from_points(drag.start, drag.cur))).into_iter().collect()
    }

    fn cursor(&self, _cx: &ToolContext, _p: Point, _m: Mods) -> Cursor {
        Cursor::Crosshair
    }

    fn busy(&self) -> bool {
        self.drag.is_some()
    }

    fn clear_document_gesture(&mut self) -> bool {
        self.drag = None;
        false
    }
}

/// The Content Placer: [`ToolContext::loaded`] is the conveyor's current item.
#[derive(Default)]
pub struct PlacerTool {
    drag: Option<Drag>,
    /// Where the pointer is with no button down: the item's outline hangs from it.
    hover: Option<Point>,
}

/// The outline of the rectangle `r` of `spread` on the canvas.
fn outline(cx: &ToolContext, spread: SpreadRef, r: Rect) -> Overlay {
    let corner = |x: f64, y: f64| cx.layout.to_canvas(spread, Point::new(x, y));
    let mut path = BezPath::new();
    path.move_to(corner(r.x0, r.y0));
    path.line_to(corner(r.x1, r.y0));
    path.line_to(corner(r.x1, r.y1));
    path.line_to(corner(r.x0, r.y1));
    path.close_path();
    Overlay::Path { path, role: OverlayRole::Selection, dashed: false }
}

impl PlacerTool {
    /// The rectangle `drag` draws on the spread it started on.
    fn drawn(cx: &ToolContext, drag: Drag) -> Option<(SpreadRef, Rect)> {
        let (spread, start) = cx.layout.spread_at(drag.start)?;
        Some((spread, Rect::from_points(start, cx.layout.to_spread(spread, drag.cur))))
    }
}

impl Tool for PlacerTool {
    fn id(&self) -> &'static str {
        "contentPlacer"
    }

    fn pointer(&mut self, cx: &ToolContext, ev: &PointerEvent) -> Vec<Action> {
        match ev.kind {
            PointerKind::Move => self.hover = Some(ev.pos),
            PointerKind::Down => self.drag = Some(Drag::at(ev.pos)),
            PointerKind::Drag => {
                if let Some(drag) = &mut self.drag {
                    drag.to(cx, ev.pos);
                }
            }
            PointerKind::Up => {
                self.hover = Some(ev.pos);
                let Some(mut drag) = self.drag.take() else { return vec![] };
                drag.to(cx, ev.pos);
                let Some((spread, r)) = Self::drawn(cx, drag) else { return vec![] };
                let mut params = json!({"spread": crate::spread_json(spread)});
                if drag.drawn {
                    params["rect"] = json!([r.x0, r.y0, r.x1, r.y1]);
                } else {
                    let at = cx.layout.to_spread(spread, drag.start);
                    params["x"] = json!(at.x);
                    params["y"] = json!(at.y);
                }
                // Alt keeps the item on the conveyor, whatever the Place Option says; without it the option holds.
                if ev.mods.alt {
                    params["keep"] = json!(true);
                }
                return vec![Action::Exec("conveyor.place".into(), params)];
            }
            _ => {}
        }
        vec![]
    }

    fn key(&mut self, cx: &ToolContext, key: ToolKey, _mods: Mods) -> Vec<Action> {
        let by = match key {
            // Escape gives up the rectangle, then unloads the item: it stays on the conveyor.
            ToolKey::Escape if self.drag.take().is_some() => return vec![Action::Handled],
            ToolKey::Escape => return vec![Action::SwitchTool("selection".into())],
            ToolKey::Left => -1,
            ToolKey::Right => 1,
            _ => return vec![],
        };
        // The arrows are the tool's also with nothing to browse: they don't nudge the selection.
        if cx.loaded.is_none() {
            return vec![Action::Handled];
        }
        vec![Action::Exec("conveyor.browse".into(), json!({"delta": by}))]
    }

    fn overlays(&self, cx: &ToolContext) -> Vec<Overlay> {
        let Some(loaded) = cx.loaded else { return vec![] };
        if let Some(drag) = self.drag.filter(|drag| drag.drawn) {
            return Self::drawn(cx, drag).map(|(spread, r)| outline(cx, spread, r)).into_iter().collect();
        }
        let Some((spread, at)) = self.hover.and_then(|p| cx.layout.spread_at(p)) else { return vec![] };
        vec![outline(cx, spread, Rect::from_origin_size(at, loaded.size))]
    }

    fn cursor(&self, cx: &ToolContext, _p: Point, _m: Mods) -> Cursor {
        if cx.loaded.is_some() { Cursor::LoadedGraphic } else { Cursor::Crosshair }
    }

    fn busy(&self) -> bool {
        self.drag.is_some()
    }

    fn clear_document_gesture(&mut self) -> bool {
        self.drag = None;
        self.hover = None;
        false
    }
}
