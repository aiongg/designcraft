use std::ops::RangeInclusive;

use super::{BlendMode, Deserialize, Serialize, is_default};

/// What can be entered for the size of a shadow, glow, bevel or satin and for a bevel's softening, in points. A
/// document can hold a value outside this range or the ones below: it is drawn as it is, and stays until another one is
/// entered in its place ([`Effects::sanitized_over`]).
pub const EFFECT_SIZES: RangeInclusive<f64> = 0.0..=144.0;
/// What can be entered for the distance of a shadow or satin, in points.
pub const EFFECT_DISTANCES: RangeInclusive<f64> = 0.0..=1000.0;
/// What can be entered for a shadow's offset to the side or down, in points. They make its distance, which is held to
/// [`EFFECT_DISTANCES`].
pub const SHADOW_OFFSETS: RangeInclusive<f64> = -1000.0..=1000.0;
/// What can be entered for a bevel's depth, in percent.
pub const BEVEL_DEPTHS: RangeInclusive<f64> = 0.0..=1000.0;
/// What can be entered for the widths of the basic and the directional feather, in points.
pub const FEATHER_WIDTHS: RangeInclusive<f64> = 0.0..=10_000.0;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct DropShadow {
    pub on: bool,
    pub color: String,
    pub opacity: f32,
    #[serde(deserialize_with = "angle_in")]
    pub angle: f64,
    /// Use Global Light (the document angle instead of `angle`).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub global_light: bool,
    pub distance: f64,
    pub size: f64,
    pub spread: f64,
    /// How the shadow blends with what's behind it (InDesign: Multiply). A document saved before
    /// effects had modes reads Normal, as they were drawn then.
    #[serde(default = "normal_blend")]
    pub mode: BlendMode,
    /// Grain in the shadow's opacity: percent, 0 to 100.
    #[serde(skip_serializing_if = "is_default", deserialize_with = "percent_in")]
    pub noise: f64,
    /// Object Knocks Out Shadow: no shadow under the object, so a translucent one shows what is behind it instead.
    #[serde(skip_serializing_if = "is_default")]
    pub knockout: bool,
    /// Shadow Honors Other Effects: the object casts its shadow as its feathers, its outer glow and the bands of its
    /// bevel outside its edge leave it, instead of as it is without them.
    #[serde(skip_serializing_if = "is_default")]
    pub honors_effects: bool,
}

/// A percentage read from a file or a patch, kept in 0 to 100.
fn percent_in<'de, D: serde::Deserializer<'de>>(d: D) -> Result<f64, D::Error> {
    f64::deserialize(d).map(|v| v.clamp(0.0, 100.0))
}

/// A light's height read from a file or a patch, kept in 0 to 90 degrees.
fn altitude_in<'de, D: serde::Deserializer<'de>>(d: D) -> Result<f64, D::Error> {
    f64::deserialize(d).map(|v| v.clamp(0.0, 90.0))
}

/// An angle read from a file or a patch, as [`wrap_angle`] spells it. Every angle is read this way, so that an effect
/// just read equals the same one after [`Effects::sanitized`].
pub(crate) fn angle_in<'de, D: serde::Deserializer<'de>>(d: D) -> Result<f64, D::Error> {
    f64::deserialize(d).map(|v| if v.is_finite() { wrap_angle(v) } else { 0.0 })
}

/// `deg` turned into -180 (exclusive) to 180 degrees, so that a direction has one spelling. An angle already there is
/// returned as it is, without a rounding error.
pub fn wrap_angle(deg: f64) -> f64 {
    if deg > -180.0 && deg <= 180.0 {
        return deg;
    }
    let a = (deg + 180.0).rem_euclid(360.0) - 180.0;
    if a <= -180.0 { 180.0 } else { a }
}

/// The blend of an effect saved before effects had one.
fn normal_blend() -> BlendMode {
    BlendMode::Normal
}

impl Default for DropShadow {
    fn default() -> Self {
        DropShadow {
            on: false,
            mode: BlendMode::Multiply,
            color: designcraft_color::swatch::BLACK.into(),
            opacity: 0.75,
            angle: 120.0,
            distance: 7.0,
            size: 5.0,
            spread: 0.0,
            global_light: false,
            noise: 0.0,
            knockout: false,
            honors_effects: false,
        }
    }
}

/// Inner shadow: a blurred, offset shadow inside the object's edge.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct InnerShadow {
    pub on: bool,
    pub color: String,
    pub opacity: f32,
    #[serde(deserialize_with = "angle_in")]
    pub angle: f64,
    /// Use Global Light (the document angle instead of `angle`).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub global_light: bool,
    pub distance: f64,
    pub size: f64,
    /// Percentage (0–100) of `size` that hardens the edge instead of blurring it.
    pub choke: f64,
    /// How the shadow blends with the object (InDesign: Multiply; Normal when saved before).
    #[serde(default = "normal_blend")]
    pub mode: BlendMode,
    /// Grain in the shadow's opacity: percent, 0 to 100.
    #[serde(skip_serializing_if = "is_default", deserialize_with = "percent_in")]
    pub noise: f64,
}

impl Default for InnerShadow {
    fn default() -> Self {
        InnerShadow {
            on: false,
            mode: BlendMode::Multiply,
            color: designcraft_color::swatch::BLACK.into(),
            opacity: 0.75,
            angle: 120.0,
            distance: 7.0,
            size: 7.0,
            choke: 0.0,
            global_light: false,
            noise: 0.0,
        }
    }
}

/// Outer glow: a blurred silhouette around the object, without offset.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct OuterGlow {
    pub on: bool,
    pub color: String,
    pub opacity: f32,
    pub size: f64,
    /// Percentage (0–100) of `size` that grows the silhouette instead of blurring it.
    pub spread: f64,
    /// How the glow blends with what's behind it (InDesign: Screen; Normal when saved before).
    #[serde(default = "normal_blend")]
    pub mode: BlendMode,
    #[serde(skip_serializing_if = "is_default")]
    pub technique: GlowTechnique,
    /// Grain in the glow's opacity: percent, 0 to 100.
    #[serde(skip_serializing_if = "is_default", deserialize_with = "percent_in")]
    pub noise: f64,
}

impl Default for OuterGlow {
    fn default() -> Self {
        // InDesign starts a glow screened in white.
        OuterGlow {
            on: false,
            color: designcraft_color::swatch::PAPER.into(),
            opacity: 0.75,
            size: 7.0,
            spread: 0.0,
            mode: BlendMode::Screen,
            technique: GlowTechnique::Softer,
            noise: 0.0,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Effects {
    /// Drop shadow. `size` is the blur size; `spread` is a percentage (0–100) of it that grows
    /// the silhouette instead of blurring it.
    pub drop_shadow: DropShadow,
    /// Basic feather width (0 = off).
    pub feather: f64,
    /// Basic feather's choke and corners.
    #[serde(skip_serializing_if = "is_default")]
    pub feather_options: FeatherOptions,
    #[serde(skip_serializing_if = "is_default")]
    pub inner_shadow: InnerShadow,
    #[serde(skip_serializing_if = "is_default")]
    pub outer_glow: OuterGlow,
    #[serde(skip_serializing_if = "is_default")]
    pub gradient_feather: GradientFeather,
    #[serde(skip_serializing_if = "is_default")]
    pub inner_glow: InnerGlow,
    #[serde(skip_serializing_if = "is_default")]
    pub bevel: Bevel,
    #[serde(skip_serializing_if = "is_default")]
    pub satin: Satin,
    #[serde(skip_serializing_if = "is_default")]
    pub directional_feather: DirectionalFeather,
}

/// Basic Feather › Corners: how the fade follows the shape's corners.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum FeatherCorners {
    /// Mitred: the fade keeps the corners sharp.
    Sharp,
    /// The fade rounds the corners by its width.
    Rounded,
    /// From opaque to transparent, softly (InDesign's default).
    #[default]
    Diffused,
}

/// Basic Feather options besides its width.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct FeatherOptions {
    /// Percentage (0–100) of the width that stays opaque: the fade gets shorter.
    pub choke: f64,
    pub corners: FeatherCorners,
    /// Grain in the fade's opacity: percent, 0 to 100.
    #[serde(skip_serializing_if = "is_default", deserialize_with = "percent_in")]
    pub noise: f64,
}

/// Inner/Outer Glow › Technique.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum GlowTechnique {
    /// A soft, blurred glow.
    #[default]
    Softer,
    /// A glow that keeps closer to the shape's edges.
    Precise,
}

/// Directional Feather › Shape: where the fade of a side starts.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DirectionalShape {
    /// At the edge of the box round what the object paints.
    #[default]
    FirstEdgeOnly,
    /// At the first thing painted, going in from the side: the fade follows the object's contour.
    LeadingEdges,
    /// As Leading Edges, and again at every edge behind a gap.
    AllEdges,
}

impl DirectionalShape {
    /// The shape saved as `name`.
    pub fn parse(name: &str) -> Option<DirectionalShape> {
        match name {
            "firstEdgeOnly" => Some(DirectionalShape::FirstEdgeOnly),
            "leadingEdges" => Some(DirectionalShape::LeadingEdges),
            "allEdges" => Some(DirectionalShape::AllEdges),
            _ => None,
        }
    }
}

/// Directional Feather: each side fades over its own width (item space, before rotation).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct DirectionalFeather {
    pub on: bool,
    /// Top, left, bottom, right widths in points.
    pub widths: [f64; 4],
    /// Grain in the fade's opacity: percent, 0 to 100.
    #[serde(skip_serializing_if = "is_default", deserialize_with = "percent_in")]
    pub noise: f64,
    /// Percentage (0–100) of the widths that stays opaque: the fades get shorter.
    #[serde(skip_serializing_if = "is_default", deserialize_with = "percent_in")]
    pub choke: f64,
    #[serde(skip_serializing_if = "is_default")]
    pub shape: DirectionalShape,
    /// Degrees counterclockwise the four directions are turned by: at 90 the top width fades the left side.
    #[serde(skip_serializing_if = "is_default", deserialize_with = "angle_in")]
    pub angle: f64,
}

/// Inner Glow: a glow inside the edge (or from the centre).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct InnerGlow {
    pub on: bool,
    pub color: String,
    pub opacity: f32,
    pub size: f64,
    /// Percentage (0–100) of `size` that hardens the glow.
    pub choke: f64,
    /// Glow from the centre instead of the edges.
    pub center: bool,
    /// How the glow blends with the object (InDesign: Screen).
    pub mode: BlendMode,
    pub technique: GlowTechnique,
    /// Grain in the glow's opacity: percent, 0 to 100.
    #[serde(skip_serializing_if = "is_default", deserialize_with = "percent_in")]
    pub noise: f64,
}

impl Default for InnerGlow {
    fn default() -> Self {
        InnerGlow {
            on: false,
            color: designcraft_color::swatch::PAPER.into(),
            opacity: 0.75,
            size: 7.0,
            choke: 0.0,
            center: false,
            mode: BlendMode::Screen,
            technique: GlowTechnique::Softer,
            noise: 0.0,
        }
    }
}

/// The height of a light above the page, in degrees, that a bevel and the global light start with.
pub const DEFAULT_LIGHT_ALTITUDE: f64 = 30.0;

pub(crate) fn is_default_altitude(v: &f64) -> bool {
    *v == DEFAULT_LIGHT_ALTITUDE
}

/// The mode a bevel's highlight starts with.
fn is_screen(m: &BlendMode) -> bool {
    *m == BlendMode::Screen
}

/// The mode a bevel's shadow starts with.
fn is_multiply(m: &BlendMode) -> bool {
    *m == BlendMode::Multiply
}

/// Bevel and Emboss › Technique: how much the bevel's edge is blurred.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum BevelTechnique {
    /// A blurred edge.
    #[default]
    Smooth,
    /// A less blurred edge.
    ChiselSoft,
    /// A hard edge.
    ChiselHard,
}

/// Bevel and Emboss › Style: on which side of the shape's edge the highlight and the shadow lie.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum BevelStyle {
    /// Both inside the edge.
    #[default]
    InnerBevel,
    /// Both outside it.
    OuterBevel,
    /// The highlight outside and the shadow inside: the object is raised against what is behind it.
    Emboss,
    /// The highlight inside and the shadow outside: the object's edges are pressed into what is behind it.
    PillowEmboss,
}

impl BevelStyle {
    /// Whether the highlight lies outside the shape.
    pub fn highlight_outside(self) -> bool {
        matches!(self, BevelStyle::OuterBevel | BevelStyle::Emboss)
    }

    /// Whether the shadow lies outside the shape.
    pub fn shadow_outside(self) -> bool {
        matches!(self, BevelStyle::OuterBevel | BevelStyle::PillowEmboss)
    }
}

/// Bevel and Emboss › Direction: whether the bevel looks raised or sunk.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum BevelDirection {
    #[default]
    Up,
    /// The highlight and the shadow change sides.
    Down,
}

/// Bevel and Emboss: a highlight on the lit edges, a shadow on the others.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Bevel {
    pub on: bool,
    pub size: f64,
    /// Depth in percent (scales the highlight and shadow offset).
    pub depth: f64,
    #[serde(deserialize_with = "angle_in")]
    pub angle: f64,
    /// Use Global Light (the document's angle and altitude instead of the bevel's). A new bevel starts with it, but one
    /// saved without the key has a light of its own: earlier builds left the key out for that alone.
    #[serde(default)]
    pub global_light: bool,
    pub highlight: String,
    pub highlight_opacity: f32,
    pub shadow: String,
    pub shadow_opacity: f32,
    /// Height of the light above the page: 0 (level with it) to 90 (straight above) degrees.
    #[serde(skip_serializing_if = "is_default_altitude", deserialize_with = "altitude_in")]
    pub altitude: f64,
    #[serde(skip_serializing_if = "is_default")]
    pub technique: BevelTechnique,
    #[serde(skip_serializing_if = "is_default")]
    pub style: BevelStyle,
    #[serde(skip_serializing_if = "is_default")]
    pub direction: BevelDirection,
    /// Blur added to the technique's, in points.
    #[serde(skip_serializing_if = "is_default")]
    pub soften: f64,
    /// How the highlight blends with the object.
    #[serde(skip_serializing_if = "is_screen")]
    pub highlight_mode: BlendMode,
    /// How the shadow blends with the object.
    #[serde(skip_serializing_if = "is_multiply")]
    pub shadow_mode: BlendMode,
}

impl Default for Bevel {
    fn default() -> Self {
        Bevel {
            on: false,
            size: 7.0,
            depth: 100.0,
            angle: 120.0,
            global_light: true,
            highlight: designcraft_color::swatch::PAPER.into(),
            highlight_opacity: 0.75,
            shadow: designcraft_color::swatch::BLACK.into(),
            shadow_opacity: 0.75,
            altitude: DEFAULT_LIGHT_ALTITUDE,
            technique: BevelTechnique::Smooth,
            style: BevelStyle::InnerBevel,
            direction: BevelDirection::Up,
            soften: 0.0,
            highlight_mode: BlendMode::Screen,
            shadow_mode: BlendMode::Multiply,
        }
    }
}

/// Satin: soft interior shading from two offset copies of the shape.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Satin {
    pub on: bool,
    pub color: String,
    pub opacity: f32,
    #[serde(deserialize_with = "angle_in")]
    pub angle: f64,
    pub distance: f64,
    pub size: f64,
    pub invert: bool,
    /// How the satin blends with the object. A document saved before satin had a mode reads Multiply, as it was
    /// drawn then.
    #[serde(skip_serializing_if = "is_satin_default")]
    pub mode: BlendMode,
}

fn is_satin_default(m: &BlendMode) -> bool {
    *m == BlendMode::Multiply
}

impl Default for Satin {
    fn default() -> Self {
        Satin {
            on: false,
            color: designcraft_color::swatch::BLACK.into(),
            opacity: 0.5,
            angle: 120.0,
            distance: 7.0,
            size: 7.0,
            invert: false,
            mode: BlendMode::Multiply,
        }
    }
}

/// The fewest and the most stops a gradient feather has.
pub const FEATHER_STOPS: RangeInclusive<usize> = 2..=32;
/// The midpoints a gradient feather's stop can have: InDesign's 13–87 %.
pub const FEATHER_MIDPOINTS: RangeInclusive<f32> = 0.13..=0.87;

/// An opacity along a gradient feather.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct FeatherStop {
    /// Fraction (0–1) of the way along the gradient.
    pub location: f32,
    pub opacity: f32,
    /// Where the opacity is halfway to the next stop's, as a fraction ([`FEATHER_MIDPOINTS`]) of the way to it. The
    /// last stop's says nothing.
    pub midpoint: f32,
}

impl Default for FeatherStop {
    fn default() -> Self {
        FeatherStop { location: 0.0, opacity: 1.0, midpoint: 0.5 }
    }
}

impl FeatherStop {
    /// The opacity at `location` between this stop and `next`, the one after it: `a + (b - a) * t^N` with
    /// `N = ln 0.5 / ln midpoint`, as [`GradientFeather::ramp`] draws it.
    pub fn opacity_towards(&self, next: &FeatherStop, location: f32) -> f32 {
        let length = next.location - self.location;
        if length <= 0.0 {
            return next.opacity;
        }
        let t = f64::from(((location - self.location) / length).clamp(0.0, 1.0));
        let n = 0.5f64.ln() / kept_midpoint(self.midpoint).ln();
        self.opacity + (next.opacity - self.opacity) * t.powf(n) as f32
    }
}

/// A midpoint kept to [`FEATHER_MIDPOINTS`], or 0.5 when it isn't a finite number.
fn kept_midpoint(m: f32) -> f64 {
    f64::from(if m.is_finite() { m.clamp(*FEATHER_MIDPOINTS.start(), *FEATHER_MIDPOINTS.end()) } else { 0.5 })
}

/// `stops` in their ranges, in order along the gradient and no more than [`FEATHER_STOPS`] (the first ones and the
/// last, which ends the gradient). Fewer than two make no gradient: none.
fn tidy_stops(mut stops: Vec<FeatherStop>) -> Vec<FeatherStop> {
    let unit = |v: f32, otherwise: f32| if v.is_finite() { v.clamp(0.0, 1.0) } else { otherwise };
    for s in &mut stops {
        *s = FeatherStop { location: unit(s.location, 0.0), opacity: unit(s.opacity, 1.0), midpoint: kept_midpoint(s.midpoint) as f32 };
    }
    stops.sort_by(|a, b| a.location.total_cmp(&b.location));
    if stops.len() > *FEATHER_STOPS.end() {
        let last = stops.pop();
        stops.truncate(FEATHER_STOPS.end() - 1);
        stops.extend(last);
    }
    if stops.len() < *FEATHER_STOPS.start() {
        stops.clear();
    }
    if let Some(last) = stops.last_mut() {
        last.midpoint = 0.5;
    }
    stops
}

/// Gradient feather stops read from a file or a patch.
fn stops_in<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Vec<FeatherStop>, D::Error> {
    Vec::deserialize(d).map(tidy_stops)
}

/// Gradient Feather: the object fades from `start` to `end` opacity along a gradient, or through `stops`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct GradientFeather {
    pub on: bool,
    pub radial: bool,
    /// Degrees (linear), when no vector was dragged.
    #[serde(deserialize_with = "angle_in")]
    pub angle: f64,
    pub start: f32,
    pub end: f32,
    /// Where the opacity is halfway between `start` and `end`, as a fraction (0–1) of the way from
    /// the first stop to the last. 0.5 is a straight ramp.
    pub midpoint: f32,
    /// The gradient's stops in order, when they are more than two or not at its ends; else empty, and `start`, `end`
    /// and `midpoint` are the gradient. With stops, `start` and `end` repeat the first and last one's opacity and
    /// `midpoint` the only one of two stops, for a build that knows no others. [`GradientFeather::set_stops`] and
    /// [`Effects::sanitized`] keep them so; read them with [`GradientFeather::opacity_stops`].
    #[serde(skip_serializing_if = "Vec::is_empty", deserialize_with = "stops_in")]
    pub stops: Vec<FeatherStop>,
    /// Gradient Feather tool vector in the item's space: start and end (linear), centre and
    /// radius point (radial).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub vector: Option<[f64; 4]>,
}

impl Default for GradientFeather {
    fn default() -> Self {
        GradientFeather { on: false, radial: false, angle: 0.0, start: 1.0, end: 0.0, midpoint: 0.5, stops: Vec::new(), vector: None }
    }
}

impl GradientFeather {
    /// The midpoint kept to [`FEATHER_MIDPOINTS`], or `0.5` when it isn't a finite number.
    pub fn effective_midpoint(&self) -> f64 {
        kept_midpoint(self.midpoint)
    }

    /// The gradient's stops, in order: always two or more.
    pub fn opacity_stops(&self) -> Vec<FeatherStop> {
        let stops = tidy_stops(self.stops.clone());
        if !stops.is_empty() {
            return stops;
        }
        let first = FeatherStop { location: 0.0, opacity: self.start, midpoint: self.effective_midpoint() as f32 };
        vec![first, FeatherStop { location: 1.0, opacity: self.end, midpoint: 0.5 }]
    }

    /// Makes `stops` the gradient's. Fewer than two are not a gradient and leave its two ends.
    pub fn set_stops(&mut self, stops: Vec<FeatherStop>) {
        self.stops = tidy_stops(stops);
        let (Some(first), Some(last)) = (self.stops.first().copied(), self.stops.last().copied()) else { return };
        let two = self.stops.len() == 2;
        (self.start, self.end) = (first.opacity, last.opacity);
        self.midpoint = if two { first.midpoint } else { 0.5 };
        // Two stops at the ends are the plain gradient, which every build draws.
        if two && first.location == 0.0 && last.location == 1.0 {
            self.stops.clear();
        }
    }

    /// Carries `start`, `end` and `midpoint` into the stops where they changed from `was` while the stops did not: a
    /// patch that names only an end sets the stop there.
    pub fn follow_ends(&mut self, was: &GradientFeather) {
        if self.stops != was.stops {
            return;
        }
        if self.stops.len() == 2
            && self.midpoint != was.midpoint
            && let Some(s) = self.stops.first_mut()
        {
            s.midpoint = self.midpoint;
        }
        if self.start != was.start
            && let Some(s) = self.stops.first_mut()
        {
            s.opacity = self.start;
        }
        if self.end != was.end
            && let Some(s) = self.stops.last_mut()
        {
            s.opacity = self.end;
        }
    }

    /// Reverse Gradient: the stops mirrored along the gradient, each midpoint with the segment it belongs to.
    pub fn reverse(&mut self) {
        let stops = self.opacity_stops();
        let midpoints = stops.iter().rev().skip(1).map(|s| 1.0 - s.midpoint).chain([0.5]);
        let mirrored = stops.iter().rev().zip(midpoints);
        self.set_stops(mirrored.map(|(s, midpoint)| FeatherStop { location: 1.0 - s.location, opacity: s.opacity, midpoint }).collect());
    }

    /// The opacity along the gradient as `(offset, opacity)` pairs to join with straight lines, from offset 0 to 1.
    /// Between two stops the opacity is `a + (b - a) * t^N` with `N = ln 0.5 / ln midpoint`, as InDesign's midpoint
    /// (and a PDF exponential function) shape it: a straight line at 0.5, else samples of the curve.
    pub fn ramp(&self) -> Vec<(f32, f32)> {
        let stops = self.opacity_stops();
        let mut out: Vec<(f32, f32)> = Vec::with_capacity(stops.len() + 2);
        // Before the first stop and past the last their opacities carry on.
        out.extend(stops.first().filter(|s| s.location > 0.0).map(|s| (0.0, s.opacity)));
        for (i, a) in stops.iter().enumerate() {
            out.push((a.location, a.opacity));
            let Some(b) = stops.get(i + 1) else { continue };
            let m = f64::from(a.midpoint);
            let (length, rise) = (b.location - a.location, b.opacity - a.opacity);
            if length <= 0.0 || rise.abs() <= f32::EPSILON || (m - 0.5).abs() < 1e-3 {
                continue;
            }
            // Even steps in opacity, not in position: each segment moves the ramp by 1/32 of the rise, so a steep
            // curve is sampled densely and the midpoint itself is a sample (k = 16 gives t = m).
            let n = 0.5f64.ln() / m.ln();
            out.extend((1..32).map(|k| {
                let v = f64::from(k) / 32.0;
                (a.location + length * v.powf(1.0 / n) as f32, a.opacity + rise * v as f32)
            }));
        }
        out.extend(stops.last().filter(|s| s.location < 1.0).map(|s| (1.0, s.opacity)));
        out
    }

    /// The gradient's two points in item space for an object with inner bounds `b`.
    pub fn points(&self, b: designcraft_geom::Rect) -> (designcraft_geom::Point, designcraft_geom::Point) {
        use designcraft_geom::{Point, Vec2};
        if let Some([x0, y0, x1, y1]) = self.vector {
            return (Point::new(x0, y0), Point::new(x1, y1));
        }
        let c = b.center();
        if self.radial {
            return (c, c + Vec2::new(b.width().max(b.height()) / 2.0, 0.0));
        }
        let a = self.angle.to_radians();
        let d = Vec2::new(a.cos(), -a.sin());
        let half = (b.width() * d.x.abs() + b.height() * d.y.abs()) / 2.0;
        (c - d * half, c + d * half)
    }
}

/// Where a length or depth lies in the effects.
type Place = fn(&mut Effects) -> &mut f64;

/// The settings whose range a document can lie outside of: each one's name, place and what can be entered.
const RANGES: [(&str, Place, RangeInclusive<f64>); 16] = [
    ("dropShadow.distance", |e| &mut e.drop_shadow.distance, EFFECT_DISTANCES),
    ("dropShadow.size", |e| &mut e.drop_shadow.size, EFFECT_SIZES),
    ("innerShadow.distance", |e| &mut e.inner_shadow.distance, EFFECT_DISTANCES),
    ("innerShadow.size", |e| &mut e.inner_shadow.size, EFFECT_SIZES),
    ("outerGlow.size", |e| &mut e.outer_glow.size, EFFECT_SIZES),
    ("innerGlow.size", |e| &mut e.inner_glow.size, EFFECT_SIZES),
    ("bevel.size", |e| &mut e.bevel.size, EFFECT_SIZES),
    ("bevel.soften", |e| &mut e.bevel.soften, EFFECT_SIZES),
    ("bevel.depth", |e| &mut e.bevel.depth, BEVEL_DEPTHS),
    ("satin.distance", |e| &mut e.satin.distance, EFFECT_DISTANCES),
    ("satin.size", |e| &mut e.satin.size, EFFECT_SIZES),
    ("feather", |e| &mut e.feather, FEATHER_WIDTHS),
    ("directionalFeather.widths", |e| &mut e.directional_feather.widths[0], FEATHER_WIDTHS),
    ("directionalFeather.widths", |e| &mut e.directional_feather.widths[1], FEATHER_WIDTHS),
    ("directionalFeather.widths", |e| &mut e.directional_feather.widths[2], FEATHER_WIDTHS),
    ("directionalFeather.widths", |e| &mut e.directional_feather.widths[3], FEATHER_WIDTHS),
];

impl Effects {
    /// Whether an effect other than a shadow shows past the object's edge: an outer glow, or a bevel with a band there.
    pub fn shows_outside(&self) -> bool {
        self.outer_glow.on || self.bevel.on && (self.bevel.style.highlight_outside() || self.bevel.style.shadow_outside())
    }

    /// [`Effects::sanitized_over`] with nothing stored before: every value goes into its range.
    pub fn sanitized(self) -> Result<Effects, String> {
        self.sanitized_over(&[])
    }

    /// These effects with opacities in 0–1, percentages in 0–100, altitudes in 0–90, angles in -180 (exclusive) to 180
    /// degrees and gradient feather stops in order, or an error naming a value that isn't a finite number. Sizes,
    /// distances, widths and a bevel's depth go into what can be entered for them ([`EFFECT_SIZES`] and the ranges after
    /// it), unless one of `stored` has the same value there: a value no one entered stays as it is.
    pub fn sanitized_over(mut self, stored: &[&Effects]) -> Result<Effects, String> {
        fn finite(name: &str, v: f64) -> Result<f64, String> {
            if v.is_finite() { Ok(v) } else { Err(format!("{name} must be a finite number")) }
        }
        let mut stored: Vec<Effects> = stored.iter().map(|e| (*e).clone()).collect();
        for (name, place, range) in &RANGES {
            let v = place(&mut self);
            *v = finite(name, *v)?;
            if !stored.iter_mut().any(|e| *place(e) == *v) {
                *v = v.clamp(*range.start(), *range.end());
            }
        }
        let turn = |name: &str, v: f64| finite(name, v).map(wrap_angle);
        let pct = |name: &str, v: f64| finite(name, v).map(|v| v.clamp(0.0, 100.0));
        let opacity = |name: &str, v: f32| finite(name, f64::from(v)).map(|v| v.clamp(0.0, 1.0) as f32);
        let ds = &mut self.drop_shadow;
        ds.opacity = opacity("dropShadow.opacity", ds.opacity)?;
        ds.angle = turn("dropShadow.angle", ds.angle)?;
        ds.spread = pct("dropShadow.spread", ds.spread)?;
        ds.noise = pct("dropShadow.noise", ds.noise)?;
        // As IDML import reads it, so a round trip keeps it.
        self.feather_options.choke = pct("featherOptions.choke", self.feather_options.choke)?;
        self.feather_options.noise = pct("featherOptions.noise", self.feather_options.noise)?;
        let e = &mut self.inner_shadow;
        e.opacity = opacity("innerShadow.opacity", e.opacity)?;
        e.angle = turn("innerShadow.angle", e.angle)?;
        e.choke = pct("innerShadow.choke", e.choke)?;
        e.noise = pct("innerShadow.noise", e.noise)?;
        let e = &mut self.outer_glow;
        e.opacity = opacity("outerGlow.opacity", e.opacity)?;
        e.spread = pct("outerGlow.spread", e.spread)?;
        e.noise = pct("outerGlow.noise", e.noise)?;
        let e = &mut self.gradient_feather;
        e.angle = turn("gradientFeather.angle", e.angle)?;
        e.start = opacity("gradientFeather.start", e.start)?;
        e.end = opacity("gradientFeather.end", e.end)?;
        finite("gradientFeather.midpoint", f64::from(e.midpoint))?;
        e.midpoint = e.effective_midpoint() as f32;
        for s in &e.stops {
            for v in [s.location, s.opacity, s.midpoint] {
                finite("gradientFeather.stops", f64::from(v))?;
            }
        }
        e.set_stops(e.stops.clone());
        if let Some(v) = &mut e.vector {
            for c in v.iter_mut() {
                *c = finite("gradientFeather.vector", *c)?;
            }
        }
        let e = &mut self.inner_glow;
        e.opacity = opacity("innerGlow.opacity", e.opacity)?;
        e.choke = pct("innerGlow.choke", e.choke)?;
        e.noise = pct("innerGlow.noise", e.noise)?;
        let e = &mut self.bevel;
        e.angle = turn("bevel.angle", e.angle)?;
        e.altitude = finite("bevel.altitude", e.altitude)?.clamp(0.0, 90.0);
        e.highlight_opacity = opacity("bevel.highlightOpacity", e.highlight_opacity)?;
        e.shadow_opacity = opacity("bevel.shadowOpacity", e.shadow_opacity)?;
        let e = &mut self.satin;
        e.opacity = opacity("satin.opacity", e.opacity)?;
        e.angle = turn("satin.angle", e.angle)?;
        let e = &mut self.directional_feather;
        e.noise = pct("directionalFeather.noise", e.noise)?;
        e.choke = pct("directionalFeather.choke", e.choke)?;
        e.angle = turn("directionalFeather.angle", e.angle)?;
        Ok(self)
    }

    /// Every setting of every effect under its name in a file, those a file leaves out at their defaults included. Merged
    /// over any other effects, it makes them these.
    pub fn settings(&self) -> serde_json::Value {
        use serde_json::json;
        let Effects {
            drop_shadow,
            feather,
            feather_options,
            inner_shadow,
            outer_glow,
            gradient_feather,
            inner_glow,
            bevel,
            satin,
            directional_feather,
        } = self;
        let mut all = json!({
            "dropShadow": drop_shadow,
            "feather": feather,
            "featherOptions": feather_options,
            "innerShadow": inner_shadow,
            "outerGlow": outer_glow,
            "gradientFeather": gradient_feather,
            "innerGlow": inner_glow,
            "bevel": bevel,
            "satin": satin,
            "directionalFeather": directional_feather,
        });
        // The settings with a `skip_serializing_if`.
        let left_out = [
            (
                "dropShadow",
                json!({
                    "globalLight": drop_shadow.global_light,
                    "noise": drop_shadow.noise,
                    "knockout": drop_shadow.knockout,
                    "honorsEffects": drop_shadow.honors_effects,
                }),
            ),
            ("featherOptions", json!({"noise": feather_options.noise})),
            ("innerShadow", json!({"globalLight": inner_shadow.global_light, "noise": inner_shadow.noise})),
            ("outerGlow", json!({"technique": outer_glow.technique, "noise": outer_glow.noise})),
            ("gradientFeather", json!({"stops": gradient_feather.stops, "vector": gradient_feather.vector})),
            ("innerGlow", json!({"noise": inner_glow.noise})),
            (
                "bevel",
                json!({
                    "altitude": bevel.altitude,
                    "technique": bevel.technique,
                    "style": bevel.style,
                    "direction": bevel.direction,
                    "soften": bevel.soften,
                    "highlightMode": bevel.highlight_mode,
                    "shadowMode": bevel.shadow_mode,
                }),
            ),
            ("satin", json!({"mode": satin.mode})),
            (
                "directionalFeather",
                json!({
                    "noise": directional_feather.noise,
                    "choke": directional_feather.choke,
                    "shape": directional_feather.shape,
                    "angle": directional_feather.angle,
                }),
            ),
        ];
        for (effect, settings) in left_out {
            if let (Some(all), serde_json::Value::Object(settings)) = (all[effect].as_object_mut(), settings) {
                all.extend(settings);
            }
        }
        all
    }

    /// Any effect drawn with soft (raster) filters?
    pub fn any(&self) -> bool {
        self.drop_shadow.on
            || self.feather > 0.0
            || self.inner_shadow.on
            || self.outer_glow.on
            || self.gradient_feather.on
            || self.inner_glow.on
            || self.bevel.on
            || self.satin.on
            || self.directional_feather.on
    }
}

#[cfg(test)]
mod gradient_feather_tests {
    use super::{FEATHER_STOPS, FeatherStop, GradientFeather};

    #[test]
    fn midpoint_ramp_is_half_way_at_the_midpoint() {
        let g = GradientFeather { on: true, start: 1.0, end: 0.0, midpoint: 0.87, ..Default::default() };
        let s = g.ramp();
        let at = s.iter().find(|(o, _)| (*o - 0.87).abs() < 1e-6).expect("a sample at 0.87");
        assert!((at.1 - 0.5).abs() < 1e-3, "{at:?}");
        assert_eq!((s[0], *s.last().unwrap()), ((0.0, 1.0), (1.0, 0.0)));
        // A steep curve still has its midpoint as a stop and no segment jumps more than 1/32.
        let steep = GradientFeather { on: true, start: 1.0, end: 0.0, midpoint: 0.13, ..Default::default() };
        let s = steep.ramp();
        assert!(s.iter().any(|(o, a)| (*o - 0.13).abs() < 1e-4 && (*a - 0.5).abs() < 1e-4), "{s:?}");
        assert!(s.windows(2).all(|w| w[1].0 >= w[0].0 && (w[1].1 - w[0].1).abs() <= 1.0 / 32.0 + 1e-6));
        let straight = GradientFeather { on: true, ..Default::default() };
        assert_eq!(straight.ramp(), vec![(0.0, 1.0), (1.0, 0.0)]);
        let flat = GradientFeather { on: true, start: 0.5, end: 0.5, midpoint: 0.87, ..Default::default() };
        assert_eq!(flat.ramp(), vec![(0.0, 0.5), (1.0, 0.5)]);
    }

    #[test]
    fn sanitized_validates_gradient_feather_midpoint() {
        let fx_with =
            |midpoint: f32| super::Effects { gradient_feather: GradientFeather { on: true, midpoint, ..Default::default() }, ..Default::default() };
        assert_eq!(fx_with(0.87).sanitized().unwrap().gradient_feather.midpoint, 0.87);
        assert_eq!(fx_with(-0.5).sanitized().unwrap().gradient_feather.midpoint, 0.13);
        assert_eq!(fx_with(2.5).sanitized().unwrap().gradient_feather.midpoint, 0.87);
        for bad in [f32::INFINITY, f32::NEG_INFINITY, f32::NAN] {
            let err = fx_with(bad).sanitized().unwrap_err();
            assert!(err.contains("gradientFeather.midpoint"), "{bad}: {err}");
        }
        let nan_stops = GradientFeather { on: true, midpoint: f32::NAN, ..Default::default() }.ramp();
        assert_eq!(nan_stops, vec![(0.0, 1.0), (1.0, 0.0)]);
    }

    #[test]
    fn deserializes_gradient_feather_without_midpoint() {
        let gf: GradientFeather = serde_json::from_str(r#"{"on":true,"start":1.0,"end":0.0}"#).unwrap();
        assert_eq!(gf.midpoint, 0.5);
    }
    /// Stops in any order are sorted, the ends are repeated in `start` and `end`, and what a file may hold beyond the
    /// limits is brought within them.
    #[test]
    fn stops_are_kept_in_order_and_in_their_ranges() {
        let stop = |location, opacity, midpoint| FeatherStop { location, opacity, midpoint };
        let gf = GradientFeather { stops: vec![stop(0.9, 0.2, 0.5), stop(0.1, 0.8, 0.02), stop(0.4, 3.0, 0.6)], ..Default::default() };
        let gf = super::Effects { gradient_feather: gf, ..Default::default() }.sanitized().unwrap().gradient_feather;
        assert_eq!(gf.stops, [stop(0.1, 0.8, 0.13), stop(0.4, 1.0, 0.6), stop(0.9, 0.2, 0.5)]);
        assert_eq!((gf.start, gf.end), (0.8, 0.2));

        let nan = GradientFeather { stops: vec![stop(0.0, f32::NAN, 0.5), stop(1.0, 0.0, 0.5)], ..Default::default() };
        assert!(super::Effects { gradient_feather: nan.clone(), ..Default::default() }.sanitized().is_err());
        assert!(nan.ramp().iter().all(|(o, a)| (0.0..=1.0).contains(o) && (0.0..=1.0).contains(a)));

        let many: Vec<_> = (0..100).map(|i| serde_json::json!({"location": f64::from(i) / 50.0, "opacity": 1e300, "midpoint": -4})).collect();
        let read: GradientFeather = serde_json::from_value(serde_json::json!({ "stops": many })).unwrap();
        assert_eq!(read.stops.len(), *FEATHER_STOPS.end());
        assert_eq!(read.stops.last().unwrap().location, 1.0, "the end of the gradient stays");
        let one: GradientFeather = serde_json::from_str(r#"{"stops":[{"location":0.5}],"start":0.3}"#).unwrap();
        assert_eq!(one.ramp(), [(0.0, 0.3), (1.0, 0.0)], "one stop is no gradient");
    }

    /// A file by a build that knows only two ends and a midpoint draws the same here, and two stops at the ends are
    /// written so that such a build draws them too.
    #[test]
    fn two_stops_at_the_ends_are_the_start_the_end_and_the_midpoint() {
        let saved = r#"{"on":true,"radial":false,"angle":0.0,"start":0.9,"end":0.2,"midpoint":0.7}"#;
        let old: GradientFeather = serde_json::from_str(saved).unwrap();
        let mut new = GradientFeather { on: true, ..Default::default() };
        new.set_stops(vec![FeatherStop { location: 0.0, opacity: 0.9, midpoint: 0.7 }, FeatherStop { location: 1.0, opacity: 0.2, midpoint: 0.5 }]);
        assert_eq!(new, old);
        assert!(serde_json::to_value(&new).unwrap().get("stops").is_none());
    }

    /// Setting an end alone, as a patch or an older command does, sets the stop there and leaves the others.
    #[test]
    fn an_end_set_alone_moves_its_stop() {
        let stop = |location, opacity| FeatherStop { location, opacity, midpoint: 0.5 };
        let mut was = GradientFeather::default();
        was.set_stops(vec![stop(0.0, 1.0), stop(0.5, 0.4), stop(1.0, 0.0)]);
        let mut now = GradientFeather { end: 0.6, ..was.clone() };
        now.follow_ends(&was);
        now.set_stops(now.stops.clone());
        assert_eq!(now.stops, [stop(0.0, 1.0), stop(0.5, 0.4), stop(1.0, 0.6)]);
        assert_eq!(now.end, 0.6);
    }

    /// The ramp against the opacity worked out here from the stops alone, over generated lists of stops: hard steps
    /// (two stops at one place), stops off the ends, unsorted lists and every midpoint. Reversed, it is its mirror image.
    #[test]
    fn the_ramp_follows_the_stops_and_midpoints() {
        /// The opacity `t` of the way along: between the last stop at or before `t` and the next one.
        fn expected(stops: &[FeatherStop], t: f64) -> f64 {
            let (Some(first), Some(last)) = (stops.first(), stops.last()) else { return f64::NAN };
            if t <= f64::from(first.location) {
                return f64::from(first.opacity);
            }
            for w in stops.windows(2) {
                let (x0, x1) = (f64::from(w[0].location), f64::from(w[1].location));
                if t >= x0 && t < x1 {
                    let share = ((t - x0) / (x1 - x0)).powf(0.5f64.ln() / f64::from(w[0].midpoint).ln());
                    return f64::from(w[0].opacity) * (1.0 - share) + f64::from(w[1].opacity) * share;
                }
            }
            f64::from(last.opacity)
        }
        fn read(ramp: &[(f32, f32)], t: f64) -> f64 {
            let k = ramp.partition_point(|(o, _)| f64::from(*o) <= t);
            let Some(b) = ramp.get(k) else { return ramp.last().map_or(f64::NAN, |l| f64::from(l.1)) };
            let a = ramp[k.saturating_sub(1)];
            let u = (t - f64::from(a.0)) / f64::from(b.0 - a.0);
            f64::from(a.1) + f64::from(b.1 - a.1) * u
        }
        let mut seed = 0x2545_F491_4F6C_DD1Du64;
        let mut next = |n: u64| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed % n
        };
        for case in 0..3000 {
            let count = 2 + next(5) as usize;
            // Few places, so that stops often share one.
            let given: Vec<FeatherStop> = (0..count)
                .map(|_| FeatherStop {
                    location: next(9) as f32 / 8.0,
                    opacity: next(5) as f32 / 4.0,
                    midpoint: [0.13, 0.3, 0.5, 0.71, 0.87][next(5) as usize],
                })
                .collect();
            let mut sorted = given.clone();
            sorted.sort_by(|a, b| a.location.partial_cmp(&b.location).unwrap());
            let mut gf = GradientFeather::default();
            gf.set_stops(given.clone());
            let ramp = gf.ramp();
            let kept = gf.opacity_stops();
            assert!(ramp.first().unwrap().0 == 0.0 && ramp.last().unwrap().0 == 1.0, "case {case} {given:?}: {ramp:?}");
            assert!(ramp.windows(2).all(|w| w[0].0 <= w[1].0), "case {case} {given:?}: {ramp:?}");
            let mut turned = gf.clone();
            turned.reverse();
            let turned = turned.ramp();
            for i in 0..200 {
                // Off the eighths, where a hard step has two values.
                let t = (f64::from(i) + 0.37) / 200.0;
                let want = expected(&sorted, t);
                let got = read(&ramp, t);
                // A chord of the curve is at most 1/32 off it.
                assert!((got - want).abs() <= 1.0 / 32.0 + 1e-4, "case {case} {given:?} at {t}: {got}, expected {want}");
                let between = kept.windows(2).find(|w| t >= f64::from(w[0].location) && t < f64::from(w[1].location));
                if let Some(w) = between {
                    let on = f64::from(w[0].opacity_towards(&w[1], t as f32));
                    assert!((on - want).abs() < 1e-3, "case {case} {given:?} on the curve at {t}: {on}, expected {want}");
                }
                // The mirror image has the mirrored midpoint, whose curve is another one: only the stops and the halfway
                // points match, and a straight ramp everywhere.
                if sorted.iter().all(|s| s.midpoint == 0.5) {
                    let back = read(&turned, 1.0 - t);
                    assert!((back - got).abs() < 1e-3, "case {case} {given:?} reversed at {t}: {back}, expected {got}");
                }
            }
        }
    }

    /// Reverse Gradient mirrors the places and moves each midpoint with its segment; twice, it is the gradient again.
    #[test]
    fn reversing_mirrors_stops_and_midpoints() {
        let mut gf = GradientFeather::default();
        let stop = |location, opacity, midpoint| FeatherStop { location, opacity, midpoint };
        gf.set_stops(vec![stop(0.0, 1.0, 0.5), stop(0.7, 0.3, 0.3), stop(1.0, 0.0, 0.5)]);
        let was = gf.clone();
        let close = |a: &GradientFeather, b: &[FeatherStop]| {
            a.stops.len() == b.len()
                && a.stops
                    .iter()
                    .zip(b)
                    .all(|(a, b)| (a.location - b.location).abs() + (a.opacity - b.opacity).abs() + (a.midpoint - b.midpoint).abs() < 1e-5)
        };
        gf.reverse();
        assert!(close(&gf, &[stop(0.0, 0.0, 0.7), stop(0.3, 0.3, 0.5), stop(1.0, 1.0, 0.5)]), "{gf:?}");
        assert_eq!((gf.start, gf.end), (0.0, 1.0));
        gf.reverse();
        assert!(close(&gf, &was.stops), "{gf:?}");
    }
}
