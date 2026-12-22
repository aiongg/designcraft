//! The size rule of a relink: how each placement takes the natural size of the file its graphic
//! is relinked to. Relink, Relink to Folder, Relink to Files and Find Missing Links apply it in
//! the same edit as the relink; Update doesn't (it reads a new version of the same file).

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use designcraft_doc::assets::GraphicBox;
use designcraft_doc::{AssetId, Document, Fitting, Graphic};
use designcraft_geom::{Affine, Rect};
use serde_json::Value;

use crate::cmd::content_fit::Pictures;
use crate::{Result, Session};

/// Whether a relink fits the new graphic into the old one's box: the command's
/// `preserveDimensions`, else the preference (Preferences › File Handling › Relink Preserves
/// Image Dimensions).
pub(crate) fn preserve_param(s: &Session, p: &Value) -> bool {
    p.get("preserveDimensions").and_then(Value::as_bool).unwrap_or(s.prefs.relink_preserves_dimensions)
}

/// Applies the size rule ([`resize`]) to every placement of the assets of `natural`, each with
/// its asset's new natural size in points, in one walk of the document. Fails, changing nothing,
/// when a placement nests too deeply to be reached (`cmd` names the command in the error).
pub(crate) fn apply_size_rule(d: &mut Document, natural: &BTreeMap<AssetId, (f64, f64)>, preserve: bool, cmd: &str) -> Result<()> {
    let aids: BTreeSet<AssetId> = natural.keys().copied().collect();
    let pictures = Pictures::of(d);
    let reached = d.graphics_of_mut(&aids, &mut |g, frame| {
        if let Some(&n) = natural.get(&g.asset) {
            resize(g, frame, n, preserve, &pictures);
        }
    });
    if reached { Ok(()) } else { Err(super::too_deep(cmd)) }
}

/// The size rule for one placement `g`, whose transform maps into `frame`, relinked to a file of
/// natural size `natural` (points):
/// - a frame that fits its content (`auto_fit`) fits the new graphic again, whatever `preserve`;
/// - else with `preserve` the new graphic fits the old graphic's box, centred, without distortion,
///   keeping its rotation, skew and flip;
/// - else it keeps its transform: its scale, rotation and top-left corner; the frame crops it.
///
/// A size that isn't finite and positive (video and sound have none) leaves the placement as it
/// is, as does a result outside finite geometry. The frame, the crop amounts and the reference
/// point never change. A clipping path is scaled as the natural size is, so that it cuts out the
/// same part of the picture.
pub(crate) fn resize(g: &mut Graphic, frame: GraphicBox, natural: (f64, f64), preserve: bool, pictures: &Pictures) {
    let positive = |(w, h): (f64, f64)| w.is_finite() && h.is_finite() && w > 0.0 && h > 0.0;
    let (old, (nw, nh)) = (g.size, natural);
    if !positive(old) || !positive(natural) {
        return;
    }
    let fitted = match g.auto_fit {
        Fitting::None => None,
        _ => pictures.fitted(&Graphic { size: natural, ..g.clone() }, frame.for_natural(natural)),
    };
    let xf = fitted.unwrap_or_else(|| {
        if !preserve {
            return g.xf;
        }
        let (ow, oh) = old;
        let k = (ow / nw).min(oh / nh);
        g.xf * Affine::translate(((ow - nw * k) / 2.0, (oh - nh * k) / 2.0)) * Affine::scale(k)
    });
    let placed = xf.transform_rect_bbox(Rect::new(0.0, 0.0, nw, nh));
    let finite = xf.as_coeffs().iter().chain(&[placed.x0, placed.y0, placed.x1, placed.y1]).all(|c| c.is_finite());
    if finite {
        // The clipping path lies in the graphic's own space: it keeps covering the same part of the picture.
        if let Some(clip) = g.clip.as_mut().filter(|_| old != natural) {
            let clip = Arc::make_mut(clip);
            clip.path = clip.path.transformed(Affine::scale_non_uniform(nw / old.0, nh / old.1));
        }
        g.size = natural;
        g.xf = xf;
    }
}

#[cfg(test)]
mod tests {
    use designcraft_doc::{AssetId, ClippingKind, ClippingPath};
    use designcraft_geom::{PathData, Point, SubPath};

    use super::*;

    /// A clipping path cuts out the same part of the picture before and after, whether or not the box is kept, and stays
    /// as it is when the size does.
    #[test]
    fn a_clip_keeps_its_part_of_the_picture() {
        let part = |g: &Graphic| {
            let b = g.clip.as_ref().and_then(|clip| clip.path.bounds()).unwrap();
            [b.x0 / g.size.0, b.y0 / g.size.1, b.x1 / g.size.0, b.y1 / g.size.1].map(|v| (v * 1e6).round())
        };
        let corners = [(10.0, 5.0), (60.0, 5.0), (60.0, 45.0), (10.0, 45.0)].map(|(x, y)| Point::new(x, y));
        let path = PathData::single(SubPath::polyline(&corners, true));
        let mut before = crate::cmd::table::cell_graphic(AssetId(1), (100.0, 50.0), Affine::scale(2.0), Fitting::None);
        before.clip = Some(Arc::new(ClippingPath::new(ClippingKind::PhotoshopPath, path)));
        let frame = GraphicBox::Fixed(Rect::new(0.0, 0.0, 200.0, 100.0));
        let pictures = Pictures::of(&Document::new(&designcraft_doc::build::NewDocument::default()));
        for preserve in [false, true] {
            let mut g = before.clone();
            resize(&mut g, frame, (300.0, 400.0), preserve, &pictures);
            assert_eq!((part(&g), g.size), (part(&before), (300.0, 400.0)));
            let mut same = before.clone();
            resize(&mut same, frame, before.size, preserve, &pictures);
            assert_eq!(same.clip, before.clip);
        }
    }
}
