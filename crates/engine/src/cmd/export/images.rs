//! `file.exportPng`, `file.exportJpeg` and `file.exportTiff`: pages, spreads, selected objects or an area as image
//! files, one file each.

use std::collections::HashSet;

use designcraft_compose::{Cache, FrameText};
use designcraft_doc::{AnchoredSel, Content, Document, Fitting, Graphic, Item, ItemId, SpreadRef};
use designcraft_geom::convex::{cut, has_area, outline};
use designcraft_geom::units::format_measure_prec;
use designcraft_geom::{Affine, Point, Rect, Shape as _, Unit};
use designcraft_render::{ImageColor, ImageFileOptions, MAX_PAGE_PIXELS, MAX_SIDE, Renderer, TiffCompression};

use super::formats::write_file;
use super::image_overprint::{self, Picture};
use super::jobs::{ExportErrorKind, Step, blame, cancelled, staged, step_named};
use super::names::{NameParts, check_lengths, file_names};
use super::pdf::pages_param;
use super::{Result, Session, Value, bad, json};
use crate::cmd::preflight;

const MIN_PPI: f64 = 72.0;
const MAX_PPI: f64 = 1200.0;
const DEFAULT_PPI: f64 = 300.0;
const DEFAULT_QUALITY: u8 = 85;
/// The JPEG qualities that have a name.
const QUALITIES: [(&str, u8); 4] = [("maximum", 100), ("high", DEFAULT_QUALITY), ("medium", 70), ("low", 50)];
const DEFAULT_SUFFIX: &str = "-^P";
const MAX_SUFFIX_CHARS: usize = 80;

/// Base64 an export with no `path` returns in all. Every image is held in the response at once,
/// where a path export holds one image at a time and lets go: a text-filled letter page is 5 MiB
/// of base64 as a PNG at 300 ppi and 22 MiB at 1200 ppi (measured), so a long document inline is
/// hundreds of megabytes of process memory. The renderer's own limit is per image and cannot see
/// the total. An export that needs more has a `path`.
const MAX_INLINE_BYTES: usize = 128 << 20;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Png,
    Jpeg,
    Tiff,
}

impl Kind {
    /// Whether an image in `color` can be transparent.
    fn has_alpha(self, color: ImageColor) -> bool {
        self != Kind::Jpeg && color != ImageColor::Cmyk
    }
}

/// One image: a page, a spread, the selected objects on a spread, or a custom area on a spread.
struct Target {
    /// The spread rendered.
    spread: SpreadRef,
    /// Spread-space rectangle to render (in points).
    rect: Rect,
    /// Validated output pixel dimensions `(width, height)`.
    pixels: (u32, u32),
    /// Resolution `(x, y)` in ppi of `pixels` over `rect`.
    ppi: (f64, f64),
    /// The same as the file records it, or `None` when omitted
    /// (for example, outside JPEG's representable density range).
    dpi: Option<(f64, f64)>,
    /// When `Some`, draw only these items (and their descendants).
    only: Option<Vec<ItemId>>,
    /// When `Some`, draw only this anchored object.
    only_anchored: Option<designcraft_doc::AnchoredSel>,
    /// Whether to draw the page paper fill.
    paper: bool,
    /// The document pages it shows (0-based, document order; empty on a parent spread).
    pages: Vec<usize>,
    /// Label used when numbering several files (`3`, `2-3`, `parent-1`).
    label: String,
    /// What it shows, as a message names it (`page 3`, `the selection`).
    subject: String,
    /// The size of what was asked for, in points: `rect` without the part pixels it was grown by.
    size: (f64, f64),
}

fn page_range_label(pages: &[usize]) -> Option<String> {
    match (pages.first(), pages.last()) {
        (Some(a), Some(b)) if a != b => Some(format!("{}-{}", a + 1, b + 1)),
        (Some(a), _) => Some((a + 1).to_string()),
        _ => None,
    }
}

/// Pixel size of an export of objects, and the area it covers: whole pixels at `ppi`, so the area
/// grows right and down to the pixel grid and nothing of the objects is cut or scaled. With a
/// `width` or `height` the area stays and is scaled to them.
fn selection_pixels(r: Rect, ppi: f64, width: Option<u32>, height: Option<u32>) -> Option<(Rect, (u32, u32))> {
    if width.is_some() || height.is_some() {
        return Some((r, target_pixels(r, ppi, width, height)?));
    }
    // An edge that lies on the grid but for rounding noise takes no further pixel.
    let whole = |points: f64| ((points * ppi / 72.0 - 1e-6).ceil().max(1.0)) * 72.0 / ppi;
    let grown = Rect::new(r.x0, r.y0, r.x0 + whole(r.width()), r.y0 + whole(r.height()));
    Some((grown, target_pixels(grown, ppi, None, None)?))
}

/// The objects to export on their own: those of `items`, or the session's selection. A text
/// selection isn't one of objects.
enum Objects {
    Items(Vec<ItemId>),
    Anchored(AnchoredSel),
}

fn objects_param(s: &Session, id: &str, p: &Value) -> Result<Option<Objects>> {
    let st = s.doc()?;
    let selection = flag(id, p, "selection")?;
    let items = match p.get("items") {
        None | Some(Value::Null) => {
            if !selection {
                return Ok(None);
            }
            if let (true, Some(anchored)) = (st.selection.items.is_empty(), st.selection.anchored) {
                return Ok(Some(Objects::Anchored(anchored)));
            }
            st.selection.items.clone()
        }
        Some(v) => {
            let ids: Option<Vec<ItemId>> = v.as_array().and_then(|a| a.iter().map(|v| v.as_u64().map(ItemId)).collect());
            let ids = ids.ok_or_else(|| bad(id, format!("items must be a list of object ids, not {v}")))?;
            if let Some(gone) = ids.iter().find(|i| st.doc.find(**i).is_none()) {
                return Err(bad(id, format!("no object with id {}", gone.0)));
            }
            ids
        }
    };
    if items.is_empty() {
        return Err(bad(id, "nothing is selected"));
    }
    Ok(Some(Objects::Items(items)))
}

/// Every object drawn with `roots`: them, what they contain and what is anchored in their text.
fn with_contents<'a>(doc: &'a Document, roots: impl IntoIterator<Item = &'a Item>) -> HashSet<ItemId> {
    let mut seen = HashSet::new();
    let mut pending: Vec<&Item> = roots.into_iter().collect();
    while let Some(root) = pending.pop() {
        root.walk(&mut |it| {
            if seen.insert(it.id)
                && let Content::Text(tf) = &it.content
                && let Some(story) = doc.story(tf.story)
            {
                pending.extend(anchored_in(story));
            }
        });
    }
    seen
}

fn anchored_in(story: &designcraft_doc::Story) -> Vec<&Item> {
    let mut found: Vec<&Item> = story.objects.iter().map(|o| &o.item).collect();
    let cells = story.tables.values().flat_map(|t| t.cells.iter().map(|c| &c.text));
    for text in cells.chain(story.notes.iter().map(|n| &n.text)) {
        found.extend(anchored_in(text));
    }
    found
}

fn spread_pages(doc: &designcraft_doc::Document, sr: SpreadRef) -> Vec<usize> {
    match sr {
        SpreadRef::Doc(si) => {
            let first = doc.first_page_of_spread(si);
            let n = doc.spreads.get(si).map_or(0, |sp| sp.pages.len());
            (first..first + n).collect()
        }
        SpreadRef::Parent(_) => Vec::new(),
    }
}

fn target_label(sr: SpreadRef, pages: &[usize], fallback: &str) -> String {
    if let Some(label) = page_range_label(pages) {
        return label;
    }
    match sr {
        SpreadRef::Parent(i) => format!("parent-{}", i + 1),
        SpreadRef::Doc(_) => fallback.to_string(),
    }
}

/// Output pixel dimensions for `r` (points) from explicit `width`/`height` (proportional when only
/// one is set) or `ppi`. Returns `None` when the resulting raster would be empty or exceed the
/// renderer's pixel limits.
fn target_pixels(r: Rect, ppi: f64, width: Option<u32>, height: Option<u32>) -> Option<(u32, u32)> {
    if r.width() <= 0.0 || r.height() <= 0.0 || !r.width().is_finite() || !r.height().is_finite() {
        return None;
    }
    let (w, h) = match (width, height) {
        (Some(w), Some(h)) => (w, h),
        (Some(w), None) => {
            let hf = (f64::from(w) * r.height() / r.width()).round().max(1.0);
            if !hf.is_finite() || hf > f64::from(MAX_SIDE) {
                return None;
            }
            (w, hf as u32)
        }
        (None, Some(h)) => {
            let wf = (f64::from(h) * r.width() / r.height()).round().max(1.0);
            if !wf.is_finite() || wf > f64::from(MAX_SIDE) {
                return None;
            }
            (wf as u32, h)
        }
        (None, None) => {
            let scale = ppi / 72.0;
            let wf = (r.width() * scale).round().max(1.0);
            let hf = (r.height() * scale).round().max(1.0);
            if !wf.is_finite() || !hf.is_finite() || wf > f64::from(MAX_SIDE) || hf > f64::from(MAX_SIDE) {
                return None;
            }
            (wf as u32, hf as u32)
        }
    };
    if w == 0 || h == 0 || w > MAX_SIDE || h > MAX_SIDE || u64::from(w) * u64::from(h) > MAX_PAGE_PIXELS {
        return None;
    }
    Some((w, h))
}

/// Print resolution `(x, y)` in ppi that matches `pixels` across `r` (points). When neither
/// `width` nor `height` was requested, preserves the exact requested `ppi`.
fn target_dpi(r: Rect, pixels: (u32, u32), ppi: f64, width: Option<u32>, height: Option<u32>) -> (f64, f64) {
    if width.is_some() || height.is_some() { (f64::from(pixels.0) * 72.0 / r.width(), f64::from(pixels.1) * 72.0 / r.height()) } else { (ppi, ppi) }
}

/// Validates `dpi` against JPEG's representable density range (JFIF 1–65535 ppi for RGB/Gray,
/// EXIF 1–100000 ppi for CMYK), omitting and warning instead of silently clamping or dropping it.
fn checked_dpi(subject: &str, dpi: (f64, f64), kind: Kind, color: ImageColor, warnings: &mut Vec<String>) -> Option<(f64, f64)> {
    let (x, y) = dpi;
    if kind == Kind::Jpeg {
        let (max_dpi, valid) = if color == ImageColor::Cmyk {
            (100_000.0, x.is_finite() && y.is_finite() && (1.0..=100_000.0).contains(&x) && (1.0..=100_000.0).contains(&y))
        } else {
            (65_535.0, x.is_finite() && y.is_finite() && x >= 1.0 && y >= 1.0 && x.round() <= 65_535.0 && y.round() <= 65_535.0)
        };
        if !valid {
            warnings.push(format!(
                "{subject}: print resolution ({x:.1}\u{00d7}{y:.1} ppi) is outside JPEG's representable range (1\u{2013}{max_dpi:.0} ppi) and was omitted."
            ));
            return None;
        }
    }
    Some(dpi)
}

/// Human-readable size refusal naming whichever sizing control (`width`/`height` or `ppi`) drove
/// the raster dimensions.
fn size_error(subject: &str, ppi: f64, width: Option<u32>, height: Option<u32>) -> String {
    match (width, height) {
        (Some(w), Some(h)) => format!("{subject} is too large to render at {w}\u{00d7}{h} pixels"),
        (Some(w), None) => format!("{subject} is too large to render at {w} pixels wide"),
        (None, Some(h)) => format!("{subject} is too large to render at {h} pixels tall"),
        (None, None) => format!("{subject} is too large to render at {ppi} ppi"),
    }
}

/// `so_far` plus the base64 that `bytes` encode to, or an error when the images come to more than
/// `limit` of it. The length is projected from the encoded image rather than measured after
/// encoding it again, so the limit is not passed in order to discover it.
fn inline_total(id: &str, so_far: usize, bytes: usize, limit: usize) -> Result<usize> {
    let total = so_far.saturating_add(bytes.div_ceil(3) * 4);
    if total > limit {
        return Err(bad(
            id,
            format!(
                "these images come to more than {} MiB of base64, which is all this export returns at once: {}",
                limit >> 20,
                // The web has no files to write to, and exports one image at a time.
                if cfg!(target_arch = "wasm32") {
                    "choose a lower resolution or a compressed format"
                } else {
                    "give it a `path` to write the files to, or export fewer pages"
                }
            ),
        ));
    }
    Ok(total)
}

/// `file.exportPng`: each page (or spread), the selected objects, or a custom area as PNG,
/// optionally with a transparent background (#1581, #3332).
///
/// Transparent means no canvas fill *and* no paper fill: paper is what makes a page opaque, so a
/// transparent export leaves the alpha of whatever the artwork draws.
pub(super) fn export_png(s: &mut Session, p: &Value) -> Result<Value> {
    export_images(s, p, "file.exportPng", Kind::Png)
}

/// `file.exportJpeg`: each page (or spread), the selected objects, or a custom area as JPEG, at a
/// quality and in a colour space (RGB, CMYK or grey) of the caller's choice.
pub(super) fn export_jpeg(s: &mut Session, p: &Value) -> Result<Value> {
    export_images(s, p, "file.exportJpeg", Kind::Jpeg)
}

/// `file.exportTiff`: as [`export_jpeg`], without loss and with the alpha of a transparent export.
pub(super) fn export_tiff(s: &mut Session, p: &Value) -> Result<Value> {
    export_images(s, p, "file.exportTiff", Kind::Tiff)
}

/// A switch given as anything but true or false is refused: `"true"` or `1` read as false
/// exported without what was asked for.
fn flag(id: &str, p: &Value, k: &str) -> Result<bool> {
    flag_or(id, p, k, false)
}

/// [`flag`] for a switch that is `default` when it isn't given.
fn flag_or(id: &str, p: &Value, k: &str, default: bool) -> Result<bool> {
    match p.get(k) {
        None | Some(Value::Null) => Ok(default),
        Some(Value::Bool(b)) => Ok(*b),
        Some(v) => Err(bad(id, format!("{k} must be true or false, not {v}"))),
    }
}

fn pixel_dim_param(id: &str, p: &Value, k: &str) -> Result<Option<u32>> {
    match p.get(k) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => v
            .as_u64()
            .filter(|&n| (1..=u64::from(MAX_SIDE)).contains(&n))
            .map(|n| Some(n as u32))
            .ok_or_else(|| bad(id, format!("{k} must be a whole number from 1 to {MAX_SIDE}, not {v}"))),
    }
}

fn area_param(id: &str, p: &Value) -> Result<Option<Rect>> {
    let Some(v) = p.get("area").filter(|v| !v.is_null()) else { return Ok(None) };
    let Some(a) = v.as_array().filter(|a| a.len() == 4) else {
        return Err(bad(id, format!("area must be [x0, y0, x1, y1], not {v}")));
    };
    let coords: Option<[f64; 4]> =
        (0..4).map(|i| a[i].as_f64().filter(|n| n.is_finite())).collect::<Option<Vec<_>>>().and_then(|c| c.try_into().ok());
    let Some([x0, y0, x1, y1]) = coords else {
        return Err(bad(id, format!("area must be four finite numbers [x0, y0, x1, y1], not {v}")));
    };
    if x1 <= x0 || y1 <= y0 {
        return Err(bad(id, "area must have a positive width and height"));
    }
    Ok(Some(Rect::new(x0, y0, x1, y1)))
}

fn color_param(id: &str, p: &Value, kind: Kind) -> Result<ImageColor> {
    let color = match p.get("colorSpace") {
        None | Some(Value::Null) => return Ok(ImageColor::Rgb),
        Some(Value::String(v)) => match v.to_ascii_lowercase().as_str() {
            "rgb" => ImageColor::Rgb,
            "cmyk" => ImageColor::Cmyk,
            "gray" | "grey" => ImageColor::Gray,
            _ => return Err(bad(id, format!("colorSpace must be rgb, cmyk or gray, not {v:?}"))),
        },
        Some(v) => return Err(bad(id, format!("colorSpace must be rgb, cmyk or gray, not {v}"))),
    };
    if color == ImageColor::Cmyk && kind == Kind::Png {
        return Err(bad(id, "PNG has no CMYK: export a JPEG or TIFF for a CMYK image"));
    }
    Ok(color)
}

/// What an image export asks for, checked: the images it makes and the options of each.
struct Plan {
    targets: Vec<Target>,
    /// What the targets are called in file names.
    names: Vec<NameParts>,
    suffix: String,
    /// The resolution asked for, `images` resolved.
    ppi: f64,
    quality: u8,
    progressive: bool,
    compression: TiffCompression,
    embed_profile: bool,
    anti_alias: bool,
    /// Simulate Overprint.
    overprint: bool,
    color: ImageColor,
    transparent: bool,
    path: Option<String>,
    warnings: Vec<String>,
    /// For an export of objects, every object it draws.
    drawn: Option<HashSet<ItemId>>,
    /// How many pages asked for were left out because their spread is hidden.
    skipped_hidden: usize,
}

impl Plan {
    /// The files written at `path`, one per target.
    fn files(&self, path: &str) -> Vec<String> {
        file_names(path, &self.suffix, &self.names, false)
    }

    /// The pages in the images, in order.
    fn shown(&self) -> Vec<usize> {
        self.targets.iter().flat_map(|t| t.pages.iter().copied()).collect()
    }

    /// `warnings`, and what the text in the images lacks: overset text and missing glyphs.
    fn all_warnings(&self, doc: &Document, cache: &Cache) -> Vec<String> {
        let shown = self.shown();
        let mut warnings = self.warnings.clone();
        if !shown.is_empty() {
            warnings.extend(preflight::overset_warnings_among(doc, cache, Some(&shown), self.drawn.as_ref()));
            warnings.extend(preflight::missing_glyph_warnings_among(doc, cache, Some(&shown), self.drawn.as_ref()));
        }
        warnings
    }
}

/// `suffix`: what several files are named by.
fn suffix_param(id: &str, p: &Value) -> Result<String> {
    match p.get("suffix") {
        None | Some(Value::Null) => Ok(DEFAULT_SUFFIX.into()),
        Some(Value::String(v)) if v.chars().count() <= MAX_SUFFIX_CHARS => Ok(v.clone()),
        Some(Value::String(_)) => Err(bad(id, format!("suffix is limited to {MAX_SUFFIX_CHARS} characters"))),
        Some(v) => Err(bad(id, format!("suffix must be text, not {v}"))),
    }
}

fn quality_param(id: &str, p: &Value) -> Result<u8> {
    let given = match p.get("quality") {
        None | Some(Value::Null) => return Ok(DEFAULT_QUALITY),
        Some(v) => v,
    };
    let number = given.as_u64().filter(|q| (1..=100).contains(q)).map(|q| q as u8);
    let named = || QUALITIES.iter().find(|(name, _)| given.as_str().is_some_and(|v| v.eq_ignore_ascii_case(name))).map(|(_, q)| *q);
    number
        .or_else(named)
        .ok_or_else(|| bad(id, format!("quality must be a whole number from 1 to 100, or maximum, high, medium or low, not {given}")))
}

fn progressive_param(id: &str, p: &Value) -> Result<bool> {
    match p.get("jpegFormat") {
        None | Some(Value::Null) => Ok(false),
        Some(v) => match v.as_str() {
            Some("baseline") => Ok(false),
            Some("progressive") => Ok(true),
            _ => Err(bad(id, format!("jpegFormat must be baseline or progressive, not {v}"))),
        },
    }
}

fn compression_param(id: &str, p: &Value) -> Result<TiffCompression> {
    match p.get("compression") {
        None | Some(Value::Null) => Ok(TiffCompression::None),
        Some(v) => match v.as_str() {
            Some("none") => Ok(TiffCompression::None),
            Some("lzw") => Ok(TiffCompression::Lzw),
            Some("zip") => Ok(TiffCompression::Deflate),
            Some("packbits") => Ok(TiffCompression::PackBits),
            _ => Err(bad(id, format!("compression must be none, lzw, zip or packbits, not {v}"))),
        },
    }
}

/// A size as `^S` writes it: `210x297mm`, up to two decimals.
fn size_text((width, height): (f64, f64), unit: Unit) -> String {
    let (w, h) = (format_measure_prec(width, unit, 2), format_measure_prec(height, unit, 2));
    format!("{}x{h}", w.strip_suffix(unit.suffix()).unwrap_or(&w)).replace(' ', "")
}

/// The highest resolution, in ppi, of the placed raster images that show in `targets`, at the size
/// each is placed. `drawn` limits it to those objects.
///
/// An image counts when something of it is left once everything that clips it has been taken off:
/// its frame, frames it is pasted into, table cells, and the area exported. A frame that is no
/// rectangle clips by its box here.
fn highest_image_ppi(s: &Session, doc: &Document, targets: &[Target], drawn: Option<&HashSet<ItemId>>) -> Option<f64> {
    struct Search<'a> {
        s: &'a Session,
        doc: &'a Document,
        drawn: Option<&'a HashSet<ItemId>>,
        /// What clips the objects looked at: boxes, each with the transform from its space.
        clips: Vec<(Rect, Affine)>,
        best: Option<f64>,
    }
    impl Search<'_> {
        /// `g`, placed in the space of `xf` by the object `owner`.
        fn image(&mut self, g: &Graphic, xf: Affine, owner: ItemId) {
            if self.drawn.is_some_and(|d| !d.contains(&owner)) {
                return;
            }
            // The pixels of a vector graphic are only its preview's, and a video shows none.
            let raster = |mime: &str| {
                !matches!(mime, "application/pdf" | "image/svg+xml" | "application/postscript") && designcraft_doc::media_kind(mime).is_none()
            };
            let Some((across, _)) = self.doc.assets.get(&g.asset).filter(|a| raster(&a.mime)).and_then(|a| a.pixels) else { return };
            let placed = xf * g.xf;
            let mut shape: Vec<Point> = outline(Rect::new(0.0, 0.0, g.size.0, g.size.1)).map(|p| placed * p).to_vec();
            for (to, space) in &self.clips {
                shape = cut(&shape, *to, *space);
            }
            if let Some((region, _)) = g.clip_region() {
                shape = cut(&shape, region.bounding_box(), xf);
            }
            let [xx, yx, ..] = placed.as_coeffs();
            let inches = xx.hypot(yx) * g.size.0 / 72.0;
            if inches > 0.0 && has_area(&shape) {
                let ppi = f64::from(across) / inches;
                self.best = Some(self.best.map_or(ppi, |best| best.max(ppi)));
            }
        }

        /// `on`: the page a parent item is shown on, which composes its text.
        fn item(&mut self, it: &Item, parent: Affine, on: Option<usize>, depth: usize) {
            if depth >= 64 || it.hidden || it.nonprinting {
                return;
            }
            let xf = parent * it.xf;
            let frame = (it.inner_bounds(), xf);
            match &it.content {
                Content::Graphic(g) => {
                    let poster = it.media.is_some().then(|| it.drawn_graphic(&self.doc.assets)).flatten();
                    self.clips.push(frame);
                    self.image(poster.as_ref().unwrap_or(g), xf, it.id);
                    self.clips.pop();
                }
                Content::Text(tf) if tf.options.path.is_none() => {
                    let composed = self.s.cache.get(self.doc, tf.story, on);
                    if let Some(text) = composed.frame(it.id) {
                        self.text(text, xf * self.doc.text_local(it), it.id, None, depth + 1);
                    }
                }
                _ => {}
            }
            let clips = it.has_nested_items();
            if clips {
                self.clips.push(frame);
            }
            for child in it.shown_children() {
                self.item(child, xf, on, depth + 1);
            }
            if clips {
                self.clips.pop();
            }
        }

        /// The images in `text`, which `owner` shows: in anchored objects, table cells and
        /// footnotes. `within`: the cell it is the text of, which clips the tables in it.
        fn text(&mut self, text: &FrameText, xf: Affine, owner: ItemId, within: Option<(Rect, Affine)>, depth: usize) {
            if depth >= 64 {
                return;
            }
            for o in &text.objects {
                self.item(&o.object.item, xf * Affine::translate(o.origin.to_vec2()), None, depth + 1);
            }
            let outside = self.clips.len();
            self.clips.extend(within);
            for cell in text.tables.iter().flat_map(|t| &t.cells) {
                let around = self.clips.len();
                self.clips.extend(cell.clip_contents.then_some((cell.rect, xf)));
                if let Some(g) = &cell.graphic {
                    let crop = cell.clip_contents && g.auto_fit == Fitting::FillProportionally;
                    self.clips.extend(crop.then_some((cell.clip, xf)));
                    self.image(g, xf * Affine::translate((cell.clip.x0, cell.clip.y0)), owner);
                } else if let Some(inner) = cell.text.frames.first() {
                    self.text(inner, xf * cell.text_xf(), owner, Some((cell.rect, xf)), depth + 1);
                }
                self.clips.truncate(around);
            }
            self.clips.truncate(outside);
            for n in &text.notes {
                if let Some(inner) = n.text.frames.first() {
                    self.text(inner, xf * Affine::translate(n.origin.to_vec2()), owner, None, depth + 1);
                }
            }
        }
    }
    let mut search = Search { s, doc, drawn, clips: Vec::new(), best: None };
    let printed = |it: &Item| doc.layer(it.layer).is_none_or(|l| l.visible && l.printable);
    for t in targets {
        let Some(sp) = doc.spread(t.spread) else { continue };
        search.clips = vec![(t.rect, Affine::IDENTITY)];
        for it in sp.items.iter().filter(|it| printed(it)) {
            search.item(it, Affine::IDENTITY, None, 0);
        }
        // Objects exported on their own have no parent items around them.
        for page in (0..sp.pages.len()).filter(|_| drawn.is_none()) {
            let on = match t.spread {
                SpreadRef::Doc(si) => Some(doc.first_page_of_spread(si) + page),
                SpreadRef::Parent(_) => None,
            };
            for shown in doc.shown_parent_items(t.spread, page).iter().filter(|p| printed(p.item)) {
                search.item(shown.item, Affine::translate((shown.dx, 0.0)), on, 0);
            }
        }
    }
    search.best
}

fn plan(s: &Session, p: &Value, id: &str, kind: Kind) -> Result<Plan> {
    if p.get("ppi").and_then(Value::as_str) == Some("images") {
        // What is exported doesn't depend on the resolution: it is found at the lowest one.
        let lowest = plan(s, &crate::cmd::with_param(p, "ppi", json!(MIN_PPI)), id, kind)?;
        let highest = highest_image_ppi(s, &s.doc()?.doc, &lowest.targets, lowest.drawn.as_ref());
        let ppi = highest.map_or(DEFAULT_PPI, |ppi| ppi.round().clamp(MIN_PPI, MAX_PPI));
        return plan(s, &crate::cmd::with_param(p, "ppi", json!(ppi)), id, kind);
    }
    let by_name = p.get("pageNumbering").and_then(Value::as_str) == Some("section");
    let p = &super::settings::page_numbering(s, id, p)?;
    let st = s.doc()?;
    let count = st.doc.page_count();
    let ppi = match p.get("ppi") {
        None | Some(Value::Null) => DEFAULT_PPI,
        Some(v) => v
            .as_f64()
            .filter(|v| v.is_finite() && (MIN_PPI..=MAX_PPI).contains(v))
            .ok_or_else(|| bad(id, format!("ppi must be a number from {MIN_PPI} to {MAX_PPI}, or \"images\", not {v}")))?,
    };
    let (quality, progressive, suffix) = (quality_param(id, p)?, progressive_param(id, p)?, suffix_param(id, p)?);
    let compression = compression_param(id, p)?;
    let (embed_profile, anti_alias) = (flag_or(id, p, "embedProfile", true)?, flag_or(id, p, "antiAlias", true)?);
    let color = color_param(id, p, kind)?;
    let overprint = flag(id, p, "simulateOverprint")?;
    if overprint && !anti_alias {
        return Err(bad(id, "simulateOverprint can't be combined with antiAlias false: its edges are always smooth"));
    }
    let include_hidden = flag(id, p, "includeHiddenSpreads")?;
    let left_out = |sr: SpreadRef| !include_hidden && st.doc.spread(sr).is_some_and(|sp| sp.hidden);
    let (bleed, spreads) = (flag(id, p, "bleed")?, flag(id, p, "spreads")?);
    let width = pixel_dim_param(id, p, "width")?;
    let height = pixel_dim_param(id, p, "height")?;
    let area = area_param(id, p)?;
    let has_pages = p.get("pages").is_some_and(|v| !v.is_null());
    let has_spread = p.get("spread").is_some_and(|v| !v.is_null());
    let path = match p.get("path") {
        None | Some(Value::Null) => None,
        // A path ending in a separator, `.` or `..` names a folder: `Path` ignores that part, so the files would land
        // beside it.
        Some(Value::String(v)) if !v.trim().is_empty() && !names_a_folder(v) => Some(v.clone()),
        Some(v) => return Err(bad(id, format!("path must be a file name, not {v}"))),
    };

    let objects_wanted = flag(id, p, "selection")? || p.get("items").is_some_and(|v| !v.is_null());
    if objects_wanted {
        if area.is_some() {
            return Err(bad(id, "choose either selection or area, not both"));
        }
        if has_pages || has_spread || spreads {
            return Err(bad(id, "selection can't be combined with pages or spreads"));
        }
        if bleed {
            return Err(bad(id, "bleed cannot be used with selection"));
        }
    }
    if area.is_some() {
        if spreads {
            return Err(bad(id, "spreads cannot be used with area"));
        }
        if bleed {
            return Err(bad(id, "bleed cannot be used with area"));
        }
        if has_spread && has_pages {
            return Err(bad(id, "use either spread or pages with area, not both"));
        }
    } else if has_spread {
        return Err(bad(id, "spread applies only with area"));
    }

    let objects = objects_param(s, id, p)?;
    // Objects on their own have no paper behind them, unless white is asked for or the format
    // has no alpha.
    let transparent = match p.get("transparent") {
        None | Some(Value::Null) => objects.is_some() && kind.has_alpha(color) && !overprint,
        _ => flag(id, p, "transparent")?,
    };
    if transparent && !kind.has_alpha(color) {
        return Err(bad(id, "a CMYK image has no transparency: export it in rgb or gray, or leave out transparent"));
    }
    if overprint && transparent {
        return Err(bad(id, "simulateOverprint can't be combined with transparent: it shows inks on white paper"));
    }
    let mut plan_warnings = Vec::new();
    let mut skipped_hidden = 0;
    let mut drawn = None;
    let targets: Vec<Target> = if let Some(objects) = objects {
        const HIDDEN: &str = "the selection is on a hidden spread";
        const NOTHING: &str = "nothing to export: the selected objects are hidden or don't print";
        let bounds_opts = designcraft_render::RenderOptions { printing_only: true, ..Default::default() };
        let (ids, anchored) = match objects {
            Objects::Items(ids) => (ids, None),
            Objects::Anchored(anchored) => (Vec::new(), Some(anchored)),
        };
        let in_text = anchored.and_then(|a| a.object(&st.doc)).map(|o| &o.item);
        drawn = Some(with_contents(&st.doc, ids.iter().filter_map(|i| st.doc.item(*i)).chain(in_text)));
        let subject = "the selection";
        if let Some(anchored) = anchored {
            let Some((sr, rect)) = designcraft_render::anchored_visual_bounds(&st.doc, &s.cache, anchored, &bounds_opts) else {
                return Err(bad(id, NOTHING));
            };
            if left_out(sr) {
                return Err(bad(id, HIDDEN));
            }
            let pages = spread_pages(&st.doc, sr);
            let label = target_label(sr, &pages, "selection");
            let size = (rect.width(), rect.height());
            let (rect, pixels) = selection_pixels(rect, ppi, width, height).ok_or_else(|| bad(id, size_error(subject, ppi, width, height)))?;
            let ppi = target_dpi(rect, pixels, ppi, width, height);
            let dpi = checked_dpi(subject, ppi, kind, color, &mut plan_warnings);
            let subject = subject.to_string();
            vec![Target { spread: sr, rect, pixels, ppi, dpi, only: None, only_anchored: Some(anchored), paper: false, pages, label, subject, size }]
        } else {
            let mut by_spread: Vec<(SpreadRef, Vec<ItemId>)> = Vec::new();
            for item_id in ids {
                let Some(loc) = st.doc.find(item_id) else { continue };
                if let Some((_, list)) = by_spread.iter_mut().find(|(sr, _)| *sr == loc.spread) {
                    if !list.contains(&item_id) {
                        list.push(item_id);
                    }
                } else {
                    by_spread.push((loc.spread, vec![item_id]));
                }
            }
            by_spread.sort_by_key(|(sr, _)| match *sr {
                SpreadRef::Doc(i) => (0u8, i),
                SpreadRef::Parent(i) => (1u8, i),
            });
            if by_spread.iter().all(|(sr, _)| left_out(*sr)) {
                return Err(bad(id, HIDDEN));
            }
            let mut out = Vec::new();
            for (sr, spread_ids) in by_spread {
                let pages = spread_pages(&st.doc, sr);
                let label = target_label(sr, &pages, "selection");
                if left_out(sr) {
                    plan_warnings.push(format!("Selection on {label} is on a hidden spread and was skipped."));
                    continue;
                }
                let Some(rect) = designcraft_render::items_visual_bounds(&st.doc, &s.cache, sr, &spread_ids, &bounds_opts) else {
                    plan_warnings.push(format!("Selection on {label} has nothing printable and was skipped."));
                    continue;
                };
                let size = (rect.width(), rect.height());
                let (rect, pixels) = selection_pixels(rect, ppi, width, height).ok_or_else(|| bad(id, size_error(subject, ppi, width, height)))?;
                let ppi = target_dpi(rect, pixels, ppi, width, height);
                let dpi = checked_dpi(subject, ppi, kind, color, &mut plan_warnings);
                let (only, subject) = (Some(spread_ids), subject.to_string());
                out.push(Target { spread: sr, rect, pixels, ppi, dpi, only, only_anchored: None, paper: false, pages, label, subject, size });
            }
            if out.is_empty() {
                return Err(bad(id, NOTHING));
            }
            out
        }
    } else if let Some(area) = area {
        let (sr, rect, pages) = if has_spread {
            let sr = crate::cmd::spread_param(p, id)?;
            if st.doc.spread(sr).is_none() {
                return Err(bad(id, "no such spread"));
            }
            (sr, area, spread_pages(&st.doc, sr))
        } else if has_pages {
            let pages = pages_param(id, p, count)?.unwrap_or_default();
            if pages.len() != 1 {
                return Err(bad(id, "area applies to a single page or spread"));
            }
            let abs = pages[0];
            let (si, pi) = st.doc.page_loc(abs).ok_or_else(|| bad(id, "no such page"))?;
            let origin = st.doc.spreads[si].pages[pi].bounds().origin().to_vec2();
            (SpreadRef::Doc(si), area + origin, vec![abs])
        } else {
            let sr = SpreadRef::Doc(0);
            if st.doc.spread(sr).is_none() {
                return Err(bad(id, "no pages to export"));
            }
            (sr, area, spread_pages(&st.doc, sr))
        };
        if left_out(sr) {
            return Err(bad(id, "the area is on a hidden spread"));
        }
        let label = target_label(sr, &pages, "area");
        let subject = "the area".to_string();
        let pixels = target_pixels(rect, ppi, width, height).ok_or_else(|| bad(id, size_error(&subject, ppi, width, height)))?;
        let ppi = target_dpi(rect, pixels, ppi, width, height);
        let dpi = checked_dpi(&subject, ppi, kind, color, &mut plan_warnings);
        let (paper, size) = (!transparent, (rect.width(), rect.height()));
        vec![Target { spread: sr, rect, pixels, ppi, dpi, only: None, only_anchored: None, paper, pages, label, subject, size }]
    } else {
        let pages = pages_param(id, p, count)?.unwrap_or_else(|| (0..count).collect());
        if pages.is_empty() {
            return Err(bad(id, "no pages to export"));
        }
        let pages = if include_hidden {
            pages
        } else {
            let (visible, skipped) = st.doc.visible_pages(Some(&pages));
            if visible.is_empty() {
                return Err(bad(id, "every page of the range is on a hidden spread"));
            }
            skipped_hidden = skipped;
            visible
        };
        if spreads {
            let mut by_spread: std::collections::BTreeMap<usize, Vec<usize>> = std::collections::BTreeMap::new();
            for &abs in &pages {
                if let Some((si, _)) = st.doc.page_loc(abs) {
                    by_spread.entry(si).or_default();
                }
            }
            for abs in 0..count {
                if let Some((si, _)) = st.doc.page_loc(abs)
                    && let Some(shown) = by_spread.get_mut(&si)
                {
                    shown.push(abs);
                }
            }
            let mut out = Vec::new();
            for (si, shown) in by_spread {
                let label = page_range_label(&shown).unwrap_or_else(|| "1".to_string());
                let subject = format!("page {label}");
                let (sr, rect) = Renderer::spread_export_rect(&st.doc, si, bleed).ok_or_else(|| bad(id, size_error(&subject, ppi, width, height)))?;
                let pixels = target_pixels(rect, ppi, width, height).ok_or_else(|| bad(id, size_error(&subject, ppi, width, height)))?;
                let ppi = target_dpi(rect, pixels, ppi, width, height);
                let dpi = checked_dpi(&subject, ppi, kind, color, &mut plan_warnings);
                let (paper, size) = (!transparent, (rect.width(), rect.height()));
                out.push(Target { spread: sr, rect, pixels, ppi, dpi, only: None, only_anchored: None, paper, pages: shown, label, subject, size });
            }
            out
        } else {
            let mut out = Vec::new();
            for &abs in &pages {
                let shown = vec![abs];
                let label = (abs + 1).to_string();
                let subject = format!("page {label}");
                let (sr, rect) = Renderer::page_export_rect(&st.doc, abs, bleed).ok_or_else(|| bad(id, size_error(&subject, ppi, width, height)))?;
                let pixels = target_pixels(rect, ppi, width, height).ok_or_else(|| bad(id, size_error(&subject, ppi, width, height)))?;
                let ppi = target_dpi(rect, pixels, ppi, width, height);
                let dpi = checked_dpi(&subject, ppi, kind, color, &mut plan_warnings);
                let (paper, size) = (!transparent, (rect.width(), rect.height()));
                out.push(Target { spread: sr, rect, pixels, ppi, dpi, only: None, only_anchored: None, paper, pages: shown, label, subject, size });
            }
            out
        }
    };
    if overprint {
        if targets.iter().any(|t| matches!(t.spread, SpreadRef::Parent(_))) {
            return Err(bad(id, "simulateOverprint isn't available on a parent page: export a page that uses it"));
        }
        if targets.iter().any(|t| t.only_anchored.is_some()) {
            return Err(bad(id, "simulateOverprint isn't available for an object anchored in text: export the text frame"));
        }
        plan_warnings.extend(targets.iter().filter_map(|t| image_overprint::enlarged(&t.subject, t.rect, t.ppi)));
    }
    let unit = st.doc.settings.horizontal_units;
    let names = targets
        .iter()
        .map(|t| {
            let page = if by_name && !t.pages.is_empty() { pages_named(&st.doc, &t.pages) } else { t.label.clone() };
            NameParts { page, size: size_text(t.size, unit) }
        })
        .collect();
    let warnings = plan_warnings;
    let plan = Plan {
        targets,
        names,
        suffix,
        ppi,
        quality,
        progressive,
        compression,
        embed_profile,
        anti_alias,
        overprint,
        color,
        transparent,
        path,
        warnings,
        drawn,
        skipped_hidden,
    };
    if let Some(path) = &plan.path {
        check_lengths(&plan.files(path)).map_err(|e| bad(id, e))?;
    }
    Ok(plan)
}

/// `pages` as the document names them: `iv`, or the first and last of a spread, `iv-v`.
fn pages_named(doc: &Document, pages: &[usize]) -> String {
    match pages {
        [] => String::new(),
        [page] => doc.page_name(*page),
        [first, .., last] => format!("{}-{}", doc.page_name(*first), doc.page_name(*last)),
    }
}

/// An image export split into exports of one image each, for a caller that takes the images as
/// bytes and can't hold them all at once.
pub struct ImageParts {
    /// The file of each image and the params that export only it.
    pub parts: Vec<(String, Value)>,
    /// What the whole export says besides its images: `skippedHidden` and all its `warnings`, each
    /// once with every page it is about. Those of the parts repeat them page by page.
    pub summary: Value,
}

/// [`image_files`] with the params that export each of them alone. Together they give the images
/// the export of `p` gives.
pub fn image_export_parts(s: &Session, command: &'static str, p: &Value) -> Result<ImageParts> {
    let plan = plan(s, p, command, image_kind(command)?)?;
    let files = plan.files(plan.path.as_deref().unwrap_or("image"));
    let mut common = p.as_object().cloned().unwrap_or_default();
    common.remove("path");
    if p.get("ppi").is_some_and(Value::is_string) {
        // Found over all the images: one alone may have a lower one.
        common.insert("ppi".into(), json!(plan.ppi));
    }
    let parts = plan
        .targets
        .iter()
        .zip(files)
        .map(|(t, file)| {
            let mut part = common.clone();
            if let Some(items) = &t.only {
                part.remove("selection");
                part.insert("items".into(), items.iter().map(|i| i.0).collect());
            } else if t.only_anchored.is_none()
                && !p.get("area").is_some_and(|a| !a.is_null())
                && let Some(page) = t.pages.first()
            {
                // By position, which one page of a spread stands for.
                part.remove("pageNumbering");
                part.insert("pages".into(), json!([page + 1]));
            }
            (file, Value::Object(part))
        })
        .collect();
    let warnings = plan.all_warnings(&s.doc()?.doc, &s.cache);
    Ok(ImageParts { parts, summary: json!({"skippedHidden": plan.skipped_hidden, "warnings": warnings}) })
}

fn image_kind(command: &str) -> Result<Kind> {
    match command {
        "file.exportPng" => Ok(Kind::Png),
        "file.exportJpeg" => Ok(Kind::Jpeg),
        "file.exportTiff" => Ok(Kind::Tiff),
        _ => Err(bad(command, "not an image export")),
    }
}

/// The files the image export `command` (`file.exportPng`, …) writes with `p`, in order, once its
/// options are checked: the same refusals as running it, and nothing is rendered or written.
/// Without a `path` they are named beside `image`.
pub fn image_files(s: &Session, command: &'static str, p: &Value) -> Result<Vec<String>> {
    let plan = plan(s, p, command, image_kind(command)?)?;
    Ok(plan.files(plan.path.as_deref().unwrap_or("image")))
}

fn color_name(color: ImageColor) -> &'static str {
    match color {
        ImageColor::Rgb => "rgb",
        ImageColor::Cmyk => "cmyk",
        ImageColor::Gray => "gray",
    }
}

/// `file.imagePreview`: how large the first file of an image export is, without rendering it. An
/// export it can't size is refused as the export is.
pub(super) fn image_preview(s: &mut Session, p: &Value) -> Result<Value> {
    image_export_size(s, p)
}

/// [`image_preview`] for the dialog, which only reads the session.
pub fn image_export_size(s: &Session, p: &Value) -> Result<Value> {
    const ID: &str = "file.imagePreview";
    let kind = match p.get("format").and_then(Value::as_str) {
        Some("png") => Kind::Png,
        Some("jpeg" | "jpg") => Kind::Jpeg,
        Some("tiff" | "tif") => Kind::Tiff,
        _ => return Err(bad(ID, format!("format must be png, jpeg or tiff, not {}", p.get("format").unwrap_or(&Value::Null)))),
    };
    let targets = plan(s, p, ID, kind)?.targets;
    let t = targets.first().ok_or_else(|| bad(ID, "no pages to export"))?;
    Ok(json!({
        "width": t.pixels.0, "height": t.pixels.1, "widthPt": t.rect.width(), "heightPt": t.rect.height(), "ppi": t.ppi.0, "ppiVertical": t.ppi.1, "images": targets.len()
    }))
}

fn export_images(s: &mut Session, p: &Value, id: &str, kind: Kind) -> Result<Value> {
    let st = s.doc()?;
    let plan = plan(s, p, id, kind)?;
    let files = plan.path.as_deref().map(|path| plan.files(path));
    let (shown, mut warnings) = (plan.shown(), plan.all_warnings(&st.doc, &s.cache));
    let Plan { targets, quality, progressive, compression, embed_profile, anti_alias, overprint, color, transparent, skipped_hidden, .. } = plan;
    let cms = designcraft_color::cms::for_document(&st.doc.color_profiles);

    let file_options =
        |dpi| ImageFileOptions { dpi, jpeg_quality: quality, jpeg_progressive: progressive, tiff_compression: compression, embed_profile };
    let mut renderer = Renderer::new();
    let mut out = Vec::new();
    let mut inline = 0;
    for (at, t) in targets.iter().enumerate() {
        let made = (|| -> Result<Value> {
            let (label, subject) = (&t.label, &t.subject);
            let pages = if t.pages.is_empty() { t.label.clone() } else { pages_named(&st.doc, &t.pages) };
            step_named(Step::Page { number: at + 1, of: targets.len() }, &pages)?;
            // Paper is artwork: a transparent background (or selection export) means not drawing
            // it either, or every page would be an opaque rectangle of paper colour.
            let opts = designcraft_render::RenderOptions {
                printing_only: true,
                rich_black: s.prefs.rich_black_output,
                paper: t.paper,
                background: (!transparent).then_some([255, 255, 255, 255]),
                only: t.only.clone(),
                only_anchored: t.only_anchored,
                anti_alias,
                ..Default::default()
            };
            // The rendered pixels are let go once encoded, before the file is written or turned
            // into base64, so an image never holds both at once.
            let (width, height, bytes) = {
                let img = if let (true, SpreadRef::Doc(spread)) = (overprint, t.spread) {
                    let picture = Picture { spread, rect: t.rect, pixels: t.pixels, ppi: t.ppi, only: t.only.as_deref(), subject };
                    let (img, told) = image_overprint::render(id, &st.doc, &s.cache, &picture, &cancelled)?;
                    for warning in told {
                        if !warnings.contains(&warning) {
                            warnings.push(warning);
                        }
                    }
                    img
                } else {
                    renderer.render_spread_rect_size(&st.doc, &s.cache, t.spread, t.rect, t.pixels, &opts).ok_or_else(|| {
                        blame(ExportErrorKind::Memory, None);
                        bad(id, format!("{subject} is too large to render at {}\u{00d7}{} pixels", t.pixels.0, t.pixels.1))
                    })?
                };
                let bytes = match kind {
                    Kind::Png => img.to_png_with_dpi(color, t.dpi),
                    Kind::Jpeg => img.to_jpeg_with(color, &cms, &file_options(t.dpi)),
                    Kind::Tiff => img.to_tiff_with(color, transparent, &cms, &file_options(t.dpi)),
                }
                .map_err(|e| bad(id, format!("{subject}: {e}")))?;
                (img.width, img.height, bytes)
            };
            let pages: Vec<usize> = t.pages.iter().map(|p| p + 1).collect();
            let page = pages.first().copied().map(Value::from).unwrap_or(Value::Null);
            let mut entry = json!({
                "page": page, "pages": pages, "label": label, "bytes": bytes.len(), "width": width, "height": height,
                "ppi": t.ppi.0, "ppiVertical": t.ppi.1, "colorSpace": color_name(color)
            });
            if t.only.is_some() || t.only_anchored.is_some() {
                let anchored = t.only_anchored.and_then(|a| a.object(&st.doc)).map(|o| o.item.id);
                entry["items"] = t.only.iter().flatten().copied().chain(anchored).map(|i| i.0).collect();
                entry["rect"] = json!([t.rect.x0, t.rect.y0, t.rect.x1, t.rect.y1]);
            }
            match files.as_ref().and_then(|files| files.get(at)) {
                Some(file) => {
                    // Through the helper, which says there is no file system on the web.
                    write_file(file, &bytes)?;
                    entry["path"] = file.as_str().into();
                }
                None => {
                    // Before keeping it: an export with no path holds every image's base64 at once.
                    inline = inline_total(id, inline, bytes.len(), MAX_INLINE_BYTES)?;
                    entry["base64"] = crate::cmd::file::base64_encode(&bytes).into();
                }
            }
            Ok(entry)
        })();
        match made {
            Ok(entry) => out.push(entry),
            // The files before it stay on disk, unless a job has kept them aside.
            Err(e) if files.is_some() && !out.is_empty() && !staged() => {
                return Err(bad(id, format!("{e}; the {} file(s) before it were written", out.len())));
            }
            Err(e) => return Err(e),
        }
    }
    let key = if files.is_some() { "files" } else { "images" };
    Ok(json!({key: out, "pages": shown.len(), "skippedHidden": skipped_hidden, "warnings": warnings}))
}

/// Whether `path` ends in a separator, `.` or `..`.
fn names_a_folder(path: &str) -> bool {
    matches!(path.rsplit(std::path::is_separator).next(), Some("" | "." | ".."))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{MAX_INLINE_BYTES, inline_total};
    use crate::Session;
    use crate::cmd::base64_decode;

    fn temp_dir(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("dc-export-images-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// `n` pages; the first has a black box and the rest are empty.
    fn pages_with_a_box(n: u32) -> Session {
        let mut s = Session::new();
        s.execute("file.new", &json!({"pages": n, "facingPages": false, "width": 100, "height": 50})).unwrap();
        s.execute("frame.create", &json!({"rect": [10, 10, 90, 40]})).unwrap();
        s.execute("object.fill", &json!({"swatch": "[Black]"})).unwrap();
        s
    }

    /// The alpha and red of a corner pixel (away from the artwork) and of the middle (on it).
    fn corner_and_middle(png: &[u8]) -> ((u8, u8), (u8, u8)) {
        let img = designcraft_images::decode_rgba(png).expect("the export is a readable image");
        let at = |x: u32, y: u32| {
            let p = img.get_pixel(x, y).0;
            (p[3], p[0])
        };
        (at(2, 2), at(img.width() / 2, img.height() / 2))
    }

    /// Colour components of a JPEG (1 grey, 3 RGB, 4 CMYK), from its frame header.
    fn jpeg_components(b: &[u8]) -> u8 {
        let mut i = 2;
        while i + 9 < b.len() {
            let marker = b[i + 1];
            let len = usize::from(b[i + 2]) << 8 | usize::from(b[i + 3]);
            if matches!(marker, 0xC0..=0xC3 | 0xC5..=0xC7 | 0xC9..=0xCB | 0xCD..=0xCF) {
                return b[i + 9];
            }
            i += 2 + len;
        }
        panic!("no frame header");
    }

    /// Samples per pixel of a little-endian TIFF, from its first directory.
    fn tiff_samples(b: &[u8]) -> u16 {
        let short = |at: usize| u16::from_le_bytes([b[at], b[at + 1]]);
        let long = |at: usize| u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]]) as usize;
        assert_eq!(&b[..4], b"II*\0");
        let ifd = long(4);
        let entry = (0..usize::from(short(ifd))).map(|i| ifd + 2 + 12 * i).find(|e| short(*e) == 277).expect("SamplesPerPixel");
        short(entry + 8)
    }

    /// The base64 an export with no `path` returns is bounded in all: the images are held in the
    /// response at once, and the renderer's limit is per image.
    #[test]
    fn the_images_an_inline_export_returns_are_bounded_in_all() {
        const ID: &str = "file.exportPng";
        // Three bytes encode to four.
        assert_eq!(inline_total(ID, 0, 3, 8).unwrap(), 4);
        assert_eq!(inline_total(ID, 4, 3, 8).unwrap(), 8, "a total that is exactly the limit is still within it");
        let err = inline_total(ID, 8, 3, 8).unwrap_err().to_string();
        assert!(err.contains("more than 0 MiB of base64") && err.contains("`path`"), "it says what to do instead: {err}");
        // A partial group still costs a whole quartet, so the projection never under-counts.
        assert_eq!(inline_total(ID, 0, 1, 4).unwrap(), 4);
        let err = inline_total(ID, MAX_INLINE_BYTES, 1, MAX_INLINE_BYTES).unwrap_err().to_string();
        assert!(err.contains("more than 128 MiB"), "{err}");

        // Within the limit nothing changes: four pages at 300 ppi come back whole, inline.
        let mut s = Session::new();
        s.execute("file.new", &json!({"width": 612, "height": 792, "pages": 4, "facingPages": false})).unwrap();
        let r = s.execute("file.exportPng", &json!({"ppi": 300})).unwrap();
        let images = r["images"].as_array().expect("images").clone();
        assert_eq!(images.len(), 4, "{r}");
        let total: usize = images.iter().map(|i| i["base64"].as_str().unwrap_or("").len()).sum();
        assert!(total > 0 && total < MAX_INLINE_BYTES, "{total} bytes of base64");
        for (i, image) in images.iter().enumerate() {
            assert_eq!(image["page"], json!(i + 1), "{image}");
            assert!(base64_decode(image["base64"].as_str().unwrap()).starts_with(b"\x89PNG"), "page {} is a PNG", i + 1);
        }
    }

    /// With `path`, every page is its own file, numbered when there are several (`out-1.png`,
    /// `out-2.png`) and named as given for one; each entry gives the file's path, page, byte count
    /// and pixel size, and the file holds those bytes.
    #[test]
    fn pages_exported_to_a_path_are_files_of_their_own() {
        let dir = temp_dir("png-files");
        let mut s = Session::new();
        s.execute("file.new", &json!({"pages": 2, "facingPages": false, "width": 100, "height": 50})).unwrap();
        let out = dir.join("out.png").to_string_lossy().into_owned();
        let r = s.execute("file.exportPng", &json!({"path": out, "ppi": 144})).unwrap();
        assert!(r.get("images").is_none(), "{r}");
        let files = r["files"].as_array().expect("files").clone();
        assert_eq!((files.len(), r["pages"].clone()), (2, json!(2)), "{r}");
        for (i, f) in files.iter().enumerate() {
            let path = dir.join(format!("out-{}.png", i + 1));
            assert_eq!(f["path"].as_str(), Some(path.to_string_lossy().as_ref()), "{f}");
            assert_eq!((f["page"].clone(), f["width"].clone(), f["height"].clone()), (json!(i + 1), json!(200), json!(100)), "{f}");
            let bytes = std::fs::read(&path).unwrap();
            assert!(bytes.starts_with(b"\x89PNG") && f["bytes"] == json!(bytes.len()), "{f}");
        }
        let one = dir.join("single.png").to_string_lossy().into_owned();
        let r = s.execute("file.exportPng", &json!({"path": one, "pages": "2", "ppi": 72})).unwrap();
        assert_eq!((r["files"][0]["path"].as_str(), r["files"][0]["page"].clone()), (Some(one.as_str()), json!(2)), "{r}");
        assert!(std::path::Path::new(&one).is_file() && !dir.join("single-2.png").exists(), "one page keeps the name");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// `bleed: true` adds the document bleed on every side; without it the page is its own size.
    #[test]
    fn bleed_adds_the_document_bleed_on_every_side() {
        let mut s = Session::new();
        s.execute("file.new", &json!({"pages": 1, "facingPages": false, "width": 100, "height": 50, "bleed": 9})).unwrap();
        let size = |s: &mut Session, p| {
            let r = s.execute("file.exportPng", &p).unwrap();
            (r["images"][0]["width"].clone(), r["images"][0]["height"].clone())
        };
        assert_eq!(size(&mut s, json!({"ppi": 72})), (json!(100), json!(50)));
        assert_eq!(size(&mut s, json!({"ppi": 72, "bleed": true})), (json!(118), json!(68)));
        assert_eq!(size(&mut s, json!({"ppi": 144, "bleed": true})), (json!(236), json!(136)), "the bleed scales with the resolution");
    }

    /// A switch that is not true or false, a path that is not a file name and options a format
    /// can't honour are refused, and nothing is written.
    #[test]
    fn options_that_cannot_be_honoured_are_refused() {
        let mut s = Session::new();
        s.execute("file.new", &json!({"pages": 1, "width": 100, "height": 50})).unwrap();
        let dir = temp_dir("refused");
        let path = dir.join("p.png").to_string_lossy().into_owned();
        let refused = |s: &mut Session, id: &str, p: serde_json::Value, needle: &str| {
            let err = s.execute(id, &p).unwrap_err().to_string();
            assert!(err.contains(needle), "{p}: {err}");
        };
        for (k, v) in [("transparent", json!("true")), ("transparent", json!(1)), ("bleed", json!("yes")), ("spreads", json!([true]))] {
            refused(&mut s, "file.exportPng", json!({"path": path, k: v}), &format!("{k} must be true or false"));
        }
        refused(&mut s, "file.exportPng", json!({"path": 5}), "path must be a file name");
        refused(&mut s, "file.exportPng", json!({"path": ""}), "path must be a file name");
        refused(&mut s, "file.exportPng", json!({"path": format!("{path}/")}), "path must be a file name");
        for tail in ["/.", "/..", "/./"] {
            refused(&mut s, "file.exportPng", json!({"path": format!("{path}{tail}")}), "path must be a file name");
        }
        refused(&mut s, "file.exportPng", json!({"colorSpace": "cmyk"}), "PNG has no CMYK");
        // Each command takes only the options its format has.
        refused(&mut s, "file.exportPng", json!({"quality": 50}), "unknown parameter `quality`");
        refused(&mut s, "file.exportJpeg", json!({"transparent": true}), "unknown parameter `transparent`");
        refused(&mut s, "file.exportJpeg", json!({"colorSpace": "lab"}), "colorSpace must be");
        for q in [json!(0), json!(101), json!(2.5), json!("fine")] {
            refused(&mut s, "file.exportJpeg", json!({"quality": q}), "quality must be");
        }
        refused(&mut s, "file.exportJpeg", json!({"ppi": 5000}), "ppi must be");
        assert!(!std::path::Path::new(&path).exists(), "nothing written");
        assert!(s.execute("file.exportPng", &json!({"transparent": null, "bleed": false})).is_ok(), "null and false are fine");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The commands are offered only with a document open.
    #[test]
    fn exporting_images_is_unavailable_until_there_is_a_document() {
        let mut s = Session::new();
        for id in ["file.exportPng", "file.exportJpeg", "file.exportTiff"] {
            let offered = |s: &Session| s.commands().into_iter().find(|c| c.id == id).expect("the command is listed");
            let before = offered(&s);
            assert!(!before.enabled && before.disabled_reason.is_some(), "{id} is not offered without a document");
            assert!(s.execute(id, &json!({})).is_err(), "and running it anyway is refused");
        }
        s.execute("file.new", &json!({"pages": 1, "width": 100, "height": 50})).unwrap();
        assert!(s.commands().into_iter().filter(|c| c.id.starts_with("file.exportPng") || c.id.starts_with("file.exportJpeg")).all(|c| c.enabled));
    }

    /// PNG export writes one file per page at a chosen resolution, and can leave the background
    /// transparent (#1581).
    #[test]
    fn every_page_is_its_own_png_and_can_be_transparent() {
        let mut s = pages_with_a_box(2);

        // All pages by default, one image each, numbered from 1.
        let r = s.execute("file.exportPng", &json!({"ppi": 72})).unwrap();
        let images = r["images"].as_array().expect("one entry per page").clone();
        assert_eq!((r["pages"].as_u64(), images.len()), (Some(2), 2));
        assert_eq!(images.iter().map(|i| i["page"].as_u64().unwrap()).collect::<Vec<_>>(), vec![1, 2]);
        // 100 x 50 pt at 72 ppi is 100 x 50 px.
        assert_eq!((images[0]["width"].as_u64(), images[0]["height"].as_u64()), (Some(100), Some(50)));

        // The default background is white and opaque.
        let white = base64_decode(images[0]["base64"].as_str().unwrap());
        let ((corner_a, corner_r), (mid_a, mid_r)) = corner_and_middle(&white);
        assert!(corner_a == 255 && corner_r > 200, "the corner is opaque white: alpha {corner_a}, red {corner_r}");
        assert!(mid_a == 255 && mid_r < 60, "the box is drawn: alpha {mid_a}, red {mid_r}");

        // Transparent: the corner has no alpha at all, and the artwork still does.
        let r = s.execute("file.exportPng", &json!({"ppi": 72, "transparent": true, "pages": [1]})).unwrap();
        let clear = base64_decode(r["images"][0]["base64"].as_str().unwrap());
        let ((corner_a, _), (mid_a, mid_r)) = corner_and_middle(&clear);
        assert_eq!(corner_a, 0, "nothing was drawn in the corner, so it is transparent");
        assert!(mid_a == 255 && mid_r < 60, "the box is still opaque black: alpha {mid_a}, red {mid_r}");

        // Resolution: 300 ppi is 300/72 of the pt size, and the file says so.
        let r = s.execute("file.exportPng", &json!({"ppi": 300, "pages": [1]})).unwrap();
        assert_eq!(r["images"][0]["width"].as_u64(), Some((100.0 * 300.0 / 72.0_f64).round() as u64));
        let png = base64_decode(r["images"][0]["base64"].as_str().unwrap());
        let (x, y) = designcraft_images::raster_resolution(&png).expect("the PNG records its resolution");
        assert!((x - 300.0).abs() < 1.0 && (y - 300.0).abs() < 1.0, "{x} x {y} ppi");
        // And a resolution the renderer cannot mean is refused rather than clamped silently.
        assert!(s.execute("file.exportPng", &json!({"ppi": 0})).is_err());
        assert!(s.execute("file.exportPng", &json!({"ppi": 5000})).is_err());
    }

    /// JPEG export: a page range as files, the quality, resolution and colour space asked for.
    #[test]
    fn pages_export_as_jpeg_files_in_the_colour_space_asked_for() {
        let dir = temp_dir("jpeg");
        let mut s = pages_with_a_box(3);
        let path = |name: &str| dir.join(name).to_string_lossy().into_owned();

        // A range: only those pages, each its own numbered file, JPEG bytes, resolution recorded.
        let r = s.execute("file.exportJpeg", &json!({"path": path("p.jpg"), "pages": "2-3", "ppi": 144})).unwrap();
        let files = r["files"].as_array().expect("files").clone();
        assert_eq!(files.len(), 2, "{r}");
        for (f, n) in files.iter().zip([2, 3]) {
            let bytes = std::fs::read(dir.join(format!("p-{n}.jpg"))).unwrap();
            assert!(bytes.starts_with(b"\xFF\xD8") && f["bytes"] == json!(bytes.len()), "{f}");
            assert_eq!((f["width"].clone(), f["height"].clone()), (json!(200), json!(100)), "{f}");
            assert_eq!(jpeg_components(&bytes), 3, "RGB by default");
            let (x, _) = designcraft_images::raster_resolution(&bytes).expect("the JPEG records its resolution");
            assert!((x - 144.0).abs() < 1.0, "{x} ppi");
        }
        assert!(!dir.join("p-1.jpg").exists(), "page 1 was not asked for");

        // Colour space: one component for grey, four for CMYK.
        for (space, components) in [("gray", 1), ("grey", 1), ("rgb", 3), ("cmyk", 4)] {
            let r = s.execute("file.exportJpeg", &json!({"pages": [1], "ppi": 72, "colorSpace": space})).unwrap();
            let jpeg = base64_decode(r["images"][0]["base64"].as_str().unwrap());
            assert_eq!(jpeg_components(&jpeg), components, "{space}");
        }

        // Quality: a lower setting is a smaller file for the same page.
        let size = |s: &mut Session, q: u32| {
            let r = s.execute("file.exportJpeg", &json!({"pages": [1], "ppi": 300, "quality": q})).unwrap();
            r["images"][0]["bytes"].as_u64().unwrap()
        };
        assert!(size(&mut s, 10) < size(&mut s, 95));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A black box is black in every colour space: grey and RGB read the same, and CMYK is mostly
    /// black ink.
    #[test]
    fn jpeg_colour_spaces_keep_the_artwork() {
        let mut s = pages_with_a_box(2);
        for space in ["rgb", "gray"] {
            let r = s.execute("file.exportJpeg", &json!({"pages": [1], "ppi": 72, "colorSpace": space})).unwrap();
            let jpeg = base64_decode(r["images"][0]["base64"].as_str().unwrap());
            let ((_, corner), (_, middle)) = corner_and_middle(&jpeg);
            assert!(corner > 200 && middle < 60, "{space}: paper is light and the box is dark: {corner} / {middle}");
        }
        let r = s.execute("file.exportJpeg", &json!({"pages": [1], "ppi": 72, "colorSpace": "cmyk"})).unwrap();
        let jpeg = base64_decode(r["images"][0]["base64"].as_str().unwrap());
        let decoded = designcraft_images::decode_rgba(&jpeg).expect("a CMYK JPEG reads back");
        let (w, h) = decoded.dimensions();
        let (corner, middle) = (decoded.get_pixel(2, 2).0, decoded.get_pixel(w / 2, h / 2).0);
        assert!(corner[0] > 200 && middle[0] < 80, "paper white, box black after the round trip: {corner:?} / {middle:?}");
    }

    /// Spreads: a facing document's pages 2 and 3 are one image twice as wide as a page, and the
    /// pages a spread shows count once however many of them were asked for.
    #[test]
    fn spreads_export_as_one_image_each() {
        let dir = temp_dir("spreads");
        let mut s = Session::new();
        s.execute("file.new", &json!({"pages": 4, "facingPages": true, "width": 100, "height": 50})).unwrap();
        let size = |r: &serde_json::Value, i: usize| (r["images"][i]["width"].as_u64().unwrap(), r["images"][i]["height"].as_u64().unwrap());
        let r = s.execute("file.exportJpeg", &json!({"ppi": 72, "spreads": true})).unwrap();
        // Page 1 alone, pages 2-3, page 4 alone.
        assert_eq!(r["images"].as_array().unwrap().len(), 3, "{r}");
        assert_eq!((size(&r, 0), size(&r, 1), size(&r, 2)), ((100, 50), (200, 50), (100, 50)));
        assert_eq!(r["images"][1]["pages"], json!([2, 3]));
        // Asking for one page of the spread, or both, is the same single image.
        for pages in [json!([3]), json!([2, 3])] {
            let r = s.execute("file.exportJpeg", &json!({"ppi": 72, "spreads": true, "pages": pages})).unwrap();
            assert_eq!((r["images"].as_array().unwrap().len(), size(&r, 0)), (1, (200, 50)), "{r}");
        }
        // The bleed goes around the whole spread, not around each page.
        s.execute("file.new", &json!({"pages": 4, "facingPages": true, "width": 100, "height": 50, "bleed": 9})).unwrap();
        let r = s.execute("file.exportJpeg", &json!({"ppi": 72, "spreads": true, "bleed": true})).unwrap();
        assert_eq!((size(&r, 0), size(&r, 1)), ((118, 68), (218, 68)), "{r}");
        s.execute("file.new", &json!({"pages": 4, "facingPages": true, "width": 100, "height": 50})).unwrap();
        // Several spreads become files named for the pages they show.
        let out = dir.join("book.jpg").to_string_lossy().into_owned();
        s.execute("file.exportJpeg", &json!({"path": out, "ppi": 72, "spreads": true})).unwrap();
        for name in ["book-1.jpg", "book-2-3.jpg", "book-4.jpg"] {
            assert!(dir.join(name).is_file(), "{name}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A write that fails partway says how many files were written before it.
    #[test]
    fn a_failed_write_reports_the_files_already_written() {
        let dir = temp_dir("partway");
        let mut s = Session::new();
        s.execute("file.new", &json!({"pages": 2, "facingPages": false, "width": 100, "height": 50})).unwrap();
        // The second file's name is a directory, so only the first can be written.
        std::fs::create_dir(dir.join("out-2.jpg")).unwrap();
        let out = dir.join("out.jpg").to_string_lossy().into_owned();
        let err = s.execute("file.exportJpeg", &json!({"path": out, "ppi": 72})).unwrap_err().to_string();
        assert!(err.contains("1 file(s) before it were written"), "{err}");
        assert!(dir.join("out-1.jpg").is_file());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Selection export renders only the selected objects (single, multiple, grouped, or direct-
    /// selected child) cropped tightly to their visual bounds, leaving unselected items out.
    #[test]
    fn selection_export_renders_only_selected_objects_cropped_to_bounds() {
        let mut s = Session::new();
        s.execute("file.new", &json!({"pages": 1, "facingPages": false, "width": 200, "height": 200})).unwrap();
        // Selected black box at [20, 30, 80, 70] (60 x 40 pt), and an unselected red box overlapping right next to it.
        let black = s.execute("frame.create", &json!({"rect": [20, 30, 80, 70]})).unwrap()["id"].clone();
        s.execute("object.fill", &json!({"ids": [black], "swatch": "[Black]"})).unwrap();
        let other = s.execute("frame.create", &json!({"rect": [20, 30, 150, 150]})).unwrap()["id"].clone();
        s.execute("swatch.create", &json!({"name": "Red", "color": [255, 0, 0]})).unwrap();
        s.execute("object.fill", &json!({"ids": [other], "swatch": "Red"})).unwrap();

        // Select only the black box: dimensions match its 60x40 bounds and red is absent.
        s.execute("selection.set", &json!({"ids": [black]})).unwrap();
        let r = s.execute("file.exportPng", &json!({"selection": true, "ppi": 72, "transparent": true})).unwrap();
        assert_eq!((r["images"][0]["width"].as_u64(), r["images"][0]["height"].as_u64()), (Some(60), Some(40)));
        let img = designcraft_images::decode_rgba(&base64_decode(r["images"][0]["base64"].as_str().unwrap())).unwrap();
        let mid = img.get_pixel(30, 20).0;
        assert!(mid[3] == 255 && mid[0] < 40 && mid[1] < 40 && mid[2] < 40, "only the black box is drawn: {mid:?}");

        // Group two separated boxes: exporting the group includes both and leaves the gap transparent.
        let second = s.execute("frame.create", &json!({"rect": [100, 30, 140, 70]})).unwrap()["id"].clone();
        s.execute("object.fill", &json!({"ids": [second], "swatch": "[Black]"})).unwrap();
        s.execute("selection.set", &json!({"ids": [black, second]})).unwrap();
        let group = s.execute("object.group", &json!({})).unwrap()["id"].clone();
        s.execute("selection.set", &json!({"ids": [group]})).unwrap();
        let r = s.execute("file.exportPng", &json!({"selection": true, "ppi": 72, "transparent": true})).unwrap();
        assert_eq!((r["images"][0]["width"].as_u64(), r["images"][0]["height"].as_u64()), (Some(120), Some(40)));
        let img = designcraft_images::decode_rgba(&base64_decode(r["images"][0]["base64"].as_str().unwrap())).unwrap();
        assert_eq!(img.get_pixel(70, 20).0[3], 0, "the gap between the grouped boxes is transparent");
        assert!(img.get_pixel(10, 20).0[3] == 255 && img.get_pixel(110, 20).0[3] == 255, "both members of the group draw");

        // Direct-selecting a single child inside the group exports only that child.
        s.execute("selection.set", &json!({"ids": [second]})).unwrap();
        let r = s.execute("file.exportJpeg", &json!({"selection": true, "ppi": 72})).unwrap();
        assert_eq!((r["images"][0]["width"].as_u64(), r["images"][0]["height"].as_u64()), (Some(40), Some(40)));
        let jpeg = base64_decode(r["images"][0]["base64"].as_str().unwrap());
        assert!(jpeg.starts_with(b"\xFF\xD8"));

        // Stroke outset grows the exported bounds so outer strokes are not clipped.
        let stroked = s.execute("frame.create", &json!({"rect": [10, 100, 50, 140]})).unwrap()["id"].clone();
        s.execute("object.stroke", &json!({"ids": [stroked], "swatch": "[Black]", "weight": 6, "align": "outside"})).unwrap();
        s.execute("selection.set", &json!({"ids": [stroked]})).unwrap();
        let r = s.execute("file.exportPng", &json!({"selection": true, "ppi": 72})).unwrap();
        assert_eq!((r["images"][0]["width"].as_u64(), r["images"][0]["height"].as_u64()), (Some(52), Some(52)));
    }

    /// `items` exports the named objects whatever is selected, on transparent unless white is
    /// asked for; edges between pixels grow the image instead of scaling it, and
    /// `file.imagePreview` gives the same size.
    #[test]
    fn named_objects_export_alone_at_the_size_the_preview_gives() {
        let mut s = pages_with_a_box(1);
        let item = s.execute("frame.create", &json!({"rect": [20, 5, 50.5, 25.2]})).unwrap()["id"].clone();
        s.execute("object.fill", &json!({"ids": [item], "swatch": "[Black]"})).unwrap();
        // An object on a parent has no page, and nothing of the parent's own pages is drawn.
        let on_parent = s.execute("frame.create", &json!({"spread": {"kind": "parent", "index": 0}, "rect": [0, 0, 10, 10]})).unwrap()["id"].clone();
        s.execute("object.fill", &json!({"ids": [on_parent], "swatch": "[Black]"})).unwrap();
        let r = s.execute("file.exportPng", &json!({"items": [on_parent], "ppi": 72})).unwrap();
        assert_eq!((r["images"][0]["width"].as_u64(), r["images"][0]["page"].clone()), (Some(10), serde_json::Value::Null), "{r}");
        s.execute("edit.clear", &json!({"ids": [on_parent]})).unwrap();

        // A second object on top leaves no mark: only the first is asked for.
        let over = s.execute("frame.create", &json!({"rect": [20, 5, 30, 25]})).unwrap()["id"].clone();
        s.execute("object.fill", &json!({"ids": [over], "swatch": "[Paper]"})).unwrap();

        let params = json!({"items": [item], "ppi": 72});
        let r = s.execute("file.exportPng", &params).unwrap();
        let image = r["images"][0].clone();
        assert_eq!((image["width"].as_u64(), image["height"].as_u64()), (Some(31), Some(21)), "{image}");
        assert_eq!((image["items"].clone(), image["ppi"].as_f64()), (json!([item]), Some(72.0)));
        let mut preview = params.clone();
        preview["format"] = json!("png");
        let size = s.execute("file.imagePreview", &preview).unwrap();
        assert_eq!((size["width"].clone(), size["height"].clone()), (image["width"].clone(), image["height"].clone()));
        assert_eq!(size["widthPt"].as_f64(), Some(image["rect"][2].as_f64().unwrap() - image["rect"][0].as_f64().unwrap()));

        let pixels = |r: &serde_json::Value| designcraft_images::decode_rgba(&base64_decode(r["images"][0]["base64"].as_str().unwrap())).unwrap();
        let img = pixels(&r);
        let (inside, edge) = (img.get_pixel(5, 10).0, img.get_pixel(30, 10).0);
        assert!(inside[3] == 255 && inside[0] < 60, "the object on top isn't drawn: {inside:?}");
        assert!(edge[3] > 0 && edge[3] < 255, "half a pixel of the object, over nothing: {edge:?}");
        let r = s.execute("file.exportPng", &json!({"items": [item], "ppi": 72, "transparent": false})).unwrap();
        assert_eq!(pixels(&r).get_pixel(30, 10).0[3], 255, "white behind it when asked for");
    }

    /// Text being edited is no selected object, and objects that print nothing export nothing.
    #[test]
    fn text_and_unprinted_objects_are_nothing_to_export() {
        let mut s = pages_with_a_box(1);
        let frame = s.execute("frame.create", &json!({"rect": [10, 10, 90, 40], "content": "text", "text": "ab"})).unwrap();
        s.execute("text.select", &json!({"story": frame["story"], "anchor": 0, "focus": 1})).unwrap();
        let err = s.execute("file.exportPng", &json!({"selection": true})).unwrap_err().to_string();
        assert!(err.contains("nothing is selected"), "{err}");
        s.execute("object.attributes", &json!({"ids": [frame["id"]], "nonprinting": true})).unwrap();
        let err = s.execute("file.exportPng", &json!({"items": [frame["id"]]})).unwrap_err().to_string();
        assert!(err.contains("nothing to export"), "{err}");
        for (items, says) in
            [(json!([999_999]), "no object with id 999999"), (json!(["1"]), "list of object ids"), (json!([]), "nothing is selected")]
        {
            let err = s.execute("file.exportPng", &json!({"items": items})).unwrap_err().to_string();
            assert!(err.contains(says), "{items}: {err}");
        }
    }

    /// Only the warnings of what is exported: another object's overset text is not in the file.
    #[test]
    fn an_export_of_objects_warns_only_about_them() {
        let mut s = pages_with_a_box(1);
        let long = "word ".repeat(200);
        let full = s.execute("frame.create", &json!({"rect": [10, 10, 60, 30], "content": "text", "text": long})).unwrap()["id"].clone();
        let plain = s.execute("frame.create", &json!({"rect": [70, 10, 90, 30]})).unwrap()["id"].clone();
        s.execute("object.fill", &json!({"ids": [plain], "swatch": "[Black]"})).unwrap();
        let warnings = |s: &mut Session, item: &serde_json::Value| {
            s.execute("file.exportPng", &json!({"items": [item], "ppi": 72})).unwrap()["warnings"].as_array().unwrap().len()
        };
        assert!(warnings(&mut s, &full) > 0);
        assert_eq!(warnings(&mut s, &plain), 0);
    }

    /// `^P` follows `pageNumbering`, `^S` is the size in the document's units, and an export with
    /// a `path` writes the files [`image_files`] names.
    #[test]
    fn several_files_are_named_by_the_suffix() {
        let dir = temp_dir("suffix");
        let mut s = Session::new();
        s.execute("file.new", &json!({"pages": 3, "facingPages": false, "width": 72, "height": 36})).unwrap();
        s.execute("layout.section", &json!({"page": 2, "prefix": "App:", "includePrefix": true, "startNumber": 1})).unwrap();
        s.edit(|doc, _| {
            doc.settings.horizontal_units = designcraft_geom::Unit::Inches;
            Ok(serde_json::Value::Null)
        })
        .unwrap();
        let path = dir.join("Out.png").to_string_lossy().into_owned();
        let names = |s: &Session, more: serde_json::Value| -> Vec<String> {
            let mut p = json!({"path": path, "ppi": 72});
            p.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
            let files = super::image_files(s, "file.exportPng", &p).unwrap();
            files.iter().map(|f| std::path::Path::new(f).file_name().unwrap().to_string_lossy().into_owned()).collect()
        };
        assert_eq!(names(&s, json!({})), ["Out-1.png", "Out-2.png", "Out-3.png"], "positions, as `pages` names them");
        assert_eq!(names(&s, json!({"pageNumbering": "section"})), ["Out-1.png", "Out-App-1.png", "Out-App-2.png"]);
        assert_eq!(names(&s, json!({"suffix": "-^S", "pages": "1-2"})), ["Out-1x0.5in.png", "Out-1x0.5in-2.png"]);
        assert_eq!(names(&s, json!({"suffix": "-^S", "pages": "3"})), ["Out.png"], "one file keeps its name");

        let r = s.execute("file.exportPng", &json!({"path": path, "ppi": 72, "suffix": "-v^#"})).unwrap();
        assert_eq!(r["files"].as_array().unwrap().len(), 3);
        for name in names(&s, json!({"suffix": "-v^#"})) {
            assert!(dir.join(&name).is_file(), "{name}");
        }
        assert!(s.execute("file.exportPng", &json!({"suffix": "x".repeat(80), "ppi": 72})).is_ok());
        // Too long for a file system, with the suffix: refused before a page is written.
        let long = dir.join(format!("{}.png", "n".repeat(250))).to_string_lossy().into_owned();
        let err = s.execute("file.exportPng", &json!({"path": long, "ppi": 72, "suffix": "-page-^#"})).unwrap_err().to_string();
        // Our words: the system's own error says "too long" too.
        assert!(err.contains("it can have 255"), "{err}");
        assert!(!dir.read_dir().unwrap().any(|f| f.unwrap().file_name().to_string_lossy().starts_with("nnn")));
        for (suffix, says) in [(json!("x".repeat(10_000)), "limited to 80 characters"), (json!(5), "suffix must be text")] {
            let err = s.execute("file.exportPng", &json!({"suffix": suffix})).unwrap_err().to_string();
            assert!(err.contains(says), "{err}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Named qualities are their numbers, progressive and baseline files show the same picture,
    /// and the profile is embedded unless it is turned off or the image is grey.
    #[test]
    fn jpeg_options_reach_the_file() {
        let mut s = pages_with_a_box(1);
        let jpeg = |s: &mut Session, p: serde_json::Value| {
            let r = s.execute("file.exportJpeg", &p).unwrap();
            base64_decode(r["images"][0]["base64"].as_str().unwrap())
        };
        assert_eq!(jpeg(&mut s, json!({"quality": "medium"})), jpeg(&mut s, json!({"quality": 70})));
        let baseline = jpeg(&mut s, json!({"ppi": 72}));
        let progressive = jpeg(&mut s, json!({"ppi": 72, "jpegFormat": "progressive"}));
        let scans = |b: &[u8]| b.windows(2).filter(|w| *w == [0xFF, 0xDA]).count();
        assert!(scans(&baseline) == 1 && scans(&progressive) > 1);
        let picture = |b: &[u8]| designcraft_images::decode_rgba(b).unwrap().into_raw();
        assert_eq!(picture(&baseline), picture(&progressive));
        let profile = |b: &[u8]| b.windows(11).any(|w| w == b"ICC_PROFILE");
        for (p, embedded) in [
            (json!({"ppi": 72}), true),
            (json!({"ppi": 72, "embedProfile": false}), false),
            (json!({"ppi": 72, "colorSpace": "cmyk"}), true),
            (json!({"ppi": 72, "colorSpace": "gray"}), false),
        ] {
            assert_eq!(profile(&jpeg(&mut s, p.clone())), embedded, "{p}");
        }
        let err = s.execute("file.exportJpeg", &json!({"jpegFormat": "optimized"})).unwrap_err().to_string();
        assert!(err.contains("jpegFormat must be baseline or progressive"), "{err}");
    }

    /// TIFF: every compression holds the same picture at the resolution asked for, with alpha when
    /// the export is transparent and four inks in CMYK.
    #[test]
    fn tiff_keeps_pixels_resolution_and_alpha() {
        let mut s = pages_with_a_box(1);
        let tiff = |s: &mut Session, p: serde_json::Value| {
            let r = s.execute("file.exportTiff", &p).unwrap();
            base64_decode(r["images"][0]["base64"].as_str().unwrap())
        };
        let picture = |b: &[u8]| designcraft_images::decode_rgba(b).expect("a readable TIFF").into_raw();
        let plain = tiff(&mut s, json!({"ppi": 144}));
        let (x, y) = designcraft_images::raster_resolution(&plain).expect("the TIFF records its resolution");
        assert!((x - 144.0).abs() < 0.01 && (y - 144.0).abs() < 0.01, "{x} x {y}");
        for compression in ["lzw", "zip", "packbits"] {
            let packed = tiff(&mut s, json!({"ppi": 144, "compression": compression}));
            assert!(packed.len() < plain.len(), "{compression}");
            assert_eq!(picture(&packed), picture(&plain), "{compression}");
        }
        for color in ["rgb", "gray"] {
            let clear = tiff(&mut s, json!({"ppi": 72, "colorSpace": color, "transparent": true}));
            let ((corner, _), (middle, _)) = corner_and_middle(&clear);
            assert_eq!((corner, middle), (0, 255), "{color}");
        }
        let inks = tiff_samples(&tiff(&mut s, json!({"ppi": 72, "colorSpace": "cmyk"})));
        assert_eq!(inks, 4);
        for (p, says) in
            [(json!({"colorSpace": "cmyk", "transparent": true}), "no transparency"), (json!({"compression": "jpeg"}), "compression must be")]
        {
            let err = s.execute("file.exportTiff", &p).unwrap_err().to_string();
            assert!(err.contains(says), "{err}");
        }
    }

    /// `ppi: "images"` is the sharpest placed image of what is exported: scaling an image down
    /// raises it, a page without images has the default.
    #[test]
    fn the_resolution_can_be_that_of_the_sharpest_placed_image() {
        let mut s = Session::new();
        s.execute("file.new", &json!({"pages": 2, "facingPages": false, "width": 300, "height": 200})).unwrap();
        let png = designcraft_images::png_from_rgba(100, 100, vec![128; 100 * 100 * 4]).unwrap();
        let placed = |s: &mut Session, x: f64, side: f64| {
            let p = json!({"name": "a.png", "base64": crate::cmd::base64_encode(&png), "x": x, "y": 10, "width": side});
            s.execute("file.place", &p).unwrap()["id"].clone()
        };
        let small = placed(&mut s, 10.0, 24.0);
        let large = placed(&mut s, 60.0, 72.0);
        let ppi = |s: &mut Session, mut p: serde_json::Value| {
            p["ppi"] = json!("images");
            p["format"] = json!("png");
            s.execute("file.imagePreview", &p).unwrap()["ppi"].as_f64().unwrap()
        };
        let (sharp, soft) = (ppi(&mut s, json!({"items": [small]})), ppi(&mut s, json!({"items": [large]})));
        assert!(sharp > soft, "{sharp} / {soft}");
        assert_eq!(ppi(&mut s, json!({"pages": "1"})), sharp, "the sharpest one counts");
        assert_eq!(ppi(&mut s, json!({"area": [50, 0, 200, 100]})), soft, "outside the area");
        let default = s.execute("file.imagePreview", &json!({"format": "png"})).unwrap()["ppi"].as_f64().unwrap();
        assert_eq!(ppi(&mut s, json!({"pages": "2"})), default);
    }

    /// The same image, 200 ppi at the size it is placed, in every place an image can be: it sets
    /// the resolution exactly when something of it shows on the page exported.
    #[test]
    fn an_image_counts_wherever_it_shows_and_only_there() {
        use designcraft_doc::{
            AnchorPosition, AnchoredObject, Content, Document, Item, ItemId, OBJECT_MARK, ParaFormat, Shape, SpreadRef, Story, Table,
        };
        use designcraft_geom::{Affine, Point, Rect, shapes};
        use std::sync::Arc;

        const PAGE: SpreadRef = SpreadRef::Doc(0);
        /// A frame of `items`: a group, or with a rectangle a frame they are pasted into.
        fn holder(d: &mut Document, frame: Option<Rect>, items: Vec<Item>) -> Item {
            let (shape, path) = match frame {
                Some(r) => (Shape::Rectangle, shapes::rectangle(r)),
                None => (Shape::Group, Default::default()),
            };
            let mut it = Item::new(ItemId(d.alloc()), d.default_layer(), shape, path);
            it.content = Content::Group { items: items.into_iter().map(Arc::new).collect() };
            it
        }
        fn at(mut it: Item, x: f64, y: f64) -> Item {
            it.xf = Affine::translate((x, y)) * it.xf;
            it
        }
        fn anchor(text: &mut Story, item: Item, right: Option<f64>) {
            let position = match right {
                None => AnchorPosition::Inline { y_offset: 0.0 },
                Some(x_offset) => AnchorPosition::Custom {
                    x_relative: Default::default(),
                    y_relative: Default::default(),
                    x_offset,
                    y_offset: 0.0,
                    object_point: 0,
                    ref_point: 0,
                    keep_within_column: false,
                    spine_relative: false,
                },
            };
            text.insert(0, &OBJECT_MARK.to_string());
            text.insert_object(0, AnchoredObject { item, position, caption_id: None });
        }
        /// Puts `it`, whose bounds start at the origin, where `case` says.
        fn put(d: &mut Document, case: &str, mut it: Item) {
            let (_, sid) = d.add_text_frame(PAGE, Rect::new(10.0, 10.0, 90.0, 190.0), d.default_layer(), "a", ParaFormat::default()).unwrap();
            let (outer, inner) = (d.alloc(), d.alloc());
            let mut table = Table::new(outer, 1, 1, 0, 0, 70.0);
            let alone = match case {
                "a frame" => at(it, 20.0, 20.0),
                "a group" => at(holder(d, None, vec![it]), 20.0, 20.0),
                "a group at half size" => {
                    let mut group = holder(d, None, vec![it]);
                    group.xf = Affine::translate((20.0, 20.0)) * Affine::scale(0.5);
                    group
                }
                "a frame it is pasted into" => holder(d, Some(Rect::new(100.0, 100.0, 150.0, 150.0)), vec![at(it, 130.0, 130.0)]),
                "a frame it is pasted into, cropped away" => holder(d, Some(Rect::new(100.0, 100.0, 150.0, 150.0)), vec![at(it, 200.0, 100.0)]),
                "a turned frame it is pasted into, beside it" => {
                    // In the corner of the box around the turned frame, which the frame doesn't reach.
                    let turn = Affine::rotate_about(std::f64::consts::FRAC_PI_4, Point::new(200.0, 100.0));
                    let mut child = at(it, 128.0, 28.0);
                    child.xf = turn.inverse() * child.xf;
                    let mut frame = holder(d, Some(Rect::new(150.0, 50.0, 250.0, 150.0)), vec![child]);
                    frame.xf = turn;
                    frame
                }
                "a frame that shows another part of the graphic's plane" => {
                    if let Content::Graphic(g) = &mut it.content {
                        g.xf = Affine::translate((100.0, 0.0)) * g.xf;
                    }
                    at(it, 20.0, 20.0)
                }
                "the pasteboard" => at(it, 310.0, 20.0),
                "a hidden frame" => {
                    it.hidden = true;
                    at(it, 20.0, 20.0)
                }
                "a frame that doesn't print" => {
                    it.nonprinting = true;
                    at(it, 20.0, 20.0)
                }
                "a parent page" => {
                    d.insert_item(SpreadRef::Parent(0), at(it, 20.0, 20.0), None).unwrap();
                    return;
                }
                _ => {
                    let story = d.story_mut(sid).unwrap();
                    match case {
                        "text" => anchor(story, it, None),
                        "text, outside the frame" => anchor(story, it, Some(140.0)),
                        "a frame anchored in text" => {
                            // Pasted into a frame that is itself anchored.
                            let mut frame = Item::new(ItemId(9_000), it.layer, Shape::Rectangle, shapes::rectangle(Rect::new(0.0, 0.0, 40.0, 40.0)));
                            frame.content = Content::Group { items: vec![Arc::new(it)] };
                            anchor(story, frame, None);
                        }
                        "a footnote" => {
                            let id = story.insert_note(1, "note", ParaFormat::default()).unwrap();
                            anchor(&mut story.note_mut(id).unwrap().text, it, None);
                        }
                        "a cell's text" => {
                            anchor(&mut table.cells[0].text, it, None);
                            story.insert_table(0, table);
                        }
                        "a clipping cell, past its edge" => {
                            table.cells[0].clip_text = true;
                            anchor(&mut table.cells[0].text, it, Some(150.0));
                            story.insert_table(0, table);
                        }
                        "a graphic cell" => {
                            let Content::Graphic(g) = &it.content else { panic!("a placed image") };
                            table.cells[0].graphic = Some(g.clone());
                            story.insert_table(0, table);
                        }
                        "a graphic cell of a nested table" => {
                            let Content::Graphic(g) = &it.content else { panic!("a placed image") };
                            let mut within = Table::new(inner, 1, 1, 0, 0, 50.0);
                            within.cells[0].graphic = Some(g.clone());
                            table.cells[0].text.insert_table(0, within);
                            story.insert_table(0, table);
                        }
                        _ => panic!("no case {case}"),
                    }
                    return;
                }
            };
            d.insert_item(PAGE, alone, None).unwrap();
        }

        let png = designcraft_images::png_from_rgba(100, 100, vec![128; 100 * 100 * 4]).unwrap();
        let out = super::DEFAULT_PPI;
        for (case, ppi) in [
            ("a frame", 200.0),
            ("a group", 200.0),
            ("a group at half size", 400.0),
            ("a frame it is pasted into", 200.0),
            ("a parent page", 200.0),
            ("text", 200.0),
            ("text, outside the frame", 200.0),
            ("a frame anchored in text", 200.0),
            ("a footnote", 200.0),
            ("a cell's text", 200.0),
            ("a graphic cell", 200.0),
            ("a graphic cell of a nested table", 200.0),
            ("a frame it is pasted into, cropped away", out),
            ("a turned frame it is pasted into, beside it", out),
            ("a frame that shows another part of the graphic's plane", out),
            ("a clipping cell, past its edge", out),
            ("the pasteboard", out),
            ("a hidden frame", out),
            ("a frame that doesn't print", out),
        ] {
            let mut s = Session::new();
            s.execute("file.new", &json!({"pages": 2, "facingPages": false, "width": 300, "height": 200})).unwrap();
            // The placed original stays on page 2, which is not exported.
            let p = json!({"name": "a.png", "base64": crate::cmd::base64_encode(&png), "spread": 1, "x": 10, "y": 10, "width": 36});
            let id = ItemId(s.execute("file.place", &p).unwrap()["id"].as_u64().unwrap());
            let mut item = s.doc().unwrap().doc.item(id).unwrap().clone();
            let corner = item.transform_bounds_under(Affine::IDENTITY).origin();
            item.xf = Affine::translate(-corner.to_vec2()) * item.xf;
            s.edit(move |d, _| {
                item.id = ItemId(d.alloc());
                put(d, case, item);
                Ok(())
            })
            .unwrap();
            let r = s.execute("file.imagePreview", &json!({"format": "png", "pages": "1", "ppi": "images"})).unwrap();
            assert_eq!(r["ppi"].as_f64(), Some(ppi), "in {case}: {r}");
            if case == "text, outside the frame" {
                // The host frame ends at x = 90: only the object is in this area.
                let p = json!({"format": "png", "pages": "1", "area": [100, 0, 300, 200], "ppi": "images"});
                let r = s.execute("file.imagePreview", &p).unwrap();
                assert_eq!(r["ppi"].as_f64(), Some(200.0), "host outside the area: {r}");
            }
        }
    }

    /// The parts of an export, each exported alone, are the files and images of the whole, and its
    /// warnings are said once for all of them.
    #[test]
    fn the_parts_of_an_export_are_its_images() {
        let mut s = Session::new();
        s.execute("file.new", &json!({"pages": 4, "facingPages": true, "width": 60, "height": 40})).unwrap();
        let png = designcraft_images::png_from_rgba(100, 100, vec![90; 100 * 100 * 4]).unwrap();
        let mut ids = Vec::new();
        // At another size on each spread, so the resolution of one is not that of all.
        for (spread, width) in [(0, 30), (1, 40)] {
            let p = json!({"name": "a.png", "base64": crate::cmd::base64_encode(&png), "spread": spread, "x": 5, "y": 5, "width": width});
            ids.push(s.execute("file.place", &p).unwrap()["id"].clone());
        }
        // Text that doesn't fit, on the parent page of pages 2 and 4.
        s.edit(|d, _| {
            let rect = designcraft_geom::Rect::new(5.0, 5.0, 45.0, 25.0);
            d.add_text_frame(designcraft_doc::SpreadRef::Parent(0), rect, d.default_layer(), &"word ".repeat(200), Default::default()).unwrap();
            Ok(())
        })
        .unwrap();
        s.execute("selection.set", &json!({"ids": ids})).unwrap();
        assert_eq!(s.execute("file.exportPng", &json!({"ppi": 72})).unwrap()["warnings"].as_array().unwrap().len(), 1, "one for both pages");
        for p in [
            json!({"ppi": 72}),
            json!({"ppi": "images", "pages": "2-4", "suffix": "-^#"}),
            json!({"ppi": 72, "spreads": true, "pages": "1,3", "pageNumbering": "section"}),
            json!({"ppi": "images", "selection": true}),
            json!({"ppi": 72, "area": [0, 0, 20, 20]}),
        ] {
            let whole = s.execute("file.exportPng", &p).unwrap();
            let split = super::image_export_parts(&s, "file.exportPng", &p).unwrap();
            let files: Vec<_> = split.parts.iter().map(|(file, _)| file.clone()).collect();
            assert_eq!(files, super::image_files(&s, "file.exportPng", &p).unwrap(), "{p}");
            assert_eq!(split.summary["warnings"], whole["warnings"], "{p}");
            let mut images = Vec::new();
            for (_, part) in split.parts {
                let one = s.execute("file.exportPng", &part).unwrap()["images"].as_array().unwrap().clone();
                assert_eq!(one.len(), 1, "{part}");
                images.extend(one);
            }
            assert_eq!(images, *whole["images"].as_array().unwrap(), "{p}");
        }
    }

    /// Pages on hidden spreads stay out, and are counted, unless they are asked for.
    #[test]
    fn hidden_spreads_are_left_out_unless_included() {
        let mut s = pages_with_a_box(3);
        let on_second = s.execute("frame.create", &json!({"spread": 1, "rect": [10, 10, 40, 40]})).unwrap()["id"].clone();
        s.execute("object.fill", &json!({"ids": [on_second], "swatch": "[Black]"})).unwrap();
        s.edit(|doc, _| {
            std::sync::Arc::make_mut(&mut doc.spreads[1]).hidden = true;
            Ok(serde_json::Value::Null)
        })
        .unwrap();
        let pages = |r: &serde_json::Value| r["images"].as_array().unwrap().iter().map(|i| i["page"].as_u64().unwrap()).collect::<Vec<_>>();
        let r = s.execute("file.exportPng", &json!({"ppi": 72, "pages": "2-3"})).unwrap();
        assert_eq!((pages(&r), r["skippedHidden"].as_u64()), (vec![3], Some(1)));
        let r = s.execute("file.exportPng", &json!({"ppi": 72, "pages": "2-3", "includeHiddenSpreads": true})).unwrap();
        assert_eq!((pages(&r), r["skippedHidden"].as_u64()), (vec![2, 3], Some(0)));
        for (p, says) in [
            (json!({"pages": "2"}), "every page of the range is on a hidden spread"),
            (json!({"items": [on_second]}), "the selection is on a hidden spread"),
            (json!({"spread": 1, "area": [0, 0, 10, 10]}), "the area is on a hidden spread"),
        ] {
            let err = s.execute("file.exportPng", &p).unwrap_err().to_string();
            assert!(err.contains(says), "{p}: {err}");
            let mut included = p.clone();
            included["includeHiddenSpreads"] = json!(true);
            assert!(s.execute("file.exportPng", &included).is_ok(), "{p}");
        }
    }

    /// Custom area export renders only the requested rectangle on the chosen page or spread.
    #[test]
    fn custom_area_export_crops_to_the_requested_rectangle() {
        let mut s = Session::new();
        s.execute("file.new", &json!({"pages": 3, "facingPages": true, "width": 100, "height": 80})).unwrap();
        // Put a black box on the left half of page 1, and another on page 3 (right page of spread 1: x in 100..200).
        let p1_box = s.execute("frame.create", &json!({"spread": 0, "rect": [10, 10, 40, 40]})).unwrap()["id"].clone();
        s.execute("object.fill", &json!({"ids": [p1_box], "swatch": "[Black]"})).unwrap();
        let p3_box = s.execute("frame.create", &json!({"spread": 1, "rect": [120, 20, 180, 60]})).unwrap()["id"].clone();
        s.execute("object.fill", &json!({"ids": [p3_box], "swatch": "[Black]"})).unwrap();

        // Area covering only the black box on page 1 -> solid black 30x30 px at 72 ppi.
        let r = s.execute("file.exportPng", &json!({"area": [10, 10, 40, 40], "ppi": 72})).unwrap();
        assert_eq!((r["images"][0]["width"].as_u64(), r["images"][0]["height"].as_u64()), (Some(30), Some(30)));
        let img = designcraft_images::decode_rgba(&base64_decode(r["images"][0]["base64"].as_str().unwrap())).unwrap();
        assert!(img.get_pixel(15, 15).0[0] < 40, "cropped area contains the box");

        // Area in the empty right half of page 1 with transparent PNG -> completely transparent.
        let r = s.execute("file.exportPng", &json!({"area": [60, 10, 90, 40], "ppi": 72, "transparent": true})).unwrap();
        let img = designcraft_images::decode_rgba(&base64_decode(r["images"][0]["base64"].as_str().unwrap())).unwrap();
        assert_eq!(img.get_pixel(15, 15).0[3], 0, "empty area is transparent");

        // Area on page 3 addressed via `pages: "3"` uses page-local coordinates (x=20..80 on page 3 -> spread x=120..180).
        let r = s.execute("file.exportJpeg", &json!({"pages": "3", "area": [20, 20, 80, 60], "ppi": 72})).unwrap();
        assert_eq!((r["images"][0]["width"].as_u64(), r["images"][0]["height"].as_u64()), (Some(60), Some(40)));
        let img = designcraft_images::decode_rgba(&base64_decode(r["images"][0]["base64"].as_str().unwrap())).unwrap();
        assert!(img.get_pixel(30, 20).0[0] < 40, "page-local area hits page 3's black box");

        // Same area addressed in spread coordinates via `spread: 1`.
        let r = s.execute("file.exportPng", &json!({"spread": 1, "area": [120, 20, 180, 60], "ppi": 144})).unwrap();
        assert_eq!((r["images"][0]["width"].as_u64(), r["images"][0]["height"].as_u64()), (Some(120), Some(80)));
    }

    /// Custom pixel dimensions scale proportionally when one side is given, or match exact width and height.
    #[test]
    fn custom_dimensions_size_the_exported_image() {
        let mut s = pages_with_a_box(1); // 100 x 50 pt (2:1 aspect ratio)
        let r = s.execute("file.exportPng", &json!({"width": 300})).unwrap();
        assert_eq!((r["images"][0]["width"].as_u64(), r["images"][0]["height"].as_u64()), (Some(300), Some(150)));
        let r = s.execute("file.exportJpeg", &json!({"height": 80})).unwrap();
        assert_eq!((r["images"][0]["width"].as_u64(), r["images"][0]["height"].as_u64()), (Some(160), Some(80)));
        let r = s.execute("file.exportPng", &json!({"area": [10, 10, 90, 40], "width": 200, "height": 120})).unwrap();
        assert_eq!((r["images"][0]["width"].as_u64(), r["images"][0]["height"].as_u64()), (Some(200), Some(120)));
    }

    /// Conflicting or invalid selection, area, spread, and dimension options are refused cleanly.
    #[test]
    fn invalid_selection_area_and_dimension_options_are_refused() {
        let mut s = pages_with_a_box(2);
        s.execute("selection.set", &json!({"ids": []})).unwrap();
        let refused = |s: &mut Session, id: &str, p: serde_json::Value, needle: &str| {
            let err = s.execute(id, &p).unwrap_err().to_string();
            assert!(err.contains(needle), "{p}: {err}");
        };
        refused(&mut s, "file.exportPng", json!({"selection": true}), "nothing is selected");
        refused(&mut s, "file.exportPng", json!({"selection": "yes"}), "selection must be true or false");
        refused(&mut s, "file.exportPng", json!({"selection": true, "area": [0, 0, 10, 10]}), "not both");
        refused(&mut s, "file.exportPng", json!({"selection": true, "pages": "1"}), "selection can't be combined with pages or spreads");
        refused(&mut s, "file.exportPng", json!({"items": [1], "spreads": true}), "selection can't be combined with pages or spreads");
        refused(&mut s, "file.exportPng", json!({"selection": true, "bleed": true}), "bleed cannot be used with selection");
        refused(&mut s, "file.exportPng", json!({"area": [10, 10, 10, 20]}), "positive width and height");
        refused(&mut s, "file.exportPng", json!({"area": [20, 10, 10, 20]}), "positive width and height");
        refused(&mut s, "file.exportPng", json!({"area": [0, 0, 10]}), "area must be");
        refused(&mut s, "file.exportPng", json!({"area": [0, 0, 10, 10], "spreads": true}), "spreads cannot be used with area");
        refused(&mut s, "file.exportPng", json!({"area": [0, 0, 10, 10], "bleed": true}), "bleed cannot be used with area");
        refused(&mut s, "file.exportPng", json!({"area": [0, 0, 10, 10], "spread": 0, "pages": "1"}), "not both");
        refused(&mut s, "file.exportPng", json!({"area": [0, 0, 10, 10], "pages": "1-2"}), "single page");
        refused(&mut s, "file.exportPng", json!({"area": [0, 0, 10, 10], "spread": 99}), "no such spread");
        refused(&mut s, "file.exportPng", json!({"spread": 0}), "spread applies only with area");
        refused(&mut s, "file.exportJpeg", json!({"width": 0}), "width must be");
        refused(&mut s, "file.exportJpeg", json!({"height": 70000}), "height must be");
        refused(&mut s, "file.exportJpeg", json!({"width": 10.5}), "width must be");
        // Pixel-dimension size errors do not blame ppi.
        let err = s.execute("file.exportPng", &json!({"width": 30000, "height": 30000})).unwrap_err().to_string();
        assert!(err.contains("pixels") && !err.contains("ppi"), "{err}");
    }

    /// Custom width/height exports record the effective print resolution that matches their pixels
    /// over the exported rectangle, rather than the default 300 ppi.
    #[test]
    fn custom_dimensions_record_matching_print_resolution() {
        let mut s = pages_with_a_box(1); // 100 x 50 pt
        let r = s.execute("file.exportPng", &json!({"width": 1200})).unwrap();
        let png = base64_decode(r["images"][0]["base64"].as_str().unwrap());
        let (x, y) = designcraft_images::raster_resolution(&png).expect("PNG records resolution");
        let expected = 1200.0 * 72.0 / 100.0; // 864 ppi
        assert!((x - expected).abs() < 2.0 && (y - expected).abs() < 2.0, "got {x}x{y}, expected ~{expected}");

        let r = s.execute("file.exportJpeg", &json!({"area": [10, 10, 90, 40], "width": 200, "height": 120})).unwrap();
        let jpg = base64_decode(r["images"][0]["base64"].as_str().unwrap());
        let (x, y) = designcraft_images::raster_resolution(&jpg).expect("JPEG records resolution");
        assert!((x - 180.0).abs() < 2.0 && (y - 288.0).abs() < 2.0, "got {x}x{y}, expected ~180x288");
    }

    /// Selection bounds include miter tips on rotated shapes, glyphs of type on a path, and
    /// centered strokes on open paths even when align is Inside.
    #[test]
    fn selection_bounds_include_miter_tips_path_text_and_open_inside_strokes() {
        let mut s = Session::new();
        s.execute("file.new", &json!({"pages": 1, "facingPages": false, "width": 200, "height": 200})).unwrap();

        // 40x40 square rotated 45 deg with a 10 pt centered mitered stroke: diagonal tips reach
        // ~7.07 pt beyond the path vertices, exceeding the naive 5 pt stroke_outset.
        let sq = s.execute("frame.create", &json!({"rect": [60, 60, 100, 100]})).unwrap()["id"].clone();
        s.execute("object.stroke", &json!({"ids": [sq], "swatch": "[Black]", "weight": 10, "align": "center", "join": "miter"})).unwrap();
        s.execute("transform.rotate", &json!({"ids": [sq], "angle": 45})).unwrap();
        s.execute("selection.set", &json!({"ids": [sq]})).unwrap();
        let r = s.execute("file.exportPng", &json!({"selection": true, "ppi": 72, "transparent": true})).unwrap();
        let w = r["images"][0]["width"].as_u64().unwrap();
        let h = r["images"][0]["height"].as_u64().unwrap();
        let naive = (40.0 * std::f64::consts::SQRT_2 + 10.0).round() as u64;
        assert!(w > naive && h > naive, "miter tips widen exported bounds beyond naive outset: {w}x{h} vs {naive}");

        // Type on a horizontal unstroked path: glyphs sit above the zero-height path and must export.
        let line = s.execute("line.create", &json!({"a": [20, 150], "b": [160, 150]})).unwrap()["id"].clone();
        s.execute("object.stroke", &json!({"ids": [line], "swatch": "[None]", "weight": 0})).unwrap();
        s.execute("type.onPath", &json!({"id": line, "text": "Hello"})).unwrap();
        s.execute("selection.set", &json!({"ids": [line]})).unwrap();
        let r = s.execute("file.exportPng", &json!({"selection": true, "ppi": 72, "transparent": true})).unwrap();
        let img = designcraft_images::decode_rgba(&base64_decode(r["images"][0]["base64"].as_str().unwrap())).unwrap();
        assert!(img.height() > 5, "path text has glyph height: {}x{}", img.width(), img.height());
        assert!(img.pixels().any(|p| p.0[3] > 200), "path text glyphs are drawn");

        // Horizontal open line with Inside-aligned stroke renders centered and must export.
        let open = s.execute("line.create", &json!({"a": [20, 180], "b": [120, 180]})).unwrap()["id"].clone();
        s.execute("object.stroke", &json!({"ids": [open], "swatch": "[Black]", "weight": 6, "align": "inside"})).unwrap();
        s.execute("selection.set", &json!({"ids": [open]})).unwrap();
        let r = s.execute("file.exportPng", &json!({"selection": true, "ppi": 72, "transparent": true})).unwrap();
        assert!(r["images"][0]["height"].as_u64().unwrap() >= 6, "{r}");
    }

    /// Direct-selecting an item inside a Paste Into frame exports it clipped to the frame.
    #[test]
    fn selection_export_clips_direct_selected_paste_into_child() {
        let mut s = Session::new();
        s.execute("file.new", &json!({"pages": 1, "facingPages": false, "width": 200, "height": 200})).unwrap();
        let host = s.execute("frame.create", &json!({"rect": [50, 50, 90, 90]})).unwrap()["id"].clone();
        let big = s.execute("frame.create", &json!({"rect": [10, 10, 150, 150]})).unwrap()["id"].clone();
        s.execute("object.fill", &json!({"ids": [big], "swatch": "[Black]"})).unwrap();
        s.execute("selection.set", &json!({"ids": [big]})).unwrap();
        s.execute("edit.cut", &json!({})).unwrap();
        s.execute("selection.set", &json!({"ids": [host]})).unwrap();
        s.execute("edit.pasteInto", &json!({})).unwrap();

        let host_id = designcraft_doc::ItemId(host.as_u64().unwrap());
        let child_id = s.doc().unwrap().doc.item(host_id).unwrap().children()[0].id;
        s.execute("selection.set", &json!({"ids": [child_id.0]})).unwrap();
        let r = s.execute("file.exportPng", &json!({"selection": true, "ppi": 72, "transparent": true})).unwrap();
        assert_eq!((r["images"][0]["width"].as_u64(), r["images"][0]["height"].as_u64()), (Some(40), Some(40)));
    }

    /// Distant pasteboard items beyond the canvas-culling margin still render in selection and area
    /// exports, and selected anchored objects export cleanly.
    #[test]
    fn distant_pasteboard_anchored_selection_and_skipped_spread_warnings() {
        let mut s = Session::new();
        s.execute("file.new", &json!({"pages": 2, "facingPages": false, "width": 100, "height": 100})).unwrap();

        // Item placed far on the pasteboard (> 2000 pt from page).
        let far = s.execute("frame.create", &json!({"rect": [3000, 10, 3040, 50]})).unwrap()["id"].clone();
        s.execute("object.fill", &json!({"ids": [far], "swatch": "[Black]"})).unwrap();
        s.execute("selection.set", &json!({"ids": [far]})).unwrap();
        let r = s.execute("file.exportPng", &json!({"selection": true, "ppi": 72, "transparent": true})).unwrap();
        let img = designcraft_images::decode_rgba(&base64_decode(r["images"][0]["base64"].as_str().unwrap())).unwrap();
        assert!(img.get_pixel(20, 20).0[3] == 255 && img.get_pixel(20, 20).0[0] < 40, "distant selection renders");
        assert_eq!(r["images"][0]["label"], json!("1"));

        let r = s.execute("file.exportPng", &json!({"area": [3000, 10, 3040, 50], "ppi": 72, "transparent": true})).unwrap();
        let img = designcraft_images::decode_rgba(&base64_decode(r["images"][0]["base64"].as_str().unwrap())).unwrap();
        assert!(img.get_pixel(20, 20).0[3] == 255 && img.get_pixel(20, 20).0[0] < 40, "distant area renders");

        // Skipping a spread whose selection has nothing printable emits a warning.
        let nonprint = s.execute("frame.create", &json!({"spread": 1, "rect": [10, 10, 40, 40]})).unwrap()["id"].clone();
        s.execute("object.attributes", &json!({"ids": [nonprint], "nonprinting": true})).unwrap();
        s.execute("selection.set", &json!({"ids": [far, nonprint]})).unwrap();
        let r = s.execute("file.exportPng", &json!({"selection": true, "ppi": 72})).unwrap();
        assert_eq!(r["images"].as_array().unwrap().len(), 1);
        let warnings = r["warnings"].as_array().unwrap();
        assert!(warnings.iter().any(|w| w.as_str().is_some_and(|s| s.contains("skipped"))), "expected skipped warning: {warnings:?}");

        // Selected anchored object exports cleanly.
        let tf = s.execute("frame.create", &json!({"rect": [10, 10, 90, 90], "content": "text", "text": "ab"})).unwrap();
        let story = tf["story"].clone();
        let badge = s.execute("frame.create", &json!({"rect": [0, 0, 20, 16]})).unwrap()["id"].clone();
        s.execute("object.fill", &json!({"ids": [badge], "swatch": "[Black]"})).unwrap();
        s.execute("anchored.insert", &json!({"ids": [badge], "story": story, "pos": 1})).unwrap();
        s.execute("anchored.select", &json!({"story": story, "index": 0})).unwrap();
        let r = s.execute("file.exportPng", &json!({"selection": true, "ppi": 72, "transparent": true})).unwrap();
        assert_eq!((r["images"][0]["width"].as_u64(), r["images"][0]["height"].as_u64()), (Some(20), Some(16)));
        let img = designcraft_images::decode_rgba(&base64_decode(r["images"][0]["base64"].as_str().unwrap())).unwrap();
        assert!(img.get_pixel(10, 8).0[3] == 255 && img.get_pixel(10, 8).0[0] < 40, "anchored object renders");
    }

    /// Selecting an object anchored inside another anchored text frame resolves its composed
    /// ancestors and exports it instead of failing as nothing printable.
    #[test]
    fn nested_anchored_object_selection_exports() {
        let mut s = Session::new();
        s.execute("file.new", &json!({"pages": 1, "facingPages": false, "width": 200, "height": 150})).unwrap();
        let host = s.execute("frame.create", &json!({"rect": [10, 10, 180, 120], "content": "text", "text": "Host "})).unwrap();
        let host_sid = host["story"].clone();
        let outer = s.execute("frame.create", &json!({"rect": [0, 0, 80, 40], "content": "text", "text": "Out"})).unwrap();
        let outer_id = outer["id"].clone();
        let outer_sid = outer["story"].clone();
        let inner = s.execute("frame.create", &json!({"rect": [0, 0, 22, 18]})).unwrap()["id"].clone();
        s.execute("object.fill", &json!({"ids": [inner], "swatch": "[Black]"})).unwrap();
        s.execute("anchored.insert", &json!({"ids": [outer_id], "story": host_sid, "pos": 5, "position": "inline"})).unwrap();
        s.execute("anchored.insert", &json!({"ids": [inner], "story": outer_sid, "pos": 0, "position": "inline"})).unwrap();
        s.execute("anchored.select", &json!({"story": outer_sid, "index": 0})).unwrap();

        let r = s.execute("file.exportPng", &json!({"selection": true, "ppi": 72, "transparent": true})).unwrap();
        assert_eq!((r["images"][0]["width"].as_u64(), r["images"][0]["height"].as_u64()), (Some(22), Some(18)));
        let img = designcraft_images::decode_rgba(&base64_decode(r["images"][0]["base64"].as_str().unwrap())).unwrap();
        assert!(img.get_pixel(11, 9).0[3] == 255 && img.get_pixel(11, 9).0[0] < 40, "nested anchored object renders");
    }

    /// A custom-positioned anchored object inside a table cell that extends past the host frame
    /// is included in selection-export bounds rather than cropped.
    #[test]
    fn table_cell_anchored_object_is_included_in_selection_bounds() {
        let mut s = Session::new();
        s.execute("file.new", &json!({"pages": 1, "facingPages": false, "width": 300, "height": 200})).unwrap();
        let tf = s.execute("frame.create", &json!({"rect": [10, 10, 90, 90], "content": "text", "text": ""})).unwrap();
        let frame_id = tf["id"].clone();
        let host_sid = designcraft_doc::StoryId(tf["story"].as_u64().unwrap());
        s.execute("text.select", &json!({"story": host_sid.0, "anchor": 0, "focus": 0})).unwrap();
        s.execute("table.insert", &json!({"rows": 1, "cols": 1})).unwrap();
        let badge_id = s.execute("frame.create", &json!({"rect": [0, 0, 20, 20]})).unwrap()["id"].as_u64().unwrap();
        s.execute("object.fill", &json!({"ids": [badge_id], "swatch": "[Black]"})).unwrap();
        let badge_item = s.doc().unwrap().doc.item(designcraft_doc::ItemId(badge_id)).unwrap().clone();
        s.execute("edit.clear", &json!({"ids": [badge_id]})).unwrap();
        s.edit(move |doc, _| {
            let story = doc.story_mut(host_sid).unwrap();
            let table_id = *story.tables.keys().next().unwrap();
            let table = std::sync::Arc::make_mut(story.tables.get_mut(&table_id).unwrap());
            let cell_story = &mut table.cells[0].text;
            cell_story.insert(0, &designcraft_doc::OBJECT_MARK.to_string());
            let obj = designcraft_doc::AnchoredObject::new(
                badge_item,
                designcraft_doc::AnchorPosition::Custom {
                    x_relative: Default::default(),
                    y_relative: Default::default(),
                    x_offset: 140.0,
                    y_offset: 0.0,
                    object_point: 0,
                    ref_point: 0,
                    keep_within_column: false,
                    spine_relative: false,
                },
            );
            cell_story.insert_object(0, obj);
            Ok(())
        })
        .unwrap();
        s.execute("selection.set", &json!({"ids": [frame_id]})).unwrap();
        let r = s.execute("file.exportPng", &json!({"selection": true, "ppi": 72, "transparent": true})).unwrap();
        let width = r["images"][0]["width"].as_u64().unwrap();
        assert!(width > 120, "table cell anchored object extends exported bounds beyond host frame (80 pt): {width}");

        // Selected in its cell, the object exports on its own.
        let table = *s.doc().unwrap().doc.story(host_sid).unwrap().tables.keys().next().unwrap();
        s.execute("anchored.select", &json!({"story": host_sid.0, "table": table, "row": 0, "col": 0, "index": 0})).unwrap();
        let r = s.execute("file.exportPng", &json!({"selection": true, "ppi": 72})).unwrap();
        assert_eq!((r["images"][0]["width"].as_u64(), r["images"][0]["items"].clone()), (Some(20), json!([badge_id])), "{r}");
    }

    /// JPEG exports whose computed DPI falls outside JFIF's 1–65535 ppi range keep their pixel
    /// dimensions, omit the density field instead of clamping it, and emit a warning.
    #[test]
    fn jpeg_out_of_range_dpi_is_omitted_with_warning() {
        let mut s = pages_with_a_box(1); // 100 x 50 pt

        // Above JFIF max (1 pt exported at 1200 px -> 86400 ppi).
        let hi = s.execute("file.exportJpeg", &json!({"area": [0, 0, 1, 1], "width": 1200})).unwrap();
        let hi_jpg = base64_decode(hi["images"][0]["base64"].as_str().unwrap());
        assert_eq!((hi["images"][0]["width"].as_u64(), hi["images"][0]["height"].as_u64()), (Some(1200), Some(1200)));
        assert!(designcraft_images::raster_resolution(&hi_jpg).is_none(), "out-of-range high DPI must not be silently clamped to 65535");
        let hi_warnings = hi["warnings"].as_array().unwrap();
        assert!(hi_warnings.iter().any(|w| w.as_str().is_some_and(|m| m.contains("omitted"))), "expected DPI warning: {hi_warnings:?}");

        // Below JFIF min (100 pt page exported at 1 px wide -> 0.72 ppi).
        let lo = s.execute("file.exportJpeg", &json!({"width": 1})).unwrap();
        let lo_jpg = base64_decode(lo["images"][0]["base64"].as_str().unwrap());
        assert_eq!(lo["images"][0]["width"].as_u64(), Some(1));
        assert!(designcraft_images::raster_resolution(&lo_jpg).is_none(), "out-of-range low DPI must be omitted");
        let lo_warnings = lo["warnings"].as_array().unwrap();
        assert!(lo_warnings.iter().any(|w| w.as_str().is_some_and(|m| m.contains("omitted"))), "expected DPI warning: {lo_warnings:?}");
    }
}
