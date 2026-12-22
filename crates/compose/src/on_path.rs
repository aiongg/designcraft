//! Type on a path: the one line a path frame holds, and where it lies along the path.

use designcraft_doc::{Document, Item, PathAlign, PathType, Story, TextFrameOptions};
use designcraft_geom::warp::PathWarp;
use designcraft_geom::{Affine, BezPath, Point, Rect, Vec2};

use crate::breaker::{self, Spacing};
use crate::shape::{Glyph, SOFT_HYPHEN};
use crate::{ComposedStory, Cursor, FrameSpec, FrameText, Line, LineFit, LineFitInput, NoteColumn};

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
    let LineFitInput { doc, story, cols, opts, out, cur, notes, frame, column, line_glyphs, baseline, descent, carry, rest, measure, spacing, .. } =
        input;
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

/// Type on a path: between the composed line (x along it, y as composed) and the frame's path
/// space, as [`path_glyphs`] places the glyphs.
pub struct PathTextMap {
    warp: PathWarp,
    start: f64,
    /// The length between the brackets.
    length: f64,
    /// Line y that sits on the path (the alignment), and the line's baseline.
    on: f64,
    baseline: f64,
}

impl PathTextMap {
    /// The map of `item` (type on a path) for its composed frame `ft`; None for other frames.
    pub fn new(item: &Item, ft: &FrameText) -> Option<Self> {
        let pt = item.text_frame()?.options.path.as_ref()?;
        Some(Self::on_path(&item.path.to_bezpath(), pt, ft))
    }

    /// The map of the composed frame `ft` laid on `path` (in frame space) with options `pt`.
    pub fn on_path(path: &BezPath, pt: &PathType, ft: &FrameText) -> Self {
        let warp = PathWarp::new(path, pt.flip).wrapping(ft.path_wraps);
        let start = if warp.is_closed() { warp.normalize_start(pt.start) } else { pt.start };
        let length = warp.span(pt.start, pt.end);
        let (on, baseline) = ft.lines.first().map_or((0.0, 0.0), |l| (on_path_y(l, pt.align), l.baseline));
        PathTextMap { warp, start, length, on, baseline }
    }

    /// The transform that carries the composed line around line x `x` onto the path: x along the
    /// path, turned with the path's direction there. None past the path's end.
    pub fn place(&self, x: f64) -> Option<Affine> {
        self.place_on(x, self.on)
    }

    /// [`Self::place`] for a line whose y `on` sits on the path.
    fn place_on(&self, x: f64, on: f64) -> Option<Affine> {
        let (q, a) = self.warp.at(self.start + x)?;
        Some(Affine::translate(q.to_vec2()) * Affine::rotate(a) * Affine::translate((-x, -on)))
    }

    /// A point of the composed line, on the path: along it by x, across it by y.
    pub fn to_path(&self, p: Point) -> Point {
        match self.warp.at(self.start + p.x) {
            Some((q, a)) => q + Vec2::new(-a.sin(), a.cos()) * (p.y - self.on),
            None => p,
        }
    }

    /// A point of the path space, on the composed line: how far along the path its nearest point
    /// is, at the baseline (for hit testing).
    pub fn to_line(&self, p: Point) -> Point {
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
}

/// Each visible glyph of a type-on-a-path frame placed on the path: its outline in frame space
/// (grouped by run style).
pub fn path_glyphs(cs: &ComposedStory, ft: &FrameText, path: &BezPath, pt: &PathType) -> Vec<(u32, BezPath)> {
    let db = designcraft_fonts::FontDb::global();
    let map = PathTextMap::on_path(path, pt, ft);
    let mut runs: Vec<(u32, BezPath)> = Vec::new();
    for l in &ft.lines {
        let on = on_path_y(l, pt.align);
        for g in l.glyphs.iter().filter(|g| g.visible) {
            let outline = db.outline(&g.face, g.gid);
            if outline.elements().is_empty() {
                continue;
            }
            let style = &cs.styles[g.style as usize];
            let Some(place) = map.place_on(g.x + g.adv / 2.0, on) else { continue };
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
