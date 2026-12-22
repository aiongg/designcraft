//! The Color panel.

use craft_behavior::{Axis, Metrics, Sense};
use craft_color_ui::ui::{ColorRamp, ColorWheel, RampKind, RampPick, WheelInner};
use craft_theme::{ColorModel, HsbModel, ModelValues, Srgba};
use craft_ui_widgets::buttons::{Button, IconButton};
use craft_ui_widgets::choice::Segmented;
use craft_ui_widgets::contract::{
    Bind, Common, Component, Cx, Entry, LeastHeight, MeasureCx, PaintUi, Props as _, Role, Show as _, ShowContainer as _, Sizing,
};
use craft_ui_widgets::display::{Elide, Shade, Text};
use craft_ui_widgets::layout_components::Row;
use craft_ui_widgets::pickers::Select;
use craft_ui_widgets::primitives::{Glyph, IconSpec, PaintShape, StrokeWidth};
use craft_ui_widgets::runtime::env::UnitKind;
use craft_ui_widgets::style::{ComponentStyle, DataColor, GlyphRole, StyleColor, StyleCx, UiTokens};
use craft_ui_widgets::text::NumberField;
use craft_ui_widgets::value_drag::{Slider, SliderThumb, TrackFace};
use egui::{Color32, CornerRadius, Rect, Ui, Vec2};
use serde_json::{Value, json};

use super::shared::{GRAD_SEL, RampSel, color_json, picker_fields, set_stop_color, stops_json};
use crate::DesignApp;
use crate::i18n::tr;
use crate::theme::Tokens;

/// Colour models of the Color panel (its panel menu: Lab, CMYK, RGB).
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum ColorMode {
    Cmyk,
    Rgb,
    Lab,
}

fn cmyk_ramp(k: usize, x: f32) -> egui::Color32 {
    let mut v = [0.0f32; 4];
    v[k] = x;
    let [r, g, b] = designcraft_color::Color::cmyk(v[0], v[1], v[2], v[3]).to_rgb();
    egui::Color32::from_rgb((r * 255.0) as u8, (g * 255.0) as u8, (b * 255.0) as u8)
}

/// A Color panel proxy chip: the swatch's colour or gradient, ringed in the accent while it is in front.
#[derive(craft_ui::contract::MemoProps)]
struct ColorChip {
    color: Option<Color32>,
    gradient: Option<(Color32, Color32)>,
    front: bool,
}

impl Glyph for ColorChip {
    fn paint(&self, painter: &egui::Painter, _tokens: &UiTokens, rect: Rect, _color: Color32, _mirrored: bool) {
        crate::widgets::paint_chip(painter, rect.shrink(2.0), self.color, self.gradient);
        if self.front {
            painter.rect_stroke(rect, 2.0, egui::Stroke::new(1.5, Tokens::get(painter.ctx()).accent), egui::StrokeKind::Inside);
        }
    }
}

/// The look of a channel's track face: the line round its edge and its own size when nothing sets it.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct ChannelRampStyle {
    edge: StyleColor,
    length: f32,
    thickness: f32,
}

impl ComponentStyle for ChannelRampStyle {
    fn metrics(&self) -> Metrics {
        Metrics::new()
    }
}

/// The colours of one channel from its lowest value to its highest, the face of the channel's slider track.
#[derive(Clone, craft_ui_widgets::contract::Component)]
#[component(content_painter)]
pub(super) struct ChannelRamp {
    #[common]
    common: Common,
    stops: Vec<Color32>,
}

impl ChannelRamp {
    fn new(stops: Vec<Color32>) -> Self {
        ChannelRamp { common: Common::new(), stops }
    }
}

impl Component for ChannelRamp {
    const ROLE: Role = Role::IMAGE;
    const PARTS: bool = false;
    const STOPS: bool = false;
    const OVERLAYS: bool = false;
    type Style = ChannelRampStyle;
    type Output = egui::Response;

    fn style(cx: &StyleCx<'_>, _: ChannelRampStyleKey) -> ChannelRampStyle {
        ChannelRampStyle {
            edge: cx.color(cx.tokens.color.line.control_edge),
            length: cx.tokens.size.length.track,
            thickness: cx.tokens.size.ramp.bar,
        }
    }

    fn sense(&self) -> Sense {
        Sense::empty()
    }

    fn measure(&mut self, cx: &MeasureCx<'_, Self>) -> Vec2 {
        Vec2::new(cx.style.length, cx.style.thickness)
    }

    fn paint(&mut self, ui: &mut PaintUi<'_>, cx: &Cx<'_, Self>) {
        let rect = cx.rect;
        let last = self.stops.len().saturating_sub(1).max(1) as f32;
        let stops: Vec<(f32, DataColor)> = self.stops.iter().enumerate().map(|(i, c)| (i as f32 / last, DataColor::new(*c))).collect();
        let painter = ui.content_painter(cx);
        painter.ramp(rect, CornerRadius::ZERO, &stops, Axis::X);
        ui.draw().stroke(&PaintShape::Rect(rect, CornerRadius::ZERO), StrokeWidth::Thin, cx.style.edge);
    }

    fn finish(self, cx: Cx<'_, Self>) -> egui::Response {
        cx.response.clone()
    }
}

/// One channel: its name, a slider over the channel's colours with the pointer under the track, and its number,
/// 0 to `scale`. The value it committed this pass (0 to 1): a slider applies on release, the field on a commit.
fn channel(ui: &mut Ui, id: (&str, usize), label: &str, v: f32, scale: f32, percent: bool, ramp: impl Fn(f32) -> Color32) -> Option<f32> {
    let n = 24;
    let stops: Vec<Color32> = (0..=n).map(|i| ramp(i as f32 / n as f32)).collect();
    let value = f64::from((v * scale).round());
    let shown = Row::new().id_salt(("channel", id)).show(ui, |ui, _| {
        Text::new(label.to_owned()).show(ui);
        let slid = Slider::new(Bind::given(value), 0.0..=f64::from(scale))
            .step(1.0)
            .thumb(SliderThumb::Triangle)
            .track_face(TrackFace::new(ChannelRamp::new(stops.clone())))
            .label(label.to_owned())
            .id_salt(("channel-slider", id))
            .show(ui)
            .events
            .committed()
            .copied();
        let field = NumberField::new(label.to_owned(), Bind::given(Some(value)))
            .id_salt(("channel-field", id))
            .range(0.0..=f64::from(scale))
            .fixed_decimals(0);
        let field = if percent { field.unit_kind(UnitKind::Percent) } else { field };
        let typed = field.show(ui).edit.events.committed().copied().flatten();
        slid.or(typed)
    });
    shown.inner.flatten().filter(|v| v.is_finite()).map(|v| (v.clamp(0.0, f64::from(scale)) as f32) / scale)
}

fn rgb_ramp(k: usize) -> impl Fn(f32) -> Color32 {
    move |x| {
        let mut p = [0.0; 3];
        p[k] = x;
        Color32::from_rgb((p[0] * 255.0) as u8, (p[1] * 255.0) as u8, (p[2] * 255.0) as u8)
    }
}

/// The channels of `c` in `mode`: the colour they committed, as `object.color`'s model form and as a colour.
fn channels(ui: &mut Ui, salt: &str, mode: ColorMode, c: designcraft_color::Color) -> Option<(Value, designcraft_color::Color)> {
    use designcraft_color::Color;
    match mode {
        ColorMode::Cmyk => {
            let mut v = c.to_cmyk();
            let mut done = false;
            for (k, label) in ["C", "M", "Y", "K"].iter().enumerate() {
                if let Some(x) = channel(ui, (salt, k), label, v[k], 100.0, true, |x| cmyk_ramp(k, x)) {
                    v[k] = x;
                    done = true;
                }
            }
            done.then(|| (json!({"model": "cmyk", "c": v[0], "m": v[1], "y": v[2], "k": v[3]}), Color::cmyk(v[0], v[1], v[2], v[3])))
        }
        ColorMode::Rgb => {
            let mut v = c.to_rgb();
            let mut done = false;
            for (k, label) in ["R", "G", "B"].iter().enumerate() {
                if let Some(x) = channel(ui, (salt, k), label, v[k], 255.0, false, rgb_ramp(k)) {
                    v[k] = x;
                    done = true;
                }
            }
            done.then(|| (json!({"model": "rgb", "r": v[0], "g": v[1], "b": v[2]}), Color::rgb(v[0], v[1], v[2])))
        }
        ColorMode::Lab => {
            let lab = c.to_lab();
            Text::new(format!("L {:.0}   a {:.0}   b {:.0}", lab.l, lab.a, lab.b)).shade(Shade::Muted).show(ui);
            None
        }
    }
}

/// The height of the spectrum ramp: the native panel's hue by lightness grid, tall enough to pick its tints at the
/// top and its shades at the bottom.
const SPECTRUM_HEIGHT: f32 = 36.0;

/// The spectrum ramp, hue across and light to dark down; the colour picked this pass (RGB, 0 to 1, in 1/255
/// steps). It fills a row given the native ramp's height, as the framework's own Color panel fills the room left
/// under its channels.
fn spectrum_pick(ui: &mut Ui, lang: &str, salt: &str) -> Option<[f32; 3]> {
    let shown = Row::new().id_salt(("color-spectrum-row", salt.to_owned())).fill_width().least_height(LeastHeight::Points(SPECTRUM_HEIGHT)).show(
        ui,
        |ui, _| {
            ColorRamp::new(tr(lang, "Color spectrum").to_owned(), RampKind::Spectrum, Bind::given(RampPick::new(Srgba::rgb(0.0, 0.0, 0.0), false)))
                .boxes(false)
                .id_salt(("color-spectrum", salt.to_owned()))
                .sizing(Sizing::Fill)
                .show(ui)
                .edit
                .events
                .committed()
                .copied()
        },
    );
    let pick = shown.inner.flatten()?;
    Some([pick.color.r, pick.color.g, pick.color.b].map(|v| (v.clamp(0.0, 1.0) * 255.0).round() / 255.0))
}

/// Color panel: fill/stroke proxy, sliders in the chosen model (or a tint slider for a named
/// swatch), the spectrum ramp, Add to Swatches. Edits apply unnamed colours (`object.color`).
///
/// The Color panel: the fill and stroke chips (a click brings one to the front, a double click opens the Color
/// Picker), the colour mode, the tint of a named swatch, the channels, the spectrum and Add to Swatches.
pub fn color_panel(app: &mut DesignApp, ui: &mut Ui) {
    let target = crate::panels::color_target_or_defaults(app);
    let lang = app.ui.language.clone();
    let Some((fill, fill_tint, stroke_sw, stroke_tint)) = target else {
        Text::new(tr(&lang, "Select an object or text to color its fill or stroke.").to_owned()).shade(Shade::Muted).show(ui);
        return;
    };
    let text = crate::panels::colors_affect_text(app);
    let Some(doc) = app.session.active().map(|d| d.doc.clone()) else { return };
    let mode_id = egui::Id::unique("color_panel_mode");
    let default_mode = if doc.settings.intent == designcraft_doc::Intent::Print { ColorMode::Cmyk } else { ColorMode::Rgb };
    let mut mode: ColorMode = ui.data(|d| d.get_temp(mode_id)).unwrap_or(default_mode);
    let mut stroke = app.ui.stroke_front;
    let name = if stroke { stroke_sw.clone() } else { fill.clone() };
    // The row spans the panel: the swatch's name takes the room the chips and the mode leave, so the mode stands
    // compact at the end, as the native panel's.
    let shown = Row::new().id_salt("color-panel-proxy").fill_width().show(ui, |ui, _| {
        let mut picked: Option<(bool, bool)> = None;
        for (k, label) in [(false, "Fill"), (true, "Stroke")] {
            let n = if k { &stroke_sw } else { &fill };
            let (color, gradient) = crate::widgets::swatch_colors(&doc, n, 1.0);
            let chip = ColorChip { color, gradient, front: k == stroke };
            let tip = tr(&lang, "{label}: {name} (double-click: Color Picker)").replace("{label}", tr(&lang, label)).replace("{name}", n);
            // The rail's glyph side (`size.icon.lg`) keeps the chips the size of the native panel's.
            let out = IconButton::new(IconSpec::glyph(&chip))
                .id_salt(("color-proxy", k))
                .glyphs(GlyphRole::ToolRail)
                .label(tr(&lang, label).to_owned())
                .tooltip(tip)
                .show(ui);
            if out.clicked() {
                picked = Some((k, out.clicks >= 2));
            }
        }
        Text::new(name.clone()).shade(Shade::Faint).elide(Elide::End).sizing(Sizing::FillWidth).show(ui);
        let entries = [Entry::new(ColorMode::Lab, "Lab"), Entry::new(ColorMode::Cmyk, "CMYK"), Entry::new(ColorMode::Rgb, "RGB")];
        let chosen = Select::new(tr(&lang, "Color Mode").to_owned(), Bind::given(mode), &entries)
            .id_salt("color_mode")
            .sizing(Sizing::Content)
            .show(ui)
            .events
            .committed()
            .copied();
        (picked, chosen)
    });
    let (picked, chosen) = shown.inner.unwrap_or((None, None));
    if let Some((k, double)) = picked {
        stroke = k;
        if double {
            let n = if k { &stroke_sw } else { &fill };
            let mut fields = picker_fields(doc.resolve_color(n, 1.0), k);
            fields["text"] = json!(text);
            if crate::panels::colors_affect_cells(app) {
                fields["cells"] = json!(true);
                fields["edges"] = crate::panels::cell_stroke_edges(app);
            }
            // A stroke with no edge chosen in the Stroke panel has nothing to edit.
            let no_edge = k && crate::panels::colors_affect_cells(app) && crate::panels::chosen_cell_stroke_edges(app).is_err();
            if !no_edge {
                app.ui.dialog = Some(crate::dialogs::Dialog::new("colorPicker", fields));
            }
        }
    }
    if let Some(m) = chosen {
        mode = m;
    }
    app.ui.stroke_front = stroke;
    ui.data_mut(|d| d.insert_temp(mode_id, mode));
    // The chip clicked this pass is the one edited from here on.
    let name = if stroke { stroke_sw.clone() } else { fill.clone() };
    let target = if stroke { "stroke" } else { "fill" };
    // A gradient: the stop selected in the Gradient panel, as InDesign's Color panel shows it.
    if !text && let Some(g) = designcraft_color::swatch::resolve_gradient(&doc.swatches, &name).cloned() {
        // Cells have no gradient strokes: a gradient swatch on a cell stroke has no stops to edit here, and its
        // stop edits must not reach the cells' fill.
        if stroke && crate::panels::colors_affect_cells(app) {
            let msg = tr(&lang, "Cell strokes can't be gradients: choose a color swatch for the stroke.");
            Text::new(msg.to_owned()).shade(Shade::Muted).show(ui);
            return;
        }
        gradient_stop(app, ui, &g, target, mode);
        return;
    }
    let sw = doc.swatch(&name).cloned();
    let Some(c) = doc.resolve_color(&name, 1.0) else {
        // The hint names what is on screen: the wheel or the spectrum ramp.
        let hint = if app.ui.color_panel_wheel { "[None] — choose a colour on the wheel." } else { "[None] — choose a colour on the ramp." };
        Text::new(tr(&lang, hint).to_owned()).shade(Shade::Muted).show(ui);
        spectrum_or_wheel(app, ui, target, None);
        return;
    };
    // A named swatch shows its tint; mixing its values makes an unnamed colour.
    if let Some(sw) = sw.as_ref().filter(|w| !w.hidden && !w.locked) {
        let cur = f64::from(if stroke { stroke_tint } else { fill_tint }) * 100.0;
        let shown = Row::new().id_salt("color-tint").show(ui, |ui, _| {
            Text::new("T").show(ui);
            // The slider applies on release; the field applies a typed value, clamped, on a commit.
            // A tint that differs between the selected cells (NaN): the field is empty, the slider at full.
            let slid = Slider::new(Bind::given(if cur.is_finite() { cur.round() } else { 100.0 }), 0.0..=100.0)
                .step(1.0)
                .label(tr(&lang, "Tint").to_owned())
                .id_salt("color_tint_slider")
                .show(ui)
                .events
                .committed()
                .copied();
            let typed = NumberField::new(tr(&lang, "Tint").to_owned(), Bind::given(Some(cur).filter(|t| t.is_finite())))
                .id_salt("color_tint")
                .unit_kind(UnitKind::Percent)
                .range(0.0..=100.0)
                .fixed_decimals(0)
                .show(ui)
                .edit
                .events
                .committed()
                .copied()
                .flatten();
            slid.or(typed)
        });
        if let Some(v) = shown.inner.flatten().filter(|v| v.is_finite()) {
            let _ = crate::panels::apply_swatch(app, stroke, &sw.name, Some((v.clamp(0.0, 100.0) / 100.0) as f32));
        }
    }
    if let Some((color, _)) = channels(ui, "color", mode, c) {
        apply_color(app, color, target);
    }
    spectrum_or_wheel(app, ui, target, Some(c));
    let unnamed = sw.as_ref().is_some_and(|w| w.hidden);
    if Button::new(tr(&lang, "Add to Swatches").to_owned()).id_salt("add-to-swatches").enabled(unnamed).show(ui).clicked() {
        let _ = app.run("swatch.addToSwatches", json!({"swatch": name, "target": target}));
    }
}

/// Under the channels, the spectrum or the colour wheel, as chosen on the row above them (kept in the preferences);
/// a pick on either applies an unnamed colour. `c` is the colour shown, `None` for [None].
fn spectrum_or_wheel(app: &mut DesignApp, ui: &mut Ui, target: &str, c: Option<designcraft_color::Color>) {
    let lang = app.ui.language.clone();
    let views = [Entry::new(false, tr(&lang, "Spectrum").to_owned()), Entry::new(true, tr(&lang, "Wheel").to_owned())];
    let chosen = Segmented::new(tr(&lang, "Color picker").to_owned(), Bind::given(app.ui.color_panel_wheel), &views)
        .id_salt("color-panel-view")
        .show(ui)
        .events
        .committed()
        .copied();
    if let Some(wheel) = chosen {
        app.ui.color_panel_wheel = wheel;
    }
    if app.ui.color_panel_wheel {
        color_wheel(app, ui, target, c);
    } else {
        spectrum(app, ui, target);
    }
}

/// The colour wheel: a hue ring round a saturation and brightness square over `c` (for [None], the full hue at red,
/// so a press on the ring gives a colour). A pick applies an unnamed RGB colour, as the spectrum's does.
fn color_wheel(app: &mut DesignApp, ui: &mut Ui, target: &str, c: Option<designcraft_color::Color>) {
    let lang = app.ui.language.clone();
    let [r, g, b] = c.map_or([1.0, 0.0, 0.0], |c| c.to_rgb().map(|v| v.clamp(0.0, 1.0)));
    let shown = Srgba::rgb(r, g, b);
    // A grey has no hue and black no saturation: the values the wheel last set are kept while they still give the
    // colour shown, so the ring and the square stay where they were put.
    let kept_id = egui::Id::unique(("color-panel-wheel-hsb", target));
    let kept: Option<[f32; 3]> = ui.data(|d| d.get_temp(kept_id));
    let values = kept
        .map(|v| ModelValues::new(HsbModel.id(), &v))
        .filter(|v| rgb8(HsbModel.to_srgb(&v.values)) == rgb8(shown))
        .unwrap_or_else(|| HsbModel.from_srgb(shown));
    let out =
        ColorWheel::new(tr(&lang, "Color wheel").to_owned(), Bind::given(values)).inner(WheelInner::Square).id_salt("color-panel-wheel").show(ui);
    let Some(next) = out.edit.events.committed().cloned() else { return };
    ui.data_mut(|d| d.insert_temp(kept_id, [next.values[0], next.values[1], next.values[2]]));
    let picked = HsbModel.to_srgb(&next.values);
    let [r, g, b] = [picked.r, picked.g, picked.b].map(|v| (v.clamp(0.0, 1.0) * 255.0).round() / 255.0);
    apply_color(app, json!({"model": "rgb", "r": r, "g": g, "b": b}), target);
}

/// `object.color` with an unnamed colour on `target` (fill or stroke) of what colour edits apply to: the text,
/// the selected cells (their fill or the edges chosen in the Stroke panel) or the selected objects.
fn apply_color(app: &mut DesignApp, color: serde_json::Value, target: &str) {
    let mut p = json!({"color": color, "target": target, "text": crate::panels::colors_affect_text(app)});
    if crate::panels::colors_affect_cells(app) {
        p["cells"] = json!(true);
        if target == "stroke" {
            let Ok(edges) = crate::panels::chosen_cell_stroke_edges(app) else { return };
            p["edges"] = edges;
        }
    }
    let _ = app.run("object.color", p);
}

/// `c` in 8-bit RGB, the precision a colour is applied with.
fn rgb8(c: Srgba) -> [u8; 3] {
    [c.r, c.g, c.b].map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8)
}

/// The spectrum: a pick applies an unnamed colour.
fn spectrum(app: &mut DesignApp, ui: &mut Ui, target: &str) {
    let lang = app.ui.language.clone();
    if let Some([r, g, b]) = spectrum_pick(ui, &lang, "color") {
        apply_color(app, json!({"model": "rgb", "r": r, "g": g, "b": b}), target);
    }
}

/// The Color panel on a gradient fill (or stroke): the stop selected in the Gradient panel (the stop before a
/// selected midpoint), in the panel's colour mode. Its fields and the spectrum colour that stop.
fn gradient_stop(app: &mut DesignApp, ui: &mut Ui, g: &designcraft_color::Gradient, target: &str, mode: ColorMode) {
    use designcraft_color::Color;
    let lang = app.ui.language.clone();
    let sel: RampSel = ui.data(|d| d.get_temp(egui::Id::unique(GRAD_SEL))).unwrap_or(RampSel::Stop(0));
    let i = match sel {
        RampSel::Stop(i) | RampSel::Mid(i) => i,
    }
    .min(g.stops.len().saturating_sub(1));
    let Some(stop) = g.stops.get(i) else { return };
    let c = stop.color;
    let pct = |v: f32| (v * 100.0).round();
    let values = match c {
        Color::Cmyk { c, m, y, k } => format!("C={} M={} Y={} K={}", pct(c), pct(m), pct(y), pct(k)),
        Color::Gray { k } => format!("K={}", pct(k)),
        Color::Rgb { .. } => {
            let [r, g, b, _] = c.to_rgba8(1.0);
            format!("R={r} G={g} B={b}")
        }
        Color::Lab { .. } => designcraft_color::swatch::value_name(c),
    };
    Text::new(values).shade(Shade::Muted).show(ui);
    let mut new = channels(ui, "stop", mode, c).map(|(_, c)| c);
    if let Some([r, gr, b]) = spectrum_pick(ui, &lang, "stop") {
        new = Some(Color::rgb(r, gr, b));
    }
    if let Some(c) = new {
        let mut stops = stops_json(g);
        set_stop_color(&mut stops, i, color_json(&c));
        // `color_panel` shows no stops for a cell stroke, so a cell gradient here is the fill's.
        let params = if crate::panels::colors_affect_cells(app) {
            json!({"stops": stops, "target": "fill", "cells": true})
        } else {
            json!({"stops": stops, "target": target})
        };
        let _ = app.run("object.gradient", params);
    }
}
