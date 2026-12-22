//! The face of a colour channel's slider track.

use craft_behavior::{Axis, Metrics, Sense};
use craft_ui_widgets::contract::{Common, Component, Cx, MeasureCx, PaintUi, Role};
use craft_ui_widgets::primitives::{PaintShape, StrokeWidth};
use craft_ui_widgets::style::{ComponentStyle, DataColor, StyleColor, StyleCx};
use egui::{Color32, CornerRadius, Vec2};

/// The look of a channel's track face: the line round its edge and its own size when nothing sets it.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ChannelRampStyle {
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
pub(crate) struct ChannelRamp {
    #[common]
    common: Common,
    stops: Vec<Color32>,
}

impl ChannelRamp {
    pub(crate) fn new(stops: Vec<Color32>) -> Self {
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
