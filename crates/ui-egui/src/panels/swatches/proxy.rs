//! The Swatches panel's Fill/Stroke proxy.

use craft_behavior::{Metrics, Sense};
use craft_ui_widgets::contract::{Common, Component, Cx, MeasureCx, NoValue, Outcome, PaintUi, Pointer as _, Props as _, Role};
use craft_ui_widgets::primitives::Glyph;
use craft_ui_widgets::runtime::env::Label;
use craft_ui_widgets::style::{ComponentStyle, FocusLook, StyleCx, UiTokens};
use egui::{Color32, Rect, Vec2, vec2};

use crate::theme::Tokens;

/// The Swatches panel's Fill/Stroke proxy: the stroke as a frame of its colour, the one in front drawn last.
#[derive(Clone, craft_ui::contract::MemoProps)]
pub(super) struct Proxy {
    pub(super) fill: Option<Color32>,
    pub(super) fill_gradient: Option<(Color32, Color32)>,
    pub(super) stroke: Option<Color32>,
    pub(super) stroke_gradient: Option<(Color32, Color32)>,
    pub(super) stroke_front: bool,
}

impl Glyph for Proxy {
    fn paint(&self, painter: &egui::Painter, _tokens: &UiTokens, rect: Rect, _color: Color32, _mirrored: bool) {
        self.draw(painter, rect);
    }
}

/// The proxy as a button of its own size: the pair of squares at the size the panel has always drawn them (an icon
/// button's glyph is the control's icon size, too small for two squares one over the other). A click or the keyboard
/// brings the other of fill and stroke to the front.
#[derive(craft_ui_widgets::contract::Component, craft_ui_widgets::contract::Props)]
#[component(content_painter)]
pub(super) struct ProxyButton {
    #[common]
    common: Common,
    proxy: Proxy,
    clicked: bool,
}

impl ProxyButton {
    pub(super) fn new(label: impl Into<Label>, proxy: Proxy) -> Self {
        ProxyButton { common: Common::new(), proxy, clicked: false }.label(label)
    }
}

/// The look of the proxy button: no surface of its own, the squares are its painting, and a focus ring around it.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct ProxyButtonStyle {
    focus: FocusLook,
}

impl ComponentStyle for ProxyButtonStyle {
    fn focus(&self) -> Option<&FocusLook> {
        Some(&self.focus)
    }

    fn metrics(&self) -> Metrics {
        Metrics::new()
    }
}

/// What the proxy button reports: its response and whether it was activated.
#[derive(Debug)]
pub(super) struct ProxyOutput {
    response: egui::Response,
    pub(super) clicked: bool,
}

impl Outcome for ProxyOutput {
    type Value = NoValue;

    fn response(&self) -> &egui::Response {
        &self.response
    }
}

impl Component for ProxyButton {
    const ROLE: Role = Role::BUTTON;
    const OVERLAYS: bool = false;
    type Style = ProxyButtonStyle;
    type Output = ProxyOutput;

    fn style(cx: &StyleCx<'_>, _: ProxyButtonStyleKey) -> ProxyButtonStyle {
        ProxyButtonStyle { focus: cx.focus_look() }
    }

    fn measure(&mut self, _: &MeasureCx<'_, Self>) -> Vec2 {
        vec2(PROXY_SIZE, PROXY_SIZE)
    }

    fn sense(&self) -> Sense {
        Sense::CLICK | Sense::FOCUS
    }

    fn update(&mut self, cx: &mut Cx<'_, Self>) {
        if cx.activation().is_some() {
            self.clicked = true;
        }
    }

    fn paint(&mut self, ui: &mut PaintUi<'_>, cx: &Cx<'_, Self>) {
        let content = ui.content_painter(cx);
        self.proxy.draw(&content.painter, cx.rect);
    }

    fn finish(self, cx: Cx<'_, Self>) -> ProxyOutput {
        ProxyOutput { response: cx.response.clone(), clicked: self.clicked }
    }
}

/// The side of the proxy button, in points: the native proxy's own 27 points and a margin.
const PROXY_SIZE: f32 = 30.0;

impl Proxy {
    /// Draws the pair of squares in `rect`.
    fn draw(&self, painter: &egui::Painter, rect: Rect) {
        let t = Tokens::get(painter.ctx());
        // The native proxy's 27-point drawing, scaled to the button's icon.
        let k = rect.width().min(rect.height()) / 27.0;
        let at = |x: f32, y: f32| Rect::from_min_size(rect.min + vec2(x, y) * k, Vec2::splat(16.0 * k));
        let (fill_r, stroke_r) = (at(1.0, 2.0), at(10.0, 10.0));
        let paint = |stroke: bool| {
            if stroke {
                crate::widgets::paint_chip(painter, stroke_r, self.stroke, self.stroke_gradient);
                painter.rect_filled(stroke_r.shrink(4.0 * k), 0.0, t.panel);
                painter.rect_stroke(stroke_r.shrink(4.0 * k), 0.0, egui::Stroke::new(1.0, t.text_dim), egui::StrokeKind::Outside);
                painter.rect_stroke(stroke_r, 0.0, egui::Stroke::new(1.0, t.text_dim), egui::StrokeKind::Outside);
            } else {
                crate::widgets::paint_chip(painter, fill_r, self.fill, self.fill_gradient);
                painter.rect_stroke(fill_r, 0.0, egui::Stroke::new(1.0, t.text_dim), egui::StrokeKind::Outside);
            }
        };
        paint(!self.stroke_front);
        paint(self.stroke_front);
    }
}
