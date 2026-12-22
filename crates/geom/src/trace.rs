//! Outline tracing for clipping paths: the boundary of the "inside" pixels of a mask, as closed
//! polygons in pixel coordinates, simplified.

use crate::Point;

/// The steps an outline takes from a grid point, in clockwise order (y down): right, down, left, up.
const STEPS: [(isize, isize); 4] = [(1, 0), (0, 1), (-1, 0), (0, -1)];

/// The borders of a mask between its inside and outside cells, each a step from one grid point to
/// the next with the inside on the right: for each grid point (row by row, one more than there are
/// cells each way), a bit for each of [`STEPS`] a border leaves it by. A point where four borders
/// meet has two.
struct Borders {
    points: Vec<u8>,
    columns: usize,
}

impl Borders {
    fn of(mask: &[bool], w: usize, h: usize) -> Self {
        let columns = w.saturating_add(1);
        let mut borders = Self { points: vec![0; columns.saturating_mul(h.saturating_add(1))], columns };
        let inside = |x: Option<usize>, y: Option<usize>| match (x, y) {
            (Some(x), Some(y)) => x < w && y < h && mask.get(y * w + x).copied().unwrap_or(false),
            _ => false,
        };
        for y in 0..h {
            for x in 0..w {
                if !inside(Some(x), Some(y)) {
                    continue;
                }
                let around = [
                    (x, y, 0, inside(Some(x), y.checked_sub(1))),
                    (x + 1, y, 1, inside(Some(x + 1), Some(y))),
                    (x + 1, y + 1, 2, inside(Some(x), Some(y + 1))),
                    (x, y + 1, 3, inside(x.checked_sub(1), Some(y))),
                ];
                for (px, py, step, _) in around.into_iter().filter(|(.., same)| !same) {
                    if let Some(point) = borders.points.get_mut(py * columns + px) {
                        *point |= 1 << step;
                    }
                }
            }
        }
        borders
    }

    /// Takes a border that leaves the point (`x`, `y`), for one that came to it by `from`: the one
    /// turning right first, which stays with the same cell where two cells touch at a corner.
    fn take(&mut self, (x, y): (usize, usize), from: usize) -> Option<usize> {
        let point = self.points.get_mut(y * self.columns + x)?;
        let step = [1, 0, 3, 2].map(|turn| (from + turn) % 4).into_iter().find(|step| *point & (1 << step) != 0)?;
        *point &= !(1 << step);
        Some(step)
    }

    /// The closed outline that leaves `start` by `step`, a point at each of its corners.
    fn ring(&mut self, start: (usize, usize), step: usize) -> Vec<Point> {
        let at = |(x, y): (usize, usize)| Point::new(x as f64, y as f64);
        let (mut ring, mut here, mut step) = (vec![at(start)], start, step);
        loop {
            let (dx, dy) = STEPS.get(step).copied().unwrap_or_default();
            here = (here.0.saturating_add_signed(dx), here.1.saturating_add_signed(dy));
            if here == start {
                return ring;
            }
            let Some(next) = self.take(here, step) else { return ring };
            if next != step {
                ring.push(at(here));
            }
            step = next;
        }
    }
}

/// Closed outlines around the `true` cells of a `w`×`h` mask (row-major), simplified to within
/// `tol` pixels; outlines enclosing less than `min_area` pixels are dropped. Holes come out
/// with the opposite winding.
pub fn trace(mask: &[bool], w: usize, h: usize, tol: f64, min_area: f64) -> Vec<Vec<Point>> {
    let mut borders = Borders::of(mask, w, h);
    let mut out = Vec::new();
    for x in 0..=w {
        for y in 0..=h {
            while let Some(step) = borders.take((x, y), 0) {
                let ring = borders.ring((x, y), step);
                if area(&ring).abs() >= min_area {
                    out.push(simplify_closed(&ring, tol));
                }
            }
        }
    }
    out
}

/// Turns the cells of a `w`×`h` mask that its `true` cells enclose `true`, so that [`trace`] finds
/// their outer outlines only. An outside cell that reaches the mask's edge over outside cells, also
/// ones it touches at a corner, isn't enclosed.
pub fn fill_holes(mask: &mut [bool], w: usize, h: usize) {
    let mut outer = vec![false; mask.len()];
    let mut waiting: Vec<(usize, usize)> = Vec::new();
    // A cell waits once: it is marked as it is found.
    let mut find = |waiting: &mut Vec<(usize, usize)>, x: usize, y: usize| {
        let i = y * w + x;
        if x < w
            && y < h
            && mask.get(i) == Some(&false)
            && let Some(seen) = outer.get_mut(i).filter(|seen| !**seen)
        {
            *seen = true;
            waiting.push((x, y));
        }
    };
    for x in 0..w {
        find(&mut waiting, x, 0);
        find(&mut waiting, x, h.saturating_sub(1));
    }
    for y in 0..h {
        find(&mut waiting, 0, y);
        find(&mut waiting, w.saturating_sub(1), y);
    }
    while let Some((x, y)) = waiting.pop() {
        for ny in y.saturating_sub(1)..=y + 1 {
            for nx in x.saturating_sub(1)..=x + 1 {
                find(&mut waiting, nx, ny);
            }
        }
    }
    for (cell, outer) in mask.iter_mut().zip(outer) {
        *cell = !outer;
    }
}

fn area(p: &[Point]) -> f64 {
    let n = p.len();
    (0..n).map(|i| p[i].x * p[(i + 1) % n].y - p[(i + 1) % n].x * p[i].y).sum::<f64>() / 2.0
}

/// Ramer–Douglas–Peucker on a closed ring (split at its two farthest-apart points).
fn simplify_closed(p: &[Point], tol: f64) -> Vec<Point> {
    if p.len() < 4 {
        return p.to_vec();
    }
    let far = (1..p.len()).max_by(|a, b| (p[*a] - p[0]).hypot().total_cmp(&(p[*b] - p[0]).hypot())).unwrap_or(p.len() / 2);
    let mut a = rdp(&p[..=far], tol);
    let mut back: Vec<Point> = p[far..].to_vec();
    back.push(p[0]);
    let b = rdp(&back, tol);
    a.pop();
    a.extend(b);
    a.pop();
    a
}

/// Ramer–Douglas–Peucker on `p`, keeping its ends. Spans wait on a stack of their own rather
/// than in nested calls: an outline of many points can split one point at a time, deeper than
/// the call stack goes. A tolerance that isn't a number or is below zero counts as zero (each
/// split must take a point strictly inside its span, or the span would never get shorter).
fn rdp(p: &[Point], tol: f64) -> Vec<Point> {
    let (Some(_), Some(last)) = (p.first(), p.len().checked_sub(1)) else { return Vec::new() };
    let tol = if tol >= 0.0 { tol } else { 0.0 };
    let mut keep = vec![false; p.len()];
    keep[0] = true;
    keep[last] = true;
    let mut spans = vec![(0, last)];
    while let Some((s, e)) = spans.pop() {
        if e < s + 2 {
            continue;
        }
        let (a, b) = (p[s], p[e]);
        let d = b - a;
        let len = d.hypot();
        let (mut best, mut idx) = (0.0, s);
        for (i, q) in p.iter().enumerate().take(e).skip(s + 1) {
            let dist = if len < 1e-12 { (*q - a).hypot() } else { ((*q - a).cross(d) / len).abs() };
            if dist > best {
                (best, idx) = (dist, i);
            }
        }
        if best > tol && idx > s {
            keep[idx] = true;
            spans.push((idx, e));
            spans.push((s, idx));
        }
    }
    p.iter().zip(keep).filter_map(|(q, k)| k.then_some(*q)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A tolerance below zero or NaN ends (each split shrinks its span), and a 200,000-point
    /// path simplifies to completion.
    #[test]
    fn simplification_ends_for_any_tolerance_and_depth() {
        let line: Vec<Point> = (0..10).map(|i| Point::new(f64::from(i), 0.0)).collect();
        for tol in [-1.0, f64::NAN, 0.0] {
            assert_eq!(rdp(&line, tol).len(), 2, "{tol}");
        }
        // A long convex curve simplifies to completion.
        let n = 200_000;
        let curve: Vec<Point> = (0..n).map(|i| Point::new(f64::from(i), (f64::from(i) * 1e-3).powi(3))).collect();
        assert!(rdp(&curve, 1e-12).len() > 2);
        // A zigzag of growing amplitude: every split takes the point next to the span's end.
        let zigzag: Vec<Point> = (0..10_000)
            .map(|i| {
                let x = f64::from(i);
                Point::new(x, if i % 2 == 0 { x } else { -x })
            })
            .collect();
        assert_eq!(rdp(&zigzag, 0.0).len(), zigzag.len());
        assert!(rdp(&[], 1.0).is_empty());
        assert_eq!(rdp(&line[..1], 1.0).len(), 1);
    }

    #[test]
    fn traces_a_disc_and_its_hole() {
        let (w, h) = (40, 40);
        let mask: Vec<bool> = (0..w * h)
            .map(|i| {
                let (x, y) = ((i % w) as f64 + 0.5 - 20.0, (i / w) as f64 + 0.5 - 20.0);
                let r = (x * x + y * y).sqrt();
                r < 15.0 && r > 6.0
            })
            .collect();
        let rings = trace(&mask, w, h, 0.75, 4.0);
        assert_eq!(rings.len(), 2, "outer edge and hole");
        let areas: Vec<f64> = rings.iter().map(|r| area(r)).collect();
        assert!(areas.iter().any(|a| *a > 600.0) && areas.iter().any(|a| *a < -80.0), "{areas:?}");
        assert!(rings.iter().all(|r| r.len() < 60), "simplified");
        assert!(trace(&[false; 16], 4, 4, 1.0, 1.0).is_empty());
    }

    /// Cells that touch at a corner get an outline each, and no outline crosses or repeats a
    /// point; filling holes keeps the notch that opens at a corner and drops what lies in a hole.
    #[test]
    fn corners_part_outlines_and_enclosed_cells_fill() {
        let mask = |rows: &[&str]| rows.iter().flat_map(|r| r.bytes().map(|b| b == b'#')).collect::<Vec<bool>>();
        let rings = trace(&mask(&["#.", ".#"]), 2, 2, 0.0, 0.5);
        assert_eq!(rings.iter().map(|r| area(r)).collect::<Vec<_>>(), [1.0, 1.0]);
        // A ring round an island, and a corner that lets the outside in.
        let mut holed = mask(&["#####.", "#...#.", "#.#.#.", "#...#.", "#####.", "......"]);
        let areas = |m: &[bool]| trace(m, 6, 6, 0.0, 0.5).iter().map(|r| area(r)).collect::<Vec<_>>();
        let mut found = areas(&holed);
        found.sort_by(f64::total_cmp);
        assert_eq!(found, [-9.0, 1.0, 25.0], "the ring, its hole and the island");
        fill_holes(&mut holed, 6, 6);
        assert_eq!(areas(&holed), [25.0]);
        let mut open = mask(&["###.", "#.#.", "##..", "...."]);
        let before = open.clone();
        fill_holes(&mut open, 4, 4);
        assert_eq!(open, before, "the gap at the corner leaves it open");
    }
}
