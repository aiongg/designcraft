//! The few colours that stand for a picture: a weighted median cut, and which pixels of a drawn area count for it.

use crate::cmd::style::ScreenColor;

/// The most colours a theme has.
pub(super) const MAX_COLORS: usize = 5;

/// A colour and how much of the picture has it.
pub(super) type Sample = (ScreenColor, u64);

/// At most [`MAX_COLORS`] colours for `samples`, the one that stands for the most weight first and equal ones by their
/// numbers: a weighted median cut, each colour the mean of its part. With no more distinct colours than that, they are the
/// result as they are. The order of the samples doesn't matter; those without weight are left out.
pub(super) fn quantize_theme(samples: impl IntoIterator<Item = Sample>) -> Vec<Sample> {
    let all = merged(samples);
    let mut parts = if all.is_empty() { Vec::new() } else { vec![all] };
    loop {
        let mut theme = merged(parts.iter().filter_map(|part| mean(part)));
        theme.sort_by_key(|&(color, weight)| (std::cmp::Reverse(weight), color));
        // Two parts can have one mean, so the parts are cut until the means are enough.
        if theme.len() < MAX_COLORS
            && let Some((at, axis)) = widest(&parts)
        {
            let rest = cut(&mut parts[at], axis);
            parts.push(rest);
            continue;
        }
        theme.truncate(MAX_COLORS);
        return theme;
    }
}

/// Each colour once, with all its weight, in the order of the numbers.
fn merged(samples: impl IntoIterator<Item = Sample>) -> Vec<Sample> {
    let mut all: Vec<Sample> = samples.into_iter().filter(|(_, weight)| *weight > 0).collect();
    all.sort_unstable_by_key(|(color, _)| *color);
    all.dedup_by(|next, kept| {
        let same = next.0 == kept.0;
        if same {
            kept.1 += next.1;
        }
        same
    });
    all
}

fn weight(part: &[Sample]) -> u64 {
    part.iter().map(|(_, weight)| weight).sum()
}

fn mean(part: &[Sample]) -> Option<Sample> {
    let total = weight(part);
    if total == 0 {
        return None;
    }
    let channel = |axis: usize| (part.iter().map(|(color, weight)| u64::from(color.0[axis]) * weight).sum::<u64>() / total) as u8;
    Some((ScreenColor([channel(0), channel(1), channel(2)]), total))
}

/// The part to cut next and the channel to cut it on: the one whose widest channel spans the most for its weight. `None`
/// when every part is one colour.
fn widest(parts: &[Vec<Sample>]) -> Option<(usize, usize)> {
    let span = |part: &[Sample], axis: usize| {
        let values = part.iter().map(|(color, _)| color.0[axis]);
        values.clone().max().unwrap_or(0) - values.min().unwrap_or(0)
    };
    let widest = |part: &[Sample]| (0..3).map(|axis| (span(part, axis), axis)).max().unwrap_or((0, 0));
    parts
        .iter()
        .enumerate()
        .map(|(at, part)| (widest(part), weight(part), at))
        .filter(|((span, _), ..)| *span > 0)
        .max_by_key(|((span, _), weight, at)| (u64::from(*span) * weight, *at))
        .map(|((_, axis), _, at)| (at, axis))
}

/// Cuts `part` in two on channel `axis`, where half its weight is reached; returns the second half. Both have a colour.
fn cut(part: &mut Vec<Sample>, axis: usize) -> Vec<Sample> {
    part.sort_by_key(|(color, _)| color.0[axis]);
    let half = weight(part) / 2;
    let mut reached = 0;
    let before = part.iter().take_while(|(_, weight)| {
        let below = reached < half;
        reached += weight;
        below
    });
    let at = before.count().clamp(1, part.len().saturating_sub(1).max(1)).min(part.len());
    part.split_off(at)
}

/// How many of the colours of an area's flat spots a blend is looked for between, the most common ones.
const FLAT_COLORS: usize = 16;

/// The pixels of a drawn area that count, from `pixels`, rows of `width` with a border one pixel wide that is not part of
/// the area. The edge of a shape is drawn in blends of the colours on its two sides, which nobody put on the page: a pixel
/// outside every flat spot (two by two pixels of one colour) that touches one is left out when it touches two of different
/// colours, or when it is a blend of the colour it touches and another flat colour of the area. Pixels where nothing is
/// drawn count as flat `paper` there, but not as samples.
pub(super) fn without_edges(pixels: &[Option<ScreenColor>], width: usize, paper: ScreenColor) -> Vec<Sample> {
    if width < 3 || pixels.len() < width * 3 {
        return Vec::new();
    }
    let height = pixels.len() / width;
    let mut flat = vec![false; pixels.len()];
    for y in 0..height - 1 {
        for x in 0..width - 1 {
            let spot = [y * width + x, y * width + x + 1, (y + 1) * width + x, (y + 1) * width + x + 1];
            if spot.iter().all(|&i| pixels[i] == pixels[spot[0]]) {
                spot.iter().for_each(|&i| flat[i] = true);
            }
        }
    }
    let mut common = merged(pixels.iter().zip(&flat).filter(|(_, flat)| **flat).map(|(color, _)| (color.unwrap_or(paper), 1)));
    common.sort_by_key(|&(color, weight)| (std::cmp::Reverse(weight), color));
    common.truncate(FLAT_COLORS);
    let is_edge = |x: usize, y: usize| {
        let at = y * width + x;
        if flat[at] {
            return false;
        }
        let near = (y - 1..=y + 1).flat_map(|y| (x - 1..=x + 1).map(move |x| y * width + x));
        let mut touched: Vec<Option<ScreenColor>> = near.filter(|&i| flat[i]).map(|i| pixels[i]).collect();
        touched.dedup();
        let blend = |of: ScreenColor| pixels[at].is_some_and(|color| common.iter().any(|(other, _)| is_blend(color, of, *other)));
        touched.iter().any(|color| *color != touched[0] || blend(color.unwrap_or(paper)))
    };
    let inside = || (1..height - 1).flat_map(move |y| (1..width - 1).map(move |x| (x, y)));
    let sample = |(x, y): (usize, usize)| pixels[y * width + x].map(|color| (color, 1));
    let kept: Vec<Sample> = inside().filter(|&(x, y)| !is_edge(x, y)).filter_map(sample).collect();
    // An area narrower than the edges in it is all edge.
    if kept.is_empty() { inside().filter_map(sample).collect() } else { kept }
}

/// Whether `color` is `a` and `b` mixed in some proportion, but for the rounding of each channel.
fn is_blend(color: ScreenColor, a: ScreenColor, b: ScreenColor) -> bool {
    let from_a = |to: ScreenColor| [0, 1, 2].map(|axis| i32::from(to.0[axis]) - i32::from(a.0[axis]));
    let (part, whole) = (from_a(color), from_a(b));
    // The channel that tells the proportion best.
    let axis = (0..3).max_by_key(|&axis| whole[axis].abs()).unwrap_or(0);
    let (p, w) = (part[axis] * whole[axis].signum(), whole[axis].abs());
    w > 0 && (0..=w).contains(&p) && (0..3).all(|i| (part[i] * w - whole[i] * p).abs() <= 2 * w)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;

    struct Rng(u64);

    impl Rng {
        fn below(&mut self, n: u64) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            (self.0 >> 16) % n
        }
    }

    /// Generated pictures of 1 to 40 colours against a histogram: the theme has as many colours as the picture has, up to
    /// five; a picture of no more than five gives exactly those; the weights add up, each colour lies among the picture's,
    /// the heaviest comes first, and the order of the samples doesn't matter.
    #[test]
    fn a_theme_stands_for_its_picture() {
        let mut rng = Rng(0x9e37_79b9_7f4a_7c15);
        for case in 0..600u64 {
            // Neighbouring numbers in some cases, whose parts can share a mean.
            let step = [1, 3, 85][(case % 3) as usize];
            let mut samples: Vec<Sample> =
                (0..=rng.below(40)).map(|_| (ScreenColor([0; 3].map(|_: u8| (rng.below(4) * step) as u8)), rng.below(1000))).collect();
            let mut picture: BTreeMap<ScreenColor, u64> = BTreeMap::new();
            for (color, weight) in samples.iter().filter(|(_, weight)| *weight > 0) {
                *picture.entry(*color).or_default() += weight;
            }
            let theme = quantize_theme(samples.clone());
            assert_eq!(theme.len(), picture.len().min(MAX_COLORS), "case {case}: {theme:?} for {picture:?}");
            assert!(theme.windows(2).all(|w| w[0].1 > w[1].1 || w[0].1 == w[1].1 && w[0].0 < w[1].0), "case {case}: {theme:?}");
            if picture.len() <= MAX_COLORS {
                assert_eq!(theme.iter().copied().collect::<BTreeMap<_, _>>(), picture, "case {case}");
            }
            assert!(weight(&theme) <= picture.values().sum::<u64>(), "case {case}");
            for axis in 0..3 {
                let of = |colors: Vec<&ScreenColor>| (colors.iter().map(|c| c.0[axis]).min(), colors.iter().map(|c| c.0[axis]).max());
                let (all, got) = (of(picture.keys().collect()), of(theme.iter().map(|(c, _)| c).collect()));
                assert!(theme.is_empty() || got.0 >= all.0 && got.1 <= all.1, "case {case}: {got:?} outside {all:?}");
            }
            for i in (1..samples.len()).rev() {
                samples.swap(i, rng.below(i as u64 + 1) as usize);
            }
            assert_eq!(quantize_theme(samples), theme, "case {case}: in another order");
        }
    }

    const PAPER: ScreenColor = ScreenColor([255, 255, 255]);
    const INK: ScreenColor = ScreenColor([0, 170, 68]);

    /// `shape` in [`INK`], drawn on a square of `side` pixels as a renderer does: each pixel by how much of it is covered.
    fn drawn(side: usize, ground: Option<ScreenColor>, shape: impl Fn(f64, f64) -> bool) -> Vec<Option<ScreenColor>> {
        const STEPS: usize = 8;
        let covered = |x: usize, y: usize| {
            let at = |i: usize| (i as f64 + 0.5) / STEPS as f64;
            (0..STEPS * STEPS).filter(|i| shape(x as f64 + at(i % STEPS), y as f64 + at(i / STEPS))).count()
        };
        let mix = |part: usize| {
            let share = part as f64 / (STEPS * STEPS) as f64;
            let under = ground.unwrap_or(PAPER);
            ScreenColor([0, 1, 2].map(|c| (f64::from(under.0[c]) * (1.0 - share) + f64::from(INK.0[c]) * share).round() as u8))
        };
        let pixel = |i: usize| match covered(i % side, i / side) {
            0 => ground,
            part => Some(mix(part)),
        };
        (0..side * side).map(pixel).collect()
    }

    /// Curves, slopes and sharp points at any place between pixels, on paper and where nothing is drawn: the theme of flat
    /// art is its own colours.
    #[test]
    fn no_blend_of_an_edge_counts_whatever_the_shape() {
        let side = 64;
        for (at, radius) in [(32.0, 27.0), (32.0, 26.5), (31.7, 25.3), (32.3, 9.4)] {
            for ground in [Some(PAPER), None] {
                let colors = |shape: &dyn Fn(f64, f64) -> bool| -> std::collections::BTreeSet<ScreenColor> {
                    without_edges(&drawn(side, ground, shape), side, PAPER).into_iter().map(|(color, _)| color).collect()
                };
                let own: std::collections::BTreeSet<_> = ground.into_iter().chain([INK]).collect();
                let polar = |x: f64, y: f64| ((x - at).hypot(y - at), (y - at).atan2(x - at));
                assert_eq!(colors(&|x, y| polar(x, y).0 < radius), own, "a circle of {radius} at {at}");
                for turn in [0.0, 0.1, 0.5, std::f64::consts::FRAC_PI_4] {
                    // A regular polygon, and a star of thin spikes.
                    let folded = |angle: f64, n: f64| ((angle - turn) * n / std::f64::consts::TAU).rem_euclid(1.0) - 0.5;
                    let square = |x: f64, y: f64| {
                        let (r, angle) = polar(x, y);
                        r * (folded(angle, 4.0) * std::f64::consts::FRAC_PI_2).cos() < radius * 0.7
                    };
                    let star = |x: f64, y: f64| {
                        let (r, angle) = polar(x, y);
                        r < radius * (0.3 + 1.4 * folded(angle, 5.0).abs())
                    };
                    assert_eq!(colors(&square), own, "a square turned by {turn}, {radius} at {at}");
                    assert_eq!(colors(&star), own, "a star turned by {turn}, {radius} at {at}");
                }
            }
        }
    }

    /// A line too thin for a flat spot is art, not an edge, when its colour is no blend of the colours around it.
    #[test]
    fn a_hairline_of_another_colour_counts() {
        let side = 40;
        let (red, blue) = (ScreenColor([255, 0, 0]), ScreenColor([0, 0, 255]));
        let pixel = |i: usize| match i % side {
            10 => red,
            25.. => blue,
            _ => PAPER,
        };
        let pixels: Vec<_> = (0..side * side).map(|i| Some(pixel(i))).collect();
        assert!(without_edges(&pixels, side, PAPER).iter().any(|(color, _)| *color == red));
    }
}
