//! Crop Image Data to Frames ([`crate::PdfOptions::crop_to_frames`]): an image goes in with only the
//! pixels its placements show.

use std::collections::HashMap;

use designcraft_doc::{AssetId, Content, Document, Graphic, Story};

use super::walk::drawn_graphic;
use super::{Affine, Exporter, Rect, corners};
use designcraft_geom::kurbo::Shape as _;

/// The part of an image that shows, as fractions of its upright width and height.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Visible {
    x0: f64,
    y0: f64,
    x1: f64,
    y1: f64,
}

/// The pixels to keep of an upright image of `full` pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Crop {
    x: u32,
    y: u32,
    w: u32,
    h: u32,
    full: (u32, u32),
}

/// Pixels kept around the visible part, counted in the image as written, so that a viewer's
/// interpolation and the downsampling filters (Catmull-Rom reaches two pixels) find the neighbours
/// they would in the whole image.
const MARGIN: f64 = 3.0;

/// The part of an image a crop must remove before a JPEG that would pass through is written again
/// for it: a second lossy generation isn't worth less.
const WORTHWHILE: f64 = 0.05;

impl Visible {
    const WHOLE: Self = Self { x0: 0.0, y0: 0.0, x1: 1.0, y1: 1.0 };
    /// Of an image that is placed but shows nowhere; its crop is the few pixels of the margin.
    const NOTHING: Self = Self { x0: 0.0, y0: 0.0, x1: 0.0, y1: 0.0 };

    fn union(self, o: Self) -> Self {
        Self { x0: self.x0.min(o.x0), y0: self.y0.min(o.y0), x1: self.x1.max(o.x1), y1: self.y1.max(o.y1) }
    }

    /// The part of `g`'s image that shows through its frame's bounds `frame` (item space) and `clip`
    /// (spread space), with `xf` the item's transform. Under a rotation or shear, the bounding box of
    /// that part. `None` when nothing shows.
    fn of(g: &Graphic, frame: Rect, xf: Affine, clip: Rect) -> Option<Self> {
        let (w, h) = g.size;
        let image = Rect::new(0.0, 0.0, w, h);
        let placed = xf * g.xf;
        let invertible = |m: Affine| m.is_finite() && m.determinant().abs() > 1e-12;
        if !(image.is_finite() && w > 0.0 && h > 0.0 && invertible(g.xf) && invertible(placed)) {
            return Some(Self::WHOLE);
        }
        let mut shown = image.intersect(g.xf.inverse().transform_rect_bbox(frame)).intersect(placed.inverse().transform_rect_bbox(clip));
        if let Some(path) = g.clip.as_deref().filter(|c| !c.invert && !c.path.is_empty()) {
            shown = shown.intersect(path.path.to_bezpath().bounding_box());
        }
        if !shown.is_finite() {
            return Some(Self::WHOLE);
        }
        (shown.width() > 0.0 && shown.height() > 0.0).then(|| Self { x0: shown.x0 / w, y0: shown.y0 / h, x1: shown.x1 / w, y1: shown.y1 / h })
    }

    /// The pixels of an image of `px` that show, with the [`MARGIN`]; `written`: the size it is
    /// downsampled to, when it is. `None` when that is all of them.
    pub(super) fn crop(self, px: (u32, u32), written: Option<(u32, u32)>) -> Option<Crop> {
        if px.0 == 0 || px.1 == 0 {
            return None;
        }
        let span = |from: f64, to: f64, n: u32, written: u32| {
            let margin = MARGIN * f64::from(n) / f64::from(written.max(1));
            let n = f64::from(n);
            let start = (from * n - margin).floor().clamp(0.0, n - 1.0);
            let end = (to * n + margin).ceil().clamp(start + 1.0, n);
            (start as u32, (end - start) as u32)
        };
        let written = written.unwrap_or(px);
        let (x, w) = span(self.x0, self.x1, px.0, written.0);
        let (y, h) = span(self.y0, self.y1, px.1, written.1);
        ((w, h) != px).then_some(Crop { x, y, w, h, full: px })
    }

    /// Part of the content cache key: one file cropped differently is a different image.
    pub(super) fn key(self) -> [u64; 4] {
        [self.x0, self.y0, self.x1, self.y1].map(f64::to_bits)
    }
}

impl Crop {
    /// The size of the part kept, in pixels.
    pub(super) fn size(&self) -> (u32, u32) {
        (self.w, self.h)
    }

    /// The size of the whole image, in pixels.
    pub(super) fn full(&self) -> (u32, u32) {
        self.full
    }

    /// Whether the crop removes enough to write a JPEG again for it.
    pub(super) fn worthwhile(&self) -> bool {
        let area = |(w, h): (u32, u32)| f64::from(w) * f64::from(h);
        area(self.size()) < area(self.full) * (1.0 - WORTHWHILE)
    }

    /// Where the part kept goes when the whole image fills a `w` × `h` box: its offset and size.
    pub(super) fn placed_in(&self, (w, h): (f64, f64)) -> (Affine, (f64, f64)) {
        let (kx, ky) = (w / f64::from(self.full.0), h / f64::from(self.full.1));
        (Affine::translate((f64::from(self.x) * kx, f64::from(self.y) * ky)), (f64::from(self.w) * kx, f64::from(self.h) * ky))
    }

    /// The kept pixels of `samples`, `n` a pixel. `None` when they aren't of an image of this size.
    pub(super) fn samples<T: Copy>(&self, samples: &[T], n: usize) -> Option<Vec<T>> {
        let [x, y, w, h, fw, fh] = [self.x, self.y, self.w, self.h, self.full.0, self.full.1].map(usize::try_from);
        let (x, y, w, h, fw, fh) = (x.ok()?, y.ok()?, w.ok()?, h.ok()?, fw.ok()?, fh.ok()?);
        let row = fw.checked_mul(n)?;
        if row == 0 || samples.len() != row.checked_mul(fh)? {
            return None;
        }
        let mut out = Vec::with_capacity(w.checked_mul(h)?.checked_mul(n)?);
        for r in samples.chunks_exact(row).skip(y).take(h) {
            out.extend_from_slice(r.get(x * n..(x + w) * n)?);
        }
        Some(out)
    }

    pub(super) fn rgba(&self, img: &image::RgbaImage) -> Option<image::RgbaImage> {
        if img.dimensions() != self.full {
            return None;
        }
        image::RgbaImage::from_raw(self.w, self.h, self.samples(img.as_raw(), 4)?)
    }

    pub(super) fn image(&self, img: &image::DynamicImage) -> Option<image::DynamicImage> {
        ((img.width(), img.height()) == self.full).then(|| img.crop_imm(self.x, self.y, self.w, self.h))
    }

    pub(super) fn inks(&self, r: &designcraft_images::CmykRaster) -> Option<designcraft_images::CmykRaster> {
        if (r.width, r.height) != self.full {
            return None;
        }
        let alpha = match &r.alpha {
            Some(a) => Some(self.samples(a, 1)?),
            None => None,
        };
        Some(designcraft_images::CmykRaster { width: self.w, height: self.h, cmyk: self.samples(&r.cmyk, 4)?, alpha })
    }

    /// The kept pixels of the image file `data` as a PNG with the file's own channels, depth and
    /// profile. `None` when the shared codecs can't read it, it is CMYK, or PNG can't hold its samples.
    pub(super) fn png(&self, data: &[u8]) -> Option<Vec<u8>> {
        use craft_image_codecs::SampleType;
        let mut img = craft_image_codecs::decode(data).ok()?;
        if img.dimensions() != self.full || img.layout().is_cmyk() || !matches!(img.sample_type(), SampleType::U8 | SampleType::U16) {
            return None;
        }
        let icc = img.icc.take();
        let (layout, sample) = (img.layout(), img.sample_type());
        let kept = self.samples(img.data(), layout.channels() * sample.bytes())?;
        drop(img);
        let kept = craft_image_codecs::Image::from_raw(self.w, self.h, layout, sample, kept).ok()?.with_icc(icc);
        craft_image_codecs::encode(&kept, craft_image_codecs::Format::Png, &Default::default()).ok()
    }
}

impl Exporter<'_> {
    /// The part of each placed image that shows on `views` (each a spread and the area of it a sheet
    /// shows): the union over every placement drawn there, within its frame's bounds, its clipping
    /// path's and the sheet's area. Empty unless Crop Image Data to Frames is on.
    ///
    /// Images in table cells go in whole.
    pub(super) fn visible_on(&mut self, views: &[(usize, Rect)]) -> HashMap<AssetId, Visible> {
        if !self.opts.crop_to_frames {
            return HashMap::new();
        }
        let doc = self.doc;
        // `None`: placed, but showing nothing.
        let mut parts: HashMap<AssetId, Option<Visible>> = HashMap::new();
        for &(spread, clip) in views {
            self.visit_drawn(&[(spread, clip)], &mut |drawn| {
                let super::walk::DrawnPart::Item(it, xf, _) = drawn else { return };
                let Content::Graphic(g) = &it.content else { return };
                let g = drawn_graphic(it, g, doc);
                let frame = if it.corners.is_none() { it.path.to_bezpath() } else { corners::apply(&it.path, &it.corners) };
                let shown = Visible::of(&g, frame.bounding_box(), xf, clip);
                let part = parts.entry(g.asset).or_default();
                *part = match (*part, shown) {
                    (Some(a), Some(b)) => Some(a.union(b)),
                    (a, b) => a.or(b),
                };
            });
        }
        parts.extend(cell_assets(doc).into_iter().map(|id| (id, Some(Visible::WHOLE))));
        parts.into_iter().map(|(id, part)| (id, part.unwrap_or(Visible::NOTHING))).collect()
    }
}

/// The images in the cells of `doc`'s tables, nested tables and those in notes included.
fn cell_assets(doc: &Document) -> Vec<AssetId> {
    let mut out = Vec::new();
    let mut stories: Vec<&Story> = doc.stories.values().map(|s| &**s).collect();
    while let Some(story) = stories.pop() {
        for cell in story.tables.values().flat_map(|t| &t.cells) {
            out.extend(cell.graphic.as_ref().map(|g| g.asset));
            stories.push(&cell.text);
        }
        stories.extend(story.notes.iter().chain(&story.endnotes).map(|n| &n.text));
    }
    out
}
