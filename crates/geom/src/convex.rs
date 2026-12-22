//! Convex outlines cut by boxes: what is left of a placed image inside everything that clips it.

use crate::{Affine, Point, Rect};

/// The part of the outline `shape` inside the box `to` of the space `xf` maps from: both are convex,
/// so what is left is too.
pub fn cut(shape: &[Point], to: Rect, xf: Affine) -> Vec<Point> {
    if xf.determinant().abs() < 1e-12 {
        return Vec::new();
    }
    let into = xf.inverse();
    let mut left: Vec<Point> = shape.iter().map(|p| into * *p).collect();
    // How far inside each edge of the box a point is.
    let edges: [fn(Rect, Point) -> f64; 4] = [|r, p| p.x - r.x0, |r, p| r.x1 - p.x, |r, p| p.y - r.y0, |r, p| r.y1 - p.y];
    for inside in edges {
        let from = std::mem::take(&mut left);
        for (at, a) in from.iter().enumerate() {
            let b = from[(at + 1) % from.len()];
            let (in_a, in_b) = (inside(to, *a), inside(to, b));
            if in_a >= 0.0 {
                left.push(*a);
            }
            if (in_a >= 0.0) != (in_b >= 0.0) {
                left.push(a.lerp(b, in_a / (in_a - in_b)));
            }
        }
    }
    left.into_iter().map(|p| xf * p).collect()
}

/// The corners of `r`, in order.
pub fn outline(r: Rect) -> [Point; 4] {
    [Point::new(r.x0, r.y0), Point::new(r.x1, r.y0), Point::new(r.x1, r.y1), Point::new(r.x0, r.y1)]
}

/// Whether the outline `shape` encloses more than rounding leaves.
pub fn has_area(shape: &[Point]) -> bool {
    let twice: f64 = shape.iter().zip(shape.iter().cycle().skip(1)).map(|(a, b)| a.x * b.y - b.x * a.y).sum();
    twice.abs() > 1e-6
}
