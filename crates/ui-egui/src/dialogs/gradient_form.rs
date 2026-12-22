//! The gradient part of the swatch dialogs: the type, the ramp and the selected stop's colour, opacity and location. The
//! draft keeps the gradient as a document stores it, so a stop loses nothing on its way through the dialog.

use craft_ui_widgets::buttons::Button;
use craft_ui_widgets::contract::{Entry, Politeness, Props as _, Show as _, ShowContainer as _, announce};
use craft_ui_widgets::form::Field;
use craft_ui_widgets::layout_components::Row;
use designcraft_color::{Gradient, GradientKind};
use designcraft_doc::{Document, Intent, Styles};
use egui::Ui;
use serde_json::{Map, Value, json};

use super::Dialog;
use super::color_forms::tr;
use super::options::Refusal;
use super::swatch_forms::{measuring, say};
use crate::DesignApp;
use crate::effects_dialog::form::choose;
use crate::gradient_stop::{RampSel, gradient_json, kind_id};
use crate::widgets::gradient_ramp::{GradientRamp, NEEDS_TWO_STOPS, place_marker, remove_stop, share_field};
use crate::widgets::stop_color::StopColor;

const GRADIENT: &str = "gradient";
/// The selected marker in the draft: `[stop, whether it is the midpoint after it]`.
const MARKER: &str = "gradientMarker";

/// The draft's fields for `gradient`, its first stop selected.
pub(super) fn set_gradient(app: &mut DesignApp, f: &mut Map<String, Value>, gradient: &Gradient) {
    app.ui.gradient_stop.dialog_color = Default::default();
    let mut gradient = gradient.clone();
    gradient.sort();
    f.insert(GRADIENT.into(), json!(gradient));
    set_marker(f, RampSel::default());
}

/// The fields New Gradient Swatch opens with: white to black, linear.
pub(super) fn draft(app: &mut DesignApp, doc: &Document, p: &Value) -> Map<String, Value> {
    let mut f = Map::new();
    let name = p.get("name").and_then(Value::as_str).map_or_else(|| free_name(doc, "New Gradient Swatch"), str::to_owned);
    f.insert("swatchName".into(), json!(name));
    set_gradient(app, &mut f, &Gradient::default());
    f
}

/// `base`, numbered when a listed swatch has it.
fn free_name(doc: &Document, base: &str) -> String {
    Styles::unique_name(|n| doc.swatch(n).is_some_and(|w| !w.hidden), base)
}

/// The name for a variation of the swatch just added as `name`: "Sky 2" after "Sky", "Sky 3" after "Sky 2".
pub(super) fn next_name(doc: &Document, name: &str) -> String {
    let base = name.rsplit_once(' ').filter(|(base, n)| n.parse::<u32>().is_ok() && doc.swatch(base).is_some()).map_or(name, |(base, _)| base);
    free_name(doc, base)
}

fn gradient(d: &Dialog) -> Option<Gradient> {
    d.fields.get(GRADIENT).and_then(|g| serde_json::from_value(g.clone()).ok())
}

fn set_marker(f: &mut Map<String, Value>, marker: RampSel) {
    f.insert(MARKER.into(), json!([marker.stop(), matches!(marker, RampSel::Mid(_))]));
}

fn marker(d: &Dialog, stops: usize) -> RampSel {
    let (i, midpoint) = d.fields.get(MARKER).and_then(|m| serde_json::from_value(m.clone()).ok()).unwrap_or((0, false));
    if midpoint { RampSel::Mid(i) } else { RampSel::Stop(i) }.on(stops)
}

/// The draft's gradient for `swatch.create` or `swatch.options`.
pub(super) fn params(app: &DesignApp, d: &Dialog) -> Result<Value, Refusal> {
    let gradient = gradient(d).ok_or_else(|| Refusal::new(tr(app, "This swatch can't be edited here.")))?;
    Ok(gradient_json(&gradient))
}

/// The gradient's fields.
pub(super) fn fields(app: &mut DesignApp, ui: &mut Ui, d: &mut Dialog) {
    let Some(before) = gradient(d) else { return };
    let mut g = before.clone();
    let mut at = marker(d, g.stops.len());
    let began = at;
    // The dialog edits one swatch of one document for as long as it is open.
    let id = egui::Id::unique(("gradient-dialog", d.document, d.s("name")));
    type_field(app, ui, &mut g);
    // Each control edits the gradient as the ones before it left it, so that two edits in one pass both hold.
    let to_color = ramp(app, ui, d, id, &mut g, &mut at);
    stop_color(app, ui, d, id, &mut g, at, to_color);
    place(app, ui, d, id, &mut g, &mut at);
    if measuring(ui) {
        return;
    }
    if at != began {
        set_marker(&mut d.fields, at);
    }
    if g != before {
        d.fields.insert(GRADIENT.into(), json!(g));
    }
}

fn type_field(app: &DesignApp, ui: &mut Ui, g: &mut Gradient) {
    Field::new(tr(app, "Type:")).id_salt("gradient_type_field").show(ui, |ui, _| {
        let entries = [Entry::new("linear".to_owned(), tr(app, "Linear")), Entry::new("radial".to_owned(), tr(app, "Radial"))];
        let label = crate::i18n::tr_context(&app.ui.language, "Type", "kind").to_owned();
        if let Some(kind) = choose(ui, "gradient_type", &label, kind_id(g.kind).to_owned(), &entries) {
            g.kind = if kind == "radial" { GradientKind::Radial } else { GradientKind::Linear };
        }
    });
}

/// The ramp; whether it asks for the selected stop's colour.
fn ramp(app: &DesignApp, ui: &mut Ui, d: &mut Dialog, id: egui::Id, g: &mut Gradient, at: &mut RampSel) -> bool {
    let (doc, _) = crate::panels::swatches::shown(app);
    let inks = doc.settings.intent == Intent::Print;
    let out = GradientRamp { label: tr(app, "Gradient ramp"), gradient: &*g, selected: *at, inks, enabled: true, id: id.with("ramp") }.show(ui);
    if measuring(ui) {
        return false;
    }
    if let Some(edited) = out.edited {
        *g = edited;
    }
    *at = out.selected.unwrap_or(*at).on(g.stops.len());
    if out.refused {
        say(d, tr(app, NEEDS_TWO_STOPS));
    }
    // No panel takes the pointer while the dialog is open, so nothing is dropped here.
    out.color_requested
}

fn stop_color(app: &mut DesignApp, ui: &mut Ui, d: &mut Dialog, id: egui::Id, g: &mut Gradient, at: RampSel, focus: bool) {
    let (doc, _) = crate::panels::swatches::shown(app);
    let lang = app.ui.language.clone();
    let Some(stop) = g.stops.get_mut(at.stop()) else { return };
    let out = StopColor {
        stop: &*stop,
        doc: &doc,
        tandem: app.ui.color_sliders_tandem,
        state: &mut app.ui.gradient_stop.dialog_color,
        target: id.with(("stop", at.stop())),
        enabled: true,
        why: None,
        focus,
        id_salt: "gradient-dialog",
        lang: &lang,
    }
    .show(ui);
    if measuring(ui) {
        return;
    }
    if let Some(paint) = out.paint {
        paint.give(stop);
    }
    if let Some(news) = out.announce {
        announce(ui.ctx(), news, Politeness::Polite);
    }
    if let Some(status) = out.status {
        say(d, status);
    }
}

/// Opacity, Location, which for a midpoint is its place between its stops, and Delete Stop.
fn place(app: &DesignApp, ui: &mut Ui, d: &mut Dialog, id: egui::Id, g: &mut Gradient, at: &mut RampSel) {
    let here = *at;
    let salt = |field: &str| id.with((field.to_owned(), format!("{here:?}")));
    let on_stop = matches!(here, RampSel::Stop(_));
    let held = g.stops.get(here.stop()).map(|s| (s.opacity, if on_stop { s.offset } else { s.midpoint }));
    let Some((opacity, location)) = held else { return };
    Field::new(tr(app, "Opacity:")).id_salt("gradient_opacity_field").show(ui, |ui, _| {
        let typed = share_field(ui, tr(app, "Opacity"), salt("opacity"), on_stop.then_some(opacity), on_stop);
        if let (Some(v), Some(stop)) = (typed, g.stops.get_mut(here.stop())) {
            stop.opacity = v;
        }
    });
    Field::new(tr(app, "Location:")).id_salt("gradient_location_field").show(ui, |ui, _| {
        Row::new().id_salt("gradient_location_row").show(ui, |ui, _| {
            if let Some(v) = share_field(ui, tr(app, "Location"), salt("location"), Some(location), true)
                && let Some((moved, marker)) = place_marker(g, here, v)
            {
                (*g, *at) = (moved, marker);
            }
            if Button::new(tr(app, "Delete Stop")).id_salt("gradient_delete_stop").enabled(on_stop).show(ui).clicked() {
                match remove_stop(g, at.stop()) {
                    Some((left, i)) => (*g, *at) = (left, RampSel::Stop(i)),
                    None => say(d, tr(app, NEEDS_TWO_STOPS)),
                }
            }
        });
    });
}
