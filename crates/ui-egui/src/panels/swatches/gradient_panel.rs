//! The Gradient panel: the gradient of the fill or stroke in front, its fields, the ramp and the colour of the stop
//! selected on it.

use std::cmp::Ordering;
use std::sync::Arc;

use craft_behavior::NumberCodec;
use craft_color_ui::ui::gradient::StopDrop;
use craft_ui_widgets::buttons::IconButton;
use craft_ui_widgets::contract::{Bind, Entry, PopupKind, Props as _, RowAlign, Show as _, ShowContainer as _, Trigger};
use craft_ui_widgets::display::{Divider, Shade, Text};
use craft_ui_widgets::layout_components::Row;
use craft_ui_widgets::menu::{Menu, MenuItem};
use craft_ui_widgets::pickers::Select;
use craft_ui_widgets::primitives::IconSpec;
use craft_ui_widgets::runtime::env::{Env, UnitKind};
use craft_ui_widgets::text::NumberField;
use designcraft_color::swatch::{apply_tint, stop_color};
use designcraft_color::{Gradient, GradientKind};
use designcraft_doc::{Document, Intent};
use egui::Ui;
use serde_json::{Value, json};

use crate::DesignApp;
use crate::gradient_stop::{self, NoTarget, RampSel, Target, stops_json};
use crate::i18n::{tr, tr_context};
use crate::widgets::color_drag::{ColorDrag, DragPaint, refuse_closed, shown_angle};
use crate::widgets::fill_stroke::{FillStrokeProxy, GradientFillBox, ProxyAction};
use crate::widgets::gradient_ramp::{GradientRamp, NEEDS_TWO_STOPS, RampOutput, add_stop, place_marker, remove_stop};
use crate::widgets::stop_color::{StopColor, StopColorOutput, StopPaint, named};

/// What the panel shows in a pass, and what its controls edit.
struct Shown {
    lang: String,
    doc: Arc<Document>,
    target: Result<Target, NoTarget>,
    /// The target's gradient; white to black while it has none, which the first edit gives it.
    gradient: Gradient,
    marker: RampSel,
    /// The target's gradient, to drag.
    drag: Option<ColorDrag>,
}

/// What the user asked of the panel.
enum Act {
    Run(&'static str, Value),
    /// The unnamed gradient becomes a swatch.
    Add,
    /// The target takes the gradient shown.
    Apply,
    /// `object.gradient` with these parameters.
    Edit(Value),
    Reverse,
    DeleteStop,
    /// New stops, and where the selected marker is among them.
    Stops(Gradient, RampSel),
}

impl Shown {
    fn of(app: &DesignApp) -> Option<Self> {
        let st = app.session.active()?;
        let target = Target::of(app);
        let shown = target.as_ref().ok().filter(|t| t.gradient.is_some());
        let drag = shown.map(|t| ColorDrag::of((st.uid, st.identity_epoch), &st.doc, &t.paint.swatch, t.paint.tint, shown_angle(&t.paint)));
        let gradient = shown.and_then(|t| t.gradient.clone()).unwrap_or_default();
        let marker = app.ui.gradient_stop.marker.on(gradient.stops.len());
        Some(Shown { lang: app.ui.language.clone(), doc: st.doc.clone(), target, gradient, marker, drag })
    }

    /// The target, while it has a gradient.
    fn on_gradient(&self) -> Option<&Target> {
        self.target.as_ref().ok().filter(|t| t.gradient.is_some())
    }

    fn enabled(&self) -> bool {
        self.target.is_ok()
    }

    /// `text`, a translation key, in the interface language.
    fn say(&self, text: &'static str) -> String {
        tr(&self.lang, text).to_owned()
    }

    /// Why the controls are disabled, in the words their accessible names add.
    fn why(&self) -> Option<&str> {
        Some(tr(&self.lang, self.target.as_ref().err()?.reason()?))
    }

    /// The accessible name of the control labelled `label`, a translation key.
    fn name(&self, label: &'static str) -> String {
        named(tr(&self.lang, label), self.why())
    }

    /// The salt of a control over the whole gradient, and of the ramp.
    fn paint_id(&self) -> egui::Id {
        self.target.as_ref().map_or_else(|_| egui::Id::unique("no-gradient-target"), Target::paint_id)
    }

    /// The salt of a control over the selected marker.
    fn marker_id(&self) -> egui::Id {
        self.target.as_ref().map_or_else(|_| egui::Id::unique("no-gradient-target"), |t| t.id(self.marker))
    }

    /// The listed swatch the target takes its gradient from.
    fn named_swatch(&self) -> Option<&str> {
        let name = &self.on_gradient()?.paint.swatch;
        self.doc.swatch(name).filter(|w| !w.hidden).map(|w| w.name.as_str())
    }
}

/// The Gradient panel. Its edits change the gradient of every selected object, or of the selected cells, and leave a
/// swatch they name as it is. While the target has no gradient the ramp shows white to black, and using it gives the
/// target one.
///
/// A value being typed or dragged ends without applying once it would land on something else: the controls are salted
/// with what they edit ([`Target::id`]).
pub fn gradient_panel(app: &mut DesignApp, ui: &mut Ui) {
    let Some(shown) = Shown::of(app) else { return };
    let options = app.ui.gradient_panel_options;
    let proxy = options.then(|| FillStrokeProxy::new(app, egui::Id::unique("gradient-panel-proxy")));
    let (boxes, act) = head(ui, &shown, proxy.as_ref());
    if let Some(why) = shown.target.as_ref().err().filter(|why| why.reason().is_some()) {
        Text::new(shown.say(why.text())).shade(Shade::Muted).show(ui);
    }
    let fields = if options { [type_row(ui, &shown), place_row(ui, &shown)] } else { [None, None] };
    ui.add_space(6.0);
    let ramp = GradientRamp {
        label: shown.name("Gradient ramp"),
        gradient: &shown.gradient,
        selected: shown.marker,
        inks: shown.doc.settings.intent == Intent::Print,
        enabled: shown.enabled(),
        id: shown.paint_id(),
    }
    .show(ui);
    let color = stop_color_controls(app, ui, &shown, ramp.color_requested);
    if shown.named_swatch().is_some() {
        let note = "Edits change this object only. To change every use, double-click the swatch.";
        Text::new(shown.say(note)).shade(Shade::Muted).show(ui);
    }
    if let Some(act) = fields.into_iter().fold(act, Option::or) {
        run(app, &shown, act);
    }
    take_ramp(app, &shown, ramp);
    take_color(app, &shown, color);
    // Last: the edits above are for the box that was in front.
    boxes.run(app);
}

/// The top row: the Fill and Stroke boxes (`proxy`) and the Gradient Fill box, Reverse, and the panel menu.
fn head(ui: &mut Ui, shown: &Shown, proxy: Option<&FillStrokeProxy>) -> (ProxyAction, Option<Act>) {
    let row = Row::new().id_salt("gradient-panel-top").fill_width().align(RowAlign::SpaceBetween).show(ui, |ui, _| {
        let paint = Row::new().id_salt("gradient-panel-paint").show(ui, |ui, _| {
            let boxes = proxy.map(|proxy| proxy.show(ui)).unwrap_or_default();
            let applied = fill_box(shown).show(ui).apply.then_some(Act::Apply);
            let reversed = reverse(ui, shown);
            (boxes, applied.or(reversed))
        });
        let menu = panel_menu(ui, shown, proxy.is_some());
        let (boxes, act) = paint.inner.unwrap_or_default();
        (boxes, act.or(menu))
    });
    row.inner.unwrap_or_default()
}

/// The Gradient Fill box over the gradient the ramp shows, the first object's where several are selected.
fn fill_box(shown: &Shown) -> GradientFillBox {
    let fill = GradientFillBox::new(shown.name("Gradient Fill"), shown.gradient.clone(), shown.drag.clone())
        .tooltip(shown.say("Gradient Fill"))
        .id_salt(("gradient-panel-fill", shown.paint_id()))
        .enabled(shown.enabled());
    match shown.named_swatch() {
        Some(name) => fill.description(name),
        None => fill,
    }
}

fn reverse(ui: &mut Ui, shown: &Shown) -> Option<Act> {
    let enabled = shown.on_gradient().is_some();
    let row = Row::new().id_salt("gradient-reverse").enabled(enabled).show(ui, |ui, _| {
        Text::new(shown.say("Reverse")).show(ui);
        IconButton::new(IconSpec::svg(crate::icons::id("swap")))
            .id_salt(("grad_reverse", shown.paint_id()))
            .label(shown.name("Reverse the gradient"))
            .tooltip(shown.say("Reverse the gradient"))
            .enabled(enabled)
            .show(ui)
            .clicked()
    });
    row.inner.unwrap_or_default().then_some(Act::Reverse)
}

/// The panel menu: Show Options, and Add to Swatches for a gradient that isn't listed.
fn panel_menu(ui: &mut Ui, shown: &Shown, options: bool) -> Option<Act> {
    let name = shown.say("Gradient");
    let opener = IconButton::new(IconSpec::svg(crate::icons::id("menu")))
        .id_salt("gradient-menu-opener")
        .label(name.clone())
        .tooltip(name.clone())
        .popup(PopupKind::Menu)
        .show(ui);
    let unnamed = shown.on_gradient().is_some() && shown.named_swatch().is_none();
    let menu = Menu::new(name).id_salt("gradient-menu").opened_by(&opener, Trigger::Click).show(ui, |ui, _| {
        let mut ran = None;
        if MenuItem::new(shown.say("Show Options")).id_salt("options").check(options).show(ui).ran {
            ran = Some(Act::Run("app.gradientPanelOptions", json!({ "show": !options })));
        }
        Divider::horizontal().show(ui);
        if MenuItem::new(shown.say("Add to Swatches")).id_salt("add-to-swatches").enabled(unnamed).show(ui).ran {
            ran = Some(Act::Add);
        }
        ran
    });
    menu.inner.flatten()
}

fn kind_id(kind: GradientKind) -> &'static str {
    if kind == GradientKind::Radial { "radial" } else { "linear" }
}

/// Type and Angle. A disabled row dims its labels with its controls.
fn type_row(ui: &mut Ui, shown: &Shown) -> Option<Act> {
    let gradient = shown.on_gradient();
    let entries = [Entry::new("linear", shown.say("Linear")), Entry::new("radial", shown.say("Radial"))];
    let row = Row::new().id_salt("gradient-type").fill_width().enabled(shown.enabled()).show(ui, |ui, _| {
        Text::new(shown.say("Type:")).show(ui);
        // Blank without a gradient and where the types differ: a value that names no entry shows nothing.
        let held = gradient.filter(|t| t.one_kind).map_or("", |_| kind_id(shown.gradient.kind));
        let kind = Select::new(named(tr_context(&shown.lang, "Type", "kind"), shown.why()), Bind::given(held), &entries)
            .id_salt(("grad_type", shown.paint_id()))
            .enabled(shown.enabled())
            .show(ui)
            .events
            .committed()
            .copied();
        Text::new(shown.say("Angle:")).show(ui);
        let angle = gradient.map(|t| shown_angle(&t.paint).unwrap_or(0.0));
        let angled = NumberField::new(shown.name("Angle"), Bind::given(angle))
            .id_salt(("grad_angle", shown.paint_id()))
            .unit_kind(UnitKind::Degrees)
            .enabled(gradient.is_some() && shown.gradient.kind != GradientKind::Radial)
            .show(ui)
            .edit
            .events
            .committed()
            .copied()
            .flatten()
            .filter(|v| v.is_finite());
        kind.map(|kind| Act::Edit(json!({ "kind": kind }))).or(angled.map(|v| Act::Edit(json!({ "angle": v }))))
    });
    row.inner.flatten()
}

/// Location, which for a midpoint is its place between its stops, Opacity and Delete Stop.
fn place_row(ui: &mut Ui, shown: &Shown) -> Option<Act> {
    let (g, on_gradient) = (&shown.gradient, shown.on_gradient().is_some());
    let (stop, location) = match shown.marker {
        RampSel::Stop(i) => (g.stops.get(i), g.stops.get(i).map(|s| s.offset)),
        RampSel::Mid(i) => (None, g.stops.get(i).map(|s| s.midpoint)),
    };
    let stop = stop.filter(|_| on_gradient);
    let row = Row::new().id_salt("gradient-location").fill_width().enabled(shown.enabled()).show(ui, |ui, _| {
        Text::new(shown.say("Location:")).show(ui);
        let placed = share_field(ui, shown, "Location", location.filter(|_| on_gradient), shown.enabled())
            .and_then(|share| place_marker(g, shown.marker, share))
            .map(|(g, marker)| Act::Stops(g, marker));
        Text::new(shown.say("Opacity:")).show(ui);
        let faded = share_field(ui, shown, "Opacity", stop.map(|s| s.opacity), stop.is_some()).and_then(|opacity| {
            let mut g = g.clone();
            g.stops.get_mut(shown.marker.stop())?.opacity = opacity;
            Some(Act::Stops(g, shown.marker))
        });
        let deleted = IconButton::new(IconSpec::svg(crate::icons::id("trash")))
            .id_salt(("gradient-delete-stop", shown.marker_id()))
            .label(shown.name("Delete Stop"))
            .tooltip(shown.say("Delete Stop"))
            .enabled(stop.is_some())
            .show(ui)
            .clicked();
        placed.or(faded).or(deleted.then_some(Act::DeleteStop))
    });
    row.inner.flatten()
}

/// A percent field of the selected marker, named `name` (a translation key), over a share of 1; the share committed.
fn share_field(ui: &mut Ui, shown: &Shown, name: &'static str, share: Option<f32>, enabled: bool) -> Option<f32> {
    let codec = NumberCodec::new(Env::of(ui).units().reader(Some(UnitKind::Percent)), 3);
    let percent = NumberField::new(shown.name(name), Bind::given(share.map(|v| f64::from(v) * 100.0)))
        .id_salt(("gradient-share", name, shown.marker_id()))
        .unit_kind(UnitKind::Percent)
        .codec(codec)
        .enabled(enabled)
        .show(ui)
        .edit
        .events
        .committed()
        .copied()
        .flatten();
    percent.filter(|v| v.is_finite()).map(|v| (v.clamp(0.0, 100.0) / 100.0) as f32)
}

/// The Stop Color controls for the selected stop, or the one before the selected midpoint.
fn stop_color_controls(app: &mut DesignApp, ui: &mut Ui, shown: &Shown, focus: bool) -> StopColorOutput {
    let Some(stop) = shown.gradient.stops.get(shown.marker.stop()) else { return StopColorOutput::default() };
    StopColor {
        stop,
        doc: &shown.doc,
        tandem: app.ui.color_sliders_tandem,
        state: &mut app.ui.gradient_stop.color,
        target: shown.marker_id(),
        enabled: shown.enabled(),
        why: shown.why(),
        focus,
        id_salt: "gradient-panel",
        lang: &shown.lang,
    }
    .show(ui)
}

fn run(app: &mut DesignApp, shown: &Shown, act: Act) {
    match (act, &shown.target) {
        (Act::Run(id, params), _) => {
            let _ = app.run(id, params);
        }
        (_, Err(_)) => {}
        (Act::Add, Ok(target)) => {
            super::menu::execute(app, "swatch.new", json!({ "swatch": target.paint.swatch }));
        }
        (Act::Apply, Ok(target)) => apply(app, shown, target),
        (Act::Edit(params), Ok(target)) => {
            let _ = target.edit(app, params);
        }
        (Act::Reverse, Ok(target)) => {
            if target.edit(app, json!({ "reverse": true })).is_ok() {
                gradient_stop::follow(app, shown.marker.reversed(shown.gradient.stops.len()));
            }
        }
        (Act::DeleteStop, Ok(target)) => match remove_stop(&shown.gradient, shown.marker.stop()) {
            Some((g, i)) => set_stops(app, shown, target, &g, RampSel::Stop(i)),
            None => app.status_announced(shown.say(NEEDS_TWO_STOPS)),
        },
        (Act::Stops(g, marker), Ok(target)) => set_stops(app, shown, target, &g, marker),
    }
}

/// Gives everything edited the gradient shown, where it hasn't got it.
fn apply(app: &mut DesignApp, shown: &Shown, target: &Target) {
    let params = match (&target.gradient, target.one_gradient) {
        (Some(_), true) => return,
        (None, true) => json!({}),
        (_, false) => json!({ "kind": kind_id(shown.gradient.kind), "stops": stops_json(&shown.gradient.stops) }),
    };
    let _ = target.edit(app, params);
}

/// Gives the target the stops of `edited`, with `marker` selected. A new stop is selected as one clicked is, which arms
/// it; the stop left selected where one was removed is not the one that was armed.
fn set_stops(app: &mut DesignApp, shown: &Shown, target: &Target, edited: &Gradient, marker: RampSel) {
    if target.set_stops(app, &edited.stops).is_err() {
        return;
    }
    let marker = marker.on(edited.stops.len());
    match edited.stops.len().cmp(&shown.gradient.stops.len()) {
        Ordering::Greater => gradient_stop::select(app, marker),
        Ordering::Equal => gradient_stop::follow(app, marker),
        Ordering::Less => {
            gradient_stop::follow(app, marker);
            gradient_stop::disarm(app);
        }
    }
}

fn take_ramp(app: &mut DesignApp, shown: &Shown, ramp: RampOutput) {
    let Ok(target) = &shown.target else { return };
    if let Some(edited) = &ramp.edited {
        // The editor selects nothing once a stop is dragged off: the stop that takes its place is selected.
        set_stops(app, shown, target, edited, ramp.selected.unwrap_or(shown.marker));
    } else if let Some(marker) = ramp.selected {
        gradient_stop::select(app, marker);
    }
    if ramp.refused {
        app.status_announced(shown.say(NEEDS_TWO_STOPS));
    }
    if let Some((at, drag)) = &ramp.dropped {
        drop_on(app, shown, target, *at, drag);
    }
}

/// The paint dropped on the ramp colours the stop it is dropped on; elsewhere it is a new stop there.
fn drop_on(app: &mut DesignApp, shown: &Shown, target: &Target, at: StopDrop, drag: &ColorDrag) {
    if refuse_closed(app, drag) {
        return;
    }
    let Some(paint) = drag.source_doc(app).and_then(|doc| stop_paint(doc, drag)) else {
        app.status_announced(shown.say("A stop takes a colour"));
        return;
    };
    let placed = match at {
        StopDrop::OnStop(i) => Some((shown.gradient.clone(), i)),
        StopDrop::At(at) => add_stop(&shown.gradient, at),
        _ => None,
    };
    let Some((mut g, i)) = placed else { return };
    let added = g.stops.len() > shown.gradient.stops.len();
    let Some(stop) = g.stops.get_mut(i) else { return };
    if added {
        stop.opacity = 1.0;
    }
    // A swatch of another document is brought in with the stop.
    let from = drag.from_other(app).filter(|_| paint.swatch.is_some());
    paint.give(stop);
    let mut stops = stops_json(&g.stops);
    if let (Some((uid, epoch)), Some(stop)) = (from, stops.get_mut(i)) {
        stop["from"] = json!([uid, epoch]);
    }
    if target.edit(app, json!({ "stops": stops })).is_ok() {
        gradient_stop::select(app, RampSel::Stop(i));
    }
}

/// What a stop takes from `drag`, whose swatches are those of `doc`. A stop has no tint: a tinted swatch becomes the
/// colour it shows.
fn stop_paint(doc: &Document, drag: &ColorDrag) -> Option<StopPaint> {
    match &drag.paint {
        DragPaint::Swatch(name) => {
            let color = stop_color(&doc.swatches, name).ok()?;
            if drag.tint < 1.0 {
                Some(StopPaint { color: doc.resolve_color(name, drag.tint)?, swatch: None })
            } else {
                Some(StopPaint { color, swatch: Some(name.clone()) })
            }
        }
        DragPaint::Colour(color) => Some(StopPaint { color: apply_tint(*color, drag.tint), swatch: None }),
        DragPaint::Gradient { .. } => None,
    }
}

fn take_color(app: &mut DesignApp, shown: &Shown, color: StopColorOutput) {
    if let Some(news) = color.announce {
        app.ui.status_announce = Some(news);
    }
    if let (Some(paint), Ok(target)) = (color.paint, &shown.target) {
        let mut edited = shown.gradient.clone();
        if let Some(stop) = edited.stops.get_mut(shown.marker.stop()) {
            paint.give(stop);
        }
        set_stops(app, shown, target, &edited, shown.marker);
    }
    // Last: a command that ran may have written its own line.
    if let Some(status) = color.status {
        app.status(status);
    }
}
