//! Visible Guides and Grids ([`PdfOptions::layout_guides`](crate::PdfOptions)): hairlines over a page's artwork.

use super::common::{device, rects_overlap, to_path};
use super::{Artifact, ArtifactType, BezPath, Color, ContentTag, Exporter, HashMap, Rect, Sheet, Stroke, Surface, krilla};
use crate::LayoutGuideLine;

/// The width of a guide, in points.
const HAIRLINE: f64 = 0.25;

/// The lines of each spread, in their order; those with a coordinate that isn't a number are left
/// out.
pub(super) fn by_spread(lines: &[LayoutGuideLine]) -> HashMap<usize, Vec<LayoutGuideLine>> {
    let mut out: HashMap<usize, Vec<LayoutGuideLine>> = HashMap::new();
    for line in lines.iter().filter(|l| [l.from.x, l.from.y, l.to.x, l.to.y].iter().all(|v| v.is_finite())) {
        out.entry(line.spread).or_default().push(*line);
    }
    out
}

impl Exporter<'_> {
    /// Draw those of `lines` (guides of `sh`'s spread) that cross the sheet's bleed box, as an
    /// artifact in a tagged PDF.
    pub(super) fn layout_guides(&mut self, s: &mut Surface, sh: &Sheet, lines: &[LayoutGuideLine]) {
        let reach = sh.bleed.inflate(HAIRLINE / 2.0, HAIRLINE / 2.0);
        let shown: Vec<&LayoutGuideLine> = lines.iter().filter(|l| rects_overlap(Rect::from_points(l.from, l.to), reach)).collect();
        if shown.is_empty() {
            return;
        }
        if self.opts.tagged {
            s.start_tagged(ContentTag::Artifact(Artifact::new(ArtifactType::Page, None)));
        }
        s.set_fill(None);
        for run in shown.chunk_by(|a, b| a.rgb == b.rgb) {
            let mut bp = BezPath::new();
            for line in run {
                bp.move_to(line.from);
                bp.line_to(line.to);
            }
            let Some((path, first)) = to_path(&bp).zip(run.first()) else { continue };
            s.set_stroke(Some(Stroke { paint: self.guide_color(first.rgb).into(), width: HAIRLINE as f32, ..Default::default() }));
            s.draw_path(&path);
        }
        s.set_stroke(None);
        if self.opts.tagged {
            s.end_tagged();
        }
    }

    /// A screen colour as this export writes RGB process colours, PDF/X-1a's own conversion
    /// ([`Exporter::x1a_process`]) included.
    fn guide_color(&self, rgb: [u8; 3]) -> krilla::color::Color {
        let color = match self.x1a_process.as_ref().and_then(|conversion| conversion.cmyk(rgb)) {
            Some([c, m, y, k]) => Color::cmyk(c, m, y, k),
            None => {
                let [r, g, b] = rgb.map(|v| f32::from(v) / 255.0);
                Color::Rgb { r, g, b }
            }
        };
        device(&color, self.color_out())
    }
}
