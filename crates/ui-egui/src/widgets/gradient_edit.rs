//! The gradient a ramp and the fields beside it edit: [`Tracked`], whose stops each have an id. A field, a button, the
//! ramp's markers and a drag name the stop they began on by its id, never by its place, so what they report reaches that
//! stop however the stops have moved since, or nothing when it is gone. [`Tracked::end_pass`] puts together what the
//! controls of one pass report.
//!
//! The suite's gradient editor knows screen colours only: stops go to it with their id as the tag
//! ([`Tracked::to_editor`]) and come back by it ([`Tracked::after_editor`]).

use std::borrow::Cow;
use std::cmp::Ordering;
use std::sync::atomic::{self, AtomicU64};

use craft_color_ui::ui::gradient::{ColorStop, GradientStops, StopRow, StopRows, StopRules, default_sampler, stops};
use designcraft_color::gradient::MIDPOINT_RANGE;
use designcraft_color::{Gradient, GradientKind, GradientStop, cms};

use super::stop_color::StopPaint;
use crate::color_entry::srgba;
use crate::gradient_stop::RampSel;

/// The fewest stops a gradient keeps.
pub(crate) const LEAST_STOPS: usize = 2;

/// What the status line says where a gradient would lose its second-last stop, a translation key.
pub(crate) const NEEDS_TWO_STOPS: &str = "A gradient needs at least two stops";

pub(crate) fn stop_rules() -> StopRules {
    let rules = StopRules::new(StopRows::Combined).midpoint_range(MIDPOINT_RANGE);
    let most = rules.max;
    rules.stops(LEAST_STOPS, most)
}

/// A number no other call returns. Never 0, the tag of a stop the editor adds.
pub(crate) fn fresh() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, atomic::Ordering::Relaxed)
}

/// A marker on a ramp by the id of its stop: the stop, or the midpoint after it.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Mark {
    Stop(u64),
    Mid(u64),
}

/// A gradient and an id for each of its stops, which no other stop has or gets.
#[derive(Clone, Debug, PartialEq)]
pub struct Tracked {
    gradient: Gradient,
    /// In the order of the stops.
    ids: Vec<u64>,
    epoch: u64,
}

impl Default for Tracked {
    fn default() -> Self {
        Tracked::new(Gradient { kind: GradientKind::Linear, stops: Vec::new() })
    }
}

impl Tracked {
    /// `gradient`, its stops in order, as one none of whose stops was seen before.
    pub(crate) fn new(gradient: Gradient) -> Self {
        let ids = gradient.stops.iter().map(|_| fresh()).collect();
        Tracked { gradient, ids, epoch: fresh() }
    }

    pub(crate) fn gradient(&self) -> &Gradient {
        &self.gradient
    }

    /// The same through every edit made here, another once the gradient was changed elsewhere.
    pub(crate) fn epoch(&self) -> u64 {
        self.epoch
    }

    pub(crate) fn len(&self) -> usize {
        self.ids.len()
    }

    /// Goes on with `now`, the gradient as it is. Where that is another one, somebody else changed it: none of its stops
    /// is known to be one of these, and `true` comes back.
    pub(crate) fn follow(&mut self, now: &Gradient) -> bool {
        let changed = self.gradient != *now;
        if changed {
            *self = Tracked::new(now.clone());
        }
        changed
    }

    /// `now`, which is this gradient after it was stored, with these ids; `None` when it can't be, by its stops.
    pub(crate) fn stored_as(&self, now: Gradient) -> Option<Self> {
        (now.stops.len() == self.len()).then(|| Tracked { gradient: now, ids: self.ids.clone(), epoch: self.epoch })
    }

    pub(crate) fn mark(&self, marker: RampSel) -> Option<Mark> {
        let id = *self.ids.get(marker.stop())?;
        Some(match marker {
            RampSel::Stop(_) => Mark::Stop(id),
            RampSel::Mid(_) => Mark::Mid(id),
        })
    }

    /// Where `mark` is; `None` when its stop is gone, or is the last and so has no midpoint after it.
    pub(crate) fn place(&self, mark: Mark) -> Option<RampSel> {
        match mark {
            Mark::Stop(id) => self.index(id).map(RampSel::Stop),
            Mark::Mid(id) => self.index(id).filter(|i| i + 1 < self.len()).map(RampSel::Mid),
        }
    }

    fn index(&self, id: u64) -> Option<usize> {
        self.ids.iter().position(|known| *known == id)
    }

    fn stop(&self, id: u64) -> Option<&GradientStop> {
        self.gradient.stops.get(self.index(id)?)
    }

    /// The stop missing from `stops`, which the editor made from this gradient.
    pub(crate) fn missing(&self, stops: &GradientStops) -> Option<Mark> {
        self.ids.iter().find(|id| !stops.color.iter().any(|s| s.tag == **id)).map(|id| Mark::Stop(*id))
    }

    /// The gradient for the editor: each stop as the screen shows it, its opacity as the alpha.
    pub(crate) fn to_editor(&self) -> GradientStops {
        let stop = |(s, id): (&GradientStop, &u64)| {
            ColorStop::new(s.offset, srgba(&s.color).with_alpha(s.opacity)).with_midpoint(s.midpoint).with_tag(*id)
        };
        GradientStops::new(self.gradient.stops.iter().zip(&self.ids).map(stop).collect())
    }

    /// The gradient `edited` stands for, which the editor made from this one: a tagged stop is that stop at its new
    /// location and midpoint; one without a tag is new and takes the colour and opacity the ramp shows there, where a
    /// print document (`inks`) blends Lab stops as inks. Of a stop and its copy, the one that stands where the stop was
    /// goes on as that stop.
    pub(crate) fn after_editor(&self, edited: &GradientStops, inks: bool) -> Tracked {
        let shown = blended(&self.gradient, inks);
        let mut next = Tracked { gradient: Gradient { kind: self.gradient.kind, stops: Vec::new() }, ids: Vec::new(), epoch: self.epoch };
        for (k, s) in edited.color.iter().enumerate() {
            let known = self.stop(s.tag);
            let mut stop = known.cloned().unwrap_or_else(|| {
                let (color, opacity) = shown.sample(s.location);
                GradientStop { opacity, ..GradientStop::new(s.location, color) }
            });
            let itself = known.is_some_and(|was| {
                let twins = || edited.color.iter().enumerate().filter(|(_, twin)| twin.tag == s.tag);
                let first = twins().find(|(_, twin)| twin.location == was.offset).or_else(|| twins().next());
                first.is_some_and(|(first, _)| first == k)
            });
            (stop.offset, stop.midpoint) = (s.location, s.midpoint);
            next.gradient.stops.push(stop);
            next.ids.push(if itself { s.tag } else { fresh() });
        }
        next
    }

    /// The gradient after one of the editor's rules, and the place of the stop it touched; `None` where the rule refuses.
    fn by_rule(&self, inks: bool, rule: impl FnOnce(&GradientStops, &StopRules) -> Option<(GradientStops, usize)>) -> Option<(Tracked, usize)> {
        let (edited, at) = rule(&self.to_editor(), &stop_rules())?;
        Some((self.after_editor(&edited, inks), at))
    }

    /// With a stop added at `location` (0 to 1) in the colour and opacity the ramp shows there, and the new stop's place.
    pub(crate) fn add(&self, location: f32, inks: bool) -> Option<(Tracked, usize)> {
        self.by_rule(inks, |s, rules| stops::add(s, StopRow::Color, location, &default_sampler(StopRows::Combined), rules))
    }

    /// Without stop `i`, and the place of the stop that follows it; `None` for one of the last two stops.
    pub(crate) fn remove(&self, i: usize) -> Option<(Tracked, usize)> {
        self.by_rule(false, |s, rules| stops::remove(s, StopRow::Color, i, rules))
    }

    /// With `marker` at `share`, as the Location field gives it: a stop at that part of the ramp, where it may pass other
    /// stops, a midpoint at that part of the span between its stops. With the marker as it is then.
    pub(crate) fn move_marker(&self, marker: RampSel, share: f32) -> Option<(Tracked, RampSel)> {
        match marker {
            RampSel::Stop(i) => {
                let moved = self.by_rule(false, |s, rules| stops::move_to(s, StopRow::Color, i, share, rules))?;
                Some((moved.0, RampSel::Stop(moved.1)))
            }
            RampSel::Mid(i) => {
                let moved = self.by_rule(false, |s, rules| stops::set_midpoint(s, StopRow::Color, i, share, rules))?;
                Some((moved.0, RampSel::Mid(moved.1)))
            }
        }
    }

    /// With stop `i` in `paint`.
    pub(crate) fn painted(mut self, i: usize, paint: StopPaint) -> Tracked {
        if let Some(stop) = self.gradient.stops.get_mut(i) {
            paint.give(stop);
        }
        self
    }

    pub(crate) fn with_opacity(mut self, i: usize, opacity: f32) -> Tracked {
        if let Some(stop) = self.gradient.stops.get_mut(i) {
            stop.opacity = opacity;
        }
        self
    }

    pub(crate) fn with_kind(mut self, kind: GradientKind) -> Tracked {
        self.gradient.kind = kind;
        self
    }

    pub(crate) fn reversed(mut self) -> Tracked {
        self.gradient.reverse();
        self.ids.reverse();
        self
    }

    /// With what the editor did to `from` to get `to` done to this gradient, which other edits have led on from `from`
    /// since. `None` when `from` is no earlier state of this gradient, or fewer than two stops would be left.
    fn merged(&self, from: &Tracked, to: &Tracked) -> Option<Tracked> {
        if from.epoch != self.epoch {
            return None;
        }
        if from == self {
            return Some(to.clone());
        }
        let edited = to.ids.iter().zip(&to.gradient.stops).filter_map(|(id, stop)| {
            let Some(was) = from.stop(*id) else { return Some((*id, stop.clone())) };
            let mut now = self.stop(*id)?.clone();
            if stop.offset != was.offset {
                now.offset = stop.offset;
            }
            if stop.midpoint != was.midpoint {
                now.midpoint = stop.midpoint;
            }
            Some((*id, now))
        });
        let added = self.ids.iter().zip(&self.gradient.stops).filter(|(id, _)| from.index(**id).is_none()).map(|(id, stop)| (*id, stop.clone()));
        let mut all: Vec<(u64, GradientStop)> = edited.chain(added).collect();
        all.sort_by(|a, b| a.1.offset.total_cmp(&b.1.offset));
        if all.len() < LEAST_STOPS {
            return None;
        }
        let (ids, stops) = all.into_iter().unzip();
        Some(Tracked { gradient: Gradient { kind: self.gradient.kind, stops }, ids, epoch: self.epoch })
    }

    /// The gradient after a pass whose controls were shown for `marker` of this one. Every edit reaches the stop it was
    /// made for; the ramp's selection comes last and keeps the marker that was clicked, whatever moved in the pass.
    pub(crate) fn end_pass(&self, marker: RampSel, edits: StopEdits) -> Ended {
        let StopEdits { location, opacity, paint, remove, ramp, select } = edits;
        let (mut now, mut edited, mut refused) = (self.clone(), false, false);
        let stop = self.mark(RampSel::Stop(marker.stop()));
        let place = |g: &Tracked| stop.and_then(|stop| g.place(stop)).map(RampSel::stop);
        if let Some(share) = location
            && let Some((moved, _)) = now.move_marker(marker, share)
        {
            (now, edited) = (moved, true);
        }
        if let (Some(opacity), Some(i)) = (opacity, place(&now)) {
            (now, edited) = (now.with_opacity(i, opacity), true);
        }
        if let (Some(paint), Some(i)) = (paint, place(&now)) {
            (now, edited) = (now.painted(i, paint), true);
        }
        if let (true, Some(i)) = (remove, place(&now)) {
            match now.remove(i) {
                Some((left, _)) => (now, edited) = (left, true),
                None => refused = true,
            }
        }
        let by_ramp = ramp.and_then(|(from, to)| now.merged(&from, &to));
        let clicked = by_ramp.is_none();
        if let Some(merged) = by_ramp {
            (now, edited) = (merged, true);
        }
        let selected = select.and_then(|mark| now.place(mark));
        let kept = self.mark(marker).and_then(|mark| now.place(mark));
        // The stop that takes the place of one removed.
        let marker = selected.or(kept).unwrap_or(RampSel::Stop(marker.stop())).on(now.len());
        let on_stop = matches!(marker, RampSel::Stop(_));
        let arm = match now.len().cmp(&self.len()) {
            Ordering::Greater => Some(on_stop),
            Ordering::Less => Some(false),
            Ordering::Equal => selected.filter(|_| clicked).map(|_| on_stop),
        };
        Ended { tracked: now, marker, arm, edited, refused, select }
    }
}

/// `gradient` as the canvas blends it: with `inks`, in a print document, its Lab stops as inks.
pub(crate) fn blended(gradient: &Gradient, inks: bool) -> Cow<'_, Gradient> {
    if inks { gradient.lab_as_inks(&cms::active()) } else { Cow::Borrowed(gradient) }
}

/// What the controls of one pass ask of a gradient. All but the ramp's were shown for one marker.
#[derive(Debug, Default)]
pub(crate) struct StopEdits {
    /// The marker's Location, as a share of 1.
    pub(crate) location: Option<f32>,
    pub(crate) opacity: Option<f32>,
    pub(crate) paint: Option<StopPaint>,
    /// Delete Stop.
    pub(crate) remove: bool,
    /// An edit on the ramp: the gradient it began on, and that gradient after it.
    pub(crate) ramp: Option<(Tracked, Tracked)>,
    /// The marker selected or clicked on the ramp.
    pub(crate) select: Option<Mark>,
}

/// A gradient after a pass.
#[derive(Debug)]
pub(crate) struct Ended {
    pub(crate) tracked: Tracked,
    pub(crate) marker: RampSel,
    /// Whether the marker's stop takes the next swatch clicked: a stop clicked or added does, a midpoint and the stop left
    /// where one was removed don't. `None` where that stays as it was.
    pub(crate) arm: Option<bool>,
    /// The stops were edited, though they may be as they were.
    pub(crate) edited: bool,
    /// One of the last two stops was to be removed.
    pub(crate) refused: bool,
    /// The marker clicked, which stays selected where the edits can't be stored.
    pub(crate) select: Option<Mark>,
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
        fn location(&mut self, of: &[(u64, GradientStop)]) -> f32 {
            match self.below(8) {
                0 => 0.0,
                1 => 1.0,
                2 => [-0.2, 1.3][self.below(2)],
                3..=5 => of[self.below(of.len())].1.offset,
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

    /// The model: the stops with an id each, 0 for one just added.
    type Model = Vec<(u64, GradientStop)>;

    /// The model's own ordering: `stop` among `model` by location, and among stops at its location first (`side` -1) or
    /// last (`side` 1). Its place.
    fn insert(model: &mut Model, stop: (u64, GradientStop), side: i8) -> usize {
        let mut all: Vec<(f32, i8, (u64, GradientStop))> = model.drain(..).map(|s| (s.1.offset, 0, s)).collect();
        all.push((stop.1.offset, side, stop));
        all.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        let at = all.iter().position(|(_, side, _)| *side != 0).unwrap();
        model.extend(all.into_iter().map(|(.., s)| s));
        at
    }

    /// A stop that splits a span: the span before it is halved evenly again.
    fn split(model: &mut Model, stop: GradientStop) -> usize {
        let at = insert(model, (0, stop), 1);
        if at > 0 {
            model[at - 1].1.midpoint = 0.5;
        }
        at
    }

    /// Edits in every order, with stops on one another and at the ends, against a plain list of stops: each stop keeps its
    /// id and its own colour, swatch and opacity, a new one takes what the gradient showed there and an id nothing had
    /// before, and the place that comes back is the edited stop's.
    #[test]
    fn stops_keep_what_the_editor_does_not_know_through_every_edit() {
        let _settings = designcraft_engine::colormgmt::lock_settings();
        let mut n = Numbers(0x5eed);
        for _ in 0..400 {
            let stops = vec![n.stop(), GradientStop { offset: 1.0, ..n.stop() }];
            let mut g = Tracked::new(Gradient { kind: GradientKind::Linear, stops: stops.clone() });
            let mut model: Model = g.ids.iter().copied().zip(stops).collect();
            let mut used = g.ids.clone();
            for _ in 0..30 {
                let (op, len, i) = (n.below(6), model.len(), n.below(model.len()));
                let at = n.location(&model);
                let to = at.clamp(0.0, 1.0);
                let (edited, expected) = match op {
                    0 => {
                        let (color, opacity) = g.gradient.sample(to);
                        (g.add(at, false), Some(split(&mut model, GradientStop { opacity, ..GradientStop::new(to, color) })))
                    }
                    1 => {
                        let from = model[i].1.offset;
                        let moved = (model[i].0, GradientStop { offset: to, ..model[i].1.clone() });
                        let place = if to == from {
                            i
                        } else {
                            model.remove(i);
                            insert(&mut model, moved, if to > from { -1 } else { 1 })
                        };
                        (g.move_marker(RampSel::Stop(i), at).map(|(g, marker)| (g, marker.stop())), Some(place))
                    }
                    2 => {
                        let edited = g.remove(i);
                        let kept = len <= 2;
                        if !kept {
                            model.remove(i);
                        }
                        (edited, (!kept).then(|| i.min(len.saturating_sub(2))))
                    }
                    3 => {
                        let inner = i + 1 < len;
                        if inner {
                            model[i].1.midpoint = at.clamp(0.13, 0.87);
                        }
                        (g.move_marker(RampSel::Mid(i), at).map(|(g, marker)| (g, marker.stop())), inner.then_some(i))
                    }
                    4 => {
                        let copy = GradientStop { offset: to, ..model[i].1.clone() };
                        (g.by_rule(false, |s, rules| stops::copy(s, StopRow::Color, i, at, rules)), Some(split(&mut model, copy)))
                    }
                    _ => {
                        let mirrored = (0..len).rev().map(|k| {
                            let midpoint = if k > 0 { 1.0 - model[k - 1].1.midpoint } else { 0.5 };
                            (model[k].0, GradientStop { offset: 1.0 - model[k].1.offset, midpoint, ..model[k].1.clone() })
                        });
                        model = mirrored.collect();
                        (Some((g.clone().reversed(), 0)), Some(0))
                    }
                };
                assert_eq!(edited.as_ref().map(|(_, place)| *place), expected, "edit {op} of stop {i} of {len} at {at}");
                if let Some((edited, _)) = edited {
                    g = edited;
                }
                let stops: Vec<GradientStop> = model.iter().map(|(_, stop)| stop.clone()).collect();
                assert_eq!(g.gradient.stops, stops, "edit {op} of stop {i} of {len} at {at}");
                for (id, (known, _)) in g.ids.iter().zip(&mut model) {
                    if *known == 0 {
                        assert!(!used.contains(id), "a new stop took the id of another");
                        used.push(*id);
                        *known = *id;
                    }
                    assert_eq!(id, known, "edit {op} of stop {i} of {len} at {at}");
                }
            }
        }
    }

    /// Edits that end in one pass each reach their own stop, in whatever order the stops stand after it: against the same
    /// edits made one at a time, looking the stop up in between.
    #[test]
    fn edits_that_end_in_one_pass_all_reach_their_stops() {
        let mut n = Numbers(0xacc);
        for round in 0..400 {
            let mut stops: Vec<GradientStop> = (0..3 + n.below(4)).map(|_| n.stop()).collect();
            for stop in &mut stops {
                stop.offset = n.below(101) as f32 / 100.0;
            }
            stops.sort_by(|a, b| a.offset.total_cmp(&b.offset));
            let g = Tracked::new(Gradient { kind: GradientKind::Linear, stops });
            let (marked, dragged) = (n.below(g.len()), n.below(g.len()));
            let (location, opacity) = (n.below(101) as f32 / 100.0, n.below(101) as f32 / 100.0);
            let to = n.below(101) as f32 / 100.0;
            let clicked = g.mark(RampSel::Stop(dragged));
            let edits = StopEdits {
                location: Some(location),
                opacity: Some(opacity),
                ramp: g.move_marker(RampSel::Stop(dragged), to).map(|(after, _)| (g.clone(), after)),
                select: clicked,
                ..StopEdits::default()
            };
            let ended = g.end_pass(RampSel::Stop(marked), edits);

            for (i, id) in g.ids.iter().enumerate() {
                let (was, now) = (&g.gradient.stops[i], ended.tracked.stop(*id).expect("no stop is lost"));
                let moved = if i == dragged && to != was.offset {
                    to
                } else if i == marked {
                    location
                } else {
                    was.offset
                };
                let faded = if i == marked { opacity } else { was.opacity };
                assert_eq!((now.offset, now.opacity, now.color, &now.swatch), (moved, faded, was.color, &was.swatch), "stop {i}, round {round}");
            }
            assert!(ended.tracked.gradient.stops.is_sorted_by(|a, b| a.offset <= b.offset));
            assert_eq!(ended.tracked.mark(ended.marker), clicked, "round {round}");
        }
    }
}
