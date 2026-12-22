//! Simulate Overprint in an image export: the image made from the ink plates of what it shows, as they print over each
//! other on white paper.
//!
//! The spread is written as the PDF that plates are made from, its page is cut to the area of the image, and the plates
//! are mixed at the resolution of the image.

use std::ops::ControlFlow;
use std::sync::Arc;

use craft_prepress::{InkId, MAX_BANDED_PIXELS, MAX_SPOT_INKS, Options};
use designcraft_color::cms;
use designcraft_compose::Cache;
use designcraft_doc::{Document, Fill, Item, ItemId, Stroke};
use designcraft_geom::Rect;
use designcraft_render::Rendered;

use super::jobs::{ExportErrorKind, blame};
use super::pdf::{print_pdf_with, stop_if};
use super::simulate_overprint::for_plates;
use super::{PdfOptions, Result, bad};
use crate::flattener::FlattenJob;
use crate::separations::printing_condition;

/// The most pixels across that plates are made at.
const MAX_ACROSS: f64 = 8192.0;
/// Keeps a size that is a whole number of pixels from being rounded down to one less.
const WHOLE: f64 = 1.0 + 1e-6;
const MAX_DEPTH: usize = 64;

/// One image to make.
pub(super) struct Picture<'a> {
    pub(super) spread: usize,
    /// What it shows, in spread coordinates.
    pub(super) rect: Rect,
    pub(super) pixels: (u32, u32),
    /// Its resolution across and down.
    pub(super) ppi: (f64, f64),
    /// The only objects to draw, if not all.
    pub(super) only: Option<&'a [ItemId]>,
    /// How messages name it.
    pub(super) subject: &'a str,
}

/// The resolution the plates of an image of `rect` are made at.
fn plate_ppi(rect: Rect, ppi: (f64, f64)) -> f64 {
    let asked = ppi.0.max(ppi.1);
    let (across, down) = (rect.width() * asked / 72.0, rect.height() * asked / 72.0);
    let by_area = (f64::from(MAX_BANDED_PIXELS) * 0.999 / (across * down)).sqrt();
    asked * by_area.min(MAX_ACROSS / across).min(1.0)
}

/// The warning that an image is enlarged from plates of a lower resolution, when it is too large for its own.
pub(super) fn enlarged(subject: &str, rect: Rect, ppi: (f64, f64)) -> Option<String> {
    let (asked, used) = (ppi.0.max(ppi.1), plate_ppi(rect, ppi));
    (used < asked * 0.999)
        .then(|| format!("{subject}: Simulate Overprint draws an image this large at {used:.0} ppi and enlarges it to {asked:.0} ppi."))
}

/// `picture` of `doc`, opaque and in sRGB, with what the user should know about it. `stop` is asked before each step.
pub(super) fn render(id: &str, doc: &Document, cache: &Cache, picture: &Picture<'_>, stop: &dyn Fn() -> bool) -> Result<(Rendered, Vec<String>)> {
    let &Picture { spread, rect, pixels, ppi, only, subject } = picture;
    let failed = |why: String| bad(id, format!("{subject}: Simulate Overprint: {why}"));
    let no_memory = || {
        blame(ExportErrorKind::Memory, None);
        failed("not enough memory for the image".into())
    };
    let alone = only.map(|only| only_items(doc, spread, only));
    let doc = alone.as_ref().unwrap_or(doc);
    let trim = doc.spreads.get(spread).map(|sp| sp.bounds()).ok_or_else(|| failed("no such spread".into()))?;

    // The page has to reach as far as the image. Which side is inside depends on the page, so both get the larger amount.
    let sides = (trim.x0 - rect.x0).max(rect.x1 - trim.x1).max(0.0);
    let first = doc.first_page_of_spread(spread);
    let opts = for_plates(PdfOptions {
        pages: Some((first..first + doc.spreads[spread].pages.len()).collect()),
        spreads: true,
        bleed: true,
        bleed_override: Some([(trim.y0 - rect.y0).max(0.0), (rect.y1 - trim.y1).max(0.0), sides, sides]),
        ..Default::default()
    });
    let report = print_pdf_with(doc, cache, &opts, &FlattenJob::all(None), &mut |_| {}, stop)?;
    let sheet = designcraft_pdf::sheet_areas(doc, &opts).first().map(|(_, area)| *area).ok_or_else(|| failed("no page could be drawn".into()))?;
    let area = format!("/CropBox[{} {} {} {}]", rect.x0 - sheet.x0, sheet.y1 - rect.y1, rect.x1 - sheet.x0, sheet.y1 - rect.y0);
    let pdf =
        designcraft_pdf::add_page_entries(&report.bytes, &[Some(area)]).ok_or_else(|| failed("the page couldn't be cut to the image".into()))?;
    drop(report.bytes);

    let (fallback, press) = printing_condition(&cms::for_document(&doc.color_profiles));
    let options = Options { overprint: true, fallback };
    let mut warnings = report.warnings;
    let mut drawn = Pixels::default();
    let mut enough = true;
    craft_prepress::plates_in_bands_with(&pdf, 0, (plate_ppi(rect, ppi) * WHOLE) as f32, &options, designcraft_pdf::BLENDING, |band| {
        if stop() {
            return ControlFlow::Break(());
        }
        let plates = &band.plates;
        if band.top == 0 {
            if !plates.unseparated.is_empty() {
                let names = plates.unseparated.join(", ");
                warnings.push(format!("{subject}: Simulate Overprint shows at most {MAX_SPOT_INKS} spot inks. Left out: {names}"));
            }
            enough = drawn.reserve(plates.width, band.page_height);
        }
        // A varnish is a clear coating.
        let clear: Vec<InkId> = designcraft_pdf::inks::varnishes(doc).filter_map(|name| plates.inks.lookup(name)).collect();
        let shown: Vec<bool> = plates.inks.iter().map(|(ink, on_page)| !(on_page.is_spot() && clear.contains(&ink))).collect();
        enough = enough && drawn.push(&plates.composite(&shown, &press));
        if enough { ControlFlow::Continue(()) } else { ControlFlow::Break(()) }
    })
    .map_err(|e| failed(e.to_string()))?;
    stop_if(stop)?;
    let image = drawn.fit(pixels).filter(|_| enough).ok_or_else(no_memory)?;
    Ok((image, warnings))
}

/// Opaque RGBA rows, from the top.
#[derive(Default)]
struct Pixels {
    width: u32,
    height: u32,
    rgba: Vec<u8>,
}

impl Pixels {
    fn reserve(&mut self, width: u32, height: u32) -> bool {
        (self.width, self.height) = (width, height);
        room(&mut self.rgba, (width, height))
    }

    /// Adds rows of RGB; false for none, which is what mixing plates gives without memory for it.
    fn push(&mut self, rgb: &[u8]) -> bool {
        self.rgba.extend(rgb.as_chunks::<3>().0.iter().flat_map(|[r, g, b]| [*r, *g, *b, 255]));
        !rgb.is_empty()
    }

    /// The image at `to` pixels. A part pixel at the right or bottom edge isn't on the plates: it repeats the one before
    /// it. Any other difference in size scales the image. `None` without the memory, or when rows are missing.
    fn fit(self, to: (u32, u32)) -> Option<Rendered> {
        let from = (self.width, self.height);
        let row = from.0 as usize * 4;
        if row == 0 || self.rgba.len() != row.checked_mul(from.1 as usize)? {
            return None;
        }
        let pixels = if from == to {
            self.rgba
        } else if from.0.abs_diff(to.0) <= 1 && from.1.abs_diff(to.1) <= 1 {
            let mut out = Vec::new();
            if !room(&mut out, to) {
                return None;
            }
            for y in 0..to.1 {
                let start = y.min(from.1 - 1) as usize * row;
                let line = &self.rgba[start..start + row];
                out.extend_from_slice(&line[..row.min(to.0 as usize * 4)]);
                if to.0 > from.0 {
                    out.extend_from_slice(&line[row - 4..]);
                }
            }
            out
        } else {
            designcraft_images::scale_rgba(self.rgba, from, to)?
        };
        Some(Rendered { width: to.0, height: to.1, pixels })
    }
}

/// Makes room in `out` for an image of `size`; false when there is none.
fn room(out: &mut Vec<u8>, (width, height): (u32, u32)) -> bool {
    (width as usize).checked_mul(height as usize).and_then(|n| n.checked_mul(4)).is_some_and(|bytes| out.try_reserve_exact(bytes).is_ok())
}

/// `doc` with nothing but `only` printing on spread `si`, as the renderer draws objects on their own: what holds them
/// keeps its place and its clipping, and paints nothing itself. The others stay in the document as non-printing objects,
/// so text still runs around them.
fn only_items(doc: &Document, si: usize, only: &[ItemId]) -> Document {
    let mut doc = doc.clone();
    for parent in &mut doc.parents {
        for it in Arc::make_mut(parent).items.iter_mut() {
            Arc::make_mut(it).nonprinting = true;
        }
    }
    if let Some(sp) = doc.spreads.get_mut(si) {
        for it in Arc::make_mut(sp).items.iter_mut() {
            keep_only(Arc::make_mut(it), only, 0);
        }
    }
    doc
}

/// Whether `it` is one of `only` or holds one.
fn keep_only(it: &mut Item, only: &[ItemId], depth: usize) -> bool {
    if only.contains(&it.id) {
        return true;
    }
    let mut holds = false;
    if depth < MAX_DEPTH {
        for child in it.children_mut().into_iter().flatten() {
            holds |= keep_only(Arc::make_mut(child), only, depth + 1);
        }
    }
    if holds {
        (it.fill, it.stroke) = (Fill::none(), Stroke::none());
        (it.opacity, it.blend) = (1.0, Default::default());
        (it.effects, it.levels) = (Default::default(), Default::default());
        (it.isolate, it.knockout) = (false, false);
    } else {
        it.nonprinting = true;
    }
    holds
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pixels(width: u32, height: u32) -> Pixels {
        let mut p = Pixels::default();
        assert!(p.reserve(width, height));
        let rgb: Vec<u8> = (0..width * height).flat_map(|i| [i as u8; 3]).collect();
        assert!(p.push(&rgb));
        p
    }

    /// One pixel more or less a side keeps every other pixel where it is; a missing row is no image.
    #[test]
    fn a_part_pixel_at_the_edge_moves_nothing() {
        for to in [(3, 2), (4, 2), (2, 2), (3, 3), (3, 1), (4, 3), (2, 1)] {
            let image = pixels(3, 2).fit(to).unwrap();
            assert_eq!((image.width, image.height, image.pixels.len()), (to.0, to.1, (to.0 * to.1 * 4) as usize));
            for (i, px) in image.pixels.as_chunks::<4>().0.iter().enumerate() {
                let (x, y) = (i as u32 % to.0, i as u32 / to.0);
                let from = (y.min(1) * 3 + x.min(2)) as u8;
                assert_eq!(*px, [from, from, from, 255], "{to:?} at {x}, {y}");
            }
        }
        let scaled = pixels(3, 2).fit((9, 4)).unwrap();
        assert_eq!(scaled.pixels.len(), 9 * 4 * 4);
        let mut short = pixels(3, 2);
        short.height = 3;
        assert!(short.fit((3, 3)).is_none());
    }

    #[test]
    fn only_an_image_past_the_plates_size_is_enlarged() {
        let page = Rect::new(0.0, 0.0, 595.0, 842.0);
        assert!(enlarged("page 1", page, (600.0, 600.0)).is_none());
        let used = plate_ppi(page, (1200.0, 1200.0));
        assert!(used < 1200.0 && page.width() * used / 72.0 <= MAX_ACROSS + 0.5, "{used}");
        assert!(enlarged("page 1", page, (1200.0, 1200.0)).is_some_and(|w| w.starts_with("page 1")));
    }
}
