//! Dragging the centre mark of type on a path: along the path the type slides, across it the type
//! flips to the other side.

use designcraft_doc::{ItemId, PathType};
use designcraft_geom::{Affine, Point};
use serde_json::{Value, json};

use crate::path_marks::PathMarks;
use crate::{Action, Mods, ToolContext};

/// The undo steps of such a drag, by what it changed.
pub const SLIDE_TYPE: &str = "Slide Type";
pub const FLIP_TYPE: &str = "Flip Type";
pub const MOVE_TYPE: &str = "Move Type";
/// Why type that covers an open path from end to end doesn't slide.
pub const FILLS_PATH: &str = "Move a bracket away from the path end first.";

/// The pointer has to go this far (screen pixels) before a press is a drag.
const DRAG_PX: f64 = 4.0;
/// How far past the path (screen pixels) the pointer has to be for the type to flip.
const FLIP_PX: f64 = 6.0;

/// What the document shows of the drag.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Shown {
    /// No interaction is open.
    Nothing,
    /// The type as it was at the press, after the drag had changed it.
    AsPressed,
    Changed,
}

/// A press on the centre mark and what the pointer has done since. Everything is measured from the
/// path and the options at the press, not from the preview.
#[derive(Clone, Debug)]
pub(crate) struct CentreDrag {
    id: ItemId,
    marks: PathMarks,
    /// Canvas → the object's own space.
    inverse: Affine,
    from: PathType,
    press: Point,
    pointer: Point,
    /// The place on the path nearest the pointer, and the way it has gone since the press.
    at: f64,
    travel: f64,
    /// How far the press was from the path, towards the ascenders.
    height: f64,
    /// The pointer has gone further along the path than across it: the type slides with it.
    slides: bool,
    /// It was said that the type can't slide.
    said: bool,
    shown: Shown,
}

impl CentreDrag {
    /// A press at `p` (canvas) on the centre mark of `id`.
    pub(crate) fn press(cx: &ToolContext, id: ItemId, p: Point) -> Option<Self> {
        let it = cx.doc.item(id)?;
        let from = it.text_frame()?.options.path.clone()?;
        let xf = cx.item_canvas_xf(id)? * it.xf;
        let inverse = Some(xf.inverse()).filter(|_| xf.determinant().abs() > 1e-12)?;
        let marks = PathMarks::of(cx.doc, it, xf, cx.zoom)?;
        let at = marks.warp().nearest(inverse * p);
        let height = marks.height(at, p)?;
        let shown = Shown::Nothing;
        Some(Self { id, marks, inverse, from, press: p, pointer: p, at, travel: 0.0, height, slides: false, said: false, shown })
    }

    /// The pointer went on to `p` (canvas).
    pub(crate) fn go_to(&mut self, cx: &ToolContext, p: Point, mods: Mods) -> Vec<Action> {
        if p == self.pointer {
            return vec![];
        }
        self.pointer = p;
        if self.shown == Shown::Nothing && !self.said && (p - self.press).hypot() < cx.tol(DRAG_PX) {
            return vec![];
        }
        let warp = self.marks.warp();
        let to = warp.nearest(self.inverse * p);
        self.travel += warp.way(self.at, to);
        self.at = to;
        let Some(height) = self.marks.height(to, p) else { return vec![] };
        let along = self.travel.abs() * self.marks.scale(to);
        self.slides |= along >= cx.tol(DRAG_PX) && along >= (height - self.height).abs();
        let flips = height < -cx.tol(FLIP_PX) && !(mods.shift && self.slides);
        let stuck = self.slides && warp.fills(self.from.start, self.from.end);
        let pressed = (self.from.start, self.from.end);
        let brackets = if self.slides { warp.slid(pressed.0, pressed.1, self.travel) } else { pressed };
        let mut out = self.preview(flips, brackets);
        if stuck && !std::mem::replace(&mut self.said, true) {
            out.push(Action::Status(FILLS_PATH.into(), json!({})));
        }
        out
    }

    /// Shows the type with the brackets `(start, end)` of its direction at the press, flipped from that
    /// when `flips`. Only what differs from the press is sent, so what stays keeps its exact value.
    fn preview(&mut self, flips: bool, brackets: (f64, Option<f64>)) -> Vec<Action> {
        let slid = brackets != (self.from.start, self.from.end);
        let changed = slid || flips;
        if !changed && self.shown == Shown::Nothing {
            return vec![];
        }
        let before = std::mem::replace(&mut self.shown, if changed { Shown::Changed } else { Shown::AsPressed });
        let mut params = json!({"id": self.id.0});
        if flips {
            params["flip"] = json!(!self.from.flip);
        }
        if slid {
            let (start, end) = if flips { self.marks.warp().mirrored(brackets.0, brackets.1) } else { brackets };
            params["start"] = json!(start);
            params["end"] = json!(end);
        }
        let begin = (before == Shown::Nothing).then(|| Action::Begin(SLIDE_TYPE.into()));
        begin.into_iter().chain([Action::Preview("type.pathOptions".into(), params)]).collect()
    }

    /// The end of the drag: one undo step, or none when the type is as it was at the press.
    pub(crate) fn release(&self) -> Vec<Action> {
        match self.shown {
            Shown::Nothing => vec![],
            Shown::Changed => vec![Action::Commit],
            Shown::AsPressed => vec![Action::Cancel],
        }
    }

    /// Escape: the type is as it was at the press.
    pub(crate) fn cancel(&self) -> Action {
        if self.shown == Shown::Nothing { Action::Handled } else { Action::Cancel }
    }
}
