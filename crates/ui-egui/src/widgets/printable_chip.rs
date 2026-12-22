//! The out-of-gamut alert beside a colour: a warning triangle and a swatch of the closest printable colour.

use craft_behavior::{IconId, Metrics, PointerButton, PressPhase, Sense};
use craft_ui_widgets::contract::{Common, Component, Cx, DragPreview, MeasureCx, NoValue, Outcome, PaintUi, Pointer as _, Props as _, Role};
use craft_ui_widgets::display::Icon;
use craft_ui_widgets::primitives::IconSpec;
use craft_ui_widgets::runtime::env::Label;
use craft_ui_widgets::style::{ComponentStyle, FocusLook, StyleCx};
use designcraft_color::Color;
use egui::{Rect, Stroke, StrokeKind, Vec2};

use super::color_drag::ColorDrag;

/// A button that offers the closest printable colour. A click, Enter or Space takes it
/// ([`PrintableOutput::clicked`]); a drag carries it as a [`ColorDrag`].
#[derive(craft_ui_widgets::contract::Component, craft_ui_widgets::contract::Props)]
#[component(content_painter)]
pub struct PrintableChip {
    #[common]
    common: Common,
    color: Color,
    clicked: bool,
}

impl PrintableChip {
    pub fn new(label: impl Into<Label>, color: Color) -> Self {
        PrintableChip { common: Common::new(), color, clicked: false }.label(label)
    }
}

/// The look of the chip: no surface of its own, and a focus ring.
#[derive(Clone, Debug, PartialEq)]
pub struct PrintableChipStyle {
    focus: FocusLook,
}

impl ComponentStyle for PrintableChipStyle {
    fn focus(&self) -> Option<&FocusLook> {
        Some(&self.focus)
    }

    fn metrics(&self) -> Metrics {
        Metrics::new()
    }
}

#[derive(Debug)]
pub struct PrintableOutput {
    response: egui::Response,
    pub clicked: bool,
}

impl Outcome for PrintableOutput {
    type Value = NoValue;

    fn response(&self) -> &egui::Response {
        &self.response
    }
}

/// The side of the triangle and of the swatch, and the gap between them, in points.
const SIDE: f32 = 16.0;
const GAP: f32 = 4.0;

impl Component for PrintableChip {
    const ROLE: Role = Role::BUTTON;
    const OVERLAYS: bool = false;
    type Style = PrintableChipStyle;
    type Output = PrintableOutput;

    fn style(cx: &StyleCx<'_>, _: PrintableChipStyleKey) -> PrintableChipStyle {
        PrintableChipStyle { focus: cx.focus_look() }
    }

    fn measure(&mut self, _: &MeasureCx<'_, Self>) -> Vec2 {
        Vec2::new(SIDE * 2.0 + GAP, SIDE)
    }

    fn sense(&self) -> Sense {
        Sense::CLICK | Sense::FOCUS | Sense::DRAG
    }

    fn update(&mut self, cx: &mut Cx<'_, Self>) {
        if let PressPhase::DragStart { start, .. } = cx.press().phase
            && start.button == PointerButton::Primary
        {
            cx.start_drag(ColorDrag::colour(self.color), DragPreview::None);
        }
        if cx.activation().is_some() {
            self.clicked = true;
        }
    }

    fn paint(&mut self, ui: &mut PaintUi<'_>, cx: &Cx<'_, Self>) {
        let side = |x: f32| Rect::from_min_size(egui::pos2(x, cx.rect.center().y - SIDE / 2.0), Vec2::splat(SIDE));
        let _ = ui.child("icon", side(cx.rect.left()), Icon::new(IconSpec::svg(IconId::new("warning"))));
        let content = ui.content_painter(cx);
        let [r, g, b, _] = self.color.to_rgba8(1.0);
        let swatch = side(cx.rect.right() - SIDE).shrink(1.0);
        content.painter.rect_filled(swatch, 0.0, egui::Color32::from_rgb(r, g, b));
        let edge = crate::theme::Tokens::get(content.painter.ctx()).field_border;
        content.painter.rect_stroke(swatch, 0.0, Stroke::new(1.0, edge), StrokeKind::Outside);
    }

    fn finish(self, cx: Cx<'_, Self>) -> PrintableOutput {
        PrintableOutput { response: cx.response.clone(), clicked: self.clicked }
    }
}
