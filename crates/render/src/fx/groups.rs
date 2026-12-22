//! What a group's objects paint together, and the effects drawn inside it.

use std::sync::Arc;

use designcraft_geom::{Affine, Rect, Vec2};
use vello_cpu::peniko;
use vello_cpu::{Pixmap, RenderContext};

use super::{Cast, Caster, bound, mask_area, moved_frame};
use crate::{Frame, Renderer};

/// The coverage of what a group's objects paint together, drawn once ([`Renderer::group_silhouette`]).
pub(super) struct Silhouette {
    /// The objects as they show; only the alpha counts.
    image: Arc<Pixmap>,
    /// From the image's pixels to the spread.
    to_spread: Affine,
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
}

impl Renderer {
    /// The silhouette of the group `who`: the union of what its shown objects paint at any depth
    /// (fill, stroke, text, images), each at its opacity and faded by its feathers, without the
    /// objects' own shadows, glows and inner effects and without the group's own opacity.
    ///
    /// `ctx` is what the group is drawn on in `f`, and `reach` the spread-space box of what its
    /// objects paint ([`super::group_reach`]). The image takes in what lies within `spread`
    /// (spread space) of `ctx`'s edges: as far as the effect made from it carries a change. It is
    /// at `ctx`'s resolution, lower only when it would be more than [`crate::MAX_SIDE`] a side or
    /// [`super::MAX_MASK_PIXELS`] in all. `None` when the objects paint nothing there.
    pub(super) fn group_silhouette(&mut self, ctx: &RenderContext, f: &Frame, who: Caster, reach: Rect, spread: f64) -> Option<Silhouette> {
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
        let image = self.draw_offscreen(&wide, &o, None, |me, c, fr| me.draw_silhouette(c, fr, who, Cast::default()));
        if image.data().iter().all(|p| p.a == 0) {
            return None;
        }
        let to_spread = f.view.inverse() * Affine::translate((o.x0, o.y0)) * Affine::scale(o.scale);
        Some(Silhouette { image: Arc::new(image), to_spread })
    }
}
