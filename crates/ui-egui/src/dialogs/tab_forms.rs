//! The tab ruler as an app-defined framework component, the X field and the words that go with it, which the Tabs panel
//! and the tabs page of Paragraph Style Options share, and that page: the alignment buttons, the stop's position, leader
//! and align-on character, Clear All, and the ruler.
//!
//! On the ruler a click on the strip adds a stop or selects one, an Alt-click gives a stop its next alignment, a drag
//! moves a stop (off the ruler it deletes it), and the triangles are the first-line, left and right indents, which a
//! click selects and a drag moves. By keyboard the stops and the triangles are one Tab stop: the arrows go from one to
//! the next, Enter or Space selects the focused one, the arrows along the ruler then move it, Alt+Enter gives a stop its
//! next alignment and Delete deletes it.

use crate::DesignApp;
use crate::dialogs::Dialog;
use crate::i18n::tr;
use crate::panels::tabs::{Picked, RulerEdit, tab_icon};
use craft_behavior::{EditEvent, Granularity, HitLevel, HitPriority, Intent, Metrics, NavShape, PartKey, PartRef, PressPhase, Roving, Sense};
use craft_keymap::{Chord, Key, Mods};
use craft_ui_widgets::buttons::ToggleButton;
use craft_ui_widgets::contract::{
    Access, Bind, Common, Component, Cx, Focus as _, MeasureCx, Name, NoValue, Outcome, PaintUi, PartsCx, Pointer as _, Politeness, Props as _,
    Remember as _, Role, Show as _, ShowContainer as _, Sizing, announce,
};
use craft_ui_widgets::layout_components::{Row, Stack};
use craft_ui_widgets::primitives::IconSpec;
use craft_ui_widgets::runtime::commands::FireSource;
use craft_ui_widgets::runtime::focus::{ActivateKeys, FocusShape, KeyUse};
use craft_ui_widgets::style::{ComponentStyle, Flags, FocusLook, StyleCx};
use craft_ui_widgets::text::TextField;
use designcraft_doc::{ParaProps, TabAlign, TabStop};
use designcraft_engine::cmd::tabs::{Indents, MAX_POSITION, Marker};
use designcraft_geom::{Unit, format_measure};
use egui::{Align2, Pos2, Rect, Stroke, Ui, Vec2, pos2, vec2};
use serde_json::{Value, json};

/// The ruler's depth across its scale, the depth of the tab strip at its outer edge and the inset of position 0 from
/// the ruler's start.
pub(crate) const HEIGHT: f32 = 40.0;
const STRIP: f32 = 15.0;
pub(crate) const PAD: f32 = 10.0;
/// How far off the ruler a dragged stop has to go to be deleted.
const OFF: f32 = 24.0;
/// How far a press reaches a stop or a triangle along the ruler, and a triangle across it.
const REACH: f32 = 6.0;
const DEPTH: f32 = 10.0;
/// The step of the arrow keys, in points; Shift takes ten.
const STEP: f64 = 1.0;

const AREA: PartKey = PartKey::new("ruler");
const STOP: PartKey = PartKey::new("stop");
const MARKER: PartKey = PartKey::new("marker");

/// Next alignment of the focused stop, the keys' Alt-click.
const NEXT_ALIGNMENT: Chord = Chord::new(Mods::ALT, Key::Enter);

/// The look of the ruler: no surface of its own, the painting is the ruler's.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct TabRulerStyle {
    focus: FocusLook,
}

impl ComponentStyle for TabRulerStyle {
    fn focus(&self) -> Option<&FocusLook> {
        Some(&self.focus)
    }

    fn metrics(&self) -> Metrics {
        Metrics::new()
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Grab {
    Item(Picked),
    New,
}

/// A drag in progress: what, where (points) and whether it is off the ruler.
#[derive(Clone, Copy, Debug)]
struct Drag {
    grab: Grab,
    pos: f64,
    off: bool,
}

#[derive(Clone, Default)]
struct Held {
    drag: Option<Drag>,
    /// The positions of the stops when the press began: a press names a stop by its index, so it ends when they change.
    stops: Vec<u64>,
}

/// What a ruler reports: its response and the edit made in this pass, and whether the keyboard (or an assistive
/// technology) made it.
#[derive(Debug)]
pub(crate) struct RulerOutput {
    pub(crate) response: egui::Response,
    pub(crate) edit: Option<RulerEdit>,
    pub(crate) by_key: bool,
}

impl Outcome for RulerOutput {
    type Value = NoValue;

    fn response(&self) -> &egui::Response {
        &self.response
    }
}

/// The tab ruler: the stops and indents of a paragraph over a scale as wide as its column, from the edge its lines start
/// at. It lies along the lines: across, or down for vertical text.
#[derive(craft_ui_widgets::contract::Component, craft_ui_widgets::contract::Props)]
#[component(content_painter)]
pub(crate) struct TabRuler {
    #[common]
    common: Common,
    lang: String,
    tabs: Vec<TabStop>,
    indents: Indents,
    unit: Unit,
    picked: Option<Picked>,
    /// The spacing of the default stops, in points.
    interval: f64,
    vertical: bool,
    /// Points to pixels; `None` fits the column into the length offered.
    scale: Option<f32>,
    edit: Option<RulerEdit>,
    by_key: bool,
    drag: Option<Drag>,
}

impl TabRuler {
    /// A ruler named "Tabs" in `lang` over `tabs` and `indents`, its scale in `unit`, with `picked` selected. `interval`
    /// is the spacing of the default stops.
    pub(crate) fn new(lang: &str, tabs: Vec<TabStop>, indents: Indents, unit: Unit, interval: f64, picked: Option<Picked>) -> Self {
        TabRuler {
            common: Common::new(),
            lang: lang.to_owned(),
            tabs,
            indents,
            unit,
            picked,
            interval,
            vertical: false,
            scale: None,
            edit: None,
            by_key: false,
            drag: None,
        }
        .label(tr(lang, "Tabs").to_owned())
        // Position 0 is at the column's edge, not at the interface's start edge.
        .ltr_axis()
    }

    /// The ruler's scale in pixels to the point, when the panel keeps it at the view's zoom (over its text frame).
    pub(crate) fn scale(mut self, scale: Option<f32>) -> Self {
        self.scale = scale;
        self
    }

    /// Whether the ruler runs down, for vertical text.
    pub(crate) fn vertical(mut self, vertical: bool) -> Self {
        self.vertical = vertical;
        self
    }

    fn geometry(&self, rect: Rect) -> Geometry {
        let (lo, hi, depth) = if self.vertical { (rect.min.y, rect.max.y, rect.width()) } else { (rect.min.x, rect.max.x, rect.height()) };
        let width = self.indents.width;
        let scale = self.scale.filter(|s| s.is_finite() && *s > 0.0).unwrap_or(((hi - lo - 2.0 * PAD) / width as f32).max(0.01));
        let (zero, sign) = if self.indents.rtl { (hi - PAD, -1.0) } else { (lo + PAD, 1.0) };
        Geometry { rect, vertical: self.vertical, lo, hi, depth, zero, sign, scale, width }
    }

    /// What the ruler shows, in the order the keyboard goes through it: the stops, then the triangles.
    fn items(&self) -> impl Iterator<Item = Picked> + use<> {
        (0..self.tabs.len()).map(Picked::Stop).chain(Marker::ALL.into_iter().map(Picked::Marker))
    }

    fn position(&self, item: Picked) -> Option<f64> {
        match item {
            Picked::Stop(i) => self.tabs.get(i).map(|stop| stop.position),
            Picked::Marker(m) => Some(self.indents.position(m)),
        }
    }

    /// The part of the ruler that is `item`'s: its reach along the ruler, and the strip or its half of the bar.
    fn area(&self, g: &Geometry, item: Picked) -> Rect {
        let at = self.position(item).map_or(g.lo, |pt| g.mark(pt)).max(g.lo).min(g.hi);
        let (near, far) = match item {
            Picked::Stop(_) => (0.0, STRIP),
            Picked::Marker(Marker::First) => (STRIP, STRIP + DEPTH),
            Picked::Marker(_) => (g.depth - DEPTH, g.depth),
        };
        g.band(at - REACH, at + REACH, near, far)
    }

    /// What the pointer at `p` takes hold of.
    fn hit(&self, g: &Geometry, p: Pos2) -> Option<Grab> {
        let (at, across) = g.read(p);
        if !(g.lo..=g.hi).contains(&at) {
            return None;
        }
        let away = |item: Picked| self.position(item).map_or(f32::INFINITY, |pt| (g.mark(pt) - at).abs());
        if (STRIP..=g.depth).contains(&across) {
            let near = |m: Marker| away(Picked::Marker(m)) <= REACH;
            let grab = |m: Marker| Some(Grab::Item(Picked::Marker(m)));
            if across <= STRIP + DEPTH && near(Marker::First) {
                return grab(Marker::First);
            }
            return [Marker::Left, Marker::Right].into_iter().find(|m| across >= g.depth - DEPTH && near(*m)).and_then(grab);
        }
        if !(-2.0..=STRIP).contains(&across) {
            return None;
        }
        let nearest =
            (0..self.tabs.len()).map(|i| (Picked::Stop(i), away(Picked::Stop(i)))).filter(|(_, d)| *d <= REACH).min_by(|a, b| a.1.total_cmp(&b.1));
        Some(nearest.map_or(Grab::New, |(item, _)| Grab::Item(item)))
    }

    /// The pointer's edits: a press that moves takes a stop or an indent and drags it; one that does not is a click that
    /// selects what is under it, or adds a stop on the strip. An Alt-click gives a stop its next alignment and adds none.
    fn pointer(&mut self, cx: &mut Cx<'_, Self>, g: &Geometry) {
        let mut held = cx.memory::<Held>().clone();
        // The parts of the ruler share its press: which one is under the pointer follows from the place alone.
        let parts = std::iter::once(PartRef::from(AREA)).chain(self.items().map(part_of));
        let press = parts.map(|part| cx.part(part).press).find(|press| press.phase.is_press());
        let stops: Vec<u64> = self.tabs.iter().map(|stop| stop.position.to_bits()).collect();
        if press.as_ref().is_none_or(|press| matches!(press.phase, PressPhase::Down { .. })) {
            held = Held { drag: None, stops: stops.clone() };
        }
        let same = held.stops == stops;
        if !same {
            held.drag = None;
        }
        let alt = press.as_ref().is_some_and(|press| press.mods.alt);
        match press.map(|press| press.phase) {
            Some(PressPhase::DragStart { start, pos, .. }) if same => {
                if let Some(grab) = self.hit(g, start.origin) {
                    held.drag = Some(Drag { grab, pos: 0.0, off: false });
                    if let Grab::Item(item) = grab {
                        self.edit = Some(RulerEdit::Select(Some(item)));
                    }
                }
                self.follow(&mut held, g, pos);
            }
            Some(PressPhase::Drag { pos, .. }) => self.follow(&mut held, g, pos),
            Some(PressPhase::Release { start, pos, click, .. }) => {
                self.follow(&mut held, g, pos);
                if let Some(d) = held.drag.take() {
                    self.edit = Some(match d.grab {
                        Grab::Item(Picked::Stop(i)) if d.off => RulerEdit::Remove(i),
                        Grab::Item(Picked::Stop(i)) => RulerEdit::Move(i, d.pos),
                        Grab::Item(Picked::Marker(m)) => RulerEdit::Indent(m, d.pos),
                        Grab::New => RulerEdit::Add(d.pos),
                    });
                } else if click && same {
                    self.edit = match self.hit(g, start.origin) {
                        Some(Grab::Item(Picked::Stop(i))) if alt => Some(RulerEdit::Cycle(i)),
                        Some(Grab::Item(item)) => Some(RulerEdit::Select(Some(item))),
                        Some(Grab::New) => (!alt).then(|| RulerEdit::Add(g.to_pt(g.read(start.origin).0).clamp(0.0, g.width))),
                        None => self.picked.map(|_| RulerEdit::Select(None)),
                    };
                }
            }
            Some(PressPhase::Cancel { .. }) => held.drag = None,
            _ => {}
        }
        self.drag = held.drag;
        *cx.memory::<Held>() = held;
    }

    /// A drag's position and whether it has left the ruler, at the pointer `pos`.
    fn follow(&self, held: &mut Held, g: &Geometry, pos: Pos2) {
        let Some(d) = held.drag.as_mut() else { return };
        let (at, across) = g.read(pos);
        let pt = g.to_pt(at).clamp(0.0, g.width);
        d.pos = match d.grab {
            Grab::Item(Picked::Marker(m)) => self.indents.clamp(m, pt),
            _ => pt,
        };
        d.off = matches!(d.grab, Grab::Item(Picked::Stop(_))) && !(-OFF..=g.depth + OFF).contains(&across);
    }

    /// The keyboard's edits, with the focus on `item`.
    fn keys(&mut self, cx: &mut Cx<'_, Self>, item: Picked) {
        self.by_key = true;
        let picked = self.picked == Some(item);
        if cx.take_claimed(NEXT_ALIGNMENT) {
            if let Picked::Stop(i) = item {
                self.edit = Some(RulerEdit::Cycle(i));
            }
            return;
        }
        if cx.part_activated(part_of(item)) == Some(FireSource::Key) {
            self.edit = Some(RulerEdit::Select((!picked).then_some(item)));
            return;
        }
        let delete = [true, false].into_iter().any(|forward| cx.intents().take_exact(&Intent::delete(forward, Granularity::Unit)));
        if delete
            && picked
            && let Picked::Stop(i) = item
        {
            self.edit = Some(RulerEdit::Remove(i));
            // The next stop takes this one's place; after the last one, the focus goes back.
            if i + 1 == self.tabs.len() {
                cx.focus_part(part_of(i.checked_sub(1).map_or(Picked::Marker(Marker::First), Picked::Stop)));
            }
            return;
        }
        let Some((way, mods)) = cx.intents().take_nudge() else { return };
        if mods.alt || mods.ctrl || mods.cmd {
            return;
        }
        let (along, across) = if self.vertical { (way.y, way.x) } else { (way.x, way.y) };
        let along = if self.indents.rtl { -along } else { along };
        if picked && along != 0.0 {
            let Some(old) = self.position(item) else { return };
            let by = f64::from(along.signum()) * STEP * if mods.shift { 10.0 } else { 1.0 };
            self.edit = step_by(item, old, by, &self.indents, &self.tabs);
            // Among the others, sorted by position, the moved stop keeps the focus.
            if let (Picked::Stop(i), Some(RulerEdit::Move(_, to))) = (item, &self.edit) {
                let before = self.tabs.iter().enumerate().filter(|(j, stop)| *j != i && stop.position < *to - designcraft_doc::SAME_TAB_POSITION);
                cx.focus_part(part_of(Picked::Stop(before.count())));
            }
        } else {
            let order: Vec<Picked> = self.items().collect();
            let forward = if along != 0.0 { along > 0.0 } else { across > 0.0 };
            let at = order.iter().position(|other| *other == item);
            let next = at.and_then(|at| if forward { order.get(at + 1) } else { at.checked_sub(1).and_then(|at| order.get(at)) });
            if let Some(next) = next {
                cx.focus_part(part_of(*next));
            }
        }
    }

    /// The name of `item`: its kind first, then its alignment and position.
    fn item_name(&self, item: Picked) -> String {
        let position = format_measure(self.position(item).unwrap_or(0.0), self.unit);
        match item {
            Picked::Stop(i) => {
                let align = self.tabs.get(i).map(|stop| stop.align).unwrap_or_default();
                tr(&self.lang, "Tab stop, {alignment}, {position}")
                    .replace("{alignment}", tr(&self.lang, align_word(align)))
                    .replace("{position}", &position)
            }
            Picked::Marker(m) => format!("{}, {position}", tr(&self.lang, marker_word(m))),
        }
    }
}

/// The part of `item`.
fn part_of(item: Picked) -> PartRef {
    match item {
        Picked::Stop(i) => STOP.at(i as u64),
        Picked::Marker(m) => MARKER.at(Marker::ALL.iter().position(|other| *other == m).unwrap_or(0) as u64),
    }
}

/// `item` stepped by `by` points from `old`, or as near as it can go; `None` when it stays. A stop passes the places other
/// stops of `tabs` hold, a point at a time, so that a held key deletes none on its way; with none free before the limit
/// it stays.
fn step_by(item: Picked, old: f64, by: f64, indents: &Indents, tabs: &[TabStop]) -> Option<RulerEdit> {
    let Picked::Stop(i) = item else { return move_to(item, old, old + by, indents) };
    let held = |at: f64| tabs.iter().enumerate().any(|(j, stop)| j != i && (stop.position - at).abs() < designcraft_doc::SAME_TAB_POSITION);
    let mut to = (old + by).clamp(0.0, MAX_POSITION);
    while held(to) {
        to += STEP.copysign(by);
        if !(0.0..=MAX_POSITION).contains(&to) {
            return None;
        }
    }
    move_to(item, old, to, indents)
}

/// `item` moved from `old` to `to`, or as near as it can go; `None` when it stays. A stop there is replaced.
fn move_to(item: Picked, old: f64, to: f64, indents: &Indents) -> Option<RulerEdit> {
    let to = match item {
        Picked::Stop(_) => to.clamp(0.0, MAX_POSITION),
        Picked::Marker(m) => indents.clamp(m, to),
    };
    ((to - old).abs() > 1e-9).then_some(match item {
        Picked::Stop(i) => RulerEdit::Move(i, to),
        Picked::Marker(m) => RulerEdit::Indent(m, to),
    })
}

/// Where the ruler's parts are on screen. A place on it is how far along the ruler it is (a screen x, or y on a vertical
/// ruler) and how far across from the outer edge of the tab strip.
struct Geometry {
    rect: Rect,
    vertical: bool,
    /// The ruler's ends along it.
    lo: f32,
    hi: f32,
    depth: f32,
    /// Where position 0 is, and which way positions grow.
    zero: f32,
    sign: f32,
    scale: f32,
    /// The column's width in points.
    width: f64,
}

impl Geometry {
    fn along(&self, pt: f64) -> f32 {
        self.zero + self.sign * pt as f32 * self.scale
    }

    /// Where the mark of a stop or an indent at `pt` is: one outside the column stays on the ruler, at its end.
    fn mark(&self, pt: f64) -> f32 {
        let at = self.along(pt);
        if (0.0..=self.width).contains(&pt) { at } else { at.max(self.lo + PAD / 2.0).min(self.hi - PAD / 2.0) }
    }

    /// The position at `along`, to half a point.
    fn to_pt(&self, along: f32) -> f64 {
        (((along - self.zero) * self.sign / self.scale) as f64 * 2.0).round() / 2.0
    }

    /// The tab strip of a vertical ruler is on its right edge, which is the side the lines' tops face.
    fn place(&self, along: f32, across: f32) -> Pos2 {
        if self.vertical { pos2(self.rect.max.x - across, along) } else { pos2(along, self.rect.min.y + across) }
    }

    fn read(&self, p: Pos2) -> (f32, f32) {
        if self.vertical { (p.y, self.rect.max.x - p.x) } else { (p.x, p.y - self.rect.min.y) }
    }

    fn band(&self, from: f32, to: f32, near: f32, far: f32) -> Rect {
        Rect::from_two_pos(self.place(from, near), self.place(to, far))
    }

    /// Whether `along` is past the end the positions grow towards.
    fn past_end(&self, along: f32) -> bool {
        if self.sign > 0.0 { along > self.hi } else { along < self.lo }
    }
}

impl Component for TabRuler {
    const ROLE: Role = Role::GROUP;
    const OVERLAYS: bool = false;
    const KEYS: KeyUse = KeyUse::CANVAS.with_activate(ActivateKeys::Both).with_deletes().with_chrome_key(false).with_claims(&[NEXT_ALIGNMENT]);
    type Style = TabRulerStyle;
    type Output = RulerOutput;

    fn style(cx: &StyleCx<'_>, _: TabRulerStyleKey) -> TabRulerStyle {
        TabRulerStyle { focus: cx.focus_look() }
    }

    fn measure(&mut self, _: &MeasureCx<'_, Self>) -> Vec2 {
        if self.vertical { vec2(HEIGHT, 120.0) } else { vec2(120.0, HEIGHT) }
    }

    fn sense(&self) -> Sense {
        Sense::HOVER
    }

    fn parts(&mut self, rect: Rect, cx: &mut PartsCx<'_, Self>) {
        cx.part(AREA, rect).sense(Sense::CLICK | Sense::DRAG).pointer_only("the X field adds a stop");
        let g = self.geometry(rect);
        for item in self.items() {
            let part = cx
                .part(part_of(item), self.area(&g, item))
                .sense(Sense::CLICK | Sense::DRAG)
                .priority(HitPriority::new(HitLevel::Handle, 0))
                .exact_hit()
                .focusable()
                .nudges()
                .deletes()
                .focus_shape(FocusShape::Rect);
            if self.picked == Some(item) {
                part.selected().flags(Flags::SELECTED);
            }
        }
        cx.roving(Roving::new(NavShape::Flat));
    }

    fn update(&mut self, cx: &mut Cx<'_, Self>) {
        let g = self.geometry(cx.rect);
        self.pointer(cx, &g);
        if self.edit.is_some() || self.drag.is_some() || !cx.resolved.enabled {
            return;
        }
        // An assistive technology's click is Enter on that item.
        if let Some(item) = self.items().find(|item| cx.part_activated(part_of(*item)) == Some(FireSource::Access)) {
            self.by_key = true;
            self.edit = Some(RulerEdit::Select((self.picked != Some(item)).then_some(item)));
            return;
        }
        let focused = cx.active_part();
        if let Some(item) = self.items().find(|item| focused == Some(part_of(*item))) {
            self.keys(cx, item);
        }
    }

    fn access(&self, access: &mut Access, _: &Cx<'_, Self>) {
        for item in self.items() {
            access.node(part_of(item), Role::BUTTON).name = Name::Text(self.item_name(item));
        }
    }

    fn paint(&mut self, ui: &mut PaintUi<'_>, cx: &Cx<'_, Self>) {
        let g = self.geometry(cx.rect);
        let content = ui.content_painter(cx);
        paint_ruler(&content, self, &g, self.drag);
    }

    fn finish(self, cx: Cx<'_, Self>) -> RulerOutput {
        RulerOutput { response: cx.response.clone(), edit: self.edit, by_key: self.by_key }
    }
}

/// The strip with the default stops, the scale with its ticks in the document's unit, the indent markers and the stops.
fn paint_ruler(content: &craft_ui_widgets::primitives::ContentPainterCx<'_>, r: &TabRuler, g: &Geometry, drag: Option<Drag>) {
    let p = &content.painter;
    let t = crate::theme::Tokens::get(p.ctx());
    let line = |at: f32, near: f32, far: f32, stroke: Stroke| p.line_segment([g.place(at, near), g.place(at, far)], stroke);
    p.rect_filled(g.band(g.lo, g.hi, 0.0, STRIP), 0.0, t.panel_darker);
    p.rect_filled(g.band(g.lo, g.hi, STRIP, g.depth), 0.0, t.ruler);
    let end = g.along(g.width);
    if !g.past_end(end) {
        p.rect_filled(g.band(end, if g.sign > 0.0 { g.hi } else { g.lo }, 0.0, g.depth), 0.0, t.input.gamma_multiply(0.7));
    }
    let tick = Stroke::new(1.0, t.ruler_tick);
    line(g.zero, 0.0, g.depth, tick);
    line(end, 0.0, g.depth, tick);
    let (major, sub) = r.unit.ruler_ticks(g.scale as f64);
    let font = egui::FontId::proportional(9.0);
    // A number stands beside its tick, on the side positions grow towards, and upright on a vertical ruler too.
    let anchor = match (g.vertical, g.sign > 0.0) {
        (false, true) => Align2::LEFT_TOP,
        (true, true) | (false, false) => Align2::RIGHT_TOP,
        (true, false) => Align2::RIGHT_BOTTOM,
    };
    let bar = g.depth - STRIP;
    let mut k = 0u32;
    while major > 0.0 && k < 2000 {
        let m = k as f64 * major;
        if g.past_end(g.along(m)) {
            break;
        }
        for s in 0..sub.max(1) {
            let at = g.along(m + major * s as f64 / sub.max(1) as f64);
            if g.past_end(at) {
                break;
            }
            let len = if s == 0 {
                bar - 4.0
            } else if sub % 2 == 0 && s == sub / 2 {
                7.0
            } else {
                4.0
            };
            line(at, g.depth - len, g.depth, tick);
        }
        let number = g.place(g.along(m) + 2.0 * g.sign, STRIP + 1.0);
        p.text(number, anchor, crate::canvas::fmt_tick(r.unit.from_pt(m)), font.clone(), t.ruler_text);
        k += 1;
    }
    // Default stops: none before the last stop of the paragraph, and none where they would run together.
    if r.interval > 0.0 && r.interval as f32 * g.scale >= 3.0 {
        let last = r.tabs.iter().map(|stop| stop.position).fold(0.0, f64::max);
        let mut at = ((last / r.interval).floor() + 1.0) * r.interval;
        while at < g.width && !g.past_end(g.along(at)) {
            line(g.along(at), STRIP - 5.0, STRIP, tick);
            at += r.interval;
        }
    }
    // Indent markers: a dragged one follows the pointer, and the first line follows the indent it adds to.
    let ink = t.text_strong;
    let shown = match drag {
        Some(Drag { grab: Grab::Item(Picked::Marker(m)), pos, .. }) => r.indents.moved(m, pos),
        _ => r.indents,
    };
    for m in Marker::ALL {
        let at = g.mark(shown.position(m));
        let (base, tip) = if m == Marker::First { (STRIP, STRIP + 7.0) } else { (g.depth, g.depth - 7.0) };
        let picked = r.picked == Some(Picked::Marker(m));
        let shape = vec![g.place(at - 5.0, base), g.place(at + 5.0, base), g.place(at, tip)];
        p.add(egui::Shape::convex_polygon(shape, if picked { t.accent_strong } else { ink }, Stroke::new(1.0, t.panel_darker)));
        if picked {
            p.circle_stroke(g.place(at, (base + tip) / 2.0), 7.0, Stroke::new(1.5, ink));
        }
    }
    // Tab stops.
    for (i, s) in r.tabs.iter().enumerate() {
        let dragging = drag.filter(|d| d.grab == Grab::Item(Picked::Stop(i)));
        if dragging.is_some_and(|d| d.off) {
            continue;
        }
        let at = g.mark(dragging.map_or(s.position, |d| d.pos));
        let mark = Rect::from_center_size(g.place(at, STRIP - 6.0), vec2(14.0, 14.0));
        if r.picked == Some(Picked::Stop(i)) {
            p.rect_filled(mark.expand(1.0), 2.0, t.accent);
            p.rect_stroke(mark.expand(1.0), 2.0, Stroke::new(1.5, ink), egui::StrokeKind::Inside);
        }
        crate::icons::paint_with(content, mark, tab_icon(s.align), ink);
    }
    if let Some(d) = drag.filter(|d| matches!(d.grab, Grab::New)) {
        crate::icons::paint_with(
            content,
            Rect::from_center_size(g.place(g.along(d.pos), STRIP - 6.0), vec2(16.0, 16.0)),
            "tab-left",
            t.accent_strong,
        );
    }
    if let Some(d) = drag.filter(|d| !d.off) {
        line(g.along(d.pos), 0.0, g.depth, Stroke::new(1.0, t.accent));
    }
}

/// The word for an alignment.
fn align_word(align: TabAlign) -> &'static str {
    match align {
        TabAlign::Left => "Left",
        TabAlign::Center => "Center",
        TabAlign::Right => "Right",
        TabAlign::Char => "Character",
    }
}

/// The word for an indent marker.
fn marker_word(marker: Marker) -> &'static str {
    match marker {
        Marker::First => "First-line indent",
        Marker::Left => "Left indent",
        Marker::Right => "Right indent",
    }
}

/// Says what `edit` did for a screen reader, whose focus is on the ruler or in the X field; `align` is the alignment the
/// stop has now. Selecting and adding show in the focused control itself.
pub(crate) fn say(ctx: &egui::Context, lang: &str, unit: Unit, edit: &RulerEdit, align: TabAlign) {
    let text = match edit {
        RulerEdit::Move(_, to) => tr(lang, "Tab stop moved to {position}").replace("{position}", &format_measure(*to, unit)),
        RulerEdit::Indent(m, to) => {
            tr(lang, "{marker} moved to {position}").replace("{marker}", tr(lang, marker_word(*m))).replace("{position}", &format_measure(*to, unit))
        }
        RulerEdit::Remove(_) => tr(lang, "Tab stop deleted").to_owned(),
        RulerEdit::Cycle(_) => tr(lang, "Alignment {alignment}").replace("{alignment}", tr(lang, align_word(align))),
        RulerEdit::Select(_) | RulerEdit::Add(_) => return,
    };
    announce(ctx, text, Politeness::Polite);
}

/// What the X field asked for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum PositionEdit {
    /// The position typed.
    To(f64),
    /// Steps from the position shown.
    By(f64),
}

impl PositionEdit {
    /// The edit of what is selected on the ruler, `shown` in the field: it goes to the new position or as near as it can,
    /// and nothing happens where that is its place. A typed position replaces a stop there, a step passes the stops of
    /// `tabs`. With nothing selected a typed position adds a stop.
    pub(crate) fn on(self, shown: Option<(Picked, f64)>, indents: &Indents, tabs: &[TabStop]) -> Option<RulerEdit> {
        match (self, shown) {
            (PositionEdit::To(to), Some((item, old))) => move_to(item, old, to, indents),
            (PositionEdit::By(by), Some((item, old))) => step_by(item, old, by, indents, tabs),
            (PositionEdit::To(to), None) => Some(RulerEdit::Add(to)),
            (PositionEdit::By(_), None) => None,
        }
    }
}

/// The X field over the position `shown`, in `unit`: a position typed in any unit, committed with Enter or when the field
/// is left, or Up and Down Arrow, which step it by 1 pt whatever the unit (Shift: 10 pt). Text that is no measure leaves
/// the position as it was. With `halves` the arrows a dialog's measure fields have stand before it.
pub(crate) fn position_field(ui: &mut Ui, label: &str, shown: Option<f64>, unit: Unit, halves: bool) -> Option<PositionEdit> {
    let id = ui.make_persistent_id("tab_position");
    let mut stepped = crate::framework_transform::arrow_steps(ui, id, STEP);
    if halves && let Some(by) = crate::framework_transform::steps_of(ui, id.with("steps"), label, STEP, true) {
        stepped = Some(by);
    }
    let text = shown.filter(|v| v.is_finite()).map(|v| format_measure(v, unit)).unwrap_or_default();
    // As wide as the number fields it stands among.
    let out = TextField::new(label.to_owned(), Bind::given(text.clone())).id(id).width_chars(8).limit(None::<usize>).show(ui);
    if let Some(by) = stepped {
        return Some(PositionEdit::By(by));
    }
    let typed = match out.events.ended() {
        Some(EditEvent::Commit { after, .. } | EditEvent::Set { after, .. }) if *after != text => after.clone(),
        _ => return None,
    };
    designcraft_geom::units::parse_measure(&typed, unit).ok().filter(|v| v.is_finite()).map(PositionEdit::To)
}

/// Tabs: the style's stops on a ruler as wide as the first page's column, edited in `p.tabs` (and the indents in
/// `p.leftIndent` and the others) until OK.
pub(crate) fn tabs(app: &DesignApp, ui: &mut Ui, d: &mut Dialog, pv: &Value, doc: &designcraft_doc::Document) {
    use crate::dialogs::text_forms::{committed_text, push};
    use designcraft_engine::cmd::tabs as engine;
    let lang = app.ui.language.as_str();
    let tr = |s: &str| tr(lang, s).to_string();
    let cur = |d: &Dialog, k: &str| d.fields.get(k).cloned().unwrap_or_else(|| pv[k.trim_start_matches("p.")].clone());
    let mut list: Vec<TabStop> = serde_json::from_value(cur(d, "p.tabs")).unwrap_or_default();
    engine::sort(&mut list);
    let num = |d: &Dialog, k: &str| cur(d, k).as_f64().filter(|v| v.is_finite()).unwrap_or(0.0);
    let props = ParaProps {
        direction: serde_json::from_value(cur(d, "p.direction")).unwrap_or_default(),
        world_ready: cur(d, "p.worldReady").as_bool().unwrap_or(true),
        composer: serde_json::from_value(cur(d, "p.composer")).unwrap_or_default(),
        ..Default::default()
    };
    let width = doc.page(0).and_then(|p| p.column_rects().first().map(|r| r.width())).filter(|w| *w > 1.0).unwrap_or(468.0);
    let mut indents = Indents::new(num(d, "p.leftIndent"), num(d, "p.firstLineIndent"), num(d, "p.rightIndent"), width, props.lines_rtl());
    let unit = doc.settings.horizontal_units;
    let mut sel = d.fields.get("tabsSelected").and_then(Value::as_u64).map(|i| i as usize).filter(|i| *i < list.len());
    let mut align: TabAlign = d.fields.get("tabsAlign").and_then(|v| serde_json::from_value(v.clone()).ok()).unwrap_or_default();
    let mut marker = d.fields.get("tabsMarker").and_then(Value::as_str).and_then(|name| Marker::ALL.into_iter().find(|m| m.name() == name));
    let stop = sel.and_then(|i| list.get(i)).cloned();
    let picked = sel.map(Picked::Stop).or(marker.map(Picked::Marker));
    // Each control's edit, applied to the list below.
    let mut result: Option<Result<Option<usize>, String>> = None;
    // The edits made in the X field and on the ruler, and whether the keyboard made each.
    let mut edits: Vec<(RulerEdit, bool)> = Vec::new();
    Stack::new().id_salt("style_tabs").fill_width().show(ui, |ui, _| {
        Row::new().id_salt("style_tabs_controls").fill_width().show(ui, |ui, _| {
            for (a, tip) in crate::panels::tabs::ALIGNS {
                let shown = stop.as_ref().map_or(align, |s| s.align) == a;
                let out = ToggleButton::new(tr(tip), Bind::given(shown))
                    .icon(IconSpec::svg(crate::icons::id(tab_icon(a))))
                    .icon_only()
                    .id_salt(("style_tab_align", tab_icon(a)))
                    .show(ui);
                if out.events.committed().copied() == Some(true) && !shown {
                    align = a;
                    if let Some(i) = sel {
                        result = Some(engine::change(&mut list, i, Some(a), None, None));
                    }
                }
            }
            let shown = picked.map(|item| match item {
                Picked::Stop(_) => (item, stop.as_ref().map_or(0.0, |s| s.position)),
                Picked::Marker(m) => (item, indents.position(m)),
            });
            if let Some(x) = position_field(ui, &tr("X:"), shown.map(|(_, at)| at), unit, true) {
                edits.extend(x.on(shown, &indents, &list).map(|edit| (edit, matches!(x, PositionEdit::By(_)))));
            }
            let leader = committed_text(ui, "tabs_leader", &tr("Leader:"), stop.as_ref().map_or("", |s| s.leader.as_str()), stop.is_some());
            if let (Some(l), Some(i)) = (leader, sel) {
                result =
                    Some(engine::leader_value(&l, "tabs").map_err(|e| e.to_string()).and_then(|l| engine::change(&mut list, i, None, Some(l), None)));
            }
            let on_char = stop.as_ref().is_some_and(|s| s.align == TabAlign::Char);
            let align_on = committed_text(ui, "tabs_align_on", &tr("Align On:"), stop.as_ref().map_or("", |s| s.align_on.as_str()), on_char);
            if let (Some(c), Some(i)) = (align_on, sel) {
                result = Some(
                    engine::align_on_value(&c, "tabs").map_err(|e| e.to_string()).and_then(|c| engine::change(&mut list, i, None, None, Some(c))),
                );
            }
            if push(ui, "tabs_clear_all", &tr("Clear All"), true) {
                list.clear();
                result = Some(Ok(None));
            }
        });
        let ruler = TabRuler::new(lang, list.clone(), indents, unit, doc.default_tab_interval(), picked)
            .id_salt("style_tab_ruler")
            .sizing(Sizing::FillWidth)
            .show(ui);
        edits.extend(ruler.edit.map(|edit| (edit, ruler.by_key)));
    });
    if let Some(Ok(i)) = &result {
        sel = *i;
    }
    for (edit, by_key) in edits {
        let done = match &edit {
            RulerEdit::Select(item) => {
                (sel, marker) = match item {
                    Some(Picked::Stop(i)) => (Some(*i), None),
                    Some(Picked::Marker(m)) => (None, Some(*m)),
                    None => (None, None),
                };
                continue;
            }
            RulerEdit::Indent(m, x) => {
                indents = indents.moved(*m, *x);
                d.fields.insert(format!("p.{}", m.attr()), json!(indents.value(*m)));
                (sel, marker) = (None, Some(*m));
                if by_key {
                    say(ui.ctx(), lang, unit, &edit, align);
                }
                continue;
            }
            RulerEdit::Add(x) => engine::add(&mut list, TabStop { position: *x, align, leader: String::new(), align_on: String::new() }),
            RulerEdit::Move(i, x) => engine::move_to(&mut list, *i, *x),
            RulerEdit::Remove(i) => engine::remove(&mut list, *i),
            RulerEdit::Cycle(i) => engine::cycle(&mut list, *i),
        };
        if let Ok(i) = &done {
            if by_key {
                say(ui.ctx(), lang, unit, &edit, i.and_then(|i| list.get(i)).map(|s| s.align).unwrap_or_default());
            }
            (sel, marker) = (*i, None);
        }
        result = Some(done);
    }
    match result {
        Some(Ok(_)) => {
            d.fields.insert("p.tabs".into(), serde_json::to_value(&list).unwrap_or_default());
            d.fields.remove("status");
        }
        Some(Err(e)) => {
            d.fields.insert("status".into(), json!(e));
        }
        None => {}
    }
    d.fields.insert("tabsSelected".into(), sel.map_or(Value::Null, |i| json!(i)));
    d.fields.insert("tabsMarker".into(), marker.map_or(Value::Null, |m| json!(m.name())));
    d.fields.insert("tabsAlign".into(), serde_json::to_value(align).unwrap_or_default());
}
