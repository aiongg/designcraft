//! The Gradient panel: the thumbnail, the fields and the ramp.

use craft_behavior::{Metrics, NumberCodec, PartKey, PointerButton, PressPhase, Sense};
use craft_color_ui::ui::{ColorPopover, PickedColor};
use craft_theme::Srgba;
use craft_ui_widgets::buttons::IconButton;
use craft_ui_widgets::contract::{
    Bind, Common, Component, Cx, DropOperation, Entry, Input, MeasureCx, NoValue, Outcome, PaintUi, PartsCx, Pointer as _, Props as _, Remember as _,
    Role, Show as _, ShowContainer as _, Sizing,
};
use craft_ui_widgets::display::Text;
use craft_ui_widgets::layout_components::Row;
use craft_ui_widgets::pickers::Select;
use craft_ui_widgets::primitives::IconSpec;
use craft_ui_widgets::runtime::drag::{DragPreview, DropMark, DropTarget};
use craft_ui_widgets::runtime::env::{Env, Label, UnitKind};
use craft_ui_widgets::runtime::focus::KeyUse;
use craft_ui_widgets::style::{ComponentStyle, StyleCx};
use craft_ui_widgets::text::NumberField;
use designcraft_color::swatch::{NONE, resolve_gradient};
use egui::{Color32, Pos2, Rect, Ui, Vec2, pos2, vec2};
use serde_json::{Value, json};

use super::shared::{GRAD_SEL, RampSel, color_json, color32, set_stop, set_stop_color, stops_json};
use crate::DesignApp;
use crate::i18n::tr;
use crate::theme::Tokens;
use crate::widgets::color_drag::{ColorDrag, DragPaint, refuse_closed, shown_angle};
use crate::widgets::fill_stroke::paint_gradient;

/// The gradient across `ramp`, sampled in bands.
fn paint_ramp(painter: &egui::Painter, ramp: egui::Rect, g: &designcraft_color::Gradient) {
    let n = 96;
    for i in 0..n {
        let (a, b) = (i as f32 / n as f32, (i + 1) as f32 / n as f32);
        let (c, alpha) = g.sample((a + b) / 2.0);
        let x0 = ramp.left() + ramp.width() * a;
        let x1 = ramp.left() + ramp.width() * b + 0.5;
        painter.rect_filled(egui::Rect::from_x_y_ranges(x0..=x1, ramp.y_range()), 0.0, color32(&c, alpha));
    }
}

/// The stops after dragging marker `h` to `o` (`off`: dropped off the ramp, which removes a stop),
/// and the selection to move to if the drop changed it.
fn ramp_release(g: &designcraft_color::Gradient, h: RampSel, o: f32, off: bool) -> (Vec<serde_json::Value>, Option<RampSel>) {
    let mut stops = stops_json(g);
    let mut sel = None;
    match h {
        RampSel::Stop(i) if off => {
            if i < stops.len() {
                stops.remove(i);
            }
            sel = Some(RampSel::Stop(0));
        }
        RampSel::Stop(i) => set_stop(&mut stops, i, "location", json!(o as f64 * 100.0)),
        RampSel::Mid(i) => set_stop(&mut stops, i, "midpoint", json!(o as f64 * 100.0)),
    }
    (stops, sel)
}

/// A marker being dragged: what, where (0–1), off the panel (stops only).
type RampDrag = (RampSel, f32, bool);

/// The drag kept from the last frame, if it still names a marker of a gradient with `n` stops
/// (the selection or its gradient may have changed since).
pub(super) fn live_drag(d: Option<RampDrag>, n: usize) -> Option<RampDrag> {
    d.filter(|(h, _, _)| match *h {
        RampSel::Stop(i) => i < n,
        RampSel::Mid(i) => i.saturating_add(1) < n,
    })
}

/// The pointer's part of the thumbnail and of the ramp.
const AREA: PartKey = PartKey::new("area");

/// The look of the thumbnail and the ramp: no surface of their own, the painting is theirs.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct GradientPartStyle;

impl ComponentStyle for GradientPartStyle {
    fn metrics(&self) -> Metrics {
        Metrics::new()
    }
}

/// What the thumbnail reports: its response and whether it was clicked.
#[derive(Debug)]
pub(super) struct ThumbOutput {
    response: egui::Response,
    clicked: bool,
}

impl Outcome for ThumbOutput {
    type Value = NoValue;

    fn response(&self) -> &egui::Response {
        &self.response
    }
}

/// The Gradient panel's thumbnail: the gradient in a square. A click applies the gradient shown (InDesign's way to
/// start one); a drag carries the selection's gradient (`swatch`) to the Swatches panel, which keeps it as a
/// swatch.
#[derive(craft_ui_widgets::contract::Component, craft_ui_widgets::contract::Props)]
#[component(content_painter)]
pub(super) struct GradientThumb {
    #[common]
    common: Common,
    gradient: designcraft_color::Gradient,
    drag: Option<ColorDrag>,
    clicked: bool,
}

impl GradientThumb {
    fn new(label: impl Into<Label>, gradient: designcraft_color::Gradient, drag: Option<ColorDrag>) -> Self {
        GradientThumb { common: Common::new(), gradient, drag, clicked: false }.label(label)
    }
}

impl Component for GradientThumb {
    const ROLE: Role = Role::BUTTON;
    const OVERLAYS: bool = false;
    const KEYS: KeyUse = KeyUse::of(Input::Pointer);
    type Style = GradientPartStyle;
    type Output = ThumbOutput;

    fn style(_: &StyleCx<'_>, _: GradientThumbStyleKey) -> GradientPartStyle {
        GradientPartStyle
    }

    fn measure(&mut self, _: &MeasureCx<'_, Self>) -> Vec2 {
        vec2(34.0, 34.0)
    }

    fn sense(&self) -> Sense {
        Sense::HOVER
    }

    fn parts(&mut self, rect: Rect, cx: &mut PartsCx<'_, Self>) {
        cx.part(AREA, rect).sense(Sense::CLICK | Sense::DRAG);
    }

    fn update(&mut self, cx: &mut Cx<'_, Self>) {
        match cx.part(AREA).press.phase {
            PressPhase::DragStart { .. } => {
                if let Some(drag) = self.drag.clone() {
                    cx.start_drag(drag, DragPreview::None);
                }
            }
            PressPhase::Release { start, click: true, .. } if start.button == PointerButton::Primary => self.clicked = true,
            _ => {}
        }
    }

    fn paint(&mut self, ui: &mut PaintUi<'_>, cx: &Cx<'_, Self>) {
        let content = ui.content_painter(cx);
        let t = Tokens::get(content.painter.ctx());
        paint_gradient(&content.painter, cx.rect.shrink(1.0), &self.gradient, t.field_border);
    }

    fn finish(self, cx: Cx<'_, Self>) -> ThumbOutput {
        ThumbOutput { response: cx.response.clone(), clicked: self.clicked }
    }
}

/// What the pointer did on the ramp this pass.
#[derive(Clone, Copy, Debug)]
enum RampEdit {
    /// A marker was clicked or began a drag.
    Select(RampSel),
    /// A dragged marker was let go at an offset (0 to 1), off the panel for a stop that is removed.
    Release(RampSel, f32, bool),
    /// A click below the ramp, away from the stops: a new stop there.
    Add(f32),
    /// A secondary click on a stop: its colour.
    StopColor(usize),
}

/// The ramp's drag kept between passes.
#[derive(Clone, Default)]
struct RampHeld {
    drag: Option<RampDrag>,
}

/// Where the ramp's parts are: the whole area and the colour bar in it.
#[derive(Clone, Copy)]
struct RampGeometry {
    area: Rect,
    ramp: Rect,
}

impl RampGeometry {
    fn new(area: Rect) -> Self {
        RampGeometry { area, ramp: Rect::from_min_size(area.min + vec2(6.0, 10.0), vec2((area.width() - 12.0).max(1.0), 14.0)) }
    }

    fn x_of(&self, o: f32) -> f32 {
        self.ramp.left() + self.ramp.width() * o
    }

    fn o_of(&self, x: f32) -> f32 {
        ((x - self.ramp.left()) / self.ramp.width()).clamp(0.0, 1.0)
    }

    fn mid_x(&self, g: &designcraft_color::Gradient, i: usize) -> Option<f32> {
        match (g.stops.get(i), g.stops.get(i + 1)) {
            (Some(a), Some(b)) => Some(self.x_of(a.offset + (b.offset - a.offset) * a.midpoint)),
            _ => None,
        }
    }

    /// The marker under the pointer: a stop below the ramp, a diamond above it.
    fn hit(&self, g: &designcraft_color::Gradient, p: Pos2) -> Option<RampSel> {
        let last = g.stops.len().saturating_sub(1);
        if p.y < self.ramp.top() {
            (0..last)
                .filter_map(|i| self.mid_x(g, i).map(|x| (i, (x - p.x).abs())))
                .filter(|(_, d)| *d < 6.0)
                .min_by(|a, b| a.1.total_cmp(&b.1))
                .map(|(i, _)| RampSel::Mid(i))
        } else {
            g.stops
                .iter()
                .enumerate()
                .map(|(i, s)| (i, (self.x_of(s.offset) - p.x).abs()))
                .filter(|(_, d)| *d < 7.0)
                .min_by(|a, b| a.1.total_cmp(&b.1))
                .map(|(i, _)| RampSel::Stop(i))
        }
    }

    /// Where a swatch dropped at `p` goes: onto a stop (that stop), else a new stop at its offset.
    fn drop_at(&self, g: &designcraft_color::Gradient, p: Pos2) -> (Option<usize>, f32) {
        match self.hit(g, pos2(p.x, self.ramp.bottom() + 4.0)) {
            Some(RampSel::Stop(i)) => match g.stops.get(i) {
                Some(s) => (Some(i), s.offset),
                None => (None, self.o_of(p.x)),
            },
            _ => (None, self.o_of(p.x)),
        }
    }

    /// A drag of `h` at the pointer `p`: its offset, and whether a stop is off the panel.
    fn follow(&self, g: &designcraft_color::Gradient, h: RampSel, p: Pos2) -> RampDrag {
        match h {
            RampSel::Stop(_) => (h, self.o_of(p.x), p.y > self.area.bottom() + 16.0 && g.stops.len() > 2),
            RampSel::Mid(i) => {
                let m = match (g.stops.get(i), g.stops.get(i + 1)) {
                    (Some(a), Some(b)) if b.offset - a.offset > 1e-6 => ((self.o_of(p.x) - a.offset) / (b.offset - a.offset)).clamp(0.13, 0.87),
                    _ => 0.5,
                };
                (h, m, false)
            }
        }
    }
}

/// The ramp as a drop target of colour drags.
struct RampDrop<'g> {
    geometry: RampGeometry,
    gradient: &'g designcraft_color::Gradient,
}

impl DropTarget<ColorDrag> for RampDrop<'_> {
    type Drop = (ColorDrag, Option<usize>, f32);

    fn accept(&self, payload: &ColorDrag, at: Pos2, _: DropOperation) -> Option<Self::Drop> {
        let (stop, o) = self.geometry.drop_at(self.gradient, at);
        Some((payload.clone(), stop, o))
    }

    fn mark(&self, drop: &Self::Drop) -> DropMark {
        let x = self.geometry.x_of(drop.2);
        DropMark::line(pos2(x, self.geometry.ramp.top() - 3.0), pos2(x, self.geometry.ramp.bottom() + 14.0))
    }
}

/// What the ramp reports: its response, the pointer's edit and a swatch dropped on it (onto a stop, or at an
/// offset).
#[derive(Debug)]
pub(super) struct RampOutput {
    response: egui::Response,
    edit: Option<RampEdit>,
    dropped: Option<(ColorDrag, Option<usize>, f32)>,
}

impl Outcome for RampOutput {
    type Value = NoValue;

    fn response(&self) -> &egui::Response {
        &self.response
    }
}

/// The gradient's ramp, as InDesign's: midpoint diamonds above it and stops below it. Drag a stop or a diamond
/// to move it, click below the ramp to add a stop, drag a stop off to remove it, drop a swatch on a stop to colour
/// it or elsewhere to add a stop, and right-click a stop for its colour. It has no keyboard handling, as the native
/// ramp has none.
#[derive(craft_ui_widgets::contract::Component, craft_ui_widgets::contract::Props)]
#[component(content_painter)]
pub(super) struct GradientRampEditor {
    #[common]
    common: Common,
    gradient: designcraft_color::Gradient,
    sel: RampSel,
    edit: Option<RampEdit>,
    drag: Option<RampDrag>,
    dropped: Option<(ColorDrag, Option<usize>, f32)>,
}

impl GradientRampEditor {
    fn new(label: impl Into<Label>, gradient: designcraft_color::Gradient, sel: RampSel) -> Self {
        GradientRampEditor { common: Common::new(), gradient, sel, edit: None, drag: None, dropped: None }.label(label)
    }
}

impl Component for GradientRampEditor {
    const ROLE: Role = Role::GROUP;
    const OVERLAYS: bool = false;
    const KEYS: KeyUse = KeyUse::of(Input::Pointer);
    type Style = GradientPartStyle;
    type Output = RampOutput;

    fn style(_: &StyleCx<'_>, _: GradientRampEditorStyleKey) -> GradientPartStyle {
        GradientPartStyle
    }

    fn measure(&mut self, _: &MeasureCx<'_, Self>) -> Vec2 {
        vec2(120.0, 40.0)
    }

    fn sense(&self) -> Sense {
        Sense::HOVER
    }

    fn parts(&mut self, rect: Rect, cx: &mut PartsCx<'_, Self>) {
        cx.part(AREA, rect).sense(Sense::CLICK | Sense::DRAG | Sense::CONTEXT_CLICK);
    }

    fn update(&mut self, cx: &mut Cx<'_, Self>) {
        let geo = RampGeometry::new(cx.rect);
        let g = &self.gradient;
        let mut held = cx.memory::<RampHeld>().clone();
        // A drag kept from a longer gradient (the selection or its gradient changed since) is dropped.
        held.drag = live_drag(held.drag, g.stops.len());
        match cx.part(AREA).press.phase {
            PressPhase::DragStart { start, pos, .. } if start.button == PointerButton::Primary => {
                if let Some(h) = geo.hit(g, start.origin)
                    && let Some(o) = match h {
                        RampSel::Stop(i) => g.stops.get(i).map(|s| s.offset),
                        RampSel::Mid(i) => g.stops.get(i).map(|s| s.midpoint),
                    }
                {
                    self.edit = Some(RampEdit::Select(h));
                    held.drag = Some((h, o, false));
                }
                if let Some((h, _, _)) = held.drag {
                    held.drag = Some(geo.follow(g, h, pos));
                }
            }
            PressPhase::Drag { pos, .. } => {
                if let Some((h, _, _)) = held.drag {
                    held.drag = Some(geo.follow(g, h, pos));
                }
            }
            PressPhase::Release { start, click, .. } => {
                if let Some((h, o, off)) = held.drag.take() {
                    self.edit = Some(RampEdit::Release(h, o, off));
                } else if click && start.button == PointerButton::Primary {
                    self.edit = match geo.hit(g, start.origin) {
                        Some(h) => Some(RampEdit::Select(h)),
                        None if start.origin.y > geo.ramp.bottom() => Some(RampEdit::Add(geo.o_of(start.origin.x))),
                        None => None,
                    };
                } else if click
                    && start.button == PointerButton::Secondary
                    && let Some(RampSel::Stop(i)) = geo.hit(g, start.origin)
                {
                    self.edit = Some(RampEdit::StopColor(i));
                }
            }
            PressPhase::Cancel { .. } => held.drag = None,
            _ => {}
        }
        let target = RampDrop { geometry: geo, gradient: g };
        self.dropped = cx.drop_target::<ColorDrag, _>(&target);
        self.drag = held.drag;
        *cx.memory::<RampHeld>() = held;
    }

    fn paint(&mut self, ui: &mut PaintUi<'_>, cx: &Cx<'_, Self>) {
        let content = ui.content_painter(cx);
        paint_ramp_editor(&content.painter, RampGeometry::new(cx.rect), &self.gradient, self.sel, self.drag);
    }

    fn finish(self, cx: Cx<'_, Self>) -> RampOutput {
        RampOutput { response: cx.response.clone(), edit: self.edit, dropped: self.dropped }
    }
}

/// The ramp in bands with its edge, the diamonds and the stops; a dragged marker at its drag's place, a stop
/// dragged off not at all.
fn paint_ramp_editor(painter: &egui::Painter, geo: RampGeometry, g: &designcraft_color::Gradient, sel: RampSel, dragging: Option<RampDrag>) {
    let t = Tokens::get(painter.ctx());
    let ramp = geo.ramp;
    paint_ramp(painter, ramp, g);
    painter.rect_stroke(ramp, 0.0, egui::Stroke::new(1.0, t.field_border), egui::StrokeKind::Outside);
    let last = g.stops.len().saturating_sub(1);
    for i in 0..last {
        let x = match dragging {
            Some((RampSel::Mid(j), m, _)) if j == i => match (g.stops.get(i), g.stops.get(i + 1)) {
                (Some(a), Some(b)) => geo.x_of(a.offset + (b.offset - a.offset) * m),
                _ => ramp.left(),
            },
            _ => geo.mid_x(g, i).unwrap_or(ramp.left()),
        };
        let (cy, r) = (ramp.top() - 6.0, 4.0);
        let pts = vec![pos2(x, cy - r), pos2(x + r, cy), pos2(x, cy + r), pos2(x - r, cy)];
        let on = sel == RampSel::Mid(i);
        painter.add(egui::Shape::convex_polygon(pts, if on { t.text } else { Color32::TRANSPARENT }, egui::Stroke::new(1.0, t.text_dim)));
    }
    for (i, s) in g.stops.iter().enumerate() {
        let (o, off) = match dragging {
            Some((RampSel::Stop(j), o, off)) if j == i => (o, off),
            _ => (s.offset, false),
        };
        if off {
            continue;
        }
        let x = geo.x_of(o);
        let top = ramp.bottom() + 2.0;
        let on = sel == RampSel::Stop(i);
        let edge = if on { t.text_strong } else { t.text_dim };
        painter.add(egui::Shape::convex_polygon(
            vec![pos2(x, top), pos2(x + 5.0, top + 5.0), pos2(x - 5.0, top + 5.0)],
            if on { t.text_strong } else { t.panel },
            egui::Stroke::new(1.0, edge),
        ));
        let sq = Rect::from_min_size(pos2(x - 5.0, top + 5.0), vec2(10.0, 9.0));
        painter.rect_filled(sq, 0.0, color32(&s.color, 1.0));
        painter.rect_stroke(sq, 0.0, egui::Stroke::new(if on { 1.5 } else { 1.0 }, edge), egui::StrokeKind::Inside);
    }
}

/// Gradient panel, laid out as InDesign's: thumbnail, Type, Location and Angle, Reverse, and the
/// ramp with midpoint diamonds above it and stops below it. Drag a stop or a diamond to move it,
/// click below the ramp to add a stop, drag a stop off to remove it, and drop a swatch from the
/// Swatches panel on a stop to colour it or elsewhere on the ramp to add a stop (or right-click a
/// stop for its colour). Until the fill is
/// a gradient the ramp shows the default White → Black, and using it gives the fill a gradient.
///
/// The Gradient panel: thumbnail, Type, Location and Angle, Reverse, and the ramp. Until the fill is a gradient
/// the ramp shows the default White → Black, and using it gives the fill a gradient.
pub fn gradient_panel(app: &mut DesignApp, ui: &mut Ui) {
    let lang = app.ui.language.clone();
    let cells = crate::panels::colors_affect_cells(app);
    let Some(st) = app.session.active() else { return };
    let identity = (st.uid, st.identity_epoch);
    let stroke_front = app.ui.stroke_front;
    // Cells (Formatting Affects Container): the first selected cell's fill. Cells have no gradient strokes, so
    // with the Stroke box in front the panel shows the fill and is disabled.
    let cell = st.selection.cells.filter(|_| cells).and_then(|c| {
        let t = st.doc.story(c.story)?.find_table(c.table)?;
        let &(r, col) = t.selected_owners(c.range).first()?;
        t.cell(r, col)
    });
    let item = st.selection.items.first().and_then(|i| st.doc.item(*i)).filter(|_| !cells);
    let cell_stroke = cells && stroke_front;
    let has_item = if cells { cell.is_some() && !cell_stroke } else { item.is_some() };
    // The fill's gradient, or the stroke's when the toolbox's Stroke box is in front.
    let fill = match cell {
        Some(c) => {
            designcraft_doc::Fill { swatch: c.fill.clone(), tint: c.fill_tint, gradient_angle: c.gradient_angle, ..designcraft_doc::Fill::none() }
        }
        None => item.map(|it| if stroke_front { it.stroke.as_fill() } else { it.fill.clone() }).unwrap_or_default(),
    };
    // Each control's accessible name says why it is disabled for a cell stroke.
    let unavailable = tr(&lang, "unavailable for cells").to_owned();
    let name = |label: &str| if cell_stroke { format!("{label}, {unavailable}") } else { label.to_owned() };
    let cur = designcraft_color::swatch::resolve_gradient(&st.doc.swatches, &fill.swatch).cloned();
    let is_gradient = cur.is_some();
    let g = cur.unwrap_or_default();
    let radial = g.kind == designcraft_color::GradientKind::Radial;
    let sel_id = egui::Id::unique(GRAD_SEL);
    let mut sel: RampSel = ui.data(|d| d.get_temp(sel_id)).unwrap_or(RampSel::Stop(0));
    let last = g.stops.len().saturating_sub(1);
    sel = match sel {
        RampSel::Stop(i) => RampSel::Stop(i.min(last)),
        RampSel::Mid(i) if i < last => RampSel::Mid(i),
        RampSel::Mid(_) => RampSel::Stop(0),
    };
    let mut send: Option<Value> = None;
    // The rows take the panel's width, not their content's, so a field that does not fit narrows instead of widening
    // the panel's column, and the ramp under them ends inside the panel with both end stops shown. Disabled with
    // nothing selected, their labels dim with their controls, as the native panel's.
    let shown = Row::new().id_salt("gradient-panel-top").fill_width().enabled(has_item).show(ui, |ui, _| {
        let mut send: Option<Value> = None;
        let thumb = GradientThumb::new(
            name(tr(&lang, "Gradient")),
            g.clone(),
            is_gradient.then(|| ColorDrag::of(identity, &st.doc, &fill.swatch, fill.tint, shown_angle(&fill))),
        )
        .id_salt(("gradient-thumb", identity))
        .enabled(has_item)
        .show(ui);
        if thumb.clicked && !is_gradient {
            send = Some(json!({}));
        }
        craft_ui_widgets::layout_components::Stack::new().id_salt("gradient-panel-fields").fill_width().show(ui, |ui, _| {
            Row::new().id_salt("gradient-type").fill_width().show(ui, |ui, _| {
                Text::new(tr(&lang, "Type:").to_owned()).show(ui);
                let entries = [Entry::new("linear", tr(&lang, "Linear").to_owned()), Entry::new("radial", tr(&lang, "Radial").to_owned())];
                // Without a gradient the Type is blank, as the native panel's: a value naming no entry, with no
                // placeholder, shows nothing (the mixed word is for a selection whose kinds differ).
                let kind: &'static str = if !is_gradient {
                    ""
                } else if radial {
                    "radial"
                } else {
                    "linear"
                };
                if let Some(kind) = Select::new(name(crate::i18n::tr_context(&lang, "Type", "kind")), Bind::given(kind), &entries)
                    .id_salt("grad_type")
                    .enabled(has_item)
                    .show(ui)
                    .events
                    .committed()
                    .copied()
                {
                    send = Some(json!({"kind": kind}));
                }
            });
            Row::new().id_salt("gradient-location").fill_width().show(ui, |ui, _| {
                Text::new(tr(&lang, "Location:").to_owned()).show(ui);
                let loc = match sel {
                    RampSel::Stop(i) => g.stops.get(i).map(|s| s.offset as f64 * 100.0),
                    RampSel::Mid(i) => g.stops.get(i).map(|s| s.midpoint as f64 * 100.0),
                };
                let units = Env::of(ui).units();
                let codec = NumberCodec::new(units.reader(Some(UnitKind::Percent)), 3);
                let typed = NumberField::new(name(tr(&lang, "Location")), Bind::given(loc.filter(|_| is_gradient)))
                    .id_salt("grad_loc")
                    .unit_kind(UnitKind::Percent)
                    .codec(codec)
                    .enabled(has_item)
                    .show(ui)
                    .edit
                    .events
                    .committed()
                    .copied()
                    .flatten();
                if let Some(v) = typed.filter(|v| v.is_finite()) {
                    let mut stops = stops_json(&g);
                    match sel {
                        RampSel::Stop(i) => set_stop(&mut stops, i, "location", json!(v.clamp(0.0, 100.0))),
                        RampSel::Mid(i) => set_stop(&mut stops, i, "midpoint", json!(v.clamp(13.0, 87.0))),
                    }
                    send = Some(json!({"stops": stops}));
                }
                Text::new(tr(&lang, "Angle:").to_owned()).show(ui);
                let angle = shown_angle(&fill).unwrap_or(0.0);
                let angled = NumberField::new(name(tr(&lang, "Angle")), Bind::given(is_gradient.then_some(angle)))
                    .id_salt("grad_angle")
                    .unit_kind(UnitKind::Degrees)
                    .enabled(has_item && is_gradient && !radial)
                    .show(ui)
                    .edit
                    .events
                    .committed()
                    .copied()
                    .flatten();
                if let Some(v) = angled.filter(|v| v.is_finite()) {
                    send = Some(json!({"angle": v}));
                }
            });
            Row::new().id_salt("gradient-reverse").fill_width().show(ui, |ui, _| {
                Text::new(tr(&lang, "Reverse").to_owned()).show(ui);
                let tip = tr(&lang, "Reverse the gradient").to_owned();
                if IconButton::new(IconSpec::svg(crate::icons::id("swap")))
                    .id_salt("grad_reverse")
                    .label(name(&tip))
                    .tooltip(tip)
                    .enabled(has_item)
                    .show(ui)
                    .clicked()
                    && is_gradient
                {
                    send = Some(json!({"reverse": true}));
                }
            });
        });
        send
    });
    if let Some(Some(v)) = shown.inner {
        send = Some(v);
    }
    ui.add_space(6.0);
    let ramp = GradientRampEditor::new(name(tr(&lang, "Gradient ramp")), g.clone(), sel)
        .id_salt(("gradient-ramp", identity))
        .enabled(has_item)
        .sizing(Sizing::FillWidth)
        .show(ui);
    let color_id = egui::Id::unique("grad_stop_color");
    let mut color_open: Option<usize> = ui.data(|d| d.get_temp(color_id));
    match ramp.edit {
        Some(RampEdit::Select(h)) => sel = h,
        Some(RampEdit::Release(h, o, off)) => {
            let (stops, kept) = ramp_release(&g, h, o, off);
            if let Some(kept) = kept {
                sel = kept;
            }
            send = Some(json!({"stops": stops}));
        }
        Some(RampEdit::Add(o)) => {
            let (c, a) = g.sample(o);
            let mut stops = stops_json(&g);
            stops.push(json!({"location": o as f64 * 100.0, "color": color_json(&c), "opacity": a as f64 * 100.0, "midpoint": 50.0}));
            send = Some(json!({"stops": stops}));
            sel = RampSel::Stop(g.stops.iter().filter(|s| s.offset <= o).count());
        }
        // A stop's colour (InDesign takes it from the Swatches or Color panel), for a gradient only.
        Some(RampEdit::StopColor(i)) => {
            sel = RampSel::Stop(i);
            if is_gradient {
                color_open = Some(i);
            }
        }
        None => {}
    }
    // A swatch or colour dropped on a stop colours that stop, elsewhere on the ramp it's a new stop there.
    if let Some((drag, at, o)) = ramp.dropped.as_ref().filter(|(drag, ..)| !refuse_closed(app, drag)) {
        let color = drag.source_doc(app).and_then(|doc| match &drag.paint {
            DragPaint::Swatch(name) if name != NONE && resolve_gradient(&doc.swatches, name).is_none() => {
                let color = doc.resolve_color(name, drag.tint)?;
                // A stop has no tint: a tinted swatch becomes the colour it shows.
                Some(if drag.tint < 1.0 { ("color", json!(color)) } else { ("swatch", json!(name)) })
            }
            DragPaint::Colour(color) => Some(("color", json!(designcraft_color::swatch::apply_tint(*color, drag.tint)))),
            _ => None,
        });
        // A swatch of another document is brought in with the stop.
        let from = drag.from_other(app).map(|(uid, epoch)| json!([uid, epoch]));
        if let Some((key, color)) = color {
            let from = from.filter(|_| key == "swatch");
            let mut stops = stops_json(&g);
            match at {
                Some(i) => {
                    if let Some(s) = stops.get_mut(*i).and_then(Value::as_object_mut) {
                        s.remove("swatch");
                        s.remove("color");
                        s.insert(key.to_string(), color);
                        s.extend(from.map(|from| ("from".to_string(), from)));
                    }
                    sel = RampSel::Stop(*i);
                }
                None => {
                    let mut stop = json!({"location": *o as f64 * 100.0, "midpoint": 50.0});
                    stop[key] = color;
                    if let Some(from) = from {
                        stop["from"] = from;
                    }
                    stops.push(stop);
                    sel = RampSel::Stop(g.stops.iter().filter(|s| s.offset <= *o).count());
                }
            }
            send = Some(json!({"stops": stops}));
        } else {
            app.status_announced(tr(&lang, "A stop takes a colour").to_owned());
        }
    }
    if let Some(i) = color_open.filter(|i| is_gradient && *i < g.stops.len()) {
        let [r, gg, bb] = g.stops[i].color.to_rgb();
        let mut open = true;
        let out = ColorPopover::new(tr(&lang, "Stop Color:").to_owned(), Bind::given(PickedColor::rgb(Srgba::rgb(r, gg, bb))))
            .anchor(&ramp.response, Bind::bound(&mut open))
            .show(ui);
        if let Some(picked) = out.events.committed() {
            let rgb = [picked.color.r, picked.color.g, picked.color.b].map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8);
            let mut stops = stops_json(&g);
            set_stop_color(&mut stops, i, json!(format!("#{:02x}{:02x}{:02x}", rgb[0], rgb[1], rgb[2])));
            send = Some(json!({"stops": stops}));
        }
        color_open = (open && out.open).then_some(i);
    } else {
        color_open = None;
    }
    ui.data_mut(|d| {
        d.insert_temp(sel_id, sel);
        match color_open {
            Some(i) => {
                d.insert_temp(color_id, i);
            }
            None => {
                d.remove::<usize>(color_id);
            }
        }
    });
    if let Some(mut p) = send.filter(|_| has_item) {
        if let Some(o) = p.as_object_mut() {
            o.insert("target".to_string(), json!(if stroke_front && !cells { "stroke" } else { "fill" }));
            if cells {
                o.insert("cells".to_string(), json!(true));
            }
        }
        let _ = app.run("object.gradient", p);
    }
}
