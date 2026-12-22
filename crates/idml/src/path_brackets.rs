//! The brackets of type on a path. IDML measures `StartBracket` and `EndBracket` forward from the
//! path's first anchor whether the type is flipped or not; [`PathType`] measures them the way the
//! text runs.

use designcraft_doc::{Document, Item, PathType};
use designcraft_geom::PathData;
use designcraft_geom::warp::PathWarp;

/// How far apart two measurements of one path's length may be: another app measures curves its own way.
const LENGTH_EPS: f64 = 0.01;

/// `craft_idml::value::num` rounds numbers to this.
const STEP: f64 = 1e-9;

fn steps(v: f64) -> f64 {
    (v / STEP).round()
}

/// `StartBracket` and `EndBracket` for the type `pt` on the path of `it`.
///
/// Two brackets at one place are type without room. The whole loop of a closed path is `0` to the
/// path's length where it starts at the first anchor, and otherwise ends one [`STEP`] before it
/// starts.
pub(crate) fn write(doc: &Document, it: &Item, pt: &PathType) -> (f64, f64) {
    let warp = doc.path_type_warp(it, pt);
    let len = warp.length();
    if !len.is_finite() || len <= 0.0 {
        return (0.0, 0.0);
    }
    let covered = warp.stretch(pt.start, pt.end);
    let forward = |s: f64| if pt.flip { (len - s).max(0.0) } else { s };
    let (start, end) = (forward(covered.start), forward(covered.end));
    if covered.whole_loop {
        let at = steps(start);
        return if at <= 0.0 || at >= steps(len) {
            (forward(0.0), forward(len))
        } else if pt.flip {
            (at * STEP, (at + 1.0) * STEP)
        } else {
            (at * STEP, (at - 1.0) * STEP)
        };
    }
    // Read back, flipped type on a closed path that starts at 0 and ends at 0 or the path's length is
    // the whole loop. The first anchor is the path's length too, so any other type starts there.
    if pt.flip && warp.is_closed() && steps(start) <= 0.0 {
        return (len, if steps(end) <= 0.0 { len } else { end });
    }
    (start, end)
}

/// The [`PathType`] distances of the brackets `start` and `end` on `path`.
pub(crate) fn read(start: Option<f64>, end: Option<f64>, flip: bool, path: &PathData) -> (f64, Option<f64>) {
    let warp = PathWarp::new(&path.to_bezpath(), false);
    let len = warp.length();
    let start = start.filter(|s| s.is_finite()).map(|s| s.max(0.0));
    let end = end.filter(|e| e.is_finite() && *e >= 0.0);
    if warp.is_closed() { read_closed(start, end, flip, len) } else { read_open(start, end, flip, len) }
}

fn read_open(start: Option<f64>, end: Option<f64>, flip: bool, len: f64) -> (f64, Option<f64>) {
    // At (or past) the path's length it is the path's end: no end bracket.
    let short_of_end = |e: &f64| *e < len - LENGTH_EPS;
    // Flipped type runs down the numbers, so its end is the lower one. The other way round the
    // file is an old export of this app, which wrote its own distances.
    let own = matches!((start, end), (Some(s), Some(e)) if s < e);
    if !flip || own || !(len.is_finite() && len > 0.0) {
        return (start.unwrap_or(0.0), end.filter(short_of_end));
    }
    let run = |s: f64| (len - s).max(0.0);
    (start.map_or(0.0, run), end.map(run).filter(short_of_end))
}

fn read_closed(start: Option<f64>, end: Option<f64>, flip: bool, len: f64) -> (f64, Option<f64>) {
    let run = |s: f64| if flip { (len - s).max(0.0) } else { s.min(len) };
    let (from, to) = (start.map_or(0.0, run), end.map_or(len, run));
    // The first anchor is both ends of the path. Flipped type that starts there goes round from 0.
    let from_first = start.is_some_and(|s| s <= 0.0);
    let from = if flip && from_first { 0.0 } else { from };
    let to_the_end = from <= 0.0 && to >= len - LENGTH_EPS;
    let flipped_loop = flip && from_first && to <= LENGTH_EPS;
    let whole_loop = to_the_end || flipped_loop || (to < from && from - to <= 2.0 * STEP);
    (from, (!whole_loop).then_some(to))
}

#[cfg(test)]
mod tests {
    use designcraft_geom::{Point, Rect, shapes};

    use super::*;

    /// Flipped type on an open path runs down the numbers; one that would run up them comes from this
    /// app's older exports, which wrote distances along the text, and keeps them.
    #[test]
    fn flipped_type_from_older_exports_keeps_its_distances() {
        let line = shapes::line(Point::ZERO, Point::new(400.0, 0.0));
        assert_eq!(read(Some(350.0), Some(200.0), true, &line), (50.0, Some(200.0)));
        assert_eq!(read(Some(50.0), Some(200.0), true, &line), (50.0, Some(200.0)));
        assert_eq!(read(Some(0.0), Some(400.0), true, &line), (0.0, None));
    }

    /// Type all the way round stays that when the file's length of the path is a little off ours.
    #[test]
    fn a_whole_loop_is_one_in_spite_of_another_measured_length() {
        let circle = shapes::ellipse(Rect::new(0.0, 0.0, 84.0, 84.0));
        let length = PathWarp::new(&circle.to_bezpath(), false).length();
        for flip in [false, true] {
            for off in [-0.004, 0.004] {
                assert_eq!(read(Some(0.0), Some(length + off), flip, &circle), (0.0, None), "flip {flip}, {off}");
            }
        }
    }
}
