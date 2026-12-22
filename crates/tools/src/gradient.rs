//! Gradient Swatch tool (G): drag across the selected objects (or the object under the pointer), or
//! the selected text, to set where their gradient starts and ends, on the fill or the stroke, whichever
//! is in front; Shift constrains the angle to 45° steps. Gradient Feather tool (Shift+G): the drag sets
//! the fade of the objects.

use designcraft_doc::SpreadRef;
use designcraft_geom::{Point, Vec2};
use serde_json::{Value, json};

use crate::{Action, Cursor, Mods, Overlay, OverlayRole, PointerEvent, PointerKind, Tool, ToolContext, ToolKey};

const NO_CARET: &str = "Select the text first.";
const NO_CELL_TEXT: &str = "The Gradient Swatch tool can't position text in table cells.";
const NO_NOTE_TEXT: &str = "The Gradient Swatch tool can't position text in footnotes.";
const NO_CELLS: &str = "The Gradient Swatch tool can't position a gradient in table cells. Use the Angle in the Gradient panel.";

#[derive(Default)]
pub struct GradientTool {
    /// Gradient Feather tool (Shift+G): the drag sets the fade instead of a gradient.
    pub feather: bool,
    drag: Option<Drag>,
    end: Option<Point>,
}

struct Drag {
    /// On the canvas.
    start: Point,
    spread: SpreadRef,
    /// The start in the spread's coordinates.
    from: Point,
    on: On,
}

/// What a drag is for.
enum On {
    Objects(Vec<u64>),
    /// The selected object that is anchored in text, which the command refuses.
    Anchored,
    /// The selected text, or the text of the selected frames.
    Text,
}

fn constrain(a: Point, b: Point, m: Mods) -> Point {
    if !m.shift {
        return b;
    }
    let v = b - a;
    let step = std::f64::consts::FRAC_PI_4;
    let ang = (v.y.atan2(v.x) / step).round() * step;
    a + Vec2::new(ang.cos(), ang.sin()) * v.hypot()
}

/// Whether the drag places the gradient of text, or why it can't.
fn on_text(cx: &ToolContext) -> Result<bool, &'static str> {
    let sel = cx.selection;
    if let Some(t) = sel.text {
        return match t.cell {
            Some(c) if c.footnote_id().is_some() => Err(NO_NOTE_TEXT),
            Some(_) => Err(NO_CELL_TEXT),
            None if sel.cells.is_some() => Err(NO_CELL_TEXT),
            None if t.is_caret() => Err(NO_CARET),
            None => Ok(true),
        };
    }
    if sel.cells.is_some() {
        return Err(if cx.affects_text { NO_CELL_TEXT } else { NO_CELLS });
    }
    Ok(cx.affects_text && sel.items.iter().any(|i| cx.doc.item(*i).is_some_and(|it| it.is_text_frame())))
}

impl GradientTool {
    pub fn feather() -> Self {
        GradientTool { feather: true, ..Default::default() }
    }

    fn press(&mut self, cx: &ToolContext, at: Point) -> Vec<Action> {
        let text = if self.feather { Ok(false) } else { on_text(cx) };
        let text = match text {
            Ok(text) => text,
            Err(why) => return vec![Action::Refuse(why)],
        };
        let mut actions = Vec::new();
        let on = if text {
            On::Text
        } else if cx.selection.anchored.is_some() {
            On::Anchored
        } else if !cx.selection.items.is_empty() {
            On::Objects(cx.selection.items.iter().map(|i| i.0).collect())
        } else if let Some((_, id)) = cx.hit(at) {
            let id = cx.doc.top_level_of(id).unwrap_or(id).0;
            actions.push(Action::Exec("selection.set".into(), json!({"ids": [id]})));
            On::Objects(vec![id])
        } else {
            return vec![];
        };
        let Some((spread, from)) = cx.layout.spread_at(at) else { return vec![] };
        self.drag = Some(Drag { start: at, spread, from, on });
        self.end = None;
        actions.push(Action::Begin(if self.feather { "Gradient Feather".into() } else { "Gradient".into() }));
        actions
    }

    fn preview(&self, cx: &ToolContext, drag: &Drag, end: Point) -> Action {
        let to = drag.from + cx.layout.delta_to_spread(drag.spread, end - drag.start);
        let mut p = json!({"from": [drag.from.x, drag.from.y], "to": [to.x, to.y]});
        if !self.feather {
            p["target"] = json!(if cx.stroke_in_front { "stroke" } else { "fill" });
        }
        let cmd = match &drag.on {
            On::Text => "type.gradient",
            _ if self.feather => "object.gradientFeather",
            _ => "object.gradient",
        };
        if !matches!(drag.on, On::Text) {
            p["spread"] = serde_json::to_value(drag.spread).unwrap_or(Value::Null);
        }
        if let On::Objects(ids) = &drag.on {
            p["ids"] = json!(ids);
        }
        Action::Preview(cmd.into(), p)
    }
}

impl Tool for GradientTool {
    fn id(&self) -> &'static str {
        if self.feather { "gradientFeather" } else { "gradientSwatch" }
    }

    fn pointer(&mut self, cx: &ToolContext, ev: &PointerEvent) -> Vec<Action> {
        match ev.kind {
            PointerKind::Down => self.press(cx, ev.pos),
            PointerKind::Drag => {
                let Some(drag) = &self.drag else { return vec![] };
                let end = constrain(drag.start, ev.pos, ev.mods);
                self.end = Some(end);
                if (end - drag.start).hypot() < cx.tol(2.0) {
                    return vec![];
                }
                vec![self.preview(cx, drag, end)]
            }
            PointerKind::Up => {
                let moved = self.end.zip(self.drag.as_ref()).is_some_and(|(e, drag)| (e - drag.start).hypot() >= cx.tol(2.0));
                let was = self.drag.take().is_some();
                self.end = None;
                match (was, moved) {
                    (true, true) => vec![Action::Commit],
                    (true, false) => vec![Action::Cancel],
                    _ => vec![],
                }
            }
            _ => vec![],
        }
    }

    /// Escape puts back what the drag changed; the rest of the gesture does nothing.
    fn key(&mut self, _cx: &ToolContext, key: ToolKey, _mods: Mods) -> Vec<Action> {
        if key != ToolKey::Escape || self.drag.take().is_none() {
            return vec![];
        }
        self.end = None;
        vec![Action::Cancel]
    }

    fn overlays(&self, _cx: &ToolContext) -> Vec<Overlay> {
        match (&self.drag, self.end) {
            (Some(drag), Some(b)) => vec![Overlay::Line { a: drag.start, b, role: OverlayRole::GradientAxis, dashed: false }],
            _ => vec![],
        }
    }

    fn cursor(&self, _cx: &ToolContext, _p: Point, _m: Mods) -> Cursor {
        Cursor::Crosshair
    }

    fn busy(&self) -> bool {
        self.drag.is_some()
    }
}
