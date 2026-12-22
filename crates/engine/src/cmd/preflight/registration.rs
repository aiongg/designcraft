//! [Registration] on objects of the page. It prints at full strength on every plate, which is
//! meant for printer's marks.

use std::collections::{BTreeMap, HashSet};

use designcraft_color::SwatchValue;
use designcraft_compose::Cache;
use designcraft_doc::{ANCHOR_MARK, CharProps, Document, INDEX_MARK, Item, ItemId, OBJECT_MARK, StrokeType, TABLE_ANCHOR, is_break_char};
use designcraft_geom::Affine;

use super::{Issue, overset_location, page_of, rules, white_overprint};
use crate::preflight_profile::{PreflightProfile, Rule};

const KIND: &str = "registrationUsed";
/// Swatch tints that refer to tints, followed before giving up (as `swatch::resolve` does).
const MAX_TINT_DEPTH: usize = 8;

/// The rule, when it is on, with what the walk over the text found.
pub(super) struct Registration {
    /// The names of the swatches that are [Registration] or a tint of it.
    swatches: HashSet<String>,
    /// Strokes up to this weight are fine: marks drawn by hand.
    strokes_up_to: f64,
    /// The frames with text in it; `None` for text in a note, a cell or an unplaced story, which
    /// has no frame of its own.
    pub(super) text: HashSet<Option<ItemId>>,
}

impl Registration {
    pub(super) fn new(d: &Document, profile: &PreflightProfile) -> Option<Self> {
        if !profile.on(Rule::Registration) {
            return None;
        }
        let is = |name: &str| {
            let mut name = name;
            for _ in 0..=MAX_TINT_DEPTH {
                match d.swatches.iter().find(|s| s.name == name).map(|s| &s.value) {
                    Some(SwatchValue::Registration) => return true,
                    Some(SwatchValue::Tint { base, .. }) => name = base,
                    _ => return false,
                }
            }
            false
        };
        let swatches = d.swatches.iter().filter(|s| is(&s.name)).map(|s| s.name.clone()).collect();
        Some(Registration { swatches, strokes_up_to: profile.number(Rule::Registration, "strokeAllowedUpTo"), text: HashSet::new() })
    }

    fn is(&self, swatch: &str) -> bool {
        self.swatches.contains(swatch)
    }

    /// Whether `text`, set with `props`, prints in it.
    pub(super) fn colors(&self, props: &CharProps, text: &str) -> bool {
        let used = self.is(&props.fill) || (self.is(&props.stroke) && props.stroke_weight > self.strokes_up_to);
        let draws = |c: char| !c.is_whitespace() && !is_break_char(c) && ![TABLE_ANCHOR, OBJECT_MARK, INDEX_MARK, ANCHOR_MARK].contains(&c);
        used && text.chars().any(draws)
    }

    /// What of `it` is in it; `xf` takes the item's coordinates to the spread's.
    fn parts(&self, d: &Document, it: &Item, xf: Affine) -> Vec<&'static str> {
        let mut parts = Vec::new();
        if self.is(&it.fill.swatch) {
            parts.push("fill");
        }
        let stroke = &it.stroke;
        // Under uneven scaling, its thickest lines count.
        if stroke.weight > 0.0 && stroke.weight * rules::scales(xf).1 > self.strokes_up_to {
            if self.is(&stroke.swatch) {
                parts.push("stroke");
            }
            // The gap colour shows between dashes, dots and stripes only.
            if self.is(&stroke.gap_swatch) && !matches!(d.stroke_kind(&stroke.kind), StrokeType::Solid) {
                parts.push("stroke gap");
            }
        }
        if self.text.contains(&Some(it.id)) {
            parts.push("text colour");
        }
        parts
    }

    /// One issue for each object that uses it. An object of a parent page has no page.
    pub(super) fn report(&self, d: &Document, cache: &Cache, out: &mut Vec<Issue>) {
        if self.swatches.is_empty() {
            return;
        }
        super::walk_items(d, &mut |at, it, parent| {
            let parts = self.parts(d, it, parent * it.xf);
            if !parts.is_empty() {
                out.push(issue(&parts, it.id, page_of(d, at, it, parent)));
            }
        });
        // Objects anchored in text, on the page of the frame that shows them.
        let mut anchored = BTreeMap::new();
        for (_, it) in d.anchored_items() {
            let parts = self.parts(d, it, it.xf);
            if !parts.is_empty() {
                anchored.insert(it.id.0, parts);
            }
        }
        for (id, parts) in anchored {
            // None: the text around it is overset.
            if let Some((_, page, _)) = overset_location(d, cache, ItemId(id)) {
                out.push(issue(&parts, ItemId(id), page));
            }
        }
        if self.text.contains(&None) {
            let message = "[Registration] is used as the colour of text in a table, a note or an unplaced story; it prints on every plate";
            out.push(Issue::new(Rule::Registration, KIND, message.into(), None, None));
        }
    }
}

fn issue(parts: &[&str], item: ItemId, page: Option<usize>) -> Issue {
    let message = format!("[Registration] is used as the {} of this object; it prints on every plate", white_overprint::list(parts));
    Issue::new(Rule::Registration, KIND, message, Some(item), page)
}
