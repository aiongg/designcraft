//! Type on a path: the one line a path frame holds, and where it lies along the path.

use designcraft_doc::{Document, Item, PathAlign, PathEffect, PathSide, PathType, Story, TextFrameOptions};
use designcraft_geom::kurbo::ParamCurveMoments as _;
use designcraft_geom::warp::PathWarp;
use designcraft_geom::{Affine, BezPath, PathEl, Point, Rect, Shape as _, Vec2};

use crate::breaker::{self, Spacing};
use crate::path_letters::{Letter, Letters};
use crate::shape::{Glyph, SOFT_HYPHEN};
use crate::{ComposedStory, Cursor, FrameSpec, FrameText, Line, LineFit, LineFitInput, NoteColumn, PlacedGlyph};

/// Whether frame `f` holds one line and no more: type on a path. Under the first composition rules
/// it holds as many lines as its area has room for, all drawn along the same path.
pub(crate) fn one_line(doc: &Document, f: &FrameSpec) -> bool {
    doc.composition_revision() >= 2 && f.opts.path.is_some()
}

/// The text area and options of type on a path: a line as long as the path between the brackets,
/// a little taller than the largest type in the story.
pub(crate) fn text_area(doc: &Document, st: &Story, item: &Item, options: &TextFrameOptions, pt: &PathType) -> (Rect, TextFrameOptions) {
    let size = st
        .paras
        .first()
        .map(|p| doc.styles.resolve_para(p).1)
        .map(|base| st.runs().map(|(_, f)| doc.styles.resolve_char(&base, f).size).fold(base.size, f64::max))
        .unwrap_or(12.0);
    let current = doc.composition_revision() >= 2;
    let warp = doc.path_type_warp(item, pt);
    let length = if current {
        warp.span(pt.start, pt.end)
    } else {
        let len = warp.length();
        pt.end.map_or(len, |e| e.max(0.0).min(len)) - pt.start
    };
    let mut opts = TextFrameOptions {
        columns: 1,
        inset: [0.0; 4],
        first_baseline: designcraft_doc::FirstBaseline::Ascent,
        // Keep the path identity: its synthetic area uses full line extents.
        ..options.clone()
    };
    if current {
        // The line lies on the path whatever the frame's columns and vertical justification say.
        opts.columns_kind = designcraft_doc::ColumnsKind::FixedNumber;
        opts.first_baseline_min = 0.0;
        opts.vertical_justification = designcraft_doc::VerticalJustification::Top;
        opts.column_rule = false;
        opts.balance_columns = false;
    }
    (Rect::new(0.0, 0.0, length.max(1.0), size * 1.6), opts)
}

/// The column a line in frame `f` is set in, `col` or the part of it Split Columns gives the line:
/// the line on a path runs from bracket to bracket.
pub(crate) fn split_rect(doc: &Document, f: &FrameSpec, cur: &Cursor, col: Rect) -> Rect {
    if one_line(doc, f) { col } else { cur.split_rect(col) }
}

/// `glyphs` and their hyphenation points for a line on a path, which breaks only between words: no
/// point is left, and no soft hyphen is a place to break.
pub(crate) fn whole_words(glyphs: &[Glyph]) -> (Vec<Glyph>, Vec<u8>) {
    let mut glyphs = glyphs.to_vec();
    for g in glyphs.iter_mut().filter(|g| g.ch == SOFT_HYPHEN) {
        g.no_break = true;
    }
    let hyphens = vec![0; glyphs.len()];
    (glyphs, hyphens)
}

/// How a line that ends at the break `b` is aligned: as the paragraph's last line, and as a
/// justified line that a forced line break ends (`last`: no text of the paragraph follows it;
/// `brk`: the break character that ends it). The one line on a path is always a last line.
pub(crate) fn line_end(doc: &Document, f: &FrameSpec, last: bool, brk: Option<char>) -> (bool, bool) {
    if one_line(doc, f) {
        return (true, false);
    }
    // A column, frame or page break ends the line as a paragraph's last line (last-line
    // alignment); a justified line ended by a forced line break stays justified.
    let ends_para = last || brk.is_some_and(designcraft_doc::story::is_break_char);
    (ends_para, brk == Some(designcraft_doc::story::FORCED_LINE_BREAK) && !last)
}

/// Whether setting `line` on a path would show a part of a word, or a word that sticks out past the
/// `measure`: such a word goes on to the next frame whole. `rest` is the paragraph from the line's
/// start.
fn cuts_word(text: &str, rest: &[Glyph], line: &[Glyph], spacing: &Spacing, measure: f64) -> bool {
    const EPS: f64 = 0.01;
    let Some(last) = line.iter().rfind(|g| !g.is_space()) else { return false };
    // The breaker reads no further for a word either (`first_word_width`).
    let (near, hyphens) = whole_words(rest.get(..256).unwrap_or(rest));
    let word = breaker::first_word_width(text, &near, &hyphens, spacing);
    if word <= measure + EPS {
        return false;
    }
    let shown: f64 = line.iter().skip_while(|g| g.is_space()).map(|g| g.adv).sum();
    // A line may overrun its measure by 1% of the word that ends it, as the breaker allows.
    shown + EPS < word || shown - last.track_hang > measure + shown * 0.01 + EPS
}

/// Whether a line of type on a path goes in its frame: the first one does, unless it cuts a word
/// ([`cuts_word`]) or refers to a footnote the frame has no room for.
pub(crate) fn fit_line(input: LineFitInput<'_>) -> LineFit {
    let LineFitInput {
        doc, story, cols, opts, out, cur, notes, frame, column, line_glyphs, baseline, descent, carry, rest, measure, spacing, ..
    } = input;
    let line_notes = if notes.active() { notes.refs_in(line_glyphs) } else { Vec::new() };
    let width = notes.area(&cols[cur.fi], cur.col).map_or(0.0, |r| r.width());
    let reserve = notes.reserve(doc, NoteColumn { frame_index: cur.fi, column_index: cur.col, width, frame }, &line_notes, opts);
    let taken = cur.last_baseline.is_some() || out.frames.get(cur.fi).is_some_and(|ft| !ft.lines.is_empty());
    let no_note_room = reserve > 0.0 && baseline + descent > column.y1 - reserve + 0.01;
    if taken || no_note_room || cuts_word(&story.text, rest, line_glyphs, spacing, measure) {
        carry.clear();
        return LineFit::NextColumn;
    }
    LineFit::Ready(line_notes)
}

/// The line y of `l` that sits on the path.
fn on_path_y(l: &Line, align: PathAlign) -> f64 {
    match align {
        PathAlign::Baseline => l.baseline,
        PathAlign::Ascender => l.baseline - l.ascent,
        PathAlign::Descender => l.baseline + l.descent,
        PathAlign::Center => l.baseline - (l.ascent - l.descent) / 2.0,
    }
}

/// Letters lean no further than this under the effects that shear them.
const STEEPEST: f64 = 80.0 * std::f64::consts::PI / 180.0;

/// Where the path runs further left than this (the cosine of its direction), upright letters stand
/// on their heads. A vertical path is not among them, whatever its rounding.
const LEFTWARDS: f64 = -1e-6;

/// The point Gravity's upright edges are in line with: the centre of mass of the area `path` encloses,
/// an open path closed by a straight line. Where the path encloses no area, or its loops cancel out
/// so far that the point lies outside its box, it is the middle of the box.
fn centre_of(path: &BezPath) -> Point {
    let bounds = path.bounding_box();
    let middle = bounds.center();
    // Measured from the middle, so that far from the origin no digits are lost.
    let mut shape = Affine::translate(-middle.to_vec2()) * path.clone();
    if !matches!(shape.elements().last(), None | Some(PathEl::ClosePath)) {
        shape.close_path();
    }
    let (area, moments) = (shape.area(), shape.moments());
    let of_mass = middle + Vec2::new(moments.moment_x, moments.moment_y) / area;
    let encloses = area.abs() > 1e-6 * bounds.size().to_vec2().hypot2();
    if encloses && bounds.contains(of_mass) { of_mass } else { middle }
}

/// How a letter under Gravity stands where the path runs in direction `angle` and the centre lies
/// `to_centre` from there: its level edges run along the path, and its upright ones lean along it
/// until they are in line with the centre. The letter keeps its height across the path.
fn leaning(to_centre: Vec2, angle: f64) -> Affine {
    let (sin, cos) = angle.sin_cos();
    let along = to_centre.x * cos + to_centre.y * sin;
    let below = to_centre.y * cos - to_centre.x * sin;
    let steepest = STEEPEST.tan();
    // A centre on the line the letter stands on, as on a straight path, is no way up.
    let lean = if below.abs() > 1e-6 * to_centre.hypot() { (along / below).clamp(-steepest, steepest) } else { 0.0 };
    Affine::rotate(angle) * Affine::new([1.0, 0.0, lean, 1.0, 0.0, 0.0])
}

/// How letters stand where the path runs in direction `angle` when they don't turn with it
/// (`effect` is Skew, 3D Ribbon or Stair Step). Where the path runs leftwards they are given a half
/// turn, so they stay on their side of the path and read in the same order as letters that turn.
fn upright(effect: PathEffect, angle: f64) -> Affine {
    let (sin, cos) = angle.sin_cos();
    let half_turn = cos < LEFTWARDS;
    let k = if half_turn { -1.0 } else { 1.0 };
    let lean = (k * sin).atan2(k * cos).clamp(-STEEPEST, STEEPEST).tan();
    match effect {
        PathEffect::Skew => Affine::new([k, k * lean, 0.0, k, 0.0, 0.0]),
        PathEffect::Ribbon3d => Affine::new([k, 0.0, -k * lean, k, 0.0, 0.0]),
        _ => Affine::new([k, 0.0, 0.0, k, 0.0, 0.0]),
    }
}

/// Type on a path: between the composed line (x along it, y as composed) and the frame's path
/// space, as [`path_glyphs`] places the glyphs.
pub struct PathTextMap {
    warp: PathWarp,
    start: f64,
    /// The length between the brackets.
    length: f64,
    /// Line y that sits on the path (the alignment), and the line's baseline, top and bottom.
    on: f64,
    baseline: f64,
    top: f64,
    bottom: f64,
    effect: PathEffect,
    /// What Gravity's letters are in line with ([`centre_of`]); `None` for the other effects.
    centre: Option<Point>,
    /// How far the letters stand off the path, towards their tops.
    lift: f64,
    /// The letters of the line; `None` where each part of the line lies on the path at its own x,
    /// turned with it: Rainbow on the middle of the stroke, without spacing.
    letters: Option<Letters>,
}

impl PathTextMap {
    /// The map of `item` (type on a path) for its composed frame `ft`; None for other frames.
    pub fn new(item: &Item, ft: &FrameText) -> Option<Self> {
        let pt = item.text_frame()?.options.path.as_ref()?;
        Some(Self::on_path(&item.path.to_bezpath(), pt, item.stroke.drawn_weight(), ft))
    }

    /// The map of the composed frame `ft` laid on `path` (in frame space), which has a stroke of
    /// weight `stroke`, with options `pt`.
    pub fn on_path(path: &BezPath, pt: &PathType, stroke: f64, ft: &FrameText) -> Self {
        let warp = PathWarp::new(path, pt.flip).wrapping(ft.path_wraps);
        let start = if warp.is_closed() { warp.normalize_start(pt.start) } else { pt.start };
        let length = warp.span(pt.start, pt.end);
        let centre = (pt.effect == PathEffect::Gravity).then(|| centre_of(path));
        let lift = match pt.to_path {
            PathSide::Top => stroke / 2.0,
            PathSide::Center => 0.0,
            PathSide::Bottom => -stroke / 2.0,
        };
        let (on, baseline, top, bottom) = (0.0, 0.0, 0.0, 0.0);
        let mut map = PathTextMap { warp, start, length, on, baseline, top, bottom, effect: pt.effect, centre, lift, letters: None };
        if let Some(line) = ft.lines.first() {
            map.take_line(line, pt);
        }
        map
    }

    /// Maps `line` from here on.
    fn take_line(&mut self, line: &Line, pt: &PathType) {
        self.on = on_path_y(line, pt.align);
        (self.baseline, self.top, self.bottom) = (line.baseline, line.baseline - line.ascent, line.baseline + line.descent);
        self.letters = None;
        if self.effect == PathEffect::Rainbow && self.lift == 0.0 && pt.spacing <= 0.0 {
            return;
        }
        let mut letters = Letters::of(line);
        if pt.spacing > 0.0 {
            letters.close_up(pt.spacing, line.align, |x| self.warp.at(self.start + x).map_or(0.0, |(_, angle)| angle));
        }
        self.letters = Some(letters);
    }

    /// How letters stand at point `q` of the path, where it runs in direction `angle`.
    fn stance(&self, q: Point, angle: f64) -> Affine {
        match (self.centre, self.effect) {
            (Some(centre), _) => leaning(centre - q, angle),
            (None, PathEffect::Rainbow | PathEffect::Gravity) => Affine::rotate(angle),
            (None, effect) => upright(effect, angle),
        }
    }

    /// The placement every use of the path shares. A stretch of the line that rests on the path at
    /// line x `foot`, moved back along it by `shift`: where that point of the line lands, and how the
    /// line is turned or sheared around it.
    fn rest(&self, foot: f64, shift: f64) -> Option<(Point, Affine)> {
        let (q, angle) = self.warp.at(self.start + foot - shift)?;
        let stance = self.stance(q, angle);
        if self.lift == 0.0 {
            return Some((q, stance));
        }
        // Off the path on the side the letters' tops are.
        let side = Vec2::new(angle.sin(), -angle.cos());
        let top = (stance * Point::new(0.0, -1.0)).to_vec2();
        let lift = if top.dot(side) < -1e-6 { -self.lift } else { self.lift };
        Some((q + side * lift, stance))
    }

    /// Where the letter `l` rests on the path when its middle is at `centre`, and how far it is moved
    /// back: Stair Step's letters rest on their left edge.
    fn foot(&self, l: &Letter, centre: f64) -> (f64, f64) {
        (if self.effect == PathEffect::StairStep { l.x0 } else { centre }, l.shift)
    }

    /// [`Self::foot`] of the line around `x`, for what is drawn between the letters or across them.
    fn foot_at(&self, x: f64) -> (f64, f64) {
        match &self.letters {
            None => (x, 0.0),
            Some(letters) if self.effect == PathEffect::StairStep => letters.at_caret(x).map_or((x, 0.0), |l| self.foot(l, x)),
            Some(letters) => (x, letters.shift_at(x)),
        }
    }

    fn placed(&self, (foot, shift): (f64, f64)) -> Option<Affine> {
        let (q, stance) = self.rest(foot, shift)?;
        Some(Affine::translate(q.to_vec2()) * stance * Affine::translate((-foot, -self.on)))
    }

    /// The transform that carries the composed line around line x `x` onto the path. None on a path
    /// without a length.
    pub fn place(&self, x: f64) -> Option<Affine> {
        self.placed(self.foot_at(x))
    }

    /// [`Self::place`] for glyph `g` of the line, which is carried whole.
    pub(crate) fn place_glyph(&self, g: &PlacedGlyph) -> Option<Affine> {
        let centre = g.x + g.adv / 2.0;
        let letter = self.letters.as_ref().and_then(|letters| letters.of_glyph(g));
        self.placed(letter.map_or((centre, 0.0), |l| self.foot(l, centre)))
    }

    /// A point of the composed line, on the path: along it by x, across it by y.
    pub fn to_path(&self, p: Point) -> Point {
        let (foot, shift) = self.foot_at(p.x);
        match self.rest(foot, shift) {
            Some((q, stance)) => q + (stance * Point::new(p.x - foot, p.y - self.on)).to_vec2(),
            None => p,
        }
    }

    /// The part of the composed line from `x.0` to `x.1` and from `y.0` down to `y.1`, on the path:
    /// pieces with their corners in order, from the first one's top left. They bend with the path,
    /// or go up and down with the letters of Stair Step.
    pub fn band(&self, x: (f64, f64), y: (f64, f64)) -> Vec<[Point; 4]> {
        let corners = |a: f64, b: f64| [Point::new(a, y.0), Point::new(b, y.0), Point::new(b, y.1), Point::new(a, y.1)];
        if self.effect == PathEffect::StairStep
            && let Some(letters) = self.letters.as_ref().filter(|letters| letters.iter().next().is_some())
        {
            let mut starts: Vec<f64> = letters.iter().map(|l| l.x0).collect();
            starts.push(f64::INFINITY);
            let from = |k: usize| if k == 0 { f64::NEG_INFINITY } else { starts[k] };
            let steps = letters.iter().enumerate().map(|(k, l)| (l, x.0.max(from(k)), x.1.min(starts[k + 1])));
            return steps
                .filter(|(_, a, b)| b - a > 1e-6)
                .filter_map(|(l, a, b)| self.placed(self.foot(l, a)).map(|m| corners(a, b).map(|p| m * p)))
                .collect();
        }
        let n = ((x.1 - x.0) / 2.0).ceil().clamp(1.0, 2000.0) as usize;
        let at = |k: usize| x.0 + (x.1 - x.0) * k as f64 / n as f64;
        (0..n).map(|k| corners(at(k), at(k + 1)).map(|p| self.to_path(p))).collect()
    }

    /// A point of the path space, on the composed line: how far along the path its nearest point
    /// is, at the baseline (for hit testing). Where the letters don't just turn with the path it is
    /// the nearest point of the letter there.
    pub fn to_line(&self, p: Point) -> Point {
        if let Some(x) = self.nearest_letter(p) {
            return Point::new(x, self.baseline);
        }
        let x = self.warp.nearest(p) - self.start;
        if !self.warp.is_closed() {
            return Point::new(x, self.baseline);
        }
        // The rest of a closed path, between the brackets, is shared out: the half after the end
        // bracket is past the line's end, the half before the start bracket in front of it.
        let len = self.warp.length();
        let x = x.rem_euclid(len);
        let gap = len - self.length;
        let before = x > self.length + gap / 2.0 || x > len - 1e-6;
        Point::new(if before { x - len } else { x }, self.baseline)
    }

    /// The line x of the point nearest `p` on any letter. Of letters that lie over each other there
    /// it is one that shows before a space, and then the one with its middle closest.
    fn nearest_letter(&self, p: Point) -> Option<f64> {
        let mut best: Option<(f64, (bool, f64), f64)> = None;
        for l in self.letters.iter().flat_map(Letters::iter) {
            let Some(m) = self.placed(self.foot(l, l.centre)) else { continue };
            let inside = m.inverse() * p;
            let near = Point::new(inside.x.max(l.x0).min(l.x1), inside.y.max(self.top).min(self.bottom));
            let away = (m * near).distance(p);
            // In both directions: where Stair Step climbs steeply the letters stand on each other.
            let middle = Point::new((l.x0 + l.x1) / 2.0, (self.top + self.bottom) / 2.0);
            let across = (near.x - middle.x) / (l.x1 - l.x0);
            let up = (near.y - middle.y) / (self.bottom - self.top).max(1e-9);
            let off = (!l.shown, across.hypot(up));
            let nearer = best.is_none_or(|(d, o, _)| away < d - 1e-6 || away <= d + 1e-6 && off < o);
            if away.is_finite() && nearer {
                best = Some((away, off, near.x));
            }
        }
        best.map(|(_, _, x)| x)
    }
}

/// Each visible glyph of a type-on-a-path frame placed on the path, which has a stroke of weight
/// `stroke`: its outline in frame space (grouped by run style).
pub fn path_glyphs(cs: &ComposedStory, ft: &FrameText, path: &BezPath, pt: &PathType, stroke: f64) -> Vec<(u32, BezPath)> {
    let db = designcraft_fonts::FontDb::global();
    let mut map = PathTextMap::on_path(path, pt, stroke, ft);
    let mut runs: Vec<(u32, BezPath)> = Vec::new();
    for (i, l) in ft.lines.iter().enumerate() {
        if i > 0 {
            map.take_line(l, pt);
        }
        for g in l.glyphs.iter().filter(|g| g.visible) {
            let outline = db.outline(&g.face, g.gid);
            if outline.elements().is_empty() {
                continue;
            }
            let style = &cs.styles[g.style as usize];
            let Some(place) = map.place_glyph(g) else { continue };
            let skew = if style.skew != 0.0 { Affine::new([1.0, 0.0, -style.skew.to_radians().tan(), 1.0, 0.0, 0.0]) } else { Affine::IDENTITY };
            let shatai = style.shatai_xf(g, l.baseline).unwrap_or(Affine::IDENTITY);
            let m = place * shatai * Affine::translate((g.x, l.baseline + g.y)) * skew * Affine::scale_non_uniform(g.sx, g.sy);
            let k = match runs.iter().position(|r| r.0 == g.style) {
                Some(k) => k,
                None => {
                    runs.push((g.style, BezPath::new()));
                    runs.len() - 1
                }
            };
            let bp = &mut runs[k].1;
            bp.extend((m * outline.as_ref().clone()).elements().iter().copied());
        }
    }
    runs
}
