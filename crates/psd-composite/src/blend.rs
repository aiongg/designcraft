//! Blend formulas and the straight-alpha compositing step.
//!
//! From PhotoCraft's layer compositor (`photocraft-compose`'s `psblend.rs`, `cmyk.rs` and
//! `composite.rs`) and the formulas it calls (`photocraft-color`'s `blend.rs`). The modes in
//! which Fill is part of the blend go through [`craft_fill_blend`].
//!
//! Samples are as the file stores them, where 1 is white in every mode: CMYK is stored inverted
//! (1 = no ink). Like that compositor's ink path, the modes that work channel by channel apply
//! one formula to all four inks on that side.
//!
//! The modes that mix the channels ([`mixes_channels`]) are not on that ink path: PhotoCraft
//! composites such layers in RGB, through the document's profile, which this crate does not do.
//! In CMYK they follow the rule PhotoCraft's painting tools use on inks (`blend_inks` in
//! `photocraft-color`'s `blend.rs`), and the layers are reported as approximate.

use craft_fill_blend::{FillMode, FillOptions, partial_pixel};
use craft_psd::BlendMode;
use craft_psd::float::srgb_encode;

use crate::cost;

/// How a layer's pixels go onto what is below them.
#[derive(Clone, Copy)]
pub(crate) struct Paint {
    pub(crate) mode: BlendMode,
    pub(crate) opacity: f32,
    pub(crate) fill: f32,
    /// A type layer: partial coverage mixes in the text blending space ([`TEXT_GAMMA`]).
    pub(crate) text: bool,
}

impl Paint {
    /// The mode whose Fill, below 100% here, is part of the blend.
    fn partial(&self) -> Option<FillMode> {
        fill_mode(self.mode).filter(|_| self.fill < 1.0)
    }

    fn is_normal(&self) -> bool {
        matches!(self.mode, BlendMode::Normal | BlendMode::PassThrough)
    }

    /// How much of the backdrop a pixel of `alpha` covers.
    fn shown(&self, alpha: f32) -> f32 {
        alpha * self.opacity * if self.partial().is_some() { 1.0 } else { self.fill }
    }

    /// Whether [`over`] mixes a pixel of `alpha` in the text blending space.
    pub(crate) fn mixes_type(&self, alpha: f32) -> bool {
        let shown = self.shown(alpha);
        self.text && shown > 0.0 && !(self.is_normal() && shown >= 1.0)
    }

    /// What [`over`] costs per pixel of `colors` channels, without [`cost::TYPE_CHANNEL`].
    pub(crate) fn weight(&self, colors: u64) -> u64 {
        let mode = if self.is_normal() {
            0
        } else if self.partial().is_some() {
            cost::PARTIAL_FILL * if colors == 4 { 2 } else { 1 }
        } else if mixes_channels(self.mode) {
            cost::WHOLE_COLOR
        } else {
            cost::CHANNEL * colors
        };
        cost::COMPOSITED + mode
    }
}

/// Backdrop values this close to 0 or 1 count as exact in the modes whose result jumps there: a
/// composited value that should be 1 can come out a rounding step below it.
const EDGE: f32 = 1e-4;

/// The reference editor blends type in linear light raised to `1 / 1.45` by default, so that
/// anti-aliased edges look right. It is an application setting, not stored in the file.
const TEXT_GAMMA: f32 = 1.45;

fn text_encode(v: f32) -> f32 {
    let v = v.max(0.0);
    let linear = if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) };
    linear.powf(1.0 / TEXT_GAMMA)
}

fn text_decode(v: f32) -> f32 {
    srgb_encode(v.max(0.0).powf(TEXT_GAMMA))
}

fn color_burn(cb: f32, cs: f32) -> f32 {
    if cb >= 1.0 - EDGE {
        1.0
    } else if cs <= 0.0 {
        0.0
    } else {
        1.0 - ((1.0 - cb) / cs).min(1.0)
    }
}

fn color_dodge(cb: f32, cs: f32) -> f32 {
    if cb <= EDGE {
        0.0
    } else if cs >= 1.0 {
        1.0
    } else {
        (cb / (1.0 - cs)).min(1.0)
    }
}

/// Burn below the middle, dodge above it, with the backdrop's extremes winning.
fn burn_or_dodge(cb: f32, cs: f32) -> f32 {
    if cs <= 0.5 { color_burn(cb, 2.0 * cs) } else { color_dodge(cb, 2.0 * cs - 1.0) }
}

/// [`burn_or_dodge`] with the source's extremes winning.
fn vivid_light(cb: f32, cs: f32) -> f32 {
    if cs <= 0.0 {
        0.0
    } else if cs >= 1.0 {
        1.0
    } else if cs <= 0.5 {
        1.0 - ((1.0 - cb) / (2.0 * cs)).min(1.0)
    } else {
        (cb / (2.0 * (1.0 - cs))).min(1.0)
    }
}

fn hard_light(cb: f32, cs: f32) -> f32 {
    if cs <= 0.5 {
        cb * 2.0 * cs
    } else {
        let s = 2.0 * cs - 1.0;
        cb + s - cb * s
    }
}

fn soft_light(cb: f32, cs: f32) -> f32 {
    if cs <= 0.5 {
        2.0 * cb * cs + cb * cb * (1.0 - 2.0 * cs)
    } else {
        let d = if cb <= 0.25 { ((16.0 * cb - 12.0) * cb + 4.0) * cb } else { cb.max(0.0).sqrt() };
        2.0 * cb * (1.0 - cs) + d * (2.0 * cs - 1.0)
    }
}

/// `B(cb, cs)` of a mode that works channel by channel; the source for the others.
fn channel(mode: BlendMode, cb: f32, cs: f32) -> f32 {
    match mode {
        BlendMode::Darken => cb.min(cs),
        BlendMode::Multiply => cb * cs,
        BlendMode::ColorBurn => color_burn(cb, cs),
        BlendMode::LinearBurn => (cb + cs - 1.0).max(0.0),
        BlendMode::Lighten => cb.max(cs),
        BlendMode::Screen => cb + cs - cb * cs,
        BlendMode::ColorDodge => color_dodge(cb, cs),
        BlendMode::LinearDodge => (cb + cs).min(1.0),
        BlendMode::Overlay => hard_light(cs, cb),
        BlendMode::SoftLight => soft_light(cb, cs),
        BlendMode::HardLight => hard_light(cb, cs),
        BlendMode::VividLight => vivid_light(cb, cs),
        BlendMode::LinearLight => (cb + 2.0 * cs - 1.0).clamp(0.0, 1.0),
        BlendMode::PinLight => {
            if cs <= 0.5 {
                cb.min(2.0 * cs)
            } else {
                cb.max(2.0 * cs - 1.0)
            }
        }
        BlendMode::HardMix => {
            if burn_or_dodge(cb, cs) >= 0.5 - 1e-6 {
                1.0
            } else {
                0.0
            }
        }
        BlendMode::Difference => (cb - cs).abs(),
        BlendMode::Exclusion => cb + cs - 2.0 * cb * cs,
        BlendMode::Subtract => (cb - cs).max(0.0),
        BlendMode::Divide => {
            if cs > 0.0 {
                (cb / cs).min(1.0)
            } else if cb <= 0.0 {
                0.0
            } else {
                1.0
            }
        }
        _ => cs,
    }
}

/// Whether a mode works on the colour as a whole instead of channel by channel.
pub(crate) fn mixes_channels(mode: BlendMode) -> bool {
    matches!(
        mode,
        BlendMode::Hue | BlendMode::Saturation | BlendMode::Color | BlendMode::Luminosity | BlendMode::DarkerColor | BlendMode::LighterColor
    )
}

// Their formulas: W3C Compositing Level 1.

fn lum(c: [f32; 3]) -> f32 {
    0.3 * c[0] + 0.59 * c[1] + 0.11 * c[2]
}

fn sat(c: [f32; 3]) -> f32 {
    c[0].max(c[1]).max(c[2]) - c[0].min(c[1]).min(c[2])
}

/// `c` with its luminosity moved to `target`, then pulled towards its gray until it is in 0..1.
fn set_lum(c: [f32; 3], target: f32) -> [f32; 3] {
    let d = target - lum(c);
    let mut out = c.map(|v| v + d);
    let l = lum(out);
    let low = out[0].min(out[1]).min(out[2]);
    let high = out[0].max(out[1]).max(out[2]);
    if low < 0.0 {
        out = out.map(|v| if l > 0.0 { l + (v - l) * l / (l - low) } else { l });
    }
    if high > 1.0 {
        out = out.map(|v| if l < 1.0 { l + (v - l) * (1.0 - l) / (high - l) } else { l });
    }
    out
}

/// `c` stretched so that its saturation is `s` and its smallest channel 0.
fn set_sat(c: [f32; 3], s: f32) -> [f32; 3] {
    let low = c[0].min(c[1]).min(c[2]);
    let range = sat(c);
    c.map(|v| if range > 0.0 { (v - low) * s / range } else { 0.0 })
}

/// The first three colour samples; a gray pixel's one sample three times.
fn triple<const N: usize>(c: &[f32; N]) -> [f32; 3] {
    match c.as_slice() {
        [r, g, b, _, ..] => [*r, *g, *b],
        [v, ..] => [*v; 3],
        [] => [0.0; 3],
    }
}

/// The black sample of a CMYK pixel; 1 (no ink) in the other modes.
fn black<const N: usize>(c: &[f32; N]) -> f32 {
    if N == 5 { c.get(3).copied().unwrap_or(1.0) } else { 1.0 }
}

/// `rgb` and, in a CMYK pixel, `k`. The alpha is left for the caller.
fn joined<const N: usize>(rgb: [f32; 3], k: f32) -> [f32; N] {
    std::array::from_fn(|i| rgb.get(i).copied().unwrap_or(k))
}

/// `B(b, s)`. The last sample of the result, the alpha, means nothing.
fn blend<const N: usize>(mode: BlendMode, b: &[f32; N], s: &[f32; N]) -> [f32; N] {
    let (cb, cs) = (triple(b), triple(s));
    match mode {
        // In CMYK these three keep the backdrop's black and Luminosity takes the source's. Darker
        // and Lighter Color compare the luminosity times the black.
        BlendMode::Hue => joined(set_lum(set_sat(cs, sat(cb)), lum(cb)), black(b)),
        BlendMode::Saturation => joined(set_lum(set_sat(cb, sat(cs)), lum(cb)), black(b)),
        BlendMode::Color => joined(set_lum(cs, lum(cb)), black(b)),
        BlendMode::Luminosity => joined(set_lum(cb, lum(cs)), black(s)),
        BlendMode::DarkerColor if lum(cs) * black(s) < lum(cb) * black(b) => *s,
        BlendMode::LighterColor if lum(cs) * black(s) > lum(cb) * black(b) => *s,
        BlendMode::DarkerColor | BlendMode::LighterColor => *b,
        _ => std::array::from_fn(|i| channel(mode, b[i], s[i])),
    }
}

/// The modes whose Fill below 100% changes the blend itself instead of only covering less.
pub(crate) fn fill_mode(mode: BlendMode) -> Option<FillMode> {
    Some(match mode {
        BlendMode::ColorBurn => FillMode::ColorBurn,
        BlendMode::LinearBurn => FillMode::LinearBurn,
        BlendMode::ColorDodge => FillMode::ColorDodge,
        BlendMode::LinearDodge => FillMode::LinearDodge,
        BlendMode::VividLight => FillMode::VividLight,
        BlendMode::LinearLight => FillMode::LinearLight,
        BlendMode::HardMix => FillMode::HardMix,
        BlendMode::Difference => FillMode::Difference,
        _ => return None,
    })
}

/// [`blend`] at `fill` below 1 in one of [`fill_mode`]'s modes.
fn blend_partial<const N: usize>(mode: FillMode, b: &[f32; N], s: &[f32; N], fill: f32) -> Option<[f32; N]> {
    // Between opaque pixels the partial transfer is the blended colour alone.
    let one = |cb: [f32; 3], cs: [f32; 3]| {
        let opaque = |c: [f32; 3]| [c[0], c[1], c[2], 1.0];
        partial_pixel(mode, opaque(cb), opaque(cs), fill, FillOptions::INTEGER)
    };
    let [r, g, b3, _] = one(triple(b), triple(s))?;
    let k = if N == 5 { one([black(b); 3], [black(s); 3])?[0] } else { 0.0 };
    Some(joined([r, g, b3], k))
}

/// The straight-alpha source `s` over the straight-alpha backdrop `b`.
///
/// `αo·Co = (1 − αs)·αb·Cb + αs·αb·B(Cb, Cs) + (1 − αb)·αs·Cs`. In [`fill_mode`]'s modes a Fill
/// below 1 goes into `B` and covers less only where there is no backdrop.
pub(crate) fn over<const N: usize>(paint: Paint, b: &[f32; N], s: &[f32; N]) -> [f32; N] {
    let a = N - 1;
    let partial = paint.partial();
    let ab = b[a];
    let shown = paint.shown(s[a]);
    if shown <= 0.0 {
        return *b;
    }
    let normal = paint.is_normal();
    if normal && shown >= 1.0 {
        return std::array::from_fn(|i| if i == a { 1.0 } else { s[i] });
    }
    let alone = if partial.is_some() { shown * paint.fill } else { shown };
    let ao = ab + (1.0 - ab) * alone;
    if ao <= 0.0 {
        return [0.0; N];
    }
    let blended = match partial {
        _ if normal => *s,
        Some(mode) => blend_partial(mode, b, s, paint.fill).unwrap_or_else(|| blend(paint.mode, b, s)),
        None => blend(paint.mode, b, s),
    };
    let (below, both, above) = (ab * (1.0 - shown) / ao, ab * shown / ao, (1.0 - ab) * alone / ao);
    std::array::from_fn(|i| {
        if i == a {
            ao
        } else if !paint.text {
            below * b[i] + both * blended[i] + above * s[i]
        } else if (below <= 0.0 || b[i] == s[i]) && blended[i] == s[i] {
            // The round trip through the text space would only add rounding.
            s[i]
        } else {
            text_decode(below * text_encode(b[i]) + both * text_encode(blended[i]) + above * text_encode(s[i]))
        }
    })
}

/// The threshold that decides whether Dissolve shows the pixel at (`x`, `y`): even noise in 0..1
/// that depends on nothing else.
pub(crate) fn dissolve_noise(x: i32, y: i32) -> f32 {
    let mut h = (x as u32).wrapping_mul(0x8da6_b343) ^ (y as u32).wrapping_mul(0xd816_3841) ^ 0x9e37_79b9;
    h ^= h >> 15;
    h = h.wrapping_mul(0x2c1b_3c6d);
    h ^= h >> 12;
    (h & 0xffff) as f32 / 65536.0
}
