//! The transparency flattener: its presets, what it does to a document and how that is reported.
//!
//! The transparency blend space of an export decides how it is flattened. CMYK print output
//! ([`designcraft_pdf::print_color`]) is flattened in its inks by the PDF writer
//! ([`designcraft_pdf::PdfOptions::flatten`]). Exports that blend in RGB get pictures of their
//! transparent areas from the renderer (`cmd::export::flatten`), which follows [`plan_spread`].

mod job;
mod opaque;
mod presets;
mod preview;
mod report;

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};

use designcraft_doc::{AssetId, Document, Item, ItemId, SpreadRef};
use designcraft_geom::Rect;

pub use designcraft_pdf::{RasterReason, RegionKind};
pub use job::{FlattenJob, SpreadJob, job, override_id};
pub(crate) use presets::settings_object;
pub use presets::{
    FlattenSource, PRESETS, Resolved, STROKES_NOTE, STROKES_OPTION, builtin, choice, choices, default_choice, preset_ppi, resolve, resolve_preset,
};
pub use preview::{PreviewedSpread, preview, transparent_objects};
pub use report::{AffectedItem, FlatRegion, FlattenReason, FlattenerReport, SpreadFlattening, report_for_export, report_spread};
pub(crate) use report::{ink_flattening, rgb_regions};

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

/// What the RGB flattener does to one document spread.
#[derive(Clone, Debug, Default)]
pub struct SpreadPlan {
    /// Parent items showing on the spread involve transparency: it becomes one image.
    pub whole: bool,
    /// Otherwise, bottom to top: the index in the spread's items of each object involving
    /// transparency that becomes an image, and the area of the image (spread coordinates).
    pub regions: Vec<(usize, Rect)>,
}

/// Everything `it` paints, its stroke and effects included, with a point to spare.
pub(crate) fn region_reach(it: &Item) -> Rect {
    let out = designcraft_render::effect_outset(it) + it.stroke.extent() + 1.0;
    it.bounds().inflate(out, out)
}

/// What the RGB flattener does to document spread `si`.
pub fn plan_spread(d: &Document, si: usize) -> SpreadPlan {
    let Some(sp) = d.spreads.get(si) else { return SpreadPlan::default() };
    let art = TransparentArt::new(d);
    let parents = (0..sp.pages.len()).any(|pi| d.shown_parent_items(SpreadRef::Doc(si), pi).iter().any(|s| prints(d, s.item) && art.in_item(s.item)));
    if parents {
        // With no layer that prints, the flattener leaves the spread alone (export writes empty pages).
        return SpreadPlan { whole: d.layers.iter().any(designcraft_pdf::layer_exported), regions: Vec::new() };
    }
    let regions = sp.items.iter().enumerate().filter(|(_, it)| !it.hidden && art.in_item(it)).map(|(idx, it)| (idx, region_reach(it))).collect();
    SpreadPlan { whole: false, regions }
}

/// Which objects draw something transparent: by their own settings, or in the artwork placed in
/// them, in the objects anchored in their text and in their tables.
struct TransparentArt<'a> {
    doc: &'a Document,
    assets: RefCell<HashMap<AssetId, bool>>,
}

/// Groups, stories and tables followed into one another.
const MAX_ART_DEPTH: usize = 64;

impl<'a> TransparentArt<'a> {
    fn new(doc: &'a Document) -> Self {
        Self { doc, assets: RefCell::default() }
    }

    fn in_item(&self, it: &Item) -> bool {
        self.item(it, 0)
    }

    fn item(&self, it: &Item, depth: usize) -> bool {
        let deeper = depth.saturating_add(1);
        it.involves_transparency()
            || it.graphic().is_some_and(|g| self.graphic(g))
            || (depth < MAX_ART_DEPTH
                && (it.children().iter().any(|c| self.item(c, deeper))
                    || it.text_frame().and_then(|t| self.doc.story(t.story)).is_some_and(|st| self.story(st, deeper))))
    }

    fn story(&self, st: &designcraft_doc::Story, depth: usize) -> bool {
        let deeper = depth.saturating_add(1);
        depth < MAX_ART_DEPTH
            && (st.objects.iter().any(|o| self.item(&o.item, deeper))
                || st
                    .tables
                    .values()
                    .flat_map(|t| &t.cells)
                    .any(|c| c.graphic.as_ref().is_some_and(|g| g.transparency.any() || self.graphic(g)) || self.story(&c.text, deeper)))
    }

    fn graphic(&self, g: &designcraft_doc::Graphic) -> bool {
        if let Some(known) = self.assets.borrow().get(&g.asset) {
            return *known;
        }
        let transparent = self.doc.assets.get(&g.asset).and_then(|a| a.data.load().ok()).is_some_and(|bytes| {
            if designcraft_images::is_pdf(&bytes) {
                return designcraft_pdf::has_transparency(&bytes);
            }
            !designcraft_images::too_large_to_decode(&bytes)
                && designcraft_images::decode_rgba(&bytes).is_some_and(|img| img.as_raw().as_chunks::<4>().0.iter().any(|p| p[3] < 255))
        });
        self.assets.borrow_mut().insert(g.asset, transparent);
        transparent
    }
}

/// Window › Output › Flattener Preview for one document spread. Rectangles are in spread
/// coordinates; parent items are where the spread's pages show them.
#[derive(Clone, Debug, Default)]
pub struct SpreadPreview {
    /// Every page of the spread is rasterised, for the parent items that show on it.
    pub whole: bool,
    /// The areas export rasterises (each page's bounds when `whole`). An object on a layer that
    /// doesn't print is left out: export's image of it doesn't print either.
    pub regions: Vec<Rect>,
    /// The objects that involve transparency and what each paints.
    pub transparent: Vec<(ItemId, Rect)>,
    /// The objects export draws into the rasterised areas (wholly or in part) and what each
    /// paints: the objects involving transparency and those under them.
    pub affected: Vec<(ItemId, Rect)>,
}

impl SpreadPreview {
    /// Nothing on the spread is rasterised.
    pub fn is_empty(&self) -> bool {
        self.regions.is_empty()
    }

    /// How many different objects are affected (a parent item shown on two pages counts once).
    pub fn affected_objects(&self) -> usize {
        self.affected.iter().map(|(id, _)| *id).collect::<HashSet<_>>().len()
    }
}

/// What `it` paints on the spread, moved by `dx` (a parent item shown on a page).
fn painted(it: &Item, dx: f64) -> Rect {
    let out = designcraft_render::effect_outset(it) + it.stroke.extent();
    it.bounds().inflate(out, out) + designcraft_geom::Vec2::new(dx, 0.0)
}

/// Whether the spread's export draws `it`.
fn prints(d: &Document, it: &Item) -> bool {
    designcraft_pdf::item_exported(it) && d.layer(it.layer).is_some_and(designcraft_pdf::layer_exported)
}

/// The RGB flattener's work on document spread `si`, as Flattener Preview highlights it.
pub fn preview_spread(d: &Document, si: usize, _ppi: f64) -> SpreadPreview {
    let Some(sp) = d.spreads.get(si) else { return SpreadPreview::default() };
    let sr = SpreadRef::Doc(si);
    // The parent items each page shows, with their offset onto the spread.
    let shown: Vec<(&Item, f64)> = (0..sp.pages.len()).flat_map(|pi| d.shown_parent_items(sr, pi)).map(|s| (s.item, s.dx)).collect();
    let transparent: Vec<(ItemId, Rect)> = shown
        .iter()
        .filter(|(it, _)| !it.hidden && it.involves_transparency())
        .map(|(it, dx)| (it.id, painted(it, *dx)))
        .chain(sp.items.iter().filter(|it| !it.hidden && it.involves_transparency()).map(|it| (it.id, painted(it, 0.0))))
        .collect();
    let plan = plan_spread(d, si);
    let mut seen = HashSet::new();
    let mut affected = Vec::new();
    let mut add = |it: &Item, dx: f64| {
        if seen.insert((it.id, dx.to_bits())) {
            affected.push((it.id, painted(it, dx)));
        }
    };
    let regions = if plan.whole {
        for (it, dx) in shown.iter().filter(|(it, _)| prints(d, it)) {
            add(it, *dx);
        }
        for it in sp.items.iter().filter(|it| prints(d, it)) {
            add(it, 0.0);
        }
        sp.pages.iter().map(|pg| pg.bounds()).collect()
    } else {
        // An image on a layer that doesn't print leaves the PDF as it was.
        let regions: Vec<(usize, Rect)> =
            plan.regions.into_iter().filter(|(idx, _)| d.layer(sp.items[*idx].layer).is_some_and(designcraft_pdf::layer_exported)).collect();
        for (idx, reach) in &regions {
            let under = |r: Rect| r.intersect(*reach).area() > 0.0;
            for (it, dx) in shown.iter().filter(|(it, dx)| prints(d, it) && under(painted(it, *dx))) {
                add(it, *dx);
            }
            for it in sp.items.iter().take(idx + 1).filter(|it| prints(d, it) && under(painted(it, 0.0))) {
                add(it, 0.0);
            }
        }
        regions.into_iter().map(|(_, r)| r).collect()
    };
    SpreadPreview { whole: plan.whole, regions, transparent, affected }
}
