//! Bevel and emboss, and satin.

use designcraft_doc::{Bevel, BevelDirection, BevelTechnique, DEFAULT_LIGHT_ALTITUDE, Document, Effects, MAX_SOFTEN};
use designcraft_geom::{Affine, Rect, Vec2};
use vello_cpu::peniko::{self, BlendMode, Compose, Mix};
use vello_cpu::{RenderContext, kurbo};

use super::{Edge, Inside, blur, bound, mask_offscreen, offset};
use crate::{Frame, Renderer, color_of};

impl Renderer {
    /// Satin, inside the object.
    pub(super) fn satin(&mut self, ctx: &mut RenderContext, f: &Frame, e: &Effects, inside: Inside) {
        let doc = f.doc;
        let Inside { reach, bp, xf, painted, .. } = inside;
        // Satin: the shape shifted both ways along the angle, blurred, where exactly one covers.
        // With a graphic, the shape is what the object paints, as for the inner shadow. Plain
        // satin on a graphic with no distance compares two equal copies and is not drawn.
        if e.satin.on
            && !(painted.is_some() && !e.satin.invert && e.satin.distance == 0.0)
            && let Some(c) = doc.resolve_color(&e.satin.color, 1.0)
        {
            let st = &e.satin;
            let off = offset(st.angle, st.distance / 2.0);
            let sigma = bound(st.size).max(0.0) / 2.0;
            let paint = color_of(&c, st.opacity.clamp(0.0, 1.0));
            let mix = crate::blend_mode(st.mode).mix;
            let invert = st.invert;
            if painted.is_some() {
                // With a graphic or a group, the painted coverage is drawn once offscreen and the two shifted
                // copies are compared there, pixel by pixel, so a partly transparent pixel that
                // both copies cover equally gets no satin.
                self.with_blended_filters(ctx, f, inside, sigma, mix, None, |me, c, fr| {
                    // The copies' shift on the device.
                    let shift = fr.view * off.to_point() - fr.view * kurbo::Point::ZERO;
                    let spread = (sigma * 3.0) / fr.px + shift.hypot() + 2.0;
                    let Some(o) = mask_offscreen(fr.view.transform_rect_bbox(reach), spread, c.width(), c.height()) else { return };
                    let mut off_ctx = RenderContext::new_with(o.width, o.height, vello_cpu::RenderSettings { num_threads: 0, ..Default::default() });
                    let view = Affine::scale(1.0 / o.scale) * Affine::translate((-o.x0, -o.y0)) * fr.view;
                    me.draw_painted(&mut off_ctx, &Frame { mt: false, view, px: fr.px * o.scale, ..*fr }, inside);
                    off_ctx.flush();
                    let mut pm = vello_cpu::Pixmap::new(o.width, o.height);
                    off_ctx.render(&mut pm, &mut me.resources);
                    let mask = satin_mask(&pm, shift / o.scale, invert);
                    // The satin colour where the copies differ, ...
                    c.set_transform(fr.view);
                    c.push_layer(None, None, None, None, None);
                    c.push_layer(None, None, None, None, Some(blur(sigma)));
                    c.set_transform(Affine::translate((o.x0, o.y0)) * Affine::scale(o.scale));
                    c.set_paint(vello_cpu::Image {
                        image: vello_cpu::ImageSource::Pixmap(std::sync::Arc::new(mask)),
                        sampler: peniko::ImageSampler::default(),
                    });
                    c.fill_rect(&Rect::new(0.0, 0.0, f64::from(o.width), f64::from(o.height)));
                    let pad = sigma * 4.0 + off.hypot() + 4.0 * fr.px;
                    c.set_transform(Affine::IDENTITY);
                    c.push_layer(None, Some(BlendMode::new(Mix::Normal, Compose::SrcIn)), None, None, None);
                    c.set_transform(fr.view);
                    c.set_paint(paint);
                    c.fill_rect(&reach.inflate(pad, pad));
                    c.pop_layer();
                    c.pop_layer();
                    // ... blurred and kept only where the object paints.
                    c.set_transform(Affine::IDENTITY);
                    c.push_layer(None, Some(BlendMode::new(Mix::Normal, Compose::DestIn)), None, None, None);
                    me.draw_painted(c, fr, inside);
                    c.pop_layer();
                    c.pop_layer();
                });
            } else {
                self.with_blended_filters(ctx, f, inside, sigma, mix, None, |_, c, fr| {
                    // One copy of the shape in the satin colour, moved by `by`.
                    let copy = |c: &mut RenderContext, by: Vec2| {
                        c.set_transform(fr.view * Affine::translate(by) * xf);
                        c.set_paint(paint);
                        c.fill_path(bp);
                    };
                    c.set_transform(fr.view);
                    c.push_layer(None, None, None, None, Some(blur(sigma)));
                    if invert {
                        copy(c, Vec2::ZERO);
                    }
                    c.set_transform(Affine::IDENTITY);
                    c.push_layer(None, Some(BlendMode::new(Mix::Normal, if invert { Compose::DestOut } else { Compose::SrcOver })), None, None, None);
                    copy(c, off);
                    c.set_transform(Affine::IDENTITY);
                    c.push_layer(None, Some(BlendMode::new(Mix::Normal, Compose::Xor)), None, None, None);
                    copy(c, -off);
                    c.pop_layer();
                    c.pop_layer();
                    c.pop_layer();
                });
            }
        }
    }

    /// Bevel and Emboss, as far as it lies inside the object: the highlight, the shadow, both or neither, as its style
    /// says. The rest is drawn below the object ([`Renderer::draw_below`]).
    pub(super) fn bevel(&mut self, ctx: &mut RenderContext, f: &Frame, e: &Effects, inside: Inside) {
        let doc = f.doc;
        // The highlight from the lit side, the shadow from the other.
        if e.bevel.on {
            let b = &e.bevel;
            let Shading { off, sigma } = Shading::of(doc, b);
            let edge = |off, paint, mode| Edge { off, sigma, choke: 0.0, paint, mix: crate::blend_mode(mode).mix, grain: None };
            if !b.style.highlight_outside()
                && let Some(c) = doc.resolve_color(&b.highlight, 1.0)
            {
                // The inverse shape moved away from the light lights the edges facing it.
                let paint = color_of(&c, b.highlight_opacity.clamp(0.0, 1.0));
                self.inner_edge(ctx, f, inside, edge(off, paint, b.highlight_mode));
            }
            if !b.style.shadow_outside()
                && let Some(c) = doc.resolve_color(&b.shadow, 1.0)
            {
                let paint = color_of(&c, b.shadow_opacity.clamp(0.0, 1.0));
                self.inner_edge(ctx, f, inside, edge(-off, paint, b.shadow_mode));
            }
        }
    }
}

/// What a bevel's four bands (highlight and shadow, inside and outside the shape's edge) share.
pub(super) struct Shading {
    /// How far the shape moves for the highlight inside and the shadow outside: away from the light, or towards it
    /// for a bevel pointing down. The other two bands move it the other way.
    pub(super) off: Vec2,
    pub(super) sigma: f64,
}

impl Shading {
    pub(super) fn of(doc: &Document, b: &Bevel) -> Shading {
        let height = altitude_factor(doc.light_altitude(b.altitude, b.global_light));
        let off = offset(doc.light_angle(b.angle, b.global_light), depth_length(b) * height);
        let off = match b.direction {
            BevelDirection::Up => off,
            BevelDirection::Down => -off,
        };
        Shading { off, sigma: band_blur(b) }
    }
}

/// How far a bevel's bands reach with the light at the default height.
fn depth_length(b: &Bevel) -> f64 {
    bound(b.size) * (b.depth / 100.0).clamp(0.01, 10.0) * 0.5
}

/// The blur of a bevel's bands: the technique's share of the size's, with Soften's added.
fn band_blur(b: &Bevel) -> f64 {
    (bound(b.size).max(0.0) / 2.0 * edge_blur(b.technique)).hypot(b.soften.clamp(0.0, MAX_SOFTEN) / 2.0)
}

/// How far a bevel's bands reach from the shape's edge, outside it or inside, wherever the light is.
pub(super) fn outer_reach(b: &Bevel) -> f64 {
    band_blur(b) * 3.2 + depth_length(b).abs() * altitude_factor(0.0) + 1.0
}

/// How far a light at `altitude` degrees above the page moves a bevel's highlight and shadow, against
/// the default height (1): most when it is level with the page, not at all from straight above.
fn altitude_factor(altitude: f64) -> f64 {
    altitude.clamp(0.0, 90.0).to_radians().cos() / DEFAULT_LIGHT_ALTITUDE.to_radians().cos()
}

/// How much of a bevel's blur its technique leaves.
fn edge_blur(technique: BevelTechnique) -> f64 {
    match technique {
        BevelTechnique::Smooth => 1.0,
        BevelTechnique::ChiselSoft => 0.5,
        BevelTechnique::ChiselHard => 0.0,
    }
}

/// The satin coverage of `pm`'s two copies moved by `shift` and `-shift` pixels: at each pixel,
/// how much the copies' coverages differ, or with `invert`, `pm`'s own coverage where they
/// agree, as white premultiplied by that amount. Copies are sampled bilinearly; pixels outside
/// `pm` count as transparent.
pub(super) fn satin_mask(pm: &vello_cpu::Pixmap, shift: Vec2, invert: bool) -> vello_cpu::Pixmap {
    let (w, h) = (i64::from(pm.width()), i64::from(pm.height()));
    let src = pm.data();
    let alpha = |x: i64, y: i64| if x < 0 || y < 0 || x >= w || y >= h { 0.0 } else { f64::from(src[(y * w + x) as usize].a) / 255.0 };
    let sample = |x: f64, y: f64| {
        let (fx, fy) = (x.floor(), y.floor());
        let (tx, ty) = (x - fx, y - fy);
        let (ix, iy) = (fx as i64, fy as i64);
        let top = alpha(ix, iy) * (1.0 - tx) + alpha(ix.saturating_add(1), iy) * tx;
        let bottom = alpha(ix, iy.saturating_add(1)) * (1.0 - tx) + alpha(ix.saturating_add(1), iy.saturating_add(1)) * tx;
        top * (1.0 - ty) + bottom * ty
    };
    let mut data = Vec::with_capacity(src.len());
    for y in 0..h {
        for x in 0..w {
            let (px, py) = (x as f64, y as f64);
            let diff = (sample(px - shift.x, py - shift.y) - sample(px + shift.x, py + shift.y)).abs();
            let v = if invert { alpha(x, y) * (1.0 - diff) } else { diff };
            let a = (v.clamp(0.0, 1.0) * 255.0).round() as u8;
            data.push(vello_cpu::color::PremulRgba8 { r: a, g: a, b: a, a });
        }
    }
    vello_cpu::Pixmap::from_parts(data, pm.width(), pm.height())
}
