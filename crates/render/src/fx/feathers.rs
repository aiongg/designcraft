//! The feathers: basic, directional and gradient. They fade the object with its inner effects.

use designcraft_compose::ShownOn;
use designcraft_doc::Item;
use designcraft_geom::{Affine, BezPath, PathEl, Point, Rect, Shape};
use vello_cpu::peniko::{self, BlendMode, Compose, Mix};
use vello_cpu::{RenderContext, kurbo};

use super::noise::{Grain, GrainKind, apply_fade_noise};
use super::{blur, bound, painted_reach};
use crate::{Frame, Renderer};

/// Whether `it` has a basic feather: a width on a closed shape.
fn basic_feather(it: &Item) -> bool {
    it.effects.feather > 0.0 && it.path.is_closed()
}

/// Whether any of `it`'s feathers (basic, directional, gradient) fades it.
pub(super) fn fades(it: &Item) -> bool {
    let e = &it.effects;
    basic_feather(it) || e.directional_feather.on && e.directional_feather.widths.iter().any(|w| *w > 0.0) || e.gradient_feather.on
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
pub(crate) fn gradient_feather_mask(ctx: &mut RenderContext, f: &Frame, it: &Item, xf: Affine) {
    let gf = &it.effects.gradient_feather;
    let (p0, p1) = gf.points(it.feather_bounds());
    let stop = |o: f32, a: f32| peniko::ColorStop::from((o, peniko::Color::from_rgba8(0, 0, 0, (a.clamp(0.0, 1.0) * 255.0).round() as u8)));
    let stops: Vec<_> = gf.stops().into_iter().map(|(o, a)| stop(o, a)).collect();
    let grad = if gf.radial {
        peniko::Gradient::new_radial(p0, (p1 - p0).hypot().max(1e-3) as f32).with_stops(stops.as_slice())
    } else {
        peniko::Gradient::new_linear(p0, p1).with_stops(stops.as_slice())
    };
    ctx.set_transform(Affine::IDENTITY);
    ctx.push_layer(None, Some(BlendMode::new(Mix::Normal, Compose::DestIn)), None, None, None);
    ctx.set_paint(grad);
    ctx.set_paint_transform(f.view * xf);
    ctx.fill_rect(&Rect::new(0.0, 0.0, f64::from(ctx.width()), f64::from(ctx.height())));
    ctx.reset_paint_transform();
    ctx.pop_layer();
}

impl Renderer {
    /// The object's body, faded by its feathers, if it has any. It is drawn in its own layer and
    /// faded there. A basic feather clips the body to the shape at device resolution; only its
    /// blurred mask may be drawn offscreen at a lower one.
    pub(crate) fn draw_faded(&mut self, ctx: &mut RenderContext, f: &Frame, it: &Item, bp: &BezPath, xf: Affine, page: ShownOn) {
        let fading = fades(it);
        let basic = basic_feather(it);
        if fading {
            ctx.set_transform(Affine::IDENTITY);
            ctx.push_layer(None, None, None, None, None);
        }
        if basic {
            ctx.set_transform(f.view * xf);
            ctx.push_clip_layer(bp);
        }
        self.draw_body(ctx, f, it, bp, xf, page);
        if basic {
            ctx.pop_layer();
        }
        if fading {
            self.fade(ctx, f, it, bp, xf, painted_reach(it, bp, xf));
            ctx.pop_layer();
        }
    }

    /// Fade what was drawn in the current layer by `it`'s feathers: the basic feather's blurred
    /// inset shape, a ramp for each directional feather side and the gradient feather. `bp` and
    /// `xf` are the object's shape and spread transform, `reach` (spread space) what it paints.
    pub(super) fn fade(&mut self, ctx: &mut RenderContext, f: &Frame, it: &Item, bp: &BezPath, xf: Affine, reach: Rect) {
        let e = &it.effects;
        // Choke keeps that much of the width opaque (a shorter fade); Sharp and Rounded corners
        // follow the inset shape more tightly than Diffused.
        if basic_feather(it) {
            let fo = &e.feather_options;
            let w = bound(e.feather) * (1.0 - fo.choke.clamp(0.0, 100.0) / 100.0).max(0.01);
            let (sigma, join) = match fo.corners {
                designcraft_doc::FeatherCorners::Diffused => (w / 4.0, kurbo::Join::Round),
                designcraft_doc::FeatherCorners::Rounded => (w / 3.0, kurbo::Join::Round),
                designcraft_doc::FeatherCorners::Sharp => (w / 6.0, kurbo::Join::Miter),
            };
            let mask = |me: &mut Self, ctx: &mut RenderContext| {
                me.with_filters(ctx, f, reach, sigma, None, |_, c, fr| {
                    c.set_transform(fr.view);
                    c.push_layer(None, None, None, None, Some(blur(sigma)));
                    c.set_transform(fr.view * xf);
                    c.set_paint(peniko::Color::BLACK);
                    c.fill_path(bp);
                    c.set_transform(Affine::IDENTITY);
                    c.push_layer(None, Some(BlendMode::new(Mix::Normal, Compose::DestOut)), None, None, None);
                    c.set_transform(fr.view * xf);
                    c.set_stroke(kurbo::Stroke::new(w).with_join(join));
                    c.stroke_path(bp);
                    c.pop_layer();
                    c.pop_layer();
                });
            };
            // Keep what was drawn where the blurred inset silhouette is.
            ctx.set_transform(Affine::IDENTITY);
            ctx.push_layer(None, Some(BlendMode::new(Mix::Normal, Compose::DestIn)), None, None, None);
            mask(self, ctx);
            apply_fade_noise(ctx, f, reach, Grain::new(fo.noise, GrainKind::BasicFeather, bp, xf), |ctx| mask(self, ctx));
            ctx.pop_layer();
        }
        // Directional feather: one fading ramp per side, multiplied in.
        let df = &e.directional_feather;
        if df.on && df.widths.iter().any(|w| *w > 0.0) {
            let b = painted_bounds(it);
            let area = if xf.determinant().abs() > 1e-12 { xf.inverse().transform_rect_bbox(reach) } else { b };
            let ramps = [
                (df.widths[0], kurbo::Point::new(b.x0, b.y0), kurbo::Point::new(b.x0, b.y0 + df.widths[0])),
                (df.widths[1], kurbo::Point::new(b.x0, b.y0), kurbo::Point::new(b.x0 + df.widths[1], b.y0)),
                (df.widths[2], kurbo::Point::new(b.x0, b.y1), kurbo::Point::new(b.x0, b.y1 - df.widths[2])),
                (df.widths[3], kurbo::Point::new(b.x1, b.y0), kurbo::Point::new(b.x1 - df.widths[3], b.y0)),
            ];
            let grain = Grain::new(df.noise, GrainKind::DirectionalFeather, bp, xf);
            for (w, p0, p1) in ramps {
                if w <= 0.0 {
                    continue;
                }
                let stops = [
                    peniko::ColorStop::from((0.0, peniko::Color::from_rgba8(0, 0, 0, 0))),
                    peniko::ColorStop::from((1.0, peniko::Color::from_rgba8(0, 0, 0, 255))),
                ];
                let ramp = |ctx: &mut RenderContext| {
                    ctx.set_transform(f.view * xf);
                    ctx.set_paint(peniko::Gradient::new_linear(p0, p1).with_stops(stops.as_slice()));
                    ctx.fill_rect(&area.inflate(4.0, 4.0));
                    ctx.reset_paint_transform();
                };
                ctx.set_transform(Affine::IDENTITY);
                ctx.push_layer(None, Some(BlendMode::new(Mix::Normal, Compose::DestIn)), None, None, None);
                ramp(ctx);
                apply_fade_noise(ctx, f, reach, grain, ramp);
                ctx.pop_layer();
            }
        }
        if e.gradient_feather.on {
            gradient_feather_mask(ctx, f, it, xf);
        }
    }
}
