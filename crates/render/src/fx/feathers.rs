//! The feathers: basic, directional and gradient. They fade the object with its inner effects.
//!
//! The object level and the Fill level fade from the object's path, or from the box round what it paints. The Stroke,
//! Text and Graphic levels and a group fade from the edges of what they paint, and so does a directional feather with
//! Leading Edges or All Edges on any object: that is read from the painted coverage, drawn once offscreen
//! ([`Renderer::painted_cover`]), and the fade is made from its pixels.

use std::sync::Arc;

use designcraft_compose::ShownOn;
use designcraft_doc::{DirectionalFeather, DirectionalShape, FeatherCorners, Item, Level};
use designcraft_geom::{Affine, BezPath, PathEl, Point, Rect, Shape, Vec2};
use vello_cpu::color::PremulRgba8;
use vello_cpu::peniko::{self, BlendMode, Compose, Mix};
use vello_cpu::{Pixmap, RenderContext, kurbo};

use super::noise::{Grain, GrainKind, apply_fade_noise};
use super::shadows::dilate;
use super::{Caster, MAX_BLUR_SPREAD, blur, bound, drawn_as_group, max_scale, painted_reach, text_margin};
use crate::{Frame, Renderer};

/// Whether `it` has a feather turned on.
pub(crate) fn feathered(it: &Item) -> bool {
    let e = &it.effects;
    e.feather > 0.0 || e.directional_feather.on || e.gradient_feather.on
}

/// An object's feathers, ready to fade what it draws ([`Renderer::fade`]).
pub(crate) struct Feathers<'a> {
    who: Caster<'a>,
    /// The spread-space box of what the feathers fade.
    reach: Rect,
    basic: Basic,
    /// Whether the feathers follow what the object paints instead of its path.
    painted: bool,
    sides: Sides,
}

/// What a basic feather fades from.
enum Basic {
    Off,
    /// The object's path, which also clips the object.
    Path,
    /// The edges of what it paints: its coverage, inset. None when it paints nothing in view.
    Painted(Option<Mask>),
}

/// What a directional feather fades from.
enum Sides {
    Off,
    /// The sides of a box in the object's space.
    Box(Rect),
    /// The contour of what it paints: how much of each pixel stays. None when it paints nothing.
    Contour(Option<Mask>),
}

/// An alpha image over part of the spread.
struct Mask {
    image: Arc<Pixmap>,
    to_spread: Affine,
}

impl Mask {
    fn new(alpha: impl Iterator<Item = u8>, cover: &Cover) -> Mask {
        let data = alpha.map(|a| PremulRgba8 { r: 0, g: 0, b: 0, a }).collect();
        Mask { image: Arc::new(Pixmap::from_parts(data, cover.w as u16, cover.h as u16)), to_spread: cover.to_spread }
    }

    /// Paints the image on `c`; with `carried` its border pixels go on over all of `c`.
    fn draw(&self, c: &mut RenderContext, view: Affine, carried: bool) {
        c.set_paint(vello_cpu::Image { image: vello_cpu::ImageSource::Pixmap(self.image.clone()), sampler: peniko::ImageSampler::default() });
        if carried {
            c.set_transform(Affine::IDENTITY);
            c.set_paint_transform(view * self.to_spread);
            c.fill_rect(&window(c));
            c.reset_paint_transform();
        } else {
            c.set_transform(view * self.to_spread);
            c.fill_rect(&Rect::new(0.0, 0.0, f64::from(self.image.width()), f64::from(self.image.height())));
        }
    }
}

fn window(c: &RenderContext) -> Rect {
    Rect::new(0.0, 0.0, f64::from(c.width()), f64::from(c.height()))
}

/// What an object paints, pixel by pixel, on a grid along the object's own axes (or turned from them), so that the
/// fades keep to those axes when the object is turned on the page.
struct Cover {
    /// How much of each pixel the painted shape covers ([`shape_cover`]), row by row.
    pixels: Vec<u8>,
    w: usize,
    h: usize,
    /// Pixels to a point of the object's space.
    scale: f64,
    to_spread: Affine,
}

/// How much of each pixel lies inside the shape painted as `alpha` (`w` × `h`). How opaque the paint is does not count:
/// only a pixel beside an unpainted one is an edge, covered as much as its alpha against the most opaque one next to
/// it says. A half-transparent object has the shape of an opaque one, and there is no edge where two objects overlap.
fn shape_cover(alpha: &[u8], w: usize, h: usize) -> Vec<u8> {
    let mut out = alpha.to_vec();
    for (i, o) in out.iter_mut().enumerate().filter(|(_, o)| !matches!(**o, 0 | 255)) {
        let (x, y) = (i % w, i / w);
        let (mut least, mut most) = (*o, *o);
        for ny in y.saturating_sub(1)..=(y + 1).min(h - 1) {
            for nx in x.saturating_sub(1)..=(x + 1).min(w - 1) {
                let a = alpha[ny * w + nx];
                (least, most) = (least.min(a), most.max(a));
            }
        }
        *o = if least > 0 { 255 } else { ((u32::from(*o) * 255 + u32::from(most) / 2) / u32::from(most)).max(1) as u8 };
    }
    out
}

/// One of the four directions a directional feather fades in, in the order of its widths.
#[derive(Clone, Copy, Debug)]
enum Side {
    Top,
    Left,
    Bottom,
    Right,
}

impl Side {
    const ALL: [Side; 4] = [Side::Top, Side::Left, Side::Bottom, Side::Right];

    /// The way in from the side.
    fn inward(self) -> Vec2 {
        match self {
            Side::Top => Vec2::new(0.0, 1.0),
            Side::Left => Vec2::new(1.0, 0.0),
            Side::Bottom => Vec2::new(0.0, -1.0),
            Side::Right => Vec2::new(-1.0, 0.0),
        }
    }

    /// The rays going in from the side over a `w` × `h` image: how many, and how many pixels each has.
    fn rays(self, w: usize, h: usize) -> (usize, usize) {
        if matches!(self, Side::Top | Side::Bottom) { (w, h) } else { (h, w) }
    }

    /// The index of pixel `i` of `ray`, counted from the side.
    fn pixel(self, w: usize, h: usize, ray: usize, i: usize) -> usize {
        match self {
            Side::Top => i * w + ray,
            Side::Left => ray * w + i,
            Side::Bottom => (h - 1 - i) * w + ray,
            Side::Right => ray * w + (w - 1 - i),
        }
    }
}

/// Where the ramp of `side` starts and ends for a fade of `width` from the sides of `b`, the four directions turned
/// counterclockwise by `angle` degrees: at the line across its direction that touches the box.
fn ramp_line(b: Rect, side: Side, width: f64, angle: f64) -> (Point, Point) {
    let inward = side.inward();
    if angle == 0.0 {
        let start = match side {
            Side::Top | Side::Left => Point::new(b.x0, b.y0),
            Side::Bottom => Point::new(b.x0, b.y1),
            Side::Right => Point::new(b.x1, b.y0),
        };
        return (start, start + inward * width);
    }
    let d = Affine::rotate(-angle.to_radians()) * inward.to_point();
    let d = d.to_vec2();
    let half = (b.width() * d.x.abs() + b.height() * d.y.abs()) / 2.0;
    let start = b.center() - d * half;
    (start, start + d * width)
}

/// The share of its width a feather with `choke` percent fades over.
fn unchoked(choke: f64) -> f64 {
    (1.0 - choke.clamp(0.0, 100.0) / 100.0).max(0.01)
}

/// How far behind the edge its paint starts at the centre of each pixel of `line` lies, in pixels, into `out`. The edge
/// is the first one, or with `again` the last one before the pixel, where paint starts after a gap. Pixels before any
/// paint are infinitely far in front (-∞), and paint that is there from the first pixel on infinitely far behind (∞).
/// Returns whether there is any paint.
fn depths(line: &[u8], again: bool, out: &mut Vec<f64>) -> bool {
    out.clear();
    let mut depth = f64::NEG_INFINITY;
    let mut inside = false;
    for (i, &c) in line.iter().enumerate() {
        depth = if c > 0 && !inside && (again || depth == f64::NEG_INFINITY) {
            // The pixel's far part is covered, up to its centre when half of it is.
            if i == 0 { f64::INFINITY } else { f64::from(c) / 255.0 - 0.5 }
        } else {
            depth + 1.0
        };
        inside = c > 0;
        out.push(depth);
    }
    depth > f64::NEG_INFINITY
}

impl Cover {
    /// The box round the painted pixels: x and y from and to, in pixels.
    fn bounds(&self) -> Rect {
        let mut r = Rect::new(self.w as f64, self.h as f64, 0.0, 0.0);
        for (i, &c) in self.pixels.iter().enumerate() {
            if c == 0 {
                continue;
            }
            let (x, y, outside) = ((i % self.w) as f64, (i / self.w) as f64, 1.0 - f64::from(c) / 255.0);
            r = Rect::new(r.x0.min(x + outside), r.y0.min(y + outside), r.x1.max(x + 1.0 - outside), r.y1.max(y + 1.0 - outside));
        }
        r
    }

    /// The coverage with `by` pixels taken off at every edge: measured straight, or for `square` corners along the rows
    /// and then the columns, which keeps a corner a corner.
    fn inset(&self, by: f64, square: bool) -> Vec<u8> {
        if !square {
            let outside: Vec<u8> = self.pixels.iter().map(|c| 255 - c).collect();
            return dilate(&outside, self.w, self.h, by).into_iter().map(|a| 255 - a).collect();
        }
        let mut out = self.pixels.clone();
        let (mut line, mut before, mut after) = (Vec::new(), Vec::new(), Vec::new());
        for side in [Side::Left, Side::Top] {
            let (rays, len) = side.rays(self.w, self.h);
            for ray in 0..rays {
                line.clear();
                line.extend((0..len).map(|i| out[side.pixel(self.w, self.h, ray, i)]));
                if !depths(&line, true, &mut before) {
                    continue;
                }
                line.reverse();
                depths(&line, true, &mut after);
                for (i, d) in before.iter().enumerate() {
                    let c = &mut out[side.pixel(self.w, self.h, ray, i)];
                    let left = (d.min(after[len - 1 - i]) - by + 0.5).clamp(0.0, 1.0);
                    *c = (*c).min((left * 255.0).round() as u8);
                }
            }
        }
        out
    }

    /// How much of each pixel a directional feather leaves (0–1) that fades from the painted edges over `widths` pixels
    /// (top, left, bottom, right): along rays going straight in from each side, from the first edge they meet, or with
    /// `again` from every edge behind a gap too. Between the edges and past them the ramp goes on. A ray that meets no
    /// paint fades from the box round it all.
    fn ramps(&self, widths: [f64; 4], again: bool) -> Vec<f32> {
        let mut out = vec![1.0f32; self.pixels.len()];
        let b = self.bounds();
        let (mut line, mut depth) = (Vec::new(), Vec::new());
        for (side, width) in Side::ALL.into_iter().zip(widths) {
            if width.is_nan() || width <= 0.0 {
                continue;
            }
            let first = match side {
                Side::Top => b.y0,
                Side::Left => b.x0,
                Side::Bottom => self.h as f64 - b.y1,
                Side::Right => self.w as f64 - b.x1,
            };
            let (rays, len) = side.rays(self.w, self.h);
            for ray in 0..rays {
                line.clear();
                line.extend((0..len).map(|i| self.pixels[side.pixel(self.w, self.h, ray, i)]));
                let painted = depths(&line, again, &mut depth);
                for (i, d) in depth.iter().enumerate() {
                    let d = if painted { *d } else { i as f64 + 0.5 - first };
                    out[side.pixel(self.w, self.h, ray, i)] *= (d / width).clamp(0.0, 1.0) as f32;
                }
            }
        }
        out
    }
}

/// The box a directional feather is measured from, in the item's inner space: the edges of what
/// the object paints. A fill or a stroke paints the frame's path, and text its frame; a placed
/// graphic paints the part of the image the frame shows, so an image smaller than or offset in
/// its frame fades at its own edge, not in the empty part of the frame (as in InDesign).
fn painted_bounds(it: &Item) -> Rect {
    let frame = it.inner_bounds();
    if !it.fill.is_none() || !it.stroke.is_none() {
        return frame;
    }
    let Some(g) = it.graphic() else { return frame };
    let Some(shown) = g.shown_bounds(frame) else { return frame };
    // A clipping path crops the image further.
    let Some((path, even_odd)) = g.clip_region().filter(|(p, _)| !p.is_empty()) else { return shown };
    if even_odd {
        // An inverted clip keeps the graphic's rectangle minus the path, so the box ends where a
        // rectangular path removes a side of it, not at the combined region's outer edge.
        let Some(clip) = g.clip.as_ref() else { return shown };
        let mut excluded = clip.path.to_bezpath();
        excluded.apply_affine(g.xf);
        let hole = excluded.bounding_box();
        // Only a rectangular hole removes whole strips; any other shape leaves pixels inside its box.
        // It is one rectangle when it is a single subpath of straight lines that run along its
        // box's sides, from corner to corner, and covers the box once: such a path winds the same
        // number of times round every point inside the box, so covering it once means once
        // everywhere (a triangle drawn twice, or a bow tie, has diagonal sides).
        let corner = |p: Point| (p.x == hole.x0 || p.x == hole.x1) && (p.y == hole.y0 || p.y == hole.y1);
        let els = excluded.elements();
        let pts: Vec<Point> = els
            .iter()
            .filter_map(|e| match e {
                PathEl::MoveTo(p) | PathEl::LineTo(p) => Some(*p),
                _ => None,
            })
            .collect();
        let along_sides = pts.iter().zip(pts.iter().cycle().skip(1)).all(|(a, b)| a.x == b.x || a.y == b.y);
        let one_rect = els.iter().filter(|e| matches!(e, PathEl::MoveTo(_))).count() == 1
            && along_sides
            && els.iter().all(|e| match e {
                PathEl::MoveTo(p) | PathEl::LineTo(p) => corner(*p),
                PathEl::ClosePath => true,
                _ => false,
            });
        if !one_rect || (excluded.area().abs() - hole.area()).abs() > 1e-6 * hole.area().max(1.0) {
            return shown;
        }
        let kept = bounds_without(shown, hole);
        return if kept.width() > 0.0 && kept.height() > 0.0 { kept } else { shown };
    }
    let clipped = shown.intersect(path.bounding_box());
    if clipped.width() > 0.0 && clipped.height() > 0.0 { clipped } else { shown }
}

/// The bounds of `outer` once `hole` is removed: the union of the strips beside it (bounding
/// boxes), or a degenerate rect when nothing is left.
fn bounds_without(outer: Rect, hole: Rect) -> Rect {
    let h = outer.intersect(hole);
    if h.width() <= 0.0 || h.height() <= 0.0 {
        return outer;
    }
    let strips = [
        Rect::new(outer.x0, outer.y0, h.x0, outer.y1),
        Rect::new(h.x1, outer.y0, outer.x1, outer.y1),
        Rect::new(outer.x0, outer.y0, outer.x1, h.y0),
        Rect::new(outer.x0, h.y1, outer.x1, outer.y1),
    ];
    let mut kept: Option<Rect> = None;
    for s in strips {
        if s.width() > 0.0 && s.height() > 0.0 {
            kept = Some(kept.map_or(s, |k| k.union(s)));
        }
    }
    kept.unwrap_or(Rect::new(h.x0, h.y0, h.x0, h.y0))
}

/// Keep what was drawn in the current layer as much as `it`'s gradient feather says. Cover the
/// whole viewport: strokes, text and child effects can extend arbitrarily past the geometry,
/// and past the gradient's ends its end opacities carry on.
fn gradient_feather_mask(ctx: &mut RenderContext, f: &Frame, it: &Item, xf: Affine) {
    let gf = &it.effects.gradient_feather;
    let (p0, p1) = gf.points(it.feather_bounds());
    let stop = |o: f32, a: f32| peniko::ColorStop::from((o, peniko::Color::from_rgba8(0, 0, 0, (a.clamp(0.0, 1.0) * 255.0).round() as u8)));
    let stops: Vec<_> = gf.ramp().into_iter().map(|(o, a)| stop(o, a)).collect();
    let grad = if gf.radial {
        peniko::Gradient::new_radial(p0, (p1 - p0).hypot().max(1e-3) as f32).with_stops(stops.as_slice())
    } else {
        peniko::Gradient::new_linear(p0, p1).with_stops(stops.as_slice())
    };
    ctx.set_transform(Affine::IDENTITY);
    ctx.push_layer(None, Some(BlendMode::new(Mix::Normal, Compose::DestIn)), None, None, None);
    ctx.set_paint(grad);
    ctx.set_paint_transform(f.view * xf);
    ctx.fill_rect(&window(ctx));
    ctx.reset_paint_transform();
    ctx.pop_layer();
}

impl Renderer {
    /// Whether the feathers of `it` fade from the edges of what it paints: a group, and the proxy of a level that is
    /// not the frame's own shape.
    fn follows_paint(&self, it: &Item) -> bool {
        drawn_as_group(it) || matches!(self.proxy, Some(Level::Stroke | Level::Text | Level::Graphic))
    }

    /// The feathers that fade `who` when it is drawn on `ctx`, or None when it has none. `reach` is the spread-space box
    /// of what it paints. An object being drawn for its shape alone has none either.
    pub(crate) fn feathers_of<'a>(&mut self, ctx: &RenderContext, f: &Frame, who: Caster<'a>, reach: Rect) -> Option<Feathers<'a>> {
        let it = who.it;
        let e = &it.effects;
        let painted = self.follows_paint(it);
        // A basic feather of the object's own shape needs a shape with an inside.
        let basic = e.feather > 0.0 && (painted || it.path.is_closed());
        let df = &e.directional_feather;
        let sides = df.on && df.widths.iter().any(|w| *w > 0.0);
        if self.shapes_only || !(basic || sides || e.gradient_feather.on) {
            return None;
        }
        let margin = if painted { text_margin(it, reach) } else { 0.0 };
        let reach = reach.inflate(margin, margin);
        let basic = match (basic, painted) {
            (false, _) => Basic::Off,
            (true, false) => Basic::Path,
            (true, true) => Basic::Painted(self.inset_cover(ctx, f, who, reach)),
        };
        let sides = if sides { self.sides_of(ctx, f, who, reach, painted) } else { Sides::Off };
        Some(Feathers { who, reach, basic, painted, sides })
    }

    /// What `who` paints within `reach` (spread space), on a grid along its own axes turned counterclockwise by `turn`
    /// degrees, at `ctx`'s resolution, or a lower one within [`super::MAX_MASK_PIXELS`]. All of it, or with `near` only
    /// what lies within that many points of `ctx`'s edges, where a wide `near` lowers the resolution as a wide blur
    /// does. None when it paints nothing there.
    fn painted_cover(&mut self, ctx: &RenderContext, f: &Frame, who: Caster, reach: Rect, turn: f64, near: Option<f64>) -> Option<Cover> {
        let full = max_scale(f.view * who.xf).filter(|k| *k > 0.0)?;
        if who.xf.determinant().abs() < 1e-12 || f.view.determinant() == 0.0 {
            return None;
        }
        let coarser = near.map_or(1.0, |near| (near * full / MAX_BLUR_SPREAD).max(1.0));
        let per_point = full / coarser;
        // Spread to grid, and the part of the grid that is wanted.
        let grid = Affine::scale(per_point) * Affine::rotate(turn.to_radians()) * who.xf.inverse();
        let shown = (grid * f.view.inverse()).transform_rect_bbox(window(ctx));
        let wanted = match near {
            Some(near) => shown.inflate(near * per_point + 2.0, near * per_point + 2.0),
            None => grid.transform_rect_bbox(reach).inflate(2.0, 2.0),
        };
        if !wanted.is_finite() {
            return None;
        }
        // The silhouette is drawn as far as a distance from `ctx`'s own window, so the grid starts there.
        let grid = Affine::translate(-shown.origin().to_vec2()) * grid;
        let (wanted, own) = (wanted - shown.origin().to_vec2(), window(ctx));
        let past = [own.x0 - wanted.x0, own.y0 - wanted.y0, wanted.x1 - own.x1, wanted.y1 - own.y1].into_iter().fold(0.0, f64::max);
        let frame = Frame { view: grid, visible: reach, px: f.px * coarser, ..*f };
        let was = (self.bare, self.solid, self.shapes_only);
        (self.bare, self.solid, self.shapes_only) = (true, true, true);
        let silhouette = self.group_silhouette(ctx, &frame, who, reach, past * frame.px);
        (self.bare, self.solid, self.shapes_only) = was;
        let (alpha, w, h, to_spread) = silhouette?.pixels();
        // The grid is not stretched, so one number says how large its pixels are.
        let point = max_scale(who.xf.inverse() * to_spread).filter(|k| *k > 0.0)?;
        Some(Cover { pixels: shape_cover(&alpha, w, h), w, h, scale: 1.0 / point, to_spread })
    }

    /// What `who` paints, inset for its basic feather.
    fn inset_cover(&mut self, ctx: &RenderContext, f: &Frame, who: Caster, reach: Rect) -> Option<Mask> {
        let (width, sigma, _) = basic_shape(who.it);
        // The blur is in points of the spread; the grid has the object's own.
        let stretch = max_scale(who.xf).filter(|k| *k > 0.0)?;
        let cover = self.painted_cover(ctx, f, who, reach, 0.0, Some(width / 2.0 + sigma * 3.0 / stretch))?;
        let square = who.it.effects.feather_options.corners == FeatherCorners::Sharp;
        Some(Mask::new(cover.inset(width / 2.0 * cover.scale, square).into_iter(), &cover))
    }

    /// Where the directional feather of `who` fades from.
    fn sides_of(&mut self, ctx: &RenderContext, f: &Frame, who: Caster, reach: Rect, painted: bool) -> Sides {
        let it = who.it;
        let df: &DirectionalFeather = &it.effects.directional_feather;
        if df.shape == DirectionalShape::FirstEdgeOnly {
            if !painted {
                return Sides::Box(painted_bounds(it));
            }
            if self.proxy.is_none() {
                return Sides::Box(it.feather_bounds());
            }
            let Some(cover) = self.painted_cover(ctx, f, who, reach, 0.0, None) else { return Sides::Contour(None) };
            return Sides::Box((who.xf.inverse() * cover.to_spread).transform_rect_bbox(cover.bounds()));
        }
        // All of what it paints, in view or not: an edge outside the view is still the first one.
        let Some(cover) = self.painted_cover(ctx, f, who, reach, df.angle, None) else { return Sides::Contour(None) };
        let widths = df.widths.map(|w| bound(w) * unchoked(df.choke) * cover.scale);
        let left = cover.ramps(widths, df.shape == DirectionalShape::AllEdges);
        Sides::Contour(Some(Mask::new(left.into_iter().map(|v| (v * 255.0).round() as u8), &cover)))
    }

    /// The object's body, faded by its feathers, if it has any.
    pub(crate) fn draw_faded(&mut self, ctx: &mut RenderContext, f: &Frame, it: &Item, bp: &BezPath, xf: Affine, page: ShownOn) {
        let who = Caster { it, bp, xf, page };
        let feathers = self.feathers_of(ctx, f, who, painted_reach(it, bp, xf));
        self.draw_feathered(ctx, f, who, feathers.as_ref());
    }

    /// The object's body, faded by `feathers`. It is drawn in its own layer and faded there. A basic feather from the
    /// object's path clips the body to it at device resolution; only its blurred mask may be drawn offscreen at a lower
    /// one.
    pub(super) fn draw_feathered(&mut self, ctx: &mut RenderContext, f: &Frame, who: Caster, feathers: Option<&Feathers>) {
        let Caster { it, bp, xf, page } = who;
        let Some(feathers) = feathers else {
            self.draw_body(ctx, f, it, bp, xf, page);
            return;
        };
        ctx.set_transform(Affine::IDENTITY);
        ctx.push_layer(None, None, None, None, None);
        let clipped = matches!(feathers.basic, Basic::Path);
        if clipped {
            ctx.set_transform(f.view * xf);
            ctx.push_clip_layer(bp);
        }
        self.draw_body(ctx, f, it, bp, xf, page);
        if clipped {
            ctx.pop_layer();
        }
        self.fade(ctx, f, feathers);
        ctx.pop_layer();
    }

    /// Fade what was drawn in the current layer by an object's feathers: the basic feather's blurred inset shape, the
    /// directional feather's ramps and the gradient feather.
    pub(crate) fn fade(&mut self, ctx: &mut RenderContext, f: &Frame, feathers: &Feathers) {
        let Feathers { who: Caster { it, bp, xf, .. }, reach, painted, .. } = *feathers;
        let e = &it.effects;
        if !matches!(feathers.basic, Basic::Off) {
            let (w, sigma, join) = basic_shape(it);
            let mask = |me: &mut Self, ctx: &mut RenderContext| {
                me.with_filters(ctx, f, reach, sigma, None, |_, c, fr| {
                    c.set_transform(fr.view);
                    c.push_layer(None, None, None, None, Some(blur(sigma)));
                    if let Basic::Painted(inset) = &feathers.basic {
                        if let Some(inset) = inset {
                            inset.draw(c, fr.view, false);
                        }
                    } else {
                        c.set_transform(fr.view * xf);
                        c.set_paint(peniko::Color::BLACK);
                        c.fill_path(bp);
                        c.set_transform(Affine::IDENTITY);
                        c.push_layer(None, Some(BlendMode::new(Mix::Normal, Compose::DestOut)), None, None, None);
                        c.set_transform(fr.view * xf);
                        c.set_stroke(kurbo::Stroke::new(w).with_join(join));
                        c.stroke_path(bp);
                        c.pop_layer();
                    }
                    c.pop_layer();
                });
            };
            // Keep what was drawn where the blurred inset silhouette is.
            ctx.set_transform(Affine::IDENTITY);
            ctx.push_layer(None, Some(BlendMode::new(Mix::Normal, Compose::DestIn)), None, None, None);
            mask(self, ctx);
            apply_fade_noise(ctx, f, reach, Grain::new(e.feather_options.noise, GrainKind::BasicFeather, bp, xf), |ctx| mask(self, ctx));
            ctx.pop_layer();
        }
        let df = &e.directional_feather;
        let grain = Grain::new(df.noise, GrainKind::DirectionalFeather, bp, xf);
        match &feathers.sides {
            Sides::Off | Sides::Contour(None) => {}
            Sides::Contour(Some(contour)) => {
                let draw = |ctx: &mut RenderContext| contour.draw(ctx, f.view, true);
                ctx.set_transform(Affine::IDENTITY);
                ctx.push_layer(None, Some(BlendMode::new(Mix::Normal, Compose::DestIn)), None, None, None);
                draw(ctx);
                apply_fade_noise(ctx, f, reach, grain, draw);
                ctx.pop_layer();
            }
            // One fading ramp per side, multiplied in.
            Sides::Box(b) => {
                let area = if xf.determinant().abs() > 1e-12 { xf.inverse().transform_rect_bbox(reach) } else { *b };
                for (side, width) in Side::ALL.into_iter().zip(df.widths) {
                    let width = bound(width) * unchoked(df.choke);
                    if width <= 0.0 {
                        continue;
                    }
                    let (p0, p1) = ramp_line(*b, side, width, df.angle);
                    let stops = [
                        peniko::ColorStop::from((0.0, peniko::Color::from_rgba8(0, 0, 0, 0))),
                        peniko::ColorStop::from((1.0, peniko::Color::from_rgba8(0, 0, 0, 255))),
                    ];
                    let ramp = |ctx: &mut RenderContext| {
                        ctx.set_paint(peniko::Gradient::new_linear(p0, p1).with_stops(stops.as_slice()));
                        if painted {
                            // The effects of a group's objects reach past what they paint.
                            ctx.set_transform(Affine::IDENTITY);
                            ctx.set_paint_transform(f.view * xf);
                            ctx.fill_rect(&window(ctx));
                        } else {
                            ctx.set_transform(f.view * xf);
                            ctx.fill_rect(&area.inflate(4.0, 4.0));
                        }
                        ctx.reset_paint_transform();
                    };
                    ctx.set_transform(Affine::IDENTITY);
                    ctx.push_layer(None, Some(BlendMode::new(Mix::Normal, Compose::DestIn)), None, None, None);
                    ramp(ctx);
                    apply_fade_noise(ctx, f, reach, grain, ramp);
                    ctx.pop_layer();
                }
            }
        }
        if e.gradient_feather.on {
            gradient_feather_mask(ctx, f, it, xf);
        }
    }
}

/// A basic feather's width without its choke, its blur and how its corners join. Choke keeps that much of the width
/// opaque (a shorter fade); Sharp and Rounded corners follow the inset shape more tightly than Diffused.
fn basic_shape(it: &Item) -> (f64, f64, kurbo::Join) {
    let options = &it.effects.feather_options;
    let w = bound(it.effects.feather) * unchoked(options.choke);
    match options.corners {
        FeatherCorners::Diffused => (w, w / 4.0, kurbo::Join::Round),
        FeatherCorners::Rounded => (w, w / 3.0, kurbo::Join::Round),
        FeatherCorners::Sharp => (w, w / 6.0, kurbo::Join::Miter),
    }
}

#[cfg(test)]
mod tests;
