//! Color Theme tool (Shift+I). Without a theme, or with Alt held or picking switched on, a click picks one from the object
//! under the pointer, a drag from an area, and a Shift-click builds one from the exact colour there. With a theme, a click
//! gives its active colour to the fill or stroke of an object, or to text. Esc clears the theme. The session keeps the
//! theme, so it outlives this tool.

use designcraft_doc::{Document, ItemId, SpreadRef};
use designcraft_geom::{Point, Rect, Shape as _};
use serde_json::json;

use crate::eyedropper::{locked, member, stack, text_under};
use crate::{Action, Cursor, Mods, Overlay, OverlayRole, PointerEvent, PointerKind, Tool, ToolContext, ToolKey, rect_json, spread_json};

/// Screen pixels the pointer moves before a press is a drag.
const DRAG_PX: f64 = 3.0;

/// The side, in points, of the square a click where no object is picks from.
const EMPTY_SIDE: f64 = 48.0;

/// The theme the session keeps, as far as the tool cares.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ThemeLoad {
    /// The colour a click applies, as the screen shows it.
    pub color: [u8; 3],
    /// Clicks pick a new theme all the same.
    pub picking: bool,
}

/// What a click with a theme gives the colour to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ThemeSlot {
    Fill,
    Stroke,
    Text,
}

impl ThemeSlot {
    /// As `target` of `colorTheme.apply`.
    pub fn id(self) -> &'static str {
        match self {
            ThemeSlot::Fill => "fill",
            ThemeSlot::Stroke => "stroke",
            ThemeSlot::Text => "text",
        }
    }
}

/// What a click with a theme lands on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ThemeTarget {
    pub id: ItemId,
    pub slot: ThemeSlot,
    /// The click on the object's spread.
    pub at: Point,
}

/// The part of spread `sr` a click at `at` picks a theme from: the frontmost object there as it is drawn, a group as one
/// object and a locked one too, or a square around the point where no object is.
pub fn area_at(doc: &Document, sr: SpreadRef, at: Point, tol: f64) -> Rect {
    let half = EMPTY_SIDE / 2.0;
    let hit = stack(doc, sr).into_iter().find(|it| designcraft_doc::edit_pick(it, at, tol));
    hit.and_then(crate::snap::moving_bounds).unwrap_or_else(|| Rect::new(at.x - half, at.y - half, at.x + half, at.y + half))
}

/// Where object `id` is drawn: its spread and its bounds there. `None` when no spread has it.
pub fn item_area(doc: &Document, id: ItemId) -> Option<(SpreadRef, Rect)> {
    let loc = doc.find(id)?;
    let bounds = crate::snap::moving_bounds(doc.item_at(&loc)?)?;
    Some((loc.spread, doc.parent_xf(&loc).transform_rect_bbox(bounds)))
}

/// What a click at canvas point `p` gives the theme's colour to: the text whose characters are there, else the frontmost
/// object, inside groups too.
pub fn apply_target(cx: &ToolContext, p: Point) -> Option<ThemeTarget> {
    if let Some((id, at, true)) = text_under(cx, p) {
        return Some(ThemeTarget { id, slot: ThemeSlot::Text, at });
    }
    let tol = cx.tol(4.0);
    let (sr, sp) = cx.layout.spread_containing(p, tol)?;
    let top = stack(cx.doc, sr).into_iter().find(|it| designcraft_doc::edit_pick(it, sp, tol))?;
    let id = member(top, sp, tol, &|c| !c.is_group(), 0)?;
    Some(ThemeTarget { id, slot: if cx.stroke_in_front { ThemeSlot::Stroke } else { ThemeSlot::Fill }, at: sp })
}

/// A press that picks a theme.
#[derive(Clone, Copy, Debug)]
struct Press {
    spread: SpreadRef,
    /// Canvas points.
    start: Point,
    now: Point,
    /// Shift was held: the exact colour, never an area.
    exact: bool,
    dragging: bool,
}

#[derive(Default)]
pub struct ColorThemeTool {
    press: Option<Press>,
    /// The pointer and the modifiers when it last moved with no button down.
    hover: Option<(Point, Mods)>,
}

impl ColorThemeTool {
    fn picks(cx: &ToolContext, mods: Mods) -> bool {
        mods.alt || cx.color_theme.is_none_or(|t| t.picking)
    }

    fn dragged(&self) -> Option<Press> {
        self.press.filter(|p| p.dragging)
    }
}

impl Tool for ColorThemeTool {
    fn id(&self) -> &'static str {
        "colorTheme"
    }

    fn pointer(&mut self, cx: &ToolContext, ev: &PointerEvent) -> Vec<Action> {
        match ev.kind {
            PointerKind::Move => {
                self.hover = Some((ev.pos, ev.mods));
                vec![]
            }
            PointerKind::Down => {
                self.hover = None;
                if !Self::picks(cx, ev.mods) {
                    let Some(to) = apply_target(cx, ev.pos) else { return vec![] };
                    let mut p = json!({"ids": [to.id.0], "target": to.slot.id()});
                    if to.slot == ThemeSlot::Text {
                        p["point"] = json!([to.at.x, to.at.y]);
                    }
                    return vec![Action::Exec("colorTheme.apply".into(), p)];
                }
                let Some((spread, _)) = cx.layout.spread_at(ev.pos) else { return vec![] };
                self.press = Some(Press { spread, start: ev.pos, now: ev.pos, exact: ev.mods.shift, dragging: false });
                vec![Action::Handled]
            }
            PointerKind::Drag => {
                let Some(press) = self.press.as_mut() else { return vec![] };
                press.now = ev.pos;
                press.dragging |= !press.exact && press.start.distance(ev.pos) >= cx.tol(DRAG_PX);
                vec![Action::Handled]
            }
            PointerKind::Up => {
                let Some(press) = self.press.take() else { return vec![] };
                let spread = spread_json(press.spread);
                if press.dragging {
                    let rect = area_of(cx, &press);
                    return vec![Action::Exec("colorTheme.sample".into(), json!({"spread": spread, "rect": rect_json(rect)}))];
                }
                let at = cx.layout.to_spread(press.spread, press.start);
                if press.exact {
                    return vec![Action::Exec("colorTheme.fromRule".into(), json!({"spread": spread, "at": [at.x, at.y]}))];
                }
                let rect = area_at(cx.doc, press.spread, at, cx.tol(4.0));
                vec![Action::Exec("colorTheme.sample".into(), json!({"spread": spread, "rect": rect_json(rect)}))]
            }
            PointerKind::DoubleClick => vec![],
        }
    }

    fn key(&mut self, cx: &ToolContext, key: ToolKey, _mods: Mods) -> Vec<Action> {
        if key != ToolKey::Escape {
            return vec![];
        }
        if self.press.take().is_some() {
            return vec![Action::Handled];
        }
        if cx.color_theme.is_some() { vec![Action::Exec("colorTheme.clear".into(), json!({}))] } else { vec![] }
    }

    fn overlays(&self, cx: &ToolContext) -> Vec<Overlay> {
        if let Some(press) = self.press {
            return if press.dragging { vec![Overlay::Marquee(Rect::from_points(press.start, press.now))] } else { vec![] };
        }
        let Some((p, mods)) = self.hover else { return vec![] };
        let path = if Self::picks(cx, mods) {
            // An exact colour has no area.
            let Some((sr, at)) = cx.layout.spread_containing(p, 0.0).filter(|_| !mods.shift) else { return vec![] };
            cx.layout.xf(sr) * area_at(cx.doc, sr, at, cx.tol(4.0)).to_path(0.1)
        } else {
            match apply_target(cx, p) {
                Some(ThemeTarget { id, slot: ThemeSlot::Fill | ThemeSlot::Stroke, .. }) => {
                    let Some((it, xf)) = cx.item(id).zip(cx.item_canvas_xf(id)) else { return vec![] };
                    xf * it.xf * it.path.to_bezpath()
                }
                _ => return vec![],
            }
        };
        vec![Overlay::Path { path, role: OverlayRole::Selection, dashed: false }]
    }

    fn cursor(&self, cx: &ToolContext, p: Point, mods: Mods) -> Cursor {
        if self.press.is_some() || Self::picks(cx, mods) {
            return Cursor::Eyedropper;
        }
        match apply_target(cx, p) {
            None => Cursor::Eyedropper,
            Some(to) if locked(cx, to.id) => Cursor::NotAllowed,
            Some(ThemeTarget { slot: ThemeSlot::Text, .. }) => Cursor::EyedropperHalfText,
            Some(_) => Cursor::EyedropperHalf,
        }
    }

    fn busy(&self) -> bool {
        self.press.is_some()
    }

    fn theme_area(&self, cx: &ToolContext) -> Option<(SpreadRef, Rect)> {
        self.dragged().map(|press| (press.spread, area_of(cx, &press)))
    }

    fn clear_document_gesture(&mut self) -> bool {
        (self.press, self.hover) = (None, None);
        false
    }
}

/// The area a drag has marked, on its spread.
fn area_of(cx: &ToolContext, press: &Press) -> Rect {
    Rect::from_points(cx.layout.to_spread(press.spread, press.start), cx.layout.to_spread(press.spread, press.now))
}
