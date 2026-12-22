//! What an export will hold, found by the walk that draws it but without writing a file.

use std::collections::{HashMap, HashSet};

use designcraft_doc::{ItemId, StoryId, media_kind};

use super::pipeline::{buttons_interactive, sheets};
use super::walk::{Drawn, Walk, cell_graphics, drawn_graphic};
use super::*;

/// Where an image shows: a page of the document by its position (0-based), or a parent spread by
/// its index, for an image that pages show through their parent.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Place {
    Page(usize),
    Parent(usize),
}

/// A placed image (or placed PDF, SVG or EPS) an export draws.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlacedImage {
    pub asset: AssetId,
    pub place: Place,
    /// The size its whole graphic space is placed at, in points along its own axes: the largest,
    /// when it shows several times in one place.
    pub size: (f64, f64),
    /// The placement chooses the layers a placed PDF shows.
    pub layers_chosen: bool,
}

/// How many of the document's jumps an export with some options carries.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Contents {
    /// Entries of the outline, when bookmarks are exported.
    pub bookmarks: usize,
    /// Link annotations of hyperlinks and cross-references, when hyperlinks are exported.
    pub hyperlinks: usize,
    /// Link annotations of buttons, which don't depend on the hyperlinks option.
    pub button_links: usize,
}

/// The images an export of `doc` with `opts` draws, in page order: one entry per image, place and
/// layer choice. Video and sound without a poster aren't images. `opts.pages` are the pages of
/// the sheets; what is on none of them is left out.
pub fn placed_images(doc: &Document, cache: &Cache, opts: &PdfOptions) -> Result<Vec<PlacedImage>> {
    let sheets = sheets(doc, opts)?;
    let pages: Vec<usize> = opts.pages.clone().unwrap_or_else(|| (0..doc.page_count()).collect());
    let exported: HashSet<usize> = pages.iter().copied().collect();
    let parents: HashMap<ItemId, usize> = doc.parents.iter().enumerate().flat_map(|(i, sp)| sp.items.iter().map(move |it| (it.id, i))).collect();
    let mut composed: HashMap<(StoryId, Option<usize>), Arc<designcraft_compose::ComposedStory>> = HashMap::new();
    let mut walk = Walk::new(doc, |story, page| composed.entry((story, page)).or_insert_with(|| cache.get(doc, story, page)).clone());
    let mut found = Found::default();
    for (i, sh) in sheets.iter().enumerate() {
        let first = doc.first_page_of_spread(sh.spread);
        // A sheet of one page shows that page.
        let own_page = if opts.spreads { None } else { pages.get(i).copied() };
        let place = |d: &Drawn, center: f64| {
            let top = d.inside.first().copied().unwrap_or(d.item.id);
            if d.page.is_some()
                && let Some(parent) = parents.get(&top)
            {
                return Place::Parent(*parent);
            }
            // An image across two pages is on the one its middle is on, whichever sheet shows it.
            let middle = doc.spreads.get(sh.spread).and_then(|sp| sp.page_at_x(center)).map_or(first, |pi| first.saturating_add(pi));
            Place::Page(own_page.filter(|_| !exported.contains(&middle)).unwrap_or(middle))
        };
        walk.sheet(sh.spread, sh.bleed, &mut |d| {
            if let Content::Graphic(g) = &d.item.content {
                let g = drawn_graphic(d.item, g, doc);
                let center = d.xf.transform_rect_bbox(d.item.local_bounds()).center().x;
                found.add(doc, &g, d.xf, place(&d, center), d.item.has_pdf_layer_override());
            }
            let Some(text) = d.text else { return };
            for (g, xf, cell) in cell_graphics(text, d.xf * doc.text_local(d.item)) {
                let shown = cell.intersect(sh.bleed);
                if shown.width() > 0.0 && shown.height() > 0.0 {
                    found.add(doc, g, xf, place(&d, cell.center().x), false);
                }
            }
        });
    }
    let mut out = found.images;
    out.sort_by_key(|i| match i.place {
        Place::Page(p) => (0, p),
        Place::Parent(p) => (1, p),
    });
    Ok(out)
}

/// The images found so far, and where each is in them.
#[derive(Default)]
struct Found {
    images: Vec<PlacedImage>,
    index: HashMap<(AssetId, Place, bool), usize>,
}

impl Found {
    fn add(&mut self, doc: &Document, g: &designcraft_doc::Graphic, xf: Affine, place: Place, layers_chosen: bool) {
        if doc.assets.get(&g.asset).is_none_or(|a| media_kind(&a.mime).is_some()) {
            return;
        }
        let [a, b, c, d, ..] = (xf * g.xf).as_coeffs();
        let size = (g.size.0 * a.hypot(b), g.size.1 * c.hypot(d));
        let at = *self.index.entry((g.asset, place, layers_chosen)).or_insert_with(|| {
            self.images.push(PlacedImage { asset: g.asset, place, size: (0.0, 0.0), layers_chosen });
            self.images.len().saturating_sub(1)
        });
        if let Some(image) = self.images.get_mut(at)
            && size.0.is_finite()
            && size.1.is_finite()
        {
            image.size = (image.size.0.max(size.0), image.size.1.max(size.1));
        }
    }
}

/// The bookmarks and links an export of `doc` with `opts` writes, whichever of them `opts` leaves out.
pub fn export_contents(doc: &Document, cache: &Cache, opts: &PdfOptions) -> Result<Contents> {
    let sheets = sheets(doc, opts)?;
    let interactive = buttons_interactive(opts);
    let button_links = (0..sheets.len())
        .map(|i| {
            let (plain, on_text) = crate::links::annotations(doc, cache, &sheets, i, false, interactive);
            plain.len().saturating_add(on_text.len())
        })
        .sum();
    Ok(Contents {
        bookmarks: crate::links::outline_count(doc, &sheets),
        hyperlinks: crate::links::hyperlink_count(doc, cache, &sheets),
        button_links,
    })
}
