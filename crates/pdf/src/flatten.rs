//! Transparency flattening of exported pages: DesignCraft's settings turned into craft-prepress's
//! options, and craft-prepress's result turned into the regions a report lists. Outside PDF/X-1a
//! (`pdfx1a.rs`) every call to craft-prepress's flattener is in this file.
//!
//! craft-prepress composites inks: what it flattens is CMYK and spot colour, RGB converted. So
//! only exports that blend in CMYK ([`crate::print_color`]) are flattened here.

use std::collections::{HashMap, HashSet, VecDeque};

use craft_pdf::write::backend::configure::PdfVersion;
use craft_prepress::flatten::pdf::{ReadOptions, read_page};
use craft_prepress::flatten::raster::MAX_RASTER_PIXELS;
use craft_prepress::flatten::write::WriteError;
use craft_prepress::flatten::{
    ComplexReason, ComplexRegion, DisplayList, FlattenDocumentError, FlattenDocumentOptions, FlattenOptions, FlattenTotals, Flattened, GroupItem,
    ImageSpace, Item, Paint, flatten, flatten_document,
};
use craft_prepress::{Fallback, InkColor, InkId};
use designcraft_doc::FlattenerSettings;
use designcraft_geom::kurbo::Shape as _;
use designcraft_geom::{Affine, BezPath, Rect};

use crate::PdfError;

mod replace;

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
    /// The export blends in RGB, where every transparent area is a picture.
    Rgb,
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
            Self::Rgb => "rgb",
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
    /// The resolution its pictures are asked for; `None` without a picture.
    pub(crate) asked_ppi: Option<f64>,
}

/// The printing condition RGB, Lab and ICC colours convert into on a page without an output intent:
/// CMYK profile `icc`, else Coated FOGRA39.
fn condition(icc: Option<&[u8]>) -> Fallback {
    icc.map_or_else(Fallback::default, |icc| Fallback::Profile(icc.into()))
}

fn cut_options(settings: &FlattenerSettings, ppi: f64) -> FlattenOptions {
    FlattenOptions { max_regions: settings.max_regions(), raster_dpi: ppi as f32, ..FlattenOptions::default() }
}

/// What flattening page `page` (from 0) of `pdf` with `settings` does, without making its
/// pictures. An error says why the page can't be read or cut.
pub fn analyze_page(pdf: &[u8], page: usize, settings: &FlattenerSettings) -> Result<PageFlattening, String> {
    // The colours don't change what is cut.
    analyze(pdf, page, settings, Fallback::default())
}

fn analyze(pdf: &[u8], page: usize, settings: &FlattenerSettings, fallback: Fallback) -> Result<PageFlattening, String> {
    let read = ReadOptions { raster_dpi: settings.gradient_ppi as f32, fallback, ..ReadOptions::default() };
    let (list, report) = read_page(pdf, page, &read).map_err(|e| e.to_string())?;
    let flat = flatten(&list, &cut_options(settings, f64::from(settings.line_art_ppi))).map_err(|e| e.to_string())?;
    let flattening = page_flattening(&list, &flat, settings);
    // The flattener leaves such a picture out.
    if flattening.transparent && report.unreadable_images > 0 {
        return Err("a picture on it can't be read".into());
    }
    Ok(flattening)
}

/// What the PDF/X-1a step does to page `page` of its print file: it cuts with craft-prepress's
/// defaults and makes every picture at `dpi`. A page it can't read fails there.
pub(crate) fn analyze_x1a(pdf: &[u8], page: usize, settings: Option<&FlattenerSettings>, dpi: f32) -> PageFlattening {
    if settings.is_none() {
        return PageFlattening::default();
    }
    analyze_page(pdf, page, &FlattenerSettings::from_ppi(f64::from(dpi))).unwrap_or_default()
}

/// How [`flatten_pages`] flattens an exported file.
pub(crate) struct Run<'a> {
    /// The version the file is written at.
    pub version: PdfVersion,
    /// The CMYK profile the file blends in, for pages without an output intent.
    pub cmyk_icc: Option<&'a [u8]>,
    /// Refuse a page that can't be flattened. Otherwise it keeps its transparency, with a warning.
    pub must: bool,
    /// The name of each page, for messages.
    pub labels: &'a [String],
    /// Asked before each page is read and before pages are flattened.
    pub should_cancel: &'a dyn Fn() -> bool,
}

/// `pdf` with its transparent pages flattened, page `i` with `settings[i]` (`None`: left as it
/// is), and what was done to each page. Pages without transparency, and everything that isn't page
/// contents, stay as they were written.
pub(crate) fn flatten_pages(
    pdf: Vec<u8>,
    settings: &[Option<FlattenerSettings>],
    run: &Run<'_>,
    warnings: &mut Vec<String>,
) -> crate::Result<(Vec<u8>, Vec<PageFlattening>)> {
    let label = |page: usize| run.labels.get(page).cloned().unwrap_or_else(|| page.saturating_add(1).to_string());
    let failed = |page: usize, why: String| PdfError::Unsupported(format!("page {} could not be flattened: {why}; nothing was written", label(page)));
    let keeps = |page: usize, why: &str| format!("page {} keeps its transparency, because it could not be flattened: {why}", label(page));
    let mut done = vec![PageFlattening::default(); settings.len()];
    // Neighbouring pages with the same options are flattened together and share their fonts.
    let mut jobs: VecDeque<(std::ops::Range<usize>, FlattenOptions, f32)> = VecDeque::new();
    for (page, s) in settings.iter().enumerate() {
        let Some(s) = s else { continue };
        if (run.should_cancel)() {
            return Err(PdfError::Cancelled);
        }
        let flattening = match analyze(&pdf, page, s, condition(run.cmyk_icc)) {
            Ok(f) => f,
            Err(why) if run.must => return Err(failed(page, why)),
            Err(why) => {
                warnings.push(keeps(page, &why));
                continue;
            }
        };
        if !flattening.transparent {
            continue;
        }
        let ppi = flattening.asked_ppi.unwrap_or(f64::from(s.line_art_ppi));
        let (cut, shading) = (cut_options(s, ppi), s.gradient_ppi as f32);
        match jobs.back_mut() {
            Some((pages, c, g)) if pages.end == page && *c == cut && *g == shading => pages.end = page.saturating_add(1),
            _ => jobs.push_back((page..page.saturating_add(1), cut, shading)),
        }
        if let Some(slot) = done.get_mut(page) {
            *slot = flattening;
        }
    }
    let mut sources = Vec::with_capacity(jobs.len());
    while let Some((pages, cut, shading)) = jobs.pop_front() {
        if (run.should_cancel)() {
            return Err(PdfError::Cancelled);
        }
        let opts = FlattenDocumentOptions {
            read: ReadOptions { raster_dpi: shading, fallback: condition(run.cmyk_icc), ..ReadOptions::default() },
            flatten: cut,
            pages: Some(pages.clone()),
            producer: "DesignCraft".into(),
            version: run.version,
            ..FlattenDocumentOptions::default()
        };
        let (file, report) = match flatten_document(&pdf, &opts) {
            Ok(done) => done,
            Err(e) => {
                let (page, why) = flatten_error(e);
                let page = match page {
                    Some(page) if !run.must && pages.contains(&page) => page,
                    Some(page) => return Err(failed(page, why)),
                    None => return Err(PdfError::Write(format!("the transparency flattener failed: {why}"))),
                };
                warnings.push(keeps(page, &why));
                if let Some(slot) = done.get_mut(page) {
                    *slot = PageFlattening::default();
                }
                // The other pages again, without it.
                let rest = [pages.start..page, page.saturating_add(1)..pages.end];
                jobs.extend(rest.into_iter().filter(|r| !r.is_empty()).map(|r| (r, cut, shading)));
                continue;
            }
        };
        warnings.extend(lost(&report.totals));
        sources.push(replace::Source { file, pages: pages.enumerate().map(|(from, page)| (page, from)).collect() });
    }
    if sources.is_empty() {
        return Ok((pdf, done));
    }
    let replaced =
        replace::replace_pages(pdf, sources).map_err(|e| PdfError::Write(format!("the flattened pages couldn't be put into the file: {e}")))?;
    let names = |pages: &[usize]| pages.iter().map(|p| label(*p)).collect::<Vec<_>>().join(", ");
    if !replaced.untagged.is_empty() {
        warnings.push(format!("transparency flattened: the text and graphics of page(s) {} are no longer tagged", names(&replaced.untagged)));
    }
    if !replaced.layered.is_empty() {
        let pages: Vec<String> = replaced.layered.iter().map(|p| label(*p)).collect();
        warnings.push(layers_flattened(&pages.iter().map(String::as_str).collect::<Vec<_>>()));
    }
    Ok((replaced.bytes, done))
}

/// The warning that the layers of `pages`, by name, no longer switch where transparency was flattened.
pub fn layers_flattened(pages: &[&str]) -> String {
    format!("transparency flattened: page(s) {} show their layers as they are when the file opens, and no longer switch with them", pages.join(", "))
}

/// The page (from 0) `e` is about, if it is about one, and what is wrong.
fn flatten_error(e: FlattenDocumentError) -> (Option<usize>, String) {
    match e {
        FlattenDocumentError::Write { page, source: WriteError::SpotInks { inks, max, unseparated } } => (
            Some(page),
            format!(
                "a region that becomes a picture paints {inks} spot inks, and at most {max} are separated (not {}); convert those inks to process in the Ink Manager",
                unseparated.join(", ")
            ),
        ),
        FlattenDocumentError::Read { page, source } => (Some(page), source.to_string()),
        FlattenDocumentError::Flatten { page, source } => (Some(page), source.to_string()),
        FlattenDocumentError::Write { page, source } => (Some(page), source.to_string()),
        e => (None, e.to_string()),
    }
}

/// What the flattener left out, as warnings.
fn lost(t: &FlattenTotals) -> Vec<String> {
    let mut out = Vec::new();
    if t.dropped_inks > 0 {
        out.push(format!(
            "transparency flattened: the document has more spot inks than can be separated: {} tint(s) in the inks past the limit were dropped and won't print",
            t.dropped_inks
        ));
    }
    if t.dropped_tilings > 0 {
        out.push(format!("transparency flattened: {} pattern fill(s) in placed artwork couldn't be drawn and were left out", t.dropped_tilings));
    }
    out
}

/// Whether anything in `pdf` is transparent. Groups that change nothing don't count; a file that
/// can't be read does.
pub fn has_transparency(pdf: &[u8]) -> bool {
    replace::open(pdf.to_vec()).map_or(true, |doc| replace::transparency(&doc).iter().any(|what| *what != replace::GROUP))
}

/// `pdf`, written with the PDF 1.4 settings, as a PDF 1.3 file: an error, naming what is left,
/// when anything in it is still transparent. `opaque`: the pages on which the flattener found
/// nothing transparent as they were written. Settings without effect left on those (on an empty
/// object, or an unused one of a placed file) are taken off.
pub fn to_pdf13(pdf: Vec<u8>, opaque: &[bool]) -> Result<Vec<u8>, String> {
    let mut doc = replace::open(pdf)?;
    replace::remove_leftovers(&mut doc, opaque)?;
    replace::remove_groups(&mut doc);
    let bytes = replace::save(&doc)?;
    let left = replace::transparency(&replace::open(bytes.clone())?);
    if !left.is_empty() {
        return Err(format!("the file still has {}", left.join(", ")));
    }
    crate::mark_pdf13(&bytes).ok_or_else(|| "its version couldn't be set".into())
}

/// The names of the spot inks page `page` (from 0) of `pdf` paints within `areas` (points from the
/// page's top left corner); none for a page that can't be read.
pub fn spots_within(pdf: &[u8], page: usize, areas: &[Rect]) -> Vec<String> {
    fn paint(p: &Paint, out: &mut HashSet<InkId>) {
        let mut color = |c: &InkColor| {
            if let InkColor::Tints(tints) = c {
                out.extend(tints.iter().filter(|(_, tint)| *tint > 0.0).map(|(id, _)| *id));
            }
        };
        match p {
            Paint::Solid(c) => color(c),
            Paint::Gradient { stops, .. } => stops.iter().for_each(|(_, c)| color(c)),
        }
    }
    fn walk(item: &Item, areas: &[Rect], out: &mut HashSet<InkId>) {
        if !bounds(item).is_some_and(|b| areas.iter().any(|a| a.intersect(b).area() > 0.0)) {
            return;
        }
        match item {
            Item::Fill(f) => paint(&f.paint, out),
            Item::Text(t) => paint(&t.paint, out),
            Item::Image(im) => {
                if let ImageSpace::Inks(inks) = &im.space {
                    out.extend(inks.iter().copied());
                }
            }
            Item::Group(g) => g.children.iter().for_each(|c| walk(c, areas, out)),
        }
    }
    let Ok((list, _)) = read_page(pdf, page, &ReadOptions::default()) else { return Vec::new() };
    let mut found = HashSet::new();
    for item in &list.items {
        walk(item, areas, &mut found);
    }
    found.into_iter().filter_map(|id| list.inks.get(id)).filter(|ink| ink.is_spot()).map(|ink| ink.name().to_string()).collect()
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
    let pictures: Vec<(Rect, RasterReason, bool)> = flat
        .complex
        .iter()
        .filter_map(|c| {
            let (reason, gradient) = why_raster(list, c);
            Some((on_page(c.path.bounding_box())?, reason, gradient))
        })
        .collect();
    // craft-prepress makes all pictures of a page at one resolution: with a gradient in one of
    // them, the gradient resolution.
    let asked = f64::from(if pictures.iter().any(|(_, _, gradient)| *gradient) { settings.gradient_ppi } else { settings.line_art_ppi });
    let raster = pictures.iter().map(|&(rect, reason, _)| {
        let ppi = fitting_ppi(rect, asked);
        PageRegion { rect, kind: RegionKind::Raster, reason: Some(reason), ppi: Some(ppi), lowered: ppi < asked }
    });
    PageFlattening { transparent: true, regions: vector.chain(raster).collect(), asked_ppi: (!pictures.is_empty()).then_some(asked) }
}

/// The highest resolution up to `ppi` at which a picture of `rect` fits the flattener's limit.
fn fitting_ppi(rect: Rect, ppi: f64) -> f64 {
    let pixels = rect.area() * (ppi / 72.0).powi(2);
    let most = MAX_RASTER_PIXELS as f64;
    if pixels <= most { ppi } else { ppi * (most / pixels).sqrt() }
}

/// Why region `c` is a picture, and whether a gradient reaches it.
fn why_raster(list: &DisplayList, c: &ComplexRegion) -> (RasterReason, bool) {
    let area = c.path.bounding_box();
    let mut found = Found::default();
    for item in c.items.iter().filter_map(|i| list.items.get(*i)) {
        look(item, area, &mut found);
    }
    let reason = match c.whole {
        Some(ComplexReason::TooManyRegions(_)) => RasterReason::Balance,
        Some(_) => RasterReason::Degenerate,
        None if found.gradient => RasterReason::Gradient,
        None if found.image => RasterReason::Image,
        None => RasterReason::SoftMask,
    };
    (reason, found.gradient)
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
