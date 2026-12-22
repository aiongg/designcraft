//! Where the pages area places its spreads: one to a row (Panel Options › Pages › Show Vertically), or side by side,
//! wrapping at the area's width.

use std::ops::Range;

use designcraft_doc::Document;
use egui::{Rect, pos2, vec2};

/// The strip over a spread's thumbnails, for its section markers.
pub(super) const HEAD_H: f32 = 8.0;
/// The strip under a spread's thumbnails, for its label.
pub(super) const LABEL_H: f32 = 22.0;
/// The room at each side of a spread that has others beside it.
const SIDE: f32 = 6.0;
/// The narrowest cell of a spread that has others beside it: room for a label such as "10–11".
const CELL_MIN: f32 = 44.0;

/// Where one spread lies, from the area's top left corner.
pub(super) struct Cell {
    /// The spread, and the absolute index of its first page.
    pub si: usize,
    pub first: usize,
    /// Its thumbnails with the strips over and under them.
    pub rect: Rect,
    /// Where a drop is this spread's: the cell, with what its row leaves free beside and under it.
    pub zone: Rect,
    /// The x of its spine, and the height of its tallest thumbnail.
    pub spine: f32,
    pub thumbs_h: f32,
    /// The middle of its label, and how wide the label may be: side by side, it keeps to its cell.
    pub label_x: f32,
    pub label_room: f32,
}

pub(super) struct Flow {
    pub cells: Vec<Cell>,
    pub height: f32,
}

/// Places the spreads `range` of `doc`, drawn at `scale`, in an area `width` wide. A spread's thumbnails take at least
/// `least_h`; rows are `gap` apart. With `vertical` each spread has a row of its own, centred on its spine.
pub(super) fn flow(doc: &Document, range: Range<usize>, (scale, least_h): (f32, f32), width: f32, gap: f32, vertical: bool) -> Flow {
    let mut cells: Vec<Cell> = Vec::new();
    let mut first = doc.first_page_of_spread(range.start);
    // The row being filled: its first cell, where the next one goes, and its height.
    let (mut lead, mut x, mut y, mut row_h) = (0, 0.0_f32, 0.0_f32, 0.0_f32);
    let end_row = |row: &mut [Cell], y: f32, row_h: f32| {
        for cell in &mut *row {
            cell.zone.max.y = y + row_h;
        }
        if let Some(last) = row.last_mut() {
            last.zone.max.x = last.zone.max.x.max(width);
        }
    };
    for (si, sp) in doc.spreads.iter().enumerate().take(range.end).skip(range.start) {
        let thumbs_h = sp.pages.iter().map(|pg| pg.height as f32 * scale).fold(0.0, f32::max).max(least_h);
        let bounds = sp.bounds();
        let shown_w = bounds.width() as f32 * scale;
        let w = if vertical { width } else { (shown_w + 2.0 * SIDE).max(CELL_MIN) };
        if si > range.start && (vertical || x + w > width) {
            end_row(&mut cells[lead..], y, row_h);
            (lead, x, y, row_h) = (cells.len(), 0.0, y + row_h + gap, 0.0);
        }
        if w > width {
            // Centred over the area, so both its sides show alike.
            x = (width - w) / 2.0;
        }
        let h = HEAD_H + thumbs_h + LABEL_H;
        let rect = Rect::from_min_size(pos2(x, y), vec2(w, h));
        let spine = if vertical { width / 2.0 } else { x + (w - shown_w) / 2.0 + (sp.spine_x() - bounds.x0) as f32 * scale };
        let (label_x, label_room) = if vertical { (spine, f32::INFINITY) } else { (rect.center().x, w - 4.0) };
        cells.push(Cell { si, first, rect, zone: rect, spine, thumbs_h, label_x, label_room });
        first += sp.pages.len();
        x += w;
        row_h = row_h.max(h);
    }
    end_row(&mut cells[lead..], y, row_h);
    Flow { cells, height: y + row_h }
}
