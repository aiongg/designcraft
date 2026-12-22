//! The gradient ramp: the suite's gradient editor over a [`Tracked`] gradient. It changes no document: a host shows
//! [`GradientRamp`] and gives what [`RampOutput`] reports to [`Tracked::end_pass`].

use std::cell::RefCell;
use std::sync::Arc;

use craft_behavior::{EditEvent, Mixed, NumberCodec};
use craft_color_ui::ui::gradient::{GradientEditor, GradientStops, StopDrop, StopRef, StopRow};
use craft_theme::Srgba;
use craft_ui_widgets::contract::{Bind, Props as _, Show as _, ShowContainer as _, clicked};
use craft_ui_widgets::layout_components::Stack;
use craft_ui_widgets::runtime::env::{Env, UnitKind};
use craft_ui_widgets::runtime::{focus, measure};
use craft_ui_widgets::text::NumberField;
use designcraft_color::Gradient;
use designcraft_doc::{Document, Intent};
use egui::Ui;

use super::color_drag::ColorDrag;
use super::gradient_edit::{LEAST_STOPS, Mark, Tracked, fresh, stop_rules};
use crate::color_entry::srgba;
use crate::gradient_stop::RampSel;

fn marker_ref(marker: RampSel) -> StopRef {
    match marker {
        RampSel::Stop(i) => StopRef::Color(i),
        RampSel::Mid(i) => StopRef::Midpoint(StopRow::Color, i),
    }
}

fn marker_of(at: StopRef) -> Option<RampSel> {
    match at {
        StopRef::Color(i) => Some(RampSel::Stop(i)),
        StopRef::Midpoint(StopRow::Color, i) => Some(RampSel::Mid(i)),
        _ => None,
    }
}

/// The marker `at` of `stops` as the editor shows them, which in a drag are not yet the gradient's.
fn tagged(at: RampSel, stops: &GradientStops) -> Option<Mark> {
    let id = stops.color.get(at.stop())?.tag;
    Some(if matches!(at, RampSel::Mid(_)) { Mark::Mid(id) } else { Mark::Stop(id) })
}

/// Colours the ramp as the canvas of `doc` draws `original` with the stops the editor shows.
fn canvas_sampler(original: Tracked, doc: Arc<Document>) -> impl Fn(&GradientStops, f32) -> Srgba {
    // The editor asks for every column of the ramp with the same stops.
    let last: RefCell<Option<(GradientStops, Gradient)>> = RefCell::new(None);
    move |stops, at| {
        let mut last = last.borrow_mut();
        let kept = last.take().filter(|(of, _)| of == stops);
        let (_, shown) = last.insert(kept.unwrap_or_else(|| {
            let shown = original.after_editor(stops, prints(&doc));
            (stops.clone(), doc.blended_gradient(shown.gradient()).into_owned())
        }));
        let (color, opacity) = shown.sample(at);
        srgba(&color).with_alpha(opacity)
    }
}

/// Whether `doc` is a print document, where a new stop beside a Lab one takes inks.
pub(crate) fn prints(doc: &Document) -> bool {
    doc.settings.intent == Intent::Print
}

/// A press on the ramp and the drag it became. The editor knows its markers by their place, and a value typed before the
/// press can move them between the press and the drag.
#[derive(Clone, Debug, Default)]
struct Gesture {
    /// Part of the editor's id: with another number a press or drag in progress ends without applying.
    round: u64,
    pressed: Option<Mark>,
    /// The gradient the drag began on.
    drag: Option<Tracked>,
}

impl Gesture {
    /// Ends the press or drag in progress.
    fn ended() -> Self {
        Gesture { round: fresh(), ..Gesture::default() }
    }
}

/// The ramp with its stops and midpoints: `GradientRamp { .. }.show(ui)`.
pub(crate) struct GradientRamp<'a> {
    pub(crate) label: String,
    pub(crate) tracked: &'a Tracked,
    pub(crate) selected: RampSel,
    /// The document the gradient is of, whose canvas the ramp matches.
    pub(crate) doc: &'a Arc<Document>,
    pub(crate) enabled: bool,
    /// Tells this ramp from another's, and one document's from another's.
    pub(crate) id: egui::Id,
}

/// Where something was dropped on the ramp.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Dropped {
    /// On the stop with this mark.
    On(Mark),
    /// At a location (0 to 1) away from the stops.
    At(f32),
}

/// What the user did on the ramp.
#[derive(Debug, Default)]
pub(crate) struct RampOutput {
    /// An edit that is complete: the gradient it began on, and that gradient after it.
    pub(crate) edited: Option<(Tracked, Tracked)>,
    /// The marker selected or clicked.
    pub(crate) selected: Option<Mark>,
    /// What was dropped on the ramp, and where. The editor puts a drop on a midpoint at the ramp under it.
    pub(crate) dropped: Option<(Dropped, ColorDrag)>,
    /// A double click, Enter or Space on a stop asks for its colour.
    pub(crate) color_requested: bool,
    /// Delete was pressed on one of the last two stops.
    pub(crate) refused: bool,
}

impl GradientRamp<'_> {
    pub(crate) fn show(self, ui: &mut Ui) -> RampOutput {
        let Self { label, tracked, selected, doc, enabled, id } = self;
        let selected = selected.on(tracked.len());
        let key = id.with("gradient-ramp-gesture");
        let mut gesture: Gesture = ui.data(|d| d.get_temp(key)).unwrap_or_default();
        if gesture.drag.as_ref().is_some_and(|began| began.epoch() != tracked.epoch()) {
            gesture = Gesture::ended();
        }
        let (given, sampler) = (tracked.to_editor(), canvas_sampler(tracked.clone(), doc.clone()));
        let erase = ui.input(|i| i.modifiers.is_none() && (i.key_pressed(egui::Key::Delete) || i.key_pressed(egui::Key::Backspace)));
        let body = Stack::new().id_salt((id, gesture.round)).fill_width().show(ui, |ui, _| {
            let mut marker = Some(marker_ref(selected));
            GradientEditor::new(label.clone(), Bind::given(given.clone()))
                .rules(stop_rules())
                .sampler(&sampler)
                .fields(false)
                .enabled(enabled)
                .shared_selection(Bind::bound(&mut marker))
                // Every colour drag, so that the host can say why it takes none of some.
                .drop_target_where::<ColorDrag>(|_| true)
                .show(ui)
        });
        // A pass that measures takes no input.
        let Some(out) = body.inner.filter(|_| !ui.is_sizing_pass() && !measure::active(ui.ctx())) else { return RampOutput::default() };
        let events = &out.edit.events;
        let began_on = match events.ended() {
            Some(EditEvent::Commit { .. }) => gesture.drag.take(),
            _ => Some(tracked.clone()),
        };
        let edited = events.committed().zip(began_on).map(|(stops, from)| {
            let to = from.after_editor(stops, prints(doc));
            (from, to)
        });
        let proposed = out.edit.shown.as_ref().and_then(Mixed::same);
        let mark = out.selected.and_then(marker_of).and_then(|at| match (&edited, proposed) {
            (Some((_, to)), _) => to.mark(at),
            (None, Some(stops)) => tagged(at, stops),
            (None, None) => tracked.mark(at),
        });
        if ui.input(|i| i.pointer.any_pressed()) {
            gesture.pressed = mark;
        }
        if events.began() {
            let dragged = mark.or_else(|| tracked.missing(proposed?));
            if gesture.pressed.is_some_and(|pressed| Some(pressed) != dragged) {
                ui.data_mut(|d| d.insert_temp(key, Gesture::ended()));
                return RampOutput::default();
            }
            gesture.drag = Some(tracked.clone());
        }
        if events.cancel_reason().is_some() {
            gesture.drag = None;
        }
        ui.data_mut(|d| d.insert_temp(key, gesture));

        let edited = edited.filter(|(from, to)| from.gradient() != to.gradient());
        let response = &out.edit.response;
        let refused =
            erase && edited.is_none() && tracked.len() <= LEAST_STOPS && matches!(selected, RampSel::Stop(_)) && focus::has(ui.ctx(), response.id);
        let dropped = out.dropped.and_then(|(at, drag)| {
            let at = match at {
                StopDrop::OnStop(i) => Dropped::On(tracked.mark(RampSel::Stop(i))?),
                StopDrop::At(at) => Dropped::At(at),
                _ => return None,
            };
            Some((at, drag))
        });
        RampOutput {
            // The editor reports no click on the marker already selected, which arms its stop again.
            selected: mark.filter(|mark| Some(*mark) != tracked.mark(selected) || edited.is_some() || clicked(response)),
            edited,
            dropped,
            color_requested: out.color_requested.is_some(),
            refused,
        }
    }
}

/// A percent field named `label` over a share of 1, empty for `None`; the share committed. `salt` changes with what the field
/// edits, so that text being typed ends without applying when that does.
pub(crate) fn share_field(ui: &mut Ui, label: String, salt: egui::Id, share: Option<f32>, enabled: bool) -> Option<f32> {
    let codec = NumberCodec::new(Env::of(ui).units().reader(Some(UnitKind::Percent)), 3);
    let percent = NumberField::new(label, Bind::given(share.map(|v| f64::from(v) * 100.0)))
        .id_salt(salt)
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

#[cfg(test)]
mod tests {
    use designcraft_color::swatch::{ColorType, Swatch, SwatchValue};
    use designcraft_color::{Color, GradientKind, GradientStop};
    use designcraft_doc::build::NewDocument;

    use super::*;

    /// The ramp of a print document shows a stop on a Lab spot, or on a tint of it, as a solid in that swatch looks, and one
    /// on a process swatch with the same values as ink; what it shows is what the canvas paints. A stop added beside
    /// either is ink.
    #[test]
    fn the_ramp_shows_lab_spot_stops_as_their_solids() {
        let _settings = designcraft_engine::colormgmt::lock_settings();
        let vivid = Color::lab(60.0, 90.0, 70.0);
        let mut doc = Document::new(&NewDocument::default());
        let spot = SwatchValue::Color { color: vivid, color_type: ColorType::Spot };
        doc.swatches.push(Swatch { value: spot, ..Swatch::color("Vivid", vivid) });
        doc.swatches.push(Swatch { value: SwatchValue::Tint { base: "Vivid".into(), tint: 0.5 }, ..Swatch::color("Vivid 50%", vivid) });
        doc.swatches.push(Swatch::color("Process", vivid));
        let doc = Arc::new(doc);
        for (swatch, solid) in [("Vivid", true), ("Vivid 50%", true), ("Process", false)] {
            let color = doc.resolve_color(swatch, 1.0).unwrap();
            let stops = vec![
                GradientStop { swatch: Some(swatch.into()), ..GradientStop::new(0.0, color) },
                GradientStop::new(1.0, Color::cmyk(0.0, 0.0, 1.0, 0.0)),
            ];
            let tracked = Tracked::new(Gradient { kind: GradientKind::Linear, stops });
            let ramp = canvas_sampler(tracked.clone(), doc.clone());
            let given = tracked.to_editor();
            assert_eq!(ramp(&given, 0.0) == srgba(&color), solid, "{swatch}");
            let canvas = doc.blended_gradient(tracked.gradient()).into_owned();
            for at in [0.0, 0.3, 0.7, 1.0] {
                assert_eq!(ramp(&given, at), srgba(&canvas.sample(at).0), "{swatch} at {at}");
            }
            let (added, i) = tracked.add(0.5, prints(&doc)).unwrap();
            let new = &added.gradient().stops[i];
            assert!(matches!(new.color, Color::Cmyk { .. }) && new.swatch.is_none(), "{swatch}: {new:?}");
        }
    }
}
