//! Which image each pixel of a page of the print PDF shows, for the rules a trap preset has for images.
//!
//! The page's paint list says where its images are, placed directly or inside text, tables, parent
//! pages and placed PDFs, and what is painted over them. A pixel shows an image when its middle does and no
//! opaque fill, stroke or text is over it there. What is over an image without hiding it, transparent or
//! overprinting, is part of the image. An image of one color, as a shadow is, counts as artwork, and so does one
//! printed only in inks that trapping looks through, such as a varnish: what is under it stays what it was.

use craft_prepress::flatten::kurbo::{self, BezPath, PathEl, Point};
use craft_prepress::flatten::pdf::{ReadOptions, read_page};
use craft_prepress::flatten::{BlendMode, FillRule, GroupItem, ImageItem, ImageSpace, Item};
use craft_prepress::{Fallback, Plates};
use designcraft_doc::Document;

use super::plates::clear_inks;

/// The label of images past the last number: [`designcraft_trap`] traps them as artwork, whose label is 0.
const TOO_MANY: u16 = u16::MAX;

/// How far flattened curves may lie from the true ones, in points.
const TOLERANCE: f64 = 0.02;

/// The images of a page and what hides parts of them, in painting order.
#[derive(Clone, Debug, Default)]
pub struct Photos {
    layers: Vec<Layer>,
    /// How many images there are. Their labels count from 1.
    count: usize,
    /// The labels of the images with two colors.
    one_bit: Vec<u16>,
    /// Which of the page's inks trapping looks through.
    clear: Vec<bool>,
}

#[derive(Clone, Debug)]
struct Layer {
    /// The image's label; 0 for what hides the images under it.
    label: u16,
    /// The layer is where all of these are.
    outlines: Vec<Outline>,
    /// What holds the layer, in points.
    bounds: kurbo::Rect,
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
    fn new(label: u16, outlines: Vec<Outline>) -> Self {
        let bounds = outlines.iter().map(Outline::bounds).reduce(|all, outline| all.intersect(outline)).unwrap_or_default();
        Self { label, outlines, bounds }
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
            if let Some(pixels) = labels.get_mut(from..to) {
                pixels.fill(self.label);
            }
        }
    }
}

impl Photos {
    /// The images of page `page` (from 0) of `pdf`, made from `doc` and separated with `fallback`; or why they can't be told.
    pub fn read(doc: &Document, pdf: &[u8], page: usize, fallback: Fallback) -> Result<Self, String> {
        let options = ReadOptions { fallback, ..ReadOptions::default() };
        let (list, report) = read_page(pdf, page, &options).map_err(|e| e.to_string())?;
        if report.unreadable_images > 0 {
            return Err("it has images that can't be read".into());
        }
        let mut photos = Self { clear: clear_inks(doc, &list.inks), ..Self::default() };
        photos.add(&list.items, &mut Vec::new(), true);
        Ok(photos)
    }

    /// `items` inside the outlines `clips`; `opaque` when they hide what is under them.
    fn add(&mut self, items: &[Item], clips: &mut Vec<Outline>, opaque: bool) {
        for item in items {
            match item {
                Item::Image(image) => self.add_image(image, clips, opaque),
                Item::Fill(fill) if opaque && !fill.overprint.fill => self.hide(&fill.path, fill.rule, clips),
                Item::Text(text) if opaque && !text.overprint.fill => self.hide(&text.outlines, FillRule::NonZero, clips),
                Item::Group(group) => {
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
        let colors = colors(image);
        if colors < 2 || self.is_clear(&image.space) {
            // Artwork, which hides the images under it when nothing shows through it.
            if opaque && image.smask.is_none() && !image.overprint.fill {
                self.hide(&square, FillRule::NonZero, clips);
            }
            return;
        }
        self.count += 1;
        let label = u16::try_from(self.count).unwrap_or(TOO_MANY);
        if colors == 2 && label != TOO_MANY {
            self.one_bit.push(label);
        }
        self.layers.push(Layer::new(label, outlines(&square, FillRule::NonZero, clips)));
    }

    fn is_clear(&self, space: &ImageSpace) -> bool {
        matches!(space, ImageSpace::Inks(inks) if inks.iter().all(|ink| self.clear.get(ink.index()) == Some(&true)))
    }

    /// Notes what hides the images it is painted over; nothing where there is none.
    fn hide(&mut self, path: &BezPath, rule: FillRule, clips: &[Outline]) {
        let over = |bounds: kurbo::Rect| self.layers.iter().any(|layer| layer.label != 0 && meets(layer.bounds, bounds));
        // Its control points' box first, which takes no flattening.
        if self.count == 0 || !over(path.control_box()) {
            return;
        }
        let layer = Layer::new(0, outlines(path, rule, clips));
        if over(layer.bounds) {
            self.layers.push(layer);
        }
    }

    /// How many images the page shows, those that count as artwork left out.
    pub fn count(&self) -> usize {
        self.count
    }

    /// The labels of images that have two colors: one-bit images, for the trap rules.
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

/// How many colors the image has, counted up to three.
fn colors(image: &ImageItem) -> usize {
    let components = match &image.space {
        ImageSpace::Gray => 1,
        ImageSpace::Rgb => 3,
        ImageSpace::Cmyk => 4,
        ImageSpace::Inks(inks) => inks.len().max(1),
    };
    let mut pixels = image.samples.chunks_exact(components);
    let Some(first) = pixels.next() else { return 0 };
    let Some(second) = pixels.find(|pixel| *pixel != first) else { return 1 };
    if pixels.any(|pixel| pixel != first && pixel != second) { 3 } else { 2 }
}

#[cfg(test)]
mod tests {
    use craft_prepress::{Options, Process, plates};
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

    /// The labels at one pixel a point.
    fn labels(more: &str) -> Vec<u16> {
        labels_in(&blank(), more)
    }

    fn labels_in(doc: &Document, more: &str) -> Vec<u16> {
        let pdf = page(more);
        let plates = plates(&pdf, 0, 72.0, &Options::default()).unwrap();
        Photos::read(doc, &pdf, 0, Fallback::default()).unwrap().labels(&plates, 0).unwrap()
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
        let two = Photos::read(&blank(), &page("q 10 0 0 8 25 6 cm /Two Do Q"), 0, Fallback::default()).unwrap();
        assert_eq!((two.count(), two.one_bit()), (2, &[2][..]));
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
            let sheet = Sheet { areas, origin: At::ZERO, size: (40.0, 40.0) };
            let page = plates(&pdf, 0, 72.0, &Options::default()).unwrap();
            let mut planes = vec![Vec::new(); page.planes.len()];
            let band = craft_prepress::Band { top: 0, page_height: page.height, plates: page };
            let mut step = BandTrapper::new(&doc, &sheet, Photos::read(&doc, &pdf, 0, Fallback::default()).unwrap());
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
}
