//! The marker selected on the Gradient panel's ramp, what the panel edits, and the armed stop: a stop picked on the ramp
//! that the next plain click in the Swatches panel colours, instead of the object.

use designcraft_color::swatch::{StopRefusal, resolve_gradient, stop_color};
use designcraft_color::{Gradient, GradientKind, GradientStop};
use designcraft_doc::{AnchoredSel, Fill, Item, ItemId, TableSel};
use serde_json::{Value, json};

use crate::DesignApp;
use crate::i18n::tr;
use crate::widgets::stop_color::StopColorState;

/// What's selected on a ramp: a stop, or the midpoint after a stop.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum RampSel {
    Stop(usize),
    Mid(usize),
}

impl Default for RampSel {
    fn default() -> Self {
        RampSel::Stop(0)
    }
}

impl RampSel {
    /// The marker as it stands on a gradient of `stops` stops: the last stop for one past the end, the first for a
    /// midpoint that is gone.
    pub fn on(self, stops: usize) -> Self {
        let last = stops.saturating_sub(1);
        match self {
            RampSel::Stop(i) => RampSel::Stop(i.min(last)),
            RampSel::Mid(i) if i < last => self,
            RampSel::Mid(_) => RampSel::Stop(0),
        }
    }

    /// The stop a colour edit goes to: the one selected, or the one before the selected midpoint.
    pub fn stop(self) -> usize {
        match self {
            RampSel::Stop(i) | RampSel::Mid(i) => i,
        }
    }

    /// The marker as it stands once a gradient of `stops` stops is reversed.
    pub fn reversed(self, stops: usize) -> Self {
        let last = stops.saturating_sub(1);
        match self.on(stops) {
            RampSel::Stop(i) => RampSel::Stop(last - i),
            RampSel::Mid(i) => RampSel::Mid(last.saturating_sub(i + 1)),
        }
    }
}

/// The marker selected on the Gradient panel's ramp, how its stop's colour is entered there, and the target the stop is
/// armed for.
#[derive(Clone, Debug, Default)]
pub struct StopSelection {
    pub marker: RampSel,
    pub(crate) color: StopColorState,
    /// The same for the swatch dialogs' stop.
    pub(crate) dialog_color: StopColorState,
    armed: Option<TargetKey>,
}

/// What a gradient edit goes to. An armed stop is disarmed once this changes.
#[derive(Clone, Debug, PartialEq)]
struct TargetKey {
    document: (u64, u64),
    items: Vec<ItemId>,
    /// Images are selected inside their frames, which leaves them out of an edit.
    content: bool,
    anchored: Option<AnchoredSel>,
    cells: Option<TableSel>,
    stroke: bool,
}

/// The fill or stroke the Gradient panel shows and edits: the first selected object's or cell's.
#[derive(Clone, Debug)]
pub struct Target {
    key: TargetKey,
    pub paint: Fill,
    /// Its gradient, stops in order; `None` while it has another paint.
    pub gradient: Option<Gradient>,
    /// Everything edited shows this gradient, or none of it a gradient.
    pub one_gradient: bool,
    /// The gradients of everything edited are of one type, or there are none.
    pub one_kind: bool,
}

/// Why there is nothing for the Gradient panel to edit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoTarget {
    Nothing,
    /// Images selected inside their frames take no gradient.
    Image,
    /// Cells have no gradient strokes.
    CellStroke,
}

impl NoTarget {
    /// What the accessible name of each of the panel's controls adds, a translation key; `None` with nothing selected.
    pub fn reason(self) -> Option<&'static str> {
        match self {
            NoTarget::Nothing => None,
            NoTarget::Image => Some("unavailable for images"),
            NoTarget::CellStroke => Some("unavailable for cells"),
        }
    }

    /// What the panel says, a translation key.
    pub fn text(self) -> &'static str {
        match self {
            NoTarget::Nothing => SELECT_GRADIENT,
            NoTarget::Image => "A gradient can't colour an image. Use the frame's fill.",
            NoTarget::CellStroke => "Cell strokes can't be gradients: choose a color swatch for the stroke.",
        }
    }
}

const SELECT_GRADIENT: &str = "Select an object with a gradient first";

impl Target {
    pub fn of(app: &DesignApp) -> Result<Target, NoTarget> {
        let st = app.session.active().ok_or(NoTarget::Nothing)?;
        let stroke = app.ui.stroke_front;
        let document = (st.uid, st.identity_epoch);
        let content = st.selection.content;
        // `swatches`: the paint's swatch on each object or cell edited.
        let target = |paint: Fill, swatches: &[&str], items: Vec<ItemId>, anchored: Option<AnchoredSel>, cells: Option<TableSel>| {
            let of = |name: &str| resolve_gradient(&st.doc.swatches, name);
            let first = of(&paint.swatch);
            let others: Vec<Option<&Gradient>> = swatches.iter().filter(|name| **name != paint.swatch).map(|name| of(name)).collect();
            let one_gradient = others.iter().all(|g| *g == first);
            let one_kind = others.iter().all(|g| g.map(|g| g.kind) == first.map(|g| g.kind));
            let mut gradient = first.cloned();
            if let Some(g) = &mut gradient {
                g.sort();
            }
            Target { key: TargetKey { document, items, content, anchored, cells, stroke }, paint, gradient, one_gradient, one_kind }
        };
        if crate::panels::colors_affect_cells(app) {
            if stroke {
                return Err(NoTarget::CellStroke);
            }
            let sel = st.selection.cells.ok_or(NoTarget::Nothing)?;
            let table = st.doc.story(sel.story).and_then(|s| s.find_table(sel.table)).ok_or(NoTarget::Nothing)?;
            let cells: Vec<_> = table.selected_owners(sel.range).iter().filter_map(|&(row, col)| table.cell(row, col)).collect();
            let first = cells.first().ok_or(NoTarget::Nothing)?;
            let paint = Fill { swatch: first.fill.clone(), tint: first.fill_tint, gradient_angle: first.gradient_angle, ..Fill::none() };
            let swatches: Vec<&str> = cells.iter().map(|c| c.fill.as_str()).collect();
            return Ok(target(paint, &swatches, Vec::new(), None, Some(sel)));
        }
        if crate::panels::image_inside_frame(app) {
            return Err(NoTarget::Image);
        }
        let anchored = st.selection.anchored;
        let objects: Vec<&Item> = match anchored {
            Some(a) => a.object(&st.doc).map(|o| &o.item).into_iter().collect(),
            // The engine leaves images selected inside their frames out: the objects that take a gradient.
            None => st.selection.items.iter().filter_map(|id| st.doc.item(*id)).filter(|it| !(content && it.graphic().is_some())).collect(),
        };
        let first = *objects.first().ok_or(NoTarget::Nothing)?;
        let paint = if stroke { first.stroke.as_fill() } else { first.fill.clone() };
        let swatches: Vec<&str> = objects.iter().map(|it| if stroke { it.stroke.swatch.as_str() } else { it.fill.swatch.as_str() }).collect();
        Ok(target(paint, &swatches, st.selection.items.clone(), anchored, None))
    }

    /// Changes with whatever an edit of the whole gradient would land on: the document, the selection or the box in front.
    /// The salt of the controls that don't depend on the marker, and of the ramp, where a drag may move a stop past
    /// another; see [`Target::id`].
    pub fn paint_id(&self) -> egui::Id {
        egui::Id::unique(("gradient-target", format!("{:?}", self.key)))
    }

    /// Changes with whatever an edit of `marker` would land on: the document, the selection, the box in front or the
    /// marker. Give it to a field as its salt and to a colour entry as its `target`, so that a drag or a typed value in
    /// progress ends without applying when it does. An edit doesn't change it, so the field keeps the focus.
    pub fn id(&self, marker: RampSel) -> egui::Id {
        self.paint_id().with(format!("{marker:?}"))
    }

    pub fn is_stroke(&self) -> bool {
        self.key.stroke
    }

    /// Runs `object.gradient` with `params` on every selected object, or the selected cells.
    pub fn edit(&self, app: &mut DesignApp, mut params: Value) -> Result<Value, String> {
        params["target"] = json!(if self.key.stroke { "stroke" } else { "fill" });
        if self.key.cells.is_some() {
            params["cells"] = json!(true);
        }
        app.run("object.gradient", params)
    }

    /// [`Target::edit`] with new stops.
    pub fn set_stops(&self, app: &mut DesignApp, stops: &[GradientStop]) -> Result<Value, String> {
        self.edit(app, json!({ "stops": stops_json(stops) }))
    }
}

/// Stops in the form the commands take: a stop on a swatch also names it, so it keeps its inks. The numbers come back
/// from the command as they are here.
pub fn stops_json(stops: &[GradientStop]) -> Vec<Value> {
    stops
        .iter()
        .map(|s| {
            let percent = |v: f32| f64::from(v) * 100.0;
            let mut v = json!({
                "location": percent(s.offset),
                "color": s.color.in_range(),
                "opacity": percent(s.opacity),
                "midpoint": percent(s.midpoint),
            });
            if let Some(name) = &s.swatch {
                v["swatch"] = json!(name);
            }
            v
        })
        .collect()
}

/// A gradient's type in the form the commands take; a freeform one shows as linear.
pub(crate) fn kind_id(kind: GradientKind) -> &'static str {
    if kind == GradientKind::Radial { "radial" } else { "linear" }
}

/// `g` in the form the commands take. A freeform type, which they can't name, is left out and so stays as it is.
pub(crate) fn gradient_json(g: &Gradient) -> Value {
    let mut v = json!({ "stops": stops_json(&g.stops) });
    if g.kind != GradientKind::Freeform {
        v["kind"] = json!(kind_id(g.kind));
    }
    v
}

/// Selects `marker` on the ramp; a stop of a gradient is armed, a midpoint disarms.
pub fn select(app: &mut DesignApp, marker: RampSel) {
    app.ui.gradient_stop.marker = marker;
    app.ui.gradient_stop.armed = match marker {
        RampSel::Stop(_) => Target::of(app).ok().filter(|t| t.gradient.is_some()).map(|t| t.key),
        RampSel::Mid(_) => None,
    };
}

/// Keeps the selection on its marker, which an edit has moved to `marker`; whether its stop is armed stays.
pub fn follow(app: &mut DesignApp, marker: RampSel) {
    app.ui.gradient_stop.marker = marker;
}

/// `app.gradientStop {index?, midpoint?, done?}`.
pub fn select_command(app: &mut DesignApp, p: &Value) -> Result<Value, String> {
    let stops = Target::of(app).ok().and_then(|t| t.gradient).map_or(2, |g| g.stops.len());
    if let Some(i) = p.get("index").and_then(Value::as_u64) {
        let i = usize::try_from(i).unwrap_or(usize::MAX);
        let midpoint = p.get("midpoint").and_then(Value::as_bool).unwrap_or(false);
        if i >= if midpoint { stops.saturating_sub(1) } else { stops } {
            return Err(format!("the gradient has {stops} stops"));
        }
        select(app, if midpoint { RampSel::Mid(i) } else { RampSel::Stop(i) });
    }
    if p.get("done").and_then(Value::as_bool).unwrap_or(false) {
        disarm(app);
    }
    let marker = app.ui.gradient_stop.marker.on(stops);
    Ok(json!({"index": marker.stop(), "midpoint": matches!(marker, RampSel::Mid(_)), "armed": armed(app).is_some()}))
}

/// A plain click in the Swatches panel colours the object again.
pub fn disarm(app: &mut DesignApp) {
    app.ui.gradient_stop.armed = None;
}

/// The armed stop's index and what it is a stop of. None while colour edits go to text.
pub fn armed(app: &DesignApp) -> Option<(usize, Target)> {
    let key = app.ui.gradient_stop.armed.as_ref()?;
    if crate::panels::colors_affect_text(app) {
        return None;
    }
    let target = Target::of(app).ok().filter(|t| t.key == *key)?;
    let stops = target.gradient.as_ref()?.stops.len();
    let RampSel::Stop(i) = app.ui.gradient_stop.marker.on(stops) else { return None };
    Some((i, target))
}

/// Once a frame: disarms the stop when the selection, the box in front or the paint is no longer the one it was armed
/// for, so that going back to it doesn't arm the stop again.
pub fn sync(app: &mut DesignApp) {
    if app.ui.gradient_stop.armed.is_some() && armed(app).is_none() {
        disarm(app);
    }
}

/// `app.gradientStopSwatch {swatch}`, a click on a swatch while a stop is armed, and an Alt-click on one: the selected
/// stop takes the swatch. A refusal is said in the status bar.
pub fn take_swatch(app: &mut DesignApp, name: &str) -> Result<Value, String> {
    let done = take(app, name);
    if let Err(e) = &done {
        app.status_announced(e.clone());
    }
    done
}

fn take(app: &mut DesignApp, name: &str) -> Result<Value, String> {
    let lang = app.ui.language.clone();
    let say = |text: &str| tr(&lang, text).to_owned();
    let color = match app.session.active().map(|st| stop_color(&st.doc.swatches, name)) {
        Some(Ok(color)) => color,
        Some(Err(StopRefusal::Missing)) => return Err(say("That swatch no longer exists")),
        Some(Err(_)) => return Err(say("A stop takes a colour swatch")),
        None => return Err(say(SELECT_GRADIENT)),
    };
    // Colour edits go to the text, which has no stops of its own here.
    if crate::panels::colors_affect_text(app) {
        return Err(say(SELECT_GRADIENT));
    }
    let target = Target::of(app).map_err(|why| say(why.text()))?;
    let Some(gradient) = &target.gradient else { return Err(say(SELECT_GRADIENT)) };
    let mut stops = gradient.stops.clone();
    let i = app.ui.gradient_stop.marker.on(stops.len()).stop();
    let Some(stop) = stops.get_mut(i) else { return Err(say(SELECT_GRADIENT)) };
    (stop.swatch, stop.color) = (Some(name.to_owned()), color);
    target.set_stops(app, &stops)
}
