//! The marker selected on the Gradient panel's ramp, what the panel edits, and the armed stop: a stop picked on the ramp
//! that the next plain click in the Swatches panel colours, instead of the object.
//!
//! An edit belongs to the gradient and the stop it began on. The panel follows its gradient from pass to pass
//! ([`track`]) and stores its own edits through [`Target::store`]; any other change of the gradient, and another target,
//! ends what was in progress and disarms the stop.

use std::collections::{HashMap, HashSet};

use designcraft_color::swatch::{StopRefusal, resolve_gradient, stop_color};
use designcraft_color::{Gradient, GradientKind, GradientStop, SwatchValue};
use designcraft_doc::{AnchoredSel, Fill, Item, ItemId, TableSel, TextSel};
use designcraft_engine::cmd::text::TextPaints;
use serde_json::{Value, json};

use crate::DesignApp;
use crate::i18n::tr;
use crate::widgets::gradient_edit::{NEEDS_TWO_STOPS, StopEdits, Tracked, fresh};
use crate::widgets::stop_color::{StopColorState, StopPaint};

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

/// The marker selected on the Gradient panel's ramp, how its stop's colour is entered there, and whether the stop is armed.
#[derive(Clone, Debug, Default)]
pub struct StopSelection {
    /// By its place in the gradient the panel shows.
    pub marker: RampSel,
    pub(crate) color: StopColorState,
    /// The same for the swatch dialogs' stop.
    pub(crate) dialog_color: StopColorState,
    /// The gradient of the swatch dialogs' draft.
    pub(crate) dialog: Tracked,
    /// The gradient the panel shows, as [`track`] last found it or the panel's own edit left it.
    tracked: Tracked,
    /// What `tracked` is the paint of, and whether that has a gradient yet; `None` while there is nothing to edit.
    of: Option<(TargetKey, bool)>,
    /// Another number for each target.
    target_id: u64,
    armed: bool,
}

/// What a gradient edit goes to.
#[derive(Clone, Debug, PartialEq)]
struct TargetKey {
    document: (u64, u64),
    items: Vec<ItemId>,
    /// Images are selected inside their frames, which leaves them out of an edit.
    content: bool,
    anchored: Option<AnchoredSel>,
    cells: Option<TableSel>,
    /// The edit goes to text: the selection's, or that of the selected frames or cells.
    text: Option<Option<TextSel>>,
    stroke: bool,
}

/// What the text a gradient edit goes to lets the panel do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OnText {
    /// It is in table cells or a footnote, where a gradient has no place of its own.
    pub in_cell: bool,
    /// Characters are selected, not only a place to type.
    pub characters: bool,
}

/// The fill or stroke the Gradient panel shows and edits: the first selected object's, cell's or character's.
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
    /// Set where it is the paint of text.
    pub text: Option<OnText>,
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
            let first = resolve_gradient(&st.doc.swatches, &paint.swatch);
            let others: HashSet<&str> = swatches.iter().copied().filter(|name| *name != paint.swatch).collect();
            let mut found: HashMap<&str, Option<&Gradient>> = HashMap::new();
            if !others.is_empty() {
                for w in st.doc.swatches.iter().filter(|w| others.contains(w.name.as_str())) {
                    found.entry(w.name.as_str()).or_insert(match &w.value {
                        SwatchValue::Gradient { gradient } => Some(gradient),
                        _ => None,
                    });
                }
            }
            let others: Vec<Option<&Gradient>> = others.iter().map(|name| found.get(name).copied().flatten()).collect();
            let one_gradient = others.iter().all(|g| *g == first);
            let one_kind = others.iter().all(|g| g.map(|g| g.kind) == first.map(|g| g.kind));
            let mut gradient = first.cloned();
            if let Some(g) = &mut gradient {
                g.sort();
            }
            Target {
                key: TargetKey { document, items, content, anchored, cells, text: None, stroke },
                paint,
                gradient,
                one_gradient,
                one_kind,
                text: None,
            }
        };
        if crate::panels::colors_affect_text(app) {
            let TextPaints { first, swatches, in_cell, characters } = TextPaints::of(&app.session, stroke).ok_or(NoTarget::Nothing)?;
            let swatches: Vec<&str> = swatches.iter().map(String::as_str).collect();
            let mut on = target(first, &swatches, st.selection.items.clone(), None, st.selection.cells);
            on.key.text = Some(st.selection.text);
            on.text = Some(OnText { in_cell, characters });
            return Ok(on);
        }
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

    pub fn is_stroke(&self) -> bool {
        self.key.stroke
    }

    /// Runs `object.gradient` with `params` on every selected object, the selected cells or the text.
    pub fn edit(&self, app: &mut DesignApp, mut params: Value) -> Result<Value, String> {
        params["target"] = json!(if self.key.stroke { "stroke" } else { "fill" });
        if self.text.is_some() {
            params["text"] = json!(true);
        } else if self.key.cells.is_some() {
            params["cells"] = json!(true);
        }
        app.run("object.gradient", params)
    }

    /// [`Target::edit`] for an edit of the panel's own, after which its gradient is `after`: its stops go on as they were, and
    /// an armed one stays armed.
    pub(crate) fn store(&self, app: &mut DesignApp, params: Value, after: &Tracked) -> Result<Value, String> {
        let done = self.edit(app, params)?;
        let now = Target::of(app).ok().filter(|now| now.key == self.key).and_then(|now| now.gradient);
        if let Some(tracked) = now.and_then(|now| after.stored_as(now)) {
            let selection = &mut app.ui.gradient_stop;
            (selection.tracked, selection.of) = (tracked, Some((self.key.clone(), true)));
        }
        Ok(done)
    }

    /// [`Target::store`] with the stops of `after`.
    pub(crate) fn store_stops(&self, app: &mut DesignApp, after: &Tracked) -> Result<Value, String> {
        self.store(app, json!({ "stops": stops_json(&after.gradient().stops) }), after)
    }
}

/// The gradient the panel shows for `target`: its own, else the default one, which the first edit gives it. Where it is
/// not the one the panel last showed or stored, all its stops are new: what was in progress on the old ones ends without
/// applying, and none is armed.
pub(crate) fn track(app: &mut DesignApp, target: Option<&Target>) -> Tracked {
    let gradient = target.and_then(|t| t.gradient.clone());
    let of = target.map(|t| (t.key.clone(), gradient.is_some()));
    let shown = gradient.unwrap_or_else(|| app.session.active().map(|st| st.doc.default_gradient()).unwrap_or_default());
    let selection = &mut app.ui.gradient_stop;
    let key = |of: &Option<(TargetKey, bool)>| of.as_ref().map(|(key, _)| key.clone());
    if selection.target_id == 0 || key(&selection.of) != key(&of) {
        selection.target_id = fresh();
    }
    if selection.of != of {
        (selection.of, selection.tracked, selection.armed) = (of, Tracked::new(shown), false);
    } else if selection.tracked.follow(&shown) {
        selection.armed = false;
    }
    selection.tracked.clone()
}

/// Changes with whatever an edit of the whole gradient would land on: the document, the selection or the box in front. The
/// salt of the ramp and the buttons, which the gradient's own changes leave the focus.
pub(crate) fn target_id(app: &DesignApp) -> egui::Id {
    egui::Id::unique(("gradient-target", app.ui.gradient_stop.target_id))
}

/// Ends a pass of the panel over `tracked`, whose controls were shown for `marker`: stores what they ask for in one edit,
/// then selects.
pub(crate) fn end_pass(app: &mut DesignApp, target: &Target, tracked: &Tracked, marker: RampSel, edits: StopEdits) {
    let ended = tracked.end_pass(marker, edits);
    if ended.refused {
        let refusal = tr(&app.ui.language, NEEDS_TWO_STOPS).to_owned();
        app.status_announced(refusal);
    }
    if !ended.edited && ended.select.is_none() {
        return;
    }
    if !ended.edited || target.store_stops(app, &ended.tracked).is_ok() {
        app.ui.gradient_stop.marker = ended.marker;
        if let Some(arm) = ended.arm {
            set_armed(app, arm);
        }
    } else if let Some(clicked) = ended.select.and_then(|mark| tracked.place(mark)) {
        select(app, clicked);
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
    let target = Target::of(app).ok();
    track(app, target.as_ref());
    app.ui.gradient_stop.marker = marker;
    set_armed(app, matches!(marker, RampSel::Stop(_)));
}

/// Arms the selected stop, if it is one of a gradient, or disarms it.
fn set_armed(app: &mut DesignApp, armed: bool) {
    let selection = &mut app.ui.gradient_stop;
    selection.armed = armed && matches!(selection.of, Some((_, true)));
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
    app.ui.gradient_stop.armed = false;
}

/// The armed stop's index and what it is a stop of. None once the gradient is not the one the stop was armed on.
pub fn armed(app: &DesignApp) -> Option<(usize, Target)> {
    let selection = &app.ui.gradient_stop;
    if !selection.armed {
        return None;
    }
    let target = Target::of(app).ok().filter(|t| selection.of.as_ref().is_some_and(|(key, _)| *key == t.key))?;
    let gradient = target.gradient.as_ref().filter(|g| *g == selection.tracked.gradient())?;
    let RampSel::Stop(i) = selection.marker.on(gradient.stops.len()) else { return None };
    Some((i, target))
}

/// Once a frame: disarms the stop when the selection, the box in front or the gradient is no longer the one it was armed
/// on, so that going back to it doesn't arm the stop again.
pub fn sync(app: &mut DesignApp) {
    if app.ui.gradient_stop.armed && armed(app).is_none() {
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
    let target = Target::of(app).map_err(|why| say(why.text()))?;
    if target.gradient.is_none() {
        return Err(say(SELECT_GRADIENT));
    }
    color_stop(app, &target, StopPaint { color, swatch: Some(name.to_owned()) })
}

/// Gives the selected stop of `target`, or the one before the selected midpoint, `paint`.
pub(crate) fn color_stop(app: &mut DesignApp, target: &Target, paint: StopPaint) -> Result<Value, String> {
    let tracked = track(app, Some(target));
    let i = app.ui.gradient_stop.marker.on(tracked.len()).stop();
    target.store_stops(app, &tracked.painted(i, paint))
}
