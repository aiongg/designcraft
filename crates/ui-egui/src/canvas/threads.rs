//! The lines between the threaded frames of a story: those of the selected text frames, and with
//! View › Extras › Show Text Threads those of every story.

use std::collections::{HashMap, HashSet};

use designcraft_doc::{ItemId, StoryId};
use designcraft_tools::thread::{PORT_SIZE_PX, port_on};

use super::frames::layer_color;
use super::{Affine, CanvasLayout, Color32, DesignApp, Document, Item, Point, Pos2, ScreenMode, Selection, Stroke, Xf, vec2};

/// Length and half width of the arrowhead at a line's in port, in screen points.
const ARROW: (f32, f32) = (7.0, 3.5);

/// A text frame that shows on the canvas: the centres of its ports there, and its layer's colour.
struct End {
    in_port: Point,
    out_port: Point,
    color: Color32,
}

pub(super) fn draw_threads(app: &DesignApp, painter: &egui::Painter, xf: &Xf, doc: &Document, layout: &CanvasLayout, sel: &Selection) {
    if app.ui.screen_mode != ScreenMode::Normal {
        return;
    }
    let selected: HashSet<StoryId> = sel.items.iter().filter_map(|id| doc.item(*id)?.text_frame()).map(|t| t.story).collect();
    let stories: Vec<(StoryId, &[ItemId])> = if app.ui.text_threads {
        doc.stories.iter().map(|(id, s)| (*id, s.frames.as_slice())).filter(|(_, frames)| frames.len() > 1).collect()
    } else {
        selected.iter().filter_map(|id| Some((*id, doc.story(*id)?.frames.as_slice()))).filter(|(_, frames)| frames.len() > 1).collect()
    };
    if stories.is_empty() {
        return;
    }
    let ends = shown_ends(doc, layout, xf.zoom, &stories.iter().flat_map(|(_, frames)| frames.iter().copied()).collect());
    for (story, frames) in stories {
        let width = if selected.contains(&story) { 1.5 } else { 1.0 };
        for pair in frames.windows(2) {
            // A frame that doesn't show has no line to it or from it.
            if let (Some(a), Some(b)) = (ends.get(&pair[0]), ends.get(&pair[1])) {
                thread_line(painter, xf.to_screen(a.out_port), xf.to_screen(b.in_port), Stroke::new(width, a.color));
            }
        }
    }
}

/// A line from the out port at `a` to the in port at `b`, with an arrowhead that ends at the port's
/// square.
fn thread_line(painter: &egui::Painter, a: Pos2, b: Pos2, stroke: Stroke) {
    painter.line_segment([a, b], stroke);
    let along = b - a;
    let (length, half) = ARROW;
    if !along.is_finite() || along.length() <= length + PORT_SIZE_PX as f32 {
        return;
    }
    let dir = along.normalized();
    let tip = b - dir * (PORT_SIZE_PX as f32 / 2.0);
    let (back, side) = (tip - dir * length, vec2(-dir.y, dir.x) * half);
    painter.add(egui::Shape::convex_polygon(vec![tip, back + side, back - side], stroke.color, Stroke::NONE));
}

/// The frames of `wanted` that show on the spreads the canvas lays out, found in one walk of them (a
/// search per frame made a long thread quadratic).
fn shown_ends(doc: &Document, layout: &CanvasLayout, zoom: f64, wanted: &HashSet<ItemId>) -> HashMap<ItemId, End> {
    let mut found = HashMap::new();
    for slot in &layout.slots {
        let Some(spread) = doc.spread(slot.spread) else { continue };
        let mut todo: Vec<(&Item, Affine)> =
            spread.items.iter().filter(|it| doc.layer(it.layer).is_none_or(|l| l.visible)).map(|it| (it.as_ref(), slot.xf)).collect();
        while let Some((it, parent)) = todo.pop() {
            if it.hidden {
                continue;
            }
            let m = parent * it.xf;
            if wanted.contains(&it.id) {
                let color = layer_color(doc, it);
                found.insert(it.id, End { in_port: port_on(it, m, false, zoom), out_port: port_on(it, m, true, zoom), color });
            }
            todo.extend(it.shown_children().map(|c| (c.as_ref(), m)));
        }
    }
    found
}
