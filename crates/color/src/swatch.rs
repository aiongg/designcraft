//! Document swatches with InDesign semantics: named swatches that page items reference by name,
//! the four special swatches (`[None]`, `[Paper]`, `[Black]`, `[Registration]`), process vs spot
//! colours, tints of a base swatch and gradient swatches. The default set's composition is ours;
//! the CMYK naming convention (`C=100 M=0 Y=0 K=0`) is a plain description of the ink values.

use std::borrow::Cow;

use serde::{Deserialize, Serialize};

use crate::mixed::{MixedInk, spot_color};
use crate::{Color, Gradient, GradientKind, GradientStop};

pub const NONE: &str = "[None]";
pub const PAPER: &str = "[Paper]";
pub const BLACK: &str = "[Black]";
pub const REGISTRATION: &str = "[Registration]";

/// Process colours print as CMYK separations; spot colours on their own plate.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ColorType {
    #[default]
    Process,
    Spot,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum SwatchValue {
    None,
    Paper {
        color: Color,
    },
    Registration,
    Color {
        color: Color,
        color_type: ColorType,
    },
    /// A tint (0..=1) of another colour swatch.
    Tint {
        base: String,
        tint: f32,
    },
    Gradient {
        gradient: Gradient,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Swatch {
    pub name: String,
    pub value: SwatchValue,
    /// Special swatches can't be deleted or renamed.
    #[serde(default)]
    pub locked: bool,
    /// User-named (false = the name is derived from the colour values and tracks edits).
    #[serde(default)]
    pub named: bool,
    /// An unnamed colour (mixed in the Color panel or picker): applied to objects but not
    /// listed in the Swatches panel until Add to Swatches.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hidden: bool,
    /// Every paint in this spot colour overprints what is beneath it. Read through
    /// [`overprints_by_default`]: it means nothing on a swatch that isn't a spot colour.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub overprint: bool,
    /// Made from a placed graphic's spot ink. While a graphic with an ink of this name is placed,
    /// the graphic defines the swatch; without one it is a swatch like any other.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub imported: bool,
    /// A mixed ink. `value` is then the process colour nearest to it ([`MixedInk::as_process`]), for
    /// what doesn't know mixed inks: look at this first.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mixed: Option<MixedInk>,
}

/// How a gradient swatch runs, for its icon and accessible name.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum GradientShape {
    Linear,
    Radial,
}

/// What a swatch is, derived from its definition ([`Swatch::kind`]) and never stored.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum SwatchKind {
    None,
    Registration,
    Paper,
    Black,
    Process,
    Spot,
    Tint,
    Gradient(GradientShape),
    MixedInk,
}

/// The type filters of the Swatches panel sort swatches into these.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SwatchClass {
    Color,
    Gradient,
    /// `[None]`, which every filter shows.
    NoneSwatch,
}

impl SwatchKind {
    pub fn class(self) -> SwatchClass {
        match self {
            SwatchKind::None => SwatchClass::NoneSwatch,
            SwatchKind::Gradient(_) => SwatchClass::Gradient,
            SwatchKind::Registration
            | SwatchKind::Paper
            | SwatchKind::Black
            | SwatchKind::Process
            | SwatchKind::Spot
            | SwatchKind::Tint
            | SwatchKind::MixedInk => SwatchClass::Color,
        }
    }
}

/// The colour model a swatch is defined in ([`Swatch::mode`]). The order is the one Sort by Color
/// Values lists the models in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[non_exhaustive]
pub enum SwatchMode {
    Cmyk,
    Lab,
    MixedInk,
    Rgb,
    Gray,
}

/// Finds a swatch of a list by its name.
pub type FindSwatch<'f, 'a> = &'f dyn Fn(&str) -> Option<&'a Swatch>;

fn find_in<'a>(swatches: &'a [Swatch]) -> impl Fn(&str) -> Option<&'a Swatch> {
    move |name| swatches.iter().find(|s| s.name == name)
}

/// How many tints of tints are followed to a colour.
pub const MAX_TINT_DEPTH: u8 = 8;

impl Swatch {
    pub fn kind(&self) -> SwatchKind {
        if self.mixed.is_some() {
            return SwatchKind::MixedInk;
        }
        match &self.value {
            SwatchValue::None => SwatchKind::None,
            SwatchValue::Registration => SwatchKind::Registration,
            SwatchValue::Paper { .. } => SwatchKind::Paper,
            SwatchValue::Color { .. } if self.name == BLACK => SwatchKind::Black,
            SwatchValue::Color { color_type: ColorType::Process, .. } => SwatchKind::Process,
            SwatchValue::Color { color_type: ColorType::Spot, .. } => SwatchKind::Spot,
            SwatchValue::Tint { .. } => SwatchKind::Tint,
            SwatchValue::Gradient { gradient } => SwatchKind::Gradient(match gradient.kind {
                GradientKind::Radial => GradientShape::Radial,
                GradientKind::Linear | GradientKind::Freeform => GradientShape::Linear,
            }),
        }
    }

    /// The swatch whose colour this one shows: itself, or for a tint the colour at the end of its
    /// bases. `None` when a base is missing or the bases go round in a circle.
    fn color_source<'s, 'a: 's>(&'s self, find: FindSwatch<'_, 'a>) -> Option<&'s Swatch> {
        let mut w: &'s Swatch = self;
        for _ in 0..=MAX_TINT_DEPTH {
            let SwatchValue::Tint { base, .. } = &w.value else { return Some(w) };
            w = find(base)?;
        }
        None
    }

    /// Whether the swatch prints as process or spot; a tint prints as its base in `swatches`.
    /// `None` for `[None]`, `[Paper]`, `[Registration]`, gradients and mixed inks, which print as both.
    pub fn color_type(&self, swatches: &[Swatch]) -> Option<ColorType> {
        self.color_type_with(&find_in(swatches))
    }

    /// [`Swatch::color_type`] in the list `find` looks in.
    pub fn color_type_with(&self, find: FindSwatch<'_, '_>) -> Option<ColorType> {
        let source = self.color_source(find)?;
        match source.value {
            SwatchValue::Color { color_type, .. } if source.mixed.is_none() => Some(color_type),
            _ => None,
        }
    }

    /// The colour model of the swatch; a tint has its base's in `swatches`. `None` for `[None]`,
    /// `[Registration]` and gradients.
    pub fn mode(&self, swatches: &[Swatch]) -> Option<SwatchMode> {
        self.mode_with(&find_in(swatches))
    }

    /// [`Swatch::mode`] in the list `find` looks in.
    pub fn mode_with(&self, find: FindSwatch<'_, '_>) -> Option<SwatchMode> {
        let source = self.color_source(find)?;
        if source.mixed.is_some() {
            return Some(SwatchMode::MixedInk);
        }
        match source.value {
            SwatchValue::Color { color, .. } | SwatchValue::Paper { color } => Some(match color {
                Color::Cmyk { .. } => SwatchMode::Cmyk,
                Color::Rgb { .. } => SwatchMode::Rgb,
                Color::Gray { .. } => SwatchMode::Gray,
                Color::Lab { .. } => SwatchMode::Lab,
            }),
            _ => None,
        }
    }

    /// Visits the name of every swatch this one is made from: a tint's base, a gradient's stop
    /// swatches, a mixed ink's spot inks.
    pub fn map_references(&mut self, visit: &mut dyn FnMut(&mut String)) {
        if let Some(mix) = &mut self.mixed {
            return mix.map_spots(visit);
        }
        match &mut self.value {
            SwatchValue::Tint { base, .. } => visit(base),
            SwatchValue::Gradient { gradient } => gradient.stops.iter_mut().filter_map(|s| s.swatch.as_mut()).for_each(visit),
            SwatchValue::None | SwatchValue::Paper { .. } | SwatchValue::Registration | SwatchValue::Color { .. } => {}
        }
    }

    /// The swatches this one is made from, by name, as [`Swatch::map_references`] visits them.
    pub fn references(&self) -> Vec<String> {
        if let Some(mix) = &self.mixed {
            return mix.spots().map(str::to_string).collect();
        }
        match &self.value {
            SwatchValue::Tint { base, .. } => vec![base.clone()],
            SwatchValue::Gradient { gradient } => gradient.stops.iter().filter_map(|s| s.swatch.clone()).collect(),
            SwatchValue::None | SwatchValue::Paper { .. } | SwatchValue::Registration | SwatchValue::Color { .. } => Vec::new(),
        }
    }

    /// Whether two swatches are defined alike, whatever their names. A gradient stop that takes
    /// its colour from a swatch is compared by that swatch, not by the colour it last had, and a
    /// mixed ink by its inks, whatever group it is in.
    /// [`Swatch::overprint`] isn't compared: a spot ink that comes from another document prints on
    /// the plate of the one here, with this document's setting, rather than on a second plate.
    pub fn same_definition(&self, other: &Swatch) -> bool {
        if self.mixed.is_some() || other.mixed.is_some() {
            return self.mixed.as_ref().map(|m| &m.parts) == other.mixed.as_ref().map(|m| &m.parts);
        }
        let (SwatchValue::Gradient { gradient: a }, SwatchValue::Gradient { gradient: b }) = (&self.value, &other.value) else {
            return self.value == other.value;
        };
        a.kind == b.kind
            && a.stops.len() == b.stops.len()
            && a.stops.iter().zip(&b.stops).all(|(x, y)| {
                x.offset == y.offset
                    && x.opacity == y.opacity
                    && x.midpoint == y.midpoint
                    && x.swatch == y.swatch
                    && (x.swatch.is_some() || x.color == y.color)
            })
    }

    pub fn color(name: &str, c: Color) -> Self {
        Swatch {
            name: name.into(),
            value: SwatchValue::Color { color: c, color_type: ColorType::Process },
            locked: false,
            named: true,
            hidden: false,
            overprint: false,
            imported: false,
            mixed: None,
        }
    }
    pub fn cmyk(c: f32, m: f32, y: f32, k: f32) -> Self {
        let col = Color::cmyk(c, m, y, k);
        Swatch {
            name: cmyk_name(c, m, y, k),
            value: SwatchValue::Color { color: col, color_type: ColorType::Process },
            locked: false,
            named: false,
            hidden: false,
            overprint: false,
            imported: false,
            mixed: None,
        }
    }
    /// Whether the swatch is a colour a tint can be based on: a process or spot colour.
    pub fn is_base_color(&self) -> bool {
        matches!(self.value, SwatchValue::Color { .. }) && self.mixed.is_none()
    }
    /// Whether the swatch is a spot ink, which prints on a plate of its own and which a mixed ink can hold.
    pub fn is_spot_color(&self) -> bool {
        matches!(self.value, SwatchValue::Color { color_type: ColorType::Spot, .. }) && self.mixed.is_none()
    }
    pub fn is_special(&self) -> bool {
        matches!(self.value, SwatchValue::None | SwatchValue::Paper { .. } | SwatchValue::Registration) || self.name == BLACK
    }
}

/// `C=100 M=0 Y=0 K=0`.
pub fn cmyk_name(c: f32, m: f32, y: f32, k: f32) -> String {
    let p = |v: f32| (v * 100.0).round() as i32;
    format!("C={} M={} Y={} K={}", p(c), p(m), p(y), p(k))
}

/// The name Name with Color Value gives a colour: `C=100 M=0 Y=0 K=0`, `R=16 G=128 B=128` or
/// `L=60 a=40 b=-30`.
pub fn value_name(c: Color) -> String {
    match c {
        Color::Cmyk { c, m, y, k } => cmyk_name(c, m, y, k),
        // `+ 0.0` as below.
        Color::Lab { l, a, b } => format!("L={} a={} b={}", l.round() + 0.0, a.round() + 0.0, b.round() + 0.0),
        other => {
            let [r, g, b] = other.to_rgb();
            // `+ 0.0` turns -0.0 into 0.0 so it prints as "0", not "-0".
            let p = |v: f32| (v * 255.0).round() + 0.0;
            format!("R={} G={} B={}", p(r), p(g), p(b))
        }
    }
}

/// The name of a `tint` (0 to 1) of swatch `base` that was given none: `Brand 40%`.
pub fn tint_name(base: &str, tint: f32) -> String {
    format!("{base} {}%", (tint * 100.0).round() + 0.0)
}

/// Resolve a swatch name + tint into a display colour. `None` for `[None]` or unknown names.
/// Gradients resolve to their first stop (callers that render gradients use [`resolve_gradient`]).
pub fn resolve(swatches: &[Swatch], name: &str, tint: f32) -> Option<Color> {
    resolve_with(&find_in(swatches), name, tint)
}

/// [`resolve`] in the list `find` looks in.
pub fn resolve_with(find: FindSwatch<'_, '_>, name: &str, tint: f32) -> Option<Color> {
    resolve_depth(find, name, tint, 0)
}

fn resolve_depth(find: FindSwatch<'_, '_>, name: &str, tint: f32, depth: u8) -> Option<Color> {
    if depth > MAX_TINT_DEPTH {
        return None;
    }
    let s = find(name)?;
    if let Some(mix) = &s.mixed {
        return Some(mix.shown(tint, &|name| spot_color(find, name)));
    }
    let base = match &s.value {
        SwatchValue::None => return None,
        SwatchValue::Paper { color } => return Some(*color),
        SwatchValue::Registration => Color::cmyk(1.0, 1.0, 1.0, 1.0),
        SwatchValue::Color { color, .. } => *color,
        SwatchValue::Tint { base, tint: t } => return resolve_depth(find, base, t * tint, depth + 1),
        SwatchValue::Gradient { gradient } => gradient.stops.first().map(|s| s.color)?,
    };
    Some(apply_tint(base, tint))
}

/// Whether paint in swatch `name` overprints because of the swatch: a spot colour set to overprint,
/// a tint of one, or a gradient that prints no other ink (each stop is one of these or `[Paper]`).
pub fn overprints_by_default(swatches: &[Swatch], name: &str) -> bool {
    overprints_by_default_with(&find_in(swatches), name)
}

/// [`overprints_by_default`] in the list `find` looks in.
pub fn overprints_by_default_with(find: FindSwatch<'_, '_>, name: &str) -> bool {
    let color = |n: &str| find(n).and_then(|s| s.color_source(find)).is_some_and(|s| s.overprint && s.is_spot_color());
    match find(name).map(|s| &s.value) {
        Some(SwatchValue::Gradient { gradient }) => {
            let mut stops = gradient.stops.iter().map(|s| s.swatch.as_deref()).filter(|s| *s != Some(PAPER)).peekable();
            stops.peek().is_some() && stops.all(|s| s.is_some_and(color))
        }
        _ => color(name),
    }
}

/// How far apart each value of two Lab colours may be for them to share an unnamed swatch.
const LAB_SAME: f32 = 0.05;

/// Whether two colours can share an unnamed swatch: the same model with the same numbers, CMYK to a whole percent, RGB
/// and grey to one step in 255, and Lab, whose values stay as entered, to within [`LAB_SAME`].
pub fn same_unnamed(a: Color, b: Color) -> bool {
    let same = |a: &[f32], b: &[f32], steps: f32| a.iter().zip(b).all(|(a, b)| (a * steps).round() == (b * steps).round());
    match (a, b) {
        (Color::Cmyk { c, m, y, k }, Color::Cmyk { c: c2, m: m2, y: y2, k: k2 }) => same(&[c, m, y, k], &[c2, m2, y2, k2], 100.0),
        (Color::Rgb { r, g, b }, Color::Rgb { r: r2, g: g2, b: b2 }) => same(&[r, g, b], &[r2, g2, b2], 255.0),
        (Color::Gray { k }, Color::Gray { k: k2 }) => same(&[k], &[k2], 255.0),
        (Color::Lab { l, a, b }, Color::Lab { l: l2, a: a2, b: b2 }) => [l - l2, a - a2, b - b2].iter().all(|d| d.abs() <= LAB_SAME),
        _ => false,
    }
}

pub fn resolve_gradient<'a>(swatches: &'a [Swatch], name: &str) -> Option<&'a Gradient> {
    match &swatches.iter().find(|s| s.name == name)?.value {
        SwatchValue::Gradient { gradient } => Some(gradient),
        _ => None,
    }
}

/// `gradient`, whose stops name swatches of the list `find` looks in, as the canvas, the chips and the gradient ramps blend
/// it. In a `print` document its Lab stops are inks ([`Gradient::lab_as_inks`]), but one on a spot swatch, or on a tint of
/// one, keeps its colour, so that it matches a solid in that swatch. The Ink Manager's aliases and conversions change
/// neither the solid nor the stop. A mixed ink is no spot swatch: a Lab stop on one is ink.
pub fn blended_gradient<'g>(find: FindSwatch<'_, '_>, gradient: &'g Gradient, print: bool) -> Cow<'g, Gradient> {
    if !print {
        return Cow::Borrowed(gradient);
    }
    let on_spot = |s: &GradientStop| s.swatch.as_deref().and_then(find).and_then(|w| w.color_type_with(find)) == Some(ColorType::Spot);
    gradient.lab_as_inks_but(&crate::cms::active(), &on_spot)
}

/// Why a gradient stop can't take its colour from a swatch ([`stop_color`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum StopRefusal {
    /// No swatch has that name.
    Missing,
    /// The swatch is a gradient.
    Gradient,
    /// `[None]` and `[Registration]`, or a tint of one.
    Special,
    /// A tint whose base is gone.
    NoColor,
}

/// The colour a gradient stop on swatch `name` shows: that of a colour, a tint or `[Paper]`.
pub fn stop_color(swatches: &[Swatch], name: &str) -> Result<Color, StopRefusal> {
    stop_color_with(&find_in(swatches), name)
}

/// [`stop_color`] in the list `find` looks in.
pub fn stop_color_with(find: FindSwatch<'_, '_>, name: &str) -> Result<Color, StopRefusal> {
    match find(name).ok_or(StopRefusal::Missing)?.color_source(find).map(|s| &s.value) {
        Some(SwatchValue::Gradient { .. }) => Err(StopRefusal::Gradient),
        Some(SwatchValue::None | SwatchValue::Registration) => Err(StopRefusal::Special),
        Some(SwatchValue::Paper { .. } | SwatchValue::Color { .. }) => resolve_with(find, name, 1.0).ok_or(StopRefusal::NoColor),
        Some(SwatchValue::Tint { .. }) | None => Err(StopRefusal::NoColor),
    }
}

/// Whether swatch `name` is `[Paper]` or a tint of it: it shows the paper colour and prints no ink.
pub fn is_paper(swatches: &[Swatch], name: &str) -> bool {
    is_paper_with(&find_in(swatches), name)
}

/// [`is_paper`] in the list `find` looks in.
pub fn is_paper_with(find: FindSwatch<'_, '_>, name: &str) -> bool {
    find(name).and_then(|w| w.color_source(find)).is_some_and(|w| matches!(w.value, SwatchValue::Paper { .. }))
}

/// Tint = ink percentage: CMYK/Gray components scale; RGB and Lab mix towards white.
pub fn apply_tint(c: Color, tint: f32) -> Color {
    let t = tint.clamp(0.0, 1.0);
    if (t - 1.0).abs() < f32::EPSILON {
        return c;
    }
    match c {
        Color::Cmyk { c, m, y, k } => Color::cmyk(c * t, m * t, y * t, k * t),
        Color::Gray { k } => Color::gray(k * t),
        Color::Rgb { r, g, b } => Color::rgb(1.0 - (1.0 - r) * t, 1.0 - (1.0 - g) * t, 1.0 - (1.0 - b) * t),
        Color::Lab { l, a, b } => Color::lab(100.0 - (100.0 - l) * t, a * t, b * t),
    }
}

/// A new document's swatches, in panel order: InDesign's four specials, then its six process
/// colours (cyan, magenta, yellow, red, green and blue as C=15 M=100 Y=100, C=75 M=5 Y=100 and
/// C=100 M=90 Y=10).
pub fn default_swatches() -> Vec<Swatch> {
    let special = |name: &str, value: SwatchValue| Swatch {
        name: name.into(),
        value,
        locked: true,
        named: true,
        hidden: false,
        overprint: false,
        imported: false,
        mixed: None,
    };
    let mut v = vec![
        special(NONE, SwatchValue::None),
        special(REGISTRATION, SwatchValue::Registration),
        special(PAPER, SwatchValue::Paper { color: Color::WHITE }),
        special(BLACK, SwatchValue::Color { color: Color::cmyk(0.0, 0.0, 0.0, 1.0), color_type: ColorType::Process }),
    ];
    for (c, m, y, k) in
        [(1.0, 0.0, 0.0, 0.0), (0.0, 1.0, 0.0, 0.0), (0.0, 0.0, 1.0, 0.0), (0.15, 1.0, 1.0, 0.0), (0.75, 0.05, 1.0, 0.0), (1.0, 0.9, 0.1, 0.0)]
    {
        v.push(Swatch::cmyk(c, m, y, k));
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn value_name_has_no_negative_zero() {
        assert_eq!(value_name(Color::rgb(-0.001, 0.5, 1.0)), "R=0 G=128 B=255");
    }

    #[test]
    fn defaults_start_with_specials() {
        let s = default_swatches();
        assert_eq!(s[0].name, NONE);
        assert_eq!(s[3].name, BLACK);
        assert!(s[..4].iter().all(|s| s.locked));
        assert!(s.iter().any(|s| s.name == "C=100 M=0 Y=0 K=0"));
    }

    /// The Swatches panel of a new InDesign document (Zero2Graphic's page layout tutorial, 3:22).
    #[test]
    fn defaults_are_indesigns_ten() {
        let names: Vec<String> = default_swatches().into_iter().map(|s| s.name).collect();
        assert_eq!(
            names,
            [
                "[None]",
                "[Registration]",
                "[Paper]",
                "[Black]",
                "C=100 M=0 Y=0 K=0",
                "C=0 M=100 Y=0 K=0",
                "C=0 M=0 Y=100 K=0",
                "C=15 M=100 Y=100 K=0",
                "C=75 M=5 Y=100 K=0",
                "C=100 M=90 Y=10 K=0",
            ]
        );
    }

    #[test]
    fn resolves_tints_and_specials() {
        let mut s = default_swatches();
        s.push(Swatch {
            name: "Half cyan".into(),
            value: SwatchValue::Tint { base: "C=100 M=0 Y=0 K=0".into(), tint: 0.5 },
            locked: false,
            named: true,
            hidden: false,
            overprint: false,
            imported: false,
            mixed: None,
        });
        assert_eq!(resolve(&s, NONE, 1.0), None);
        assert_eq!(resolve(&s, PAPER, 1.0), Some(Color::WHITE));
        assert_eq!(resolve(&s, BLACK, 0.4), Some(Color::cmyk(0.0, 0.0, 0.0, 0.4)));
        assert_eq!(resolve(&s, "Half cyan", 0.5), Some(Color::cmyk(0.25, 0.0, 0.0, 0.0)));
        assert_eq!(resolve(&s, "missing", 1.0), None);
    }

    /// On the canvas of a print document a Lab stop on a spot swatch, or on a tint that leads to one, keeps its colour;
    /// every other Lab stop is ink, and a stop in another model stays as it is.
    #[test]
    fn only_lab_stops_on_spot_swatches_keep_their_colour_in_print() {
        let lab = Color::lab(60.0, 90.0, 70.0);
        let swatch = |name: &str, value| Swatch { value, ..Swatch::color(name, lab) };
        let tint = |base: &str| SwatchValue::Tint { base: base.into(), tint: 0.5 };
        let colored = |color, color_type| SwatchValue::Color { color, color_type };
        let mixed = Some(MixedInk { parts: Vec::new(), group: None });
        let list = [
            swatch("Spot", colored(lab, ColorType::Spot)),
            swatch("Ink spot", colored(Color::cmyk(0.0, 0.8, 0.9, 0.0), ColorType::Spot)),
            swatch("Process", colored(lab, ColorType::Process)),
            swatch("Spot tint", tint("Spot")),
            swatch("Tint of tint", tint("Spot tint")),
            swatch("Process tint", tint("Process")),
            swatch("Orphan", tint("Gone")),
            swatch("Loop", tint("Loop")),
            Swatch { mixed, ..swatch("Mixed", colored(lab, ColorType::Spot)) },
        ];
        let cases = [
            (Some("Spot"), true),
            (Some("Spot tint"), true),
            (Some("Tint of tint"), true),
            (Some("Process"), false),
            (Some("Process tint"), false),
            (Some("Mixed"), false),
            (Some("Orphan"), false),
            (Some("Loop"), false),
            (Some("Gone"), false),
            (None, false),
        ];
        let inks = Color::cmyk(0.0, 0.8, 0.9, 0.0);
        let stop = |offset, color, name: Option<&str>| GradientStop { swatch: name.map(str::to_owned), ..GradientStop::new(offset, color) };
        for (name, kept) in cases {
            let g = Gradient { kind: GradientKind::Linear, stops: vec![stop(0.0, lab, name), stop(1.0, inks, Some("Ink spot"))] };
            let shown = blended_gradient(&find_in(&list), &g, true);
            if kept {
                assert_eq!(*shown, g, "{name:?}");
            } else {
                assert!(matches!(shown.stops[0].color, Color::Cmyk { .. }), "{name:?}: {:?}", shown.stops[0].color);
                assert_eq!(shown.stops[1], g.stops[1], "{name:?}");
            }
            assert_eq!(*blended_gradient(&find_in(&list), &g, false), g, "{name:?}, not for print");
        }
    }

    #[test]
    fn tint_cycles_terminate() {
        let s = vec![
            Swatch {
                name: "a".into(),
                value: SwatchValue::Tint { base: "b".into(), tint: 0.5 },
                locked: false,
                named: true,
                hidden: false,
                overprint: false,
                imported: false,
                mixed: None,
            },
            Swatch {
                name: "b".into(),
                value: SwatchValue::Tint { base: "a".into(), tint: 0.5 },
                locked: false,
                named: true,
                hidden: false,
                overprint: false,
                imported: false,
                mixed: None,
            },
        ];
        assert_eq!(resolve(&s, "a", 1.0), None);
    }

    #[test]
    fn rgb_tint_mixes_to_white() {
        let c = apply_tint(Color::rgb(1.0, 0.0, 0.0), 0.5);
        assert_eq!(c, Color::rgb(1.0, 0.5, 0.5));
    }
}
