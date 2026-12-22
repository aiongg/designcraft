//! The gradient ramp: the suite's gradient editor over a [`Gradient`], whose stops keep their own colour model, swatch and
//! opacity. It holds no document state: a host shows [`GradientRamp`] and applies what [`RampOutput`] reports. The editor
//! knows screen colours only, so stops go to it with their place as the tag ([`to_editor`]) and come back by it
//! ([`from_editor`]).

use std::cell::RefCell;

use craft_behavior::{Mixed, NumberCodec};
use craft_color_ui::ui::gradient::{ColorStop, GradientEditor, GradientStops, StopDrop, StopRef, StopRow, StopRows, StopRules, default_sampler, stops};
use craft_theme::Srgba;
use craft_ui_widgets::contract::{Bind, Props as _, Show as _, ShowContainer as _, clicked};
use craft_ui_widgets::layout_components::Stack;
use craft_ui_widgets::runtime::env::{Env, UnitKind};
use craft_ui_widgets::runtime::focus;
use craft_ui_widgets::text::NumberField;
use designcraft_color::gradient::MIDPOINT_RANGE;
use designcraft_color::{Gradient, GradientStop, cms};
use egui::Ui;

use super::color_drag::ColorDrag;
use crate::color_entry::srgba;
use crate::gradient_stop::RampSel;

/// The fewest stops a gradient keeps.
const LEAST_STOPS: usize = 2;

/// What the status line says where a gradient would lose its second-last stop, a translation key.
pub(crate) const NEEDS_TWO_STOPS: &str = "A gradient needs at least two stops";

fn stop_rules() -> StopRules {
    let rules = StopRules::new(StopRows::Combined).midpoint_range(MIDPOINT_RANGE);
    let most = rules.max;
    rules.stops(LEAST_STOPS, most)
}

/// `g` for the editor: each stop as the screen shows it, its opacity as the alpha, tagged with its place from 1.
pub(crate) fn to_editor(g: &Gradient) -> GradientStops {
    let stop = |(s, tag): (&GradientStop, u64)| {
        ColorStop::new(s.offset, srgba(&s.color).with_alpha(s.opacity)).with_midpoint(s.midpoint).with_tag(tag)
    };
    GradientStops::new(g.stops.iter().zip(1..).map(stop).collect())
}

/// The gradient `edited` stands for, edited from `original`: a tagged stop is that stop of `original` at its new location
/// and midpoint, one without a tag is new and takes the colour and opacity `original` has there.
pub(crate) fn from_editor(edited: &GradientStops, original: &Gradient) -> Gradient {
    let stop = |s: &ColorStop| {
        let mut stop = place_of(s).and_then(|i| original.stops.get(i)).cloned().unwrap_or_else(|| {
            let (color, opacity) = original.sample(s.location);
            GradientStop { opacity, ..GradientStop::new(s.location, color) }
        });
        (stop.offset, stop.midpoint) = (s.location, s.midpoint);
        stop
    };
    Gradient { kind: original.kind, stops: edited.color.iter().map(stop).collect() }
}

/// The place in the gradient given to the editor of the stop `s` is, or is a copy of.
fn place_of(s: &ColorStop) -> Option<usize> {
    usize::try_from(s.tag).ok()?.checked_sub(1)
}

/// `g` after one of the editor's rules, and the place of the stop it touched; `None` where the rule refuses.
fn by_rule(g: &Gradient, rule: impl FnOnce(&GradientStops, &StopRules) -> Option<(GradientStops, usize)>) -> Option<(Gradient, usize)> {
    let (edited, at) = rule(&to_editor(g), &stop_rules())?;
    Some((from_editor(&edited, g), at))
}

/// `g` with a stop added at `location` (0 to 1) in the colour and opacity `g` has there, and the new stop's place.
pub(crate) fn add_stop(g: &Gradient, location: f32) -> Option<(Gradient, usize)> {
    by_rule(g, |s, rules| stops::add(s, StopRow::Color, location, &default_sampler(StopRows::Combined), rules))
}

/// `g` without stop `i`, and the place of the stop that follows it; `None` for one of the last two stops.
pub(crate) fn remove_stop(g: &Gradient, i: usize) -> Option<(Gradient, usize)> {
    by_rule(g, |s, rules| stops::remove(s, StopRow::Color, i, rules))
}

/// `g` with `marker` at `share`, as the Location field gives it: a stop at that part of the ramp, where it may pass other
/// stops, a midpoint at that part of the span between its stops. With the marker as it is then.
pub(crate) fn place_marker(g: &Gradient, marker: RampSel, share: f32) -> Option<(Gradient, RampSel)> {
    match marker {
        RampSel::Stop(i) => by_rule(g, |s, rules| stops::move_to(s, StopRow::Color, i, share, rules)).map(|(g, i)| (g, RampSel::Stop(i))),
        RampSel::Mid(i) => by_rule(g, |s, rules| stops::set_midpoint(s, StopRow::Color, i, share, rules)).map(|(g, i)| (g, RampSel::Mid(i))),
    }
}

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

/// The marker `at` of the stops a drag `shown` has reached, as a marker of the gradient the drag began on.
fn before_drag(at: StopRef, shown: &GradientStops) -> Option<RampSel> {
    let place = |i: usize| place_of(shown.color.get(i)?);
    match marker_of(at)? {
        RampSel::Stop(i) => place(i).map(RampSel::Stop),
        RampSel::Mid(i) => place(i).map(RampSel::Mid),
    }
}

/// Colours the ramp as the canvas draws `original` with the stops the editor shows; `inks` blends Lab stops as inks.
fn canvas_sampler(original: Gradient, inks: bool) -> impl Fn(&GradientStops, f32) -> Srgba {
    // The editor asks for every column of the ramp with the same stops.
    let last: RefCell<Option<(GradientStops, Gradient)>> = RefCell::new(None);
    move |stops, at| {
        let mut last = last.borrow_mut();
        let kept = last.take().filter(|(of, _)| of == stops);
        let (_, shown) = last.insert(kept.unwrap_or_else(|| {
            let shown = from_editor(stops, &original);
            let shown = if inks { shown.lab_as_inks(&cms::active()).into_owned() } else { shown };
            (stops.clone(), shown)
        }));
        let (color, opacity) = shown.sample(at);
        srgba(&color).with_alpha(opacity)
    }
}

/// The ramp with its stops and midpoints: `GradientRamp { .. }.show(ui)`.
pub(crate) struct GradientRamp<'a> {
    pub(crate) label: String,
    pub(crate) gradient: &'a Gradient,
    pub(crate) selected: RampSel,
    /// The gradient is of a print document, where Lab stops blend as inks.
    pub(crate) inks: bool,
    pub(crate) enabled: bool,
    /// Tells this ramp from another's, and one document's from another's.
    pub(crate) id: egui::Id,
}

/// What the user did on the ramp.
#[derive(Debug, Default)]
pub(crate) struct RampOutput {
    /// The gradient after an edit that is complete.
    pub(crate) edited: Option<Gradient>,
    /// The marker selected or clicked, of `edited` when there is one, else of the gradient shown.
    pub(crate) selected: Option<RampSel>,
    /// What was dropped on the ramp, and where. The editor puts a drop on a midpoint at the ramp under it.
    pub(crate) dropped: Option<(StopDrop, ColorDrag)>,
    /// A double click, Enter or Space on a stop asks for its colour.
    pub(crate) color_requested: bool,
    /// Delete was pressed on one of the last two stops.
    pub(crate) refused: bool,
}

impl GradientRamp<'_> {
    pub(crate) fn show(self, ui: &mut Ui) -> RampOutput {
        let Self { label, gradient, selected, inks, enabled, id } = self;
        let selected = selected.on(gradient.stops.len());
        let (shown, sampler) = (to_editor(gradient), canvas_sampler(gradient.clone(), inks));
        let erase = ui.input(|i| i.modifiers.is_none() && (i.key_pressed(egui::Key::Delete) || i.key_pressed(egui::Key::Backspace)));
        let body = Stack::new().id_salt(id).fill_width().show(ui, |ui, _| {
            let mut marker = Some(marker_ref(selected));
            GradientEditor::new(label.clone(), Bind::given(shown.clone()))
                .rules(stop_rules())
                .sampler(&sampler)
                .fields(false)
                .enabled(enabled)
                .shared_selection(Bind::bound(&mut marker))
                // Every colour drag, so that the host can say why it takes none of some.
                .drop_target_where::<ColorDrag>(|_| true)
                .show(ui)
        });
        let Some(out) = body.inner else { return RampOutput::default() };
        let edited = out.edit.events.committed().map(|stops| from_editor(stops, gradient)).filter(|g| g != gradient);
        let marker = out.selected.and_then(|at| match (&edited, out.edit.shown.as_ref().and_then(Mixed::same)) {
            (None, Some(stops)) => before_drag(at, stops),
            _ => marker_of(at),
        });
        let response = &out.edit.response;
        let refused = erase
            && edited.is_none()
            && gradient.stops.len() <= LEAST_STOPS
            && matches!(selected, RampSel::Stop(_))
            && focus::has(ui.ctx(), response.id);
        RampOutput {
            // The editor reports no click on the marker already selected, which arms its stop again.
            selected: marker.filter(|marker| *marker != selected || edited.is_some() || clicked(response)),
            edited,
            dropped: out.dropped,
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
    use designcraft_color::Color;

    use super::*;

    /// The numbers of a sequence of edits, the same on every run.
    struct Numbers(u64);

    impl Numbers {
        fn below(&mut self, n: usize) -> usize {
            self.0 = self.0.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            (self.0 >> 33) as usize % n
        }

        /// A location: an end, past an end, on a stop of `of`, or anywhere.
        fn location(&mut self, of: &[GradientStop]) -> f32 {
            match self.below(8) {
                0 => 0.0,
                1 => 1.0,
                2 => [-0.2, 1.3][self.below(2)],
                3..=5 => of[self.below(of.len())].offset,
                _ => self.below(1001) as f32 / 1000.0,
            }
        }

        fn stop(&mut self) -> GradientStop {
            let part = |n: &mut Self| n.below(101) as f32 / 100.0;
            let color = match self.below(4) {
                0 => Color::cmyk(part(self), part(self), part(self), part(self)),
                1 => Color::rgb(part(self), part(self), part(self)),
                2 => Color::lab(part(self) * 100.0, part(self) * 200.0 - 100.0, part(self) * 200.0 - 100.0),
                _ => Color::gray(part(self)),
            };
            let swatch = [None, Some("Gold".to_owned()), Some("[Paper]".to_owned())][self.below(3)].clone();
            GradientStop { offset: 0.0, color, opacity: part(self), midpoint: 0.13 + 0.74 * part(self), swatch }
        }
    }

    /// The model's own ordering: `stop` among `model` by location, and among stops at its location first (`side` -1) or
    /// last (`side` 1). Its place.
    fn insert(model: &mut Vec<GradientStop>, stop: GradientStop, side: i8) -> usize {
        let mut all: Vec<(f32, i8, GradientStop)> = model.drain(..).map(|s| (s.offset, 0, s)).collect();
        all.push((stop.offset, side, stop));
        all.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        let at = all.iter().position(|(_, side, _)| *side != 0).unwrap();
        model.extend(all.into_iter().map(|(.., s)| s));
        at
    }

    /// A stop that splits a span: the span before it is halved evenly again.
    fn split(model: &mut Vec<GradientStop>, stop: GradientStop) -> usize {
        let at = insert(model, stop, 1);
        if at > 0 {
            model[at - 1].midpoint = 0.5;
        }
        at
    }

    /// Edits in every order, with stops on one another and at the ends, against a plain list of stops: each stop keeps its
    /// own colour, swatch and opacity, a new one takes what the gradient showed there, and the place that comes back is
    /// the edited stop's.
    #[test]
    fn stops_keep_what_the_editor_does_not_know_through_every_edit() {
        let _settings = designcraft_engine::colormgmt::lock_settings();
        let mut n = Numbers(0x5eed);
        for _ in 0..400 {
            let mut model = vec![n.stop(), GradientStop { offset: 1.0, ..n.stop() }];
            let mut g = Gradient { stops: model.clone(), ..Gradient::default() };
            for _ in 0..30 {
                let (op, len, i) = (n.below(6), model.len(), n.below(model.len()));
                let at = n.location(&model);
                let to = at.clamp(0.0, 1.0);
                let (edited, expected) = match op {
                    0 => {
                        let (color, opacity) = g.sample(to);
                        (add_stop(&g, at), Some(split(&mut model, GradientStop { opacity, ..GradientStop::new(to, color) })))
                    }
                    1 => {
                        let from = model[i].offset;
                        let moved = GradientStop { offset: to, ..model[i].clone() };
                        let place = if to == from {
                            i
                        } else {
                            model.remove(i);
                            insert(&mut model, moved, if to > from { -1 } else { 1 })
                        };
                        (place_marker(&g, RampSel::Stop(i), at).map(|(g, marker)| (g, marker.stop())), Some(place))
                    }
                    2 => {
                        let edited = remove_stop(&g, i);
                        let kept = len <= 2;
                        if !kept {
                            model.remove(i);
                        }
                        (edited, (!kept).then(|| i.min(len.saturating_sub(2))))
                    }
                    3 => {
                        let inner = i + 1 < len;
                        if inner {
                            model[i].midpoint = at.clamp(0.13, 0.87);
                        }
                        (place_marker(&g, RampSel::Mid(i), at).map(|(g, marker)| (g, marker.stop())), inner.then_some(i))
                    }
                    4 => {
                        let copy = GradientStop { offset: to, ..model[i].clone() };
                        (by_rule(&g, |s, rules| stops::copy(s, StopRow::Color, i, at, rules)), Some(split(&mut model, copy)))
                    }
                    _ => {
                        let mirrored = (0..len).rev().map(|k| {
                            let midpoint = if k > 0 { 1.0 - model[k - 1].midpoint } else { 0.5 };
                            GradientStop { offset: 1.0 - model[k].offset, midpoint, ..model[k].clone() }
                        });
                        model = mirrored.collect();
                        g.reverse();
                        continue;
                    }
                };
                assert_eq!(edited.as_ref().map(|(_, place)| *place), expected, "edit {op} of stop {i} of {len} at {at}");
                if let Some((edited, _)) = edited {
                    g = edited;
                }
                assert_eq!(g.stops, model, "edit {op} of stop {i} of {len} at {at}");
            }
        }
    }
}
