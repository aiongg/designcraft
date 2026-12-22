//! What in a document the reader of a job's settings should be told of before it is printed or exported: objects that
//! combine transparency with spot inks, around which a white box can print, and objects in `[Paper]`.

use std::collections::HashSet;
use std::sync::Arc;

use designcraft_color::swatch;
use designcraft_compose::Cache;
use designcraft_doc::{Document, Item, ItemId, Level, StrokeType, Transparency};
use designcraft_geom::Rect;

use super::common::rects_overlap;
use super::pipeline::{Sheet, drawn_children, item_exported, page_sheets};
use super::walk::{DrawnPart, visit_drawn};
use crate::{PdfOptions, Result, inks, rgb_output};

/// How deep nested groups are looked into, as deep as they are drawn.
const MAX_DEPTH: u32 = 64;

/// What [`output_guidance`] found.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct OutputGuidance {
    /// The objects that combine transparency with spot inks, each once, page by page and back to front.
    pub spot_objects: Vec<SpotObject>,
    /// Whether an object's fill, stroke or gap is `[Paper]` or a tint of it.
    pub paper: bool,
}

/// An object that combines transparency with spot inks.
#[derive(Clone, Debug, PartialEq)]
pub struct SpotObject {
    pub item: ItemId,
    /// The first exported page it shows on (0-based).
    pub page: usize,
    /// The spot inks that print there on plates of their own, by name.
    pub spots: Vec<String>,
    /// What makes it transparent, by the ids `object.effects` uses: `opacity`, `blend`, `dropShadow`, …
    pub effects: Vec<&'static str>,
}

/// Looks through the objects an export of `doc` with `opts` draws. An object counts when its opacity, blend mode or
/// effects, or those of its fill, stroke, text or graphic, apply to something in a spot ink. Not counted: inks that print
/// as process colour, which in an RGB file is every one but a placed PDF's own; varnishes; and a fill, stroke or gap that
/// overprints, which knocks nothing out.
pub fn output_guidance(doc: &Document, cache: &Cache, opts: &PdfOptions) -> Result<OutputGuidance> {
    let scoped = opts.scope.document(doc);
    let mut doc: &Document = &scoped;
    let converted;
    if rgb_output(opts) && !doc.inks.all_to_process {
        let mut copy = doc.clone();
        copy.inks.all_to_process = true;
        converted = copy;
        doc = &converted;
    }
    let spots = inks::any_spot_plate(doc);
    let mut out = OutputGuidance::default();
    let mut seen = HashSet::new();
    for sheet in page_sheets(doc, opts)? {
        visit_drawn(doc, &mut |story, page| cache.get(doc, story, page), &[(sheet.spread, sheet.shown())], &mut |drawn| {
            let DrawnPart::Item(it, xf, _) = drawn else { return };
            if !seen.insert(it.id) {
                return;
            }
            out.paper = out.paper || paints_paper(doc, it);
            if let Some((spots, effects)) = spots.then(|| combined(doc, cache, it)).flatten() {
                let page = shown_on(doc, &sheet, xf.transform_rect_bbox(it.local_bounds()));
                out.spot_objects.push(SpotObject { item: it.id, page, spots, effects });
            }
        });
    }
    Ok(out)
}

/// The page of `sheet` that an object with `bounds` (spread coordinates) shows on, the first one when it is beside them.
fn shown_on(doc: &Document, sheet: &Sheet, bounds: Rect) -> usize {
    let on = |page: &&usize| doc.page(**page).is_some_and(|page| rects_overlap(page.bounds(), bounds));
    sheet.pages.iter().find(on).or(sheet.pages.first()).copied().unwrap_or_default()
}

/// The spot inks under `it`'s transparency, and what makes it transparent.
fn combined(doc: &Document, cache: &Cache, it: &Item) -> Option<(Vec<String>, Vec<&'static str>)> {
    let (mut spots, mut effects) = (Vec::new(), Vec::new());
    let mut printed = None;
    for level in Level::ALL {
        let Some(own) = it.transparency(level).filter(Transparency::any) else { continue };
        let printed = printed.get_or_insert_with(|| knocking_out(doc, it, 0));
        let inks = inks::spot_names_in(doc, cache, printed, level).into_iter().filter(|name| !doc.is_varnish(name));
        let mut inked = false;
        for ink in inks {
            inked = true;
            if !spots.contains(&ink) {
                spots.push(ink);
            }
        }
        for effect in kinds(&own).filter(|_| inked) {
            if !effects.contains(&effect) {
                effects.push(effect);
            }
        }
    }
    (!spots.is_empty()).then_some((spots, effects))
}

/// `it` with only the descendants that are drawn, and in `[Black]` where it overprints.
fn knocking_out(doc: &Document, it: &Item, depth: u32) -> Item {
    let mut out = it.clone();
    if depth > MAX_DEPTH {
        return out;
    }
    for (overprints, name) in [
        (out.fill.overprint, &mut out.fill.swatch),
        (out.stroke.overprint, &mut out.stroke.swatch),
        (out.stroke.gap_overprint, &mut out.stroke.gap_swatch),
    ] {
        if doc.set_to_overprint(name, overprints) && name.as_str() != swatch::NONE {
            *name = swatch::BLACK.into();
        }
    }
    if let Some(children) = out.children_mut() {
        *children = drawn_children(it).filter(|child| item_exported(child)).map(|child| Arc::new(knocking_out(doc, child, depth + 1))).collect();
    }
    out
}

/// What makes `t` transparent.
fn kinds(t: &Transparency) -> impl Iterator<Item = &'static str> {
    let e = &t.effects;
    [
        (t.opacity < 1.0, "opacity"),
        (t.blend != Default::default(), "blend"),
        (e.drop_shadow.on, "dropShadow"),
        (e.inner_shadow.on, "innerShadow"),
        (e.outer_glow.on, "outerGlow"),
        (e.inner_glow.on, "innerGlow"),
        (e.bevel.on, "bevel"),
        (e.satin.on, "satin"),
        (e.feather > 0.0, "feather"),
        (e.directional_feather.on, "directionalFeather"),
        (e.gradient_feather.on, "gradientFeather"),
    ]
    .into_iter()
    .filter_map(|(on, kind)| on.then_some(kind))
}

/// Whether `it`'s fill, stroke or the gap of its stroke is `[Paper]`.
fn paints_paper(doc: &Document, it: &Item) -> bool {
    let paper = |name: &str| swatch::is_paper(&doc.swatches, name);
    let stroke = &it.stroke;
    let gaps = || !matches!(doc.stroke_kind(&stroke.kind), StrokeType::Solid);
    paper(&it.fill.swatch) || (!stroke.is_none() && (paper(&stroke.swatch) || (paper(&stroke.gap_swatch) && gaps())))
}
