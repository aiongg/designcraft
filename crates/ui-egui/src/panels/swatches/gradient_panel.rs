//! The Gradient panel: the gradient of the fill or stroke in front, its fields, the ramp and the colour of the stop
//! selected on it.

use std::sync::Arc;

use craft_ui_widgets::buttons::IconButton;
use craft_ui_widgets::contract::{Bind, Entry, PopupKind, Props as _, RowAlign, Show as _, ShowContainer as _, Trigger};
use craft_ui_widgets::display::{Divider, Shade, Text};
use craft_ui_widgets::layout_components::Row;
use craft_ui_widgets::menu::{Menu, MenuItem};
use craft_ui_widgets::pickers::Select;
use craft_ui_widgets::primitives::IconSpec;
use craft_ui_widgets::runtime::env::UnitKind;
use craft_ui_widgets::text::NumberField;
use designcraft_color::GradientKind;
use designcraft_color::swatch::{apply_tint, stop_color};
use designcraft_doc::{Document, Intent};
use egui::Ui;
use serde_json::{Value, json};

use crate::DesignApp;
use crate::gradient_stop::{self, NoTarget, RampSel, Target, gradient_json, kind_id, stops_json};
use crate::i18n::{tr, tr_context};
use crate::widgets::color_drag::{ColorDrag, DragPaint, refuse_closed, shown_angle};
use crate::widgets::fill_stroke::{FillStrokeProxy, GradientFillBox, ProxyAction};
use crate::widgets::gradient_edit::{Mark, NEEDS_TWO_STOPS, StopEdits, Tracked};
use crate::widgets::gradient_ramp::{Dropped, GradientRamp, share_field};
use crate::widgets::stop_color::{StopColor, StopColorOutput, StopPaint, named};

/// What the panel shows in a pass, and what its controls edit.
struct Shown {
    lang: String,
    doc: Arc<Document>,
    target: Result<Target, NoTarget>,
    /// The target's gradient; white to black while it has none, which the first edit gives it.
    tracked: Tracked,
    marker: RampSel,
    /// The salt of a control over the whole gradient, and of the ramp.
    target_id: egui::Id,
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
    Kind(GradientKind),
    /// In degrees.
    Angle(f64),
    Reverse,
    /// The gradient of the text spans the characters selected (`selection`) or their frame (`frame`).
    Fit(&'static str),
}

const NO_CELL_TEXT: &str = "A gradient can't be positioned on text in table cells or footnotes.";

impl Shown {
    fn of(app: &mut DesignApp) -> Option<Self> {
        app.session.active()?;
        let target = Target::of(app);
        let tracked = gradient_stop::track(app, target.as_ref().ok());
        let st = app.session.active()?;
        let shown = target.as_ref().ok().filter(|t| t.gradient.is_some());
        let drag = shown.map(|t| ColorDrag::of((st.uid, st.identity_epoch), &st.doc, &t.paint.swatch, t.paint.tint, shown_angle(&t.paint)));
        let marker = app.ui.gradient_stop.marker.on(tracked.len());
        let target_id = gradient_stop::target_id(app);
        Some(Shown { lang: app.ui.language.clone(), doc: st.doc.clone(), target, tracked, marker, target_id, drag })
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

    /// The salt of a field over the whole gradient: a value typed or dragged there ends without applying once the gradient
    /// is changed elsewhere.
    fn gradient_id(&self) -> egui::Id {
        self.target_id.with(self.tracked.epoch())
    }

    /// The selected marker, by its stop.
    fn mark(&self) -> Option<Mark> {
        self.tracked.mark(self.marker)
    }

    /// The listed swatch the target takes its gradient from.
    fn named_swatch(&self) -> Option<&str> {
        let name = &self.on_gradient()?.paint.swatch;
        self.doc.swatch(name).filter(|w| !w.hidden).map(|w| w.name.as_str())
    }
}

/// The Gradient panel. Its edits change the gradient of every selected object, of the selected cells or of the text, and leave
/// a swatch they name as it is. While the target has no gradient the ramp shows white to black, and using it gives the
/// target one.
///
/// A value being typed or dragged reaches the stop it began on or ends without applying: the controls are salted with the
/// stop's [`Mark`], and what they report is applied to it once all are shown ([`gradient_stop::end_pass`]).
pub fn gradient_panel(app: &mut DesignApp, ui: &mut Ui) {
    let Some(shown) = Shown::of(app) else { return };
    let options = app.ui.gradient_panel_options;
    let proxy = options.then(|| FillStrokeProxy::new(app, egui::Id::unique("gradient-panel-proxy")));
    let (boxes, act) = head(ui, &shown, proxy.as_ref());
    if let Some(why) = shown.target.as_ref().err().filter(|why| why.reason().is_some()) {
        Text::new(shown.say(why.text())).shade(Shade::Muted).show(ui);
    }
    let mut edits = StopEdits::default();
    let act = act.or(if options { type_row(ui, &shown) } else { None });
    if options {
        place_row(ui, &shown, &mut edits);
    }
    ui.add_space(6.0);
    let ramp = GradientRamp {
        label: shown.name("Gradient ramp"),
        tracked: &shown.tracked,
        selected: shown.marker,
        inks: shown.doc.settings.intent == Intent::Print,
        enabled: shown.enabled(),
        id: shown.target_id,
    }
    .show(ui);
    let color = stop_color_controls(app, ui, &shown, ramp.color_requested);
    if shown.named_swatch().is_some() {
        let note = "Edits here change what is selected only. To change every use, double-click the swatch.";
        Text::new(shown.say(note)).shade(Shade::Muted).show(ui);
    }
    if let Some(news) = color.announce {
        app.ui.status_announce = Some(news);
    }
    (edits.paint, edits.ramp, edits.select) = (color.paint, ramp.edited, ramp.selected);
    if let Ok(target) = &shown.target {
        gradient_stop::end_pass(app, target, &shown.tracked, shown.marker, edits);
        if ramp.refused {
            app.status_announced(shown.say(NEEDS_TWO_STOPS));
        }
        if let Some((at, drag)) = &ramp.dropped {
            drop_on(app, &shown, *at, drag);
        }
    }
    // A command that ran may have written its own line.
    if let Some(status) = color.status {
        app.status(status);
    }
    if let Some(act) = act {
        run(app, &shown, act);
    }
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
    let gradient = shown.doc.blended_gradient(shown.tracked.gradient());
    let fill = GradientFillBox::new(shown.name("Gradient Fill"), gradient.into_owned(), shown.drag.clone())
        .tooltip(shown.say("Gradient Fill"))
        .id_salt(("gradient-panel-fill", shown.target_id))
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
            .id_salt(("grad_reverse", shown.target_id))
            .label(shown.name("Reverse the gradient"))
            .tooltip(shown.say("Reverse the gradient"))
            .enabled(enabled)
            .show(ui)
            .clicked()
    });
    row.inner.unwrap_or_default().then_some(Act::Reverse)
}

/// The panel menu: Show Options, Add to Swatches for a gradient that isn't listed, and where a gradient lies on text.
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
        Divider::horizontal().show(ui);
        let characters = shown.on_gradient().and_then(|t| t.text).filter(|on| on.characters);
        for (label, fit, possible) in [
            ("Fit Gradient to Selected Text", "selection", characters.is_some_and(|on| !on.in_cell)),
            ("Fit Gradient to Frame", "frame", characters.is_some()),
        ] {
            let mut item = MenuItem::new(shown.say(label)).id_salt(fit).enabled(possible);
            if !possible {
                item = item.disabled_reason(shown.say(if characters.is_some() { NO_CELL_TEXT } else { "Select text that has a gradient." }));
            }
            if item.show(ui).ran {
                ran = Some(Act::Fit(fit));
            }
        }
        ran
    });
    menu.inner.flatten()
}

/// Type and Angle. A disabled row dims its labels with its controls.
fn type_row(ui: &mut Ui, shown: &Shown) -> Option<Act> {
    let gradient = shown.on_gradient();
    let entries = [Entry::new("linear", shown.say("Linear")), Entry::new("radial", shown.say("Radial"))];
    let row = Row::new().id_salt("gradient-type").fill_width().enabled(shown.enabled()).show(ui, |ui, _| {
        Text::new(shown.say("Type:")).show(ui);
        // Blank without a gradient and where the types differ: a value that names no entry shows nothing.
        let held = gradient.filter(|t| t.one_kind).map_or("", |_| kind_id(shown.tracked.gradient().kind));
        let kind = Select::new(named(tr_context(&shown.lang, "Type", "kind"), shown.why()), Bind::given(held), &entries)
            .id_salt(("grad_type", shown.gradient_id()))
            .enabled(shown.enabled())
            .show(ui)
            .events
            .committed()
            .copied();
        Text::new(shown.say("Angle:")).show(ui);
        let angle = gradient.map(|t| shown_angle(&t.paint).unwrap_or(0.0));
        let angled = NumberField::new(shown.name("Angle"), Bind::given(angle))
            .id_salt(("grad_angle", shown.gradient_id()))
            .unit_kind(UnitKind::Degrees)
            .enabled(gradient.is_some_and(|t| !t.text.is_some_and(|on| on.in_cell)) && shown.tracked.gradient().kind != GradientKind::Radial)
            .show(ui)
            .edit
            .events
            .committed()
            .copied()
            .flatten()
            .filter(|v| v.is_finite());
        let kind = kind.map(|kind| if kind == "radial" { GradientKind::Radial } else { GradientKind::Linear });
        kind.map(Act::Kind).or(angled.map(Act::Angle))
    });
    row.inner.flatten()
}

/// Location, which for a midpoint is its place between its stops, Opacity and Delete Stop.
fn place_row(ui: &mut Ui, shown: &Shown, edits: &mut StopEdits) {
    let on_gradient = shown.on_gradient().is_some();
    let at = shown.tracked.gradient().stops.get(shown.marker.stop()).filter(|_| on_gradient);
    let (stop, location) = match shown.marker {
        RampSel::Stop(_) => (at, at.map(|s| s.offset)),
        RampSel::Mid(_) => (None, at.map(|s| s.midpoint)),
    };
    Row::new().id_salt("gradient-location").fill_width().enabled(shown.enabled()).show(ui, |ui, _| {
        let salt = |name: &str| shown.target_id.with((name, shown.mark()));
        Text::new(shown.say("Location:")).show(ui);
        edits.location = share_field(ui, shown.name("Location"), salt("location"), location, shown.enabled());
        Text::new(shown.say("Opacity:")).show(ui);
        edits.opacity = share_field(ui, shown.name("Opacity"), salt("opacity"), stop.map(|s| s.opacity), stop.is_some());
        edits.remove = IconButton::new(IconSpec::svg(crate::icons::id("trash")))
            .id_salt(salt("gradient-delete-stop"))
            .label(shown.name("Delete Stop"))
            .tooltip(shown.say("Delete Stop"))
            .enabled(stop.is_some())
            .show(ui)
            .clicked();
    });
}

/// The Stop Color controls for the selected stop, or the one before the selected midpoint.
fn stop_color_controls(app: &mut DesignApp, ui: &mut Ui, shown: &Shown, focus: bool) -> StopColorOutput {
    let Some(stop) = shown.tracked.gradient().stops.get(shown.marker.stop()) else { return StopColorOutput::default() };
    StopColor {
        stop,
        doc: &shown.doc,
        tandem: app.ui.color_sliders_tandem,
        state: &mut app.ui.gradient_stop.color,
        target: shown.target_id.with(shown.tracked.mark(RampSel::Stop(shown.marker.stop()))),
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
        (Act::Apply, Ok(_)) => apply(app),
        (Act::Kind(kind), Ok(_)) => {
            edit(app, json!({ "kind": kind_id(kind) }), |g| g.with_kind(kind));
        }
        (Act::Angle(angle), Ok(_)) => {
            edit(app, json!({ "angle": angle }), |g| g);
        }
        (Act::Fit(fit), Ok(target)) => {
            let done = app.run("type.gradient", json!({ "fit": fit, "target": if target.is_stroke() { "stroke" } else { "fill" } }));
            if let Err(why) = done {
                app.status_announced(tr(&shown.lang, &why).to_owned());
            }
        }
        (Act::Reverse, Ok(_)) => {
            if edit(app, json!({ "reverse": true }), Tracked::reversed) {
                let stops = Target::of(app).ok().and_then(|t| t.gradient).map_or(0, |g| g.stops.len());
                let marker = app.ui.gradient_stop.marker.reversed(stops);
                gradient_stop::follow(app, marker);
            }
        }
    }
}

/// Runs `object.gradient` with `params`, which make `after` of the gradient, as the stop edits of the pass have left it.
/// Whether it ran.
fn edit(app: &mut DesignApp, params: Value, after: impl FnOnce(Tracked) -> Tracked) -> bool {
    let Ok(target) = Target::of(app) else { return false };
    let tracked = gradient_stop::track(app, Some(&target));
    target.store(app, params, &after(tracked)).is_ok()
}

/// Gives everything edited the gradient shown, where it hasn't got it.
fn apply(app: &mut DesignApp) {
    let Ok(target) = Target::of(app) else { return };
    let params = match (&target.gradient, target.one_gradient) {
        (Some(_), true) => return,
        (None, true) => json!({}),
        (_, false) => gradient_json(gradient_stop::track(app, Some(&target)).gradient()),
    };
    edit(app, params, |g| g);
}

/// The paint dropped on the ramp colours the stop it is dropped on; elsewhere it is a new stop there.
fn drop_on(app: &mut DesignApp, shown: &Shown, at: Dropped, drag: &ColorDrag) {
    if refuse_closed(app, drag) {
        return;
    }
    let Some(paint) = drag.source_doc(app).and_then(|doc| stop_paint(doc, drag)) else {
        app.status_announced(shown.say("A stop takes a colour"));
        return;
    };
    let Ok(target) = Target::of(app) else { return };
    let tracked = gradient_stop::track(app, Some(&target));
    let placed = match at {
        Dropped::On(mark) => tracked.place(mark).map(|marker| (tracked, marker.stop())),
        Dropped::At(at) => tracked.add(at, shown.doc.settings.intent == Intent::Print).map(|(added, i)| (added.with_opacity(i, 1.0), i)),
    };
    let Some((after, i)) = placed else { return };
    // A swatch of another document is brought in with the stop.
    let from = drag.from_other(app).filter(|_| paint.swatch.is_some());
    let after = after.painted(i, paint);
    let mut stops = stops_json(&after.gradient().stops);
    if let (Some((uid, epoch)), Some(stop)) = (from, stops.get_mut(i)) {
        stop["from"] = json!([uid, epoch]);
    }
    if target.store(app, json!({ "stops": stops }), &after).is_ok() {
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
