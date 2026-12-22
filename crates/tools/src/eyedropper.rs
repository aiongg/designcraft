//! Eyedropper (I). Empty, a click picks up the attributes of the object, text or placed graphic under it and applies them
//! to the selection; it is then loaded, and further clicks, or drags over text, apply them to what is under the pointer.
//! With Alt held it is empty: a click only picks up. Shift takes or gives only the colour of the box in front in the
//! toolbox, or only the paragraph attributes of text. What it holds is kept by the session, not here.

use designcraft_compose as compose;
use designcraft_doc::{Document, Item, ItemId, SpreadRef, item::Content};
use designcraft_geom::{Affine, Point};
use serde_json::{Value, json};

use crate::{Action, Cursor, EyedropperLoad, Mods, PointerEvent, PointerKind, Tool, ToolContext, ToolKey};

/// Screen pixels the pointer moves before a press on text is a drag.
const DRAG_PX: f64 = 3.0;

/// The spread and spread point under `p` when a placed graphic (raster image, SVG, PDF or EPS)
/// shows there; the engine takes an EPS's frame instead of sampling it. Other graphic frames (media,
/// missing or unrecognised assets) still block a graphic behind them, but have no colour to sample.
fn image_under(cx: &ToolContext, p: Point) -> Option<(SpreadRef, Point)> {
    fn shows(d: &Document, it: &Item, outer: Affine, at: Point, depth: usize) -> Option<bool> {
        if it.hidden || depth > 64 {
            return None;
        }
        let xf = outer * it.xf;
        if let Content::Group { .. } = &it.content {
            // Only the shown children count: a multi-state object shows just its active state.
            let shown: Vec<&Item> = it.shown_children().map(|c| &**c).collect();
            return shown.into_iter().rev().find_map(|c| shows(d, c, xf, at, depth + 1));
        }
        let graphic = matches!(it.content, Content::Graphic(_));
        // Unfilled frames (a text frame over the photo) let the image show through.
        if !graphic && it.fill.is_none() {
            return None;
        }
        if !designcraft_doc::edit_hit(it, outer.inverse() * at, 0.0) {
            return None;
        }
        Some(match &it.content {
            Content::Graphic(g) => d.assets.get(&g.asset).is_some_and(|a| a.is_graphic() || a.is_eps()),
            _ => false,
        })
    }
    let (sr, at) = cx.layout.spread_at(p)?;
    let image = stack(cx.doc, sr).into_iter().find_map(|it| shows(cx.doc, it, Affine::IDENTITY, at, 0))?;
    image.then_some((sr, at))
}

/// The items of spread `sr` on visible layers, front to back, locked ones included: a locked object can be picked up from,
/// and a click that would change it says so.
pub(crate) fn stack(doc: &Document, sr: SpreadRef) -> Vec<&Item> {
    let mut items: Vec<&Item> = doc.spread(sr).map(|sp| sp.items.iter().map(|i| &**i).collect()).unwrap_or_default();
    items.sort_by_key(|i| doc.layer_rank(i.layer));
    items.into_iter().rev().filter(|it| !it.hidden && doc.layer(it.layer).is_none_or(|l| l.visible)).collect()
}

/// The frontmost object under `p` (in `it`'s parent space) that `want` accepts: a member of `it`, else `it`. An unfilled
/// empty shape is under it only near its outline.
pub(crate) fn member(it: &Item, p: Point, tol: f64, want: &dyn Fn(&Item) -> bool, depth: usize) -> Option<ItemId> {
    if it.hidden || depth > 64 || !designcraft_doc::edit_pick(it, p, tol) {
        return None;
    }
    let inner = it.xf.inverse() * p;
    let shown: Vec<_> = it.shown_children().collect();
    shown.into_iter().rev().find_map(|c| member(c, inner, tol, want, depth + 1)).or_else(|| want(it).then_some(it.id))
}

/// What is under the pointer.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Under {
    Graphic {
        spread: SpreadRef,
        at: Point,
        id: Option<ItemId>,
    },
    /// Over the characters of a text frame.
    Text {
        frame: ItemId,
        point: Point,
    },
    Object(ItemId),
}

impl Under {
    /// As `from` of `eyedropper.pickUp` and `to` of `eyedropper.apply`.
    fn json(self) -> Value {
        match self {
            Under::Graphic { spread, at, id } => json!({"at": [at.x, at.y], "spread": spread, "id": id.map(|i| i.0)}),
            Under::Text { frame, point } => json!({"frame": frame.0, "point": [point.x, point.y]}),
            Under::Object(id) => json!(id.0),
        }
    }

    fn id(self) -> Option<ItemId> {
        match self {
            Under::Graphic { id, .. } => id,
            Under::Text { frame, .. } => Some(frame),
            Under::Object(id) => Some(id),
        }
    }
}

/// The text frame under `p`, the point in its spread, and whether the pointer is over its characters.
pub(crate) fn text_under(cx: &ToolContext, p: Point) -> Option<(ItemId, Point, bool)> {
    let tol = cx.tol(4.0);
    let (sr, sp) = cx.layout.spread_containing(p, tol)?;
    let top = stack(cx.doc, sr).into_iter().find(|it| designcraft_doc::edit_pick(it, sp, tol))?;
    let frame = member(top, sp, tol, &|c| c.is_text_frame(), 0)?;
    let at = cx.layout.to_spread(sr, p);
    let over = || {
        let it = cx.doc.item(frame)?;
        let cs = cx.cache.get(cx.doc, it.text_frame()?.story, None);
        let fi = cs.frames.iter().position(|f| f.frame == frame)?;
        let xf = cx.item_canvas_xf(frame)? * cx.doc.text_xf(it);
        let det = xf.determinant().abs();
        if !(det.is_finite() && det > 1e-12) {
            return None;
        }
        let inner = xf.inverse() * p;
        // Type on a path is over its path; the line it was composed on gives where along it.
        let inner = cs.frames.get(fi).and_then(|ft| compose::PathTextMap::new(it, ft)).map_or(inner, |m| m.to_line(inner));
        Some(compose::over_text(&cs, fi, inner, tol / det.sqrt()))
    };
    Some((frame, at, over().unwrap_or(false)))
}

/// A press on text with type attributes loaded.
#[derive(Clone, Copy, Debug)]
struct TextPress {
    /// The press on the canvas.
    canvas: Point,
    frame: ItemId,
    point: Point,
    over_text: bool,
    shift: bool,
    dragging: bool,
}

#[derive(Default)]
pub struct EyedropperTool {
    press: Option<TextPress>,
}

impl EyedropperTool {
    /// What a click at `p` means, to pick up from or to apply to.
    fn under(cx: &ToolContext, p: Point, picking: bool) -> Option<Under> {
        let tol = cx.tol(4.0);
        let hit = cx.layout.spread_containing(p, tol).and_then(|(sr, sp)| {
            let top = stack(cx.doc, sr).into_iter().find(|it| designcraft_doc::edit_pick(it, sp, tol))?;
            let front = member(top, sp, tol, &|c| !c.is_group(), 0).unwrap_or(top.id);
            if !picking {
                return Some(front);
            }
            // Over a group, the frontmost member that has the wanted colour.
            let stroke = cx.stroke_in_front;
            let colored = |c: &Item| !c.is_group() && if stroke { !c.stroke.is_none() } else { !c.fill.is_none() };
            Some(member(top, sp, tol, &colored, 0).unwrap_or(front))
        });
        if let Some((spread, at)) = image_under(cx, p) {
            return Some(Under::Graphic { spread, at, id: hit });
        }
        // With text selected, a click anywhere in a text frame picks up its type.
        let anywhere = picking && cx.selection.text.is_some();
        if let Some((frame, point, over_text)) = text_under(cx, p)
            && (over_text || anywhere)
        {
            return Some(Under::Text { frame, point });
        }
        hit.map(Under::Object)
    }

    /// The parameters both commands take.
    fn params(cx: &ToolContext, shift: bool) -> Value {
        let mut p = json!({"target": if cx.stroke_in_front { "stroke" } else { "fill" }});
        if shift {
            p["shift"] = json!(true);
        }
        p
    }

    fn apply(cx: &ToolContext, to: Value, shift: bool) -> Action {
        let mut p = Self::params(cx, shift);
        p["to"] = to;
        p["onSource"] = json!("pickUp");
        Action::Exec("eyedropper.apply".into(), p)
    }

    /// The text from the press to the pointer at `p`, which may be over another frame.
    fn range(cx: &ToolContext, press: &TextPress, p: Point) -> Option<Value> {
        let (end_frame, end) = match text_under(cx, p) {
            Some((frame, at, _)) => (frame, at),
            None => (press.frame, cx.layout.to_spread(cx.doc.find(press.frame)?.spread, p)),
        };
        Some(json!({
            "frame": press.frame.0,
            "point": [press.point.x, press.point.y],
            "end": [end.x, end.y],
            "endFrame": end_frame.0,
        }))
    }
}

impl Tool for EyedropperTool {
    fn id(&self) -> &'static str {
        "eyedropper"
    }

    fn pointer(&mut self, cx: &ToolContext, ev: &PointerEvent) -> Vec<Action> {
        let shift = ev.mods.shift;
        match ev.kind {
            PointerKind::Down => {
                let picking = ev.mods.alt || cx.eyedropper.is_none();
                if !picking
                    && cx.eyedropper == Some(EyedropperLoad::Text)
                    && let Some((frame, point, over_text)) = text_under(cx, ev.pos)
                {
                    self.press = Some(TextPress { canvas: ev.pos, frame, point, over_text, shift, dragging: false });
                    return vec![Action::Handled];
                }
                let Some(under) = Self::under(cx, ev.pos, picking) else { return vec![] };
                if !picking {
                    return vec![Self::apply(cx, under.json(), shift)];
                }
                let mut p = Self::params(cx, shift);
                p["from"] = under.json();
                if ev.mods.alt {
                    p["apply"] = json!(false);
                }
                vec![Action::Exec("eyedropper.pickUp".into(), p)]
            }
            PointerKind::Drag => {
                let Some(press) = self.press.as_mut() else { return vec![] };
                let mut actions = Vec::new();
                if !press.dragging {
                    if press.canvas.distance(ev.pos) < cx.tol(DRAG_PX) {
                        return vec![];
                    }
                    press.dragging = true;
                    // The selection follows the pointer as a preview, which the release takes back before it applies.
                    actions.push(Action::Begin("Eyedropper".into()));
                }
                if let Some(range) = Self::range(cx, press, ev.pos) {
                    actions.push(Action::Preview("eyedropper.selectText".into(), range));
                }
                actions
            }
            PointerKind::Up => {
                let Some(press) = self.press.take() else { return vec![] };
                if press.dragging {
                    let mut actions = vec![Action::Cancel];
                    actions.extend(Self::range(cx, &press, ev.pos).map(|range| Self::apply(cx, range, press.shift)));
                    return actions;
                }
                // A click beside the characters is on the frame.
                let under = if press.over_text { Under::Text { frame: press.frame, point: press.point } } else { Under::Object(press.frame) };
                vec![Self::apply(cx, under.json(), press.shift)]
            }
            _ => vec![],
        }
    }

    fn key(&mut self, cx: &ToolContext, key: ToolKey, _mods: Mods) -> Vec<Action> {
        if key != ToolKey::Escape {
            return vec![];
        }
        if let Some(press) = self.press.take() {
            return if press.dragging { vec![Action::Cancel] } else { vec![Action::Handled] };
        }
        if cx.eyedropper.is_some() { vec![Action::Exec("eyedropper.clear".into(), json!({}))] } else { vec![] }
    }

    fn cursor(&self, cx: &ToolContext, p: Point, mods: Mods) -> Cursor {
        let Some(load) = cx.eyedropper.filter(|_| !mods.alt) else { return Cursor::Eyedropper };
        if self.press.is_some() {
            return Cursor::EyedropperLoadedText;
        }
        let text = (load == EyedropperLoad::Text).then(|| text_under(cx, p)).flatten().filter(|t| t.2).map(|t| t.0);
        let Some(target) = text.or_else(|| Self::under(cx, p, false).and_then(Under::id)) else { return Cursor::EyedropperLoaded };
        if locked(cx, target) {
            Cursor::NotAllowed
        } else if text.is_some() {
            Cursor::EyedropperLoadedText
        } else {
            Cursor::EyedropperLoaded
        }
    }

    fn busy(&self) -> bool {
        self.press.is_some()
    }

    fn clear_document_gesture(&mut self) -> bool {
        self.press.take().is_some_and(|press| press.dragging)
    }
}

/// Whether object `id`, an object it sits in, or the layer of one is locked.
pub(crate) fn locked(cx: &ToolContext, id: ItemId) -> bool {
    let Some(loc) = cx.doc.find(id) else { return false };
    (1..=loc.path.len()).any(|n| {
        let at = designcraft_doc::ItemLoc { spread: loc.spread, path: loc.path[..n].to_vec() };
        cx.doc.item_at(&at).is_some_and(|it| it.locked || cx.doc.layer(it.layer).is_some_and(|l| l.locked))
    })
}
