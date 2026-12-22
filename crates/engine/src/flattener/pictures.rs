//! Which areas of a spread become pictures in an export that blends in RGB.

use std::cell::RefCell;
use std::collections::HashMap;

use designcraft_compose::Cache;
use designcraft_doc::{AssetId, Document, Item, ItemId, SpreadRef};
use designcraft_geom::Rect;
use designcraft_pdf::PdfOptions;

use super::prints;
use super::report::{drawn, may_be_transparent};
use crate::Result;

/// The largest picture, in pixels, the RGB flattener renders; a larger area is at a lower
/// resolution.
const MAX_REGION_PIXELS: f64 = 80_000_000.0;

/// The highest resolution up to `ppi` at which a picture of `area` can be rendered.
pub(crate) fn fitting_ppi(area: Rect, ppi: f64) -> f64 {
    let k = ppi / 72.0;
    let (w, h) = (area.width().max(1.0) * k, area.height().max(1.0) * k);
    let side = f64::from(designcraft_render::MAX_SIDE);
    let fit = (MAX_REGION_PIXELS / (w * h)).sqrt().min(side / w).min(side / h);
    // A little less, as sizes are rounded up to whole pixels.
    if fit >= 1.0 { ppi } else { ppi * fit * 0.99 }
}

/// What becomes a picture on one spread.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct SpreadPlan {
    /// The whole spread, bleed included, is one picture of this area.
    pub whole: Option<Rect>,
    /// Otherwise the objects that become pictures, bottom to top in the spread's items, and what
    /// each paints (spread coordinates).
    pub objects: Vec<(ItemId, Rect)>,
}

/// What becomes a picture when spread `si` is exported with `opts`, which blend in RGB: each
/// object that is transparent itself or in the artwork placed in it. The whole spread does when a
/// parent item on it is transparent, or when anything else still is (an object anchored in text,
/// artwork placed as SVG or EPS), as the exported pages without the picked objects show.
pub(crate) fn plan_spread(d: &Document, cache: &Cache, opts: &PdfOptions, si: usize) -> Result<SpreadPlan> {
    let nothing = SpreadPlan::default();
    let Some(sp) = d.spreads.get(si) else { return Ok(nothing) };
    let areas: Vec<Rect> = designcraft_pdf::sheet_areas(d, opts).into_iter().filter(|(s, _)| *s == si).map(|(_, area)| area).collect();
    let shown = |r: Rect| areas.iter().any(|a| a.intersect(r).area() > 0.0);
    let stack = drawn(d, si);
    if !stack.iter().any(|s| may_be_transparent(d, s.item)) {
        return Ok(nothing);
    }
    let bleed = d.settings.bleed.iter().copied().filter(|b| b.is_finite()).fold(0.0, f64::max);
    let whole = SpreadPlan { whole: Some(sp.bounds().inflate(bleed, bleed)), objects: Vec::new() };
    let art = TransparentArt::new(d);
    let mut parents = (0..sp.pages.len()).flat_map(|pi| d.shown_parent_items(SpreadRef::Doc(si), pi));
    if parents.any(|s| prints(d, s.item) && art.in_item(s.item, 0)) {
        return Ok(whole);
    }
    let mut objects = Vec::new();
    for it in sp.items.iter().filter(|it| prints(d, it) && art.in_item(it, 0)) {
        let reach = crate::cmd::effects_reach(it);
        if !shown(reach) {
            continue;
        }
        // An anchored object can lie outside its frame, where the frame's picture doesn't reach.
        if holds_anchored(d, it, 0) {
            return Ok(whole);
        }
        objects.push((it.id, reach));
    }
    Ok(if transparent_without(d, cache, opts, si, &objects)? { whole } else { SpreadPlan { whole: None, objects } })
}

/// Whether the exported pages of spread `si` are still transparent without `objects`. A page that
/// can't be read counts as transparent.
fn transparent_without(d: &Document, cache: &Cache, opts: &PdfOptions, si: usize, objects: &[(ItemId, Rect)]) -> Result<bool> {
    let mut rest = d.clone();
    if let Some(sp) = rest.spreads.get_mut(si) {
        for it in std::sync::Arc::make_mut(sp).items.iter_mut().filter(|it| objects.iter().any(|(id, _)| *id == it.id)) {
            std::sync::Arc::make_mut(it).nonprinting = true;
        }
    }
    if !drawn(&rest, si).iter().any(|s| may_be_transparent(&rest, s.item)) {
        return Ok(false);
    }
    let first = d.first_page_of_spread(si);
    let on_spread = first..first.saturating_add(d.spreads.get(si).map_or(0, |sp| sp.pages.len()));
    let exported = |page: &usize| opts.spreads || opts.pages.as_ref().is_none_or(|pages| pages.contains(page));
    let pages: Vec<usize> = on_spread.filter(exported).collect();
    let count = pages.len();
    let opts = PdfOptions { pages: Some(pages), bleed: opts.bleed, output: opts.output.clone(), compress: false, ..PdfOptions::default() };
    let pdf = crate::cmd::pdf_to_analyze(&rest, cache, &opts, si)?;
    let settings = designcraft_doc::FlattenerSettings::default();
    Ok((0..count).any(|page| designcraft_pdf::analyze_page(&pdf, page, &settings).map_or(true, |p| p.transparent)))
}

/// Groups followed into one another.
const MAX_ART_DEPTH: usize = 64;

/// Whether a text frame in `it` has objects anchored in its story.
fn holds_anchored(d: &Document, it: &Item, depth: usize) -> bool {
    it.text_frame().and_then(|t| d.story(t.story)).is_some_and(|st| !st.objects.is_empty())
        || (depth < MAX_ART_DEPTH && it.children().iter().any(|c| holds_anchored(d, c, depth.saturating_add(1))))
}

/// Which objects draw something transparent by their own settings or in the artwork placed in them.
struct TransparentArt<'a> {
    doc: &'a Document,
    assets: RefCell<HashMap<AssetId, bool>>,
}

impl<'a> TransparentArt<'a> {
    fn new(doc: &'a Document) -> Self {
        Self { doc, assets: RefCell::default() }
    }

    fn in_item(&self, it: &Item, depth: usize) -> bool {
        it.involves_transparency()
            || it.graphic().is_some_and(|g| self.in_asset(g.asset))
            || (depth < MAX_ART_DEPTH && it.children().iter().any(|c| self.in_item(c, depth.saturating_add(1))))
    }

    fn in_asset(&self, id: AssetId) -> bool {
        if let Some(known) = self.assets.borrow().get(&id) {
            return *known;
        }
        let transparent = self.doc.assets.get(&id).and_then(|a| a.data.load().ok()).is_some_and(|bytes| {
            if designcraft_images::is_pdf(&bytes) {
                return designcraft_pdf::has_transparency(&bytes);
            }
            !designcraft_images::too_large_to_decode(&bytes)
                && designcraft_images::decode_rgba(&bytes).is_some_and(|img| img.as_raw().as_chunks::<4>().0.iter().any(|p| p[3] < 255))
        });
        self.assets.borrow_mut().insert(id, transparent);
        transparent
    }
}
