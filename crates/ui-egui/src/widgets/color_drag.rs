//! The paint every colour drag carries: a swatch row, a Fill or Stroke box, the Gradient panel's thumbnail and box, or a
//! single colour. The canvas, the Swatches list and the gradient ramp take it.

use designcraft_color::{Color, Gradient, GradientKind, SwatchValue};
use designcraft_doc::{Document, Fill};
use egui::{Rect, Stroke, StrokeKind, vec2};
use serde_json::{Value, json};

use crate::DesignApp;

/// What a colour drag gives the object it is dropped on. Start one with this payload and every target of the app takes
/// it; [`paint_chip_at_pointer`] draws the chip that follows the pointer.
#[derive(Clone, Debug, PartialEq)]
pub struct ColorDrag {
    pub paint: DragPaint,
    /// 0 to 1.
    pub tint: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub enum DragPaint {
    /// A swatch of the document by name, `[None]` included. A gradient swatch leaves the target its own gradient angle.
    Swatch(String),
    /// A colour that has no swatch of its own.
    Colour(Color),
    /// A gradient as an object shows it, with its angle.
    Gradient {
        /// The document's swatch for it, also an unnamed one the Swatches panel hides.
        swatch: Option<String>,
        /// The gradient itself, used when the document no longer has `swatch`.
        gradient: Gradient,
        /// Degrees; `None` is the default angle.
        angle: Option<f64>,
    },
}

/// The angle a gradient fill shows: the Gradient Swatch tool's vector as an angle, else the fill's own.
pub fn shown_angle(fill: &Fill) -> Option<f64> {
    fill.gradient_vector.map(|[x0, y0, x1, y1]| (-(y1 - y0)).atan2(x1 - x0).to_degrees()).or(fill.gradient_angle)
}

impl ColorDrag {
    /// The swatch `name` at full tint, as a row of the Swatches list drags it.
    pub fn swatch(name: impl Into<String>) -> Self {
        ColorDrag { paint: DragPaint::Swatch(name.into()), tint: 1.0 }
    }

    /// `color` at full tint.
    pub fn colour(color: Color) -> Self {
        ColorDrag { paint: DragPaint::Colour(color), tint: 1.0 }
    }

    /// The paint of a fill or stroke of `doc` that shows `swatch` at `tint`, a gradient at `angle` (see
    /// [`shown_angle`]).
    pub fn of(doc: &Document, swatch: &str, tint: f32, angle: Option<f64>) -> Self {
        let paint = if let Some(gradient) = designcraft_color::swatch::resolve_gradient(&doc.swatches, swatch) {
            DragPaint::Gradient { swatch: Some(swatch.to_owned()), gradient: gradient.clone(), angle }
        } else {
            match doc.swatch(swatch) {
                Some(w) if w.hidden => match &w.value {
                    SwatchValue::Color { color, .. } => DragPaint::Colour(*color),
                    _ => DragPaint::Swatch(swatch.to_owned()),
                },
                _ => DragPaint::Swatch(swatch.to_owned()),
            }
        };
        ColorDrag { paint, tint }
    }

    /// The `paint` of `object.applyPaint`.
    pub fn to_param(&self) -> Value {
        let mut paint = match &self.paint {
            DragPaint::Swatch(name) => json!({ "swatch": name }),
            DragPaint::Colour(color) => json!({ "color": color }),
            DragPaint::Gradient { swatch, gradient, angle } => {
                let mut p = json!({"gradient": gradient_param(gradient), "angle": angle});
                if let Some(name) = swatch {
                    p["swatch"] = json!(name);
                }
                p
            }
        };
        paint["tint"] = json!(self.tint);
        paint
    }

    /// The document's swatch for this paint, when it has one.
    fn swatch_in<'d>(&self, doc: &'d Document) -> Option<&'d designcraft_color::swatch::Swatch> {
        match &self.paint {
            DragPaint::Swatch(name) => doc.swatch(name),
            // The unnamed swatch the dragged box shows, before an equal named one: that one is on objects.
            DragPaint::Colour(color) => {
                let same = |w: &&designcraft_color::swatch::Swatch| matches!(&w.value, SwatchValue::Color { color: c, .. } if c == color);
                doc.swatches.iter().filter(|w| w.hidden).find(same).or_else(|| doc.swatches.iter().find(same))
            }
            DragPaint::Gradient { swatch, gradient, .. } => swatch
                .as_deref()
                .and_then(|name| doc.swatch(name))
                .or_else(|| doc.swatches.iter().find(|w| matches!(&w.value, SwatchValue::Gradient { gradient: g } if g == gradient))),
        }
    }
}

/// `gradient` as `object.gradient` and `object.applyPaint` take it, each colour in its own model.
fn gradient_param(gradient: &Gradient) -> Value {
    let stops: Vec<Value> = gradient
        .stops
        .iter()
        .map(|s| {
            let pct = |v: f32| f64::from(v) * 100.0;
            let mut stop = json!({"location": pct(s.offset), "color": s.color, "opacity": pct(s.opacity), "midpoint": pct(s.midpoint)});
            if let Some(name) = &s.swatch {
                stop["swatch"] = json!(name);
            }
            stop
        })
        .collect();
    json!({"kind": if gradient.kind == GradientKind::Radial { "radial" } else { "linear" }, "stops": stops})
}

/// A colour drag dropped on the Swatches list: an unnamed colour or gradient becomes a swatch there, and a paint that is
/// a listed swatch already is left alone, which the status line says.
pub fn add_to_swatches(app: &mut DesignApp, drag: &ColorDrag) {
    let Some(doc) = app.session.active().map(|st| st.doc.clone()) else { return };
    let (command, params) = match (drag.swatch_in(&doc), &drag.paint) {
        (Some(w), _) if w.hidden => ("swatch.new", json!({ "swatch": w.name })),
        (Some(_), _) => {
            let text = crate::i18n::tr(&app.ui.language, "That swatch is already in the list").to_owned();
            app.status_announced(text);
            return;
        }
        (None, DragPaint::Colour(color)) => ("swatch.create", json!({ "color": color })),
        (None, DragPaint::Gradient { gradient, .. }) => ("swatch.create", json!({ "gradient": gradient_param(gradient) })),
        (None, DragPaint::Swatch(_)) => {
            let text = crate::i18n::tr(&app.ui.language, "That swatch is no longer in the document.").to_owned();
            app.status_announced(text);
            return;
        }
    };
    if let Err(e) = app.run(command, params) {
        app.status_announced(e);
    }
}

/// While a colour drag runs, a chip of its paint beside the pointer, over every panel.
pub fn paint_chip_at_pointer(app: &DesignApp, ctx: &egui::Context) {
    let Some((drag, at)) = craft_ui_widgets::runtime::drag::dragging::<ColorDrag>(ctx) else { return };
    let Some(st) = app.session.active() else { return };
    let color32 = |c: Color| {
        let [r, g, b, _] = c.to_rgba8(1.0);
        egui::Color32::from_rgb(r, g, b)
    };
    let (color, gradient) = match &drag.paint {
        DragPaint::Swatch(name) => super::swatch_colors(&st.doc, name, drag.tint),
        DragPaint::Colour(color) => (Some(color32(designcraft_color::swatch::apply_tint(*color, drag.tint))), None),
        DragPaint::Gradient { gradient, .. } => {
            (None, gradient.stops.first().zip(gradient.stops.last()).map(|(a, b)| (color32(a.color), color32(b.color))))
        }
    };
    let painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Tooltip, egui::Id::unique("colour drag chip")));
    let chip = Rect::from_min_size(at + vec2(12.0, 12.0), vec2(14.0, 14.0));
    super::paint_chip(&painter, chip, color, gradient);
    painter.rect_stroke(chip, 0.0, Stroke::new(1.0, crate::theme::Tokens::get(ctx).text_dim), StrokeKind::Outside);
}
