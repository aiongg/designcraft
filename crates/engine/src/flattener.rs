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
use std::collections::HashMap;

use designcraft_doc::{AssetId, Document, Item, SpreadRef};
use designcraft_geom::Rect;

pub use designcraft_pdf::{RasterReason, RegionKind};
pub use job::{FlattenJob, SpreadJob, job, override_id};
pub(crate) use presets::settings_object;
pub use presets::{FlattenSource, Resolved, STROKES_NOTE, STROKES_OPTION, builtin, choice, choices, default_choice, resolve, resolve_preset};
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

/// What `it` paints on the spread, moved by `dx` (a parent item shown on a page).
fn painted(it: &Item, dx: f64) -> Rect {
    let out = designcraft_render::effect_outset(it) + it.stroke.extent();
    it.bounds().inflate(out, out) + designcraft_geom::Vec2::new(dx, 0.0)
}

/// Whether the spread's export draws `it`.
fn prints(d: &Document, it: &Item) -> bool {
    designcraft_pdf::item_exported(it) && d.layer(it.layer).is_some_and(designcraft_pdf::layer_exported)
}
