//! Soft object effects (Effects panel): drop shadow, outer glow, inner shadow and basic feather,
//! drawn with vello filter layers.
//!
//! vello_cpu only supports filter layers in single-threaded contexts, so on the multithreaded
//! pipeline each effect is rendered into an offscreen single-threaded context cropped to its
//! reach and composited back as an image ([`Renderer::with_filters`]); single-threaded contexts
//! draw directly. A very wide blur goes offscreen in both, at a lower resolution; the object
//! itself and what keeps an effect inside it stay at full resolution.
//!
//! - Drop shadow / outer glow: the object's silhouette (everything it paints: fill, image, text,
//!   stroke; a group's objects together) in a `DropShadowOnly` layer under the object. `size`
//!   sets the blur (σ = size / 2), `spread` (percent of size) grows the silhouette instead of
//!   blurring it: what is painted grows by an exact distance transform of its coverage, so a
//!   transparent part of an image casts nothing along its frame. The shadow's opacity rides on
//!   the filter colour's alpha.
//!   With Object Knocks Out Shadow, the object's shape is cleared out of the finished shadow.
//! - Inner shadow: the inverse of the offset shape, blurred, clipped to the shape, on top.
//! - Inner glow, bevel and emboss, satin: built like the inner shadow (an offset inverse of the
//!   shape, blurred and clipped) with their blend modes; satin shows where two offset copies'
//!   coverages differ. A bevel's bands outside the shape are drawn below the object as a shadow
//!   that the object knocks out.
//! - The effects inside a group, an image frame, and the Stroke and Text levels follow what these paint. The effect is
//!   made from the shape of that, with every object and level in it at full strength: opacity is not an edge. The
//!   finished effect is then multiplied by what is painted, once, so it is as translucent as what it lies on.
//! - Feather: the object is masked by its shape inset by half the width and blurred, so the
//!   edge fades from ~0 at the path to full strength `width` inside. On the Stroke, Text and
//!   Graphic levels and on groups the shape is what they paint. The basic, directional and
//!   gradient feathers fade the inner effects with the object.
//!
//! This file holds what the effects share. `shadows` has the shadows and glows, `bevel` the bevel
//! and satin, `feathers` the feathers, `groups` a group's silhouette and the effects inside it, and
//! `noise` the grain of an effect with Noise.

use std::collections::HashMap;
use std::sync::{Arc, Weak};

use designcraft_doc::{
    Asset, AssetId, Content, DocSettings, Document, Effects, Fill, InkManager, Item, ItemId, Layer, Level, Levels, Stroke, StrokeStyleDef,
    Transparency,
};
use designcraft_geom::{Affine, BezPath, Rect, Shape, Vec2};
use vello_common::filter_effects::{EdgeMode, Filter, FilterPrimitive};
use vello_cpu::peniko::{self, BlendMode, Compose, Mix};
use vello_cpu::{Pixmap, RenderContext, kurbo};

use crate::{Frame, RenderOptions, Renderer};
use designcraft_compose::{ComposedStory, FrameText, ShownOn};

mod bevel;
mod feathers;
mod groups;
mod noise;
mod shadows;

use feathers::Feathers;
pub(crate) use feathers::feathered;
use groups::Silhouette;
pub(crate) use groups::{has_inner, inner_spread};
use noise::{Grain, apply_noise};

/// Shadow offset (spread units) for an InDesign angle (degrees, light direction) and distance.
pub(crate) fn offset(angle: f64, distance: f64) -> Vec2 {
    let a = angle.to_radians();
    let distance = bound(distance);
    Vec2::new(-a.cos() * distance, a.sin() * distance)
}

/// How far (points) the effects of `it` reach outside its geometry.
pub(crate) fn outset(it: &Item) -> f64 {
    outset_scaled(it, 1.0)
}

/// [`outset`] for an item whose transform stretches lengths by up to `scale`: the blur and the
/// shadow's distance are spread lengths, but the spread's growth is a distance on the device grid
/// (see [`Renderer::draw_below`]) and grows with the item's transform.
pub(crate) fn outset_scaled(it: &Item, scale: f64) -> f64 {
    effects_outset(&it.effects, scale) + levels_outset(it, scale)
}

/// How far the shadows, glows and outer bevels of the fill, stroke, text and graphic levels reach outside the
/// geometry. The object's own shadow and glow are cast by what the levels paint, so they reach this
/// much further again.
fn levels_outset(it: &Item, scale: f64) -> f64 {
    PART_LEVELS.into_iter().filter_map(|l| level_of(it, l)).map(|t| effects_outset(&t.effects, scale)).fold(0.0, f64::max)
}

/// [`outset_scaled`] for one set of effects.
fn effects_outset(e: &Effects, scale: f64) -> f64 {
    let extra = |size: f64, pct: f64| split(size, pct).1 * (scale - 1.0).max(0.0);
    let mut o: f64 = 0.0;
    if e.drop_shadow.on {
        let s = &e.drop_shadow;
        o = o.max(bound(s.distance).abs() + bound(s.size).abs() * 1.6 + 1.0 + extra(s.size, s.spread));
    }
    if e.outer_glow.on {
        let g = &e.outer_glow;
        o = o.max(bound(g.size).abs() * 1.6 + 1.0 + extra(g.size, g.spread));
    }
    if bevels_outside(e) {
        o = o.max(bevel::outer_reach(&e.bevel));
    }
    o
}

/// Whether `e` has a bevel with a band outside the shape.
fn bevels_outside(e: &Effects) -> bool {
    e.bevel.on && (e.bevel.style.highlight_outside() || e.bevel.style.shadow_outside())
}

/// Whether any of `e` is drawn below its object ([`Renderer::draw_below`]).
pub(crate) fn casts_below(e: &Effects) -> bool {
    e.drop_shadow.on || e.outer_glow.on || bevels_outside(e)
}

/// Whether `it` is drawn as its objects together, without a body of its own.
fn drawn_as_group(it: &Item) -> bool {
    it.is_group() || !it.children().is_empty() && !it.has_nested_items()
}

/// The levels inside the object level, each drawn as its own layer round its part of the body.
pub(crate) const PART_LEVELS: [Level; 4] = [Level::Fill, Level::Stroke, Level::Text, Level::Graphic];

/// The transparency of one of `it`'s part levels, or None where `it` has no such level (as
/// [`Item::transparency`], without copying it). The object level is not a part level.
pub(crate) fn level_of(it: &Item, level: Level) -> Option<&Transparency> {
    match level {
        Level::Fill if !it.is_group() => Some(&it.levels.fill),
        Level::Stroke if !it.is_group() => Some(&it.levels.stroke),
        Level::Text if it.is_text_frame() => Some(&it.levels.text),
        Level::Graphic => it.graphic().map(|g| &*g.transparency),
        _ => None,
    }
}

/// The item a level's effects are drawn on: a clone of `it` with that level's opacity, blend and
/// effects as its object level, default levels, and only the part the level covers (fill level:
/// the fill; stroke level: the stroke; text and graphic levels: the content). Form fields belong to
/// no level. The object level's proxy is `it` itself. None when `it` has no such level. Every
/// drawing of level effects goes through this one definition, the flattener's images included.
pub fn level_proxy(it: &Item, level: Level) -> Option<Item> {
    let t = it.transparency(level)?;
    let mut p = it.clone();
    if level == Level::Object {
        return Some(p);
    }
    p.opacity = t.opacity;
    p.blend = t.blend;
    p.effects = t.effects;
    *p.levels = Levels::default();
    p.form_field = None;
    match level {
        Level::Fill => {
            p.stroke = Stroke::none();
            p.content = Content::Unassigned;
        }
        Level::Stroke => {
            p.fill = Fill::none();
            p.content = Content::Unassigned;
        }
        Level::Text | Level::Graphic | Level::Object => {
            p.fill = Fill::none();
            p.stroke = Stroke::none();
        }
    }
    if let Content::Graphic(g) = &mut p.content {
        *g.transparency = Transparency::default();
    }
    Some(p)
}

/// The largest factor `m` stretches a length by (its linear part's largest singular value), or
/// None when that is not finite.
pub(crate) fn max_scale(m: Affine) -> Option<f64> {
    let [a, b, c, d, _, _] = m.as_coeffs();
    let s = a * a + b * b + c * c + d * d;
    let det = a * d - b * c;
    let v = ((s + (s * s - 4.0 * det * det).max(0.0).sqrt()) / 2.0).sqrt();
    v.is_finite().then_some(v)
}

/// (blur σ, growth) in points for an effect `size` with `pct` percent hardened.
fn split(size: f64, pct: f64) -> (f64, f64) {
    let size = bound(size).max(0.0);
    let p = (pct / 100.0).clamp(0.0, 1.0);
    (size * (1.0 - p) / 2.0, size * p)
}

/// Largest blur standard deviation handed to the filter planner, in points: far wider than any
/// page, so a larger one looks the same. Its planner squares the value in f32, so an unbounded
/// finite size would overflow to infinity there and never finish.
const MAX_SIGMA: f64 = 1.0e6;

/// Largest effect extent (size, distance, feather width) used for geometry, in points: twice the
/// largest blur, so a size of any finite value, or infinity, cannot overflow later arithmetic
/// (`sigma * 3.0`, padding, reach). NaN is 0.
fn bound(v: f64) -> f64 {
    if v.is_nan() { 0.0 } else { v.clamp(-2.0 * MAX_SIGMA, 2.0 * MAX_SIGMA) }
}

fn std_dev(sigma: f64) -> f32 {
    if sigma.is_nan() { 0.0 } else { sigma.clamp(0.0, MAX_SIGMA) as f32 }
}

fn blur(sigma: f64) -> Filter {
    Filter::from_primitive(FilterPrimitive::GaussianBlur { std_deviation: std_dev(sigma), edge_mode: EdgeMode::None })
}

fn shadow(sigma: f64, color: peniko::Color) -> Filter {
    Filter::from_primitive(FilterPrimitive::DropShadowOnly { dx: 0.0, dy: 0.0, std_deviation: std_dev(sigma), color, edge_mode: EdgeMode::None })
}

/// The spread-space box of what the object paints: its shape and stroke.
fn painted_reach(it: &Item, bp: &BezPath, xf: Affine) -> Rect {
    // The stroke is drawn through `xf`, which stretches it.
    let scale = max_scale(xf).unwrap_or(1.0);
    let sw = if it.stroke.is_none() { 0.0 } else { it.stroke.extent() * scale };
    // The levels' shadows and glows are painted too.
    let pad = sw + 1.0 + levels_outset(it, scale);
    xf.transform_rect_bbox(bp.bounding_box()).inflate(pad, pad)
}

/// What casts an effect below it: the object, its shape, its transform to the spread and the page
/// it shows on.
#[derive(Clone, Copy)]
pub(crate) struct Caster<'a> {
    pub(crate) it: &'a Item,
    pub(crate) bp: &'a BezPath,
    pub(crate) xf: Affine,
    pub(crate) page: ShownOn,
}

/// The margin (spread space) round `r`, the box of a text frame, that its ink may reach beyond (italics,
/// swashes, big initials, type on a path, anchored objects); 0 for anything else. Culling and the
/// shadow and glow of text share it.
pub(crate) fn text_margin(it: &Item, r: Rect) -> f64 {
    match it.content {
        designcraft_doc::Content::Text(_) => 36.0 + 0.25 * r.width().max(r.height()),
        _ => 0.0,
    }
}

/// What an effect inside an object follows instead of the object's shape.
#[derive(Clone, Copy)]
enum Painted<'a> {
    /// What the object's body paints, on the page it shows on.
    Body(&'a Item, ShownOn),
    /// What the objects of a group paint together, and the shape of that.
    Group(Caster<'a>, &'a Silhouette),
}

/// What the effects inside an object are drawn on: the spread-space box of what they paint, the
/// object's shape and its transform to the spread. With `painted` an effect follows what is painted
/// instead of the shape. With `fade` it fades with those feathers.
#[derive(Clone, Copy)]
struct Inside<'a> {
    reach: Rect,
    bp: &'a BezPath,
    xf: Affine,
    painted: Option<Painted<'a>>,
    fade: Option<&'a Feathers<'a>>,
}

/// An edge [`Renderer::inner_edge`] draws: how far the shape moves (spread space), the blur, the growth
/// (spread space) of what is outside the shape, the colour, how it blends and its grain.
struct Edge {
    off: Vec2,
    sigma: f64,
    choke: f64,
    paint: peniko::Color,
    mix: Mix,
    grain: Option<Grain>,
}

impl Renderer {
    /// Whether the item being drawn is a Stroke or Text level's proxy, whose inner effects are
    /// limited to what it paints (the stroke's band, the glyphs) rather than to its path.
    fn proxy_paints_coverage(&self) -> bool {
        matches!(self.proxy, Some(Level::Stroke | Level::Text))
    }

    /// Whether the effects along `it`'s edge have an inside to be drawn in: a closed shape, a group's objects, or
    /// what a Stroke or Text level paints, which an open path has too.
    fn has_inside(&self, it: &Item) -> bool {
        drawn_as_group(it) || it.path.is_closed() || self.proxy_paints_coverage()
    }

    /// Draw an item with soft effects: below-effects, the (feathered) body, inner shadow.
    pub(crate) fn draw_item_fx(&mut self, ctx: &mut RenderContext, f: &Frame, it: &Item, bp: &BezPath, xf: Affine, page: ShownOn) {
        let e = &it.effects;
        let reach = painted_reach(it, bp, xf);
        // Glyphs overhang their frame (italics, swashes, big initials): the same margin as culling
        // gives text frames, so the shadow and glow keep that ink.
        let margin = text_margin(it, reach);
        let who = Caster { it, bp, xf, page };
        self.draw_below(ctx, f, who, reach.inflate(margin, margin));
        let feathers = self.feathers_of(ctx, f, who, reach);
        self.draw_feathered(ctx, f, who, feathers.as_ref());
        if !self.has_inside(it) {
            return;
        }
        // The feathers fade the inner effects with the object: each one is faded in its own
        // layer before it blends with what is behind.
        let fade = feathers.as_ref();
        // An image's edge is where it is opaque, not the frame: inner shadows, glows and bevels
        // follow what is painted when the frame holds a graphic. On the Stroke and Text levels'
        // proxies they follow what that level paints: the band of the stroke, the glyphs. The
        // Fill level's edge is the path, as the object level's is, so its choke applies.
        let painted = (self.proxy_paints_coverage() || matches!(it.content, Content::Graphic(_))).then_some(Painted::Body(it, page));
        // What is painted includes the glyphs' overhang past the frame, as for the below-effects.
        // Effects clipped to the path stay inside the path's box.
        let reach = if painted.is_some() { reach.inflate(margin, margin) } else { reach };
        let inside = Inside { reach, bp, xf, painted, fade };
        self.inner_shadow(ctx, f, e, inside);
        self.inner_glow(ctx, f, e, inside);
        self.satin(ctx, f, e, inside);
        self.bevel(ctx, f, e, inside);
    }

    /// An inner shadow-like edge: everything outside the shape moved by the edge's `off`, blurred by
    /// its `sigma`, clipped to the shape and blended with its `mix`. With `painted`, the shape is
    /// that of what the object paints ([`Renderer::draw_shape`]), so a transparent part of an image is
    /// outside it: the edge runs along the image's opaque pixels, not the frame; in a group it runs
    /// round its objects together and grows by the `choke`. With `fade`, the edge fades with the
    /// object's feathers.
    fn inner_edge(&mut self, ctx: &mut RenderContext, f: &Frame, inside: Inside, edge: Edge) {
        let Inside { reach, bp, xf, painted, .. } = inside;
        let Edge { off, sigma, choke, paint, mix, grain } = edge;
        let sigma = bound(sigma).max(0.0);
        let choke = bound(choke);
        if let Some(painted) = painted {
            let choked = match painted {
                Painted::Group(_, shape) if choke > 0.0 => Some(shape.choked(choke)),
                _ => None,
            };
            self.with_blended_filters(ctx, f, inside, sigma, mix, grain, |me, c, fr| {
                let pad = sigma * 4.0 + choke + off.hypot() + 4.0 * fr.px;
                let area = reach.inflate(pad, pad);
                // The colour everywhere but under the shape moved by `off`, blurred.
                c.set_transform(fr.view);
                c.push_layer(None, None, None, None, Some(blur(sigma)));
                c.set_paint(paint);
                c.fill_rect(&area);
                c.set_transform(Affine::IDENTITY);
                c.push_layer(None, Some(BlendMode::new(Mix::Normal, Compose::DestOut)), None, None, None);
                let moved = Frame { view: fr.view * Affine::translate(off), ..*fr };
                match &choked {
                    Some(shape) => shape.draw(c, &moved),
                    None => me.draw_shape(c, &moved, inside),
                }
                c.pop_layer();
                c.pop_layer();
            });
            return;
        }
        self.with_blended_filters(ctx, f, inside, sigma, mix, grain, |_, c, fr| {
            c.set_transform(fr.view);
            c.push_layer(None, None, None, None, Some(blur(sigma)));
            // Everything outside the offset shape, so the colour bleeds in from the edges.
            let m = Affine::translate(off) * xf;
            let pad = sigma * 4.0 + choke + off.hypot() + 4.0 * fr.px;
            let mut inv = m.transform_rect_bbox(bp.bounding_box()).inflate(pad, pad).to_path(0.1);
            let mut shape = bp.clone();
            shape.apply_affine(m);
            inv.extend(shape.iter());
            c.set_paint(paint);
            c.set_fill_rule(peniko::Fill::EvenOdd);
            c.fill_path(&inv);
            c.set_fill_rule(peniko::Fill::NonZero);
            if choke > 0.0 {
                c.set_stroke(kurbo::Stroke::new(choke * 2.0).with_join(kurbo::Join::Round));
                c.stroke_path(&shape);
            }
            c.pop_layer();
        });
    }

    /// Draw the shape an effect inside an object is made from, when that is not the object's path: what
    /// is painted, with the objects and levels in it at full strength whatever their opacity. A
    /// translucent pixel of an image counts by its own alpha.
    fn draw_shape(&mut self, c: &mut RenderContext, fr: &Frame, inside: Inside) {
        match inside.painted {
            Some(Painted::Body(it, page)) => {
                let was = std::mem::replace(&mut self.solid, true);
                self.draw_body(c, fr, it, inside.bp, inside.xf, page);
                self.solid = was;
            }
            Some(Painted::Group(_, shape)) => shape.draw(c, fr),
            None => {}
        }
    }

    /// Keep of the layer drawn last on `ctx` only what lies on what the object paints, as opaque as it is there.
    fn keep_on_painted(&mut self, ctx: &mut RenderContext, f: &Frame, inside: Inside) {
        let Some(painted) = inside.painted else { return };
        ctx.set_transform(Affine::IDENTITY);
        ctx.push_layer(None, Some(BlendMode::new(Mix::Normal, Compose::DestIn)), None, None, None);
        match painted {
            Painted::Body(it, page) => self.draw_body(ctx, f, it, inside.bp, inside.xf, page),
            Painted::Group(_, shape) if shape.as_painted => shape.draw(ctx, f),
            Painted::Group(who, _) => self.draw_silhouette(ctx, f, who, Cast::default()),
        }
        ctx.pop_layer();
    }

    /// [`Renderer::with_filters`] clipped to the object's shape, blended with `mix`. The effect's
    /// blend must see the object's backdrop, outside its clipping and offscreen filter layers.
    /// Putting it inside the clip blends with transparent pixels instead. With `painted`, what
    /// `draw` paints is kept only where the object paints, on `ctx`, so at full resolution however
    /// low that of the filters is. It gets `grain`, and with `fade` it is faded by the object's
    /// feathers, before it blends.
    #[allow(clippy::too_many_arguments)]
    fn with_blended_filters(
        &mut self,
        ctx: &mut RenderContext,
        f: &Frame,
        inside: Inside,
        sigma: f64,
        mix: Mix,
        grain: Option<Grain>,
        draw: impl FnOnce(&mut Self, &mut RenderContext, &Frame),
    ) {
        let Inside { reach, bp, xf, painted, fade } = inside;
        let layered = mix != Mix::Normal || fade.is_some() || grain.is_some() || painted.is_some();
        if layered {
            ctx.set_transform(Affine::IDENTITY);
            ctx.push_layer(None, Some(BlendMode::new(mix, Compose::SrcOver)), None, None, None);
        }
        // The Stroke and Text levels' proxies keep their inner effects where they paint, which a
        // stroke or glyphs do past the frame's path too, and so do a group's, which has no shape
        // of its own. Every other inner effect draws shapes that reach outside the path and needs
        // its clip.
        let shaped = !self.proxy_paints_coverage() && !matches!(painted, Some(Painted::Group(..)));
        self.with_filters(ctx, f, reach, sigma, shaped.then_some((bp, xf)), draw);
        self.keep_on_painted(ctx, f, inside);
        apply_noise(ctx, f, reach, grain);
        if let Some(feathers) = fade {
            self.fade(ctx, f, feathers);
        }
        if layered {
            ctx.pop_layer();
        }
    }

    /// Run `draw`, which pushes filter layers. Single-threaded contexts draw directly. On a
    /// multithreaded context, or for a blur wider than [`MAX_BLUR_SPREAD`], the layer is drawn into
    /// an offscreen single-threaded context covering `reach` (spread space) plus the blur's spread,
    /// then composited back. `clip` (a path and its spread transform) clips what `draw` paints;
    /// at a lower resolution it clips the composited image on `ctx`, so its edge stays sharp.
    pub(crate) fn with_filters(
        &mut self,
        ctx: &mut RenderContext,
        f: &Frame,
        reach: Rect,
        sigma: f64,
        clip: Option<(&BezPath, Affine)>,
        draw: impl FnOnce(&mut Self, &mut RenderContext, &Frame),
    ) {
        let sigma = bound(sigma).max(0.0);
        // 3σ of the Gaussian in pixels, plus a pixel of antialiasing.
        let spread = sigma * 3.0 / f.px + 2.0;
        if !f.mt && spread <= MAX_BLUR_SPREAD {
            push_clip(ctx, f, clip);
            draw(self, ctx, f);
            pop_clip(ctx, clip);
            return;
        }
        let Some(o) = offscreen(f.view.transform_rect_bbox(reach), spread, ctx.width(), ctx.height()) else { return };
        // Clip where the result is at full resolution: offscreen unless that is reduced.
        let (inner, outer) = if o.scale > 1.0 { (None, clip) } else { (clip, None) };
        let pm = self.draw_offscreen(f, &o, inner, draw);
        push_clip(ctx, f, outer);
        place(ctx, o.x0, o.y0, o.scale, Arc::new(pm));
        pop_clip(ctx, outer);
    }

    /// `draw` into the single-threaded offscreen image `o`.
    fn draw_offscreen(
        &mut self,
        f: &Frame,
        o: &Offscreen,
        clip: Option<(&BezPath, Affine)>,
        draw: impl FnOnce(&mut Self, &mut RenderContext, &Frame),
    ) -> Pixmap {
        let mut off = RenderContext::new_with(o.width, o.height, vello_cpu::RenderSettings { num_threads: 0, ..Default::default() });
        let view = Affine::scale(1.0 / o.scale) * Affine::translate((-o.x0, -o.y0)) * f.view;
        let shifted = Frame { mt: false, view, px: f.px * o.scale, ..*f };
        push_clip(&mut off, &shifted, clip);
        draw(self, &mut off, &shifted);
        pop_clip(&mut off, clip);
        off.flush();
        let mut pm = Pixmap::new(o.width, o.height);
        off.render(&mut pm, &mut self.resources);
        pm
    }

    /// [`Renderer::with_filters`] for a drop shadow or an outer glow of `it`, keeping its image
    /// between renders. While the object, its effect, the view's scale and rotation, the render
    /// options and the document's colors, styles, layers and images stay the same, a move of the object
    /// or of the view by whole device pixels places the kept image again instead of drawing and
    /// blurring it. Only multithreaded contexts (the canvas) keep images, and only of objects
    /// without nested items. A text frame's image is kept only with Spread (it costs a silhouette
    /// and a distance transform), while the composition cache hands out the same composed story,
    /// and not when that places anchored objects: their own text changes without it.
    #[allow(clippy::too_many_arguments)]
    fn with_kept_filters(
        &mut self,
        ctx: &mut RenderContext,
        f: &Frame,
        it: &Item,
        xf: Affine,
        page: ShownOn,
        look: Look,
        reach: Rect,
        draw: impl FnOnce(&mut Self, &mut RenderContext, &Frame),
    ) {
        let story = match it.text_frame() {
            Some(tf) if f.mt && look.grow > 0.0 => Some(self.story(f, tf.story, page)),
            _ => None,
        };
        let text_keepable = it.text_frame().is_none() || story.as_ref().is_some_and(|cs| !cs.frame(it.id).is_some_and(places_objects));
        let keepable = f.mt && text_keepable && it.children().is_empty() && it.media.is_none();
        if !keepable {
            self.with_filters(ctx, f, reach, look.sigma, None, draw);
            return;
        }
        let [a, b, c, d, e, g] = (f.view * xf).as_coeffs();
        let [va, vb, vc, vd, _, _] = f.view.as_coeffs();
        let (linear, anchor) = ([a, b, c, d, va, vb, vc, vd], Vec2::new(e, g));
        let plate = crate::PLATE.with(std::cell::Cell::get);
        let rich_black = crate::color::RICH_BLACK.with(std::cell::Cell::get);
        let key = (it.id, self.proxy, page, look.slot, plate);
        let tick = self.kept.tick;
        if let Some(k) = self.kept.entries.get_mut(&key)
            && k.look == look
            && k.linear == linear
            && k.px == f.px
            && k.rich_black == rich_black
            && k.opts == *f.opts
            && k.story.as_ref().map(Weak::as_ptr) == story.as_ref().map(Arc::as_ptr)
            && (Item { xf: k.item.xf, ..it.clone() }) == k.item
        {
            let shift = anchor - k.anchor;
            let (dx, dy) = (shift.x.round(), shift.y.round());
            if (shift.x - dx).abs() < 1e-3 && (shift.y - dy).abs() < 1e-3 {
                k.used = tick;
                let (x0, y0, scale, image) = (k.x0 + dx, k.y0 + dy, k.scale, k.image.clone());
                place(ctx, x0, y0, scale, image);
                return;
            }
        }
        // The whole effect, not only the part in view, so that it can be placed anywhere later.
        let spread = bound(look.sigma).max(0.0) * 3.0 / f.px + 2.0;
        let whole = f.view.transform_rect_bbox(reach).inflate(spread, spread);
        let covers = |o: &Offscreen| f64::from(o.width) * o.scale >= whole.x1 - o.x0 && f64::from(o.height) * o.scale >= whole.y1 - o.y0;
        let Some(o) = fit(whole, spread).filter(|o| usize::from(o.width) * usize::from(o.height) <= KEEP_MAX_PIXELS && covers(o)) else {
            self.with_filters(ctx, f, reach, look.sigma, None, draw);
            return;
        };
        // Text draws only the lines in view: here every line the effect takes in is.
        let visible = if story.is_some() { f.visible.union(reach) } else { f.visible };
        let (image, deferred) = crate::images::deferring(|| self.draw_offscreen(&Frame { visible, ..*f }, &o, None, draw));
        let image = Arc::new(image);
        #[cfg(test)]
        {
            self.kept.drawn += 1;
        }
        place(ctx, o.x0, o.y0, o.scale, image.clone());
        // Drawn from a placeholder or a stand-in for an image still decoding: not its shape.
        if deferred {
            return;
        }
        let kept = Kept {
            item: it.clone(),
            story: story.as_ref().map(Arc::downgrade),
            linear,
            anchor,
            look,
            opts: f.opts.clone(),
            px: f.px,
            rich_black,
            x0: o.x0,
            y0: o.y0,
            scale: o.scale,
            image,
            used: tick,
        };
        self.kept.insert(f.doc, key, kept);
    }
}

/// Whether `ft` places an anchored object: in its lines, its table cells or its footnotes.
fn places_objects(ft: &FrameText) -> bool {
    !ft.objects.is_empty()
        || ft.tables.iter().flat_map(|t| &t.cells).any(|c| c.text.frames.first().is_some_and(places_objects))
        || ft.notes.iter().any(|n| n.text.frames.first().is_some_and(places_objects))
}

/// Paint `image` with its top-left corner at device pixel (`x0`, `y0`), each of its pixels
/// covering `scale` device pixels.
fn place(ctx: &mut RenderContext, x0: f64, y0: f64, scale: f64, image: Arc<Pixmap>) {
    let (w, h) = (f64::from(image.width()), f64::from(image.height()));
    ctx.set_transform(Affine::translate((x0, y0)) * Affine::scale(scale));
    ctx.set_paint(vello_cpu::Image { image: vello_cpu::ImageSource::Pixmap(image), sampler: peniko::ImageSampler::default() });
    ctx.fill_rect(&Rect::new(0.0, 0.0, w, h));
    ctx.set_transform(Affine::IDENTITY);
}

/// Pixels one kept effect image may have; a larger one is drawn each time.
const KEEP_MAX_PIXELS: usize = 4 << 20;
/// Pixels all kept effect images may have together (128 MiB).
const KEEP_BUDGET: usize = 32 << 20;
/// Renders an image no render has placed is kept for.
const KEEP_RENDERS: u64 = 256;

/// What a kept image is of: the object, the level whose proxy cast it (None: the object level),
/// the page it shows on, the effect and the ink plate.
type KeptKey = (ItemId, Option<Level>, ShownOn, Slot, Option<u8>);

/// The effect below an object a kept image is of.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Slot {
    OuterGlow,
    DropShadow,
    BevelHighlight,
    BevelShadow,
}

/// What of an object casts an effect below it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Cast {
    /// The object's own feathers fade it.
    faded: bool,
    /// Its shape: its parts and objects at full strength whatever their opacity, without their effects.
    shape: bool,
}

/// What an effect image looks like apart from the object: its offset (spread space), blur,
/// growth and colour, and what of the object casts it.
#[derive(Clone, Copy, PartialEq)]
struct Look {
    slot: Slot,
    off: Vec2,
    sigma: f64,
    grow: f64,
    paint: [f32; 4],
    cast: Cast,
}

/// One kept effect image and what it was drawn from.
struct Kept {
    /// The object, with the transform it had.
    item: Item,
    /// A text frame's composed story. A Weak keeps its address from being reused by another.
    story: Option<Weak<ComposedStory>>,
    /// The linear parts of the object's spread → device transform and of the view (the effect offset turns with the view).
    linear: [f64; 8],
    /// The device position of the object's origin.
    anchor: Vec2,
    look: Look,
    opts: RenderOptions,
    px: f64,
    rich_black: bool,
    x0: f64,
    y0: f64,
    scale: f64,
    image: Arc<Pixmap>,
    used: u64,
}

/// What every kept image depends on besides its object.
struct Deps {
    colors: designcraft_color::cms::ColorSettings,
    swatches: Vec<designcraft_color::Swatch>,
    settings: DocSettings,
    inks: InkManager,
    stroke_styles: Vec<StrokeStyleDef>,
    layers: Vec<Layer>,
    /// Held, so that an asset changed in place or a new one at the same address is a new `Arc`.
    assets: Vec<(AssetId, Arc<Asset>)>,
}

impl Deps {
    fn of(doc: &Document) -> Self {
        Deps {
            colors: designcraft_color::cms::active_settings(),
            swatches: doc.swatches.clone(),
            settings: doc.settings.clone(),
            inks: doc.inks.clone(),
            stroke_styles: doc.stroke_styles.clone(),
            layers: doc.layers.clone(),
            assets: doc.assets.iter().map(|(id, a)| (*id, a.clone())).collect(),
        }
    }
    fn same(&self, doc: &Document) -> bool {
        self.colors == designcraft_color::cms::active_settings()
            && self.swatches == doc.swatches
            && self.settings == doc.settings
            && self.inks.same_output_colors(&doc.inks)
            && self.stroke_styles == doc.stroke_styles
            && self.layers == doc.layers
            && self.assets.len() == doc.assets.len()
            && self.assets.iter().zip(&doc.assets).all(|((a, p), (b, x))| a == b && Arc::ptr_eq(p, x))
    }
}

/// Drop shadows and outer glows kept between renders ([`Renderer::with_kept_filters`]), at most
/// [`KEEP_BUDGET`] pixels; the images used longest ago go first, and an image no render placed
/// in [`KEEP_RENDERS`] renders goes too.
#[derive(Default)]
pub(crate) struct KeptEffects {
    deps: Option<Deps>,
    entries: HashMap<KeptKey, Kept>,
    pixels: usize,
    tick: u64,
    /// Effect images drawn for keeping (tests).
    #[cfg(test)]
    pub(crate) drawn: usize,
}

impl KeptEffects {
    /// Start a render of `doc`: drop every image when what they depend on changed.
    pub(crate) fn begin(&mut self, doc: &Document) {
        self.tick += 1;
        if !self.deps.as_ref().is_some_and(|d| d.same(doc)) {
            self.clear();
            return;
        }
        let tick = self.tick;
        let before = self.entries.len();
        self.entries.retain(|_, k| k.used + KEEP_RENDERS >= tick);
        if self.entries.len() != before {
            self.pixels = self.entries.values().map(|k| k.image.width() as usize * k.image.height() as usize).sum();
        }
    }
    pub(crate) fn clear(&mut self) {
        self.entries.clear();
        self.pixels = 0;
        self.deps = None;
    }
    fn insert(&mut self, doc: &Document, key: KeptKey, kept: Kept) {
        if self.deps.is_none() {
            self.deps = Some(Deps::of(doc));
        }
        let size = |k: &Kept| k.image.width() as usize * k.image.height() as usize;
        self.pixels += size(&kept);
        if let Some(old) = self.entries.insert(key, kept) {
            self.pixels -= size(&old);
        }
        while self.pixels > KEEP_BUDGET {
            let Some(oldest) = self.entries.iter().min_by_key(|(_, k)| k.used).map(|(key, _)| *key) else { break };
            if let Some(old) = self.entries.remove(&oldest) {
                self.pixels -= size(&old);
            }
        }
    }
}

fn push_clip(ctx: &mut RenderContext, f: &Frame, clip: Option<(&BezPath, Affine)>) {
    if let Some((bp, xf)) = clip {
        ctx.set_transform(f.view * xf);
        ctx.push_clip_layer(bp);
    }
}

fn pop_clip(ctx: &mut RenderContext, clip: Option<(&BezPath, Affine)>) {
    if clip.is_some() {
        ctx.pop_layer();
    }
}

/// The widest blur (3σ, device pixels) drawn at full resolution. vello pads a filter layer by the
/// blur's width on every side, so a wide blur needs gigabytes; it is drawn at a lower resolution
/// instead, where it is this wide, and has no detail to lose there.
const MAX_BLUR_SPREAD: f64 = 1024.0;

/// An offscreen image for [`Renderer::with_filters`]: where it goes on the device, how many device
/// pixels one of its pixels covers, and its size.
#[derive(Debug, PartialEq)]
struct Offscreen {
    x0: f64,
    y0: f64,
    scale: f64,
    width: u16,
    height: u16,
}

/// The offscreen image an effect is drawn in: `reach` (device pixels) widened by the blur's
/// `spread`, within the window widened the same way, at a resolution that keeps the blur within
/// [`MAX_BLUR_SPREAD`], at most `MAX_SIDE` a side. `None` when none of it shows.
fn offscreen(reach: Rect, spread: f64, width: u16, height: u16) -> Option<Offscreen> {
    let screen = Rect::new(0.0, 0.0, f64::from(width), f64::from(height)).inflate(spread, spread);
    fit(reach.inflate(spread, spread).intersect(screen), spread)
}

/// The offscreen image covering `r` (device pixels) for a blur of `spread`, or `None` when it is
/// empty, not finite or more than `MAX_SIDE` a side.
fn fit(r: Rect, spread: f64) -> Option<Offscreen> {
    if !(r.x0.is_finite() && r.y0.is_finite() && r.x1.is_finite() && r.y1.is_finite()) {
        return None;
    }
    let (x0, y0) = (r.x0.floor(), r.y0.floor());
    let scale = (spread / MAX_BLUR_SPREAD).max(1.0);
    let side = |len: f64| (len / scale).ceil().min(crate::MAX_SIDE as f64);
    let (w, h) = (side(r.x1.ceil() - x0), side(r.y1.ceil() - y0));
    (w >= 1.0 && h >= 1.0).then_some(Offscreen { x0, y0, scale, width: w as u16, height: h as u16 })
}

/// `fr` with its view moved by `off` (spread space), and its visible area widened by `pad` to take
/// in what grows or blurs into view from outside it.
fn moved_frame<'a>(fr: &Frame<'a>, off: Vec2, pad: f64) -> Frame<'a> {
    let pad = bound(pad).max(0.0);
    Frame { view: fr.view * Affine::translate(off), visible: (fr.visible - off).inflate(pad, pad), ..*fr }
}

/// Spread-space box of what a group's objects paint (`xf`: the group's spread transform): each
/// shown object's path through its own transform, widened by its stroke as that transform
/// stretches it, and by the margin text ink may hang outside its frame. Walks iteratively, as [`Item::feather_bounds`] does.
pub(crate) fn group_reach(it: &Item, xf: Affine) -> Rect {
    let mut stack: Vec<_> = it.shown_children().map(|c| (c.as_ref(), xf * c.xf)).collect();
    let mut bounds: Option<Rect> = None;
    while let Some((c, cxf)) = stack.pop() {
        if c.hidden {
            continue;
        }
        if c.is_group() {
            stack.extend(c.shown_children().map(|g| (g.as_ref(), cxf * g.xf)));
            continue;
        }
        let sw = if c.stroke.is_none() { 0.0 } else { c.stroke.extent() * max_scale(cxf).unwrap_or(1.0) };
        let b = cxf.transform_rect_bbox(c.inner_bounds()).inflate(sw + 1.0, sw + 1.0);
        // Text ink may hang outside its frame, as it may in a text frame's own shadow.
        let margin = text_margin(c, b);
        let b = b.inflate(margin, margin);
        bounds = Some(bounds.map_or(b, |have| have.union(b)));
    }
    bounds.unwrap_or(Rect::ZERO)
}

/// The most pixels a coverage mask drawn offscreen ([`mask_offscreen`]) holds: 4096 × 4096.
const MAX_MASK_PIXELS: f64 = 4096.0 * 4096.0;

/// The offscreen image an object's coverage is drawn in to build an effect's mask: `reach` (device
/// pixels) widened by `spread`, within the window widened the same way, as [`offscreen`] finds it,
/// at a resolution low enough that the whole area fits within [`crate::MAX_SIDE`] a side and
/// [`MAX_MASK_PIXELS`] in all. `None` when none of it shows.
fn mask_offscreen(reach: Rect, spread: f64, width: u16, height: u16) -> Option<Offscreen> {
    let screen = Rect::new(0.0, 0.0, f64::from(width), f64::from(height)).inflate(spread, spread);
    mask_area(reach.inflate(spread, spread), screen, spread)
}

/// [`mask_offscreen`] for the area `area` (device pixels) within `window`, at a resolution that
/// keeps the blur's `spread` within [`MAX_BLUR_SPREAD`].
fn mask_area(area: Rect, window: Rect, spread: f64) -> Option<Offscreen> {
    let r = area.intersect(window);
    let (x0, y0) = (r.x0.floor(), r.y0.floor());
    let (w, h) = (r.x1.ceil() - x0, r.y1.ceil() - y0);
    if !(w >= 1.0 && h >= 1.0) {
        return None;
    }
    let scale = (spread / MAX_BLUR_SPREAD).max(1.0).max(w.max(h) / crate::MAX_SIDE as f64).max((w * h / MAX_MASK_PIXELS).sqrt());
    let side = |len: f64| (len / scale).ceil().clamp(1.0, crate::MAX_SIDE as f64);
    Some(Offscreen { x0, y0, scale, width: side(w) as u16, height: side(h) as u16 })
}

#[cfg(test)]
mod tests;
