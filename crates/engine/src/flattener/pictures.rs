//! Which areas of a spread become pictures in an export that blends in RGB, and which spreads have
//! anything to flatten at all ([`TransparentPages`]).

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};

use designcraft_compose::{Cache, FrameText};
use designcraft_doc::{AssetId, Document, Graphic, Item, ItemId, SpreadRef};
use designcraft_geom::Rect;
use designcraft_images::Alpha;
use designcraft_pdf::PdfOptions;

use super::prints;
use super::report::{any, drawn, holds_artwork, may_be_transparent, translucent, translucent_gradient};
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
    /// The whole spread is one picture of this area: all that its exported pages show.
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
    let Some(sheet) = areas.iter().copied().reduce(|a, b| a.union(b)) else { return Ok(nothing) };
    let whole = SpreadPlan { whole: Some(sheet), objects: Vec::new() };
    let art = TransparentArt::new(d);
    let first = d.first_page_of_spread(si);
    let mut parents = exported_pages(d, opts, si).into_iter().flat_map(|page| d.shown_parent_items(SpreadRef::Doc(si), page.saturating_sub(first)));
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

/// The pages of spread `si` (0-based, in the document) that an export with `opts` shows.
fn exported_pages(d: &Document, opts: &PdfOptions, si: usize) -> Vec<usize> {
    let first = d.first_page_of_spread(si);
    let on_spread = first..first.saturating_add(d.spreads.get(si).map_or(0, |sp| sp.pages.len()));
    on_spread.filter(|page| opts.spreads || opts.pages.as_ref().is_none_or(|pages| pages.contains(page))).collect()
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
    let pages = exported_pages(d, opts, si);
    let count = pages.len();
    let opts = PdfOptions {
        pages: Some(pages),
        bleed: opts.bleed,
        bleed_override: opts.bleed_override,
        slug: opts.slug,
        output: opts.output.clone(),
        compress: false,
        ..PdfOptions::default()
    };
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

/// How some artwork is exported, as far as that shows without writing the page.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Look {
    Opaque,
    /// Only the exported page shows it: vector artwork, an image with an alpha channel that is
    /// opaque throughout (the PDF writer can still give it a soft mask), a file that can't be read.
    /// A PDF without transparency too: it is placed as an isolated group, and what overprints in one
    /// (100% black does by default) has to be flattened.
    Unsure,
    Transparent,
}

/// Which objects draw something transparent by their own settings or in the artwork placed in them.
pub(super) struct TransparentArt<'a> {
    doc: &'a Document,
    assets: RefCell<HashMap<AssetId, Look>>,
}

impl<'a> TransparentArt<'a> {
    pub(super) fn new(doc: &'a Document) -> Self {
        Self { doc, assets: RefCell::default() }
    }

    /// Whether the flattener may cut `it` for what is in it, and not only for what is above it: for
    /// a transparency setting, artwork that isn't known to be opaque, objects or tables in its text,
    /// a gradient with a translucent stop, or Isolate Blending, as it cuts such a group when anything
    /// in it overprints. False only for an object it doesn't.
    pub(super) fn may_be_cut(&self, it: &Item) -> bool {
        let gradient = translucent_gradient(self.doc);
        let paints = |name: &str| self.doc.swatches.iter().any(|s| s.name == name && translucent(&s.value));
        it.involves_transparency()
            || any(it, &|x| {
                x.isolate
                    || x.graphic().is_some_and(|g| self.graphic(g) != Look::Opaque)
                    || x.text_frame().is_some_and(|t| gradient || self.doc.story(t.story).is_some_and(holds_artwork))
                    || (gradient && (paints(&x.fill.swatch) || paints(&x.stroke.swatch)))
            })
    }

    fn in_item(&self, it: &Item, depth: usize) -> bool {
        it.involves_transparency()
            || it.graphic().is_some_and(|g| self.asset(g.asset) == Look::Transparent)
            || (depth < MAX_ART_DEPTH && it.children().iter().any(|c| self.in_item(c, depth.saturating_add(1))))
    }

    fn asset(&self, id: AssetId) -> Look {
        if let Some(known) = self.assets.borrow().get(&id) {
            return *known;
        }
        let look = self.doc.assets.get(&id).map_or(Look::Opaque, |a| match a.data.load() {
            Err(_) => Look::Unsure,
            Ok(bytes) if designcraft_images::is_pdf(&bytes) => {
                if designcraft_pdf::has_transparency(&bytes) {
                    Look::Transparent
                } else {
                    Look::Unsure
                }
            }
            Ok(bytes) => match designcraft_images::alpha(&bytes) {
                Some(Alpha::Transparent) => Look::Transparent,
                // The white of a bitmap image is left out of the page.
                Some(Alpha::None) if !designcraft_images::is_bitmap(&bytes) => Look::Opaque,
                Some(Alpha::None | Alpha::Opaque) | None => Look::Unsure,
            },
        });
        self.assets.borrow_mut().insert(id, look);
        look
    }

    /// Placed artwork by its file and by how it is placed: a swatch colors an image through a mask.
    fn graphic(&self, g: &Graphic) -> Look {
        let plain = g.fill.is_none() && !g.transparency.any();
        self.asset(g.asset).max(if plain { Look::Opaque } else { Look::Unsure })
    }

    /// `it` with everything it shows, what composition places in its text included. Transparency in
    /// the text is [`Look::Unsure`] at most: the PDF writer leaves out some effects there. `seen`:
    /// the text frames looked into, each once.
    fn shown(&self, cache: &Cache, it: &Item, seen: &mut HashSet<ItemId>) -> Look {
        if self.in_item(it, 0) {
            return Look::Transparent;
        }
        let mut look = Look::Opaque;
        it.walk(&mut |x| {
            look = look.max(x.graphic().map_or(Look::Opaque, |g| self.graphic(g)));
            let Some(sid) = x.text_frame().map(|t| t.story) else { return };
            if self.doc.story(sid).is_some_and(holds_artwork) && seen.insert(x.id) {
                let composed = cache.get(self.doc, sid, None);
                for ft in composed.frames.iter().filter(|ft| ft.frame == x.id) {
                    look = look.max(self.in_text(cache, ft, 0, seen).min(Look::Unsure));
                }
            }
        });
        look
    }

    /// The objects anchored in what `ft` shows, and the graphic cells of its tables.
    fn in_text(&self, cache: &Cache, ft: &FrameText, depth: usize, seen: &mut HashSet<ItemId>) -> Look {
        if depth >= MAX_ART_DEPTH {
            return Look::Unsure;
        }
        let mut look = Look::Opaque;
        for o in ft.objects.iter().filter(|o| designcraft_pdf::item_exported(&o.object.item)) {
            look = look.max(self.shown(cache, &o.object.item, seen));
        }
        let cells = || ft.tables.iter().flat_map(|t| &t.cells);
        for g in cells().filter_map(|c| c.graphic.as_ref()) {
            look = look.max(self.graphic(g));
        }
        let notes = ft.notes.iter().flat_map(|n| &n.text.frames);
        for inner in notes.chain(cells().flat_map(|c| &c.text.frames)) {
            look = look.max(self.in_text(cache, inner, depth.saturating_add(1), seen));
        }
        look
    }
}

/// Which pages of one version of a document have something to flatten. Remembers what it has
/// worked out, as that decodes the placed images: a changed document needs a new one.
#[derive(Default)]
pub struct TransparentPages {
    assets: HashMap<AssetId, Look>,
    spreads: HashMap<usize, bool>,
}

impl TransparentPages {
    /// Whether an export of page `page` (from 0) of `d` can have something to flatten: whether its
    /// spread is transparent anywhere, bleed included, as what shows on a page depends on the
    /// export's bleed and marks, and pictures can cover the whole spread. Goes by what
    /// [`plan_spread`] goes by.
    pub fn has_transparency(&mut self, d: &Document, cache: &Cache, page: usize) -> bool {
        let Some((si, _)) = d.page_loc(page) else { return false };
        if let Some(known) = self.spreads.get(&si) {
            return *known;
        }
        let art = TransparentArt { doc: d, assets: RefCell::new(std::mem::take(&mut self.assets)) };
        let found = spread_is_transparent(d, cache, &art, si);
        self.assets = art.assets.into_inner();
        self.spreads.insert(si, found);
        found
    }
}

fn spread_is_transparent(d: &Document, cache: &Cache, art: &TransparentArt<'_>, si: usize) -> bool {
    let stack = drawn(d, si);
    if stack.iter().any(|s| art.in_item(s.item, 0)) {
        return true;
    }
    let mut seen = HashSet::new();
    if !translucent_gradient(d) && stack.iter().all(|s| art.shown(cache, s.item, &mut seen) == Look::Opaque) {
        return false;
    }
    // A spread that can't be written counts as transparent.
    transparent_without(d, cache, &PdfOptions { bleed: true, ..PdfOptions::default() }, si, &[]).unwrap_or(true)
}
