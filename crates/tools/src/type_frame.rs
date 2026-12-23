//! The Type tool with Cmd held at the press (Ctrl on Windows and Linux): the press is for the frame, not
//! its text, and the Type tool stays.
//!
//! - A click selects the frontmost object under the pointer (a group as a whole); with Shift it adds
//!   or removes it. A click on an anchored object selects that object.
//! - A drag moves the object, or the whole selection when the object is part of it or Shift adds it. Alt at
//!   the press moves a copy.
//! - A drag on a handle ([`handles`]) resizes the frame and never scales its text. The new size shows
//!   as an outline and the text is composed at the release. Held still for a second first, the drag
//!   resizes the frame and composes its text at every step.
//!
//! Any other press with Cmd held borrows the Selection or Direct Selection tool, as with every other tool:
//! one on what is drawn on the selection (a text port, the rotate zone), and one with no object under it
//! ([`takes_press`]).
//!
//! The press decides which of these it is: letting go of Cmd changes nothing. The caret stays where it
//! is while its own frame is moved or resized, so the frame is named by `ids`, not selected.

use designcraft_doc::{ItemId, Selection};
use designcraft_geom::{BezPath, Point, Rect, Shape};
use serde_json::{Value, json};

use crate::select::{self, SelectionTool};
use crate::{Action, Cursor, Mods, Overlay, OverlayRole, PointerEvent, ToolContext};

/// How long a press on a handle is held still, in milliseconds, before the drag composes as it goes.
const HOLD_MS: f64 = 1000.0;

const LOCKED: &str = "The frame is locked.";
const LIVE: &str = "Live recompose";

enum Kind {
    Move,
    Resize(Resize),
}

/// How a resize shows, decided when the pointer first moves or has been held still long enough.
enum Resize {
    Undecided,
    /// The outline of the new size (canvas) and the preview that makes it, for the release.
    Outline(Option<(BezPath, Value)>),
    Live,
}

pub(crate) struct FrameGesture {
    start: Point,
    /// Where the pointer was last.
    at: Point,
    pressed: Option<f64>,
    kind: Kind,
    /// What is moved or resized.
    ids: Vec<ItemId>,
    /// What a click selects, or with `add` adds or removes.
    click: Option<ItemId>,
    /// Shift was held at the press.
    add: bool,
    /// Selects what a Shift-drag moves, once the press turns out to be one.
    select: Option<Action>,
    /// `ids` is the caret's own frame, or the group it is in: the caret stays during a drag.
    keeps_caret: bool,
    /// Alt was held at the press: the drag moves a copy.
    copy: bool,
    locked: bool,
    /// The drag, once the pointer has moved far enough to be one.
    drag: Option<SelectionTool>,
    state: State,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum State {
    /// Nothing in the document has changed.
    Waiting,
    /// A drag was refused and said so.
    Refused,
    /// The drag's previews are in an open interaction.
    Begun,
}

/// The selection as the drags see it: the selected objects, or the caret's frame with a caret. The
/// second value says it is the caret's frame.
fn target(cx: &ToolContext) -> Option<(Selection, bool)> {
    if !cx.selection.items.is_empty() {
        // A selected graphic shows its own handles, not its frame's.
        return (!cx.selection.content).then(|| (Selection::items(cx.selection.items.clone()), false));
    }
    let frame = crate::caret_frame(cx.doc, cx.cache, cx.selection)?;
    Some((Selection::items(vec![frame]), true))
}

/// The frame that holds the caret and the eight handles (canvas) a Cmd-drag resizes it by. `None` with
/// objects selected: the canvas draws the handles of those anyway.
pub fn handles(cx: &ToolContext) -> Option<(ItemId, [Point; 8])> {
    let (sel, true) = target(cx)? else { return None };
    let id = *sel.items.first()?;
    // Parent pages and document pages are never on the canvas together.
    cx.layout.slot(cx.doc.find(id)?.spread)?;
    Some((id, select::box_handles(&cx.with_selection(&sel))?))
}

/// Whether a press at `p` with Cmd held is one of these gestures, `clicks` being its place in a run of
/// presses. Otherwise it goes to the selection tool the Type tool borrows, Direct Selection with `direct`:
///
/// 1. a handle of the caret's frame or of the selection is taken here, but the second press of a double
///    click on a selected object's fits its frame, which the Selection tool does;
/// 2. what is drawn on the selection is the borrowed tool's;
/// 3. an object is taken here;
/// 4. with nothing under it the press is the borrowed tool's, so it never draws a text frame.
pub fn takes_press(cx: &ToolContext, p: Point, mods: Mods, clicks: u8, direct: bool) -> bool {
    if target(cx).is_some_and(|(sel, _)| SelectionTool::resizing(&cx.with_selection(&sel), p).is_some()) {
        return direct || clicks != 2 || cx.selection.items.is_empty();
    }
    !SelectionTool::new(direct).takes_on_selection(cx, p, mods.alt) && cx.hit(p).is_some()
}

/// The cursor over canvas point `p` while Cmd is held and no button is down. `None` where a press is
/// none of these gestures.
pub(crate) fn hover_cursor(cx: &ToolContext, p: Point, mods: Mods) -> Option<Cursor> {
    if let Some(c) = target(cx).and_then(|(sel, _)| select::box_handle_cursor(&cx.with_selection(&sel), p)) {
        return Some(c);
    }
    cx.hit(p).map(|_| if mods.alt { Cursor::Copy } else { Cursor::Move })
}

fn select_action(ids: &[ItemId]) -> Action {
    Action::Exec("selection.set".into(), json!({"ids": ids.iter().map(|i| i.0).collect::<Vec<_>>()}))
}

fn say(text: &str) -> Action {
    Action::Status(text.into(), json!({}))
}

impl FrameGesture {
    fn new(ev: &PointerEvent, kind: Kind) -> Self {
        FrameGesture {
            start: ev.pos,
            at: ev.pos,
            pressed: ev.time,
            kind,
            ids: vec![],
            click: None,
            add: ev.mods.shift,
            select: None,
            keeps_caret: false,
            copy: false,
            locked: false,
            drag: None,
            state: State::Waiting,
        }
    }

    /// The gesture a press with Cmd held starts, where [`takes_press`] gives it to the Type tool. `None`
    /// with nothing under it.
    pub(crate) fn press(cx: &ToolContext, ev: &PointerEvent) -> Option<(Self, Vec<Action>)> {
        let caret = crate::caret_frame(cx.doc, cx.cache, cx.selection).filter(|_| cx.selection.items.is_empty());
        if let Some((sel, keeps_caret)) = target(cx)
            && SelectionTool::resizing(&cx.with_selection(&sel), ev.pos).is_some()
        {
            // A click selects the caret's frame as a click inside it does; selected objects stay so.
            // With Shift it adds or removes the object under the handle, as a Shift-click beside it does.
            let under = cx.hit(ev.pos).map(|(_, id)| id).filter(|_| ev.mods.shift);
            let single = sel.items.first().copied().filter(|_| sel.items.len() == 1);
            let click = under.or(caret.and_then(|f| cx.doc.top_level_of(f))).or(single);
            let locked = sel.items.iter().all(|id| cx.doc.is_locked(*id));
            let g = Self { ids: sel.items, click, keeps_caret, locked, ..Self::new(ev, Kind::Resize(Resize::Undecided)) };
            return Some((g, vec![]));
        }
        let (_, id) = cx.hit(ev.pos)?;
        let keeps_caret = caret.is_some_and(|f| cx.doc.top_level_of(f) == Some(id));
        let selected = cx.selection.contains(id) && !cx.selection.content;
        let mut ids = if selected || ev.mods.shift { cx.selection.items.clone() } else { vec![] };
        if !ids.contains(&id) {
            ids.push(id);
        }
        // Another object than the caret's is selected at once, so the drag shows what it moves. With Shift a
        // click may still take it away again, so that waits for the drag.
        let mut select = (!keeps_caret && !selected).then(|| select_action(&ids));
        let out = if ev.mods.shift { vec![] } else { select.take().into_iter().collect() };
        let locked = cx.doc.is_locked(id);
        let g = Self { ids, click: Some(id), select, keeps_caret, copy: ev.mods.alt, locked, ..Self::new(ev, Kind::Move) };
        Some((g, out))
    }

    /// When the press will have been held still long enough to change the gesture.
    pub(crate) fn hold_until(&self) -> Option<f64> {
        (matches!(self.kind, Kind::Resize(Resize::Undecided)) && !self.locked).then_some(self.pressed? + HOLD_MS)
    }

    /// A drag is under way in an open interaction.
    pub(crate) fn begun(&self) -> bool {
        self.state == State::Begun
    }

    pub(crate) fn drag(&mut self, cx: &ToolContext, ev: &PointerEvent) -> Vec<Action> {
        self.at = ev.pos;
        let moved = (ev.pos - self.start).hypot() >= cx.tol(3.0);
        let mut out = vec![];
        if let Kind::Resize(how) = &mut self.kind
            && matches!(how, Resize::Undecided)
            && !self.locked
        {
            // The pointer was still until this event, so it may be the first one to tell of the hold and be
            // a move already.
            let held = self.pressed.zip(ev.time).is_some_and(|(from, to)| to - from >= HOLD_MS);
            if held {
                *how = Resize::Live;
                out.push(say(LIVE));
            } else if moved {
                *how = Resize::Outline(None);
            }
        }
        if self.drag.is_none() {
            if !moved {
                return out;
            }
            out.extend(self.select.take());
            if self.locked {
                // Said once: the drag changes nothing.
                if std::mem::replace(&mut self.state, State::Refused) != State::Refused {
                    out.push(say(LOCKED));
                }
                return out;
            }
        }
        let sel = Selection::items(self.ids.clone());
        let cx = &cx.with_selection(&sel);
        if self.drag.is_none() {
            // The document is still as it was at the press.
            self.drag = match self.kind {
                Kind::Resize(_) => SelectionTool::resizing(cx, self.start),
                _ => Some(SelectionTool::moving(cx, self.start)),
            };
        }
        let Some(tool) = &mut self.drag else { return out };
        // Cmd means these gestures here, not what it adds to the Selection tool's drags: scaling the text
        // and moving without snapping.
        let alt = if matches!(self.kind, Kind::Move) { self.copy } else { ev.mods.alt };
        let ev = PointerEvent { mods: Mods { cmd: false, ctrl: false, alt, ..ev.mods }, ..*ev };
        for action in tool.drag_to(cx, &ev) {
            let Action::Preview(cmd, mut params) = action else { continue };
            params["ids"] = json!(self.ids.iter().map(|i| i.0).collect::<Vec<_>>());
            if self.copy && self.keeps_caret {
                params["keepSelection"] = json!(true);
            }
            if let Kind::Resize(Resize::Outline(shown)) = &mut self.kind {
                *shown = outline(cx, &params, self.ids.first().copied()).map(|path| (path, params));
                continue;
            }
            if std::mem::replace(&mut self.state, State::Begun) != State::Begun {
                out.push(Action::Begin(self.label().into()));
            }
            out.push(Action::Preview(cmd, params));
        }
        out
    }

    fn label(&self) -> &'static str {
        match self.kind {
            Kind::Resize(_) => "Resize Frame",
            _ if self.copy => "Duplicate",
            _ => "Move",
        }
    }

    pub(crate) fn release(mut self, cx: &ToolContext, ev: &PointerEvent) -> Vec<Action> {
        let mut out = self.finish(cx, ev);
        // A hold that shows only now never composed as it went. What the release says itself stands.
        out.retain(|a| !matches!(a, Action::Status(text, _) if text == LIVE));
        out.splice(0..0, self.end_status());
        out
    }

    /// Takes [`LIVE`] off the status line when the gesture ends, however it ends.
    pub(crate) fn end_status(&self) -> Option<Action> {
        matches!(self.kind, Kind::Resize(Resize::Live)).then(|| say(""))
    }

    fn finish(&mut self, cx: &ToolContext, ev: &PointerEvent) -> Vec<Action> {
        if self.drag.is_some() {
            // Shift or Alt pressed or released since the last drag event changes what the release commits.
            let mut out = self.drag(cx, ev);
            if let Kind::Resize(Resize::Outline(shown)) = &mut self.kind {
                let Some((_, params)) = shown.take().filter(|(_, p)| p["from"] != p["to"]) else { return vec![] };
                return vec![Action::Begin("Resize Frame".into()), Action::Preview("transform.resize".into(), params), Action::Commit];
            }
            if self.state == State::Begun {
                out.push(Action::Commit);
            }
            return out;
        }
        if self.state == State::Refused {
            // The frame is selected all the same; why it did not move stays on the status line.
            return self.click.filter(|_| self.keeps_caret).map(|id| select_action(&[id])).into_iter().collect();
        }
        // A release away from the press, with no drag in between, isn't a click.
        if (ev.pos - self.start).hypot() >= cx.tol(3.0) {
            return vec![];
        }
        let Some(id) = self.click else { return vec![] };
        let (text, values) = crate::selected_message(cx.doc, id);
        if self.add {
            let toggle = Action::Exec("selection.toggle".into(), json!({"id": id.0}));
            let said = if cx.selection.contains(id) { say("Object deselected.") } else { Action::Status(text, values) };
            return vec![toggle, said];
        }
        // An object anchored in the frame's text is selected itself, where its frame is in front.
        if matches!(self.kind, Kind::Move)
            && let Some(object) = crate::anchored::at(cx.doc, cx.cache, cx.layout, self.start)
            && cx.doc.top_level_of(object.frame) == Some(id)
        {
            let select = Action::Exec("anchored.select".into(), crate::anchored::params(object.sel));
            return vec![select, say("Anchored object selected.")];
        }
        let mut out = vec![];
        if cx.selection.items != [id] || cx.selection.content {
            out.push(select_action(&[id]));
        }
        out.push(Action::Status(text, values));
        out
    }

    pub(crate) fn overlays(&self, cx: &ToolContext) -> Vec<Overlay> {
        let mut out = self.drag.as_ref().map(|t| t.snap_guides().to_vec()).unwrap_or_default();
        match &self.kind {
            Kind::Resize(Resize::Outline(Some((path, _)))) => {
                let layer = self.ids.first().and_then(|id| cx.doc.item(*id)).and_then(|it| cx.doc.layer(it.layer));
                let role = layer.map_or(OverlayRole::ObjectDefault, |l| OverlayRole::Layer(l.color));
                out.push(Overlay::Path { path: path.clone(), role, dashed: false });
            }
            Kind::Resize(Resize::Live) => out.push(Overlay::Tip { p: self.at, text: LIVE.into() }),
            _ => {}
        }
        out
    }

    pub(crate) fn cursor(&self, cx: &ToolContext) -> Cursor {
        match &self.kind {
            _ if self.state == State::Refused => Cursor::NotAllowed,
            Kind::Move => {
                if self.copy {
                    Cursor::Copy
                } else {
                    Cursor::Move
                }
            }
            Kind::Resize(_) => {
                // Before the drag the handle is under the press; after, the drag knows which it is.
                let sel = Selection::items(self.ids.clone());
                match &self.drag {
                    Some(tool) => crate::Tool::cursor(tool, &cx.with_selection(&sel), self.at, Mods::default()),
                    None => select::box_handle_cursor(&cx.with_selection(&sel), self.start).unwrap_or(Cursor::Move),
                }
            }
        }
    }
}

/// The new box a `transform.resize` with `params` gives, on the canvas: `to` on its spread, or with
/// `own` in the space of object `id`.
fn outline(cx: &ToolContext, params: &Value, id: Option<ItemId>) -> Option<BezPath> {
    let v = |i: usize| params["to"].get(i).and_then(Value::as_f64);
    let to = Rect::new(v(0)?, v(1)?, v(2)?, v(3)?);
    let id = id?;
    let xf = if params["own"] == true { cx.item_canvas_xf(id)? * cx.doc.item(id)?.xf } else { cx.layout.xf(cx.doc.find(id)?.spread) };
    Some(xf * to.to_path(0.1))
}
