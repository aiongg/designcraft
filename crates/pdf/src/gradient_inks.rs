//! Gradients written in their inks. A gradient whose stops name a spot swatch shades in that
//! spot: one spot with paper or tints of itself is a Separation shading, a spot with process
//! inks or a second spot a DeviceN shading (process colorants in CMYK order, then the spots).
//! A mixed ink stop shades in each of its inks. Beside a spot, a stop in RGB or Lab shades in the
//! CMYK nearest to it, with a warning.
//! In print, a process gradient with a `[Paper]` stop shades in DeviceCMYK. An overprinting
//! gradient of fewer than four process inks is a DeviceN shading of just those inks: nonzero
//! overprint mode doesn't apply to shadings (ISO 32000-2 §8.6.7), so a DeviceCMYK shading's
//! zero components would knock out the plates beneath.

use craft_pdf::write::backend as krilla;
use designcraft_color::swatch::{MAX_TINT_DEPTH, SwatchValue, apply_tint};
use designcraft_color::{Color, Gradient};
use krilla::color::device_n::{self, Colorant, DeviceNSpace, Process};
use krilla::color::separation::{self, SeparationColorant, SeparationSpace};
use krilla::paint::Stop;

use crate::export::{Exporter, norm, q, regular};

/// A stop as inks.
#[derive(Default)]
struct StopInks {
    /// CMYK tints (0..=1); `[Paper]` is all zero.
    process: [f32; 4],
    /// Spot swatches with their colors and tints.
    spots: Vec<(String, Color, f32)>,
    /// The plain colour they come from; `None` for `[Paper]`, spot inks and mixed inks.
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

/// The shading's color space.
enum Space {
    Separation(SeparationSpace),
    DeviceN(DeviceNSpace),
}

impl Exporter<'_> {
    /// The inks a stop prints with, following tints and the Ink Manager as solid fills do.
    /// `None` when it has none (`[Registration]`).
    fn stop_inks(&self, stop: &designcraft_color::GradientStop) -> Option<StopInks> {
        let plain = |c: Color| StopInks {
            process: self.process_inks_of(&c),
            spots: Vec::new(),
            source: Some(c),
            converted: matches!(c, Color::Rgb { .. } | Color::Lab { .. }),
            rgb: matches!(self.color_out().resolve(&c), Color::Rgb { .. }),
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
            SwatchValue::Color { color, .. } if !spot && w.mixed.is_none() => Some(plain(apply_tint(*color, t))),
            SwatchValue::Color { .. } => {
                if spot && let (target, true) = crate::inks::spot_output(self.doc, &self.inks, &w.name) {
                    return Some(plain(apply_tint(self.spot_color(target)?, t)));
                }
                let mix = crate::inks::ink_mix_with(self.doc, &self.inks, &w.name, t, &|c| self.process_inks_of(c))?;
                // A mixed ink names only the spot inks it lays down; a spot swatch is its ink at any tint.
                let spots = mix.spots.into_iter().filter(|(_, v)| spot || *v > 1e-6);
                let spots = spots.filter_map(|(n, v)| Some((n.clone(), self.spot_color(&n)?, v))).collect();
                Some(StopInks { process: mix.process, spots, ..Default::default() })
            }
            SwatchValue::Tint { .. } | SwatchValue::Registration | SwatchValue::None | SwatchValue::Gradient { .. } => None,
        }
    }

    /// Whether the stop is on `[Paper]`, which prints no ink.
    pub(crate) fn is_paper_stop(&self, stop: &designcraft_color::GradientStop) -> bool {
        stop.swatch.as_deref().is_some_and(|n| designcraft_color::swatch::is_paper(&self.doc.swatches, n))
    }

    /// The gradient's stops in its inks, or `None` to write it in device colors (no spot, a file without
    /// inks, or inks that can't share one shading space, which is warned about). `overprint`: the paint
    /// overprints.
    pub(crate) fn ink_gradient_stops(&mut self, g: &Gradient, swatch: &str, overprint: bool) -> Option<Vec<Stop>> {
        let overprint = overprint && !self.rgb_only;
        // Plain-color stops (all older documents) keep their device colors.
        if self.srgb || !overprint && g.stops.iter().all(|s| s.swatch.is_none()) {
            return None;
        }
        let inks: Vec<Option<StopInks>> = g.stops.iter().map(|s| self.stop_inks(s)).collect();
        let has_spot = inks.iter().flatten().any(|i| !i.spots.is_empty());
        let on_paper = g.stops.iter().any(|s| self.is_paper_stop(s));
        if !(has_spot || overprint || on_paper && self.for_print() && !self.rgb_only) {
            return None;
        }
        let Some(inks) = inks.into_iter().collect::<Option<Vec<StopInks>>>() else {
            return self.unshaded(swatch, "a stop has no inks ([Registration])", has_spot);
        };
        // Without a spot to keep on its plate, an RGB stop makes the shading RGB.
        if !has_spot && inks.iter().any(|i| i.rgb) {
            return None;
        }
        // The midpoint after each stop, where it isn't halfway anyway: between two process colours that
        // are both RGB or both ink it is halfway in their own numbers, written as a stop of that colour
        // is, as `device_gradient_stops` has it. Elsewhere (beside a spot or mixed ink, Lab or `[Paper]`)
        // `None`: halfway between the inks as written.
        let is_rgb = |c: &Color| matches!(c, Color::Rgb { .. });
        let is_lab = |c: &Color| matches!(c, Color::Lab { .. });
        let shares_numbers = |a: &Color, b: &Color| is_rgb(a) == is_rgb(b) && !is_lab(a) && !is_lab(b);
        let middles: Vec<Option<[f32; 4]>> = g
            .stops
            .iter()
            .zip(inks.windows(2))
            .map(|(s, pair)| match pair {
                [StopInks { source: Some(a), .. }, StopInks { source: Some(b), .. }] if off_centre(s.midpoint) && shares_numbers(a, b) => {
                    Some(self.process_inks_of(&a.lerp(b, 0.5)))
                }
                _ => None,
            })
            .collect();
        // Spots in the order the stops name them; process inks a stop or a midpoint sets.
        let mut spots: Vec<(String, Color)> = Vec::new();
        let mut process = [false; 4];
        let mut uses = |v: &[f32; 4]| {
            for (used, v) in process.iter_mut().zip(v) {
                *used |= *v > 1e-6;
            }
        };
        middles.iter().flatten().for_each(&mut uses);
        for i in &inks {
            uses(&i.process);
            for (name, color, _) in &i.spots {
                if !spots.iter().any(|(n, _)| n == name) {
                    spots.push((name.clone(), *color));
                }
            }
        }
        let process: Vec<usize> = (0..4).filter(|j| process.get(*j).copied().unwrap_or(false)).collect();
        let space = match (spots.as_slice(), process.is_empty()) {
            // All four inks are painted either way.
            ([], false) if overprint && process.len() < 4 => match self.ink_space(&process, &[]) {
                Some(s) => Some(Space::DeviceN(s)),
                None => return self.unshaded(swatch, "its inks don't fit one DeviceN space", false),
            },
            ([], _) => None,
            ([(name, alternate)], true) => {
                Some(Space::Separation(SeparationSpace::new(SeparationColorant::Custom(name.clone()), regular(alternate, self.color_out()))))
            }
            _ => {
                if self.rgb_only {
                    return self.unshaded(swatch, "DeviceN isn't allowed in PDF/A", true);
                }
                match self.ink_space(&process, &spots) {
                    Some(s) => Some(Space::DeviceN(s)),
                    None => return self.unshaded(swatch, "its inks don't fit one DeviceN space", true),
                }
            }
        };
        let converted = inks.iter().filter(|i| i.converted).count();
        if has_spot && converted > 0 {
            self.warn(format!("Gradient `{swatch}`: {converted} stop(s) in RGB or Lab were converted to CMYK; colours may shift"));
        }
        // Tints per colorant at each authored stop.
        let process_tints = |p: &[f32; 4]| -> Vec<f32> {
            let mut v = vec![0.0f32; process.len() + spots.len()];
            for (slot, j) in v.iter_mut().zip(&process) {
                *slot = p.get(*j).copied().unwrap_or(0.0);
            }
            v
        };
        let tints: Vec<Vec<f32>> = inks
            .iter()
            .map(|i| {
                let mut v = process_tints(&i.process);
                for (name, _, tint) in &i.spots {
                    if let Some(slot) = spots.iter().position(|(n, _)| n == name).and_then(|k| v.get_mut(process.len() + k)) {
                        *slot = *tint;
                    }
                }
                v
            })
            .collect();
        // A midpoint becomes a stop of its own.
        let mut expanded: Vec<(f32, Vec<f32>, f32)> = Vec::with_capacity(tints.len() * 2);
        for (k, (s, v)) in g.stops.iter().zip(&tints).enumerate() {
            expanded.push((s.offset, v.clone(), s.opacity));
            let midpoint = s.midpoint.clamp(0.01, 0.99);
            if let (Some(n), Some(nv)) = (g.stops.get(k + 1), tints.get(k + 1))
                && off_centre(s.midpoint)
            {
                let mid = match middles.get(k).copied().flatten() {
                    Some(inks) => process_tints(&inks),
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
                    for (t, j) in v.iter().zip(&process) {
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

    /// Falls back to device colors, warning when that loses a spot ink.
    fn unshaded(&mut self, swatch: &str, why: &str, has_spot: bool) -> Option<Vec<Stop>> {
        if has_spot {
            self.warn(format!("gradient '{swatch}': spot inks printed as process color ({why})"));
        }
        None
    }
}
