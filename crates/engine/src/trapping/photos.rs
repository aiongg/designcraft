//! Which image each pixel of a page of the print PDF shows, for the rules a trap preset has for images.
//!
//! The page's paint list says where its images are, placed directly or inside text, tables, parent
//! pages and placed PDFs, and what is painted over them. A pixel shows an image when its middle does and no
//! opaque fill, stroke or text is over it there. What is over an image without hiding it, transparent or
//! overprinting, is part of the image. An image of one color, as a shadow is, counts as artwork, and so does one
//! printed only in inks that trapping looks through, such as a varnish: what is under it stays what it was.
//!
//! The document tells which images have one bit per pixel ([`Sheet::images`]), as the list doesn't. A placed 1-bit image,
//! and a greyscale one with a swatch, is not an image in that list but an ink color painted through a mask, as a feathered
//! shape is; the document tells these apart too. Such a 1-bit image is where it has ink, and its white shows what is under
//! it. One whose file has a palette, as a BMP has, is painted as an image, and its white is opaque. An image inside a placed
//! PDF is never known as a 1-bit one.

use std::sync::Arc;

use craft_prepress::flatten::kurbo::{self, Affine, BezPath, PathEl, Point};
use craft_prepress::flatten::pdf::{ReadOptions, read_page};
use craft_prepress::flatten::{BlendMode, FillItem, FillRule, GroupItem, ImageItem, ImageSpace, Item, MaskKind, Paint};
use craft_prepress::{Fallback, InkColor, InkId, Plates};
use designcraft_doc::Document;
use designcraft_pdf::SheetImage;

use super::plates::{Sheet, clear_inks};

/// The label of images past the last number: [`designcraft_trap`] traps them as artwork, whose label is 0.
const TOO_MANY: u16 = u16::MAX;

/// How far flattened curves may lie from the true ones, in points.
const TOLERANCE: f64 = 0.02;

/// How far the corners of an image in the PDF may lie from where the document has them, in points.
const SAME_PLACE: f64 = 0.05;

/// The images of a page and what hides parts of them, in painting order.
#[derive(Clone, Debug, Default)]
pub struct Photos {
    layers: Vec<Layer>,
    /// How many images there are. Their labels count from 1.
    count: usize,
    /// The labels of the 1-bit images.
    one_bit: Vec<u16>,
    /// Which of the page's inks trapping looks through.
    clear: Vec<bool>,
    /// The document's images that haven't been met yet, in painting order.
    placed: Vec<Placed>,
}

/// An image of the document.
#[derive(Clone, Copy, Debug)]
struct Placed {
    /// In points from the page's top left corner.
    corners: [Point; 4],
    one_bit: bool,
    /// The page paints it through a mask.
    inked: bool,
}

impl Placed {
    /// Whether `path` is the outline of the whole image.
    fn is_outlined_by(&self, path: &BezPath) -> bool {
        let points: Option<Vec<Point>> = path
            .elements()
            .iter()
            .filter(|el| !matches!(el, PathEl::ClosePath))
            .map(|el| match el {
                PathEl::MoveTo(p) | PathEl::LineTo(p) => Some(*p),
                _ => None,
            })
            .take(6)
            .collect();
        let near = |a: &Point, b: &Point| (*a - *b).hypot() <= SAME_PLACE;
        points.is_some_and(|points| {
            points.len() < 6
                && points.iter().all(|p| self.corners.iter().any(|c| near(p, c)))
                && self.corners.iter().all(|c| points.iter().any(|p| near(p, c)))
        })
    }
}

/// Where a 1-bit image has ink.
#[derive(Clone, Debug)]
struct Bits {
    /// 255 is ink. A reduced image has values between.
    samples: Arc<[u8]>,
    size: (u32, u32),
    /// From the page to the samples.
    to_samples: Affine,
}

impl Bits {
    fn new(mask: &ImageItem) -> Self {
        let scale = Affine::scale_non_uniform(f64::from(mask.size.0), f64::from(mask.size.1));
        Self { samples: mask.samples.clone(), size: mask.size, to_samples: scale * mask.transform.inverse() }
    }

    fn has_ink(&self, at: Point) -> bool {
        let at = self.to_samples * at;
        // A cast saturates, and NaN is 0.
        let place = |v: f64, count: u32| (v as usize).min((count as usize).saturating_sub(1));
        let index = place(at.y, self.size.1) * self.size.0 as usize + place(at.x, self.size.0);
        self.samples.get(index).is_some_and(|v| *v >= 128)
    }
}

#[derive(Clone, Debug)]
struct Layer {
    /// The image's label; 0 for what hides the images under it.
    label: u16,
    /// The layer is where all of these are.
    outlines: Vec<Outline>,
    /// What holds the layer, in points.
    bounds: kurbo::Rect,
    /// The layer is only where these have ink.
    bits: Option<Bits>,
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

    fn bounds(&self) -> kurbo::Rect {
        let points = self.lines.iter().flat_map(|(a, b)| [*a, *b]);
        points.map(|p| kurbo::Rect::from_points(p, p)).reduce(|all, p| all.union(p)).unwrap_or_default()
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
    fn new(label: u16, outlines: Vec<Outline>, bits: Option<Bits>) -> Self {
        let bounds = outlines.iter().map(Outline::bounds).reduce(|all, outline| all.intersect(outline)).unwrap_or_default();
        Self { label, outlines, bounds, bits }
    }

    fn spans(&self, y: f64) -> Vec<(f64, f64)> {
        let mut outlines = self.outlines.iter();
        let first = outlines.next().map(|o| o.spans(y)).unwrap_or_default();
        outlines.fold(first, |spans, outline| common(&spans, &outline.spans(y)))
    }

    /// Labels the pixels of row `y` whose middle the layer covers, where a point is `scale` pixels.
    fn mark(&self, labels: &mut [u16], y: f64, scale: f64) {
        for (from, to) in self.spans((y + 0.5) / scale) {
            // The first pixel whose middle isn't left of the edge. A cast saturates, and a range past the row's end is cut.
            let pixel = |x: f64| ((x * scale - 0.5).ceil().max(0.0) as usize).min(labels.len());
            let (from, to) = (pixel(from), pixel(to));
            let Some(pixels) = labels.get_mut(from..to) else { continue };
            match &self.bits {
                None => pixels.fill(self.label),
                Some(bits) => {
                    let middle = |x: usize| Point::new((x as f64 + 0.5) / scale, (y + 0.5) / scale);
                    let inked = pixels.iter_mut().zip(from..).filter(|(_, x)| bits.has_ink(middle(*x)));
                    inked.for_each(|(pixel, _)| *pixel = self.label);
                }
            }
        }
    }
}

impl Photos {
    /// The images of page `page` (from 0) of `pdf`, which shows `sheet` of `doc` and is separated with `fallback`; or why
    /// they can't be told.
    pub fn read(doc: &Document, sheet: &Sheet, pdf: &[u8], page: usize, fallback: Fallback) -> Result<Self, String> {
        let options = ReadOptions { fallback, ..ReadOptions::default() };
        let (list, report) = read_page(pdf, page, &options).map_err(|e| e.to_string())?;
        if report.unreadable_images > 0 {
            return Err("it has images that can't be read".into());
        }
        let on_page = |p: designcraft_geom::Point| Point::new(p.x - sheet.origin.x, p.y - sheet.origin.y);
        let placed = |image: &SheetImage| Placed { corners: image.corners.map(on_page), one_bit: image.one_bit, inked: image.inked };
        let mut photos = Self { clear: clear_inks(doc, &list.inks), placed: sheet.images.iter().map(placed).collect(), ..Self::default() };
        photos.add(&list.items, &mut Vec::new(), true);
        photos.placed = Vec::new();
        Ok(photos)
    }

    /// `items` inside the outlines `clips`; `opaque` when they hide what is under them.
    fn add(&mut self, items: &[Item], clips: &mut Vec<Outline>, opaque: bool) {
        for item in items {
            match item {
                Item::Image(image) => self.add_image(image, clips, opaque),
                Item::Fill(fill) if opaque && !fill.overprint.fill => self.hide(&fill.path, fill.rule, clips, None),
                Item::Text(text) if opaque && !text.overprint.fill => self.hide(&text.outlines, FillRule::NonZero, clips, None),
                Item::Group(group) => {
                    if let Some((one_bit, fill, mask)) = self.take_inked(group) {
                        let opaque = opaque && group.opacity >= 1.0 && group.blend == BlendMode::Normal;
                        self.add_inked(one_bit, fill, mask, clips, opaque);
                        continue;
                    }
                    let clip = group.clip.as_ref().map(|clip| Outline::new(clip, group.clip_rule));
                    let clipped = clip.is_some();
                    clips.extend(clip);
                    self.add(&group.children, clips, opaque && is_plain(group));
                    if clipped {
                        clips.pop();
                    }
                }
                Item::Fill(_) | Item::Text(_) => {}
            }
        }
    }

    fn add_image(&mut self, image: &ImageItem, clips: &[Outline], opaque: bool) {
        let square = image.transform * kurbo::Shape::to_path(&kurbo::Rect::new(0.0, 0.0, 1.0, 1.0), TOLERANCE);
        let is_clear = matches!(&image.space, ImageSpace::Inks(inks) if self.are_clear(inks.iter()));
        // A 1-bit image is one in any case, also when every pixel is black.
        let one_bit = self.take(&square, false).unwrap_or(false);
        if is_clear || (!one_bit && is_flat(image)) {
            // Artwork, which hides the images under it when nothing shows through it.
            if opaque && image.smask.is_none() && !image.overprint.fill {
                self.hide(&square, FillRule::NonZero, clips, None);
            }
            return;
        }
        self.show(one_bit, outlines(&square, FillRule::NonZero, clips), None);
    }

    /// Whether the document's next image with the outline `path` is a 1-bit one; `None` when it has none there that is
    /// painted this way.
    fn take(&mut self, path: &BezPath, inked: bool) -> Option<bool> {
        let at = self.placed.iter().position(|image| image.inked == inked && image.is_outlined_by(path))?;
        Some(self.placed.remove(at).one_bit)
    }

    /// Whether `group` paints one of the document's images through a mask: whether that is a 1-bit one, its paint and its mask.
    fn take_inked<'a>(&mut self, group: &'a GroupItem) -> Option<(bool, &'a FillItem, &'a ImageItem)> {
        let mask = group.mask.as_ref().filter(|mask| mask.kind == MaskKind::Luminosity && mask.transfer.is_none())?;
        let Item::Fill(fill) = only(&group.children)? else { return None };
        let Item::Image(image) = only(&mask.group.children)? else { return None };
        if image.space != ImageSpace::Gray {
            return None;
        }
        Some((self.take(&fill.path, true)?, fill, image))
    }

    /// An image that is `fill` through `mask`. The white of a greyscale one is a fill of its own before it.
    fn add_inked(&mut self, one_bit: bool, fill: &FillItem, mask: &ImageItem, clips: &[Outline], opaque: bool) {
        let bits = one_bit.then(|| Bits::new(mask));
        let is_clear = matches!(&fill.paint, Paint::Solid(InkColor::Tints(tints)) if self.are_clear(tints.iter().map(|(ink, _)| ink)));
        if is_clear || (!one_bit && is_flat(mask)) {
            if opaque && !fill.overprint.fill {
                self.hide(&fill.path, fill.rule, clips, bits);
            }
            return;
        }
        self.show(one_bit, outlines(&fill.path, fill.rule, clips), bits);
    }

    /// Adds an image and gives it the next label.
    fn show(&mut self, one_bit: bool, outlines: Vec<Outline>, bits: Option<Bits>) {
        self.count += 1;
        let label = u16::try_from(self.count).unwrap_or(TOO_MANY);
        self.layers.push(Layer::new(label, outlines, bits));
        if one_bit && label != TOO_MANY {
            self.one_bit.push(label);
        }
    }

    /// Whether trapping looks through all of `inks`.
    fn are_clear<'a>(&self, mut inks: impl Iterator<Item = &'a InkId>) -> bool {
        inks.all(|ink| self.clear.get(ink.index()) == Some(&true))
    }

    /// Notes what hides the images it is painted over; nothing where there is none.
    fn hide(&mut self, path: &BezPath, rule: FillRule, clips: &[Outline], bits: Option<Bits>) {
        let over = |bounds: kurbo::Rect| self.layers.iter().any(|layer| layer.label != 0 && meets(layer.bounds, bounds));
        // Its control points' box first, which takes no flattening.
        if self.count == 0 || !over(path.control_box()) {
            return;
        }
        let layer = Layer::new(0, outlines(path, rule, clips), bits);
        if over(layer.bounds) {
            self.layers.push(layer);
        }
    }

    /// How many images the page shows, those that count as artwork left out.
    pub fn count(&self) -> usize {
        self.count
    }

    /// The labels of the 1-bit images.
    pub fn one_bit(&self) -> &[u16] {
        &self.one_bit
    }

    /// The labels of the rows of `plates`, which start at page row `top`; `None` for a page without images.
    pub fn labels(&self, plates: &Plates, top: u32) -> Option<Vec<u16>> {
        if self.count == 0 {
            return None;
        }
        let width = plates.width as usize;
        let scale = f64::from(plates.dpi) / 72.0;
        let mut labels = vec![0; width * plates.height as usize];
        for (row, labels) in labels.chunks_mut(width.max(1)).enumerate() {
            let y = f64::from(top) + row as f64;
            let near = |layer: &&Layer| layer.bounds.y0 * scale < y + 1.0 && layer.bounds.y1 * scale > y;
            self.layers.iter().filter(near).for_each(|layer| layer.mark(labels, y, scale));
        }
        Some(labels)
    }
}

fn outlines(path: &BezPath, rule: FillRule, clips: &[Outline]) -> Vec<Outline> {
    std::iter::once(Outline::new(path, rule)).chain(clips.iter().cloned()).collect()
}

fn meets(a: kurbo::Rect, b: kurbo::Rect) -> bool {
    a.x0 < b.x1 && b.x0 < a.x1 && a.y0 < b.y1 && b.y0 < a.y1
}

fn is_plain(group: &GroupItem) -> bool {
    group.opacity >= 1.0 && group.blend == BlendMode::Normal && group.mask.is_none()
}

/// The one item that `items` come to, inside any groups that do no more than clip.
fn only(items: &[Item]) -> Option<&Item> {
    match items {
        [Item::Group(group)] if is_plain(group) => only(&group.children),
        [item] => Some(item),
        _ => None,
    }
}

/// Whether the image has no more than one color.
fn is_flat(image: &ImageItem) -> bool {
    let components = match &image.space {
        ImageSpace::Gray => 1,
        ImageSpace::Rgb => 3,
        ImageSpace::Cmyk => 4,
        ImageSpace::Inks(inks) => inks.len().max(1),
    };
    let mut pixels = image.samples.chunks_exact(components);
    pixels.next().is_none_or(|first| pixels.all(|pixel| pixel == first))
}

#[cfg(test)]
mod tests {
    use craft_prepress::flatten::Mask;
    use craft_prepress::{Conversion, InkSet, Options, Overprint, Process, plates};
    use designcraft_doc::build::NewDocument;
    use designcraft_doc::inks::InkType;
    use designcraft_geom::{Point as At, Rect};

    use super::*;
    use crate::trapping::plates::{BandTrapper, Sheet};
    use crate::trapping::{Effective, Placement, SheetArea, TrapSettings};

    /// A 40 pt page with a photo from (10, 22) to (30, 36) counted from the top left, `more` after it. `/Two` is an image with
    /// two colours, `/Flat` one with a single one and `/Coat` one in the spot ink Gloss; `/Over gs` turns overprint on.
    fn page(more: &str) -> Vec<u8> {
        let content = format!("q 20 0 0 14 10 4 cm /Photo Do Q {more}");
        let gloss = "[/Separation /Gloss /DeviceCMYK << /FunctionType 2 /Domain [0 1] /C0 [0 0 0 0] /C1 [0 0 0 0.1] /N 1 >>]";
        let image = |id: u32, space: &str, data: &str| {
            format!(
                "{id} 0 obj << /Type /XObject /Subtype /Image /Width {} /Height 1 /BitsPerComponent 8 /ColorSpace {space} /Filter /ASCIIHexDecode /Length {} >> stream\n{data}\nendstream endobj\n",
                data.len() / 2,
                data.len()
            )
        };
        let gray = "/DeviceGray";
        let images = [image(5, gray, "602040>"), image(6, gray, "00FF>"), image(7, gray, "8080>"), image(8, gloss, "FF80C0>")].concat();
        format!(
            "%PDF-1.7\n1 0 obj << /Type /Catalog /Pages 2 0 R >> endobj\n2 0 obj << /Type /Pages /Kids [3 0 R] /Count 1 >> endobj\n\
             3 0 obj << /Type /Page /Parent 2 0 R /MediaBox [0 0 40 40] /Contents 4 0 R /Resources << /XObject << /Photo 5 0 R /Two 6 0 R /Flat 7 0 R /Coat 8 0 R >> /ExtGState << /Over << /OP true /op true >> >> >> >> endobj\n\
             4 0 obj << /Length {} >> stream\n{content}\nendstream endobj\n{images}trailer << /Root 1 0 R >>\n%%EOF",
            content.len(),
        )
        .into_bytes()
    }

    fn blank() -> Document {
        Document::new(&NewDocument::default())
    }

    fn sheet() -> Sheet {
        Sheet { areas: Vec::new(), origin: At::ZERO, size: (40.0, 40.0), images: Vec::new() }
    }

    /// The labels at one pixel a point.
    fn labels(more: &str) -> Vec<u16> {
        labels_in(&blank(), more)
    }

    fn labels_in(doc: &Document, more: &str) -> Vec<u16> {
        let pdf = page(more);
        let plates = plates(&pdf, 0, 72.0, &Options::default()).unwrap();
        Photos::read(doc, &sheet(), &pdf, 0, Fallback::default()).unwrap().labels(&plates, 0).unwrap()
    }

    #[test]
    fn each_image_is_numbered_where_it_shows_and_what_hides_it_is_artwork() {
        let at = |labels: &[u16], x: usize, y: usize| labels[y * 40 + x];
        let alone = labels("");
        assert!([(10, 22), (29, 35), (20, 29)].iter().all(|(x, y)| at(&alone, *x, *y) == 1));
        assert!([(9, 29), (30, 29), (20, 21), (20, 36), (20, 10)].iter().all(|(x, y)| at(&alone, *x, *y) == 0));

        let boxed = labels("0 0 1 0 k 15 6 10 8 re f");
        assert!(at(&boxed, 15, 26) == 0 && at(&boxed, 24, 33) == 0 && at(&boxed, 14, 30) == 1 && at(&boxed, 25, 30) == 1, "an opaque box");
        let line = labels("0 0 0 1 K 2 w 0 11 m 40 11 l S");
        assert!(at(&line, 20, 28) == 0 && at(&line, 20, 29) == 0 && at(&line, 20, 27) == 1 && at(&line, 20, 30) == 1, "a stroke");
        let clipped = labels("0 0 1 0 k q 15 6 5 8 re W n 15 6 10 8 re f Q");
        assert!(at(&clipped, 17, 30) == 0 && at(&clipped, 23, 30) == 1, "only where the clip shows the box");
        let flat = labels("q 10 0 0 8 15 6 cm /Flat Do Q");
        assert_eq!(at(&flat, 20, 30), 0, "an image of one colour is artwork");
        let second = labels("q 10 0 0 8 25 6 cm /Two Do Q");
        assert!(at(&second, 24, 30) == 1 && at(&second, 26, 30) == 2 && at(&second, 33, 30) == 2, "another image has its own number");
        let two = Photos::read(&blank(), &sheet(), &page("q 10 0 0 8 25 6 cm /Two Do Q"), 0, Fallback::default()).unwrap();
        assert!(two.count() == 2 && two.one_bit().is_empty(), "two colours don't make it a 1-bit image");
    }

    #[test]
    fn an_image_in_an_ink_trapping_looks_through_leaves_what_is_under_it_as_it_was() {
        let (over, knocking_out) = ("/Over gs q 10 0 0 8 25 6 cm /Coat Do Q", "q 10 0 0 8 25 6 cm /Coat Do Q");
        let at = |labels: &[u16], x: usize| labels[30 * 40 + x];
        let ordinary = labels(over);
        assert!(at(&ordinary, 26) == 2 && at(&ordinary, 33) == 2, "an ordinary spot ink makes it an image like any other");

        let mut doc = blank();
        doc.inks.set("Gloss", |ink| ink.ink_type = Some(InkType::Transparent));
        assert_eq!(labels_in(&doc, over), labels(""), "neither the photo's part under it nor the paper beside it changes");
        let knocked_out = labels_in(&doc, knocking_out);
        assert!(at(&knocked_out, 24) == 1 && at(&knocked_out, 26) == 0 && at(&knocked_out, 33) == 0, "no photo is left where it knocks out");
    }

    /// A cyan box right of the photo, and a yellow one on it: what the preset says of objects and images decides their edges.
    #[test]
    fn the_presets_image_settings_decide_the_edges_of_a_photo_and_of_what_lies_on_it() {
        let pdf = page("1 0 0 0 k 30 4 10 14 re f 0 0 1 0 k 14 8 8 6 re f");
        let doc = blank();
        let trapped = |objects_to_images, placement| {
            let settings = TrapSettings { width_default: 2.0, width_black: 2.0, objects_to_images, placement, ..TrapSettings::default() };
            let effective = Effective { preset: "P".into(), settings: Some(settings), fault: None, default_unreadable: false };
            let areas = vec![SheetArea { page: 1, rect: Rect::new(0.0, 0.0, 40.0, 40.0), effective }];
            let sheet = Sheet { areas, origin: At::ZERO, size: (40.0, 40.0), images: Vec::new() };
            let page = plates(&pdf, 0, 72.0, &Options::default()).unwrap();
            let mut planes = vec![Vec::new(); page.planes.len()];
            let band = craft_prepress::Band { top: 0, page_height: page.height, plates: page };
            let mut step = BandTrapper::new(&doc, &sheet, Photos::read(&doc, &sheet, &pdf, 0, Fallback::default()).unwrap());
            step.band(&band, |rows| {
                planes.iter_mut().zip(&rows.plates.planes).for_each(|(plane, rows)| plane.extend_from_slice(rows));
                Ok(())
            })
            .unwrap();
            (band.plates.planes, planes)
        };
        let (before, off) = trapped(false, Placement::Choke);
        assert_eq!(off, before, "no traps between objects and images");
        let (_, choke) = trapped(true, Placement::Choke);
        let ink = |planes: &[Vec<u8>], ink: Process, x: usize| planes[ink.index()][29 * 40 + x];
        assert!([28, 29].iter().all(|x| ink(&choke, Process::Cyan, *x) > 250) && ink(&choke, Process::Cyan, 27) == 0, "the box runs into the photo");
        assert!([12, 13].iter().all(|x| ink(&choke, Process::Yellow, *x) > 250) && ink(&choke, Process::Yellow, 11) == 0, "also one on it");
        assert_eq!(choke[Process::Black.index()], before[Process::Black.index()], "the photo stays as it is");
    }

    const SIDE: usize = 24;

    /// What a random page is made of, each in a square of 8 cells a side, from its top left corner in pixels.
    #[derive(Clone, Copy, Debug, PartialEq)]
    enum Kind {
        Box,
        Photo,
        /// Eight bits a pixel, and only two colours.
        TwoColours,
        Flat,
        OneBit,
        /// A 1-bit image without a white pixel.
        AllBlack,
        /// A 1-bit image whose file has a palette, which is painted as an image.
        Palette,
        /// The same with a single color.
        FlatPalette,
        /// A greyscale image with a swatch.
        Tinted,
        /// A shape through a mask that the document doesn't know as an image, as a feathered frame is.
        Feathered,
    }

    const KINDS: [Kind; 10] = [
        Kind::Box,
        Kind::Photo,
        Kind::TwoColours,
        Kind::Flat,
        Kind::OneBit,
        Kind::AllBlack,
        Kind::Palette,
        Kind::FlatPalette,
        Kind::Tinted,
        Kind::Feathered,
    ];

    /// What cell (`x`, `y`) of the figure `seed` has: its darkness.
    fn cell(kind: Kind, seed: u64, x: usize, y: usize) -> u8 {
        let n = (seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) >> ((x + 8 * y) % 53)) as usize;
        match kind {
            Kind::Photo | Kind::Tinted => [40, 120, 200][(x + y) % 3],
            Kind::TwoColours | Kind::Palette => {
                if (x + y).is_multiple_of(2) {
                    0
                } else {
                    255
                }
            }
            // The corners differ, so that a turned image is noticed.
            Kind::OneBit | Kind::Feathered => {
                if (x, y) == (0, 0) || ((x, y) != (7, 0) && n % 2 == 1) {
                    255
                } else {
                    0
                }
            }
            Kind::Box | Kind::Flat | Kind::AllBlack | Kind::FlatPalette => 255,
        }
    }

    /// Random pages of every kind of image over and under each other, turned, clipped and in groups, against a model that
    /// asks of each pixel what is on top there.
    #[test]
    fn generated_pages_have_the_labels_a_pixel_by_pixel_model_gives() {
        let mut state = 7_u64;
        let mut next = |below: usize| {
            state = state.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            ((state >> 33) as usize) % below
        };
        let mut seen = [0_usize; KINDS.len()];
        for page in 0..400 {
            let mut items = Vec::new();
            let mut photos = Photos::default();
            let mut expected = vec![0_u16; SIDE * SIDE];
            let (mut count, mut one_bit) = (0_u16, Vec::new());
            for _ in 0..1 + next(5) {
                let at = next(KINDS.len());
                let (kind, seed, scale) = (KINDS[at], next(1 << 30) as u64, 1 + next(2));
                let (left, top, turn) = (next(SIDE - 4), next(SIDE - 4), next(8));
                let clip = (next(3) == 0).then(|| (next(SIDE), next(SIDE), 4 + next(12), 4 + next(12)));
                let side = 8 * scale;
                // From the image's unit square to the page: turned by quarters, and mirrored from the fourth on.
                let mut to_page = Affine::translate((-0.5, -0.5));
                if turn >= 4 {
                    to_page = Affine::scale_non_uniform(-1.0, 1.0) * to_page;
                }
                to_page = [
                    Affine::IDENTITY,
                    Affine::new([0.0, 1.0, -1.0, 0.0, 0.0, 0.0]),
                    Affine::scale(-1.0),
                    Affine::new([0.0, -1.0, 1.0, 0.0, 0.0, 0.0]),
                ][turn % 4]
                    * to_page;
                // A feathered shape where an image is would be taken for it.
                let off = if kind == Kind::Feathered { 0.3 } else { 0.0 };
                let middle = (left as f64 + side as f64 / 2.0 + off, top as f64 + side as f64 / 2.0 + off);
                to_page = Affine::translate(middle) * Affine::scale(side as f64) * to_page;

                let samples: Vec<u8> = (0..64).map(|i| cell(kind, seed, i % 8, i / 8)).collect();
                let image = ImageItem {
                    space: ImageSpace::Gray,
                    size: (8, 8),
                    samples: samples.into(),
                    transform: to_page,
                    smask: None,
                    overprint: Overprint::default(),
                    jpeg: None,
                };
                let square = to_page * kurbo::Shape::to_path(&kurbo::Rect::new(0.0, 0.0, 1.0, 1.0), TOLERANCE);
                let fill = Item::Fill(FillItem {
                    path: square.clone(),
                    rule: FillRule::NonZero,
                    paint: Paint::Solid(InkColor::Tints(vec![(InkId::process(Process::Cyan), 1.0)])),
                    overprint: Overprint::default(),
                });
                let group = |children: Vec<Item>| GroupItem {
                    opacity: 1.0,
                    blend: BlendMode::Normal,
                    isolated: true,
                    knockout: false,
                    clip: None,
                    clip_rule: FillRule::NonZero,
                    mask: None,
                    actual_text: None,
                    children,
                };
                // The document's corners start anywhere, a hair off.
                let corners =
                    [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)].map(|(x, y)| to_page * Point::new(x, y) + kurbo::Vec2::new(0.01, -0.01));
                let is_one_bit = matches!(kind, Kind::OneBit | Kind::AllBlack | Kind::Palette | Kind::FlatPalette);
                let inked = matches!(kind, Kind::OneBit | Kind::AllBlack | Kind::Tinted);
                if !matches!(kind, Kind::Box | Kind::Feathered) {
                    photos.placed.push(Placed { corners, one_bit: is_one_bit, inked });
                }
                let mut drawn = match kind {
                    Kind::Box => vec![fill],
                    Kind::Photo | Kind::TwoColours | Kind::Flat | Kind::Palette | Kind::FlatPalette => vec![Item::Image(image)],
                    Kind::OneBit | Kind::AllBlack | Kind::Tinted | Kind::Feathered => {
                        let mask = Mask {
                            kind: MaskKind::Luminosity,
                            group: group(vec![Item::Group(group(vec![Item::Image(image)]))]),
                            backdrop: None,
                            transfer: None,
                        };
                        let masked = Item::Group(GroupItem { mask: Some(Box::new(mask)), ..group(vec![Item::Group(group(vec![fill.clone()]))]) });
                        if kind == Kind::Tinted { vec![fill, masked] } else { vec![masked] }
                    }
                };
                if let Some((x, y, w, h)) = clip {
                    let path = kurbo::Shape::to_path(&kurbo::Rect::new(x as f64, y as f64, (x + w) as f64, (y + h) as f64), TOLERANCE);
                    drawn = vec![Item::Group(GroupItem { clip: Some(path), ..group(drawn) })];
                }
                items.extend(drawn);

                let is_image = !matches!(kind, Kind::Box | Kind::Flat | Kind::Feathered);
                count += u16::from(is_image);
                if is_one_bit {
                    one_bit.push(count);
                }
                for (i, label) in expected.iter_mut().enumerate() {
                    let (x, y) = (i % SIDE, i / SIDE);
                    let shown = clip.is_none_or(|(cx, cy, w, h)| (cx..cx + w).contains(&x) && (cy..cy + h).contains(&y));
                    if !shown || kind == Kind::Feathered || !(left..left + side).contains(&x) || !(top..top + side).contains(&y) {
                        continue;
                    }
                    // The cell under the pixel, turned back by hand.
                    let (mut u, mut v) = ((x - left) / scale, (y - top) / scale);
                    for _ in 0..turn % 4 {
                        (u, v) = (v, 7 - u);
                    }
                    if turn >= 4 {
                        u = 7 - u;
                    }
                    if !(is_one_bit && inked) || cell(kind, seed, u, v) == 255 {
                        *label = if is_image { count } else { 0 };
                        seen[at] += 1;
                    }
                }
            }
            photos.add(&items, &mut Vec::new(), true);
            let plates = Plates {
                inks: InkSet::new(),
                unseparated: Vec::new(),
                width: SIDE as u32,
                height: SIDE as u32,
                dpi: 72.0,
                conversion: Conversion::DeviceFormulas,
                planes: Vec::new(),
            };
            let labels = photos.labels(&plates, 0).unwrap_or_else(|| vec![0; SIDE * SIDE]);
            assert_eq!(photos.one_bit(), one_bit, "page {page}");
            let wrong = (0..SIDE * SIDE).find(|i| labels[*i] != expected[*i]);
            assert!(wrong.is_none(), "page {page}: pixel {:?} of {items:#?}", wrong.map(|i| (i % SIDE, i / SIDE, labels[i], expected[i])));
        }
        let feathered = KINDS.iter().position(|kind| *kind == Kind::Feathered).unwrap();
        assert!(seen.iter().enumerate().all(|(at, n)| (at == feathered) == (*n == 0)), "every kind shows: {seen:?}");
    }
}
