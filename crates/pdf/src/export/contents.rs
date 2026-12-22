//! What an export will hold, found by the walk that draws it but without writing a file.

use std::collections::{HashMap, HashSet};

use designcraft_doc::{ItemId, StoryId, media_kind};
use designcraft_geom::convex;

use super::pipeline::{buttons_interactive, laid_out_sheets};
use super::walk::{Clip, Drawn, Walk, cell_graphics, drawn_graphic};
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
    /// It shows at least once where nothing makes a picture of it, unless the page is flattened to pictures.
    pub embedded: bool,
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

/// Composes stories once each for a walk: asking the cache checks every frame of a story again.
fn composer<'a>(doc: &'a Document, cache: &'a Cache) -> impl FnMut(StoryId, Option<usize>) -> Arc<designcraft_compose::ComposedStory> + 'a {
    let mut composed: HashMap<(StoryId, Option<usize>), Arc<designcraft_compose::ComposedStory>> = HashMap::new();
    move |story, page| composed.entry((story, page)).or_insert_with(|| cache.get(doc, story, page)).clone()
}

/// The images an export of `doc` with `opts` draws, in page order: one entry per image, place and
/// layer choice. An image is on a page when some of it shows there, inside the page's bleed, its frame and everything
/// else that clips it (a frame that is no rectangle clips by its box here). Video and sound without a poster aren't images.
/// Ends with [`PdfError::Cancelled`] once `stop` says so.
pub fn placed_images(doc: &Document, cache: &Cache, opts: &PdfOptions, stop: &dyn Fn() -> bool) -> Result<Vec<PlacedImage>> {
    let sheets = laid_out_sheets(doc, opts)?;
    let pages: Vec<usize> = opts.pages.clone().unwrap_or_else(|| (0..doc.page_count()).collect());
    let parents: HashMap<ItemId, usize> = doc.parents.iter().enumerate().flat_map(|(i, sp)| sp.items.iter().map(move |it| (it.id, i))).collect();
    let mut walk = Walk::new(doc, composer(doc, cache));
    let mut found = Found::default();
    for (i, sh) in sheets.iter().enumerate() {
        if stop() {
            return Err(PdfError::Cancelled);
        }
        // A sheet of one page shows that page.
        let own_page = if opts.spreads { None } else { pages.get(i).copied() };
        let place = |d: &Drawn, shown: Rect| {
            let top = d.inside.first().copied().unwrap_or(d.item.id);
            if d.page.is_some()
                && let Some(parent) = parents.get(&top)
            {
                return Place::Parent(*parent);
            }
            // On a sheet of several pages, the one its middle is on.
            Place::Page(own_page.unwrap_or_else(|| {
                let pi = doc.spreads.get(sh.spread).and_then(|sp| sp.page_at_x(shown.center().x)).unwrap_or(0);
                doc.first_page_of_spread(sh.spread).saturating_add(pi)
            }))
        };
        walk.sheet(sh.spread, sh.shown(), &mut |d| {
            if let Content::Graphic(g) = &d.item.content {
                let g = drawn_graphic(d.item, g, doc);
                let clips = d.clips.iter().copied().chain([(d.item.inner_bounds(), d.xf)]);
                if let Some(shown) = visible(&g, d.xf, clips, sh.shown()) {
                    let embedded = !d.transparent && !d.item.involves_transparency();
                    found.add(doc, &g, d.xf, place(&d, shown), d.item.has_pdf_layer_override(), embedded);
                }
            }
            let Some((_, text)) = d.text else { return };
            for (g, xf, clips) in cell_graphics(text, d.xf * doc.text_local(d.item)) {
                if let Some(shown) = visible(g, xf, d.clips.iter().copied().chain(clips), sh.shown()) {
                    found.add(doc, g, xf, place(&d, shown), false, !d.transparent);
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

/// The box (spread space) of the part of `g` that shows inside `clips` and its clipping path on a sheet with the bleed box
/// `bleed`. `None` when none does. `xf`: the space `g` is placed in → spread.
fn visible(g: &designcraft_doc::Graphic, xf: Affine, clips: impl Iterator<Item = Clip>, bleed: Rect) -> Option<Rect> {
    let placed = xf * g.xf;
    let mut shape = convex::outline(Rect::new(0.0, 0.0, g.size.0, g.size.1)).map(|p| placed * p).to_vec();
    let path = g.clip_region().map(|(region, _)| (region.bounding_box(), xf));
    for (to, space) in clips.chain(path).chain([(bleed, Affine::IDENTITY)]) {
        shape = convex::cut(&shape, to, space);
    }
    let first = *shape.first()?;
    convex::has_area(&shape).then(|| shape.iter().fold(Rect::from_points(first, first), |r, p| r.union_pt(*p)))
}

/// The images found so far, and where each is in them.
#[derive(Default)]
struct Found {
    images: Vec<PlacedImage>,
    index: HashMap<(AssetId, Place, bool), usize>,
}

impl Found {
    fn add(&mut self, doc: &Document, g: &designcraft_doc::Graphic, xf: Affine, place: Place, layers_chosen: bool, embedded: bool) {
        if doc.assets.get(&g.asset).is_none_or(|a| media_kind(&a.mime).is_some()) {
            return;
        }
        let [a, b, c, d, ..] = (xf * g.xf).as_coeffs();
        let size = (g.size.0 * a.hypot(b), g.size.1 * c.hypot(d));
        let at = *self.index.entry((g.asset, place, layers_chosen)).or_insert_with(|| {
            self.images.push(PlacedImage { asset: g.asset, place, size: (0.0, 0.0), layers_chosen, embedded: false });
            self.images.len().saturating_sub(1)
        });
        let Some(image) = self.images.get_mut(at) else { return };
        image.embedded |= embedded;
        if size.0.is_finite() && size.1.is_finite() {
            image.size = (image.size.0.max(size.0), image.size.1.max(size.1));
        }
    }
}

/// The spot inks an export of `doc` with `opts` writes as spot colours, for the colours of its
/// objects and text, by name: those the Ink Manager converts are left out, aliases count as the ink they print
/// on, and output in sRGB has none. Spot colours inside placed files aren't looked for.
pub fn spot_inks(doc: &Document, cache: &Cache, opts: &PdfOptions, stop: &dyn Fn() -> bool) -> Result<Vec<String>> {
    let sheets = laid_out_sheets(doc, opts)?;
    if crate::srgb_destination(&opts.output) && crate::rgb_output(opts) {
        return Ok(Vec::new());
    }
    let mut used: HashSet<String> = HashSet::new();
    let mut walk = Walk::new(doc, composer(doc, cache));
    for sh in &sheets {
        if stop() {
            return Err(PdfError::Cancelled);
        }
        walk.sheet(sh.spread, sh.shown(), &mut |d| {
            let mut add = |name: &str| {
                if !name.is_empty() && !used.contains(name) {
                    used.insert(name.to_owned());
                }
            };
            item_swatches(d.item, &mut add);
            if let Some((story, frame)) = d.text {
                text_swatches(story, frame, &mut add);
            }
        });
    }
    // A tint is of its base colour, a gradient of its stops'.
    let inks = crate::inks::ink_set(doc);
    let mut out = std::collections::BTreeSet::new();
    let mut seen: HashSet<String> = HashSet::new();
    let mut pending: Vec<String> = used.into_iter().collect();
    while let Some(name) = pending.pop() {
        if !seen.insert(name.clone()) {
            continue;
        }
        match doc.swatch(&name).map(|w| &w.value) {
            Some(SwatchValue::Tint { base, .. }) => pending.push(base.clone()),
            Some(SwatchValue::Gradient { gradient }) => pending.extend(gradient.stops.iter().filter_map(|s| s.swatch.clone())),
            Some(SwatchValue::Color { color_type: ColorType::Spot, .. }) => {
                let (ink, process) = crate::inks::spot_output(doc, &inks, &name);
                if !process {
                    out.insert(ink.to_owned());
                }
            }
            _ => {}
        }
    }
    Ok(out.into_iter().collect())
}

/// The swatches an item paints itself with, its text aside.
fn item_swatches(it: &Item, add: &mut impl FnMut(&str)) {
    if it.fill.tint > 0.0 {
        add(&it.fill.swatch);
    }
    if !it.stroke.is_none() {
        add(&it.stroke.swatch);
        add(&it.stroke.gap_swatch);
    }
    let e = &it.effects;
    let effects = [
        (e.drop_shadow.on, &e.drop_shadow.color),
        (e.inner_shadow.on, &e.inner_shadow.color),
        (e.outer_glow.on, &e.outer_glow.color),
        (e.inner_glow.on, &e.inner_glow.color),
        (e.satin.on, &e.satin.color),
        (e.bevel.on, &e.bevel.highlight),
        (e.bevel.on, &e.bevel.shadow),
    ];
    for (_, color) in effects.into_iter().filter(|(on, _)| *on) {
        add(color);
    }
    if let Content::Graphic(g) = &it.content {
        add(&g.fill.swatch);
    }
}

/// The swatches the text in `frame` of `story` is painted with, those of its rules and shading, and of its
/// tables and footnotes.
fn text_swatches(story: &designcraft_compose::ComposedStory, frame: &designcraft_compose::FrameText, add: &mut impl FnMut(&str)) {
    let mut pending = vec![(story, frame)];
    while let Some((story, frame)) = pending.pop() {
        let used: HashSet<u32> = frame.lines.iter().flat_map(|l| &l.glyphs).map(|g| g.style).collect();
        for style in used.into_iter().filter_map(|i| story.styles.get(usize::try_from(i).ok()?)) {
            add(&style.fill);
            if style.stroke_weight > 0.0 {
                add(&style.stroke);
            }
            if style.underline {
                add(&style.underline_rule.color);
            }
            if style.strikethrough {
                add(&style.strike_rule.color);
            }
        }
        for deco in frame.decos.iter().filter(|d| !d.nonprinting) {
            add(&deco.color);
        }
        for note in &frame.notes {
            pending.extend(note.text.frames.first().map(|f| (&*note.text, f)));
        }
        for table in &frame.tables {
            for s in &table.strokes {
                add(&s.stroke.color);
                add(&s.stroke.gap_color);
            }
            for cell in &table.cells {
                if let Some((fill, _)) = &cell.fill {
                    add(fill);
                }
                for s in &cell.diagonals {
                    add(&s.stroke.color);
                    add(&s.stroke.gap_color);
                }
                match &cell.graphic {
                    Some(g) => add(&g.fill.swatch),
                    None => pending.extend(cell.text.frames.first().map(|f| (&*cell.text, f))),
                }
            }
        }
    }
}

/// The bookmarks and links an export of `doc` with `opts` writes, whichever of them `opts` leaves out.
pub fn export_contents(doc: &Document, cache: &Cache, opts: &PdfOptions, stop: &dyn Fn() -> bool) -> Result<Contents> {
    let sheets = laid_out_sheets(doc, opts)?;
    let interactive = buttons_interactive(opts);
    let buttons = crate::links::Links::of(doc, cache, &sheets, false, stop)?;
    let button_links = (0..sheets.len())
        .map(|i| {
            let (plain, _) = buttons.annotations(i, interactive);
            plain.len()
        })
        .sum();
    Ok(Contents {
        bookmarks: crate::links::outline_count(doc, &sheets),
        hyperlinks: crate::links::Links::of(doc, cache, &sheets, true, stop)?.count(),
        button_links,
    })
}
