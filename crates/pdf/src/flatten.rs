//! Transparency flattening of exported pages: DesignCraft's settings turned into craft-prepress's
//! options, and craft-prepress's result turned into the regions a report lists. Outside PDF/X-1a
//! (`pdfx1a.rs`) every call to craft-prepress's flattener is in this file.

use std::collections::HashMap;

use craft_prepress::flatten::pdf::{ReadOptions, read_page};
use craft_prepress::flatten::raster::MAX_RASTER_PIXELS;
use craft_prepress::flatten::{ComplexReason, ComplexRegion, DisplayList, FlattenOptions, Flattened, GroupItem, Item, Paint, flatten};
use designcraft_doc::FlattenerSettings;
use designcraft_geom::kurbo::Shape as _;
use designcraft_geom::{Affine, BezPath, Rect};

/// What a flattened region is in the file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RegionKind {
    /// An opaque fill.
    Vector,
    /// An opaque picture.
    Raster,
}

impl RegionKind {
    pub fn id(self) -> &'static str {
        match self {
            Self::Vector => "vector",
            Self::Raster => "raster",
        }
    }
}

/// Why a region is a picture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RasterReason {
    /// A gradient reaches it.
    Gradient,
    /// A placed picture reaches it (a mesh or function shading in placed artwork too).
    Image,
    /// A soft mask reaches it.
    SoftMask,
    /// A picture of an object with soft effects reaches it.
    Effect,
    /// Its objects would be cut into more regions than the raster/vector balance allows.
    Balance,
    /// Its objects' outlines couldn't be cut.
    Degenerate,
    /// The picture fills the region's bounding rectangle (Clip Complex Regions is off).
    Unclipped,
}

impl RasterReason {
    pub fn id(self) -> &'static str {
        match self {
            Self::Gradient => "gradient",
            Self::Image => "image",
            Self::SoftMask => "softMask",
            Self::Effect => "effect",
            Self::Balance => "balance",
            Self::Degenerate => "degenerate",
            Self::Unclipped => "unclipped",
        }
    }
}

/// One region of a flattened page.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PageRegion {
    /// Its bounds in points from the top left corner of the PDF page.
    pub rect: Rect,
    pub kind: RegionKind,
    /// For a picture.
    pub reason: Option<RasterReason>,
    /// For a picture: its resolution, lowered from the settings' when it would be too large.
    pub ppi: Option<f64>,
    /// The picture's resolution was lowered to fit the largest picture the flattener makes.
    pub lowered: bool,
}

/// What flattening does to one page.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PageFlattening {
    /// The page has transparency. A page without any has no regions.
    pub transparent: bool,
    pub regions: Vec<PageRegion>,
}

fn options(settings: &FlattenerSettings) -> (ReadOptions, FlattenOptions) {
    (
        ReadOptions { raster_dpi: settings.gradient_ppi as f32, ..ReadOptions::default() },
        FlattenOptions { max_regions: settings.max_regions(), raster_dpi: settings.line_art_ppi as f32, ..FlattenOptions::default() },
    )
}

/// What flattening page `page` (from 0) of `pdf` with `settings` does, without making its
/// pictures. An error says why the page can't be read or cut.
pub fn analyze_page(pdf: &[u8], page: usize, settings: &FlattenerSettings) -> Result<PageFlattening, String> {
    let (read, cut) = options(settings);
    let (list, _) = read_page(pdf, page, &read).map_err(|e| e.to_string())?;
    let flat = flatten(&list, &cut).map_err(|e| e.to_string())?;
    Ok(page_flattening(&list, &flat, settings))
}

/// The regions of `flat`, made from `list`.
fn page_flattening(list: &DisplayList, flat: &Flattened, settings: &FlattenerSettings) -> PageFlattening {
    // A transparent item is always cut or rasterised, never kept.
    if flat.report.flattened == 0 {
        return PageFlattening::default();
    }
    let on_page = |r: Rect| {
        let r = r.intersect(list.page);
        (r.width() > 0.0 && r.height() > 0.0).then(|| r - list.page.origin().to_vec2())
    };
    let vector = region_fills(list, flat).into_iter().filter_map(on_page).map(|rect| PageRegion {
        rect,
        kind: RegionKind::Vector,
        reason: None,
        ppi: None,
        lowered: false,
    });
    let raster = flat.complex.iter().filter_map(|c| {
        let rect = on_page(c.path.bounding_box())?;
        let (reason, asked) = why_raster(list, c, settings);
        let ppi = fitting_ppi(rect, asked);
        Some(PageRegion { rect, kind: RegionKind::Raster, reason: Some(reason), ppi: Some(ppi), lowered: ppi < asked })
    });
    PageFlattening { transparent: true, regions: vector.chain(raster).collect() }
}

/// The highest resolution up to `ppi` at which a picture of `rect` fits the flattener's limit.
fn fitting_ppi(rect: Rect, ppi: f64) -> f64 {
    let pixels = rect.area() * (ppi / 72.0).powi(2);
    let most = MAX_RASTER_PIXELS as f64;
    if pixels <= most { ppi } else { ppi * (most / pixels).sqrt() }
}

/// Why region `c` is a picture, and the resolution the settings give it.
fn why_raster(list: &DisplayList, c: &ComplexRegion, settings: &FlattenerSettings) -> (RasterReason, f64) {
    let area = c.path.bounding_box();
    let mut found = Found::default();
    for item in c.items.iter().filter_map(|i| list.items.get(*i)) {
        look(item, area, &mut found);
    }
    let ppi = f64::from(if found.gradient { settings.gradient_ppi } else { settings.line_art_ppi });
    let reason = match c.whole {
        Some(ComplexReason::TooManyRegions(_)) => RasterReason::Balance,
        Some(_) => RasterReason::Degenerate,
        None if found.gradient => RasterReason::Gradient,
        None if found.image => RasterReason::Image,
        None => RasterReason::SoftMask,
    };
    (reason, ppi)
}

/// What without one flat colour paints in an area.
#[derive(Default)]
struct Found {
    gradient: bool,
    image: bool,
}

fn look(item: &Item, area: Rect, found: &mut Found) {
    if !bounds(item).is_some_and(|b| b.intersect(area).area() > 0.0) {
        return;
    }
    match item {
        Item::Fill(f) => found.gradient |= matches!(f.paint, Paint::Gradient { .. }),
        Item::Text(t) => found.gradient |= matches!(t.paint, Paint::Gradient { .. }),
        Item::Image(_) => found.image = true,
        Item::Group(g) => {
            for child in &g.children {
                look(child, area, found);
            }
        }
    }
}

/// The bounds of the region fills in `flat`: its items that aren't items of `list` it kept.
/// Fills that show one text are in one group.
fn region_fills(list: &DisplayList, flat: &Flattened) -> Vec<Rect> {
    let mut kept: HashMap<[u64; 4], Vec<&Item>> = HashMap::new();
    for item in &list.items {
        if let Some(b) = bounds(item) {
            kept.entry(key(b)).or_default().push(item);
        }
    }
    let mut out = Vec::new();
    for item in &flat.items {
        let Some(b) = bounds(item) else { continue };
        // Each item of the page is kept at most once.
        if let Some(same) = kept.get_mut(&key(b))
            && let Some(at) = same.iter().position(|k| paints_as(k, item))
        {
            same.swap_remove(at);
            continue;
        }
        match item {
            Item::Group(g) => out.extend(g.children.iter().filter_map(bounds)),
            _ => out.push(b),
        }
    }
    out
}

fn key(r: Rect) -> [u64; 4] {
    [r.x0, r.y0, r.x1, r.y1].map(f64::to_bits)
}

/// Whether `kept` is `item` as the flattener keeps it: the same, its groups no longer isolated or
/// knockout groups.
fn paints_as(item: &Item, kept: &Item) -> bool {
    match (item, kept) {
        (Item::Group(a), Item::Group(b)) => {
            // Compared field by field, so that no child is cloned.
            let GroupItem { opacity, blend, isolated: _, knockout: _, clip, clip_rule, mask, actual_text, children } = a;
            (opacity, blend, clip, clip_rule, mask, actual_text) == (&b.opacity, &b.blend, &b.clip, &b.clip_rule, &b.mask, &b.actual_text)
                && children.len() == b.children.len()
                && children.iter().zip(&b.children).all(|(a, b)| paints_as(a, b))
        }
        (a, b) => a == b,
    }
}

/// What `item` paints within, clips applied; `None` for nothing.
fn bounds(item: &Item) -> Option<Rect> {
    let path = |p: &BezPath| (!p.elements().is_empty()).then(|| p.bounding_box());
    match item {
        Item::Fill(f) => path(&f.path),
        Item::Text(t) => path(&t.outlines),
        Item::Image(im) => Some(unit_square(im.transform)),
        Item::Group(g) => {
            let inner = g.children.iter().filter_map(bounds).reduce(|a, b| a.union(b))?;
            match &g.clip {
                Some(clip) => Some(inner.intersect(path(clip)?)),
                None => Some(inner),
            }
        }
    }
}

fn unit_square(xf: Affine) -> Rect {
    xf.transform_rect_bbox(Rect::new(0.0, 0.0, 1.0, 1.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A one-page PDF of `size` points square with `content` and resources `res`.
    fn pdf(size: u32, res: &str, content: &str) -> Vec<u8> {
        let mut out = b"%PDF-1.7\n".to_vec();
        let mut at = Vec::new();
        for body in [
            "<</Type/Catalog/Pages 2 0 R>>".to_owned(),
            "<</Type/Pages/Kids[3 0 R]/Count 1>>".to_owned(),
            format!("<</Type/Page/Parent 2 0 R/MediaBox[0 0 {size} {size}]/Contents 4 0 R/Resources<<{res}>>>>"),
            format!("<</Length {}>>\nstream\n{content}\nendstream", content.len()),
        ] {
            at.push(out.len());
            out.extend_from_slice(format!("{} 0 obj\n{body}\nendobj\n", at.len()).as_bytes());
        }
        let xref = out.len();
        out.extend_from_slice(format!("xref\n0 {}\n0000000000 65535 f\r\n", at.len() + 1).as_bytes());
        for o in &at {
            out.extend_from_slice(format!("{o:010} 00000 n\r\n").as_bytes());
        }
        out.extend_from_slice(format!("trailer\n<</Size {}/Root 1 0 R>>\nstartxref\n{xref}\n%%EOF\n", at.len() + 1).as_bytes());
        out
    }

    const HALF: &str = "/ExtGState<</H<</ca 0.5>>>>";

    /// Two flat rectangles, the upper one at 50 %, are three fills; an opaque rectangle away from
    /// them is not a region. With a balance of 0 the pair is one picture.
    #[test]
    fn overlapping_flat_art_is_vector_pieces_until_the_balance_forbids_it() {
        let art = pdf(200, HALF, "1 0 0 0 k 150 150 20 20 re f 0 0 1 0 k 10 10 80 80 re f /H gs 1 0 0 0 k 50 50 80 80 re f");
        let r = analyze_page(&art, 0, &FlattenerSettings::default()).unwrap();
        assert_eq!(r.regions.len(), 3, "{r:?}");
        assert!(r.regions.iter().all(|r| r.kind == RegionKind::Vector && r.rect.x1 < 140.0), "{r:?}");
        let whole = FlattenerSettings { raster_vector_balance: 0, ..Default::default() };
        let r = analyze_page(&art, 0, &whole).unwrap();
        assert_eq!(r.regions.iter().map(|r| r.reason).collect::<Vec<_>>(), [Some(RasterReason::Balance)], "{r:?}");
        let clean = analyze_page(&pdf(200, "", "0 0 1 0 k 10 10 80 80 re f"), 0, &whole).unwrap();
        assert_eq!(clean, PageFlattening::default());
    }

    /// A gradient's region takes the gradient resolution, lowered when the picture is too large.
    #[test]
    fn a_gradient_region_takes_the_gradient_resolution_or_the_highest_that_fits() {
        let res = "/ExtGState<</H<</ca 0.5>>>>/Pattern<</P<</PatternType 2/Shading<</ShadingType 2/ColorSpace/DeviceCMYK/Coords[0 0 100 0]/Extend[true true]\
                   /Function<</FunctionType 2/Domain[0 1]/C0[0 0 0 0]/C1[1 0 0 0]/N 1>>>>>>>>";
        let settings = FlattenerSettings { line_art_ppi: 600, gradient_ppi: 100, ..Default::default() };
        let page = |size: u32| pdf(size, res, &format!("/H gs /Pattern cs /P scn 0 0 {size} {size} re f"));
        let r = analyze_page(&page(200), 0, &settings).unwrap();
        assert_eq!(r.regions.len(), 1, "{r:?}");
        assert_eq!((r.regions[0].reason, r.regions[0].ppi, r.regions[0].lowered), (Some(RasterReason::Gradient), Some(100.0), false));
        let r = analyze_page(&page(14_000), 0, &settings).unwrap();
        assert!(r.regions[0].lowered && r.regions[0].ppi.unwrap() < 100.0, "{r:?}");
    }
}
