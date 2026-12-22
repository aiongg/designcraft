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
use crate::widgets::gradient_edit::{NEEDS_TWO_STOPS, StopEdits, Tracked};
use crate::widgets::gradient_ramp::{GradientRamp, share_field};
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
    app.ui.gradient_stop.dialog = Tracked::new(gradient);
    set_marker(f, RampSel::default());
}

/// The fields New Gradient Swatch opens with: the document's default gradient.
pub(super) fn draft(app: &mut DesignApp, doc: &Document, p: &Value) -> Map<String, Value> {
    let mut f = Map::new();
    let name = p.get("name").and_then(Value::as_str).map_or_else(|| free_name(doc, "New Gradient Swatch"), str::to_owned);
    f.insert("swatchName".into(), json!(name));
    set_gradient(app, &mut f, &doc.default_gradient());
    f
}

/// `base`, numbered when a listed swatch has it.
fn free_name(doc: &Document, base: &str) -> String {
    Styles::unique_name(|n| doc.swatch(n).is_some_and(|w| !w.hidden), base)
}

/// The name for a variation of the swatch just added as `name`: "Sky 2" after "Sky", "Sky 3" after "Sky 2". A number that
/// doesn't go on from another swatch's is part of the name: "Fade 2024 2" after "Fade 2024".
pub(super) fn next_name(doc: &Document, name: &str) -> String {
    let taken = |name: &str| doc.swatch(name).is_some_and(|w| !w.hidden);
    let numbered = name.rsplit_once(' ').and_then(|(base, n)| {
        let n = n.parse::<u32>().ok().filter(|number| number.to_string() == n && *number >= 2)?;
        let before = if n == 2 { base.to_owned() } else { format!("{base} {}", n - 1) };
        taken(&before).then_some((base, n))
    });
    match numbered {
        Some((base, n)) => (n..=u32::MAX).skip(1).map(|n| format!("{base} {n}")).find(|name| !taken(name)).unwrap_or_else(|| free_name(doc, name)),
        None => free_name(doc, name),
    }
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

/// What the form shows in a pass.
struct Shown {
    id: egui::Id,
    tracked: Tracked,
    marker: RampSel,
}

/// The gradient's fields. A value typed or dragged in one of them reaches the stop it was shown for, also when the click
/// that ends it selects another.
pub(super) fn fields(app: &mut DesignApp, ui: &mut Ui, d: &mut Dialog) {
    let Some(before) = gradient(d) else { return };
    app.ui.gradient_stop.dialog.follow(&before);
    let tracked = app.ui.gradient_stop.dialog.clone();
    let marker = marker(d, tracked.len());
    // The dialog edits one swatch of one document for as long as it is open.
    let shown = Shown { id: egui::Id::unique(("gradient-dialog", d.document, d.s("name"))), tracked, marker };
    let mut edits = StopEdits::default();
    let kind = type_field(app, ui, shown.tracked.gradient().kind);
    let to_color = ramp(app, ui, d, &shown, &mut edits);
    stop_color(app, ui, d, &shown, to_color, &mut edits);
    place(app, ui, &shown, &mut edits);
    if measuring(ui) {
        return;
    }
    let ended = shown.tracked.end_pass(marker, edits);
    if ended.refused {
        say(d, tr(app, NEEDS_TWO_STOPS));
    }
    if ended.marker != marker {
        set_marker(&mut d.fields, ended.marker);
    }
    let after = match kind {
        Some(kind) => ended.tracked.with_kind(kind),
        None => ended.tracked,
    };
    if *after.gradient() != before {
        d.fields.insert(GRADIENT.into(), json!(after.gradient()));
        app.ui.gradient_stop.dialog = after;
    }
}

fn type_field(app: &DesignApp, ui: &mut Ui, held: GradientKind) -> Option<GradientKind> {
    let mut picked = None;
    Field::new(tr(app, "Type:")).id_salt("gradient_type_field").show(ui, |ui, _| {
        let entries = [Entry::new("linear".to_owned(), tr(app, "Linear")), Entry::new("radial".to_owned(), tr(app, "Radial"))];
        let label = crate::i18n::tr_context(&app.ui.language, "Type", "kind").to_owned();
        picked = choose(ui, "gradient_type", &label, kind_id(held).to_owned(), &entries);
    });
    picked.map(|kind| if kind == "radial" { GradientKind::Radial } else { GradientKind::Linear })
}

/// The ramp; whether it asks for the selected stop's colour.
fn ramp(app: &DesignApp, ui: &mut Ui, d: &mut Dialog, shown: &Shown, edits: &mut StopEdits) -> bool {
    let (doc, _) = crate::panels::swatches::shown(app);
    let inks = doc.settings.intent == Intent::Print;
    let out = GradientRamp {
        label: tr(app, "Gradient ramp"),
        tracked: &shown.tracked,
        selected: shown.marker,
        inks,
        enabled: true,
        id: shown.id.with("ramp"),
    }
    .show(ui);
    if out.refused {
        say(d, tr(app, NEEDS_TWO_STOPS));
    }
    (edits.ramp, edits.select) = (out.edited, out.selected);
    // No panel takes the pointer while the dialog is open, so nothing is dropped here.
    out.color_requested
}

fn stop_color(app: &mut DesignApp, ui: &mut Ui, d: &mut Dialog, shown: &Shown, focus: bool, edits: &mut StopEdits) {
    let (doc, _) = crate::panels::swatches::shown(app);
    let lang = app.ui.language.clone();
    let at = shown.marker.stop();
    let Some(stop) = shown.tracked.gradient().stops.get(at) else { return };
    let out = StopColor {
        stop,
        doc: &doc,
        tandem: app.ui.color_sliders_tandem,
        state: &mut app.ui.gradient_stop.dialog_color,
        target: shown.id.with(shown.tracked.mark(RampSel::Stop(at))),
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
    edits.paint = out.paint;
    if let Some(news) = out.announce {
        announce(ui.ctx(), news, Politeness::Polite);
    }
    if let Some(status) = out.status {
        say(d, status);
    }
}

/// Opacity, Location, which for a midpoint is its place between its stops, and Delete Stop.
fn place(app: &DesignApp, ui: &mut Ui, shown: &Shown, edits: &mut StopEdits) {
    let at = shown.marker;
    let Some(stop) = shown.tracked.gradient().stops.get(at.stop()) else { return };
    let on_stop = matches!(at, RampSel::Stop(_));
    let salt = |field: &str| shown.id.with((field, shown.tracked.mark(at)));
    Field::new(tr(app, "Opacity:")).id_salt("gradient_opacity_field").show(ui, |ui, _| {
        edits.opacity = share_field(ui, tr(app, "Opacity"), salt("opacity"), on_stop.then_some(stop.opacity), on_stop);
    });
    Field::new(tr(app, "Location:")).id_salt("gradient_location_field").show(ui, |ui, _| {
        Row::new().id_salt("gradient_location_row").show(ui, |ui, _| {
            let location = if on_stop { stop.offset } else { stop.midpoint };
            edits.location = share_field(ui, tr(app, "Location"), salt("location"), Some(location), true);
            edits.remove = Button::new(tr(app, "Delete Stop")).id_salt(salt("gradient_delete_stop")).enabled(on_stop).show(ui).clicked();
        });
    });
}
