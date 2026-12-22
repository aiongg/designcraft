//! What the transparency flattener does to a document: the regions it writes and the objects they
//! change. An export returns the report of its own flattening; Flattener Preview gets one from the
//! same reading and cutting of the exported pages, without the pictures.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};

use designcraft_color::SwatchValue;
use designcraft_compose::Cache;
use designcraft_doc::{Document, FlattenerSettings, Item, ItemId, LayerId, SpreadRef, Story};
use designcraft_geom::{Rect, Vec2};
use designcraft_pdf::{Compatibility, PageFlattening, PageRegion, PdfOptions, RasterReason, RegionKind};
use serde_json::{Value, json};

use super::overprints::{ConvertedOverprint, converted_overprints};
use super::pictures::TransparentArt;
use super::{painted, prints};
use crate::{EngineError, Result};

/// The most objects or pages [`FlattenerReport::overprint_warning`] names.
const NAMED: usize = 10;

/// Why a file was flattened, or why it wasn't.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FlattenReason {
    /// PDF 1.3 has no transparency.
    Compatibility,
    /// The standard allows no transparency (PDF/X-1a).
    Standard,
    /// The export chose a preset, or a spread has settings of its own.
    Preset,
    /// Nothing was exported: this is a preview.
    Preview,
    /// Transparency stays live.
    #[default]
    None,
    /// Pages are pictures with Simulate Overprint, so there is nothing to flatten.
    SimulateOverprint,
}

impl FlattenReason {
    pub fn id(self) -> &'static str {
        match self {
            Self::Compatibility => "compatibility",
            Self::Standard => "standard",
            Self::Preset => "preset",
            Self::Preview => "preview",
            Self::None => "none",
            Self::SimulateOverprint => "simulateOverprint",
        }
    }
}

/// One region of a flattened spread, in spread coordinates.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FlatRegion {
    pub rect: Rect,
    pub kind: RegionKind,
    /// Why it is a picture.
    pub reason: Option<RasterReason>,
    /// The picture's resolution.
    pub ppi: Option<f64>,
    /// The picture is at a lower resolution than the settings ask for, because it would be too large.
    pub lowered: bool,
    /// The object it is a picture of, in an export that blends in RGB; `None` there for a picture
    /// of the whole spread.
    pub source: Option<ItemId>,
    /// The picture fills `rect`, instead of only the region's outline (Clip Complex Regions is off).
    pub unclipped: bool,
    /// Its spot inks became process color.
    pub to_process: bool,
}

impl FlatRegion {
    /// A picture of `rect`, `asked` ppi by the settings, in an export that blends in RGB.
    pub(crate) fn picture(rect: Rect, asked: f64, source: Option<ItemId>) -> Self {
        let ppi = super::fitting_ppi(rect, asked);
        Self {
            rect,
            kind: RegionKind::Raster,
            reason: Some(RasterReason::Rgb),
            ppi: Some(ppi),
            lowered: ppi < asked,
            source,
            unclipped: false,
            to_process: false,
        }
    }
}

/// An object that involves transparency, or that flattening draws into regions, wholly or in part. A parent item is listed once
/// for each page that shows it.
#[derive(Clone, Debug, PartialEq)]
pub struct AffectedItem {
    pub id: ItemId,
    /// What it paints, in spread coordinates.
    pub rect: Rect,
    /// It involves transparency itself.
    pub transparent: bool,
    /// It lies under an object that does.
    pub underneath: bool,
    /// It has text.
    pub text: bool,
    /// Text of it becomes outlines.
    pub outlined_text: bool,
    /// Its text is drawn into pictures alone, which keep nothing of the words.
    pub pictured_text: bool,
    /// A stroke of it becomes a filled path.
    pub outlined_strokes: bool,
    /// Text or a stroke of it is drawn in a picture.
    pub raster_fill: bool,
    /// It is, or holds, a placed graphic.
    pub graphic: bool,
    /// The graphic is a placed EPS file.
    pub eps: bool,
    /// It overprints; its regions print as composited instead.
    pub overprint: bool,
    /// It paints a spot ink.
    pub spot: bool,
    /// An overprinting stroke of it is narrower than a pixel of the picture it is drawn in.
    pub trap_risk: bool,
}

/// What flattening does to one document spread.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SpreadFlattening {
    /// Index in [`Document::spreads`].
    pub spread: usize,
    /// Its exported pages, as 1-based positions in the document.
    pub pages: Vec<usize>,
    /// Some page of it was flattened. False when it has no transparency or it stays live.
    pub flattened: bool,
    /// What it was flattened with; `None` when its transparency stays live.
    pub settings: Option<FlattenerSettings>,
    /// The export blends in RGB: every transparent area is a picture at the gradient resolution,
    /// and the balance, outlining and clipping settings have no effect.
    pub pictures_only: bool,
    pub regions: Vec<FlatRegion>,
    /// Bottom to top.
    pub affected: Vec<AffectedItem>,
    /// The spot inks that became process color.
    pub converted_spots: Vec<String>,
    /// Objects whose overprint may print a wrong amount of ink, since spot inks became process
    /// color. Also on a spread that isn't `flattened`: PDF/X-1a converts inks there too. Always
    /// empty in a preview, which doesn't convert any.
    pub overprints: Vec<ConvertedOverprint>,
}

impl SpreadFlattening {
    /// See [`FlattenerReport::restore_ids`].
    pub(super) fn restore_ids(&mut self, originals: &HashMap<ItemId, ItemId>) {
        let sources = self.regions.iter_mut().filter_map(|r| r.source.as_mut());
        let overprints = self.overprints.iter_mut().filter_map(|o| o.id.as_mut());
        for id in self.affected.iter_mut().map(|a| &mut a.id).chain(sources).chain(overprints) {
            *id = originals.get(id).copied().unwrap_or(*id);
        }
    }

    pub fn vector_pieces(&self) -> usize {
        self.regions.iter().filter(|r| r.kind == RegionKind::Vector).count()
    }

    pub fn rasterized(&self) -> impl Iterator<Item = &FlatRegion> {
        self.regions.iter().filter(|r| r.kind == RegionKind::Raster)
    }

    /// How many different objects are affected (a parent item shown on two pages counts once).
    pub fn affected_objects(&self) -> usize {
        ids(self.affected.iter()).len()
    }

    pub fn to_json(&self) -> Value {
        let regions: Vec<Value> = self.regions.iter().map(FlatRegion::to_json).collect();
        let mut out = json!({
            "spread": self.spread,
            "pages": self.pages,
            "flattened": self.flattened,
            "settings": self.settings,
            "picturesOnly": self.pictures_only,
            "regions": regions,
            "vectorPieces": self.vector_pieces(),
            "transparent": ids(self.affected.iter().filter(|a| a.transparent)),
            "affected": ids(self.affected.iter()),
            "items": self.affected.iter().map(AffectedItem::to_json).collect::<Vec<_>>(),
        });
        if !self.overprints.is_empty() {
            let entry = |o: &ConvertedOverprint| json!({"id": o.id.map(|id| id.0), "page": o.page, "rect": rect_json(o.rect)});
            out["convertedOverprints"] = self.overprints.iter().map(entry).collect();
        }
        out
    }
}

/// The different ids of `items`, in their order.
fn ids<'a>(items: impl Iterator<Item = &'a AffectedItem>) -> Vec<u64> {
    let mut seen = HashSet::new();
    items.map(|a| a.id.0).filter(|id| seen.insert(*id)).collect()
}

/// [`ids`] as text, for a message.
fn named<'a>(items: impl Iterator<Item = &'a AffectedItem>) -> Vec<String> {
    ids(items).iter().map(u64::to_string).collect()
}

fn rect_json(r: Rect) -> Value {
    json!({"x": r.x0, "y": r.y0, "width": r.width(), "height": r.height()})
}

impl FlatRegion {
    pub fn to_json(&self) -> Value {
        let mut out = rect_json(self.rect);
        out["kind"] = json!(self.kind.id());
        if let Some(reason) = self.reason {
            out["reason"] = json!(reason.id());
        }
        if let Some(ppi) = self.ppi {
            out["ppi"] = json!(ppi);
        }
        for (key, on) in [("tooLarge", self.lowered), ("unclipped", self.unclipped), ("toProcess", self.to_process)] {
            if on {
                out[key] = json!(true);
            }
        }
        out
    }
}

impl AffectedItem {
    /// `id`, `rect` and the flags that are set.
    pub fn to_json(&self) -> Value {
        let mut out = json!({"id": self.id.0, "rect": rect_json(self.rect)});
        for (key, on) in [
            ("transparent", self.transparent),
            ("underneath", self.underneath),
            ("outlinedText", self.outlined_text),
            ("outlinedStrokes", self.outlined_strokes),
            ("rasterFill", self.raster_fill),
            ("graphic", self.graphic),
            ("eps", self.eps),
            ("overprint", self.overprint),
            ("spot", self.spot),
            ("trapRisk", self.trap_risk),
        ] {
            if on {
                out[key] = json!(true);
            }
        }
        out
    }
}

/// What flattening did, or would do, to the spreads of an export.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FlattenerReport {
    pub reason: FlattenReason,
    pub spreads: Vec<SpreadFlattening>,
    /// The report of an export's own flattening. False for a preview.
    pub exact: bool,
    /// The spot inks that became RGB in pictures, where an export blends in RGB.
    pub rgb_spots: Vec<String>,
}

impl FlattenerReport {
    /// The spot inks that became process color, each once.
    fn converted_spots(&self) -> Vec<&str> {
        let names: std::collections::BTreeSet<&str> = self.spreads.iter().flat_map(|s| &s.converted_spots).map(String::as_str).collect();
        names.into_iter().collect()
    }

    /// Names the objects by the ids they have in the user's document: `originals` has those of the
    /// objects that are copies in the document that was output.
    pub(crate) fn restore_ids(&mut self, originals: &HashMap<ItemId, ItemId>) {
        self.spreads.iter_mut().for_each(|s| s.restore_ids(originals));
    }

    /// The lowest resolution a picture was made at.
    pub fn lowest_ppi(&self) -> Option<f64> {
        self.spreads.iter().flat_map(SpreadFlattening::rasterized).filter_map(|r| r.ppi).reduce(f64::min)
    }

    /// The spot inks that became process color, as a warning.
    fn converted_warning(&self) -> Option<String> {
        let spots = self.converted_spots();
        let areas = self.spreads.iter().flat_map(|s| &s.regions).filter(|r| r.to_process).count();
        let spots = (!spots.is_empty()).then(|| spots.join(", "))?;
        Some(if areas > 0 {
            format!("{areas} overlap area(s) over spot color(s) {spots} were converted to process colors")
        } else {
            format!("spot color(s) {spots} were converted to process colors in art of more inks than the PDF version takes in one color")
        })
    }

    /// The objects whose overprint may print a wrong amount of ink, as a warning.
    fn overprint_warning(&self) -> Option<String> {
        let all = || self.spreads.iter().flat_map(|s| &s.overprints);
        let once = |texts: &mut dyn Iterator<Item = String>| {
            let mut seen = HashSet::new();
            texts.filter(|t| seen.insert(t.clone())).collect::<Vec<_>>()
        };
        // The report has all of them.
        let first = |all: &[String]| {
            let more = all.len().saturating_sub(NAMED);
            let named = all.iter().take(NAMED).cloned().collect::<Vec<_>>().join(", ");
            if more > 0 { format!("{named} and {more} more") } else { named }
        };
        let ids = once(&mut all().filter_map(|o| o.id).map(|id| id.0.to_string()));
        let pages = once(&mut all().map(|o| o.label.clone()));
        let unknown = all().filter(|o| o.id.is_none()).count();
        let objects = (!ids.is_empty()).then(|| format!("{} object(s) that overprint (ids {})", ids.len(), first(&ids)));
        let areas = (unknown > 0).then(|| format!("{unknown} overprinting area(s) no object was found for"));
        let what: Vec<String> = objects.into_iter().chain(areas).collect();
        (!what.is_empty()).then(|| {
            format!(
                "{} may print wrong amounts of ink on page(s) {}, because spot colors under them or in them were converted to process colors. Check them on a proof, or convert those spot inks to process in the Ink Manager",
                what.join(" and "),
                first(&pages)
            )
        })
    }

    /// What to tell the user about it, in a file of `version`.
    pub fn warnings(&self, version: Compatibility) -> Vec<String> {
        let mut out = self.flattened_warnings(version);
        out.extend(self.converted_warning());
        out.extend(self.overprint_warning());
        out
    }

    /// The warnings about the spreads that were flattened.
    fn flattened_warnings(&self, version: Compatibility) -> Vec<String> {
        let mut out = Vec::new();
        let flattened: Vec<&SpreadFlattening> = self.spreads.iter().filter(|s| s.flattened).collect();
        if flattened.is_empty() {
            return out;
        }
        let raster: Vec<&FlatRegion> = flattened.iter().flat_map(|s| s.rasterized()).collect();
        let vector: usize = flattened.iter().map(|s| s.vector_pieces()).sum();
        out.push(format!("transparency flattened: {} region(s) rasterised, {vector} overlap area(s) kept as vector", raster.len()));
        let lowered: Vec<f64> = raster.iter().filter(|r| r.lowered).filter_map(|r| r.ppi).collect();
        if let Some(ppi) = lowered.iter().copied().reduce(f64::min) {
            out.push(format!("{} flattened region(s) are too large for the resolution asked for: the lowest is {ppi:.0} ppi", lowered.len()));
        }
        let in_inks = || flattened.iter().filter(|s| !s.pictures_only).flat_map(|s| &s.affected);
        let outlined = named(in_inks().filter(|a| a.outlined_text));
        // Outlines keep their words as replacement text of marked content, which PDF 1.5 added.
        let unsearchable = if matches!(version, Compatibility::Pdf13 | Compatibility::Pdf14) && !outlined.is_empty() {
            format!(". In PDF {} outlined text can't be searched or copied; from PDF 1.5 on it can", version.id())
        } else {
            String::new()
        };
        if flattened.iter().any(|s| s.settings.is_some_and(|x| x.outline_text) && !s.pictures_only) {
            out.push(format!(
                "all text on the flattened pages was converted to outlines (Convert All Text to Outlines): {} frame(s){unsearchable}",
                outlined.len()
            ));
        } else if !outlined.is_empty() {
            out.push(format!(
                "{} text frame(s) were converted to outlines because they overlap transparency: ids {}. Outlined text can look slightly heavier at small sizes; bring the frames in front of the transparent objects to keep live text{unsearchable}",
                outlined.len(),
                outlined.join(", ")
            ));
        }
        let overprint = named(in_inks().filter(|a| a.overprint));
        if !overprint.is_empty() {
            out.push(format!(
                "{} object(s) with overprint were flattened: ids {}. Their overlap areas print as composited, a transparent object knocks out what is under it, and overprint is not kept inside effect pictures",
                overprint.len(),
                overprint.join(", ")
            ));
        }
        let risk = named(in_inks().filter(|a| a.trap_risk));
        if !risk.is_empty() {
            out.push(format!(
                "{} overprinting stroke(s) narrower than a pixel of the flattened picture may not print: ids {}",
                risk.len(),
                risk.join(", ")
            ));
        }
        let pictured = named(flattened.iter().flat_map(|s| &s.affected).filter(|a| a.pictured_text));
        if !pictured.is_empty() {
            out.push(format!(
                "{} text frame(s) are part of a picture, where their text is no longer text: ids {}",
                pictured.len(),
                pictured.join(", ")
            ));
        }
        if !self.rgb_spots.is_empty() {
            out.push(format!("spot color(s) in flattened areas were converted to RGB: {}", self.rgb_spots.join(", ")));
        }
        out
    }

    /// What of the settings had no effect.
    fn note(&self) -> Option<&'static str> {
        self.spreads
            .iter()
            .any(|s| s.flattened && s.pictures_only)
            .then_some("This export blends in RGB: transparent areas are pictures at gradientPpi, and the other flattener settings have no effect.")
    }

    pub fn to_json(&self) -> Value {
        let count = |flag: fn(&AffectedItem) -> bool| ids(self.spreads.iter().flat_map(|s| &s.affected).filter(|a| flag(a))).len();
        // Whole pixels of the pictures, from their size and resolution.
        let pixels: f64 =
            self.spreads.iter().flat_map(SpreadFlattening::rasterized).map(|r| r.rect.area() * (r.ppi.unwrap_or(0.0) / 72.0).powi(2)).sum();
        json!({
            "reason": self.reason.id(),
            "exact": self.exact,
            "note": self.note(),
            "spots": self.converted_spots(),
            "spreads": self.spreads.iter().map(SpreadFlattening::to_json).collect::<Vec<_>>(),
            "totals": {
                "regionsVector": self.spreads.iter().map(SpreadFlattening::vector_pieces).sum::<usize>(),
                "regionsRaster": self.spreads.iter().map(|s| s.rasterized().count()).sum::<usize>(),
                "outlinedText": count(|a| a.outlined_text),
                "outlinedStrokes": count(|a| a.outlined_strokes),
                "spotOverlapsConverted": self.spreads.iter().flat_map(|s| &s.regions).filter(|r| r.to_process).count(),
                "lowestPpi": self.lowest_ppi(),
                "pixels": pixels.round() as u64,
            },
        })
    }
}

/// What flattening does to document spread `si` with `settings`, as an export of its pages
/// without bleed and marks flattens it. `None` when `cancel` was set. An error names the page
/// the flattener can't read.
pub fn report_spread(
    doc: &Document,
    cache: &Cache,
    si: usize,
    settings: &FlattenerSettings,
    cancel: &AtomicBool,
) -> Result<Option<SpreadFlattening>> {
    let stopped = || cancel.load(Ordering::Relaxed);
    let sp = doc.spreads.get(si).ok_or_else(|| EngineError::Other(format!("spread {si} does not exist")))?;
    let first = doc.first_page_of_spread(si);
    let empty = SpreadFlattening {
        spread: si,
        pages: (first..first.saturating_add(sp.pages.len())).map(|p| p.saturating_add(1)).collect(),
        settings: Some(*settings),
        ..Default::default()
    };
    if stopped() {
        return Ok(None);
    }
    let opts = PdfOptions { pages: Some((first..first.saturating_add(sp.pages.len())).collect()), compress: false, ..PdfOptions::default() };
    if !designcraft_pdf::print_color(doc, &opts) {
        let plan = super::plan_spread(doc, cache, &opts, si)?;
        return Ok(Some(rgb_regions(doc, plan_regions(&plan, settings), empty)));
    }
    if sp.pages.is_empty() || !drawn(doc, si).iter().any(|s| may_be_transparent(doc, s.item)) {
        return Ok(Some(empty));
    }
    let pdf = crate::cmd::pdf_to_analyze(doc, cache, &opts, si)?;
    let mut pages = Vec::with_capacity(sp.pages.len());
    for (i, (_, area)) in designcraft_pdf::sheet_areas(doc, &opts).into_iter().enumerate() {
        if stopped() {
            return Ok(None);
        }
        let page = designcraft_pdf::analyze_page(&pdf, i, settings)
            .map_err(|e| EngineError::Other(format!("page {} could not be flattened: {e}", first.saturating_add(i).saturating_add(1))))?;
        pages.push((area, page));
    }
    Ok(Some(ink_flattening(doc, &pages, empty)))
}

/// Whether the text of `st`, its footnotes or its tables hold objects or placed artwork.
pub(super) fn holds_artwork(st: &Story) -> bool {
    let holds = |st: &Story| !st.objects.is_empty() || !st.tables.is_empty();
    holds(st) || st.notes.iter().any(|n| holds(&n.text))
}

/// Whether a gradient swatch of `doc` has a stop that isn't opaque: whatever it paints is transparent.
pub(super) fn translucent_gradient(doc: &Document) -> bool {
    doc.swatches.iter().any(|s| translucent(&s.value))
}

pub(super) fn translucent(swatch: &SwatchValue) -> bool {
    matches!(swatch, SwatchValue::Gradient { gradient } if gradient.stops.iter().any(|stop| stop.opacity < 1.0))
}

/// False only when nothing in `it` can have transparency: placed artwork and objects anchored in
/// text or placed in table cells can have some of their own, and so can what a gradient paints.
pub(super) fn may_be_transparent(doc: &Document, it: &Item) -> bool {
    let holds = |x: &Item| x.graphic().is_some() || x.text_frame().and_then(|t| doc.story(t.story)).is_some_and(holds_artwork);
    it.involves_transparency() || any(it, &holds) || translucent_gradient(doc)
}

/// `spread` with what the PDF writer did to its exported `pages`: the area each shows, in spread
/// coordinates, and its flattening.
pub(crate) fn ink_flattening(doc: &Document, pages: &[(Rect, PageFlattening)], mut spread: SpreadFlattening) -> SpreadFlattening {
    let spots: std::collections::BTreeSet<&String> = pages.iter().flat_map(|(_, p)| &p.converted_spots).collect();
    spread.converted_spots = spots.into_iter().cloned().collect();
    let stack = drawn(doc, spread.spread);
    spread.overprints = converted_overprints(doc, spread.spread, &stack, pages);
    let transparent = || pages.iter().filter(|(_, p)| p.transparent);
    let regions = transparent()
        .flat_map(|(area, page)| page.regions.iter().map(move |r| (area.origin().to_vec2(), r)))
        .map(|(origin, r)| region_on_spread(doc, r, origin, &stack))
        .collect();
    let areas: Vec<Rect> = transparent().map(|(area, _)| *area).collect();
    with_regions(doc, &stack, regions, &areas, spread)
}

/// The pictures of `plan` at `settings`' gradient resolution: they hold gradients and flat
/// artwork alike.
pub(crate) fn plan_regions(plan: &super::SpreadPlan, settings: &FlattenerSettings) -> Vec<FlatRegion> {
    let asked = f64::from(settings.gradient_ppi);
    match plan.whole {
        Some(area) => vec![FlatRegion::picture(area, asked, None)],
        None => plan.objects.iter().map(|(id, reach)| FlatRegion::picture(*reach, asked, Some(*id))).collect(),
    }
}

/// `spread` with the pictures the RGB flattener made of it.
pub(crate) fn rgb_regions(doc: &Document, regions: Vec<FlatRegion>, mut spread: SpreadFlattening) -> SpreadFlattening {
    spread.pictures_only = true;
    let stack = drawn(doc, spread.spread);
    with_regions(doc, &stack, regions, &[], spread)
}

/// `spread` with `regions` and the objects they change. `areas`: its flattened pages.
fn with_regions(doc: &Document, stack: &[Drawn<'_>], regions: Vec<FlatRegion>, areas: &[Rect], mut spread: SpreadFlattening) -> SpreadFlattening {
    let Some(settings) = spread.settings else { return spread };
    let page = doc.spreads.get(spread.spread).map_or(Rect::ZERO, |sp| sp.bounds());
    spread.flattened = !regions.is_empty() || !areas.is_empty();
    let inks = designcraft_pdf::inks::ink_set(doc);
    let into = if spread.pictures_only { pictured_in(stack, &regions) } else { cut_into(doc, stack, &regions) };
    spread.affected = stack
        .iter()
        .zip(&into)
        .filter_map(|(s, regions)| {
            let on_flattened_page = areas.iter().any(|area| overlap(s.rect, *area));
            let listed = s.item.involves_transparency() && overlap(s.rect, page);
            affected(doc, &inks, s, regions, on_flattened_page, &settings).filter(|_| listed || on_flattened_page || !regions.is_empty())
        })
        .collect();
    spread.regions = regions;
    spread
}

/// Whether `a` and `b` share more than an edge. An edge reckoned in two ways can differ in its last
/// digits.
fn overlap(a: Rect, b: Rect) -> bool {
    let shared = a.intersect(b);
    shared.width() > 0.001 && shared.height() > 0.001
}

/// The pictures of an export that blends in RGB each object of `stack` is in: a picture shows the
/// object it is made for and what is under it there, or everything on the spread.
fn pictured_in<'r>(stack: &[Drawn<'_>], regions: &'r [FlatRegion]) -> Vec<Vec<&'r FlatRegion>> {
    let mut into = vec![Vec::new(); stack.len()];
    for region in regions {
        let source = region.source.and_then(|id| stack.iter().rposition(|s| !s.parent && s.item.id == id));
        let shown = source.map_or(stack.len(), |at| at.saturating_add(1));
        for (_, into) in stack.iter().zip(&mut into).take(shown).filter(|(s, _)| overlap(s.rect, region.rect)) {
            into.push(region);
        }
    }
    into
}

/// The regions each object of `stack` is drawn into on pages cut in their inks. The flattener cuts
/// what is transparent, and an opaque object where something it cuts lies over it. An object above
/// those stays whole, also when it is in the box of a region.
fn cut_into<'r>(doc: &Document, stack: &[Drawn<'_>], regions: &'r [FlatRegion]) -> Vec<Vec<&'r FlatRegion>> {
    let art = TransparentArt::new(doc);
    // Only what a region reaches is looked into, as that can decode placed images.
    let looked_into = |s: &Drawn<'_>| regions.iter().any(|r| overlap(s.rect, r.rect)) && art.may_be_cut(s.item);
    let by_itself: Vec<bool> = stack.iter().map(|s| s.item.involves_transparency() || looked_into(s)).collect();
    let mut cut = vec![false; stack.len()];
    let mut above: Vec<Rect> = Vec::new();
    for ((s, by_itself), cut) in stack.iter().zip(&by_itself).zip(&mut cut).rev() {
        *cut = *by_itself || above.iter().any(|a| overlap(*a, s.rect));
        if *cut {
            above.push(s.rect);
        }
    }
    let mut into = vec![Vec::new(); stack.len()];
    for region in regions {
        let meets = |s: &Drawn<'_>| overlap(s.rect, region.rect);
        // These pictures show all there is up to the topmost object they are made for. So does,
        // as far as is known, a region that none of the objects explains.
        let everything = region.unclipped
            || matches!(region.reason, Some(RasterReason::Balance | RasterReason::Degenerate))
            || !stack.iter().zip(&cut).any(|(s, cut)| *cut && meets(s));
        let top = stack.iter().zip(&by_itself).rposition(|(s, by_itself)| *by_itself && meets(s)).unwrap_or(stack.len());
        for (i, ((s, cut), into)) in stack.iter().zip(&cut).zip(&mut into).enumerate() {
            let drawn = if everything { i <= top } else { *cut };
            if drawn && meets(s) {
                into.push(region);
            }
        }
    }
    into
}

fn region_on_spread(doc: &Document, r: &PageRegion, origin: Vec2, stack: &[Drawn<'_>]) -> FlatRegion {
    let rect = r.rect + origin;
    let mut reason = r.reason;
    // An object with soft effects is a picture before the flattener sees it.
    if matches!(reason, Some(RasterReason::Image | RasterReason::SoftMask))
        && stack.iter().any(|s| !s.parent && crate::cmd::drawn_as_effects_image(doc, s.item) && s.rect.intersect(rect).area() > 0.0)
    {
        reason = Some(RasterReason::Effect);
    }
    FlatRegion { rect, kind: r.kind, reason, ppi: r.ppi, lowered: r.lowered, source: None, unclipped: r.unclipped, to_process: r.to_process }
}

/// An object the spread's export draws, and what it paints in spread coordinates.
pub(super) struct Drawn<'a> {
    pub item: &'a Item,
    pub rect: Rect,
    /// How far right of its own place it is shown: a parent item's page differs.
    pub dx: f64,
    /// A parent item, shown by a page of the spread.
    parent: bool,
}

/// The objects the export of spread `si` draws, bottom to top: layers back to front, and in a
/// layer the parent items its pages show, then its own.
pub(super) fn drawn(doc: &Document, si: usize) -> Vec<Drawn<'_>> {
    let Some(sp) = doc.spreads.get(si) else { return Vec::new() };
    let shown: Vec<Drawn<'_>> = (0..sp.pages.len())
        .flat_map(|pi| doc.shown_parent_items(SpreadRef::Doc(si), pi))
        .map(|s| Drawn { item: s.item, rect: painted(s.item, s.dx), dx: s.dx, parent: true })
        .collect();
    let own = sp.items.iter().map(|it| Drawn { item: it, rect: painted(it, 0.0), dx: 0.0, parent: false });
    let mut all: Vec<Drawn<'_>> = shown.into_iter().chain(own).filter(|s| prints(doc, s.item)).collect();
    // `layers` lists the front one first; the sort keeps the order within a layer.
    all.sort_by_key(|s| std::cmp::Reverse(doc.layers.iter().position(|l| l.id == s.item.layer)));
    all
}

/// Whether spread `si` draws anything within `area` that isn't on `layer`, apart from the objects
/// `above`.
pub(crate) fn draws_off_layer(doc: &Document, si: usize, area: Rect, layer: LayerId, above: &[ItemId]) -> bool {
    drawn(doc, si).iter().any(|s| s.item.layer != layer && !above.contains(&s.item.id) && s.rect.intersect(area).area() > 0.0)
}

/// Whether `f` holds for `it` or an object drawn inside it.
pub(super) fn any(it: &Item, f: &dyn Fn(&Item) -> bool) -> bool {
    f(it) || designcraft_pdf::drawn_children(it).any(|c| designcraft_pdf::item_exported(c) && any(c, f))
}

/// The entry of an object drawn into `regions`, or transparent; `None` for another one that
/// flattening leaves as it is.
fn affected(
    doc: &Document,
    inks: &craft_prepress::InkSet,
    s: &Drawn<'_>,
    regions: &[&FlatRegion],
    on_flattened_page: bool,
    settings: &FlattenerSettings,
) -> Option<AffectedItem> {
    let it = s.item;
    let text = any(it, &|x| x.text_frame().is_some());
    let stroke = any(it, &|x| !x.stroke.is_none());
    // Drawn into pictures alone, they are no outlines.
    let cut = regions.iter().any(|r| r.kind == RegionKind::Vector);
    let outlined_text = text && (cut || (settings.outline_text && on_flattened_page));
    let outlined_strokes = stroke && (cut || (settings.outline_strokes && on_flattened_page));
    let transparent = it.involves_transparency();
    if regions.is_empty() && !outlined_text && !outlined_strokes && !transparent {
        return None;
    }
    let pictures = || regions.iter().filter(|r| r.kind == RegionKind::Raster);
    let eps = |x: &Item| x.graphic().and_then(|g| doc.assets.get(&g.asset)).is_some_and(|a| a.mime == "application/postscript");
    let thin = |x: &Item| x.stroke.overprint && !x.stroke.is_none() && pictures().any(|r| r.ppi.is_some_and(|ppi| x.stroke.weight < 72.0 / ppi));
    Some(AffectedItem {
        id: it.id,
        rect: s.rect,
        transparent,
        underneath: !transparent && !regions.is_empty(),
        text,
        outlined_text,
        pictured_text: text && !cut && pictures().next().is_some(),
        outlined_strokes,
        raster_fill: (text || stroke) && pictures().next().is_some(),
        graphic: any(it, &|x| x.graphic().is_some()),
        eps: any(it, &eps),
        overprint: !regions.is_empty() && any(it, &overprints),
        spot: !regions.is_empty() && any(it, &|x| paints_spot(inks, x)),
        trap_risk: any(it, &thin),
    })
}

/// Overprint Fill, Stroke or Gap on a paint the object has.
fn overprints(x: &Item) -> bool {
    let fill = x.fill.overprint && !x.fill.is_none();
    fill || (!x.stroke.is_none() && (x.stroke.overprint || x.stroke.gap_overprint))
}

/// The fill or stroke of `x` is a spot swatch that prints on a plate of its own.
fn paints_spot(inks: &craft_prepress::InkSet, x: &Item) -> bool {
    is_spot(inks, &x.fill.swatch) || (!x.stroke.is_none() && is_spot(inks, &x.stroke.swatch))
}

fn is_spot(inks: &craft_prepress::InkSet, name: &str) -> bool {
    inks.lookup(name).is_some_and(|id| inks.get(id).is_some_and(craft_prepress::Ink::is_spot) && inks.plate_of(id).is_some())
}
