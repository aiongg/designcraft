//! Noise: grain in the opacity of a shadow, a glow or a feather's fade. The grain is made of cells of a fixed
//! size on the page, each taking away a share of the opacity that depends only on the cell, so an effect has the
//! same grain at every zoom and in every export. It lies still on the object: moving the object moves its grain.

use std::sync::{Arc, OnceLock};

use designcraft_geom::{Affine, BezPath, Point, Rect, Shape, Vec2};
use vello_cpu::color::PremulRgba8;
use vello_cpu::peniko::{self, BlendMode, Compose, Mix};
use vello_cpu::{Pixmap, RenderContext};

use crate::Frame;

/// The side of a grain cell, in points.
const CELL: f64 = 0.5;
/// The cells along a side of the grain tile, which repeats.
const TILE: usize = 256;
/// The tile's coarser copies, each averaging 2 × 2 pixels of the one before: where a device pixel covers several
/// cells it shows their average instead of one of them.
const LEVELS: usize = 6;

/// The effect a grain is in. Each has cells of its own, so two effects of an object don't line up.
#[derive(Clone, Copy)]
pub(super) enum GrainKind {
    DropShadow,
    InnerShadow,
    OuterGlow,
    InnerGlow,
    BasicFeather,
    DirectionalFeather,
}

/// The grain of one effect of one object.
#[derive(Clone, Copy)]
pub(super) struct Grain {
    /// The most opacity a cell takes away (0–1).
    amount: f32,
    /// Where the cells start (spread space): the corner of the object's box.
    origin: Point,
    kind: GrainKind,
}

impl Grain {
    /// The grain for an effect's Noise (percent) on the object with shape `bp`, drawn through `xf`. None without noise.
    pub(super) fn new(noise: f64, kind: GrainKind, bp: &BezPath, xf: Affine) -> Option<Grain> {
        if noise.is_nan() || noise <= 0.0 {
            return None;
        }
        let corner = xf.transform_rect_bbox(bp.bounding_box()).origin();
        let origin = if corner.x.is_finite() && corner.y.is_finite() { corner } else { Point::ZERO };
        Some(Grain { amount: (noise / 100.0).min(1.0) as f32, origin, kind })
    }
}

/// Takes `grain` out of what the current layer holds within `area` (spread space). Every shadow and glow gets its
/// noise here, once it is blurred and before it blends with what is behind it.
pub(super) fn apply_noise(ctx: &mut RenderContext, f: &Frame, area: Rect, grain: Option<Grain>) {
    let Some(g) = grain else { return };
    push_out(ctx, g.amount);
    paint(ctx, f, area, g);
    ctx.pop_layer();
}

/// [`apply_noise`] for a layer that holds a feather's mask: the grain is in the fade only. Where the mask is opaque
/// the object stays whole. `mask` draws the mask again.
pub(super) fn apply_fade_noise(ctx: &mut RenderContext, f: &Frame, area: Rect, grain: Option<Grain>, mask: impl FnOnce(&mut RenderContext)) {
    let Some(g) = grain else { return };
    push_out(ctx, g.amount);
    paint(ctx, f, area, g);
    push_out(ctx, 1.0);
    mask(ctx);
    ctx.pop_layer();
    ctx.pop_layer();
}

/// A layer that clears what is below it by `amount` of its own coverage.
fn push_out(ctx: &mut RenderContext, amount: f32) {
    ctx.set_transform(Affine::IDENTITY);
    ctx.push_layer(None, Some(BlendMode::new(Mix::Normal, Compose::DestOut)), Some(amount), None, None);
}

/// Paints the cells over `area`, each with the coverage it takes away.
fn paint(ctx: &mut RenderContext, f: &Frame, area: Rect, g: Grain) {
    let window = Rect::new(0.0, 0.0, f64::from(ctx.width()), f64::from(ctx.height()));
    let r = f.view.transform_rect_bbox(area).intersect(window);
    if !(r.width() > 0.0 && r.height() > 0.0) {
        return;
    }
    // The first copy whose pixels are no smaller than the device's, give or take a rounding error.
    let level = (((f.px / CELL).log2() - 1e-3).ceil().max(0.0) as usize).min(LEVELS - 1);
    let side = CELL * (1usize << level) as f64;
    // A shift by whole pixels of the coarsest copy keeps every copy's pixels over the same cells.
    let step = CELL * (1usize << (LEVELS - 1)) as f64;
    let kind = g.kind as u8;
    let shift = Vec2::new(f64::from(kind), f64::from(kind * 3)) * step;
    let sampler = peniko::ImageSampler {
        x_extend: peniko::Extend::Repeat,
        y_extend: peniko::Extend::Repeat,
        quality: peniko::ImageQuality::Low,
        ..Default::default()
    };
    ctx.set_transform(Affine::IDENTITY);
    ctx.set_paint(vello_cpu::Image { image: vello_cpu::ImageSource::Pixmap(tiles()[level].clone()), sampler });
    ctx.set_paint_transform(f.view * Affine::translate(g.origin.to_vec2() - shift) * Affine::scale(side));
    ctx.fill_rect(&r);
    ctx.reset_paint_transform();
}

/// The grain tile and its coarser copies.
fn tiles() -> &'static [Arc<Pixmap>] {
    static TILES: OnceLock<Vec<Arc<Pixmap>>> = OnceLock::new();
    TILES.get_or_init(|| {
        let mut cells: Vec<u8> = (0..TILE * TILE).map(|i| hash((i % TILE) as u32, (i / TILE) as u32)).collect();
        let mut side = TILE;
        let mut out = Vec::with_capacity(LEVELS);
        for _ in 0..LEVELS {
            let data = cells.iter().map(|&a| PremulRgba8 { r: 0, g: 0, b: 0, a }).collect();
            out.push(Arc::new(Pixmap::from_parts(data, side as u16, side as u16)));
            let half = side / 2;
            let at = |x: usize, y: usize| u32::from(cells[y * side + x]);
            cells = (0..half * half)
                .map(|i| {
                    let (x, y) = (i % half * 2, i / half * 2);
                    ((at(x, y) + at(x + 1, y) + at(x, y + 1) + at(x + 1, y + 1) + 2) / 4) as u8
                })
                .collect();
            side = half;
        }
        out
    })
}

/// A fixed, even spread of 0 to 255 over the cells.
fn hash(x: u32, y: u32) -> u8 {
    let mut h = x.wrapping_mul(0x9E37_79B1) ^ y.wrapping_mul(0x85EB_CA77);
    h = (h ^ (h >> 15)).wrapping_mul(0x2C1B_3C6D);
    h = (h ^ (h >> 12)).wrapping_mul(0x297A_2D39);
    ((h ^ (h >> 15)) >> 24) as u8
}
