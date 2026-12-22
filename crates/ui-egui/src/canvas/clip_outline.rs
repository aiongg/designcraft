//! The clipping path of a selected placed graphic on the canvas, in the inverse of its layer's colour so that it stands
//! out from the frame's own outline.

use designcraft_geom::PathData;

use super::frames::outline_screen;
use super::{Affine, Color32, Item, Selection, Stroke, Xf};

/// The clipping path of the graphic `it` shows, while graphics are what `sel` selects, and the transform from its space to
/// the canvas (`m` is that of `it`).
pub(super) fn clip_of<'a>(sel: &Selection, it: &'a Item, m: Affine) -> Option<(&'a PathData, Affine)> {
    let g = it.graphic().filter(|_| sel.content)?;
    let clip = g.clip.as_ref().filter(|clip| !clip.path.is_empty())?;
    Some((&clip.path, m * g.xf))
}

pub(super) fn inverse(c: Color32) -> Color32 {
    Color32::from_rgb(255 - c.r(), 255 - c.g(), 255 - c.b())
}

/// Draws the clipping path [`clip_of`] gives for `it`, whose layer has the colour `layer`.
pub(super) fn draw_outline(painter: &egui::Painter, xf: &Xf, sel: &Selection, it: &Item, m: Affine, layer: Color32) {
    let Some((path, m)) = clip_of(sel, it, m) else { return };
    for line in outline_screen(path, xf, m) {
        painter.add(egui::Shape::line(line, Stroke::new(1.0, inverse(layer))));
    }
}
