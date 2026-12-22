//! Where a page of the print PDF shows photos, so that no trap is made in one or at its edge.
//!
//! The page's paint list says where its images are, placed directly or inside text, tables, parent
//! pages and placed PDFs. An opaque fill painted over one hides it, so what lies on that fill traps
//! again. The marks are coarse: an image takes a pixel more on each side, and a fill a pixel less.
//! Text and strokes over an image don't hide it. An image of one color, as a shadow is, is no photo.

use craft_prepress::flatten::kurbo::{self, Affine, BezPath, PathEl, Point};
use craft_prepress::flatten::pdf::{ReadOptions, read_page};
use craft_prepress::flatten::{BlendMode, FillRule, GroupItem, ImageItem, ImageSpace, Item};
use craft_prepress::{Fallback, Plates};

/// The label of a photo's pixels; [`designcraft_trap`] takes 0 for artwork.
const PHOTO: u16 = 1;

/// How far flattened curves may lie from the true ones, in points.
const TOLERANCE: f64 = 0.02;

/// The photos of a page and the fills that hide parts of them, in painting order.
#[derive(Clone, Debug, Default)]
pub struct Photos {
    layers: Vec<Layer>,
    count: usize,
}

#[derive(Clone, Debug)]
struct Layer {
    photo: bool,
    /// The layer is where all of these are.
    outlines: Vec<Outline>,
    /// The first and the last row line of all outlines, in points.
    top: f64,
    bottom: f64,
}

/// A path's straight pieces, in points from the page's top left corner.
#[derive(Clone, Debug)]
struct Outline {
    lines: Vec<(Point, Point)>,
    rule: FillRule,
}

impl Outline {
    fn new(path: &BezPath, rule: FillRule) -> Self {
        let mut lines = Vec::new();
        let (mut start, mut at) = (Point::ZERO, Point::ZERO);
        kurbo::flatten(path, TOLERANCE, |el| match el {
            PathEl::MoveTo(p) => {
                // An open subpath is filled as if it were closed.
                lines.push((at, start));
                (start, at) = (p, p);
            }
            PathEl::LineTo(p) => {
                lines.push((at, p));
                at = p;
            }
            PathEl::ClosePath => {
                lines.push((at, start));
                at = start;
            }
            PathEl::QuadTo(..) | PathEl::CurveTo(..) => {}
        });
        lines.push((at, start));
        // A level piece crosses no row line.
        lines.retain(|(a, b)| a.y != b.y && [a.x, a.y, b.x, b.y].iter().all(|v| v.is_finite()));
        Self { lines, rule }
    }

    fn rows(&self) -> (f64, f64) {
        self.lines.iter().flat_map(|(a, b)| [a.y, b.y]).fold((f64::INFINITY, f64::NEG_INFINITY), |(top, bottom), y| (top.min(y), bottom.max(y)))
    }

    /// Where the inside crosses the row line at `y`, left to right.
    fn spans(&self, y: f64) -> Vec<(f64, f64)> {
        let mut crossings: Vec<(f64, i32)> = self
            .lines
            .iter()
            .filter(|(a, b)| (a.y <= y) != (b.y <= y))
            .map(|(a, b)| (a.x + (b.x - a.x) * (y - a.y) / (b.y - a.y), if a.y < b.y { 1 } else { -1 }))
            .collect();
        crossings.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut spans = Vec::new();
        let mut winding = 0;
        for (i, (x, turn)) in crossings.iter().enumerate() {
            winding += turn;
            if let Some((next, _)) = crossings.get(i + 1).filter(|_| self.rule.inside(winding)) {
                spans.push((*x, *next));
            }
        }
        spans
    }
}

fn common(a: &[(f64, f64)], b: &[(f64, f64)]) -> Vec<(f64, f64)> {
    a.iter().flat_map(|a| b.iter().map(|b| (a.0.max(b.0), a.1.min(b.1)))).filter(|(from, to)| from < to).collect()
}

impl Layer {
    fn new(photo: bool, outlines: Vec<Outline>) -> Self {
        let rows = outlines.iter().map(Outline::rows);
        let (top, bottom) = rows.fold((f64::NEG_INFINITY, f64::INFINITY), |(top, bottom), (t, b)| (top.max(t), bottom.min(b)));
        Self { photo, outlines, top, bottom }
    }

    fn spans(&self, y: f64) -> Vec<(f64, f64)> {
        let mut outlines = self.outlines.iter();
        let first = outlines.next().map(|o| o.spans(y)).unwrap_or_default();
        outlines.fold(first, |spans, outline| common(&spans, &outline.spans(y)))
    }

    /// Marks the pixels of row `y`, where a point is `scale` pixels.
    fn mark(&self, labels: &mut [u16], y: f64, scale: f64) {
        // The middle of the row and of its neighbours.
        let near = [y - 0.5, y + 0.5, y + 1.5].map(|line| self.spans(line / scale));
        let mut set = |from: f64, to: f64, label: u16| {
            // A cast saturates, and a range past the row's end is cut.
            let (from, to) = (from.max(0.0) as usize, (to.max(0.0) as usize).min(labels.len()));
            if let Some(pixels) = labels.get_mut(from..to) {
                pixels.fill(label);
            }
        };
        if self.photo {
            for (from, to) in near.iter().flatten() {
                set((from * scale).floor() - 1.0, (to * scale).ceil() + 1.0, PHOTO);
            }
        } else {
            let [above, here, below] = &near;
            for (from, to) in common(&common(above, here), below) {
                set((from * scale).ceil() + 1.0, (to * scale).floor() - 1.0, 0);
            }
        }
    }
}

impl Photos {
    /// The photos of page `page` (from 0) of `pdf`, separated with `fallback`; or why they can't be told.
    pub fn read(pdf: &[u8], page: usize, fallback: Fallback) -> Result<Self, String> {
        let options = ReadOptions { fallback, ..ReadOptions::default() };
        let (list, report) = read_page(pdf, page, &options).map_err(|e| e.to_string())?;
        if report.unreadable_images > 0 {
            return Err("it has images that can't be read".into());
        }
        let mut photos = Self::default();
        photos.add(&list.items, &mut Vec::new(), true);
        Ok(photos)
    }

    /// `items` inside the outlines `clips`; `opaque` when they hide what is under them.
    fn add(&mut self, items: &[Item], clips: &mut Vec<Outline>, opaque: bool) {
        for item in items {
            match item {
                Item::Image(image) if is_photo(image) => {
                    let square = kurbo::Shape::to_path(&kurbo::Rect::new(0.0, 0.0, 1.0, 1.0), TOLERANCE);
                    self.push(true, &on_page(image.transform, square), FillRule::NonZero, clips);
                    self.count += 1;
                }
                // Before the first photo there is nothing to hide.
                Item::Fill(fill) if opaque && self.count > 0 && !fill.overprint.fill => self.push(false, &fill.path, fill.rule, clips),
                Item::Group(group) => {
                    let clip = group.clip.as_ref().map(|clip| Outline::new(clip, group.clip_rule));
                    let clipped = clip.is_some();
                    clips.extend(clip);
                    self.add(&group.children, clips, opaque && is_plain(group));
                    if clipped {
                        clips.pop();
                    }
                }
                Item::Image(_) | Item::Fill(_) | Item::Text(_) => {}
            }
        }
    }

    fn push(&mut self, photo: bool, path: &BezPath, rule: FillRule, clips: &[Outline]) {
        let outlines = std::iter::once(Outline::new(path, rule)).chain(clips.iter().cloned()).collect();
        self.layers.push(Layer::new(photo, outlines));
    }

    /// How many photos the page shows.
    pub fn count(&self) -> usize {
        self.count
    }

    /// The labels of the rows of `plates`, which start at page row `top`; `None` for a page without photos.
    pub fn labels(&self, plates: &Plates, top: u32) -> Option<Vec<u16>> {
        if self.count == 0 {
            return None;
        }
        let width = plates.width as usize;
        let scale = f64::from(plates.dpi) / 72.0;
        let mut labels = vec![0; width * plates.height as usize];
        for (row, labels) in labels.chunks_mut(width.max(1)).enumerate() {
            let y = f64::from(top) + row as f64;
            // A layer marks at most a row past its own.
            let near = |layer: &&Layer| layer.top * scale < y + 2.0 && layer.bottom * scale > y - 1.0;
            self.layers.iter().filter(near).for_each(|layer| layer.mark(labels, y, scale));
        }
        Some(labels)
    }
}

fn on_page(transform: Affine, path: BezPath) -> BezPath {
    transform * path
}

fn is_plain(group: &GroupItem) -> bool {
    group.opacity >= 1.0 && group.blend == BlendMode::Normal && group.mask.is_none()
}

/// Whether the image has more than one color.
fn is_photo(image: &ImageItem) -> bool {
    let components = match &image.space {
        ImageSpace::Gray => 1,
        ImageSpace::Rgb => 3,
        ImageSpace::Cmyk => 4,
        ImageSpace::Inks(inks) => inks.len().max(1),
    };
    let mut pixels = image.samples.chunks_exact(components);
    pixels.next().is_some_and(|first| pixels.any(|pixel| pixel != first))
}

#[cfg(test)]
mod tests {
    use craft_prepress::{Options, plates};

    use super::*;

    /// A 40 pt page, 1 pixel a point, with a photo from (10, 22) to (30, 36) counted from the top left, an image of a
    /// single colour, and `content` after them.
    fn marks(content: &str) -> (Vec<u16>, usize) {
        let content = format!("q 20 0 0 14 10 4 cm /Photo Do Q q 6 0 0 6 32 32 cm /Flat Do Q {content}");
        let image = |id: u32, data: &str| {
            format!(
                "{id} 0 obj << /Type /XObject /Subtype /Image /Width 2 /Height 1 /BitsPerComponent 8 /ColorSpace /DeviceGray /Filter /ASCIIHexDecode /Length {} >> stream\n{data}\nendstream endobj\n",
                data.len()
            )
        };
        let pdf = format!(
            "%PDF-1.7\n1 0 obj << /Type /Catalog /Pages 2 0 R >> endobj\n2 0 obj << /Type /Pages /Kids [3 0 R] /Count 1 >> endobj\n\
             3 0 obj << /Type /Page /Parent 2 0 R /MediaBox [0 0 40 40] /Contents 4 0 R /Resources << /XObject << /Photo 5 0 R /Flat 6 0 R >> >> >> endobj\n\
             4 0 obj << /Length {} >> stream\n{content}\nendstream endobj\n{}{}trailer << /Root 1 0 R >>\n%%EOF",
            content.len(),
            image(5, "20E0>"),
            image(6, "8080>")
        );
        let photos = Photos::read(pdf.as_bytes(), 0, Fallback::default()).unwrap();
        let page = plates(pdf.as_bytes(), 0, 72.0, &Options::default()).unwrap();
        (photos.labels(&page, 0).unwrap(), photos.count())
    }

    #[test]
    fn a_photo_is_marked_and_an_opaque_box_on_it_is_not() {
        let at = |marks: &[u16], x: usize, y: usize| marks[y * 40 + x];
        let (alone, count) = marks("");
        assert_eq!(count, 1, "an image of one colour is no photo");
        assert!([(20, 29), (9, 29), (30, 29), (20, 21), (20, 36)].iter().all(|(x, y)| at(&alone, *x, *y) == PHOTO), "with a pixel on each side");
        assert!([(5, 29), (20, 15), (20, 38), (35, 5)].iter().all(|(x, y)| at(&alone, *x, *y) == 0));

        let (boxed, _) = marks("0 0 1 0 k 15 6 10 8 re f");
        assert_eq!(at(&boxed, 20, 30), 0, "inside the box");
        assert!(at(&boxed, 15, 30) == PHOTO && at(&boxed, 20, 26) == PHOTO, "not at its edge");
        let (clipped, _) = marks("0 0 1 0 k q 15 6 5 8 re W n 15 6 10 8 re f Q");
        assert!(at(&clipped, 17, 30) == 0 && at(&clipped, 23, 30) == PHOTO, "only where the clip shows the box");
    }
}
