//! What the transparency flattener does to a document: the regions it writes and the objects they
//! change. An export returns the report of its own flattening; Flattener Preview gets one from the
//! same reading and cutting of the exported pages, without the pictures.

use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, Ordering};

use designcraft_compose::Cache;
use designcraft_doc::{Document, FlattenerSettings, Item, ItemId, SpreadRef};
use designcraft_geom::{Rect, Vec2};
use designcraft_pdf::{PageFlattening, PageRegion, PdfOptions, RasterReason, RegionKind};
use serde_json::{Value, json};

use super::{FlattenJob, painted, prints};
use crate::{EngineError, Result};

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
}

/// An object that flattening draws into regions, wholly or in part. A parent item is listed once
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
    /// Text of it becomes outlines.
    pub outlined_text: bool,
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
    pub regions: Vec<FlatRegion>,
    /// Bottom to top.
    pub affected: Vec<AffectedItem>,
}

impl SpreadFlattening {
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
        json!({
            "spread": self.spread,
            "pages": self.pages,
            "flattened": self.flattened,
            "settings": self.settings,
            "regions": regions,
            "vectorPieces": self.vector_pieces(),
            "transparent": ids(self.affected.iter().filter(|a| a.transparent)),
            "affected": ids(self.affected.iter()),
            "items": self.affected.iter().map(AffectedItem::to_json).collect::<Vec<_>>(),
        })
    }
}

/// The different ids of `items`, in their order.
fn ids<'a>(items: impl Iterator<Item = &'a AffectedItem>) -> Vec<u64> {
    let mut seen = HashSet::new();
    items.map(|a| a.id.0).filter(|id| seen.insert(*id)).collect()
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
        if self.lowered {
            out["tooLarge"] = json!(true);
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
}

impl FlattenerReport {
    /// The lowest resolution a picture was made at.
    pub fn lowest_ppi(&self) -> Option<f64> {
        self.spreads.iter().flat_map(SpreadFlattening::rasterized).filter_map(|r| r.ppi).reduce(f64::min)
    }

    pub fn to_json(&self) -> Value {
        let count = |flag: fn(&AffectedItem) -> bool| ids(self.spreads.iter().flat_map(|s| &s.affected).filter(|a| flag(a))).len();
        // Whole pixels of the pictures, from their size and resolution.
        let pixels: f64 =
            self.spreads.iter().flat_map(SpreadFlattening::rasterized).map(|r| r.rect.area() * (r.ppi.unwrap_or(0.0) / 72.0).powi(2)).sum();
        json!({
            "reason": self.reason.id(),
            "exact": self.exact,
            "spreads": self.spreads.iter().map(SpreadFlattening::to_json).collect::<Vec<_>>(),
            "totals": {
                "regionsVector": self.spreads.iter().map(SpreadFlattening::vector_pieces).sum::<usize>(),
                "regionsRaster": self.spreads.iter().map(|s| s.rasterized().count()).sum::<usize>(),
                "outlinedText": count(|a| a.outlined_text),
                "outlinedStrokes": count(|a| a.outlined_strokes),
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
    if sp.pages.is_empty() || !drawn(doc, si).iter().any(|s| may_be_transparent(doc, s.item)) {
        return Ok(Some(empty));
    }
    let opts = PdfOptions { pages: Some((first..first.saturating_add(sp.pages.len())).collect()), compress: false, ..PdfOptions::default() };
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
    Ok(Some(spread_flattening(doc, &pages, empty)))
}

/// False only when nothing in `it` can have transparency: placed artwork and objects anchored in
/// text or placed in table cells can have some of their own.
fn may_be_transparent(doc: &Document, it: &Item) -> bool {
    let holds = |x: &Item| {
        x.graphic().is_some() || x.text_frame().and_then(|t| doc.story(t.story)).is_some_and(|st| !st.objects.is_empty() || !st.tables.is_empty())
    };
    it.involves_transparency() || any(it, &holds)
}

/// What `job` flattens in `doc`: one entry per spread, the spreads it leaves live unflattened.
/// `None` when `cancel` was set.
pub fn report_for_export(doc: &Document, cache: &Cache, job: &FlattenJob, cancel: &AtomicBool) -> Result<Option<FlattenerReport>> {
    let mut spreads = Vec::with_capacity(doc.spreads.len());
    for (si, sp) in doc.spreads.iter().enumerate() {
        let entry = match job.settings(si) {
            Some(settings) => report_spread(doc, cache, si, settings, cancel)?,
            None => {
                let first = doc.first_page_of_spread(si);
                Some(SpreadFlattening { spread: si, pages: (1..=sp.pages.len()).map(|i| first.saturating_add(i)).collect(), ..Default::default() })
            }
        };
        let Some(entry) = entry else { return Ok(None) };
        spreads.push(entry);
    }
    Ok(Some(FlattenerReport { reason: FlattenReason::Preview, spreads, exact: false }))
}

/// `spread` with the regions of its exported `pages` (the area each shows, in spread coordinates)
/// and the objects those regions change.
pub(crate) fn spread_flattening(doc: &Document, pages: &[(Rect, PageFlattening)], mut spread: SpreadFlattening) -> SpreadFlattening {
    let Some(settings) = spread.settings else { return spread };
    let stack = drawn(doc, spread.spread);
    for (area, page) in pages.iter().filter(|(_, p)| p.transparent) {
        spread.flattened = true;
        let regions = page.regions.iter().map(|r| region_on_spread(doc, r, area.origin().to_vec2(), &stack));
        spread.regions.extend(regions);
    }
    if !spread.flattened {
        return spread;
    }
    let inks = designcraft_pdf::inks::ink_set(doc);
    let flattened: Vec<Rect> = pages.iter().filter(|(_, p)| p.transparent).map(|(area, _)| *area).collect();
    // The regions each object is drawn into: those it meets with a transparent object above it, or
    // itself, meeting them too.
    let mut into: Vec<Vec<&FlatRegion>> = vec![Vec::new(); stack.len()];
    for region in &spread.regions {
        let meets = |s: &Drawn<'_>| s.rect.intersect(region.rect).area() > 0.0;
        // Without one, the transparency is inside a placed graphic, and any object can be over it.
        let top = stack.iter().rposition(|s| s.item.involves_transparency() && meets(s)).unwrap_or(stack.len());
        for (_, into) in stack.iter().zip(&mut into).take(top.saturating_add(1)).filter(|(s, _)| meets(s)) {
            into.push(region);
        }
    }
    spread.affected = stack
        .iter()
        .zip(&into)
        .filter_map(|(s, regions)| {
            let on_flattened_page = flattened.iter().any(|area| s.rect.intersect(*area).area() > 0.0);
            affected(doc, &inks, s, regions, on_flattened_page, &settings)
        })
        .collect();
    spread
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
    FlatRegion { rect, kind: r.kind, reason, ppi: r.ppi, lowered: r.lowered }
}

/// An object the spread's export draws, and what it paints in spread coordinates.
pub(super) struct Drawn<'a> {
    pub item: &'a Item,
    pub rect: Rect,
    /// A parent item, shown by a page of the spread.
    parent: bool,
}

/// The objects the export of spread `si` draws, bottom to top: layers back to front, and in a
/// layer the parent items its pages show, then its own.
pub(super) fn drawn(doc: &Document, si: usize) -> Vec<Drawn<'_>> {
    let Some(sp) = doc.spreads.get(si) else { return Vec::new() };
    let shown: Vec<Drawn<'_>> = (0..sp.pages.len())
        .flat_map(|pi| doc.shown_parent_items(SpreadRef::Doc(si), pi))
        .map(|s| Drawn { item: s.item, rect: painted(s.item, s.dx), parent: true })
        .collect();
    let own = sp.items.iter().map(|it| Drawn { item: it, rect: painted(it, 0.0), parent: false });
    let mut all: Vec<Drawn<'_>> = shown.into_iter().chain(own).filter(|s| prints(doc, s.item)).collect();
    // `layers` lists the front one first; the sort keeps the order within a layer.
    all.sort_by_key(|s| std::cmp::Reverse(doc.layers.iter().position(|l| l.id == s.item.layer)));
    all
}

/// Whether `f` holds for `it` or an object drawn inside it.
fn any(it: &Item, f: &dyn Fn(&Item) -> bool) -> bool {
    f(it) || designcraft_pdf::drawn_children(it).any(|c| designcraft_pdf::item_exported(c) && any(c, f))
}

/// The entry of an object drawn into `regions`; `None` when flattening leaves it as it is.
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
    let outlined_text = text && (!regions.is_empty() || (settings.outline_text && on_flattened_page));
    let outlined_strokes = stroke && (!regions.is_empty() || (settings.outline_strokes && on_flattened_page));
    if regions.is_empty() && !outlined_text && !outlined_strokes {
        return None;
    }
    let transparent = it.involves_transparency();
    let pictures = || regions.iter().filter(|r| r.kind == RegionKind::Raster);
    let eps = |x: &Item| x.graphic().and_then(|g| doc.assets.get(&g.asset)).is_some_and(|a| a.mime == "application/postscript");
    let thin = |x: &Item| x.stroke.overprint && !x.stroke.is_none() && pictures().any(|r| r.ppi.is_some_and(|ppi| x.stroke.weight < 72.0 / ppi));
    Some(AffectedItem {
        id: it.id,
        rect: s.rect,
        transparent,
        underneath: !transparent && !regions.is_empty(),
        outlined_text,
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
    let spot = |name: &str| inks.lookup(name).is_some_and(|id| inks.get(id).is_some_and(craft_prepress::Ink::is_spot) && inks.plate_of(id).is_some());
    spot(&x.fill.swatch) || (!x.stroke.is_none() && spot(&x.stroke.swatch))
}
