//! The paint every colour drag carries: a swatch row, a Fill or Stroke box, the Gradient panel's Gradient Fill box, or a
//! single colour. The canvas, the Swatches list and the gradient ramp take it. A swatch's name means something only in the
//! document it was dragged from, which the drag carries: a target in another document has the swatch brought in. Rows of
//! the Swatches list also carry the names of every row dragged, which another document's tab takes as a copy.

use designcraft_color::{Color, Gradient, GradientKind, SwatchValue};
use designcraft_doc::{Document, Fill};
use egui::{Rect, Stroke, StrokeKind, vec2};
use serde_json::{Value, json};

use crate::DesignApp;
use crate::i18n::tr;
use crate::list_select::DocKey;
use crate::panels::swatches::RowKey;

/// What a colour drag gives the object it is dropped on. Start one with this payload and every target of the app takes
/// it; [`paint_chip_at_pointer`] draws the chip that follows the pointer.
#[derive(Clone, Debug, PartialEq)]
pub struct ColorDrag {
    pub paint: DragPaint,
    /// 0 to 1.
    pub tint: f32,
    /// The document whose swatches `paint` names; `None` for a colour, which names none.
    source: Option<DocKey>,
    /// Every swatch of a drag of the Swatches list's rows.
    rows: Option<Vec<String>>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum DragPaint {
    /// A swatch of the document by name, `[None]` included. A gradient swatch leaves the target its own gradient angle.
    Swatch(String),
    /// A colour that has no swatch of its own, each value in its range.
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
    /// The swatches `names` dragged from the Swatches list of `doc`, held by the row of `grabbed`: the one swatch a target
    /// that takes a single paint gets, at full tint.
    pub fn rows(doc: DocKey, grabbed: &str, names: Vec<String>) -> Self {
        ColorDrag { paint: DragPaint::Swatch(grabbed.to_owned()), tint: 1.0, source: Some(doc), rows: Some(names) }
    }

    /// The swatches dragged, when the drag started in the Swatches list of `doc`.
    pub fn rows_of(&self, doc: DocKey) -> Option<&[String]> {
        self.rows.as_deref().filter(|_| self.source == Some(doc))
    }

    /// The document whose Swatches list the drag started in; `None` for a drag from anywhere else.
    pub fn rows_source(&self) -> Option<DocKey> {
        self.source.filter(|_| self.rows.is_some())
    }

    /// The open document the paint's swatches are in, the active one for a colour; `None` once it is closed or reverted.
    pub fn source_doc<'a>(&self, app: &'a DesignApp) -> Option<&'a Document> {
        let Some(source) = self.source else { return app.session.active().map(|st| st.doc.as_ref()) };
        app.session.documents().iter().find(|st| (st.uid, st.identity_epoch) == source).map(|st| st.doc.as_ref())
    }

    /// The document other than the active one that the paint's swatches are in: a command gets it as `from`.
    pub fn from_other(&self, app: &DesignApp) -> Option<DocKey> {
        self.source.filter(|source| Some(*source) != active_document(app))
    }

    /// `color` at full tint.
    pub fn colour(color: Color) -> Self {
        ColorDrag { paint: DragPaint::Colour(color.in_range()), tint: 1.0, source: None, rows: None }
    }

    /// The paint of a fill or stroke of `doc`, the open document `key`, that shows `swatch` at `tint`, a gradient at
    /// `angle` (see [`shown_angle`]).
    pub fn of(key: DocKey, doc: &Document, swatch: &str, tint: f32, angle: Option<f64>) -> Self {
        let paint = if let Some(gradient) = designcraft_color::swatch::resolve_gradient(&doc.swatches, swatch) {
            DragPaint::Gradient { swatch: Some(swatch.to_owned()), gradient: gradient.clone(), angle }
        } else {
            match doc.swatch(swatch) {
                Some(w) if w.hidden && w.mixed.is_none() => match &w.value {
                    SwatchValue::Color { color, .. } => DragPaint::Colour(color.in_range()),
                    _ => DragPaint::Swatch(swatch.to_owned()),
                },
                _ => DragPaint::Swatch(swatch.to_owned()),
            }
        };
        let source = (!matches!(paint, DragPaint::Colour(_))).then_some(key);
        // A document file can hold any tint; the commands refuse one out of range.
        let tint = if tint.is_nan() { 1.0 } else { tint.clamp(0.0, 1.0) };
        ColorDrag { paint, tint, source, rows: None }
    }

    /// The `paint` of `object.applyPaint` in the active document.
    pub fn to_param(&self, app: &DesignApp) -> Value {
        let mut paint = match &self.paint {
            DragPaint::Swatch(name) => json!({ "swatch": name }),
            DragPaint::Colour(color) => json!({ "color": color }),
            DragPaint::Gradient { swatch, gradient, angle } => {
                let mut p = json!({"gradient": gradient_param(gradient, |name| Some((name, self.from_other(app)))), "angle": angle});
                if let Some(name) = swatch {
                    p["swatch"] = json!(name);
                }
                p
            }
        };
        if let Some((uid, epoch)) = self.from_other(app) {
            paint["from"] = json!([uid, epoch]);
        }
        paint["tint"] = json!(self.tint);
        paint
    }

    /// The document's swatch for this paint, when it has one.
    fn swatch_in<'d>(&self, doc: &'d Document) -> Option<&'d designcraft_color::swatch::Swatch> {
        match &self.paint {
            DragPaint::Swatch(name) => doc.swatch(name),
            // The unnamed swatch the dragged box shows, before an equal named one: that one is on objects.
            DragPaint::Colour(color) => {
                let same = |w: &&designcraft_color::swatch::Swatch| {
                    w.mixed.is_none() && matches!(&w.value, SwatchValue::Color { color: c, .. } if c.in_range() == *color)
                };
                doc.swatches.iter().filter(|w| w.hidden).find(same).or_else(|| doc.swatches.iter().find(same))
            }
            DragPaint::Gradient { swatch, gradient, .. } => swatch
                .as_deref()
                .and_then(|name| doc.swatch(name))
                .or_else(|| doc.swatches.iter().find(|w| matches!(&w.value, SwatchValue::Gradient { gradient: g } if g == gradient))),
        }
    }
}

/// `gradient` as `object.gradient` and `object.applyPaint` take it, each colour in its own model. `named` gives the name
/// a stop's swatch goes by and the other document it is in; without one the stop is its plain colour.
fn gradient_param<'g>(gradient: &'g Gradient, named: impl Fn(&'g str) -> Option<(&'g str, Option<DocKey>)>) -> Value {
    let stops: Vec<Value> = gradient
        .stops
        .iter()
        .map(|s| {
            let pct = |v: f32| f64::from(v) * 100.0;
            let mut stop = json!({"location": pct(s.offset), "color": s.color.in_range(), "opacity": pct(s.opacity), "midpoint": pct(s.midpoint)});
            if let Some((name, from)) = s.swatch.as_deref().and_then(&named) {
                stop["swatch"] = json!(name);
                if let Some((uid, epoch)) = from {
                    stop["from"] = json!([uid, epoch]);
                }
            }
            stop
        })
        .collect();
    json!({"kind": if gradient.kind == GradientKind::Radial { "radial" } else { "linear" }, "stops": stops})
}

/// The active document, as drags name it.
pub(super) fn active_document(app: &DesignApp) -> Option<DocKey> {
    app.session.active().map(|st| (st.uid, st.identity_epoch))
}

/// Refuses swatch rows of a document that isn't the active one, which the status line says. Whether it did.
pub fn refuse_rows_behind(app: &mut DesignApp, drag: &ColorDrag) -> bool {
    let behind = drag.rows_source().is_some() && drag.from_other(app).is_some();
    if behind {
        let text = tr(&app.ui.language, "Those swatches belong to a document that isn't in front").to_owned();
        app.status_announced(text);
    }
    behind
}

/// Refuses a paint that is gone: the document its swatch is in was closed or reverted during the drag, or no longer has
/// the swatch (a gradient carries its stops, so it stays). The status line says which. Whether it refused.
pub fn refuse_closed(app: &mut DesignApp, drag: &ColorDrag) -> bool {
    let why = match (drag.source_doc(app), &drag.paint) {
        (None, _) if drag.source.is_some() => "The document that swatch is from is no longer open",
        (Some(doc), DragPaint::Swatch(name)) if doc.swatch(name).is_none() => "That swatch is no longer in the document.",
        _ => return false,
    };
    let text = tr(&app.ui.language, why).to_owned();
    app.status_announced(text);
    true
}

/// The swatch rows of `drag`, dropped on the open document `to`: they are copied there (`swatch.copy`) and selected in
/// its Swatches list, and the status line says what came.
pub fn copy_rows(app: &mut DesignApp, drag: &ColorDrag, to: DocKey) {
    // `swatch.copy` copies from the active document.
    if refuse_rows_behind(app, drag) {
        return;
    }
    let (Some(names), Some(from)) = (&drag.rows, drag.source) else { return };
    copy_swatches(app, names, from, to);
}

/// Copies the swatches `names` from the open document `from` to the open document `to`, selects them in its Swatches
/// list, and says what came.
fn copy_swatches(app: &mut DesignApp, names: &[String], from: DocKey, to: DocKey) {
    let text = match app.run("swatch.copy", json!({"names": names, "from": [from.0, from.1], "to": [to.0, to.1]})) {
        Ok(done) => {
            select_copied(app, to, &done);
            copied_text(app, to, &done)
        }
        Err(e) => e,
    };
    app.status_announced(text);
}

/// The names a `swatch.copy` result lists under `key`.
fn listed(done: &Value, key: &str) -> Vec<String> {
    done[key].as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_owned).collect()
}

/// Selects the swatches a `swatch.copy` brought or found in `to`; one that brought and found none leaves the selection.
fn select_copied(app: &mut DesignApp, to: DocKey, done: &Value) {
    let Some(st) = app.session.documents().iter().find(|st| (st.uid, st.identity_epoch) == to) else { return };
    let row = |name: String| {
        // A swatch the copied ones are made from may be hidden there.
        st.doc.swatch(&name).filter(|w| !w.hidden)?;
        let group = st.doc.color_groups.iter().find(|g| g.swatches.contains(&name)).map(|g| g.name.clone());
        Some(RowKey::Swatch { group, name })
    };
    let rows: Vec<RowKey> = listed(done, "added").into_iter().chain(listed(done, "reused")).filter_map(row).collect();
    if !rows.is_empty() {
        app.ui.lists.swatches.of(to).set(rows);
    }
}

/// What the status line says after a `swatch.copy` into `to`: how many swatches came, and each one's new name where it
/// got one.
fn copied_text(app: &DesignApp, to: DocKey, done: &Value) -> String {
    let lang = &app.ui.language;
    let title = app.session.documents().iter().find(|st| (st.uid, st.identity_epoch) == to).map(|st| crate::rtl::isolate(&st.title()));
    let title = title.unwrap_or_default();
    let added = listed(done, "added").len();
    let text = match added {
        0 if listed(done, "reused").is_empty() => tr(lang, "No swatches to copy: every document has the special ones"),
        0 => tr(lang, "{document} has these swatches already"),
        1 => tr(lang, "Copied 1 swatch to {document}"),
        _ => tr(lang, "Copied {n} swatches to {document}"),
    };
    let mut text = text.replace("{n}", &added.to_string()).replace("{document}", &title);
    for (name, new) in done["renamed"].as_object().into_iter().flatten() {
        let new = crate::rtl::isolate(new.as_str().unwrap_or_default());
        text.push_str("; ");
        text.push_str(&tr(lang, "{name} is named {new} there").replace("{name}", &crate::rtl::isolate(name)).replace("{new}", &new));
    }
    text
}

/// A colour drag dropped on the Swatches list: an unnamed colour or gradient becomes a swatch there, a swatch of another
/// document is copied there, and a paint that is a listed swatch already is left alone, which the status line says.
pub fn add_to_swatches(app: &mut DesignApp, drag: &ColorDrag) {
    if refuse_closed(app, drag) {
        return;
    }
    if let (Some(from), Some(to)) = (drag.from_other(app), active_document(app)) {
        // A gradient whose swatch its document no longer has comes with its colours.
        if let DragPaint::Gradient { gradient, swatch, .. } = &drag.paint
            && drag.source_doc(app).is_some_and(|doc| swatch.as_deref().is_none_or(|name| doc.swatch(name).is_none()))
        {
            let params = json!({ "gradient": gradient_param(gradient, |_| None) });
            if let Err(e) = app.run("swatch.create", params) {
                app.status_announced(e);
            }
            return;
        }
        let grabbed = match &drag.paint {
            DragPaint::Swatch(name) => Some(name),
            DragPaint::Gradient { swatch, .. } => swatch.as_ref(),
            DragPaint::Colour(_) => None,
        };
        let names = drag.rows.clone().unwrap_or_else(|| grabbed.cloned().into_iter().collect());
        copy_swatches(app, &names, from, to);
        return;
    }
    let Some(doc) = app.session.active().map(|st| st.doc.clone()) else { return };
    let (command, params) = match (drag.swatch_in(&doc), &drag.paint) {
        (Some(w), _) if w.hidden => ("swatch.new", json!({ "swatch": w.name })),
        (Some(_), _) => {
            let text = tr(&app.ui.language, "That swatch is already in the list").to_owned();
            app.status_announced(text);
            return;
        }
        (None, DragPaint::Colour(color)) => ("swatch.create", json!({ "color": color })),
        (None, DragPaint::Gradient { gradient, .. }) => ("swatch.create", json!({ "gradient": gradient_param(gradient, |name| Some((name, None))) })),
        (None, DragPaint::Swatch(_)) => {
            let text = tr(&app.ui.language, "That swatch is no longer in the document.").to_owned();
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
    // The swatch's name belongs to the document it was dragged from.
    let Some(doc) = drag.source_doc(app) else { return };
    let (color, gradient) = match &drag.paint {
        DragPaint::Swatch(name) => super::swatch_colors(doc, name, drag.tint),
        DragPaint::Colour(color) => (Some(super::opaque(designcraft_color::swatch::apply_tint(*color, drag.tint))), None),
        DragPaint::Gradient { gradient, .. } => (None, super::ChipGradient::of(&doc.blended_gradient(gradient))),
    };
    let painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Tooltip, egui::Id::unique("colour drag chip")));
    let chip = Rect::from_min_size(at + vec2(12.0, 12.0), vec2(14.0, 14.0));
    super::paint_chip(&painter, chip, color, gradient);
    painter.rect_stroke(chip, 0.0, Stroke::new(1.0, crate::theme::Tokens::get(ctx).text_dim), StrokeKind::Outside);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A swatch deleted during its drag is refused with that reason by every target that asks first (the list, the ramp);
    /// a gradient stays, by its stops.
    #[test]
    fn a_swatch_deleted_during_its_drag_is_refused_and_a_gradient_is_not() {
        let mut app = DesignApp::new(designcraft_engine::Session::new(), crate::Services::default());
        app.run("file.new", json!({})).unwrap();
        app.run("swatch.create", json!({"name": "Accent", "color": "#1020c0"})).unwrap();
        let stops = json!([{"location": 0, "color": "#000000"}, {"location": 100, "color": "#ffffff"}]);
        app.run("swatch.create", json!({"name": "Fade", "gradient": {"stops": stops}})).unwrap();
        let (key, doc) = (active_document(&app).unwrap(), app.session.active().unwrap().doc.clone());
        let [accent, fade] = ["Accent", "Fade"].map(|name| ColorDrag::of(key, &doc, name, 1.0, None));
        assert!(!refuse_closed(&mut app, &accent));
        app.run("swatch.delete", json!({"names": ["Accent", "Fade"]})).unwrap();
        assert!(refuse_closed(&mut app, &accent));
        assert!(app.ui.status.contains("no longer in the document"), "{:?}", app.ui.status);
        assert!(!refuse_closed(&mut app, &fade));
    }

    /// A colour, a gradient's stops and a tint that a hand-made file holds out of range are dropped at the nearest value,
    /// each colour in its own model.
    #[test]
    fn paint_out_of_range_in_the_document_can_be_dropped() {
        use designcraft_color::{ColorType, GradientStop, Swatch};
        let mut app = DesignApp::new(designcraft_engine::Session::new(), crate::Services::default());
        app.run("file.new", json!({})).unwrap();
        let id = app.run("frame.create", json!({"rect": [10, 10, 60, 60], "content": "unassigned"})).unwrap()["id"].clone();
        let (key, mut doc) = (active_document(&app).unwrap(), (*app.session.active().unwrap().doc).clone());
        let wild = [Color::cmyk(1.4, -0.2, 0.5, 0.0), Color::lab(140.0, 300.0, -300.0)];
        let stop = |offset: f32, color| GradientStop { offset, color, opacity: 1.0, midpoint: 0.5, swatch: None };
        let gradient = Gradient { stops: vec![stop(0.0, wild[0]), stop(1.0, wild[1])], ..Default::default() };
        let mut hidden = |name: &str, value| {
            doc.swatches.push(Swatch {
                name: name.into(),
                value,
                locked: false,
                named: false,
                hidden: true,
                overprint: false,
                imported: false,
                mixed: None,
            });
        };
        hidden("Wild ink", SwatchValue::Color { color: wild[0], color_type: ColorType::Process });
        hidden("Wild fade", SwatchValue::Gradient { gradient });
        // The document in front has neither, so the paint goes by the values the drag carries.
        for (name, model) in [("Wild ink", "/color/model"), ("Wild fade", "/gradient/stops/0/color/model")] {
            let paint = ColorDrag::of(key, &doc, name, 1.6, None).to_param(&app);
            assert_eq!(paint.pointer(model), Some(&json!("cmyk")), "{paint}");
            let done = app.run("object.applyPaint", json!({"to": id, "slot": "fill", "paint": paint}));
            assert_eq!(done.map(|done| done["changed"].clone()), Ok(json!(1)), "{name}");
        }
    }
}
