//! The Type on a Path tool (Shift+T): a click on a path starts type there, a drag along it sets the
//! stretch the type gets, and on type that is already on a path it edits as the Type tool does.

use designcraft_doc::ItemId;
use designcraft_geom::{Affine, Point};
use serde_json::json;

use crate::path_marks::Placing;
use crate::text::TypeTool;
use crate::{Action, Cursor, Mods, Overlay, PointerEvent, PointerKind, Tool, ToolContext, ToolKey};

#[derive(Default)]
pub struct PathTypeTool {
    gesture: Option<Gesture>,
    /// The object the pointer is over whose refusal was said.
    said: Option<ItemId>,
}

enum Gesture {
    Place(Press),
    /// A press on type that is on a path already.
    Edit(Box<TypeTool>),
}

/// A press on a path that takes type.
struct Press {
    id: ItemId,
    at: Point,
    /// Canvas → the object's own space.
    inverse: Affine,
    placing: Placing,
    /// The pointer left the press point: it is a drag.
    dragged: bool,
    pointer: Point,
}

/// What a press at a point is for.
enum Target {
    Nothing,
    Path(ItemId),
    Type,
    Refused(ItemId, &'static str),
}

/// The frontmost object under `p`, looking inside groups.
fn target(cx: &ToolContext, p: Point) -> Target {
    let Some((_, top)) = cx.hit(p) else { return Target::Nothing };
    let inside = cx
        .layout
        .spread_at(p)
        .zip(cx.doc.item(top))
        .and_then(|((_, sp), it)| designcraft_doc::hit_descendant(it, sp, cx.tol(4.0), &|c| !c.is_group()));
    let id = inside.unwrap_or(top);
    let on_path = cx.doc.item(id).and_then(|it| it.text_frame()).is_some_and(|tf| tf.options.path.is_some());
    match cx.doc.refuses_path_type(id) {
        _ if on_path => Target::Type,
        Some(reason) => Target::Refused(id, reason),
        None => Target::Path(id),
    }
}

impl Press {
    fn new(cx: &ToolContext, id: ItemId, at: Point) -> Option<Self> {
        let it = cx.doc.item(id)?;
        let xf = cx.item_canvas_xf(id)? * it.xf;
        let inverse = Some(xf.inverse()).filter(|_| xf.determinant().abs() > 1e-12)?;
        Some(Self { id, at, inverse, placing: Placing::at(cx.doc, it, inverse * at), dragged: false, pointer: at })
    }

    fn go_to(&mut self, cx: &ToolContext, p: Point) {
        self.pointer = p;
        self.dragged |= (p - self.at).hypot() >= cx.tol(4.0);
        if self.dragged {
            self.placing.go_to(self.inverse * p);
        }
    }

    fn release(self, cx: &ToolContext) -> Vec<Action> {
        let (start, end) = self.placing.span();
        let covered = self.placing.stretch();
        let measure = |v: f64| designcraft_geom::format_measure(v, cx.doc.settings.horizontal_units);
        let said = if covered.whole_loop {
            Action::Status("Type on a path placed all the way round from {start}.".into(), json!({"start": measure(covered.start)}))
        } else {
            let values = json!({"start": measure(covered.start), "end": measure(covered.end)});
            Action::Status("Type on a path placed from {start} to {end}.".into(), values)
        };
        vec![
            Action::Exec("type.onPath".into(), json!({"id": self.id.0, "start": start, "end": end})),
            Action::SwitchTool("type".into()),
            said,
        ]
    }
}

impl PathTypeTool {
    fn press(&mut self, cx: &ToolContext, ev: &PointerEvent) -> Vec<Action> {
        self.gesture = None;
        match target(cx, ev.pos) {
            Target::Nothing => {}
            Target::Path(id) => self.gesture = Press::new(cx, id, ev.pos).map(Gesture::Place),
            Target::Type => {
                let mut tool = TypeTool::default();
                let out = tool.pointer(cx, ev);
                self.gesture = Some(Gesture::Edit(Box::new(tool)));
                return out;
            }
            Target::Refused(id, reason) => return self.refuse(id, reason),
        }
        vec![]
    }

    fn refuse(&mut self, id: ItemId, reason: &str) -> Vec<Action> {
        self.said = Some(id);
        vec![Action::Status(reason.into(), json!({}))]
    }

    fn release(&mut self, cx: &ToolContext, ev: &PointerEvent) -> Vec<Action> {
        match self.gesture.take() {
            Some(Gesture::Place(mut press)) => {
                press.go_to(cx, ev.pos);
                press.release(cx)
            }
            Some(Gesture::Edit(mut tool)) => {
                let mut out = tool.pointer(cx, ev);
                // Typing goes on there.
                out.push(Action::SwitchTool("type".into()));
                out
            }
            None => vec![],
        }
    }

    /// Says why the object the pointer comes over takes no type, once.
    fn hover(&mut self, cx: &ToolContext, p: Point) -> Vec<Action> {
        match target(cx, p) {
            Target::Refused(id, _) if self.said == Some(id) => vec![],
            Target::Refused(id, reason) => self.refuse(id, reason),
            _ => {
                self.said = None;
                vec![]
            }
        }
    }
}

impl Tool for PathTypeTool {
    fn id(&self) -> &'static str {
        "typeOnPath"
    }

    fn pointer(&mut self, cx: &ToolContext, ev: &PointerEvent) -> Vec<Action> {
        match ev.kind {
            PointerKind::Down => self.press(cx, ev),
            // A double click sent as such is a whole click: no release follows it.
            PointerKind::DoubleClick => {
                let mut out = self.press(cx, ev);
                out.extend(match self.gesture.take() {
                    Some(Gesture::Place(press)) => press.release(cx),
                    Some(Gesture::Edit(_)) => vec![Action::SwitchTool("type".into())],
                    None => vec![],
                });
                out
            }
            PointerKind::Drag => match &mut self.gesture {
                Some(Gesture::Place(press)) => {
                    press.go_to(cx, ev.pos);
                    vec![Action::Handled]
                }
                Some(Gesture::Edit(tool)) => tool.pointer(cx, ev),
                None => vec![],
            },
            PointerKind::Up => self.release(cx, ev),
            PointerKind::Move => self.hover(cx, ev.pos),
        }
    }

    fn key(&mut self, _cx: &ToolContext, key: ToolKey, _mods: Mods) -> Vec<Action> {
        if key == ToolKey::Escape && matches!(self.gesture, Some(Gesture::Place(_))) {
            self.gesture = None;
            return vec![Action::Handled];
        }
        vec![]
    }

    fn overlays(&self, cx: &ToolContext) -> Vec<Overlay> {
        let Some(Gesture::Place(press)) = &self.gesture else { return vec![] };
        if !press.dragged {
            return vec![];
        }
        let mut out = press.placing.overlays(cx, press.id);
        let text = designcraft_geom::format_measure(press.placing.stretch().length, cx.doc.settings.horizontal_units);
        out.push(Overlay::Measure { p: press.pointer, text });
        out
    }

    fn cursor(&self, cx: &ToolContext, p: Point, _m: Mods) -> Cursor {
        match &self.gesture {
            Some(Gesture::Place(_)) => return Cursor::TextOnPath,
            Some(Gesture::Edit(_)) => return Cursor::Text,
            None => {}
        }
        match target(cx, p) {
            Target::Path(_) => Cursor::TextOnPath,
            Target::Refused(..) => Cursor::TextRefused,
            Target::Nothing | Target::Type => Cursor::Text,
        }
    }

    fn busy(&self) -> bool {
        self.gesture.is_some()
    }

    fn clear_document_gesture(&mut self) -> bool {
        self.said = None;
        match self.gesture.take() {
            Some(Gesture::Edit(mut tool)) => tool.clear_document_gesture(),
            _ => false,
        }
    }
}
