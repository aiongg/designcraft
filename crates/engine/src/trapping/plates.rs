//! Traps for separated output: the presets of a sheet's pages, the document's ink densities and
//! the plates' resolution put into [`designcraft_trap`]'s terms, and the step that traps the
//! bands of a page on their way from the separation to the plates' pages.

use craft_prepress::{Alternate, Band, Ink, InkSet, Plates, neutral_density_from_l, normalize_name};
use designcraft_doc::Document;
use designcraft_doc::inks::InkType;
use designcraft_geom::Point;
use designcraft_pdf::inks::DocInk;
use designcraft_pdf::{PageSheet, SheetImage};
use designcraft_trap::{MAX_TRAP_INKS, TrapArea, TrapError, TrapInk, TrapInkType, TrapJob, TrapStats, Trapper, trap_width};
use serde_json::{Value, json};

use super::photos::Photos;
use super::{EndStyle, JoinStyle, Placement, SheetArea, TrapSettings, effective, sheet_areas};

/// The most memory one page's trapping holds, in bytes.
pub const MEMORY: u64 = if cfg!(target_arch = "wasm32") { 192 << 20 } else { 768 << 20 };

/// `settings` for plates of `dpi`. A width under a pixel is 0.
fn at_resolution(settings: &TrapSettings, dpi: f64) -> designcraft_trap::TrapSettings {
    let pixels = |points: f64| trap_width(points, dpi).map_or(0, |w| w.pixels);
    let share = |percent: f64| (percent / 100.0) as f32;
    designcraft_trap::TrapSettings {
        width: pixels(settings.width_default),
        black_width: pixels(settings.width_black),
        join: match settings.join_style {
            JoinStyle::Miter => designcraft_trap::JoinStyle::Miter,
            JoinStyle::Round => designcraft_trap::JoinStyle::Round,
            JoinStyle::Bevel => designcraft_trap::JoinStyle::Bevel,
        },
        end: match settings.end_style {
            EndStyle::Miter => designcraft_trap::EndStyle::Miter,
            EndStyle::Overlap => designcraft_trap::EndStyle::Overlap,
        },
        placement: match settings.placement {
            Placement::Center => designcraft_trap::ImagePlacement::Center,
            Placement::Choke => designcraft_trap::ImagePlacement::Choke,
            Placement::Spread => designcraft_trap::ImagePlacement::Spread,
            Placement::NeutralDensity => designcraft_trap::ImagePlacement::NeutralDensity,
        },
        objects_to_images: settings.objects_to_images,
        images_to_images: settings.images_to_images,
        images_internally: settings.images_internally,
        one_bit_images: settings.one_bit_images,
        step: share(settings.step),
        black_color: share(settings.black_color),
        black_density: settings.black_density as f32,
        sliding: share(settings.sliding_trap),
        reduction: share(settings.color_reduction),
    }
}

/// The trap widths of `settings` on plates of `dpi`, in pixels: the ordinary one and black's.
pub fn widths(settings: &TrapSettings, dpi: f64) -> (u32, u32) {
    let settings = at_resolution(settings, dpi);
    (settings.width, settings.black_width)
}

/// What plates of `dpi` make of the widths of `settings`, for the user: a width under a pixel makes no trap.
pub fn width_warnings(settings: &TrapSettings, dpi: f64) -> Vec<String> {
    let widths = [("trap width", settings.width_default), ("black trap width", settings.width_black)];
    let warning = |(name, points): (&str, f64)| {
        let needs = trap_width(points, dpi)?.needs_dpi?;
        Some(format!("{name} {points} pt is under one pixel at {dpi:.0} dpi; no trap made (use at least {needs} dpi)"))
    };
    widths.into_iter().filter_map(warning).collect()
}

/// What trapping makes of an ink as the Ink Manager lists it: its type there, which is Transparent for a varnish until
/// another is chosen. An ink that isn't listed is Normal.
fn ink_type(listed: Option<&DocInk>) -> TrapInkType {
    match listed.map(|ink| ink.ink_type).unwrap_or_default() {
        InkType::Normal => TrapInkType::Normal,
        InkType::Transparent => TrapInkType::Transparent,
        InkType::Opaque => TrapInkType::Opaque,
        InkType::OpaqueIgnore => TrapInkType::OpaqueIgnore,
    }
}

/// Which of `inks`, a page's, trapping looks through, by their place in the set.
pub(super) fn clear_inks(doc: &Document, inks: &InkSet) -> Vec<bool> {
    self::inks(doc, inks).iter().map(|ink| ink.ink_type == TrapInkType::Transparent).collect()
}

/// How the inks of a page's plates trap: with the types, densities and sequence the Ink Manager shows. An ink
/// it has no density for, such as a placed graphic's, has that of its look, and one it doesn't list comes last.
fn inks(doc: &Document, plates: &InkSet) -> Vec<TrapInk> {
    let listed = designcraft_pdf::inks::ink_list(doc);
    let trap_ink = |ink: &Ink| {
        let listed = listed.iter().find(|l| normalize_name(&l.name) == normalize_name(ink.name()));
        let typed = listed.and_then(|l| l.neutral_density);
        let density = typed.unwrap_or_else(|| match ink {
            Ink::Process(p) => p.neutral_density(),
            Ink::Spot(spot) => match spot.alternate {
                Alternate::Lab([l, ..]) => neutral_density_from_l(l),
                // As dark as its process inks together.
                Alternate::Cmyk(tints) => craft_prepress::Process::ALL
                    .iter()
                    .zip(tints)
                    .map(|(p, t)| p.neutral_density() * t.clamp(0.0, 1.0))
                    .sum::<f32>()
                    .clamp(craft_prepress::MIN_NEUTRAL_DENSITY, craft_prepress::MAX_NEUTRAL_DENSITY),
            },
        });
        TrapInk {
            density,
            ink_type: ink_type(listed),
            order: listed.and_then(|l| l.sequence).and_then(|n| u16::try_from(n).ok()).unwrap_or(u16::MAX),
        }
    };
    plates.iter().map(|(_, ink)| trap_ink(ink)).collect()
}

/// Where a page of the print PDF shows a sheet, and what its parts are trapped with.
#[derive(Clone, Debug, PartialEq)]
pub struct Sheet {
    /// In spread coordinates, in points.
    pub areas: Vec<SheetArea>,
    /// The point of the spread at the page's top left corner.
    pub origin: Point,
    /// The page's width and height in points.
    pub size: (f64, f64),
    /// The raster images placed on the sheet ([`designcraft_pdf::sheet_images`]). Without them no image counts as a 1-bit one, and the
    /// page is trapped as if they were artwork.
    pub images: Vec<SheetImage>,
}

/// The widest plate, in pixels, which craft-prepress lowers the resolution to.
const MAX_PLATE_WIDTH: f64 = 8192.0;

/// The size in pixels of the plates of a page of `width` by `height` pt asked for at `dpi`, and the dpi they are made at.
pub fn plate_size((width, height): (f64, f64), dpi: f64) -> ((u32, u32), f64) {
    let (width, height) = (width.max(1.0), height.max(1.0));
    let most = f64::from(craft_prepress::MAX_BANDED_PIXELS);
    let scale = (dpi / 72.0).min(MAX_PLATE_WIDTH / width).min((most / (width * height)).sqrt());
    let pixels = |side: f64| (side * scale).floor().max(1.0) as u32;
    ((pixels(width), pixels(height)), scale * 72.0)
}

impl Sheet {
    /// What traps the PDF page `page` of `doc`: the preset of its page, or of each page of a spread. The marks around
    /// the page and its bleed or slug are left as they are. [`Sheet::images`] is empty.
    pub fn of(doc: &Document, page: &PageSheet) -> Self {
        let shown = page.slug.unwrap_or(page.bleed);
        let areas = match page.pages[..] {
            // Its bleed at the spine is its own too, not the facing page's.
            [abs] => doc.page(abs).map(|p| SheetArea { page: abs + 1, rect: shown, effective: effective(doc, p) }).into_iter().collect(),
            _ => sheet_areas(doc, page.spread).into_iter().map(|area| SheetArea { rect: area.rect.intersect(shown), ..area }).collect(),
        };
        Self { areas, origin: page.media.origin(), size: (page.media.width(), page.media.height()), images: Vec::new() }
    }

    /// Whether any part has a preset that makes traps on plates of `dpi`.
    pub fn traps(&self, dpi: f64) -> bool {
        self.areas.iter().filter_map(|area| area.effective.settings.as_ref()).any(|settings| widths(settings, dpi) != (0, 0))
    }

    /// The areas on plates of `dpi`, `width` by `height` pixels. Neighbours still meet: both round their shared edge alike.
    fn on_plates(&self, dpi: f64, (width, height): (u32, u32)) -> Vec<TrapArea> {
        // A cast from a float saturates, and NaN is 0.
        let pixel = |points: f64, most: u32| ((points * dpi / 72.0).round() as u32).min(most);
        let area = |a: &SheetArea| TrapArea {
            x0: pixel(a.rect.x0 - self.origin.x, width),
            y0: pixel(a.rect.y0 - self.origin.y, height),
            x1: pixel(a.rect.x1 - self.origin.x, width),
            y1: pixel(a.rect.y1 - self.origin.y, height),
            settings: a.effective.settings.as_ref().map(|s| at_resolution(s, dpi)),
        };
        self.areas.iter().map(area).collect()
    }
}

/// What trapping a page takes, before it runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Estimate {
    pub band_rows: u32,
    pub bands: u32,
    pub memory: u64,
}

impl Estimate {
    /// `sheet` on plates asked for at `dpi`, with `ink_count` inks; or why it can't be trapped.
    pub fn new(sheet: &Sheet, dpi: f64, ink_count: usize) -> Result<Self, String> {
        let (size, dpi) = plate_size(sheet.size, dpi);
        let ink = TrapInk { density: 1.0, ink_type: TrapInkType::Normal, order: 0 };
        let trapper = trapper(sheet, dpi, size, vec![ink; ink_count.clamp(1, MAX_TRAP_INKS)], &[])?;
        let plan = trapper.plan(most_band_rows(size.0)).map_err(|e| too_large(e, sheet, dpi))?;
        Ok(Self { band_rows: plan.rows, bands: plan.bands, memory: plan.memory })
    }

    pub fn to_json(self) -> Value {
        json!({"bandRows": self.band_rows, "bands": self.bands, "memoryBytes": self.memory})
    }
}

/// The rows of a band as the separation makes them.
fn most_band_rows(width: u32) -> u32 {
    (craft_prepress::MAX_PLATE_PIXELS as u32 / width.max(1)).max(1)
}

fn trapper(sheet: &Sheet, dpi: f64, (width, height): (u32, u32), inks: Vec<TrapInk>, one_bit: &[u16]) -> Result<Trapper, String> {
    let mut job = TrapJob::new(width, height, inks);
    job.areas = sheet.on_plates(dpi, (width, height));
    job.one_bit_labels = one_bit.to_vec();
    job.memory = MEMORY;
    job.threads = std::thread::available_parallelism().map_or(1, |n| n.get());
    Trapper::new(job).map_err(|e| e.to_string())
}

/// Why `sheet` can't be trapped on plates of `dpi`, and what to change.
fn too_large(e: TrapError, sheet: &Sheet, dpi: f64) -> String {
    match e {
        TrapError::Memory { needed, .. } => {
            let megabytes = needed.div_ceil(1 << 20);
            let spreads = if sheet.areas.len() > 1 { ", or print single pages instead of spreads" } else { "" };
            format!("this page is too large to trap at {dpi:.0} dpi (it needs about {megabytes} MB of memory); lower the plate resolution{spreads}")
        }
        e => format!("the page can't be trapped: {e}"),
    }
}

/// Traps the bands of one page between the separation and what makes pages of them.
///
/// Give it every band in order. It hands on the same rows, trapped, in bands of its own that start
/// where the last one ended; the last band comes with the page's last rows.
pub struct BandTrapper<'a> {
    doc: &'a Document,
    sheet: &'a Sheet,
    photos: Photos,
    page: Option<(Trapper, u32)>,
}

impl<'a> BandTrapper<'a> {
    /// `photos` are the page's own, from the PDF it is separated from.
    pub fn new(doc: &'a Document, sheet: &'a Sheet, photos: Photos) -> Self {
        Self { doc, sheet, photos, page: None }
    }

    /// The bands that are finished with `band`, handed to `each` in order.
    pub fn band(&mut self, band: &Band, mut each: impl FnMut(&Band) -> Result<(), String>) -> Result<(), String> {
        let plates = &band.plates;
        let dpi = f64::from(plates.dpi);
        let (trapper, rows) = match &mut self.page {
            Some(page) => page,
            None => {
                let inks = inks(self.doc, &plates.inks);
                let trapper = trapper(self.sheet, dpi, (plates.width, band.page_height), inks, self.photos.one_bit())?;
                let rows = trapper.plan(most_band_rows(plates.width)).map_err(|e| too_large(e, self.sheet, dpi))?.rows;
                self.page.insert((trapper, rows))
            }
        };
        let width = plates.width as usize;
        let part = (*rows as usize).saturating_mul(width).max(1);
        let len = plates.planes.first().map_or(0, Vec::len);
        let labels = self.photos.labels(plates, band.top);
        for start in (0..len).step_by(part) {
            let end = start.saturating_add(part).min(len);
            let planes: Vec<&[u8]> = plates.planes.iter().map(|plane| plane.get(start..end).unwrap_or_default()).collect();
            let done = trapper.push(&planes, labels.as_ref().and_then(|labels| labels.get(start..end))).map_err(|e| too_large(e, self.sheet, dpi))?;
            if done.rows == 0 {
                continue;
            }
            let plates = Plates {
                inks: plates.inks.clone(),
                unseparated: plates.unseparated.clone(),
                width: plates.width,
                height: done.rows,
                dpi: plates.dpi,
                conversion: plates.conversion.clone(),
                planes: done.planes,
            };
            each(&Band { top: done.top, page_height: band.page_height, plates })?;
        }
        Ok(())
    }

    /// Ends the page: what its traps came to, an entry per area of the sheet with the page's position.
    pub fn finish(self) -> Result<Vec<(usize, TrapStats)>, String> {
        let Some((trapper, _)) = self.page else { return Ok(Vec::new()) };
        let stats = trapper.finish().map_err(|e| e.to_string())?;
        Ok(self.sheet.areas.iter().map(|area| area.page).zip(stats).collect())
    }
}

#[cfg(test)]
mod tests {
    use craft_prepress::{Conversion, InkId, Process};
    use designcraft_doc::build::NewDocument;
    use designcraft_geom::Rect;

    use super::*;
    use crate::trapping::Effective;

    const DPI: f64 = 600.0;

    fn area(page: usize, x0: f64, x1: f64, settings: Option<TrapSettings>) -> SheetArea {
        let effective = Effective { preset: "P".into(), settings, fault: None, default_unreadable: false };
        SheetArea { page, rect: Rect::new(x0, -3.0, x1, 9.0), effective }
    }

    /// Yellow above cyan, `width` by `height` pixels, in bands of `rows`.
    fn bands(width: u32, height: u32, rows: u32) -> Vec<Band> {
        let row = |y: u32, ink: Process| {
            let on = match ink {
                Process::Yellow => y < height / 2,
                Process::Cyan => y >= height / 2,
                _ => false,
            };
            vec![if on { 255 } else { 0 }; width as usize]
        };
        let band = |top: u32| {
            let height_here = rows.min(height - top);
            let planes = Process::ALL.map(|ink| (top..top + height_here).flat_map(|y| row(y, ink)).collect()).into();
            let plates = Plates {
                inks: InkSet::new(),
                unseparated: Vec::new(),
                width,
                height: height_here,
                dpi: DPI as f32,
                conversion: Conversion::DeviceFormulas,
                planes,
            };
            Band { top, page_height: height, plates }
        };
        (0..height).step_by(rows as usize).map(band).collect()
    }

    #[test]
    fn each_page_of_a_sheet_is_trapped_with_its_own_preset() {
        // Two pages of 6 pt whose sheet starts 3 pt above and left of them; only the right one is trapped.
        let wide = TrapSettings { width_default: 0.5, ..TrapSettings::default() };
        let areas = vec![area(2, -3.0, 6.0, None), area(3, 6.0, 15.0, Some(wide))];
        let sheet = Sheet { areas, origin: Point::new(-3.0, -3.0), size: (18.0, 12.0), images: Vec::new() };
        let doc = Document::new(&NewDocument::default());
        let mut trapper = BandTrapper::new(&doc, &sheet, Photos::default());
        let mut yellow = Vec::new();
        let mut next = 0;
        for band in bands(150, 100, 30) {
            trapper
                .band(&band, |band| {
                    assert_eq!((band.top, band.page_height), (next, 100), "rows follow on");
                    next += band.plates.height;
                    yellow.extend_from_slice(band.plates.plane(InkId::process(Process::Yellow)).unwrap());
                    Ok(())
                })
                .unwrap();
        }
        assert_eq!(next, 100, "every row comes back");
        let depth = |x: usize| (50..100).take_while(|y| yellow[y * 150 + x] > 0).count();
        assert_eq!((depth(0), depth(74)), (0, 0), "the left page is left alone up to the spine");
        assert_eq!((depth(75), depth(149)), (4, 4), "half a point at 600 dpi");
        let stats = trapper.finish().unwrap();
        assert!(stats[0].0 == 2 && stats[0].1.traps == 0 && stats[1].0 == 3 && stats[1].1.traps > 0, "{stats:?}");
    }

    #[test]
    fn a_page_printed_alone_keeps_its_preset_over_its_whole_bleed_and_a_spread_is_cut_at_the_spine() {
        let mut doc = Document::new(&NewDocument { pages: 3, facing_pages: true, ..NewDocument::default() });
        doc.settings.bleed = [9.0; 4];
        let presets = |spreads: bool| {
            let opts = designcraft_pdf::PdfOptions { spreads, bleed: true, ..Default::default() };
            let pages = designcraft_pdf::page_sheets(&doc, &opts).unwrap();
            let sheets: Vec<Sheet> = pages.iter().map(|page| Sheet::of(&doc, page)).collect();
            (pages, sheets)
        };
        let (pages, alone) = presets(false);
        for (page, sheet) in pages.iter().zip(&alone) {
            assert!(sheet.areas.len() == 1 && sheet.areas[0].rect == page.bleed && sheet.areas[0].page == page.pages[0] + 1);
        }
        let (pages, spreads) = presets(true);
        let (page, sheet) = pages.iter().zip(&spreads).find(|(page, _)| page.pages.len() == 2).unwrap();
        let [left, right] = &sheet.areas[..] else { panic!("{sheet:?}") };
        assert!(left.rect.x1 == right.rect.x0 && left.rect.union(right.rect) == page.bleed, "{sheet:?}");
    }

    #[test]
    fn a_width_under_a_pixel_is_named_with_the_resolution_it_needs() {
        let settings = TrapSettings::default();
        assert!(width_warnings(&settings, 600.0).is_empty());
        let warnings = width_warnings(&settings, 150.0);
        assert_eq!(warnings, ["trap width 0.25 pt is under one pixel at 150 dpi; no trap made (use at least 288 dpi)"]);
        let black = |width_black| Some(TrapSettings { width_black, ..settings.clone() });
        let sheet =
            |width_black| Sheet { areas: vec![area(1, 0.0, 9.0, black(width_black))], origin: Point::ZERO, size: (9.0, 9.0), images: Vec::new() };
        assert!(sheet(0.5).traps(150.0), "black still gets its trap");
        assert!(!sheet(0.0).traps(150.0));
    }

    #[test]
    fn an_estimate_grows_with_the_page_and_refuses_one_past_the_memory() {
        let sheet = |size, width| {
            let settings = TrapSettings { width_default: width, width_black: width, ..TrapSettings::default() };
            Sheet { areas: vec![area(1, 0.0, 1e6, Some(settings))], origin: Point::ZERO, size, images: Vec::new() }
        };
        let letter = Estimate::new(&sheet((612.0, 792.0), 0.25), 600.0, 4).unwrap();
        assert!(letter.memory <= MEMORY && letter.bands > 1, "{letter:?}");
        assert!(Estimate::new(&sheet((612.0, 792.0), 0.25), 600.0, 12).unwrap().memory > letter.memory);
        let e = Estimate::new(&sheet((240.0, 300.0), 4.0), 2400.0, 36).unwrap_err();
        assert!(e.contains("too large to trap at 2400 dpi") && e.contains("lower the plate resolution"), "{e}");
    }
}
