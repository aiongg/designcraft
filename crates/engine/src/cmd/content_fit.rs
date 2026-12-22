//! Content-Aware Fit: the graphic fills its frame proportionally, with the part of the picture
//! that stands out kept in view instead of the Align From point.
//!
//! What stands out is estimated on a coarse grid of the picture: the luminance gradient (edges and
//! texture) plus how far each cell's colour is from the picture's mean colour. The same pixels
//! always give the same answer.

use std::collections::{BTreeMap, VecDeque};
use std::sync::{Arc, Mutex, PoisonError};

use designcraft_doc::{Asset, AssetId, Document, Fitting, Graphic, Item, SourceKey};
use designcraft_geom::{Affine, Rect};
use designcraft_images::colour::ReadAs;

/// Pictures larger than this many pixels aren't analysed.
const MAX_PIXELS: u64 = 40_000_000;
/// The most cells of the grid along a side.
const GRID: u32 = 96;
/// The most pixels read to fill the grid.
const MAX_SAMPLES: u64 = 400_000;
/// How many pictures' subjects are remembered, so that a frame resized by hand isn't analysed
/// again at each step.
const REMEMBERED: usize = 64;

const CENTRE: (f64, f64) = (0.5, 0.5);

/// Why a graphic is filled and aligned as Fill Frame Proportionally does it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Fallback {
    Vector,
    Unreadable,
    TooLarge,
}

impl Fallback {
    /// The `reason` in results.
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Vector => "vector",
            Self::Unreadable => "unreadable",
            Self::TooLarge => "too large",
        }
    }
}

type Subject = Result<(f64, f64), Fallback>;

/// The point of the picture to keep in view, as fractions of its width and height: its middle when
/// nothing stands out.
fn subject(asset: &Asset) -> Subject {
    static SEEN: Mutex<VecDeque<(SourceKey, Subject)>> = Mutex::new(VecDeque::new());
    let key = asset.pixels_key();
    let known = SEEN.lock().unwrap_or_else(PoisonError::into_inner).iter().find(|(k, _)| *k == key).map(|(_, found)| *found);
    if let Some(found) = known {
        return found;
    }
    // Not remembered: a missing file may come back.
    let bytes = asset.data.load().map_err(|_| Fallback::Unreadable)?;
    let found = subject_of(&bytes, &ReadAs::imported(asset.import_options()));
    let mut seen = SEEN.lock().unwrap_or_else(PoisonError::into_inner);
    seen.push_back((key, found));
    if seen.len() > REMEMBERED {
        seen.pop_front();
    }
    found
}

fn subject_of(bytes: &[u8], read: &ReadAs) -> Subject {
    use designcraft_images::{is_eps, is_pdf, is_svg, is_wmf};
    if is_pdf(bytes) || is_svg(bytes) || is_eps(bytes) || is_wmf(bytes) {
        return Err(Fallback::Vector);
    }
    let (w, h) = designcraft_images::pixel_size(bytes).filter(|&(w, h)| w > 0 && h > 0).ok_or(Fallback::Unreadable)?;
    if u64::from(w) * u64::from(h) > MAX_PIXELS {
        return Err(Fallback::TooLarge);
    }
    let picture = designcraft_images::decode_rgba_as(bytes, read).filter(|i| i.width() == w && i.height() == h).ok_or(Fallback::Unreadable)?;
    let (columns, rows) = profiles(picture.as_raw(), w, h);
    Ok((centre_of(&columns).unwrap_or(CENTRE.0), centre_of(&rows).unwrap_or(CENTRE.1)))
}

/// How much each column and each row of the grid stands out in the `w` × `h` RGBA `pixels`.
fn profiles(pixels: &[u8], w: u32, h: u32) -> (Vec<f64>, Vec<f64>) {
    let (cols, rows) = (w.min(GRID) as usize, h.min(GRID) as usize);
    let step = ((f64::from(w) * f64::from(h) / MAX_SAMPLES as f64).sqrt().ceil() as usize).max(1);
    // Each cell's mean colour, transparent pixels over white.
    let mut sums = vec![([0.0f64; 3], 0.0f64); cols * rows];
    for y in (0..h).step_by(step) {
        let row = y as usize * rows / h as usize;
        for x in (0..w).step_by(step) {
            let at = (y as usize * w as usize + x as usize) * 4;
            let Some(&[r, g, b, a]) = pixels.get(at..at + 4) else { continue };
            let alpha = f64::from(a) / 255.0;
            let over_white = |v: u8| f64::from(v) / 255.0 * alpha + 1.0 - alpha;
            if let Some((sum, n)) = sums.get_mut(row * cols + x as usize * cols / w as usize) {
                *sum = add(*sum, [r, g, b].map(over_white));
                *n += 1.0;
            }
        }
    }
    let cells: Vec<[f64; 3]> = sums.iter().map(|(sum, n)| if *n > 0.0 { sum.map(|v| v / n) } else { [1.0; 3] }).collect();
    let mean = cells.iter().fold([0.0; 3], |m, c| add(m, *c)).map(|v| v / cells.len().max(1) as f64);
    let luminance = |x: usize, y: usize| {
        let cell = cells.get(y.min(rows - 1) * cols + x.min(cols - 1));
        cell.map_or(0.0, |[r, g, b]| 0.2126 * r + 0.7152 * g + 0.0722 * b)
    };
    let (mut across, mut down) = (vec![0.0; cols], vec![0.0; rows]);
    for (y, line) in cells.chunks(cols).enumerate() {
        for (x, cell) in line.iter().enumerate() {
            let dx = luminance(x + 1, y) - luminance(x.saturating_sub(1), y);
            let dy = luminance(x, y + 1) - luminance(x, y.saturating_sub(1));
            let distance = cell.iter().zip(mean).map(|(v, m)| (v - m).powi(2)).sum::<f64>().sqrt();
            let score = dx.hypot(dy) + distance;
            if let (Some(a), Some(d)) = (across.get_mut(x), down.get_mut(y)) {
                *a += score;
                *d += score;
            }
        }
    }
    (across, down)
}

fn add([a, b, c]: [f64; 3], [x, y, z]: [f64; 3]) -> [f64; 3] {
    [a + x, b + y, c + z]
}

/// Where along a profile what stands out is centred, as a fraction (0 to 1). `None` when nothing
/// stands out. The profile's median, its background, is taken off first, so that a small subject
/// isn't outweighed by a large plain area.
fn centre_of(profile: &[f64]) -> Option<f64> {
    let mut sorted = profile.to_vec();
    sorted.sort_by(f64::total_cmp);
    let (median, peak) = (*sorted.get(sorted.len() / 2)?, *sorted.last()?);
    let above = || profile.iter().map(move |v| (v - median).max(0.0));
    let sum: f64 = above().sum();
    let n = profile.len() as f64;
    // A plain picture's rows and columns differ only by rounding.
    if sum <= 1e-6 * peak.max(1e-6) * n {
        return None;
    }
    Some(above().enumerate().map(|(i, v)| v * (i as f64 + 0.5)).sum::<f64>() / sum / n)
}

/// The transform that fits `g` into `frame` by Content-Aware Fit, and why the picture `asset` was
/// not analysed when it wasn't.
pub(crate) fn fill(g: &Graphic, frame: Rect, asset: Option<&Asset>) -> (Option<Affine>, Option<Fallback>) {
    match asset.map_or(Err(Fallback::Unreadable), subject) {
        Ok(at) => (g.filled_around(frame, at), None),
        Err(why) => (g.fitted(frame, Fitting::FillProportionally), Some(why)),
    }
}

/// The transform Auto-Fit gives `g`, which shows `asset`, in `frame`. `None` with Auto-Fit off.
pub(crate) fn auto_fitted(g: &Graphic, frame: Rect, asset: Option<&Asset>) -> Option<Affine> {
    if g.fitting_options().is_content_aware() { fill(g, frame, asset).0 } else { g.fitted(frame, g.auto_fit) }
}

/// The pictures of a document, for fitting its frames again while it is being changed.
pub(crate) struct Pictures(BTreeMap<AssetId, Arc<Asset>>);

impl Pictures {
    pub(crate) fn of(d: &Document) -> Self {
        Self(d.assets.clone())
    }

    /// The transform Auto-Fit gives `g` in `frame` ([`auto_fitted`]).
    pub(crate) fn fitted(&self, g: &Graphic, frame: Rect) -> Option<Affine> {
        auto_fitted(g, frame, self.0.get(&g.asset).map(Arc::as_ref))
    }

    /// Fits the graphic of `it` to its frame again after the frame's path changed, when the frame
    /// has Auto-Fit on.
    pub(crate) fn refit(&self, it: &mut Item) {
        let frame = it.inner_bounds();
        if let designcraft_doc::Content::Graphic(g) = &mut it.content
            && let Some(xf) = self.fitted(g, frame)
        {
            g.xf = xf;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_profile_is_centred_where_it_stands_out() {
        let centre = centre_of(&[1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 9.0, 1.0]).unwrap();
        assert!(centre > 0.7 && centre < 1.0, "{centre}");
        assert_eq!((centre_of(&[2.0; 10]), centre_of(&[0.0; 10]), centre_of(&[])), (None, None, None));
    }
}
