//! The spot inks a PDF page paints with, found by interpreting its drawing operations. Nothing is
//! rasterized and no image is decoded.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use craft_pdf::interpret::color::{Ink, SpotAlternate};
use craft_pdf::interpret::font::Glyph;
use craft_pdf::interpret::pattern::Pattern;
use craft_pdf::interpret::{
    BlendMode, CacheKey, ClipPath, Context, Device, Function, GlyphDrawMode, Image, InterpreterCache, InterpreterSettings, InterpreterWarning, Paint,
    PathDrawMode, SoftMask, TransformExt,
};
use craft_pdf::syntax::object::{Array, Dict, Name, Object};
use designcraft_color::cms::lab::srgb_to_lab;
use designcraft_doc::{PlacedSpot, SpotColor};
use vello_cpu::kurbo::{Affine, BezPath, Rect};

/// Most paths, glyphs and images looked at on one page.
const MAX_PAINTS: usize = 500_000;
/// Most inks recorded for one page.
const MAX_INKS: usize = 1024;

/// What [`pdf_page_spots`] found.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PdfSpots {
    /// The spot inks, each once, in the order they are first painted.
    pub spots: Vec<PlacedSpot>,
    /// False when the page was too long to look at all of it.
    pub complete: bool,
}

/// The spot inks PDF page `page` (0-based) paints with. An ink that is only named in the page's
/// resources is not listed. The colour is the CMYK of the ink's DeviceCMYK alternate where it has
/// one that can be read, else Lab.
pub fn pdf_page_spots(bytes: &[u8], page: usize) -> Result<PdfSpots, String> {
    page_spots_within(bytes, page, MAX_PAINTS)
}

fn page_spots_within(bytes: &[u8], page: usize, max_paints: usize) -> Result<PdfSpots, String> {
    let pdf = craft_pdf::open_slice(bytes, None).map_err(|e| e.to_string())?;
    let p = pdf.pages().get(page).ok_or_else(|| "the PDF has no such page".to_string())?;
    let (w, h) = p.render_dimensions();
    let area = Rect::new(0.0, 0.0, f64::from(w), f64::from(h));

    let found = Arc::new(Mutex::new(Found::default()));
    let stop = Arc::new(AtomicBool::new(false));
    let cut = Arc::new(AtomicBool::new(false));
    let settings = InterpreterSettings {
        cancelled: Some(Arc::clone(&stop)),
        ink_sink: Some(Arc::new({
            let found = Arc::clone(&found);
            move |ink: &Ink, look: &dyn Fn(f32) -> [u8; 3]| lock(&found).announce(ink, look)
        })),
        warning_sink: Arc::new({
            let cut = Arc::clone(&cut);
            move |warning: InterpreterWarning| {
                if matches!(warning, InterpreterWarning::ContentTruncated) {
                    cut.store(true, Ordering::Relaxed);
                }
            }
        }),
        ..InterpreterSettings::default()
    };
    let cache = InterpreterCache::new();
    let mut ctx = Context::new(p.initial_transform(true).to_kurbo(), area, &cache, p.xref(), settings);
    let mut walk = Walk { found: Arc::clone(&found), stop: Arc::clone(&stop), left: max_paints, hidden: Vec::new(), walked: HashSet::new() };
    craft_pdf::interpret_page(p, &mut ctx, &mut walk).map_err(|e| e.to_string())?;
    let spots = std::mem::take(&mut lock(&found).spots);
    Ok(PdfSpots { spots, complete: !stop.load(Ordering::Relaxed) && !cut.load(Ordering::Relaxed) })
}

fn lock(found: &Mutex<Found>) -> MutexGuard<'_, Found> {
    found.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The interpreter names a paint's inks (with their sRGB look) just before it hands the paint to
/// the device, which can read the exact alternate and tell whether the paint shows.
#[derive(Default)]
struct Found {
    spots: Vec<PlacedSpot>,
    /// Where each ink is in `spots`, and whether its colour came from its colour space.
    known: HashMap<Ink, (usize, bool)>,
    /// The inks of the paint about to be drawn; the look only for an ink not in `known`.
    pending: Vec<(Ink, Option<[u8; 3]>)>,
}

impl Found {
    fn announce(&mut self, ink: &Ink, look: &dyn Fn(f32) -> [u8; 3]) {
        // A stroke of an empty path announces its inks and draws nothing, so `pending` can grow.
        if self.pending.len() >= MAX_INKS {
            return;
        }
        let rgb = (!self.known.contains_key(ink)).then(|| look(1.0));
        self.pending.push((ink.clone(), rgb));
    }

    /// Lists the pending inks. `alternate` gives the exact colour of an ink the paint's colour space
    /// names. False when there is no room for another ink.
    fn record(&mut self, mut alternate: impl FnMut(&Ink) -> Option<SpotAlternate>) -> bool {
        let Found { spots, known, pending } = self;
        if pending.iter().all(|(ink, _)| known.get(ink).is_some_and(|(_, is_exact)| *is_exact)) {
            pending.clear();
            return true;
        }
        let looked_at: Vec<_> = pending
            .drain(..)
            .map(|(ink, rgb)| {
                let exact = alternate(&ink).map(|a| match a {
                    SpotAlternate::Cmyk(cmyk) => SpotColor::Cmyk(cmyk),
                    SpotAlternate::Srgb(rgb) => lab_of(rgb),
                });
                (ink, rgb, exact)
            })
            .collect();
        // Inks beside those the paint names are left from a stroke that drew nothing. A paint that names
        // none (a stencil, or a colour a transfer function changed) can't tell, so all are listed.
        let names_some = looked_at.iter().any(|(_, _, exact)| exact.is_some());
        for (ink, rgb, exact) in looked_at {
            if names_some && exact.is_none() {
                continue;
            }
            if let Some((at, is_exact)) = known.get_mut(&ink) {
                if let (false, Some(color), Some(spot)) = (*is_exact, exact, spots.get_mut(*at)) {
                    spot.color = color;
                    *is_exact = true;
                }
                continue;
            }
            let Some(color) = exact.or_else(|| rgb.map(lab_of)) else { continue };
            if spots.len() >= MAX_INKS {
                return false;
            }
            spots.push(PlacedSpot { name: ink.name().to_string(), color });
            known.insert(ink, (spots.len() - 1, exact.is_some()));
        }
        true
    }
}

fn lab_of(rgb: [u8; 3]) -> SpotColor {
    let lab = srgb_to_lab(rgb.map(|v| f32::from(v) / 255.0));
    SpotColor::Lab([lab.l, lab.a, lab.b])
}

/// A [`Device`] that lists inks instead of drawing.
struct Walk {
    found: Arc<Mutex<Found>>,
    stop: Arc<AtomicBool>,
    /// Paints it may still look at.
    left: usize,
    /// For each open transparency group: whether nothing in it can show (opacity 0).
    hidden: Vec<bool>,
    /// The pattern cells (with the inks an uncoloured one was drawn in) and Type 3 glyphs walked.
    walked: HashSet<(u128, Vec<Ink>)>,
}

impl Walk {
    /// Counts a paint; false when it must be skipped.
    fn starts_paint(&mut self) -> bool {
        if self.left == 0 {
            self.stop.store(true, Ordering::Relaxed);
            return false;
        }
        self.left -= 1;
        if self.hidden.last().copied().unwrap_or(false) {
            self.forget();
            return false;
        }
        true
    }

    fn forget(&self) {
        lock(&self.found).pending.clear();
    }

    fn record(&self, shows: bool, alternate: impl FnMut(&Ink) -> Option<SpotAlternate>) {
        if !shows {
            self.forget();
        } else if !lock(&self.found).record(alternate) {
            self.stop.store(true, Ordering::Relaxed);
        }
    }

    fn paint<'a>(&mut self, paint: &Paint<'a>, is_stroke: bool) {
        match paint {
            Paint::Color(c) => self.record(c.opacity() > 0.0, |ink| c.spot_alternate(ink)),
            Paint::Pattern(p) => match p.as_ref() {
                Pattern::Shading(s) => self.record(s.opacity > 0.0, |ink| s.shading.color_space.spot_alternate(ink)),
                Pattern::Tiling(t) => {
                    // The pending inks are those of an uncoloured pattern. Its cell's own paints
                    // arrive in that colour, so the first of them records the inks.
                    let inks = if t.is_coloured() {
                        self.forget();
                        Vec::new()
                    } else {
                        lock(&self.found).pending.iter().map(|(ink, _)| ink.clone()).collect()
                    };
                    if t.opacity > 0.0 && self.walked.insert((t.cache_key(), inks)) {
                        t.interpret(self, Affine::IDENTITY, is_stroke);
                    }
                    self.forget();
                }
            },
        }
    }
}

impl<'a> Device<'a> for Walk {
    fn set_soft_mask(&mut self, _: Option<SoftMask<'a>>) {}

    fn set_blend_mode(&mut self, _: BlendMode) {}

    fn draw_path(&mut self, _: &BezPath, _: Affine, paint: &Paint<'a>, mode: &PathDrawMode) {
        if self.starts_paint() {
            self.paint(paint, matches!(mode, PathDrawMode::Stroke(_)));
        }
    }

    fn draw_rect(&mut self, _: &Rect, _: Affine, paint: &Paint<'a>, mode: &PathDrawMode) {
        if self.starts_paint() {
            self.paint(paint, matches!(mode, PathDrawMode::Stroke(_)));
        }
    }

    fn push_clip_path(&mut self, _: &ClipPath) {}

    fn push_transparency_group(&mut self, opacity: f32, _: Option<SoftMask<'a>>, _: BlendMode) {
        let parent = self.hidden.last().copied().unwrap_or(false);
        self.hidden.push(parent || opacity <= 0.0);
    }

    fn draw_glyph(&mut self, glyph: &Glyph<'a>, transform: Affine, glyph_transform: Affine, paint: &Paint<'a>, mode: &GlyphDrawMode) {
        if !self.starts_paint() {
            return;
        }
        let is_stroke = match mode {
            GlyphDrawMode::Invisible | GlyphDrawMode::Clip => return self.forget(),
            GlyphDrawMode::Fill => false,
            GlyphDrawMode::Stroke(_) => true,
        };
        self.paint(paint, is_stroke);
        // A coloured glyph paints with inks of its own.
        if let Glyph::Type3(g) = glyph
            && self.walked.insert((g.cache_key(), Vec::new()))
        {
            g.interpret(self, transform, glyph_transform, paint);
        }
    }

    fn draw_image(&mut self, image: Image<'a, '_>, _: Affine) {
        if !self.starts_paint() {
            return;
        }
        match &image {
            Image::Raster(r) => {
                let mut inks: Option<Option<ImageInks>> = None;
                self.record(true, |ink| {
                    inks.get_or_insert_with(|| ImageInks::of(r.stream().dict())).as_ref()?.alternate(ink)
                });
            }
            // A stencil's paint is only available with its decoded pixels: its look has to do.
            Image::Stencil(_) => self.record(true, |_| None),
        }
    }

    fn pop_clip_path(&mut self) {}

    fn pop_transparency_group(&mut self) {
        self.hidden.pop();
    }
}

/// The inks of an image whose own colour space (or the base of its Indexed space) is a Separation
/// or DeviceN space over DeviceCMYK. The interpreter gives an image's colour space only together
/// with its decoded pixels.
struct ImageInks {
    names: Vec<String>,
    to_cmyk: Function,
}

impl ImageInks {
    fn of(dict: &Dict<'_>) -> Option<Self> {
        let space = dict.get::<Array<'_>>("ColorSpace").or_else(|| dict.get::<Array<'_>>("CS"))?;
        let mut items = space.flex_iter();
        let mut family = items.next::<Name<'_>>()?;
        if matches!(family.as_str(), "Indexed" | "I") {
            items = items.next::<Array<'_>>()?.flex_iter();
            family = items.next::<Name<'_>>()?;
        }
        // Spelled as the interpreter spells an ink's name.
        let ink_name = |name: Name<'_>| String::from_utf8_lossy(name.as_ref()).into_owned();
        let names = match family.as_str() {
            "Separation" => vec![ink_name(items.next::<Name<'_>>()?)],
            "DeviceN" => items.next::<Array<'_>>()?.iter::<Name<'_>>().map(ink_name).collect(),
            _ => return None,
        };
        if items.next::<Name<'_>>()?.as_str() != "DeviceCMYK" {
            return None;
        }
        let to_cmyk = Function::new(&items.next::<Object<'_>>()?)?;
        Some(Self { names, to_cmyk })
    }

    fn alternate(&self, ink: &Ink) -> Option<SpotAlternate> {
        let at = self.names.iter().position(|n| n == ink.name())?;
        let cmyk = self.to_cmyk.eval((0..self.names.len()).map(|i| if i == at { 1.0 } else { 0.0 }).collect())?;
        match cmyk[..] {
            [c, m, y, k] => Some(SpotAlternate::Cmyk([c, m, y, k].map(|v| v.clamp(0.0, 1.0)))),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests;
