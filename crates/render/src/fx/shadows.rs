//! Shadows and glows: the drop shadow and outer glow below the object, the inner shadow and inner glow inside it.

use std::sync::Arc;

use designcraft_doc::Effects;
use designcraft_geom::{Affine, Rect, Vec2};
use vello_cpu::peniko::{self, BlendMode, Compose, Mix};
use vello_cpu::{Pixmap, RenderContext, kurbo};

use super::noise::{Grain, GrainKind, apply_noise};
use super::{Caster, Edge, Inside, Look, Slot, blur, bound, mask_area, mask_offscreen, max_scale, moved_frame, offset, place, shadow, split};
use crate::{Frame, Renderer, color_of};

/// An effect below the object: its settings, and where it lies.
struct Below<'a> {
    slot: Slot,
    /// How far it is moved from the object (spread space).
    off: Vec2,
    size: f64,
    /// Percentage of `size` that grows the silhouette instead of blurring it.
    spread: f64,
    color: &'a str,
    opacity: f32,
    mode: designcraft_color::BlendMode,
    grain: Option<Grain>,
}

impl Renderer {
    /// Drop shadow and outer glow, below the object (or below a group: cast by its objects
    /// together). `reach` is the spread-space box of what the object paints.
    pub(crate) fn draw_below(&mut self, ctx: &mut RenderContext, f: &Frame, who: Caster, reach: Rect) {
        let Caster { it, xf, page, .. } = who;
        let doc = f.doc;
        let e = &it.effects;
        // The spread's growth is measured with the largest stretch of `xf`.
        let scale = max_scale(xf).unwrap_or(1.0);
        let mut below = vec![];
        if e.outer_glow.on {
            let g = &e.outer_glow;
            below.push(Below {
                slot: Slot::OuterGlow,
                off: Vec2::ZERO,
                size: g.size,
                spread: g.spread,
                color: &g.color,
                opacity: g.opacity,
                mode: g.mode,
                grain: Grain::new(g.noise, GrainKind::OuterGlow, who.bp, xf),
            });
        }
        if e.drop_shadow.on {
            let d = &e.drop_shadow;
            below.push(Below {
                slot: Slot::DropShadow,
                off: offset(doc.light_angle(d.angle, d.global_light), d.distance),
                size: d.size,
                spread: d.spread,
                color: &d.color,
                opacity: d.opacity,
                mode: d.mode,
                grain: Grain::new(d.noise, GrainKind::DropShadow, who.bp, xf),
            });
        }
        for Below { slot, off, size, spread, color, opacity, mode, grain } in below {
            let Some(c) = doc.resolve_color(color, 1.0) else { continue };
            let (sigma, grow) = split(size, spread);
            let paint = color_of(&c, opacity.clamp(0.0, 1.0));
            let filter = shadow(sigma, paint);
            // The offset moves the geometry, not the filter: vello drops layer content that lies
            // entirely outside the viewport before filtering.
            let r = (reach + off).inflate(grow * scale, grow * scale);
            // The effect's blend sees what's behind the object: a layer around the filtered one.
            let mix = crate::blend_mode(mode).mix;
            let layered = mix != Mix::Normal || grain.is_some();
            if layered {
                ctx.set_transform(Affine::IDENTITY);
                ctx.push_layer(None, Some(BlendMode::new(mix, Compose::SrcOver)), None, None, None);
            }
            let look = Look { slot, off, sigma, grow, paint: paint.components };
            self.with_kept_filters(ctx, f, it, xf, page, look, r, |me, c, fr| {
                let moved = moved_frame(fr, off, grow * scale + sigma.max(0.0) * 3.0);
                c.set_transform(moved.view);
                c.push_layer(None, None, None, None, Some(filter));
                if grow > 0.0 {
                    if let Some((mask, x0, y0, s)) = me.grown_silhouette(c, &moved, who, reach, grow * scale, sigma) {
                        place(c, x0, y0, s, mask);
                    }
                } else {
                    me.draw_silhouette(c, &moved, who);
                }
                c.pop_layer();
            });
            // Outside the kept image, which stays the same whatever the noise. 4σ: past the blur's 3σ.
            apply_noise(ctx, f, r.inflate(sigma * 4.0 + 2.0 * f.px, sigma * 4.0 + 2.0 * f.px), grain);
            if layered {
                ctx.pop_layer();
            }
        }
    }

    /// What casts the object's shadow: a group's objects, without their own effects, else the
    /// object's body.
    pub(super) fn draw_silhouette(&mut self, c: &mut RenderContext, fr: &Frame, who: Caster) {
        let Caster { it, bp, xf, page } = who;
        if it.is_group() || !it.children().is_empty() && !it.has_nested_items() {
            // Child effects stay out: each nesting level would otherwise draw its whole subtree's
            // effects again for every shadow and glow above it.
            // A knockout group's objects clear those behind them here as they do in the group.
            let was = std::mem::replace(&mut self.bare, true);
            self.draw_children(c, fr, it, xf, page);
            self.bare = was;
        } else {
            self.draw_body(c, fr, it, bp, xf, page);
        }
    }

    /// The silhouette (drawn in `fr`, already moved by the effect's offset) grown by `grow`
    /// (spread space) around what it paints, as black coverage laid out on `c`'s device pixels,
    /// at a coarser grid (each mask pixel covering several device pixels) when `grow` is about
    /// 1022 device pixels or more, or when the area would exceed `MAX_SIDE` a side or
    /// [`super::MAX_MASK_PIXELS`] in all. `reach` is the spread-space box of what the object paints, before
    /// the move. `sigma` is the blur the mask goes through: what lies that far (3σ) outside `c`
    /// still blurs into it, so it is drawn. Returns the mask and where it goes on `c` (top-left
    /// corner, device pixels per mask pixel), or `None` when none of it reaches `c`.
    fn grown_silhouette(
        &mut self,
        c: &RenderContext,
        fr: &Frame,
        who: Caster,
        reach: Rect,
        grow: f64,
        sigma: f64,
    ) -> Option<(Arc<Pixmap>, f64, f64, f64)> {
        let grow_px = grow / fr.px;
        let blur_px = bound(sigma).max(0.0) * 3.0 / fr.px;
        // Within the same pixel budget as a coverage mask: the mask and `dilate`'s buffers grow with it.
        let area = fr.view.transform_rect_bbox(reach).inflate(grow_px + 2.0, grow_px + 2.0);
        let window = Rect::new(0.0, 0.0, f64::from(c.width()), f64::from(c.height())).inflate(grow_px + blur_px + 2.0, grow_px + blur_px + 2.0);
        let o = mask_area(area, window, grow_px + 2.0)?;
        let mut pm = self.draw_offscreen(fr, &o, None, |me, c, fr| me.draw_silhouette(c, fr, who));
        let coverage: Vec<u8> = pm.data().iter().map(|p| p.a).collect();
        let grown = dilate(&coverage, usize::from(o.width), usize::from(o.height), grow_px / o.scale);
        for (p, a) in pm.data_mut().iter_mut().zip(grown) {
            *p = vello_cpu::color::PremulRgba8 { r: 0, g: 0, b: 0, a };
        }
        Some((Arc::new(pm), o.x0, o.y0, o.scale))
    }

    /// Inner shadow, inside the object.
    pub(super) fn inner_shadow(&mut self, ctx: &mut RenderContext, f: &Frame, e: &Effects, inside: Inside) {
        let doc = f.doc;
        // Inner shadow, clipped to the shape.
        if e.inner_shadow.on
            && let Some(c) = doc.resolve_color(&e.inner_shadow.color, 1.0)
        {
            let s = &e.inner_shadow;
            let (sigma, choke) = split(s.size, s.choke);
            let off = offset(doc.light_angle(s.angle, s.global_light), s.distance);
            let paint = color_of(&c, s.opacity.clamp(0.0, 1.0));
            let grain = Grain::new(s.noise, GrainKind::InnerShadow, inside.bp, inside.xf);
            self.inner_edge(ctx, f, inside, Edge { off, sigma, choke, paint, mix: crate::blend_mode(s.mode).mix, grain });
        }
    }

    /// Inner glow, inside the object.
    pub(super) fn inner_glow(&mut self, ctx: &mut RenderContext, f: &Frame, e: &Effects, inside: Inside) {
        let doc = f.doc;
        let Inside { reach, bp, xf, painted, .. } = inside;
        // Inner glow: from the edges inwards (or out from the centre), screened over the object.
        if e.inner_glow.on
            && let Some(c) = doc.resolve_color(&e.inner_glow.color, 1.0)
        {
            let g = &e.inner_glow;
            let (sigma, choke) = split(g.size, g.choke);
            // Precise keeps the glow close to the edge: a tighter blur.
            let sigma = if g.technique == designcraft_doc::GlowTechnique::Precise { sigma * 0.4 } else { sigma };
            let mix = crate::blend_mode(g.mode).mix;
            let paint = color_of(&c, g.opacity.clamp(0.0, 1.0));
            let grain = Grain::new(g.noise, GrainKind::InnerGlow, bp, xf);
            if g.center && painted.is_some() {
                // With a graphic or a group, the glow fills what is painted, shrunk by the band: its
                // coverage is drawn once offscreen and eroded by the band there.
                let band = (bound(g.size) - choke).max(0.5);
                self.with_blended_filters(ctx, f, inside, sigma, mix, grain, |me, c, fr| {
                    let spread = (sigma * 3.0 + band) / fr.px + 2.0;
                    let Some(o) = mask_offscreen(fr.view.transform_rect_bbox(reach), spread, c.width(), c.height()) else { return };
                    let mut off = RenderContext::new_with(o.width, o.height, vello_cpu::RenderSettings { num_threads: 0, ..Default::default() });
                    let view = Affine::scale(1.0 / o.scale) * Affine::translate((-o.x0, -o.y0)) * fr.view;
                    me.draw_painted(&mut off, &Frame { mt: false, view, px: fr.px * o.scale, ..*fr }, inside);
                    off.flush();
                    let mut pm = vello_cpu::Pixmap::new(o.width, o.height);
                    off.render(&mut pm, &mut me.resources);
                    let mask = erode(&pm, band / (fr.px * o.scale));
                    // The eroded coverage in the glow color, ...
                    c.set_transform(fr.view);
                    c.push_layer(None, None, None, None, None);
                    c.push_layer(None, None, None, None, Some(blur(sigma)));
                    c.set_transform(Affine::translate((o.x0, o.y0)) * Affine::scale(o.scale));
                    c.set_paint(vello_cpu::Image {
                        image: vello_cpu::ImageSource::Pixmap(std::sync::Arc::new(mask)),
                        sampler: peniko::ImageSampler::default(),
                    });
                    c.fill_rect(&Rect::new(0.0, 0.0, f64::from(o.width), f64::from(o.height)));
                    let pad = sigma * 4.0 + band + 4.0 * fr.px;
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
            } else if g.center {
                self.with_blended_filters(ctx, f, inside, sigma, mix, grain, |_, c, fr| {
                    c.set_transform(fr.view);
                    c.push_layer(None, None, None, None, Some(blur(sigma)));
                    c.set_transform(fr.view * xf);
                    c.set_paint(paint);
                    c.fill_path(bp);
                    // Fade towards the edge: cut a band of the glow's size away.
                    c.set_transform(Affine::IDENTITY);
                    c.push_layer(None, Some(BlendMode::new(Mix::Normal, Compose::DestOut)), None, None, None);
                    c.set_transform(fr.view * xf);
                    c.set_paint(peniko::Color::BLACK);
                    c.set_stroke(kurbo::Stroke::new((bound(g.size) - choke).max(0.5) * 2.0).with_join(kurbo::Join::Round));
                    c.stroke_path(bp);
                    c.pop_layer();
                    c.pop_layer();
                });
            } else {
                self.inner_edge(ctx, f, inside, Edge { off: Vec2::ZERO, sigma, choke, paint, mix, grain });
            }
        }
    }
}

/// `coverage` (`w` × `h` alpha, row-major) grown by `radius` pixels: each pixel covers as much as
/// its Euclidean distance to the painted shape's edge allows (antialiased over one pixel), and
/// never less than it did. The edge lies as far from the centre of the pixel it crosses as that
/// pixel's coverage says, so a straight edge moves by `radius` to a fraction of a pixel. The painted
/// pixel nearest to each one comes from Felzenszwalb and Huttenlocher's distance transform.
///
/// Partial opacity is kept apart from edge coverage: a pixel's level is the most alpha within
/// `radius` of it ([`levels`]), its edge coverage is its alpha against that level, and what the
/// growth adds reaches at most the level of the nearest painted pixel. A uniformly half-transparent
/// shape grows as a half-transparent shape; an opaque one grows opaque.
pub(super) fn dilate(coverage: &[u8], w: usize, h: usize, radius: f64) -> Vec<u8> {
    const FAR: f64 = 1e20;
    let level = levels(coverage, w, h, radius);
    // How much of a painted pixel the edge leaves out, which is how far short of its far side the edge lies.
    let bare = |i: usize| 1.0 - f64::from(coverage[i]) / f64::from(level[i]);
    let mut d: Vec<f64> = (0..coverage.len()).map(|i| if coverage[i] == 0 { FAR } else { bare(i).powi(2) }).collect();
    // The row of the painted pixel nearest to each one in its column.
    let mut row = vec![0u32; d.len()];
    let n = w.max(h);
    let (mut line, mut out) = (vec![0.0; n], vec![0.0; n]);
    let (mut v, mut z, mut from) = (vec![0usize; n], vec![0.0; n + 1], vec![0usize; n]);
    for x in 0..w {
        for y in 0..h {
            line[y] = d[y * w + x];
        }
        distance_1d(&line[..h], &mut out[..h], &mut v, &mut z, &mut from[..h]);
        for y in 0..h {
            d[y * w + x] = out[y];
            row[y * w + x] = from[y] as u32;
        }
    }
    let mut grown = coverage.to_vec();
    for y in 0..h {
        distance_1d(&d[y * w..(y + 1) * w], &mut out[..w], &mut v, &mut z, &mut from[..w]);
        for x in 0..w {
            // The edge is at most half a pixel nearer than the transform says.
            if grown[y * w + x] == 255 || out[x].sqrt() >= radius + 1.0 {
                continue;
            }
            let (nx, ny) = (from[x], row[y * w + from[x]] as usize);
            // The transform adds the pixel's bare part at a right angle to the distance, not along
            // it, so the pixel whose edge is nearest can be a neighbour of the one it finds.
            let mut nearest = (f64::INFINITY, 0);
            for qy in ny.saturating_sub(1)..=(ny + 1).min(h - 1) {
                for qx in nx.saturating_sub(1)..=(nx + 1).min(w - 1) {
                    let q = qy * w + qx;
                    if coverage[q] > 0 {
                        let centres = (qx as f64 - x as f64).hypot(qy as f64 - y as f64);
                        let edge = centres + bare(q) - 0.5;
                        if edge < nearest.0 {
                            nearest = (edge, level[q]);
                        }
                    }
                }
            }
            let covered = (radius + 0.5 - nearest.0).clamp(0.0, 1.0);
            let a = &mut grown[y * w + x];
            *a = (*a).max((covered * f64::from(nearest.1)).round() as u8);
        }
    }
    grown
}

/// The most alpha within `radius` pixels (rounded, at least one) of each pixel of `coverage`
/// (`w` × `h`). The circle is taken as the octagon round it, which reaches about a twelfth of
/// the radius past it, in its corners; up to 2 pixels as the square.
fn levels(coverage: &[u8], w: usize, h: usize, radius: f64) -> Vec<u8> {
    let r = (radius.round() as usize).clamp(1, w.max(h).max(1));
    // A square of half-width `side`, widened by `diag` diagonal steps each way along both diagonals.
    let diag = ((r as f64 * (1.0 - std::f64::consts::FRAC_1_SQRT_2)).round() as usize).min((r - 1) / 2);
    let side = r - 2 * diag;
    let mut level = coverage.to_vec();
    let (mut line, mut buf) = (Vec::new(), Vec::new());
    // The `len` pixels from `start`, `step` apart, each replaced by the most within `k` of it.
    let mut widen = |start: usize, step: isize, len: usize, k: usize| {
        let at = |i: usize| start.wrapping_add_signed(step * i as isize);
        line.clear();
        line.extend((0..len).map(|i| level[at(i)]));
        sliding_max(&mut line, k, &mut buf);
        for (i, v) in line.iter().enumerate() {
            level[at(i)] = *v;
        }
    };
    let stride = w as isize;
    for y in 0..h {
        widen(y * w, 1, w, side);
    }
    for x in 0..w {
        widen(x, stride, h, side);
    }
    if diag > 0 {
        // The falling diagonals start in the left column and the top row, the rising ones in the
        // left column and the bottom row.
        for y in 0..h {
            widen(y * w, stride + 1, w.min(h - y), diag);
        }
        for x in 1..w {
            widen(x, stride + 1, h.min(w - x), diag);
        }
        for y in 0..h {
            widen(y * w, 1 - stride, w.min(y + 1), diag);
        }
        for x in 1..w {
            widen((h - 1) * w + x, 1 - stride, h.min(w - x), diag);
        }
    }
    level
}

/// Each of `line`'s values replaced by the most within `k` of it on either side (`buf` is scratch).
fn sliding_max(line: &mut [u8], k: usize, buf: &mut Vec<usize>) {
    let n = line.len();
    let src = line.to_vec();
    // `buf` holds indices of falling values: its front is the window's maximum.
    buf.clear();
    let mut head = 0;
    let mut next = 0;
    for (i, out) in line.iter_mut().enumerate() {
        while next < n && next <= i + k {
            while buf.len() > head && buf.last().is_some_and(|&j| src[j] <= src[next]) {
                buf.pop();
            }
            buf.push(next);
            next += 1;
        }
        while buf[head] + k < i {
            head += 1;
        }
        *out = src[buf[head]];
    }
}

/// Squared distance transform of one line (`f`: 0 at sources, huge elsewhere) into `out`, with
/// the index of each point's nearest source in `from`.
fn distance_1d(f: &[f64], out: &mut [f64], v: &mut [usize], z: &mut [f64], from: &mut [usize]) {
    let n = f.len();
    if n == 0 {
        return;
    }
    let sq = |q: usize| (q * q) as f64;
    let meet = |q: usize, p: usize| ((f[q] + sq(q)) - (f[p] + sq(p))) / (2.0 * (q as f64 - p as f64));
    let mut k = 0usize;
    v[0] = 0;
    z[0] = f64::NEG_INFINITY;
    z[1] = f64::INFINITY;
    for q in 1..n {
        // z[0] is -∞, so this stops at k = 0 at the latest.
        let mut s = meet(q, v[k]);
        while k > 0 && s <= z[k] {
            k -= 1;
            s = meet(q, v[k]);
        }
        k += 1;
        v[k] = q;
        z[k] = s;
        z[k + 1] = f64::INFINITY;
    }
    k = 0;
    for (q, (o, fr)) in out.iter_mut().zip(from.iter_mut()).enumerate() {
        while z[k + 1] < q as f64 {
            k += 1;
        }
        let p = v[k];
        let dq = q as f64 - p as f64;
        *o = dq * dq + f[p];
        *fr = p;
    }
}

/// `pm`'s coverage shrunk by `r` pixels: each pixel takes the smallest alpha within an octagon of
/// radius `r` around it, as white premultiplied by that alpha. Pixels outside `pm` count as
/// transparent.
pub(super) fn erode(pm: &vello_cpu::Pixmap, r: f64) -> vello_cpu::Pixmap {
    let (w, h) = (pm.width() as usize, pm.height() as usize);
    let radius = r.max(0.0).round().min(f64::from(u16::MAX)) as usize;
    // The octagon is a square of half-width `side` widened by `diag` diagonal steps each way along
    // both diagonals, so it reaches `radius` along the axes and about `radius` diagonally.
    let diag = (radius as f64 * (1.0 - std::f64::consts::FRAC_1_SQRT_2)).round() as usize;
    let side = radius.saturating_sub(2 * diag);
    let mut alpha: Vec<u8> = pm.data().iter().map(|p| p.a).collect();
    for (step, k) in [((1, 0), side), ((0, 1), side), ((1, 1), diag), ((1, -1), diag)] {
        alpha = erode_lines(&alpha, w, h, step, k);
    }
    let data = alpha.into_iter().map(|a| vello_cpu::color::PremulRgba8 { r: a, g: a, b: a, a }).collect();
    vello_cpu::Pixmap::from_parts(data, pm.width(), pm.height())
}

/// `src` (`w` × `h`, row by row) with each value replaced by the smallest within `k` steps of it
/// along the lines that `step` walks. Steps past the edge count as 0.
fn erode_lines(src: &[u8], w: usize, h: usize, step: (isize, isize), k: usize) -> Vec<u8> {
    if k == 0 {
        return src.to_vec();
    }
    let inside = |x: isize, y: isize| x >= 0 && y >= 0 && (x as usize) < w && (y as usize) < h;
    let mut out = vec![0; src.len()];
    let mut line = Vec::new();
    let mut window = std::collections::VecDeque::new();
    for y in 0..h as isize {
        for x in 0..w as isize {
            // Each line starts at the pixel whose step back leaves the image.
            if inside(x - step.0, y - step.1) {
                continue;
            }
            line.clear();
            let (mut cx, mut cy) = (x, y);
            while inside(cx, cy) {
                line.push(cy as usize * w + cx as usize);
                (cx, cy) = (cx + step.0, cy + step.1);
            }
            // A running minimum over each pixel's window, with the values still in it in rising order.
            window.clear();
            let mut next = 0;
            for i in 0..line.len() {
                while next < line.len() && next <= i + k {
                    let v = src[line[next]];
                    while window.back().is_some_and(|&(_, b)| b >= v) {
                        window.pop_back();
                    }
                    window.push_back((next, v));
                    next += 1;
                }
                while window.front().is_some_and(|&(j, _)| j + k < i) {
                    window.pop_front();
                }
                let whole = i >= k && i + k < line.len();
                out[line[i]] = if whole { window.front().map_or(0, |&(_, v)| v) } else { 0 };
            }
        }
    }
    out
}
