//! [Registration] on objects of the page. It prints at full strength on every plate, which is
//! meant for printer's marks.
//!
//! What counts is what prints. Text is looked at as composed: its runs have the colours of the
//! nested, GREP, bullet and table styles that apply, its rules, shading, borders and separators are
//! there as drawn, and text no page shows is not there. The places a document names a swatch are
//! those `Document::rename_swatch_refs` visits, and the effects of an object's fill, stroke, text
//! and graphic levels.

use std::cell::OnceCell;
use std::collections::{BTreeMap, BTreeSet, HashSet};

use designcraft_color::{Swatch, SwatchValue};
use designcraft_compose::{Cache, ComposedStory, FrameText, RunStyle};
use designcraft_doc::{CellStroke, Content, Document, Effects, Graphic, Item, ItemId, Level, StrokeType};
use designcraft_geom::Affine;

use super::{Issue, overset_location, page_of, rules, white_overprint};
use crate::preflight_profile::{PreflightProfile, Rule};

const KIND: &str = "registrationUsed";
/// Swatches made of other swatches (tints, gradients), followed before giving up (as
/// `swatch::resolve` does).
const MAX_SWATCH_DEPTH: usize = 8;
/// Tables and notes in one another, followed before giving up.
const MAX_TEXT_DEPTH: usize = 16;

/// What of an object is in [Registration], in the order a message names it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Part {
    Fill,
    Stroke,
    Gap,
    Image,
    Effect,
    Text,
    Bar,
    Ruby,
    Kenten,
    Rule,
    CellFill,
    CellStroke,
}

impl Part {
    fn name(self) -> &'static str {
        match self {
            Part::Fill => "fill",
            Part::Stroke => "stroke",
            Part::Gap => "stroke gap",
            Part::Image => "image colour",
            Part::Effect => "effect colour",
            Part::Text => "text colour",
            Part::Bar => "underline or strikethrough",
            Part::Ruby => "ruby colour",
            Part::Kenten => "kenten colour",
            Part::Rule => "rule, shading or border",
            Part::CellFill => "table cell fill",
            Part::CellStroke => "table stroke",
        }
    }
}

type Parts = BTreeSet<Part>;

/// Whether swatch `name` is [Registration], a tint of it, or a gradient with a stop of either.
fn prints_on_every_plate(swatches: &[Swatch], name: &str, depth: usize) -> bool {
    let inner = |name: &str| depth < MAX_SWATCH_DEPTH && prints_on_every_plate(swatches, name, depth + 1);
    match swatches.iter().find(|s| s.name == name).map(|s| &s.value) {
        Some(SwatchValue::Registration) => true,
        Some(SwatchValue::Tint { base, .. }) => inner(base),
        Some(SwatchValue::Gradient { gradient }) => gradient.stops.iter().filter_map(|stop| stop.swatch.as_deref()).any(inner),
        _ => false,
    }
}

struct Finder<'a> {
    d: &'a Document,
    /// The names of the swatches that print on every plate.
    swatches: HashSet<&'a str>,
    /// Strokes and rules up to this weight are fine: marks drawn by hand.
    lines_up_to: f64,
}

/// One issue for each object that uses it. An object of a parent page has no page; text in a table
/// or a note counts for the frame that shows it.
pub(super) fn check(d: &Document, cache: &Cache, profile: &PreflightProfile, out: &mut Vec<Issue>) {
    let swatches: HashSet<&str> = d.swatches.iter().map(|s| s.name.as_str()).filter(|name| prints_on_every_plate(&d.swatches, name, 0)).collect();
    if swatches.is_empty() {
        return;
    }
    let finder = Finder { d, swatches, lines_up_to: profile.number(Rule::Registration, "strokeAllowedUpTo") };
    let text = finder.text(cache);
    let parts = |it: &Item, xf: Affine| {
        let mut parts = finder.item(it, xf);
        parts.extend(text.get(&it.id).into_iter().flatten());
        parts
    };
    super::walk_items(d, &mut |at, it, parent| {
        let parts = parts(it, parent * it.xf);
        if !parts.is_empty() {
            out.push(issue(&parts, it.id, page_of(d, at, it, parent)));
        }
    });
    // Objects anchored in text, on the page of the frame that shows them.
    let mut anchored = BTreeMap::new();
    for (_, it) in d.anchored_items() {
        let parts = parts(it, it.xf);
        if !parts.is_empty() {
            anchored.insert(it.id, parts);
        }
    }
    for (id, parts) in anchored {
        // None: the text around it is overset.
        if let Some((_, page, _)) = overset_location(d, cache, id) {
            out.push(issue(&parts, id, page));
        }
    }
}

fn issue(parts: &Parts, item: ItemId, page: Option<usize>) -> Issue {
    let names: Vec<&str> = parts.iter().map(|p| p.name()).collect();
    let message = format!("[Registration] is used as the {} of this object; it prints on every plate", white_overprint::list(&names));
    Issue::new(Rule::Registration, KIND, message, Some(item), page)
}

/// The effects of one level of `it`, `None` where they have nothing to draw on: `it` has no such
/// level ([`Item::transparency`]), or no fill or stroke for it.
fn effects(it: &Item, level: Level) -> Option<&Effects> {
    match level {
        Level::Object => Some(&it.effects),
        Level::Fill => (!it.is_group() && !it.fill.is_none()).then_some(&it.levels.fill.effects),
        Level::Stroke => (!it.is_group() && !it.stroke.is_none()).then_some(&it.levels.stroke.effects),
        Level::Text => it.is_text_frame().then_some(&it.levels.text.effects),
        Level::Graphic => it.graphic().map(|g| &g.transparency.effects),
    }
}

/// The most a length in a frame is scaled by on the page, worked out when a line's weight matters.
struct Scale<'a> {
    d: &'a Document,
    frame: ItemId,
    held: OnceCell<f64>,
}

impl Scale<'_> {
    fn get(&self) -> f64 {
        *self.held.get_or_init(|| {
            let found = self.d.find(self.frame).zip(self.d.item(self.frame));
            found.map_or(1.0, |(loc, it)| rules::scales(self.d.parent_xf(&loc) * it.xf).1)
        })
    }
}

impl Finder<'_> {
    fn is(&self, swatch: &str) -> bool {
        self.swatches.contains(swatch)
    }

    /// Whether a line of `weight`, scaled by `scale` on the page, is one to report.
    fn heavy(&self, weight: f64, scale: impl FnOnce() -> f64) -> bool {
        weight > 0.0 && (self.lines_up_to <= 0.0 || weight * scale() > self.lines_up_to)
    }

    /// What of `it` itself is in it; `xf` takes the item's coordinates to the spread's.
    fn item(&self, it: &Item, xf: Affine) -> Parts {
        let mut parts = Parts::new();
        if self.is(&it.fill.swatch) {
            parts.insert(Part::Fill);
        }
        let stroke = &it.stroke;
        // Under uneven scaling, the thickest lines count.
        if self.heavy(stroke.weight, || rules::scales(xf).1) {
            if self.is(&stroke.swatch) {
                parts.insert(Part::Stroke);
            }
            if !stroke.is_none() && self.is(&stroke.gap_swatch) && self.has_gaps(&stroke.kind) {
                parts.insert(Part::Gap);
            }
        }
        if let Content::Graphic(g) = &it.content
            && self.colors_image(g)
        {
            parts.insert(Part::Image);
        }
        if Level::ALL.into_iter().filter_map(|level| effects(it, level)).any(|e| self.colors_effects(e)) {
            parts.insert(Part::Effect);
        }
        parts
    }

    /// Whether an effect of `e` that is on has a colour in it.
    fn colors_effects(&self, e: &Effects) -> bool {
        let colors = [
            (e.drop_shadow.on, &e.drop_shadow.color),
            (e.inner_shadow.on, &e.inner_shadow.color),
            (e.outer_glow.on, &e.outer_glow.color),
            (e.inner_glow.on, &e.inner_glow.color),
            (e.satin.on, &e.satin.color),
            (e.bevel.on, &e.bevel.highlight),
            (e.bevel.on, &e.bevel.shadow),
        ];
        colors.into_iter().any(|(on, color)| on && self.is(color))
    }

    /// The gap colour shows between dashes, dots and stripes only.
    fn has_gaps(&self, kind: &StrokeType) -> bool {
        !matches!(self.d.stroke_kind(kind), StrokeType::Solid)
    }

    /// Whether `g` is an image that takes the swatch applied to it: greyscale and bitmap images do.
    /// An image that can't be read counts as one.
    fn colors_image(&self, g: &Graphic) -> bool {
        if !self.is(&g.fill.swatch) {
            return false;
        }
        let bytes = self.d.assets.get(&g.asset).and_then(|a| a.data.load().ok());
        bytes.is_none_or(|b| designcraft_images::tone(&b).is_some())
    }

    /// What of the text in each frame is in it, by frame.
    fn text(&self, cache: &Cache) -> BTreeMap<ItemId, Parts> {
        let mut out = BTreeMap::new();
        for story in self.d.stories.values().filter(|s| !s.frames.is_empty()) {
            let composed = cache.get(self.d, story.id, None);
            for frame in &composed.frames {
                let scale = Scale { d: self.d, frame: frame.frame, held: OnceCell::new() };
                let mut parts = Parts::new();
                self.frame(&composed, frame, &scale, 0, &mut parts);
                if !parts.is_empty() {
                    out.insert(frame.frame, parts);
                }
            }
        }
        out
    }

    /// The text `frame` of `story` shows, its tables and its notes.
    fn frame(&self, story: &ComposedStory, frame: &FrameText, scale: &Scale, depth: usize, parts: &mut Parts) {
        if depth > MAX_TEXT_DEPTH {
            return;
        }
        // What a glyph of each style draws, and the bars across it. Most text uses none of it.
        let styles: Vec<(Parts, bool)> = story.styles.iter().map(|s| (self.glyph(s, &story.styles, scale), self.bars(s, scale))).collect();
        if styles.iter().any(|(glyph, bars)| *bars || !glyph.is_empty()) {
            for g in frame.lines.iter().flat_map(|l| &l.glyphs) {
                let Some((glyph, bars)) = styles.get(g.style as usize) else { continue };
                if g.visible && !g.rendered_char.is_whitespace() {
                    parts.extend(glyph);
                }
                if *bars && g.spans_rules() {
                    parts.insert(Part::Bar);
                }
            }
        }
        for deco in frame.decos.iter().filter(|deco| !deco.nonprinting && self.is(&deco.color)) {
            // An area as thin as an allowed line is one. A shape with corners has no one weight.
            let weight = if deco.path.is_some() { f64::INFINITY } else { deco.rect.width().min(deco.rect.height()) };
            if self.heavy(weight, || scale.get()) {
                parts.insert(Part::Rule);
            }
        }
        for table in &frame.tables {
            for cell in &table.cells {
                if cell.fill.as_ref().is_some_and(|(fill, _)| self.is(fill)) {
                    parts.insert(Part::CellFill);
                }
                if cell.graphic.as_ref().is_some_and(|g| self.colors_image(g)) {
                    parts.insert(Part::Image);
                }
                for inner in &cell.text.frames {
                    self.frame(&cell.text, inner, scale, depth + 1, parts);
                }
            }
            let mut strokes = table.strokes.iter().chain(table.cells.iter().flat_map(|c| &c.diagonals));
            if strokes.any(|s| self.cell_stroke(&s.stroke, scale)) {
                parts.insert(Part::CellStroke);
            }
        }
        for note in &frame.notes {
            for inner in &note.text.frames {
                self.frame(&note.text, inner, scale, depth + 1, parts);
            }
        }
    }

    fn cell_stroke(&self, s: &CellStroke, scale: &Scale) -> bool {
        let used = self.is(&s.color) || (self.is(&s.gap_color) && self.has_gaps(&s.kind));
        used && self.heavy(s.weight, || scale.get())
    }

    /// What a glyph set in `s` draws, with its ruby and kenten; `styles` are its story's. Ruby and
    /// kenten in the text's own colour are not named beside it.
    fn glyph(&self, s: &RunStyle, styles: &[RunStyle], scale: &Scale) -> Parts {
        let mut parts = Parts::new();
        let paints = |fill: &str, stroke: &str, weight: f64| self.is(fill) || (self.is(stroke) && self.heavy(weight, || scale.get()));
        if paints(&s.fill, &s.stroke, s.stroke_weight) {
            parts.insert(Part::Text);
        }
        if s.ruby.is_some()
            && let Some(ruby) = &s.ruby_spec
            && paints(&ruby.fill, &ruby.stroke, ruby.stroke_weight.unwrap_or(s.stroke_weight))
        {
            parts.insert(Part::Ruby);
        }
        if let Some(mark) = s.kenten_mark.as_ref().and_then(|mark| styles.get(mark.style as usize))
            && (&mark.fill, &mark.stroke) != (&s.fill, &s.stroke)
            && paints(&mark.fill, &mark.stroke, mark.stroke_weight)
        {
            parts.insert(Part::Kenten);
        }
        parts
    }

    /// Whether the underline or strikethrough of `s` is in it, in a colour of its own.
    fn bars(&self, s: &RunStyle, scale: &Scale) -> bool {
        let bars = [(s.underline, &s.underline_rule), (s.strikethrough, &s.strike_rule)];
        bars.into_iter().any(|(on, rule)| on && rule.color != s.fill && self.is(&rule.color) && self.heavy(rule.weight, || scale.get()))
    }
}
