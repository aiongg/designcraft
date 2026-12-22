//! What one point of a page prints, worked out from the transparency rules of ISO 32000-2
//! clause 11 and from what the PDF writer puts in the file for each object
//! (`crates/pdf/src/export/walk.rs`). Nothing here comes from the flattener.
//!
//! Every ink is kept as an additive value (1 is paper, 0 is full ink), which is how blend
//! functions take subtractive colours (11.3.5). Spot inks have a value of their own beside the
//! process inks in every group and share its one shape and opacity (11.7.3).

use std::array::from_fn;

use designcraft_color::BlendMode;

use super::cases::{Kind, Object};

/// The plates: the four process inks, then the two spot inks of the cases.
pub const INKS: [&str; 6] = ["Cyan", "Magenta", "Yellow", "Black", "Gold", "Teal"];

/// One value per plate.
pub type PerInk<T> = [T; INKS.len()];

/// Values closer than this are the same: where a formula jumps (a dodge of solid ink, the
/// saturation of a grey), the exact value decides and not the last bit of a float.
const SAME: f64 = 1e-6;

/// What the PDF paints: a filled path, or a transparency group.
pub enum Element {
    Paint { cells: [i32; 4], tints: PerInk<f64>, replaces: PerInk<bool> },
    Group { isolated: bool, knockout: bool, opacity: f64, blend: BlendMode, elements: Vec<Element> },
}

/// The page's own group: isolated, not knockout (11.4.7).
pub fn page(objects: &[Object]) -> Element {
    group(true, false, objects.iter().flat_map(written).collect())
}

fn group(isolated: bool, knockout: bool, elements: Vec<Element>) -> Element {
    Element::Group { isolated, knockout, opacity: 1.0, blend: BlendMode::Normal, elements }
}

/// What the writer makes of an object. Opacity and blend mode go on an isolated group around it,
/// for a single path too, so the path inside is always painted Normal at 100 %. Isolate Blending
/// and Knockout Group make a second group inside that one. A group object with none of the four
/// leaves no trace: its objects are painted straight into what holds it.
fn written(object: &Object) -> Vec<Element> {
    let mut elements = match &object.kind {
        Kind::Rect { cells, overprint, .. } => {
            let tints = object.tints();
            // Nonzero overprint (`/OPM 1`): a CMYK paint replaces the inks it has some of, a
            // Separation paint its own ink (11.7.4.3). Without overprint a paint replaces every
            // ink, with none of it where it names none.
            let replaces = tints.map(|t| !overprint || t > 0.0);
            vec![Element::Paint { cells: *cells, tints, replaces }]
        }
        Kind::Group { isolate, knockout, children } => {
            let inside: Vec<Element> = children.iter().flat_map(written).collect();
            if *isolate || *knockout { vec![group(*isolate, *knockout, inside)] } else { inside }
        }
    };
    if object.opacity < 100 || object.blend != BlendMode::Normal {
        elements =
            vec![Element::Group { isolated: true, knockout: false, opacity: f64::from(object.opacity) / 100.0, blend: object.blend, elements }];
    }
    elements
}

/// The tint of each ink `page` prints in grid cell `cell`: its group over paper (11.4.7).
pub fn tints(page: &Element, cell: [i32; 2]) -> PerInk<f64> {
    let Element::Group { isolated, knockout, elements, .. } = page else { return [0.0; INKS.len()] };
    match composite(elements, PAPER, *isolated, *knockout, cell) {
        Some(c) => c.ink.map(|v| c.alpha * (1.0 - v)),
        None => [0.0; INKS.len()],
    }
}

/// The colour and opacity at the point.
#[derive(Clone, Copy)]
struct Colour {
    ink: PerInk<f64>,
    alpha: f64,
}

/// Nothing painted yet.
const PAPER: Colour = Colour { ink: [1.0; INKS.len()], alpha: 0.0 };

/// Union (11.3.6).
fn union(a: f64, b: f64) -> f64 {
    a + b - a * b
}

/// A group's colour and opacity at `cell` over `backdrop` (11.4.4), the backdrop's own
/// contribution removed; `None` where it paints nothing. Shape is 0 or 1 at a point inside a
/// cell, so an element either misses the point or covers it.
fn composite(elements: &[Element], backdrop: Colour, isolated: bool, knockout: bool, cell: [i32; 2]) -> Option<Colour> {
    let initial = if isolated { PAPER } else { backdrop };
    let (mut result, mut group_alpha, mut painted) = (initial, 0.0, false);
    for element in elements {
        // In a knockout group each element meets the group's initial backdrop, not the elements
        // before it, and replaces them where it paints (11.4.6).
        let below = if knockout { initial } else { result };
        let (source, blended) = match element {
            Element::Paint { cells, tints, replaces } => {
                if !covers(*cells, cell) {
                    continue;
                }
                let ink = tints.map(|t| 1.0 - t);
                // Overprint is the blend mode CompatibleOverprint: the backdrop's value for the
                // inks the paint doesn't replace (11.7.4.3). In a knockout group that backdrop is
                // the group's own.
                let over = from_fn(|i| if replaces[i] { ink[i] } else { below.ink[i] });
                (Colour { ink, alpha: 1.0 }, over)
            }
            Element::Group { isolated, knockout, opacity, blend, elements } => {
                let Some(inner) = composite(elements, below, *isolated, *knockout, cell) else { continue };
                // A group is painted with all its inks: overprint inside it doesn't reach what
                // lies under it (11.7.4.5, the row for a transparency group).
                (Colour { ink: inner.ink, alpha: inner.alpha * opacity }, blend_inks(*blend, below.ink, inner.ink))
            }
        };
        painted = true;
        group_alpha = union(if knockout { 0.0 } else { group_alpha }, source.alpha);
        let alpha = union(below.alpha, source.alpha);
        // The basic compositing formula (11.3.3). Blending counts only as far as the backdrop
        // is painted, so the first object on the page keeps its colour in every mode.
        let ink = from_fn(|i| {
            let new = (1.0 - below.alpha) * source.ink[i] + below.alpha * blended[i];
            ((1.0 - source.alpha) * below.alpha * below.ink[i] + source.alpha * new) / alpha
        });
        result = Colour { ink, alpha };
    }
    // Backdrop removal (11.4.4); the factor is 0 for an isolated group.
    let remove = initial.alpha * (1.0 / group_alpha - 1.0);
    painted.then(|| Colour { ink: from_fn(|i| result.ink[i] + (result.ink[i] - initial.ink[i]) * remove), alpha: group_alpha })
}

pub fn covers(cells: [i32; 4], [x, y]: [i32; 2]) -> bool {
    let [x0, y0, x1, y1] = cells;
    (x0..x1).contains(&x) && (y0..y1).contains(&y)
}

/// The blend function on every ink.
fn blend_inks(mode: BlendMode, below: PerInk<f64>, source: PerInk<f64>) -> PerInk<f64> {
    let (b, s) = ([below[0], below[1], below[2]], [source[0], source[1], source[2]]);
    // Hue, Saturation, Color and Luminosity work on cyan, magenta and yellow as the complements
    // of red, green and blue; black comes from the source for Luminosity, else from the backdrop
    // (11.3.5.3).
    let cmy = match mode {
        BlendMode::Hue => set_lum(set_sat(s, sat(b)), lum(b)),
        BlendMode::Saturation => set_lum(set_sat(b, sat(s)), lum(b)),
        BlendMode::Color => set_lum(s, lum(b)),
        BlendMode::Luminosity => set_lum(b, lum(s)),
        _ => {
            // Difference and Exclusion turn paper over paper into ink, so on spot inks, as every
            // mode that doesn't keep white, they act as Normal (11.7.4.2).
            let keeps_white = !matches!(mode, BlendMode::Difference | BlendMode::Exclusion);
            return from_fn(|i| if i < 4 || keeps_white { separable(mode, below[i], source[i]) } else { source[i] });
        }
    };
    let black = if mode == BlendMode::Luminosity { source[3] } else { below[3] };
    // Modes that aren't separable act as Normal on spot inks too (11.7.4.2).
    [cmy[0], cmy[1], cmy[2], black, source[4], source[5]]
}

/// The separable blend functions, in the table's order (11.3.5.2).
fn separable(mode: BlendMode, b: f64, s: f64) -> f64 {
    match mode {
        BlendMode::Multiply => b * s,
        BlendMode::Screen => b + s - b * s,
        BlendMode::Overlay => separable(BlendMode::HardLight, s, b),
        BlendMode::Darken => b.min(s),
        BlendMode::Lighten => b.max(s),
        // ISO 32000-2 gives solid ink under a Color Dodge no light whatever the source, and paper
        // under a Color Burn no ink; ISO 32000-1 decides those by the source.
        BlendMode::ColorDodge if b < SAME => 0.0,
        BlendMode::ColorDodge if b >= 1.0 - s => 1.0,
        BlendMode::ColorDodge => b / (1.0 - s),
        BlendMode::ColorBurn if b > 1.0 - SAME => 1.0,
        BlendMode::ColorBurn if 1.0 - b >= s => 0.0,
        BlendMode::ColorBurn => 1.0 - (1.0 - b) / s,
        BlendMode::HardLight if s <= 0.5 => b * 2.0 * s,
        BlendMode::HardLight => separable(BlendMode::Screen, b, 2.0 * s - 1.0),
        BlendMode::SoftLight if s <= 0.5 => b - (1.0 - 2.0 * s) * b * (1.0 - b),
        BlendMode::SoftLight => {
            let d = if b <= 0.25 { ((16.0 * b - 12.0) * b + 4.0) * b } else { b.sqrt() };
            b + (2.0 * s - 1.0) * (d - b)
        }
        BlendMode::Difference => (b - s).abs(),
        BlendMode::Exclusion => b + s - 2.0 * b * s,
        // Normal; `blend_inks` has the other four.
        _ => s,
    }
}

fn lum([r, g, b]: [f64; 3]) -> f64 {
    0.3 * r + 0.59 * g + 0.11 * b
}

fn sat(c: [f64; 3]) -> f64 {
    max(c) - min(c)
}

fn max([r, g, b]: [f64; 3]) -> f64 {
    r.max(g).max(b)
}

fn min([r, g, b]: [f64; 3]) -> f64 {
    r.min(g).min(b)
}

/// SetLum with ClipColor.
fn set_lum(c: [f64; 3], l: f64) -> [f64; 3] {
    let d = l - lum(c);
    let c = c.map(|v| v + d);
    let (low, high) = (min(c), max(c));
    if low < -SAME {
        c.map(|v| l + (v - l) * l / (l - low))
    } else if high > 1.0 + SAME {
        c.map(|v| l + (v - l) * (1.0 - l) / (high - l))
    } else {
        c
    }
}

/// SetSat: the smallest value becomes 0 and the largest `s`; a grey stays without saturation.
fn set_sat(c: [f64; 3], s: f64) -> [f64; 3] {
    let (low, range) = (min(c), sat(c));
    if range < SAME { [0.0; 3] } else { c.map(|v| (v - low) * s / range) }
}

/// The model against numbers worked out by hand. Every object covers the one point looked at.
#[test]
fn the_model_gives_the_tints_worked_out_by_hand() {
    let rect = |swatch: &str| Object::rect([0, 0, 1, 1], swatch);
    let over = |swatch: &str| rect(swatch).overprinting();
    let set = |isolate, knockout, children| Object::group(isolate, knockout, children);
    let multiply = BlendMode::Multiply;
    let cases: [(&str, Vec<Object>, PerInk<f64>); 8] = [
        // Half of each: the cyan object has no yellow, so it takes half of what is there.
        ("50 % cyan over yellow", vec![rect("Lemon"), rect("Sky").opacity(50)], [0.5, 0.0, 0.5, 0.0, 0.0, 0.0]),
        // C 20 M 40 Y 60 under M 60: light left is 0.8 * 1, 0.6 * 0.4 and 0.4 * 1.
        ("Multiply of two tints", vec![rect("Sand"), rect("Rose").blend(multiply)], [0.2, 0.76, 0.6, 0.0, 0.0, 0.0]),
        // Gold overprints, so cyan stays full under it; 50 % of M 60 then halves both.
        ("overprinting spot under a transparent object", vec![rect("Sky"), over("Gold"), rect("Rose").opacity(50)], [0.5, 0.3, 0.0, 0.0, 0.5, 0.0]),
        // The same without overprint: gold took the cyan away.
        ("knocking out spot under a transparent object", vec![rect("Sky"), rect("Gold"), rect("Rose").opacity(50)], [0.0, 0.3, 0.0, 0.0, 0.5, 0.0]),
        // Isolated: Multiply has nothing under it in the group, which then covers the tan.
        ("Multiply in an isolated group", vec![rect("Sand"), set(true, false, vec![rect("Rose").blend(multiply)])], [0.0, 0.6, 0.0, 0.0, 0.0, 0.0]),
        // Knockout, not isolated: Multiply meets the tan (M 76 as above), and the object under it
        // in the group is gone.
        (
            "Multiply in a knockout group",
            vec![rect("Sand"), set(false, true, vec![rect("Soot"), rect("Rose").blend(multiply)])],
            [0.2, 0.76, 0.6, 0.0, 0.0, 0.0],
        ),
        // The gold leaves the cyan under the group alone, and the magenta in the group is gone.
        (
            "overprinting spot in a knockout group",
            vec![rect("Sky"), set(false, true, vec![rect("Rose"), over("Gold")])],
            [1.0, 0.0, 0.0, 0.0, 1.0, 0.0],
        ),
        // Of two 50 % objects in a knockout group only the upper one meets the cyan: M 60 / 2,
        // not 0.6 * 0.5 + 0.3 * 0.5.
        (
            "two 50 % objects in a knockout group",
            vec![rect("Sky"), set(false, true, vec![rect("Rose").opacity(50), rect("Rose").opacity(50)])],
            [0.5, 0.3, 0.0, 0.0, 0.0, 0.0],
        ),
    ];
    for (name, objects, expected) in cases {
        let actual = tints(&page(&objects), [0, 0]);
        assert!(actual.iter().zip(expected).all(|(a, e)| (a - e).abs() < 1e-9), "{name}: {actual:?}, not {expected:?}");
    }
}
