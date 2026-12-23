//! The shape of what an object or the objects of a group paint, and the effects drawn inside a group.

use std::sync::Arc;

use designcraft_doc::Effects;
use designcraft_geom::{Affine, Rect, Vec2};
use vello_cpu::color::PremulRgba8;
use vello_cpu::peniko;
use vello_cpu::{Pixmap, RenderContext};

use super::shadows::dilate;
use super::{Cast, Caster, Inside, Painted, bevel, bound, mask_area, moved_frame};
use crate::{Frame, Renderer};

/// The shape of what a group's objects paint together, or a single object, drawn once ([`Renderer::silhouette`]).
pub(super) struct Silhouette {
    /// The objects at full strength; only the alpha counts.
    image: Arc<Pixmap>,
    /// From the image's pixels to the spread.
    to_spread: Affine,
    /// The size of one of its pixels in points.
    px: f64,
    /// Whether it is also what the objects paint, pixel for pixel: none is translucent by its own or a level's
    /// opacity, and the image is at the full resolution.
    pub(super) as_painted: bool,
}

impl Silhouette {
    /// The alpha of the silhouette's pixels, row by row, how many columns and rows they are, and the
    /// transform from them to the spread.
    pub(super) fn pixels(&self) -> (Vec<u8>, usize, usize, Affine) {
        let alpha = self.image.data().iter().map(|p| p.a).collect();
        (alpha, usize::from(self.image.width()), usize::from(self.image.height()), self.to_spread)
    }

    /// Paint the silhouette on `c` through `fr`'s view.
    pub(super) fn draw(&self, c: &mut RenderContext, fr: &Frame) {
        c.set_transform(fr.view * self.to_spread);
        c.set_paint(vello_cpu::Image { image: vello_cpu::ImageSource::Pixmap(self.image.clone()), sampler: peniko::ImageSampler::default() });
        c.fill_rect(&Rect::new(0.0, 0.0, f64::from(self.image.width()), f64::from(self.image.height())));
        c.set_transform(Affine::IDENTITY);
    }

    /// The silhouette with `by` (spread space) taken off along its edge and round its holes.
    pub(super) fn choked(&self, by: f64) -> Silhouette {
        let (w, h) = (usize::from(self.image.width()), usize::from(self.image.height()));
        let alpha: Vec<u8> = self.image.data().iter().map(|p| p.a).collect();
        let taken = dilate(&outside(&alpha, w, h), w, h, by / self.px);
        let left = |(a, t): (u8, u8)| PremulRgba8 { r: 0, g: 0, b: 0, a: ((u32::from(a) * u32::from(255 - t) + 127) / 255) as u8 };
        let data = alpha.into_iter().zip(taken).map(left).collect();
        let image = Arc::new(Pixmap::from_parts(data, self.image.width(), self.image.height()));
        Silhouette { image, to_spread: self.to_spread, px: self.px, as_painted: false }
    }
}

/// How much of each pixel lies outside the shape whose coverage is `alpha` (`w` × `h`): all of an
/// unpainted one, and the rest of one the shape's edge crosses. Partial opacity is not an edge: a
/// pixel with no unpainted one beside it is inside however little it covers.
pub(super) fn outside(alpha: &[u8], w: usize, h: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(alpha.len());
    for y in 0..h {
        for x in 0..w {
            let a = alpha[y * w + x];
            if a == 0 {
                out.push(255);
                continue;
            }
            let (mut least, mut most) = (a, a);
            for ny in y.saturating_sub(1)..=(y + 1).min(h - 1) {
                for nx in x.saturating_sub(1)..=(x + 1).min(w - 1) {
                    let v = alpha[ny * w + nx];
                    (least, most) = (least.min(v), most.max(v));
                }
            }
            out.push(if least > 0 { 0 } else { 255 - (u32::from(a) * 255 / u32::from(most)) as u8 });
        }
    }
    out
}

/// Whether `e` has an effect drawn inside the object.
pub(crate) fn has_inner(e: &Effects) -> bool {
    e.inner_shadow.on || e.inner_glow.on || e.satin.on || e.bevel.on
}

/// How far (points) the effects of `e` drawn inside the object carry a change in what it paints:
/// their shift, their blur and the band a glow from the center leaves.
pub(crate) fn inner_spread(e: &Effects) -> f64 {
    let size = |v: f64| bound(v).abs();
    let mut o: f64 = 0.0;
    if e.inner_shadow.on {
        o = o.max(size(e.inner_shadow.distance) + size(e.inner_shadow.size) * 1.6);
    }
    if e.inner_glow.on {
        o = o.max(size(e.inner_glow.size) * 2.6);
    }
    if e.satin.on {
        o = o.max(size(e.satin.distance) / 2.0 + size(e.satin.size) * 1.6);
    }
    if e.bevel.on {
        // The bands inside the edge have the shift and blur of those outside it.
        o = o.max(bevel::outer_reach(&e.bevel));
    }
    o
}

impl Renderer {
    /// The effects inside the group `who`, over the union of what its objects paint, on top of them:
    /// inner shadow, inner glow, satin, bevel. `reach` as for [`Renderer::group_silhouette`].
    pub(crate) fn draw_group_inner(&mut self, ctx: &mut RenderContext, f: &Frame, who: Caster, reach: Rect) {
        let e = &who.it.effects;
        let Some(silhouette) = self.group_silhouette(ctx, f, who, reach, inner_spread(e)) else { return };
        // The group's feathers fade its layer as a whole, these effects with the objects.
        let inside = Inside { reach, bp: who.bp, xf: who.xf, painted: Some(Painted::Group(who, &silhouette)), fade: None };
        self.inner_shadow(ctx, f, e, inside);
        self.inner_glow(ctx, f, e, inside);
        self.satin(ctx, f, e, inside);
        self.bevel(ctx, f, e, inside);
    }

    /// The silhouette of the group `who`: the union of what its shown objects paint at any depth
    /// (fill, stroke, text, images), each at full strength whatever its opacity (one at 0 % left out)
    /// and faded by its feathers, without the objects' own shadows, glows and inner effects.
    ///
    /// The rest as for [`Renderer::silhouette`], with `reach` from [`Renderer::group_reach`].
    pub(super) fn group_silhouette(&mut self, ctx: &RenderContext, f: &Frame, who: Caster, reach: Rect, spread: f64) -> Option<Silhouette> {
        let raised = std::mem::replace(&mut self.raised, false);
        let cast = Cast { shape: true, ..Default::default() };
        let mut silhouette = self.silhouette(ctx, f, reach, spread, |me, c, fr| me.draw_silhouette(c, fr, who, cast));
        if let Some(s) = &mut silhouette {
            s.as_painted &= !self.raised;
        }
        self.raised |= raised;
        silhouette
    }

    /// The shape of what `draw` paints, as an image.
    ///
    /// `ctx` is what the object or group is drawn on in `f`, and `reach` the spread-space box of what
    /// it paints. The image takes in what lies within `spread` (spread space) of `ctx`'s edges: as
    /// far as the effect made from it carries a change. It is at `ctx`'s resolution, lower only when
    /// it would be more than [`crate::MAX_SIDE`] a side or [`super::MAX_MASK_PIXELS`] in all. `None`
    /// when nothing is painted there.
    pub(super) fn silhouette(
        &mut self,
        ctx: &RenderContext,
        f: &Frame,
        reach: Rect,
        spread: f64,
        draw: impl FnOnce(&mut Self, &mut RenderContext, &Frame),
    ) -> Option<Silhouette> {
        if f.view.determinant() == 0.0 {
            return None;
        }
        let spread = bound(spread).max(0.0);
        let margin = spread / f.px + 2.0;
        // A clear border, so that a silhouette that ends inside the image has its edge there.
        let area = f.view.transform_rect_bbox(reach).inflate(2.0, 2.0);
        let window = Rect::new(0.0, 0.0, f64::from(ctx.width()), f64::from(ctx.height())).inflate(margin, margin);
        let o = mask_area(area, window, 0.0)?;
        // Objects outside the view but within the margin are drawn too.
        let wide = moved_frame(f, Vec2::ZERO, spread + 2.0 * f.px);
        let image = self.draw_offscreen(&wide, &o, None, draw);
        if image.data().iter().all(|p| p.a == 0) {
            return None;
        }
        let to_spread = f.view.inverse() * Affine::translate((o.x0, o.y0)) * Affine::scale(o.scale);
        Some(Silhouette { image: Arc::new(image), to_spread, px: f.px * o.scale, as_painted: o.scale == 1.0 })
    }
}
