//! The marks of type on a path: the start and end brackets, the centre mark between them and the
//! ports of its thread, all standing on the path. Also the stretch of a path a click or drag along
//! it gives new type.

use designcraft_doc::{Document, Item, ItemId, PathType};
use designcraft_geom::warp::{PathWarp, Stretch};
use designcraft_geom::{Affine, BezPath, Point, Vec2};
use serde_json::{Value, json};

use crate::thread::PORT_SIZE_PX;
use crate::{Overlay, OverlayRole, ToolContext};

/// Half the length of a bracket, in screen pixels.
const BRACKET_PX: f64 = 9.0;
/// Half the length of the centre mark, and half the width of its diamond, in screen pixels.
const CENTRE_PX: f64 = 6.0;
const DIAMOND_PX: f64 = 2.5;
/// Between a bracket and the port beside it, in screen pixels.
const PORT_GAP_PX: f64 = 1.0;
/// A drag along a path shorter than this (points) is a click.
const MIN_SPAN: f64 = 1.0;

/// A mark on type on a path.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PathMark {
    Start,
    Centre,
    End,
    InPort,
    OutPort,
}

/// Where the marks of one type-on-a-path object stand.
#[derive(Clone, Debug)]
pub struct PathMarks {
    warp: PathWarp,
    stretch: Stretch,
    /// The object's own space → the space the marks are placed in.
    xf: Affine,
    /// A screen pixel in that space.
    px: f64,
}

/// A point of the path with the unit directions the text runs in and its ascenders point in.
struct Place {
    at: Point,
    along: Vec2,
    up: Vec2,
}

impl PathMarks {
    /// The marks of `it`, whose own space `xf` maps to the canvas, at `zoom` screen pixels per
    /// point; `None` when it isn't type on a path.
    pub fn of(doc: &Document, it: &Item, xf: Affine, zoom: f64) -> Option<Self> {
        let (warp, stretch) = doc.path_type_stretch(it)?;
        Some(Self::on(warp, stretch, xf, zoom))
    }

    fn on(warp: PathWarp, stretch: Stretch, xf: Affine, zoom: f64) -> Self {
        Self { warp, stretch, xf, px: 1.0 / zoom.max(1e-9) }
    }

    pub fn stretch(&self) -> Stretch {
        self.stretch
    }

    /// The path they stand on.
    pub(crate) fn warp(&self) -> &PathWarp {
        &self.warp
    }

    /// How far `p` is from the path at `distance` along it, towards the side the ascenders are on.
    pub(crate) fn height(&self, distance: f64, p: Point) -> Option<f64> {
        let Place { at, up, .. } = self.place(distance)?;
        Some((p - at).dot(up))
    }

    /// The length of one point of the path there, in the space the marks are placed in.
    pub(crate) fn scale(&self, distance: f64) -> f64 {
        self.warp.at(distance).map_or(1.0, |(_, a)| {
            let along = Vec2::new(a.cos(), a.sin());
            (self.xf * along.to_point() - self.xf * Point::ZERO).hypot()
        })
    }

    fn place(&self, distance: f64) -> Option<Place> {
        let (p, a) = self.warp.at(distance)?;
        let at = self.xf * p;
        let along = self.xf * (p + Vec2::new(a.cos(), a.sin())) - at;
        let along = along / along.hypot().max(1e-9);
        let across = Vec2::new(-along.y, along.x);
        // Which side is up follows the object, mirrored ones too.
        let ascender = self.xf * (p + Vec2::new(a.sin(), -a.cos())) - at;
        let up = if across.dot(ascender) < 0.0 { -across } else { across };
        (at.is_finite() && along.is_finite()).then_some(Place { at, along, up })
    }

    fn distance(&self, mark: PathMark) -> f64 {
        match mark {
            PathMark::Start | PathMark::InPort => self.stretch.start,
            PathMark::Centre => self.stretch.centre,
            PathMark::End | PathMark::OutPort => self.stretch.end,
        }
    }

    /// The middle of `mark`: on the path for the brackets and the centre mark. A port is a square
    /// at its bracket's end on the ascenders' side, on the outside of the text.
    pub fn point(&self, mark: PathMark) -> Option<Point> {
        let Place { at, along, up } = self.place(self.distance(mark))?;
        let out = match mark {
            PathMark::Start | PathMark::Centre | PathMark::End => return Some(at),
            PathMark::InPort => -1.0,
            PathMark::OutPort => 1.0,
        };
        Some(at + (up * (BRACKET_PX + PORT_SIZE_PX / 2.0) + along * out * (PORT_SIZE_PX / 2.0 + PORT_GAP_PX)) * self.px)
    }

    fn near(&self, mark: PathMark, half: f64, p: Point) -> bool {
        self.point(mark).is_some_and(|at| (at - p).hypot() <= half * self.px)
    }

    /// The bracket or the centre mark under `p`. The end bracket comes first: with both brackets at
    /// one point, it can still be pulled back.
    pub fn hit(&self, p: Point) -> Option<PathMark> {
        [(PathMark::End, BRACKET_PX), (PathMark::Start, BRACKET_PX), (PathMark::Centre, CENTRE_PX)]
            .into_iter()
            .find(|(mark, half)| self.near(*mark, *half, p))
            .map(|(mark, _)| mark)
    }

    /// The brackets, each a line across the path with a short tick pointing at the text.
    fn brackets(&self, role: OverlayRole) -> Vec<Overlay> {
        let mut out = Vec::new();
        for (mark, towards) in [(PathMark::Start, 1.0), (PathMark::End, -1.0)] {
            let Some(Place { at, along, up }) = self.place(self.distance(mark)) else { continue };
            let half = up * BRACKET_PX * self.px;
            let foot = at - half;
            out.push(Overlay::Line { a: at + half, b: foot, role, dashed: false });
            out.push(Overlay::Line { a: foot, b: foot + along * towards * BRACKET_PX * 0.6 * self.px, role, dashed: false });
        }
        out
    }

    /// The centre mark: a shorter line across the path with a diamond on it.
    fn centre(&self, role: OverlayRole) -> Vec<Overlay> {
        let Some(Place { at, along, up }) = self.place(self.stretch.centre) else { return vec![] };
        let half = up * CENTRE_PX * self.px;
        let (a, b) = (along * DIAMOND_PX * self.px, up * DIAMOND_PX * self.px);
        let mut diamond = BezPath::new();
        diamond.move_to(at + b);
        for corner in [at + a, at - b, at - a] {
            diamond.line_to(corner);
        }
        diamond.close_path();
        vec![Overlay::Line { a: at + half, b: at - half, role, dashed: false }, Overlay::Path { path: diamond, role, dashed: false }]
    }
}

fn marks_of(cx: &ToolContext, id: ItemId) -> Option<PathMarks> {
    let it = cx.doc.item(id)?;
    it.text_frame()?.options.path.as_ref()?;
    PathMarks::of(cx.doc, it, cx.item_canvas_xf(id)? * it.xf, cx.zoom)
}

/// The bracket or centre mark of a selected type-on-a-path object under `p` (canvas).
pub fn mark_at(cx: &ToolContext, p: Point) -> Option<(ItemId, PathMark)> {
    cx.selection.items.iter().filter(|id| !cx.doc.is_locked(**id)).find_map(|id| Some((*id, marks_of(cx, *id)?.hit(p)?)))
}

/// The brackets and the centre mark of object `id` in the colour of its layer; nothing when it
/// isn't type on a path.
pub(crate) fn overlays(cx: &ToolContext, id: ItemId) -> Vec<Overlay> {
    let Some(marks) = marks_of(cx, id) else { return vec![] };
    let role = layer_role(cx, id);
    let mut out = marks.brackets(role);
    out.extend(marks.centre(role));
    out
}

fn layer_role(cx: &ToolContext, id: ItemId) -> OverlayRole {
    cx.doc.item(id).and_then(|it| cx.doc.layer(it.layer)).map_or(OverlayRole::ObjectDefault, |l| OverlayRole::Layer(l.color))
}

/// What to say when type was put on the stretch `covered` of a path: the
/// [`Action::Status`](crate::Action::Status) text and its values.
pub fn placed_message(doc: &Document, covered: &Stretch) -> (String, Value) {
    let measure = |v: f64| designcraft_geom::format_measure(v, doc.settings.horizontal_units);
    if covered.whole_loop {
        return ("Type on a path placed all the way round from {start}.".into(), json!({"start": measure(covered.start)}));
    }
    ("Type on a path placed from {start} to {end}.".into(), json!({"start": measure(covered.start), "end": measure(covered.end)}))
}

/// A path that is getting type: the press on it and how far along it the pointer has gone since.
#[derive(Clone, Debug)]
pub struct Placing {
    warp: PathWarp,
    from: f64,
    last: f64,
    /// The way gone from `from`, back being negative.
    travel: f64,
}

impl Placing {
    /// A press on the path of `it` at `p` (its own space).
    pub fn at(doc: &Document, it: &Item, p: Point) -> Self {
        let warp = doc.path_type_warp(it, &PathType::default());
        let from = warp.nearest(p);
        // The first anchor is both ends of a closed path.
        let from = if warp.is_closed() && from >= warp.length() { 0.0 } else { from };
        Self { warp, from, last: from, travel: 0.0 }
    }

    /// The pointer went on to `p`. On a closed path it goes the shorter way round from where it
    /// was, over the first anchor too.
    pub fn go_to(&mut self, p: Point) {
        let to = self.warp.nearest(p);
        let len = self.warp.length();
        self.travel = (self.travel + self.warp.way(self.last, to)).max(-len).min(len);
        self.last = to;
    }

    /// The brackets the type gets: `None` for the end leaves it the rest of the path.
    pub fn span(&self) -> (f64, Option<f64>) {
        let len = self.warp.length();
        if self.travel.abs() < MIN_SPAN {
            return (self.from, None);
        }
        let on_path = |s: f64| if self.warp.is_closed() { self.warp.normalize_start(s) } else { s.max(0.0).min(len) };
        let (start, end) = if self.travel < 0.0 { (self.from + self.travel, self.from) } else { (self.from, self.from + self.travel) };
        let whole_loop = self.warp.is_closed() && self.travel.abs() >= len;
        (on_path(start), (!whole_loop).then(|| on_path(end)))
    }

    /// The stretch of the path the type gets.
    pub fn stretch(&self) -> Stretch {
        let (start, end) = self.span();
        self.warp.stretch(start, end)
    }

    /// The brackets of [`Self::span`], drawn on the path of object `id`.
    pub(crate) fn overlays(&self, cx: &ToolContext, id: ItemId) -> Vec<Overlay> {
        let Some(xf) = cx.item_canvas_xf(id).zip(cx.doc.item(id)).map(|(xf, it)| xf * it.xf) else { return vec![] };
        PathMarks::on(self.warp.clone(), self.stretch(), xf, cx.zoom).brackets(layer_role(cx, id))
    }
}
