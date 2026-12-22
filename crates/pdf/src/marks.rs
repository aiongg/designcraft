//! Printer's marks drawn around the page: crop and bleed marks, registration marks, color bars and a
//! page-information line. The lines and the text are in `[Registration]` (every plate), the color bars in
//! their own inks. The layout is craft-prepress's; this module paints it in the export's colours.

use craft_pdf::write::backend as krilla;
use craft_prepress::marks::{InfoLine, MarkOptions, Patch, Rect as PlainRect};
use designcraft_fonts::FontDb;
use designcraft_geom::{BezPath, Point, Rect, Shape, kurbo::Circle};
use krilla::num::NormalizedF32;
use krilla::paint::{LineCap, LineJoin, Stroke};
use krilla::surface::Surface;

use crate::export::{Exporter, MARK_LEN, Sheet, civil, mark_start, registration, solid_fill, to_path};
use crate::{MarkStyle, Marks, PdfOptions};

/// How far the second stroke of a Japanese crop mark sits outside the trim line (3 mm).
const DOUBLE_CROP_SHIFT: f64 = 3.0 * 72.0 / 25.4;

/// The job's warnings about color bars.
const BARS_SHORTENED: &str = "Color bars are shortened to fit the page width.";
const BARS_LEFT_OUT: &str = "Color bars are left out of RGB output.";

/// Distances from a trim edge to the sheet edge that the bleed, the slug and the marks need (top, bottom,
/// left, right; points). `bleed` and `slug` are in the same order. Marks need the same on every side:
/// past the widest bleed.
pub fn print_margins(marks: &Marks, bleed: [f64; 4], slug: Option<[f64; 4]>) -> [f64; 4] {
    let bleed = bleed.map(|v| v.max(0.0));
    let reach = if marks.any() { mark_start(marks, bleed) + MARK_LEN } else { 0.0 };
    let slug = slug.unwrap_or_default();
    std::array::from_fn(|side| reach.max(bleed[side]).max(slug[side]))
}

/// What to know about the marks of an export with `opts` whose pages are `sheets`: the export warns of the same.
pub fn mark_warnings(opts: &PdfOptions, sheets: &[Sheet]) -> Vec<&'static str> {
    if !opts.marks.color_bars {
        return Vec::new();
    }
    if crate::rgb_output(opts) {
        return vec![BARS_LEFT_OUT];
    }
    // How many bars have room depends on the width alone.
    let short = |sh: &Sheet| lay_out(&opts.marks, sh.trim, sh.bleed, 0.0).is_ok_and(|layout| layout.shortened);
    if sheets.iter().any(short) { vec![BARS_SHORTENED] } else { Vec::new() }
}

/// The marks of one sheet, in the coordinates of its trim.
struct Layout {
    lines: Vec<[Point; 2]>,
    circles: Vec<Circle>,
    patches: Vec<Patch>,
    /// Whether some of the color bars have no room.
    shortened: bool,
    info: InfoLine,
}

/// `marks` around `trim`, starting `gap` from it.
///
/// Drawn on the layout of the pinned craft-prepress, which has neither the Japanese style nor offsets over 144 pt.
/// With storytold/craft-libs#10668 this becomes one `craft_prepress::marks::Marks::new` with `style` and `offset`.
fn lay_out(marks: &Marks, trim: Rect, bleed: Rect, gap: f64) -> Result<Layout, craft_prepress::MarksError> {
    // Around a trim at the origin, as the sheet's limit counts from there. The gap goes in as the reach of
    // the bleed, which has no limit of its own.
    let (w, h) = (trim.width(), trim.height());
    let page = PlainRect::new(0.0, 0.0, w, h);
    let reach = PlainRect::new(-gap, -gap, w + gap, h + gap);
    // The layout refuses to have no marks at all; the crop marks asked for in their stead are not taken.
    let stand_in = !(marks.crop || marks.registration || marks.color_bars);
    let options = MarkOptions {
        crop: marks.crop || stand_in,
        bleed: false,
        registration: marks.registration,
        color_bars: marks.color_bars,
        offset: 0.0,
        length: MARK_LEN,
        line_width: weight(marks),
    };
    let shared = craft_prepress::Marks::new(page, reach, &options)?;
    let at = |(x, y): (f64, f64)| Point::new(trim.x0 + x, trim.y0 + y);
    let mut lines: Vec<[Point; 2]> = if stand_in { Vec::new() } else { shared.lines.iter().map(|&[a, b]| [at(a), at(b)]).collect() };
    if marks.bleed && bleed != trim {
        lines.extend(corner_strokes(trim, bleed, gap, MARK_LEN / 2.0));
    }
    let (mut patches, mut info) = (shared.patches, shared.info);
    if marks.crop && marks.style == MarkStyle::Japanese {
        lines.extend(corner_strokes(trim, trim.inflate(DOUBLE_CROP_SHIFT, DOUBLE_CROP_SHIFT), gap, MARK_LEN));
        lines.extend(centre_strokes(trim, gap));
        // The bars and the information line stop short of the centre marks, as they do of the registration marks.
        if !marks.registration {
            let half = weight(marks) / 2.0;
            patches.retain(|patch| patch.rect.x1 <= w / 2.0 - half);
            info.max_width = (info.max_width - half).max(0.0);
        }
    }
    let shortened = marks.color_bars && patches.len() < craft_prepress::marks::BAR_PATCHES.len();
    for patch in &mut patches {
        let r = &mut patch.rect;
        *r = PlainRect::new(r.x0 + trim.x0, r.y0 + trim.y0, r.x1 + trim.x0, r.y1 + trim.y0);
    }
    info.origin = (info.origin.0 + trim.x0, info.origin.1 + trim.y0);
    let circles = shared.circles.iter().map(|&(centre, radius)| Circle::new(at(centre), radius)).collect();
    Ok(Layout { lines, circles, patches, shortened, info })
}

/// The width the marks' lines are drawn at.
fn weight(marks: &Marks) -> f64 {
    marks.weight.max(Marks::MIN_WEIGHT).min(Marks::MAX_WEIGHT)
}

/// Two strokes at each corner of `at`, on the lines of its sides, running outward for `len` from `gap` past `trim`.
fn corner_strokes(trim: Rect, at: Rect, gap: f64, len: f64) -> Vec<[Point; 2]> {
    let mut out = Vec::with_capacity(8);
    for (edge, sign) in [(trim.x0, -1.0), (trim.x1, 1.0)] {
        for y in [at.y0, at.y1] {
            out.push([gap, gap + len].map(|d| Point::new(edge + sign * d, y)));
        }
    }
    for (edge, sign) in [(trim.y0, -1.0), (trim.y1, 1.0)] {
        for x in [at.x0, at.x1] {
            out.push([gap, gap + len].map(|d| Point::new(x, edge + sign * d)));
        }
    }
    out
}

/// A stroke across the middle of each side of `trim`, in the band of the marks.
fn centre_strokes(trim: Rect, gap: f64) -> [[Point; 2]; 4] {
    let c = trim.center();
    let ends = [gap, gap + MARK_LEN];
    [
        ends.map(|d| Point::new(c.x, trim.y0 - d)),
        ends.map(|d| Point::new(c.x, trim.y1 + d)),
        ends.map(|d| Point::new(trim.x0 - d, c.y)),
        ends.map(|d| Point::new(trim.x1 + d, c.y)),
    ]
}

/// As much of `text` as is at most `max` wide at `size` in the marks' font, with an ellipsis when some is left out. Empty
/// when not even that fits.
fn fitted(text: &str, size: f64, max: f64) -> String {
    let face = FontDb::global().face(designcraft_fonts::FALLBACK_FAMILY, "Regular");
    let em = size / face.upem;
    let advances = |text: &str| -> Vec<(usize, f64)> {
        let mut glyphs: Vec<_> =
            designcraft_fonts::shape(&face, text, &[], |c| c).iter().map(|g| (g.cluster, f64::from(g.x_advance) * em)).collect();
        // In reading order, whichever way the text runs.
        glyphs.sort_by_key(|(at, _)| *at);
        glyphs
    };
    let width = |text: &str| advances(text).iter().map(|(_, advance)| advance).sum::<f64>();
    if width(text) <= max {
        return text.to_owned();
    }
    let room = max - width("\u{2026}");
    if room < 0.0 {
        return String::new();
    }
    let mut used = 0.0;
    let cut = advances(text).into_iter().find(|(_, advance)| {
        used += advance;
        used > room
    });
    let kept = cut.and_then(|(at, _)| text.get(..at)).unwrap_or(text);
    format!("{}\u{2026}", kept.trim_end())
}

impl Exporter<'_> {
    /// The marks around `sh`, starting outside its bleed.
    pub(crate) fn marks(&mut self, s: &mut Surface, sh: &Sheet, title: &str, created: Option<i64>) {
        let m = self.opts.marks;
        if !m.any() {
            return;
        }
        let layout = match lay_out(&m, sh.trim, sh.bleed, sh.mark_start(&m)) {
            Ok(layout) => layout,
            Err(why) => return self.warn(format!("Printer's marks were left out: {why}")),
        };
        self.mark_lines(s, &layout, weight(&m));
        self.color_bars(s, &layout);
        if m.page_info {
            let mut text = format!("{title}    Page {}", sh.label);
            if let Some(c) = created.map(civil) {
                text.push_str(&format!("    {:04}-{:02}-{:02} {:02}:{:02} UTC", c.0, c.1, c.2, c.3, c.4));
            }
            let InfoLine { origin, size, max_width } = layout.info;
            let text = fitted(&text, size, max_width);
            if !text.is_empty() {
                self.plain_text(s, &text, origin, size, registration(1.0, self.color_out()));
            }
        }
    }

    /// The strokes and circles of the marks, on every plate.
    fn mark_lines(&self, s: &mut Surface, layout: &Layout, width: f64) {
        let mut path = BezPath::new();
        for &[a, b] in &layout.lines {
            path.move_to(a);
            path.line_to(b);
        }
        for circle in &layout.circles {
            path.extend(circle.to_path(0.01));
        }
        let Some(path) = to_path(&path) else { return };
        s.set_fill(None);
        s.set_stroke(Some(Stroke {
            paint: registration(1.0, self.color_out()).into(),
            width: width as f32,
            miter_limit: 4.0,
            line_cap: LineCap::Butt,
            line_join: LineJoin::Miter,
            opacity: NormalizedF32::ONE,
            dash: None,
        }));
        s.draw_path(&path);
        s.set_stroke(None);
    }

    /// The color bars, in the process inks they show whatever the Output conversion.
    fn color_bars(&mut self, s: &mut Surface, layout: &Layout) {
        if !self.opts.marks.color_bars {
            return;
        }
        if self.rgb_only {
            return self.warn(BARS_LEFT_OUT);
        }
        if layout.shortened {
            self.warn(BARS_SHORTENED);
        }
        for Patch { rect, cmyk: [c, m, y, k] } in &layout.patches {
            let Some(path) = to_path(&Rect::new(rect.x0, rect.y0, rect.x1, rect.y1).to_path(0.1)) else { continue };
            let ink = krilla::color::cmyk::Color::new_f32(*c, *m, *y, *k);
            s.set_fill(Some(solid_fill(ink.into(), 1.0)));
            s.draw_path(&path);
        }
        s.set_fill(None);
    }
}
