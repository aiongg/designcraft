//! Transparency flattening of exported pages: DesignCraft's settings turned into craft-prepress's
//! options, and craft-prepress's result turned into the regions a report lists. Outside PDF/X-1a
//! (`pdfx1a.rs`) every call to craft-prepress's flattener is in this file.
//!
//! craft-prepress composites inks: what it flattens is CMYK and spot colour, RGB converted. So
//! only exports that blend in CMYK ([`crate::print_color`]) are flattened here.

use std::collections::{BTreeMap, HashSet};

use craft_pdf::write::backend::configure::PdfVersion;
use craft_prepress::flatten::pdf::{ReadOptions, read_page};
use craft_prepress::flatten::write::{WriteError, max_colorants};
use craft_prepress::flatten::{
    ComplexReason, FlattenDocumentError, FlattenDocumentReport, FlattenOptions, FlattenPagesOptions, FlattenSettings, FlattenTotals, ImageSpace,
    Item, OverLimit, PageRegions, Paint, RasterRegion, SpotOverlaps, analyze_pages,
};
use craft_prepress::{Blending, Fallback, InkColor, InkId};
use designcraft_doc::FlattenerSettings;
use designcraft_geom::kurbo::Shape as _;
use designcraft_geom::{Affine, BezPath, Rect};

use crate::{PdfError, PdfOptions};

mod replace;

/// What transparent objects blend with, on flattened pages and wherever a page is separated (Separations
/// Preview, separated and proofed printing, Simulate Overprint), so that a flattened page prints as the
/// preview of the live one shows it: each other, and not the paper.
pub const BLENDING: Blending = Blending::PageGroup;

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
    /// The picture fills these bounds, instead of only the region's outline (Clip Complex Regions
    /// is off).
    pub unclipped: bool,
    /// Its spot inks became process colour.
    pub to_process: bool,
}

/// What flattening does to one page.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PageFlattening {
    /// The page has transparency. A page without any has no regions.
    pub transparent: bool,
    pub regions: Vec<PageRegion>,
    /// The spot inks that became process colour in a region or, over the version's limit of inks in
    /// one colour, elsewhere on the page.
    pub converted_spots: Vec<String>,
    /// The boxes, in points from the top left corner of the PDF page, of overprinting art that may
    /// print a wrong amount of ink because spot inks under it, or its own, became process colour. In
    /// painting order; also on a page without transparency, which PDF/X-1a writes anew.
    pub overprints: Vec<Rect>,
    /// `overprints` isn't empty and the file names more spot inks than are separated, on whatever
    /// page. A picture can then be painted in process colour from the start, where also opaque
    /// overprinting art at 100 % of a process ink can print a wrong amount.
    pub many_spots: bool,
}

/// The printing condition RGB, Lab and ICC colours convert into on a page without an output intent:
/// CMYK profile `icc`, else Coated FOGRA39.
fn condition(icc: Option<&[u8]>) -> Fallback {
    icc.map_or_else(Fallback::default, |icc| Fallback::Profile(icc.into()))
}

/// craft-prepress's settings for a page of a file of `version`. `spots_to_process`: spot inks in
/// overlaps become process colour.
fn page_settings(s: &FlattenerSettings, version: PdfVersion, spots_to_process: bool) -> FlattenSettings {
    FlattenSettings {
        cut: FlattenOptions { max_regions: s.max_regions(), raster_dpi: s.line_art_ppi as f32, ..FlattenOptions::default() },
        gradient_dpi: Some(s.gradient_ppi as f32),
        keep_strokes: !s.outline_strokes,
        clip_regions: s.clip_complex_regions,
        outline_text: s.outline_text,
        spot_overlaps: if spots_to_process { SpotOverlaps::ToProcess } else { SpotOverlaps::Keep },
        // Up to PDF 1.4 a colour takes 8 inks, which a few overlapping spots can pass; the 32 of later
        // versions are the most that are separated at all, and passing them is an error.
        over_limit: if max_colorants(version) < max_colorants(PdfVersion::Pdf17) { OverLimit::ToProcess } else { OverLimit::Fail },
        blending: BLENDING,
    }
}

/// craft-prepress's options for the pages of `settings` (`None`: not flattened) in a file of
/// `version`.
fn page_options(settings: &[Option<FlattenerSettings>], version: PdfVersion, cmyk_icc: Option<&[u8]>, spots_to_process: bool) -> FlattenPagesOptions {
    let per_page: BTreeMap<usize, FlattenSettings> =
        settings.iter().enumerate().filter_map(|(i, s)| Some((i, page_settings(s.as_ref()?, version, spots_to_process)))).collect();
    FlattenPagesOptions {
        read: ReadOptions { fallback: condition(cmyk_icc), ..ReadOptions::default() },
        pages: Some(per_page.keys().copied().collect()),
        per_page,
        producer: "DesignCraft".into(),
        version,
        ..FlattenPagesOptions::default()
    }
}

/// What flattening page `page` (from 0) of `pdf` with `settings` does, without making its
/// pictures. An error says why the page can't be read or cut.
pub fn analyze_page(pdf: &[u8], page: usize, settings: &FlattenerSettings) -> Result<PageFlattening, String> {
    let mut all = vec![None; page];
    all.push(Some(*settings));
    // Neither the version nor the colours change what is cut. Without the export's version and spot
    // conversion no ink converts, so `converted_spots` and `overprints` are empty here.
    let opts = page_options(&all, PdfVersion::Pdf17, None, false);
    let report = analyze_pages(pdf, &opts, &mut |_, _| {}).map_err(|e| flatten_error(e).1)?;
    let (_, flattening) = page_flattenings(&report, pdf).pop().ok_or("it is missing from the report")?;
    flattening
}

/// What `report` says of each page (from 0) of `pdf`, the file before flattening; an error for one
/// with a picture that can't be read, which the flattener would leave out.
fn page_flattenings(report: &FlattenDocumentReport, pdf: &[u8]) -> Vec<(usize, Result<PageFlattening, String>)> {
    let many = report.regions.iter().any(|(_, r)| !r.overprints.is_empty())
        && replace::open(pdf.to_vec()).map_or(true, |doc| replace::more_spots_than(&doc, craft_prepress::MAX_SPOT_INKS));
    let of = |(page, regions): &(usize, PageRegions), transparent: bool, unreadable: usize| {
        if transparent && unreadable > 0 {
            return (*page, Err("a picture on it can't be read".to_string()));
        }
        let regions_of = regions.regions.iter().map(page_region).collect();
        let overprints: Vec<Rect> = regions.overprints.iter().map(|o| o.rect).collect();
        let many_spots = many && !overprints.is_empty();
        (*page, Ok(PageFlattening { transparent, regions: regions_of, converted_spots: regions.spots.names.clone(), overprints, many_spots }))
    };
    // One entry each per page, in the same order.
    let pages = report.pages.iter().zip(&report.regions);
    pages.map(|((_, r), regions)| of(regions, r.flatten.flattened > 0, r.read.unreadable_images)).collect()
}

fn page_region(r: &craft_prepress::flatten::FlatRegion) -> PageRegion {
    use craft_prepress::flatten::RegionKind as Kind;
    let region =
        PageRegion { rect: r.rect, kind: RegionKind::Vector, reason: None, ppi: None, lowered: false, unclipped: false, to_process: r.to_process };
    match &r.kind {
        Kind::Raster(raster) => PageRegion {
            kind: RegionKind::Raster,
            reason: Some(raster_reason(raster)),
            ppi: Some(f64::from(raster.ppi)),
            lowered: raster.lowered(),
            unclipped: !raster.clipped,
            ..region
        },
        _ => region,
    }
}

/// The main reason a region is a picture: that its objects were not cut at all, else what in it has
/// no single colour.
fn raster_reason(r: &RasterRegion) -> RasterReason {
    match r.whole {
        Some(ComplexReason::TooManyRegions(_)) => RasterReason::Balance,
        Some(_) => RasterReason::Degenerate,
        None if r.reach.gradient => RasterReason::Gradient,
        None if r.reach.image => RasterReason::Image,
        None => RasterReason::SoftMask,
    }
}

/// How [`flatten_pages`] flattens an exported file.
pub(crate) struct Run<'a> {
    /// The version the file is written at.
    pub version: PdfVersion,
    /// The CMYK profile the file blends in, for pages without an output intent.
    pub cmyk_icc: Option<&'a [u8]>,
    /// Spot inks in overlaps become process colour.
    pub spots_to_process: bool,
    /// Refuse a page that can't be flattened. Otherwise it keeps its transparency, with a warning.
    pub must: bool,
    /// The name of each page, for messages.
    pub labels: &'a [String],
    /// Asked before the pages are analyzed and before they are flattened, each time again without a page that failed.
    pub should_cancel: &'a dyn Fn() -> bool,
}

impl Run<'_> {
    fn label(&self, page: usize) -> String {
        self.labels.get(page).cloned().unwrap_or_else(|| page.saturating_add(1).to_string())
    }

    /// Takes `page` out of `settings` because of `why`, or refuses the file.
    fn leave(&self, page: Option<usize>, why: &str, settings: &mut [Option<FlattenerSettings>], warnings: &mut Vec<String>) -> crate::Result<()> {
        let Some(page) = page else { return Err(PdfError::Write(format!("the transparency flattener failed: {why}"))) };
        // A page that is out already can't be what failed: stop rather than try for ever.
        let slot = settings.get_mut(page).filter(|s| s.is_some() && !self.must);
        let Some(slot) = slot else {
            return Err(PdfError::Unsupported(format!("page {} could not be flattened: {why}; nothing was written", self.label(page))));
        };
        *slot = None;
        warnings.push(format!("page {} keeps its transparency, because it could not be flattened: {why}", self.label(page)));
        Ok(())
    }

    /// Calls `f` with the options for the pages in `settings`, again without a page it fails on.
    /// `None` when no page is left.
    fn retry<T>(
        &self,
        settings: &mut [Option<FlattenerSettings>],
        warnings: &mut Vec<String>,
        mut f: impl FnMut(&FlattenPagesOptions) -> Result<T, FlattenDocumentError>,
    ) -> crate::Result<Option<T>> {
        while settings.iter().any(Option::is_some) {
            if (self.should_cancel)() {
                return Err(PdfError::Cancelled);
            }
            match f(&page_options(settings, self.version, self.cmyk_icc, self.spots_to_process)) {
                Ok(done) => return Ok(Some(done)),
                Err(e) => {
                    let (page, why) = flatten_error(e);
                    self.leave(page, &why, settings, warnings)?;
                }
            }
        }
        Ok(None)
    }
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
    let mut done = vec![PageFlattening::default(); settings.len()];
    let mut settings = settings.to_vec();
    let Some(found) = run.retry(&mut settings, warnings, |opts| analyze_pages(&pdf, opts, &mut |_, _| {}))? else { return Ok((pdf, done)) };
    for (page, flattening) in page_flattenings(&found, &pdf) {
        match flattening {
            Ok(f) if f.transparent => {}
            Ok(_) => {
                if let Some(s) = settings.get_mut(page) {
                    *s = None;
                }
            }
            Err(why) => run.leave(Some(page), &why, &mut settings, warnings)?,
        }
    }
    let flattened = run.retry(&mut settings, warnings, |opts| {
        craft_prepress::flatten::flatten_pages(&pdf, opts, &mut |_, _| {})
            .map(|(file, report)| (file, report, opts.pages.clone().unwrap_or_default()))
    })?;
    let Some((file, report, pages)) = flattened else { return Ok((pdf, done)) };
    for (page, flattening) in page_flattenings(&report, &pdf) {
        if let (Some(slot), Ok(f)) = (done.get_mut(page), flattening) {
            *slot = f;
        }
    }
    warnings.extend(lost(&report.totals));
    let source = replace::Source { file, pages: pages.into_iter().enumerate().map(|(from, page)| (page, from)).collect() };
    let replaced =
        replace::replace_pages(pdf, vec![source]).map_err(|e| PdfError::Write(format!("the flattened pages couldn't be put into the file: {e}")))?;
    let names = |pages: &[usize]| pages.iter().map(|p| run.label(*p)).collect::<Vec<_>>().join(", ");
    if !replaced.untagged.is_empty() {
        warnings.push(format!("transparency flattened: the text and graphics of page(s) {} are no longer tagged", names(&replaced.untagged)));
    }
    if !replaced.layered.is_empty() {
        warnings.push(layers_warning(&names(&replaced.layered), true));
    }
    Ok((replaced.bytes, done))
}

/// The warning that flattening took what `pages` show, or with `whole` false only their flattened
/// areas, off the file's layers.
pub fn layers_warning(pages: &str, whole: bool) -> String {
    let areas = if whole { "" } else { "the flattened areas of " };
    format!("transparency flattened: {areas}page(s) {pages} show their layers as they are when the file opens, and no longer switch with them")
}

/// The names of the layers the contents of page `page` (from 0) of `pdf` are on; none for a page
/// that can't be read.
pub fn page_layers(pdf: Vec<u8>, page: usize) -> Vec<String> {
    replace::open(pdf).and_then(|doc| replace::layer_names(&doc, page)).unwrap_or_default()
}

/// `pdf` with the placed PDF pages in it that have nothing transparent drawn as part of the page:
/// their overprint reaches what is under them, and they are nothing to flatten. A file that can't be
/// read back stays as it is.
pub(crate) fn plain_placed_pages(pdf: Vec<u8>) -> Vec<u8> {
    let changed =
        replace::open(pdf.clone()).and_then(|mut doc| Ok(if replace::plain_placed_pages(&mut doc)? { Some(replace::save(&doc)?) } else { None }));
    changed.ok().flatten().unwrap_or(pdf)
}

/// PDF/X-1a's flattening of every page of `pdf`: page `i` with `settings[i]`, else at `opts`'
/// [`PdfOptions::flatten_dpi`].
pub(crate) fn x1a_options(settings: &[Option<FlattenerSettings>], opts: &PdfOptions) -> FlattenPagesOptions {
    let plain = FlattenSettings {
        cut: FlattenOptions { raster_dpi: opts.flatten_dpi, ..FlattenOptions::default() },
        // The page's mesh and function shadings are sampled at it too.
        gradient_dpi: Some(opts.flatten_dpi),
        over_limit: OverLimit::ToProcess,
        blending: BLENDING,
        ..FlattenSettings::default()
    };
    let of_pages = page_options(settings, PdfVersion::Pdf14, None, opts.spot_overlaps_to_process);
    FlattenPagesOptions { pages: None, settings: plain, ..of_pages }
}

/// What `report` says of each page of the PDF/X-1a file made from `pdf`.
pub(crate) fn x1a_flattenings(report: &FlattenDocumentReport, pdf: &[u8]) -> Vec<PageFlattening> {
    page_flattenings(report, pdf).into_iter().map(|(_, f)| f.unwrap_or_default()).collect()
}

/// The page (from 0) `e` is about, if it is about one, and what is wrong.
fn flatten_error(e: FlattenDocumentError) -> (Option<usize>, String) {
    match e {
        FlattenDocumentError::Write { page, source: WriteError::SpotInks { inks, max, unseparated } } => (
            Some(page),
            format!(
                "a region that becomes a picture paints {inks} spot inks, and at most {max} are separated (not {}); turn on Convert spot color overlaps to process, or convert those inks to process in the Ink Manager",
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

/// Whether anything in `pdf` overprints; a file that can't be read does.
pub fn has_overprint(pdf: &[u8]) -> bool {
    replace::open(pdf.to_vec()).map_or(true, |doc| replace::overprints(&doc))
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
