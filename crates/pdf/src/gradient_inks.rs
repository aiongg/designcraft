//! Gradients written in their inks. A gradient whose stops name a spot swatch shades in that
//! spot: one spot with paper or tints of itself is a Separation shading, a spot with process
//! inks or a second spot a DeviceN shading (process colorants in CMYK order, then the spots).
//! A mixed ink stop shades in each of its inks. Beside an ink that keeps its plate, a stop in RGB or
//! Lab shades in the CMYK nearest to it, with a warning.
//! In print, a process gradient with a `[Paper]` stop shades in DeviceCMYK. `[Registration]` shades on every
//! plate: a Separation shading in `/All`, or beside other colors a DeviceN shading of the process
//! inks and every spot the sheet prints ([`SheetSpots`]). An overprinting
//! gradient of fewer than four process inks is a DeviceN shading of just those inks: nonzero
//! overprint mode doesn't apply to shadings (ISO 32000-2 §8.6.7), so a DeviceCMYK shading's
//! zero components would knock out the plates beneath.

use std::cell::RefCell;

use craft_pdf::write::backend as krilla;
use designcraft_color::swatch::{MAX_TINT_DEPTH, SwatchValue, apply_tint};
use designcraft_color::{Color, Gradient};
use krilla::color::device_n::{self, Colorant, DeviceNSpace, Process};
use krilla::color::separation::{self, SeparationColorant, SeparationSpace};
use krilla::paint::Stop;

use crate::color_out::{ColorOut, share_numbers};
use crate::export::{Exporter, norm, q, regular};

/// A process tint up to this puts no ink on its plate.
const NO_INK: f32 = 1e-6;

/// A stop as inks.
#[derive(Default)]
struct StopInks {
    /// CMYK tints (0..=1) as written; `[Paper]` is all zero.
    process: [f32; 4],
    /// Spot swatches with their colors and tints.
    spots: Vec<(String, Color, f32)>,
    /// `[Registration]` at this tint: every plate.
    all: Option<f32>,
    /// The plain colour they come from. `None` for `[Paper]`, spot inks, mixed inks and a spot printed
    /// on a process plate, whose tint no conversion moves.
    source: Option<Color>,
    /// The stop's color is RGB or Lab, and `process` the CMYK nearest to it.
    converted: bool,
    /// It would be written as RGB in this export, but for the inks beside it.
    rgb: bool,
}

/// Whether a stop's midpoint needs a stop of its own: halfway along, the shading is there already.
fn off_centre(midpoint: f32) -> bool {
    (midpoint.clamp(0.01, 0.99) - 0.5).abs() > 1e-3
}

/// A tint within 0..=1; one that isn't a number is solid.
fn unit(tint: f32) -> f32 {
    if tint.is_finite() { tint.clamp(0.0, 1.0) } else { 1.0 }
}

/// The spot inks each sheet paints. `[Registration]` prints on the plates its sheet has: a PDF says so
/// with `/All`, but beside other colors a gradient has to name each ink, and naming one that nothing
/// else on the sheet paints would make a plate for it. What a sheet paints is known once it is drawn,
/// so an export with such a gradient is drawn twice.
#[derive(Default)]
pub(crate) struct SheetSpots {
    /// The inks drawn on each sheet so far, apart from those a `[Registration]` stop adds.
    painted: RefCell<Vec<Vec<(String, Color)>>>,
    /// What the first drawing painted; `None` during it.
    first: Option<Vec<Vec<(String, Color)>>>,
    /// Whether a gradient asked during the first drawing.
    asked: bool,
}

impl SheetSpots {
    /// The next sheet is drawn from here on.
    pub(crate) fn next_sheet(&mut self) {
        self.painted.get_mut().push(Vec::new());
    }

    /// Notes that the sheet paints spot `name`, whose color is `color`.
    pub(crate) fn paint(&self, name: &str, color: Color) {
        if let Some(sheet) = self.painted.borrow_mut().last_mut()
            && !sheet.iter().any(|(painted, _)| painted == name)
        {
            sheet.push((name.to_string(), color));
        }
    }

    /// The spots of the sheet being drawn; none yet during the first drawing.
    fn known(&mut self) -> Vec<(String, Color)> {
        let sheet = self.painted.get_mut().len().saturating_sub(1);
        self.asked |= self.first.is_none();
        self.first.as_ref().and_then(|sheets| sheets.get(sheet)).cloned().unwrap_or_default()
    }

    /// What to draw the sheets again with, when a gradient of the first drawing needs it.
    pub(crate) fn again(&mut self) -> Option<Self> {
        let first = Some(std::mem::take(self.painted.get_mut()));
        self.asked.then(|| SheetSpots { first, ..Self::default() })
    }
}

/// The plates a gradient's stops print on.
struct Plates {
    /// Every plate by one colorant: only `[Registration]`, its tints and stops without ink.
    all: bool,
    /// The process inks a stop or a midpoint sets, in CMYK order.
    process: Vec<usize>,
    /// Spots in the order the stops name them, with their colors.
    spots: Vec<(String, Color)>,
}

impl Plates {
    /// The tint `ink` puts on each colorant: `/All`, or the process inks and then the spots.
    fn tints(&self, ink: &StopInks) -> Vec<f32> {
        let mut v = vec![0.0f32; if self.all { 1 } else { self.process.len() + self.spots.len() }];
        if let Some(tint) = ink.all {
            v.fill(tint);
            return v;
        }
        for (slot, j) in v.iter_mut().zip(&self.process) {
            *slot = ink.process.get(*j).copied().unwrap_or(0.0);
        }
        for (name, _, tint) in &ink.spots {
            if let Some(slot) = self.spots.iter().position(|(n, _)| n == name).and_then(|k| v.get_mut(self.process.len() + k)) {
                *slot = *tint;
            }
        }
        v
    }
}

/// The shading's color space.
enum Space {
    /// One spot, or every plate.
    Separation(SeparationSpace),
    DeviceN(DeviceNSpace),
}

impl Exporter<'_> {
    /// The inks a stop prints with, following tints and the Ink Manager as solid fills do.
    /// `None` for a stop that isn't a color.
    fn stop_inks(&self, stop: &designcraft_color::GradientStop) -> Option<StopInks> {
        let plain = |c: Color| StopInks {
            process: self.process_inks_of(&c),
            source: Some(c),
            converted: matches!(c, Color::Rgb { .. } | Color::Lab { .. }),
            rgb: matches!(self.color_out().resolve(&c), Color::Rgb { .. }),
            ..Default::default()
        };
        // A swatch that's gone leaves the stop's own color.
        let Some(mut w) = stop.swatch.as_deref().and_then(|n| self.doc.swatch(n)) else { return Some(plain(stop.color)) };
        let mut t = 1.0f32;
        for _ in 0..MAX_TINT_DEPTH {
            let SwatchValue::Tint { base, tint } = &w.value else { break };
            t *= tint;
            match self.doc.swatch(base) {
                Some(base) => w = base,
                None => return Some(plain(stop.color)),
            }
        }
        let spot = w.is_spot_color();
        match &w.value {
            SwatchValue::Paper { .. } => Some(StopInks::default()),
            SwatchValue::Registration => Some(StopInks { all: Some(unit(t)), ..Default::default() }),
            SwatchValue::Color { color, .. } if !spot && w.mixed.is_none() => Some(plain(apply_tint(*color, t))),
            SwatchValue::Color { .. } => {
                if spot && let (target, true) = crate::inks::spot_output(self.doc, &self.inks, &w.name) {
                    return Some(plain(apply_tint(self.spot_color(target)?, t)));
                }
                let mix = crate::inks::ink_mix_with(self.doc, &self.inks, &w.name, t, &|c| self.process_inks_of(c))?;
                // A mixed ink names only the spot inks it lays down; a spot swatch is its ink at any tint.
                let spots = mix.spots.into_iter().filter(|(_, v)| spot || *v > NO_INK);
                let spots = spots.filter_map(|(n, v)| Some((n.clone(), self.spot_color(&n)?, v))).collect();
                Some(StopInks { process: mix.process, spots, ..Default::default() })
            }
            SwatchValue::Tint { .. } | SwatchValue::None | SwatchValue::Gradient { .. } => None,
        }
    }

    /// Whether the stop is on a mixed ink, or a tint of one.
    fn is_mixed_stop(&self, stop: &designcraft_color::GradientStop) -> bool {
        let mut w = stop.swatch.as_deref().and_then(|n| self.doc.swatch(n));
        for _ in 0..MAX_TINT_DEPTH {
            let Some(SwatchValue::Tint { base, .. }) = w.map(|w| &w.value) else { break };
            w = self.doc.swatch(base);
        }
        w.is_some_and(|w| w.mixed.is_some())
    }

    /// The colour of a stop on a spot swatch (or a tint of one) that an ink alias turns into
    /// process colour: a tint of the process ink it prints on, or the converted spot it ends at.
    /// `None` for every other stop, which keeps its own.
    pub(crate) fn aliased_stop(&self, stop: &designcraft_color::GradientStop) -> Option<Color> {
        let mut n = stop.swatch.as_deref()?;
        let mut t = 1.0f32;
        for _ in 0..=MAX_TINT_DEPTH {
            let sw = self.doc.swatch(n)?;
            match &sw.value {
                SwatchValue::Tint { base, tint } => {
                    t *= tint;
                    n = base;
                }
                SwatchValue::Color { .. } if sw.is_spot_color() => {
                    if let Some(p) = crate::inks::process_alias(&self.inks, &sw.name) {
                        return Some(crate::inks::process_tint(p, t));
                    }
                    let (ink, process) = crate::inks::spot_output(self.doc, &self.inks, &sw.name);
                    let SwatchValue::Color { color, .. } = &self.doc.swatch(ink).filter(|w| process && w.name != sw.name)?.value else {
                        return None;
                    };
                    return Some(apply_tint(*color, t));
                }
                _ => return None,
            }
        }
        None
    }

    /// The plates `inks`, a gradient's stops, and `middles`, the process inks of its midpoints, print on.
    fn gradient_plates(&mut self, inks: &[StopInks], middles: &[Option<[f32; 4]>]) -> Plates {
        let on_every_plate = inks.iter().any(|i| i.all.is_some());
        let blank = |i: &StopInks| i.spots.is_empty() && i.process.iter().all(|t| *t <= NO_INK);
        if on_every_plate && inks.iter().all(|i| i.all.is_some() || blank(i)) {
            return Plates { all: true, process: Vec::new(), spots: Vec::new() };
        }
        let mut spots: Vec<(String, Color)> = Vec::new();
        let mut process = [on_every_plate; 4];
        let mut uses = |v: &[f32; 4]| {
            for (used, v) in process.iter_mut().zip(v) {
                *used |= *v > NO_INK;
            }
        };
        middles.iter().flatten().for_each(&mut uses);
        for i in inks {
            uses(&i.process);
            for (name, color, _) in &i.spots {
                if !spots.iter().any(|(n, _)| n == name) {
                    spots.push((name.clone(), *color));
                }
            }
        }
        for (name, alternate) in &spots {
            self.sheet_spots.paint(name, *alternate);
        }
        if on_every_plate {
            for (name, alternate) in self.sheet_spots.known() {
                if !spots.iter().any(|(n, _)| *n == name) {
                    spots.push((name, alternate));
                }
            }
        }
        Plates { all: false, process: (0..4).filter(|j| process.get(*j).copied().unwrap_or(false)).collect(), spots }
    }

    /// The color space a gradient on `plates` shades in: `None` for DeviceCMYK, the reason when
    /// its inks can't share one.
    fn shading_space(&self, plates: &Plates, overprint: bool) -> Result<Option<Space>, &'static str> {
        let device_n =
            || self.ink_space(&plates.process, &plates.spots).map(|s| Some(Space::DeviceN(s))).ok_or("its inks don't fit one DeviceN space");
        let separation = |colorant, alternate| Ok(Some(Space::Separation(SeparationSpace::new(colorant, alternate))));
        if plates.all {
            // All four inks at 100% whatever the destination, as a solid [Registration].
            let out = ColorOut { to_cmyk: None, ..self.color_out() };
            return separation(SeparationColorant::AllColorants, regular(&Color::cmyk(1.0, 1.0, 1.0, 1.0), out));
        }
        match (plates.spots.as_slice(), plates.process.is_empty()) {
            // All four inks are painted either way.
            ([], false) if overprint && plates.process.len() < 4 => device_n(),
            ([], _) => Ok(None),
            ([(name, alternate)], true) => separation(SeparationColorant::Custom(name.clone()), regular(alternate, self.color_out())),
            _ if self.rgb_only => Err("DeviceN isn't allowed in PDF/A"),
            _ => device_n(),
        }
    }

    /// The DeviceN space of the process inks `process`, by their place in CMYK, and then `spots` with
    /// their swatches' colors. `None` when the inks don't fit one.
    pub(crate) fn ink_space(&self, process: &[usize], spots: &[(String, Color)]) -> Option<DeviceNSpace> {
        let inks = process.iter().filter_map(|j| Process::ALL.get(*j).copied().map(Colorant::Process));
        let spots = spots.iter().map(|(name, color)| {
            let [c, m, y, k] = self.process_inks_of(color).map(q);
            Colorant::Spot { name: name.clone(), alternate: krilla::color::cmyk::Color::new(c, m, y, k) }
        });
        DeviceNSpace::new(inks.chain(spots).collect::<Vec<_>>())
    }

    /// Whether the stop is on `[Paper]`, which prints no ink.
    pub(crate) fn is_paper_stop(&self, stop: &designcraft_color::GradientStop) -> bool {
        stop.swatch.as_deref().is_some_and(|n| designcraft_color::swatch::is_paper(&self.doc.swatches, n))
    }

    /// The gradient's stops in its inks, or `None` to write it in device colors (no ink that keeps its
    /// plate, a file without inks, or inks that can't share one shading space, which is warned about).
    /// `overprint`: the paint overprints.
    pub(crate) fn ink_gradient_stops(&mut self, g: &Gradient, swatch: &str, overprint: bool) -> Option<Vec<Stop>> {
        let overprint = overprint && !self.rgb_only;
        // Plain-color stops (all older documents) keep their device colors.
        if self.srgb || !overprint && g.stops.iter().all(|s| s.swatch.is_none()) {
            return None;
        }
        let inks: Vec<Option<StopInks>> = g.stops.iter().map(|s| self.stop_inks(s)).collect();
        let has_spot = inks.iter().flatten().any(|i| !i.spots.is_empty());
        // RGB output has no plates: [Registration] is a color there.
        let on_every_plate = !self.rgb_only && inks.iter().flatten().any(|i| i.all.is_some());
        let on_paper = g.stops.iter().any(|s| self.is_paper_stop(s));
        // A spot printing on a process plate and a mixed ink keep their inks' tints, whatever the Output destination.
        let on_process_plate = !self.rgb_only && g.stops.iter().any(|s| self.aliased_stop(s).is_some() || self.is_mixed_stop(s));
        let keeps_plates = has_spot || on_every_plate || on_process_plate;
        if !(keeps_plates || overprint || on_paper && self.for_print() && !self.rgb_only) {
            return None;
        }
        let with_inks = |i: Option<StopInks>| i.filter(|i| i.all.is_none() || !self.rgb_only);
        let Some(inks) = inks.into_iter().map(with_inks).collect::<Option<Vec<StopInks>>>() else {
            return self.unshaded(swatch, "a stop has no inks ([Registration])", has_spot);
        };
        // Without an ink to keep on its plate, an RGB stop makes the shading RGB.
        if !keeps_plates && inks.iter().any(|i| i.rgb) {
            return None;
        }
        // The midpoint after each stop, where it isn't halfway anyway: between two process colours that
        // share their numbers it is halfway in those, written as a stop of that colour is, as
        // `device_gradient_stops` has it. Elsewhere (beside a spot or mixed ink, Lab or `[Paper]`)
        // `None`: halfway between the inks as written.
        let middles: Vec<Option<[f32; 4]>> = g
            .stops
            .iter()
            .zip(inks.windows(2))
            .map(|(s, pair)| match pair {
                [StopInks { source: Some(a), .. }, StopInks { source: Some(b), .. }] if off_centre(s.midpoint) && share_numbers(a, b) => {
                    Some(self.process_inks_of(&a.lerp(b, 0.5)))
                }
                _ => None,
            })
            .collect();
        let plates = self.gradient_plates(&inks, &middles);
        let space = match self.shading_space(&plates, overprint) {
            Ok(space) => space,
            Err(why) => return self.unshaded(swatch, why, !plates.spots.is_empty()),
        };
        let converted = inks.iter().filter(|i| i.converted).count();
        if keeps_plates && converted > 0 {
            self.warn(format!("Gradient `{swatch}`: {converted} stop(s) in RGB or Lab were converted to CMYK; colours may shift"));
        }
        // Tints per colorant at each authored stop.
        let tints: Vec<Vec<f32>> = inks.iter().map(|i| plates.tints(i)).collect();
        // A midpoint becomes a stop of its own.
        let mut expanded: Vec<(f32, Vec<f32>, f32)> = Vec::with_capacity(tints.len() * 2);
        for (k, (s, v)) in g.stops.iter().zip(&tints).enumerate() {
            expanded.push((s.offset, v.clone(), s.opacity));
            let midpoint = s.midpoint.clamp(0.01, 0.99);
            if let (Some(n), Some(nv)) = (g.stops.get(k + 1), tints.get(k + 1))
                && off_centre(s.midpoint)
            {
                let mid = match middles.get(k).copied().flatten() {
                    Some(process) => plates.tints(&StopInks { process, ..Default::default() }),
                    None => v.iter().zip(nv).map(|(a, b)| (a + b) / 2.0).collect(),
                };
                expanded.push((s.offset + (n.offset - s.offset) * midpoint, mid, (s.opacity + n.opacity) / 2.0));
            }
        }
        let mut stops = Vec::with_capacity(expanded.len());
        let mut last = 0.0f32;
        for (o, v, a) in expanded {
            let o = if o.is_finite() { o.clamp(last, 1.0) } else { last };
            last = o;
            let color: krilla::color::Color = match &space {
                Some(Space::Separation(sp)) => separation::Color::new(q(v.first().copied().unwrap_or(0.0)), sp.clone()).into(),
                Some(Space::DeviceN(sp)) => device_n::Color::new(v.iter().map(|t| q(*t)).collect(), sp.clone())?.into(),
                // Process inks only (a gradient to [Paper] in print, or an overprinting one of
                // all four inks).
                None => {
                    let mut cmyk = [0.0f32; 4];
                    for (t, j) in v.iter().zip(&plates.process) {
                        if let Some(slot) = cmyk.get_mut(*j) {
                            *slot = *t;
                        }
                    }
                    let [c, m, y, k] = cmyk;
                    krilla::color::cmyk::Color::new(q(c), q(m), q(y), q(k)).into()
                }
            };
            stops.push(Stop { offset: norm(o), color, opacity: norm(a) });
        }
        (!stops.is_empty()).then_some(stops)
    }

    /// Falls back to device colors, warning when that loses a spot ink.
    fn unshaded(&mut self, swatch: &str, why: &str, has_spot: bool) -> Option<Vec<Stop>> {
        if has_spot {
            self.warn(format!("gradient '{swatch}': spot inks printed as process color ({why})"));
        }
        None
    }
}
