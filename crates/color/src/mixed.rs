//! Mixed inks: colours that print as percentages of a spot ink with process inks or other spot inks,
//! and the groups of them made from a series of percentages per ink.
//!
//! A mixed ink is a [`Swatch`] with [`Swatch::mixed`]. The swatch's value is a CMYK approximation, for
//! what knows nothing of mixed inks; [`MixedInk::shown`] is the colour on screen.

use std::collections::HashSet;
use std::fmt;

use serde::{Deserialize, Serialize};

use crate::swatch::{Swatch, SwatchValue, apply_tint};
use crate::{Color, ColorType, cms};

/// The most inks a mixed ink has, included or not.
pub const MAX_PARTS: usize = 8;
/// The most swatches one group is made with.
pub const MAX_GROUP_SWATCHES: u64 = 1000;
/// The highest Repeat of an ink of a group.
pub const MAX_REPEAT: u32 = 99;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ProcessInk {
    Cyan,
    Magenta,
    Yellow,
    Black,
}

impl ProcessInk {
    /// In the order of a CMYK colour's components.
    pub const ALL: [ProcessInk; 4] = [ProcessInk::Cyan, ProcessInk::Magenta, ProcessInk::Yellow, ProcessInk::Black];

    pub fn name(self) -> &'static str {
        match self {
            ProcessInk::Cyan => "Cyan",
            ProcessInk::Magenta => "Magenta",
            ProcessInk::Yellow => "Yellow",
            ProcessInk::Black => "Black",
        }
    }

    /// The ink of that name, in any case.
    pub fn named(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|p| p.name().eq_ignore_ascii_case(name))
    }
}

/// An ink a mixed ink is made of.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum InkRef {
    Process(ProcessInk),
    /// A spot swatch, by name.
    Spot(String),
}

impl InkRef {
    pub fn name(&self) -> &str {
        match self {
            InkRef::Process(p) => p.name(),
            InkRef::Spot(name) => name,
        }
    }

    pub fn is_spot(&self) -> bool {
        matches!(self, InkRef::Spot(_))
    }

    fn spot_mut(&mut self) -> Option<&mut String> {
        match self {
            InkRef::Spot(name) => Some(name),
            InkRef::Process(_) => None,
        }
    }
}

fn yes() -> bool {
    true
}

fn is_true(v: &bool) -> bool {
    *v
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InkPart {
    pub ink: InkRef,
    /// 0 to 100.
    pub percent: f32,
    /// Off: the ink is left out of the colour and of output, and keeps its percentage. Only a group
    /// ([`GroupInk::included`]) turns an ink off, for all its swatches.
    #[serde(default = "yes", skip_serializing_if = "is_true")]
    pub included: bool,
}

impl InkPart {
    pub fn new(ink: InkRef, percent: f32) -> Self {
        InkPart { ink, percent, included: true }
    }

    /// The percentage as a fraction, whatever a file holds.
    fn fraction(&self) -> f32 {
        unit(self.percent / 100.0)
    }
}

/// `v` within 0 to 1; what isn't a number is 0.
fn unit(v: f32) -> f32 {
    if v.is_finite() { v.clamp(0.0, 1.0) } else { 0.0 }
}

/// A percentage as mixed inks hold it: to one decimal.
pub fn whole_tenths(percent: f64) -> f32 {
    ((percent * 10.0).round() / 10.0) as f32
}

/// The inks and percentages of a mixed ink swatch.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MixedInk {
    pub parts: Vec<InkPart>,
    /// The mixed ink group the swatch belongs to, by name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
}

/// Why inks don't make a mixed ink. The text is the one commands answer with.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MixFault {
    Percent,
    NotSpot(String),
    Twice(String),
    TooMany,
    TooFew,
    NoSpot,
}

impl fmt::Display for MixFault {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            MixFault::Percent => write!(f, "percent: 0 to 100"),
            MixFault::NotSpot(name) => write!(f, "`{name}` isn't a spot swatch"),
            MixFault::Twice(name) => write!(f, "`{name}` is there twice"),
            MixFault::TooMany => write!(f, "a mixed ink has at most {MAX_PARTS} inks"),
            MixFault::TooFew => write!(f, "a mixed ink needs at least two inks"),
            MixFault::NoSpot => write!(f, "a mixed ink needs at least one spot ink"),
        }
    }
}

/// Whether `inks`, each with whether it is included, make a mixed ink. `is_spot` tells the document's
/// spot swatches.
pub fn check_inks<'a>(inks: impl IntoIterator<Item = (&'a InkRef, bool)>, is_spot: &dyn Fn(&str) -> bool) -> Result<(), MixFault> {
    let mut seen = HashSet::new();
    let (mut included, mut spots) = (0, 0);
    for (ink, on) in inks {
        if let InkRef::Spot(name) = ink
            && !is_spot(name)
        {
            return Err(MixFault::NotSpot(name.clone()));
        }
        if !seen.insert(ink) {
            return Err(MixFault::Twice(ink.name().to_string()));
        }
        if on {
            included += 1;
            spots += usize::from(ink.is_spot());
        }
    }
    if seen.len() > MAX_PARTS {
        Err(MixFault::TooMany)
    } else if included < 2 {
        Err(MixFault::TooFew)
    } else if spots == 0 {
        Err(MixFault::NoSpot)
    } else {
        Ok(())
    }
}

/// `under` with `over` printed on it, per channel: `1 - (1 - under) * (1 - over)`. How the process
/// equivalent of a spot ink joins process inks.
pub fn fold_inks(under: [f32; 4], over: [f32; 4]) -> [f32; 4] {
    let mut out = under;
    for (u, o) in out.iter_mut().zip(over) {
        *u = 1.0 - (1.0 - unit(*u)) * (1.0 - unit(o));
    }
    out
}

/// A colour's inks through the active colour settings.
pub fn process_equivalent(c: &Color) -> [f32; 4] {
    match *c {
        Color::Cmyk { c, m, y, k } => [c, m, y, k].map(unit),
        Color::Gray { k } => [0.0, 0.0, 0.0, unit(k)],
        ref c => {
            let cms = cms::active();
            cms.to_cmyk(c, cms.settings().intent).map(unit)
        }
    }
}

/// `12.5%`, `40%`.
pub fn percent_text(percent: f32) -> String {
    format!("{}%", whole_tenths(f64::from(percent)) + 0.0)
}

impl MixedInk {
    pub fn new(parts: Vec<InkPart>) -> Self {
        MixedInk { parts, group: None }
    }

    /// Whether the parts make a mixed ink ([`check_inks`]) and have sound percentages.
    pub fn check(&self, is_spot: &dyn Fn(&str) -> bool) -> Result<(), MixFault> {
        if self.parts.iter().any(|p| !(0.0..=100.0).contains(&p.percent)) {
            return Err(MixFault::Percent);
        }
        check_inks(self.parts.iter().map(|p| (&p.ink, p.included)), is_spot)
    }

    /// The included inks with their fractions at `tint`.
    pub fn amounts(&self, tint: f32) -> impl Iterator<Item = (&InkRef, f32)> {
        self.parts.iter().filter(|p| p.included).map(move |p| (&p.ink, p.fraction() * unit(tint)))
    }

    /// The process inks at `tint`, in the order of [`ProcessInk::ALL`].
    fn process(&self, tint: f32) -> [f32; 4] {
        let mut out = [0.0; 4];
        for (ink, amount) in self.amounts(tint) {
            if let InkRef::Process(p) = ink
                && let Some(slot) = out.get_mut(*p as usize)
            {
                *slot = unit(*slot + amount);
            }
        }
        out
    }

    /// The colour on screen at `tint`: the process inks through the colour settings, and each spot ink
    /// multiplied over them in its own colour (`spot`), as the plates' composite shows them. A spot ink
    /// without a colour is left out.
    pub fn shown(&self, tint: f32, spot: &dyn Fn(&str) -> Option<Color>) -> Color {
        let [c, m, y, k] = self.process(tint);
        let mut rgb = Color::cmyk(c, m, y, k).to_rgb();
        for (ink, amount) in self.amounts(tint) {
            let InkRef::Spot(name) = ink else { continue };
            let Some(color) = spot(name) else { continue };
            for (under, over) in rgb.iter_mut().zip(apply_tint(color, amount).to_rgb()) {
                *under = unit(*under) * unit(over);
            }
        }
        cms::active().color_shown_as(rgb)
    }

    /// The process colour that comes nearest: the process inks with the process equivalent of each spot
    /// ink (`spot`) laid over them.
    pub fn as_process(&self, spot: &dyn Fn(&str) -> Option<Color>) -> Color {
        let mut inks = self.process(1.0);
        for (ink, amount) in self.amounts(1.0) {
            if let InkRef::Spot(name) = ink
                && let Some(color) = spot(name)
            {
                inks = fold_inks(inks, process_equivalent(&color).map(|v| v * amount));
            }
        }
        let [c, m, y, k] = inks;
        Color::cmyk(c, m, y, k)
    }

    /// The name of a mixed ink nobody named: "Gold 40% + Cyan 20%", spot inks first.
    pub fn parts_name(&self) -> String {
        let on = || self.parts.iter().filter(|p| p.included);
        let parts = on().filter(|p| p.ink.is_spot()).chain(on().filter(|p| !p.ink.is_spot()));
        parts.map(|p| format!("{} {}", p.ink.name(), percent_text(p.percent))).collect::<Vec<_>>().join(" + ")
    }

    pub fn uses_spot(&self, name: &str) -> bool {
        self.parts.iter().any(|p| matches!(&p.ink, InkRef::Spot(n) if n == name))
    }

    /// Visits the name of each spot ink, included or not.
    pub fn map_spots(&mut self, visit: &mut dyn FnMut(&mut String)) {
        self.parts.iter_mut().filter_map(|p| p.ink.spot_mut()).for_each(visit);
    }

    pub fn spots(&self) -> impl Iterator<Item = &str> {
        self.parts.iter().filter(|p| p.ink.is_spot()).map(|p| p.ink.name())
    }
}

/// The colour of spot swatch `name` in the list `find` looks in; `None` for any other swatch.
pub(crate) fn spot_color<'a>(find: &dyn Fn(&str) -> Option<&'a Swatch>, name: &str) -> Option<Color> {
    match find(name)? {
        Swatch { value: SwatchValue::Color { color, color_type: ColorType::Spot }, mixed: None, .. } => Some(*color),
        _ => None,
    }
}

/// An ink of a mixed ink group, with the series its swatches were made from.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GroupInk {
    pub ink: InkRef,
    #[serde(default = "yes", skip_serializing_if = "is_true")]
    pub included: bool,
    /// The first percentage.
    #[serde(default)]
    pub initial: f32,
    /// How many percentages follow the first.
    #[serde(default)]
    pub repeat: u32,
    /// How much each adds to the one before.
    #[serde(default)]
    pub increment: f32,
}

/// Mixed inks that share their inks. The group is a row of the Swatches panel and not a swatch.
/// [`MixedInk::group`] says which swatches belong to it; `children` puts them in order.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MixedInkGroup {
    pub name: String,
    pub inks: Vec<GroupInk>,
    #[serde(default)]
    pub children: Vec<String>,
}

/// Why the series of a group's inks make no group. The text is the one commands answer with.
#[derive(Clone, Debug, PartialEq)]
pub enum SeriesFault {
    Inks(MixFault),
    Repeat,
    /// The ink, its first percentage over 100 and the step that is.
    Over {
        ink: String,
        percent: f32,
        step: u32,
    },
    TooMany(u64),
}

impl fmt::Display for SeriesFault {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SeriesFault::Inks(fault) => fault.fmt(f),
            SeriesFault::Repeat => write!(f, "repeat: 0 to {MAX_REPEAT}"),
            SeriesFault::Over { ink, percent, step } => {
                write!(f, "`{ink}` reaches {} (step {step}); give cap:true to limit it to 100%", percent_text(*percent))
            }
            SeriesFault::TooMany(n) => write!(f, "this would create {n} swatches; the most is {MAX_GROUP_SWATCHES}"),
        }
    }
}

/// The swatches a group's series make.
#[derive(Clone, Debug, PartialEq)]
pub struct GroupPlan {
    /// The inks of each swatch, the last included ink changing fastest.
    pub mixes: Vec<Vec<InkPart>>,
    /// Whether a percentage over 100 was limited.
    pub capped: bool,
}

impl GroupInk {
    /// The percentages of the series, before any limit.
    fn series(&self) -> impl Iterator<Item = (u32, f64)> {
        let (first, step) = (f64::from(self.initial), f64::from(self.increment));
        (0..=self.repeat).map(move |i| (i, (first + f64::from(i) * step).max(0.0)))
    }
}

/// The swatches the series of `inks` make. An ink that isn't included takes part with its first
/// percentage and stays off. `cap` limits percentages over 100, which are refused without it.
pub fn plan_group(inks: &[GroupInk], cap: bool, is_spot: &dyn Fn(&str) -> bool) -> Result<GroupPlan, SeriesFault> {
    let percent = |v: f32| (0.0..=100.0).contains(&v);
    if inks.iter().any(|i| !percent(i.initial) || !percent(i.increment)) {
        return Err(SeriesFault::Inks(MixFault::Percent));
    }
    if inks.iter().any(|i| i.repeat > MAX_REPEAT) {
        return Err(SeriesFault::Repeat);
    }
    check_inks(inks.iter().map(|i| (&i.ink, i.included)), is_spot).map_err(SeriesFault::Inks)?;
    let count = inks.iter().filter(|i| i.included).fold(1u64, |n, i| n.saturating_mul(u64::from(i.repeat) + 1));
    if count > MAX_GROUP_SWATCHES {
        return Err(SeriesFault::TooMany(count));
    }
    let mut capped = false;
    let mut mixes: Vec<Vec<InkPart>> = vec![Vec::new()];
    for ink in inks {
        let mut values = Vec::new();
        for (step, v) in ink.series().take(if ink.included { usize::MAX } else { 1 }) {
            let v = whole_tenths(v);
            if v > 100.0 {
                if !cap {
                    return Err(SeriesFault::Over { ink: ink.ink.name().to_string(), percent: v, step });
                }
                capped = true;
            }
            values.push(v.min(100.0));
        }
        mixes = mixes
            .iter()
            .flat_map(|mix| {
                values.iter().map(move |v| {
                    let mut mix = mix.clone();
                    mix.push(InkPart { ink: ink.ink.clone(), percent: *v, included: ink.included });
                    mix
                })
            })
            .collect();
    }
    Ok(GroupPlan { mixes, capped })
}

impl MixedInkGroup {
    /// Visits the name of each spot ink, included or not.
    pub fn map_spots(&mut self, visit: &mut dyn FnMut(&mut String)) {
        self.inks.iter_mut().filter_map(|i| i.ink.spot_mut()).for_each(visit);
    }

    /// The name of the group's `n`th swatch, counting from 1.
    pub fn child_name(group: &str, n: usize) -> String {
        format!("{group} Swatch {n}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spot(name: &str) -> InkRef {
        InkRef::Spot(name.into())
    }

    fn cheap_random(seed: &mut u64) -> u64 {
        *seed ^= *seed << 13;
        *seed ^= *seed >> 7;
        *seed ^= *seed << 17;
        *seed
    }

    /// The swatches of generated series against counting in a mixed-radix number: swatch `n` has, for each
    /// ink, the step that is `n`'s digit there, the last ink's digit being the lowest.
    #[test]
    fn a_groups_swatches_run_through_every_combination_of_its_series() {
        let inks = [InkRef::Process(ProcessInk::Cyan), spot("Gold"), InkRef::Process(ProcessInk::Black), spot("Navy")];
        let mut seed = 0x9e37_79b9_7f4a_7c15;
        let (mut capped, mut refused, mut too_many) = (0, 0, 0);
        for _ in 0..400 {
            let series: Vec<GroupInk> = inks
                .iter()
                .map(|ink| {
                    let mut up_to = |n: u64| (cheap_random(&mut seed) % n) as u32;
                    GroupInk {
                        ink: ink.clone(),
                        included: up_to(4) != 0,
                        initial: up_to(1001) as f32 / 10.0,
                        repeat: up_to(8),
                        increment: up_to(400) as f32 / 10.0,
                    }
                })
                .collect();
            let on: Vec<&GroupInk> = series.iter().filter(|i| i.included).collect();
            let all = |_: &str| true;
            let plan = plan_group(&series, true, &all);
            if on.len() < 2 || !on.iter().any(|i| i.ink.is_spot()) {
                assert!(matches!(plan, Err(SeriesFault::Inks(_))), "{series:?}");
                continue;
            }
            let count: usize = on.iter().map(|i| i.repeat as usize + 1).product();
            if count > 1000 {
                assert_eq!(plan, Err(SeriesFault::TooMany(count as u64)));
                too_many += 1;
                continue;
            }
            let plan = plan.unwrap();
            assert_eq!(plan.mixes.len(), count);
            let mut over = false;
            for (n, mix) in plan.mixes.iter().enumerate() {
                let mut rest = n;
                for (ink, part) in series.iter().zip(mix).rev() {
                    let step = if ink.included { rest % (ink.repeat as usize + 1) } else { 0 };
                    if ink.included {
                        rest /= ink.repeat as usize + 1;
                    }
                    let tenths = (ink.initial * 10.0).round() as i64 + step as i64 * (ink.increment * 10.0).round() as i64;
                    over |= tenths > 1000;
                    assert_eq!((&part.ink, part.included), (&ink.ink, ink.included));
                    assert_eq!((part.percent * 10.0).round() as i64, tenths.min(1000), "swatch {n} of {series:?}");
                }
            }
            assert_eq!(plan.capped, over);
            let uncapped = plan_group(&series, false, &all);
            assert_eq!(matches!(uncapped, Err(SeriesFault::Over { .. })), over);
            if over {
                refused += 1;
            } else {
                assert_eq!(uncapped.unwrap(), plan);
            }
            capped += usize::from(over);
        }
        assert!(capped > 20 && refused > 20 && too_many > 20, "every outcome is generated: {capped} {refused} {too_many}");
    }

    #[test]
    fn percentages_no_command_takes_are_read_as_none_or_all_of_an_ink() {
        for (stored, used) in [(f32::NAN, 0.0), (f32::INFINITY, 0.0), (-5.0, 0.0), (1e9, 1.0)] {
            let mix = MixedInk::new(vec![InkPart::new(InkRef::Process(ProcessInk::Cyan), stored), InkPart::new(spot("Gone"), stored)]);
            let nothing = |_: &str| None;
            assert_eq!(mix.as_process(&nothing), Color::cmyk(used, 0.0, 0.0, 0.0), "{stored}");
            assert!(mix.shown(1.0, &nothing).to_rgb().iter().all(|v| v.is_finite()));
            assert_eq!(mix.check(&|_| true), Err(MixFault::Percent), "{stored}");
        }
    }
}
