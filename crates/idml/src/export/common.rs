use std::collections::HashMap;

use designcraft_color::swatch::MAX_TINT_DEPTH;

use super::{Affine, Color, Document, El, SwatchValue, num};

pub(crate) fn uid(n: u64) -> String {
    format!("u{n:x}")
}

pub(super) fn p(name: &str, ty: &str, val: impl Into<String>) -> El {
    crate::xml::from_craft(craft_idml::prop(name, ty, val))
}

/// Insert a `<Properties>` element as the first child when there are any.
pub(super) fn with_props(el: El, props: Vec<El>) -> El {
    crate::xml::from_craft_for_write(craft_idml::with_props(crate::xml::to_craft(&el), props.into_iter().map(|p| crate::xml::to_craft(&p)).collect()))
}

pub(super) fn pkg_root(kind: &str) -> El {
    crate::xml::from_craft(craft_idml::part_root(kind))
}

pub(super) fn bool_s(b: bool) -> &'static str {
    if b { "true" } else { "false" }
}

pub(super) fn pct(v: f64) -> String {
    num(v * 100.0)
}

/// Use the coarsest decimal that still imports as the original normalized channel.
fn color_units(value: f32, scale: f64) -> f64 {
    if !value.is_finite() || value == 0.0 {
        return 0.0;
    }
    let scaled = f64::from(value) * scale;
    let mut factor = 1.0;
    for _ in 0..=9 {
        let rounded = (scaled * factor).round() / factor;
        if (rounded / scale) as f32 == value {
            return rounded;
        }
        factor *= 10.0;
    }
    scaled
}

pub(super) fn color_percent(value: f32) -> f64 {
    color_units(value, 100.0)
}

pub(super) fn tint_value(value: f32) -> String {
    color_percent(value).to_string()
}

/// Tint swatch name → the colour at the end of its bases and how much of it prints; `None` when
/// they don't end in a colour (a missing base, `[None]`, a gradient, a circle).
pub(super) type Tints = HashMap<String, Option<(String, f32)>>;

pub(super) fn tint_bases(d: &Document) -> Tints {
    let base_of = |name: &str| -> Option<(String, f32)> {
        let (mut swatch, mut share) = (d.swatch(name)?, 1.0);
        for _ in 0..=MAX_TINT_DEPTH {
            match &swatch.value {
                SwatchValue::Tint { base, tint } => {
                    share *= *tint;
                    swatch = d.swatch(base)?;
                }
                SwatchValue::None | SwatchValue::Gradient { .. } => return None,
                SwatchValue::Color { .. } | SwatchValue::Paper { .. } | SwatchValue::Registration => return Some((swatch.name.clone(), share)),
            }
        }
        None
    };
    let tints = d.swatches.iter().filter(|s| matches!(s.value, SwatchValue::Tint { .. }));
    tints.map(|s| (s.name.clone(), base_of(&s.name))).collect()
}

/// Whether `tint` is given and isn't 100 %.
pub(super) fn not_full(tint: impl Into<Option<f32>>) -> bool {
    tint.into().is_some_and(|t| (t - 1.0).abs() >= f32::EPSILON || t.is_nan())
}

/// (space, value) for a colour.
pub(super) fn color_value(c: &Color) -> (&'static str, String) {
    match *c {
        Color::Cmyk { c, m, y, k } => {
            let [c, m, y, k] = [c, m, y, k].map(color_percent);
            ("CMYK", format!("{c} {m} {y} {k}"))
        }
        Color::Rgb { r, g, b } => {
            let [r, g, b] = [r, g, b].map(|v| color_units(v, 255.0));
            ("RGB", format!("{r} {g} {b}"))
        }
        Color::Gray { k } => ("CMYK", format!("0 0 0 {}", color_percent(k))),
        Color::Lab { l, a, b } => {
            let [l, a, b] = [l, a, b].map(|v| color_units(v, 1.0));
            ("LAB", format!("{l} {a} {b}"))
        }
    }
}

pub(super) fn affine_s(a: Affine) -> String {
    a.as_coeffs().iter().map(|v| num(*v)).collect::<Vec<_>>().join(" ")
}

pub(super) fn xref_format_self(i: usize) -> String {
    format!("CrossReferenceFormat/f{i}")
}

/// The IDML `ChangeType` of a tracked change.
pub(super) fn change_type(mark: Option<designcraft_doc::ChangeMark>) -> Option<&'static str> {
    match mark {
        Some(designcraft_doc::ChangeMark::Deleted) => Some("DeletedText"),
        Some(designcraft_doc::ChangeMark::Inserted) => Some("InsertedText"),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn color_and_tint_serialize_special_values_as_zero() {
        for value in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, -0.0] {
            assert_eq!(color_value(&Color::Rgb { r: value, g: 127.125 / 255.0, b: value }), ("RGB", "0 127.125 0".to_owned()));
            assert_eq!(color_value(&Color::Cmyk { c: value, m: 0.85, y: 0.9, k: value }), ("CMYK", "0 85 90 0".to_owned()));
            assert_eq!(color_value(&Color::Gray { k: value }), ("CMYK", "0 0 0 0".to_owned()));
            assert_eq!(tint_value(value), "0");
        }
        assert_eq!(tint_value(0.4), "40");
    }

    #[test]
    fn tiny_tints_keep_their_round_trip_precision() {
        let tint = 1e-12_f32;
        let exported = tint_value(tint).parse::<f64>().unwrap();
        assert_eq!((exported / 100.0) as f32, tint);
    }
}
