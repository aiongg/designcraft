//! Text As Black: a document's text drawn in black, so coloured type stays legible on a
//! monochrome device.

use std::sync::Arc;

use designcraft_color::Color;
use designcraft_color::swatch::{BLACK, ColorType, NONE, Swatch, SwatchValue, resolve, resolve_gradient};
use designcraft_compose::{Cache, RunStyle};
use designcraft_doc::Document;

/// The swatch the text is drawn in. It exists only in the copy [`text_as_black`] returns; no
/// swatch of a document is named with a control character.
pub(crate) const SWATCH: &str = "\u{1}Text As Black";

/// How far from white a colour component may be and still count as white.
const WHITE_TOLERANCE: f32 = 0.001;

/// A copy of `doc`, and `cache`'s compositions, that draw text in `black`: for the PDF writer and
/// for the renderer alike, so text inside an object that is exported as an image is black too.
///
/// Fill and stroke become solid `black`, tints and gradients included, in stories, table cells,
/// footnotes and text on a path. Text in [None], [Paper] or white keeps its colour. An underline or
/// strikethrough follows its text when it has the text's colour; one with a colour of its own (a
/// marker-pen bar behind the text, say) keeps it. Text that overprints still does; other text
/// knocks out. Outlined type, placed graphics, shadows and paragraph shading are not text.
pub fn text_as_black(doc: &Document, cache: &Cache, black: Color) -> (Document, Cache) {
    let own: Arc<[Swatch]> = doc.swatches.iter().filter(|s| s.name != SWATCH).cloned().collect();
    let mut out = doc.clone();
    out.swatches.retain(|s| s.name != SWATCH);
    out.swatches.push(Swatch {
        name: SWATCH.into(),
        value: SwatchValue::Color { color: black, color_type: ColorType::Process },
        locked: true,
        named: true,
        hidden: true,
        overprint: false,
        imported: false,
        mixed: None,
    });
    // Appearance of Black overprints 100% [Black] by the swatch's name, which the text loses.
    let overprints_black = doc.settings.overprint_black && matches!(black, Color::Cmyk { .. });
    let cache = cache.restyled(move |st| blacken(st, &own, overprints_black));
    (out, cache)
}

fn blacken(st: &mut RunStyle, swatches: &[Swatch], overprints_black: bool) {
    let is_black = |name: &str, tint: f32| overprints_black && name == BLACK && tint >= 0.999;
    if !keeps_color(swatches, &st.fill, st.fill_tint) {
        for rule in [&mut st.underline_rule, &mut st.strike_rule] {
            if rule.color == st.fill && rule.tint == st.fill_tint {
                rule.color = SWATCH.into();
                rule.tint = 1.0;
            }
        }
        st.overprint_fill |= is_black(&st.fill, st.fill_tint);
        st.fill = SWATCH.into();
        st.fill_tint = 1.0;
    }
    if !keeps_color(swatches, &st.stroke, st.stroke_tint) {
        st.overprint_stroke |= is_black(&st.stroke, st.stroke_tint);
        st.stroke = SWATCH.into();
        st.stroke_tint = 1.0;
    }
}

/// Whether text painted `name` at `tint` keeps its colour: nothing is drawn, or it is paper or
/// white.
fn keeps_color(swatches: &[Swatch], name: &str, tint: f32) -> bool {
    // Already changed, by an earlier pass over the same document.
    if name == NONE || name == SWATCH {
        return true;
    }
    if let Some(gradient) = resolve_gradient(swatches, name) {
        return gradient.stops.iter().all(|s| s.swatch.as_deref().is_some_and(|n| is_paper(swatches, n)) || is_white(&s.color));
    }
    is_paper(swatches, name) || resolve(swatches, name, tint).is_none_or(|c| is_white(&c))
}

/// [Paper] or a tint of it: no ink, whatever colour the screen shows for it.
fn is_paper(swatches: &[Swatch], name: &str) -> bool {
    let mut n = name;
    for _ in 0..8 {
        match swatches.iter().find(|s| s.name == n).map(|s| &s.value) {
            Some(SwatchValue::Paper { .. }) => return true,
            Some(SwatchValue::Tint { base, .. }) => n = base,
            _ => return false,
        }
    }
    false
}

/// White is white in every space a print job converts between, so the colour's own numbers say it.
fn is_white(c: &Color) -> bool {
    match *c {
        Color::Rgb { r, g, b } => [r, g, b].iter().all(|v| *v >= 1.0 - WHITE_TOLERANCE),
        Color::Cmyk { c, m, y, k } => [c, m, y, k].iter().all(|v| *v <= WHITE_TOLERANCE),
        Color::Gray { k } => k <= WHITE_TOLERANCE,
        Color::Lab { l, a, b } => l >= 100.0 * (1.0 - WHITE_TOLERANCE) && a.abs().max(b.abs()) <= 100.0 * WHITE_TOLERANCE,
    }
}
