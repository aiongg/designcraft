//! Turning the brackets of type on a path round and sliding them, over generated paths.

use kurbo::{BezPath, Point};

use super::PathWarp;

/// Numbers from a fixed seed (xorshift).
struct Numbers(u64);

impl Numbers {
    fn below(&mut self, n: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % n
    }
    fn up_to(&mut self, max: f64) -> f64 {
        self.below(1_000_001) as f64 / 1e6 * max
    }
    fn point(&mut self) -> Point {
        Point::new(self.up_to(300.0), self.up_to(200.0))
    }
    /// Lines and curves over two to six anchors.
    fn path(&mut self, closed: bool) -> BezPath {
        let mut path = BezPath::new();
        path.move_to(self.point());
        for _ in 0..1 + self.below(5) {
            if self.below(2) == 0 {
                path.line_to(self.point());
            } else {
                path.curve_to(self.point(), self.point(), self.point());
            }
        }
        if closed {
            path.close_path();
        }
        path
    }
    /// Brackets on `path`: none, both ends, two places on it, or one place twice. The end comes before
    /// the start only where type runs over the first anchor.
    fn brackets(&mut self, path: &PathWarp) -> (f64, Option<f64>) {
        let length = path.length();
        let (a, b) = (self.up_to(length), self.up_to(length));
        match self.below(6) {
            0 => (0.0, None),
            1 => (a, None),
            2 => (a, Some(a)),
            3 => (0.0, Some(length)),
            _ if path.is_closed() => (a, Some(b)),
            _ => (a.min(b), Some(a.max(b))),
        }
    }
}

/// An end bracket within a hundredth of a point of the end of an open path moves there; curves are
/// measured to a thousandth.
const NEAR: f64 = 0.03;

/// Points over the stretch between the brackets, in reading order.
fn stretch(path: &PathWarp, start: f64, end: Option<f64>) -> Vec<Point> {
    let s = path.stretch(start, end);
    (0..=8).map(|k| path.at(s.start + s.length * f64::from(k) / 8.0).unwrap().0).collect()
}

fn same(a: &[Point], b: &[Point]) -> bool {
    a.iter().zip(b).all(|(a, b)| a.distance(*b) < NEAR)
}

/// Turned round, type covers the same stretch of the path from its other end; turned back it is where
/// it was. Slid, the stretch keeps its length: it goes round a closed path, and stops at the end of an
/// open one, where type from end to end doesn't move at all.
#[test]
fn flips_keep_the_stretch_and_slides_its_length() {
    let mut numbers = Numbers(0x5DEE_CE66_D1CE_4E5B);
    for case in 0..600 {
        let (closed, wraps, flip) = (numbers.below(2) == 0, numbers.below(4) > 0, numbers.below(2) == 0);
        let bp = numbers.path(closed);
        let (path, turned) = (PathWarp::new(&bp, flip).wrapping(wraps), PathWarp::new(&bp, !flip).wrapping(wraps));
        let length = path.length();
        let (start, end) = numbers.brackets(&path);
        let what = format!("case {case}: closed {closed}, wraps {wraps}, flip {flip}, {start} to {end:?} of {length}");
        let (before, covered) = (path.span(start, end), stretch(&path, start, end));

        let (from, to) = path.mirrored(start, end);
        assert!((0.0..=length).contains(&from) && to.is_none_or(|to| (0.0..=length).contains(&to)), "{what}: {from} to {to:?}");
        assert!((turned.span(from, to) - before).abs() < NEAR, "{what}: {from} to {to:?}");
        let mut back = stretch(&turned, from, to);
        back.reverse();
        assert!(same(&covered, &back), "{what}: {from} to {to:?}");
        let (again, end_again) = turned.mirrored(from, to);
        assert!((path.span(again, end_again) - before).abs() < NEAR, "{what}: {again} to {end_again:?}");
        assert!(same(&covered, &stretch(&path, again, end_again)), "{what}: {again} to {end_again:?}");

        let by = numbers.up_to(4.0 * length) - 2.0 * length;
        let (from, to) = path.slid(start, end, by);
        assert!((path.span(from, to) - before).abs() < NEAR, "{what}, by {by}: {from} to {to:?}");
        let gone = if path.is_closed() {
            by
        } else if before >= length - 0.01 {
            assert_eq!((from, to), (start, end), "{what}, by {by}");
            0.0
        } else {
            by.min(length - start - before).max(-start)
        };
        let moved: Vec<Point> = (0..=8).map(|k| path.at(start + gone + before * f64::from(k) / 8.0).unwrap().0).collect();
        assert!(same(&moved, &stretch(&path, from, to)), "{what}, by {by}: {from} to {to:?}");
    }
}
