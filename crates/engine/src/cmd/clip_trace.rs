//! The outline of a clipping path: traced around the part of a picture's channel above a threshold, and moved in or out
//! by Inset Frame.

use craft_pathops::{Join, PathOpsError, try_offset_path};
use designcraft_doc::{ClippingPath, MAX_CLIP_ANCHORS};
use designcraft_geom::trace::{fill_holes, trace};
use designcraft_geom::{Affine, PathData, Point, Rect, SubPath};
use designcraft_images::AlphaPlane;

/// The most cells the grid an outline is traced on has along a side, with Use High-Resolution Image.
const FINE_GRID: f64 = 1600.0;
/// The same without it.
const COARSE_GRID: f64 = 400.0;
/// The smallest area that is traced, in cells.
const MIN_CELLS: f64 = 4.0;
/// The part of the picture's area below which an outline encloses nothing: clipping to a point or a line would hide the
/// whole picture.
const MIN_AREA: f64 = 1e-9;
/// Tolerances below this many pixels act as this one.
const MIN_TOLERANCE: f64 = 0.1;
/// How often the tolerance of an outline with too many points is doubled. By then a tenth of a pixel spans any picture.
const DOUBLINGS: usize = 24;
/// The size a picture is brought to for its outline to be moved: the offset works to a fixed precision.
const OFFSET_SIDE: f64 = 1000.0;
/// How far a corner may run out, in distances moved, before it is cut off.
const MITER_LIMIT: f64 = 4.0;

/// Where a picture that gets a clipping path lies in its frame.
#[derive(Clone, Copy, Debug)]
pub(super) struct Placing {
    /// The graphic's natural size: finite and positive.
    pub size: (f64, f64),
    /// What a length of the graphic's space measures in the frame.
    pub scale: f64,
    /// The part of the graphic the frame shows, in the graphic's space.
    pub shown: Option<Rect>,
}

impl Placing {
    /// A graphic of natural `size` at that size, all of it shown.
    pub fn natural(size: (f64, f64)) -> Self {
        Self { size, scale: 1.0, shown: Some(Rect::new(0.0, 0.0, size.0, size.1)) }
    }

    /// Whether `sub` encloses an area worth clipping to.
    pub fn encloses(&self, sub: &SubPath) -> bool {
        sub.area().abs() > MIN_AREA * self.size.0 * self.size.1
    }
}

/// The grid an outline is traced on: whether each of its cells is inside, read from one pixel of the picture.
struct Grid {
    cells: Vec<bool>,
    columns: usize,
    rows: usize,
    /// The part of the picture it covers, in pixels: its corner and its size.
    at: (usize, usize),
    part: (usize, usize),
    /// How many pixels a cell spans.
    step: f64,
}

/// The part of `plane` that is traced, in whole pixels: its corner and its size. `None` when the frame shows none of it.
fn part(plane: &AlphaPlane, placing: &Placing, clip: &ClippingPath) -> Option<((usize, usize), (usize, usize))> {
    let (width, height) = (plane.width as usize, plane.height as usize);
    if !clip.restrict_to_frame {
        return Some(((0, 0), (width, height)));
    }
    let shown = placing.shown?;
    let along = |from: f64, to: f64, size: f64, pixels: usize| {
        let at = |v: f64| (v / size * pixels as f64).clamp(0.0, pixels as f64);
        // A pixel the frame's edge runs through shows.
        let (first, end) = ((at(from) + 1e-6).floor() as usize, (at(to) - 1e-6).ceil() as usize);
        (end > first).then(|| (first, end - first))
    };
    let (x, w) = along(shown.x0, shown.x1, placing.size.0, width)?;
    let (y, h) = along(shown.y0, shown.y1, placing.size.1, height)?;
    Some(((x, y), (w, h)))
}

impl Grid {
    fn new(plane: &AlphaPlane, (at, part): ((usize, usize), (usize, usize)), clip: &ClippingPath) -> Self {
        let finest = if clip.use_high_resolution { FINE_GRID } else { COARSE_GRID };
        let step = (part.0.max(part.1) as f64 / finest).max(1.0);
        let (columns, rows) = ((part.0 as f64 / step).ceil() as usize, (part.1 as f64 / step).ceil() as usize);
        let pixel = |cell: usize, side: usize| ((cell as f64 * step) as usize).min(side.saturating_sub(1));
        let inside = |i: usize| {
            let (x, y) = (at.0 + pixel(i % columns, part.0), at.1 + pixel(i / columns, part.1));
            plane.data.get(y * plane.width as usize + x).is_some_and(|level| f64::from(*level) > clip.threshold)
        };
        Self { cells: (0..columns * rows).map(inside).collect(), columns, rows, at, part, step }
    }

    /// The outlines around its inside cells, in the space of a graphic placed as `placing` says whose picture is `plane`,
    /// simplified to within `tolerance` pixels.
    fn outline(&self, plane: &AlphaPlane, placing: &Placing, tolerance: f64) -> PathData {
        let along = |cell: f64, cells: usize, at: usize, part: usize, pixels: u32, size: f64| {
            (at as f64 + cell / cells as f64 * part as f64) / f64::from(pixels) * size
        };
        let graphic = |q: Point| {
            Point::new(
                along(q.x, self.columns, self.at.0, self.part.0, plane.width, placing.size.0),
                along(q.y, self.rows, self.at.1, self.part.1, plane.height, placing.size.1),
            )
        };
        let rings = trace(&self.cells, self.columns, self.rows, tolerance / self.step, MIN_CELLS);
        let subpaths = rings.into_iter().map(|ring| SubPath::polyline(&ring.into_iter().map(graphic).collect::<Vec<Point>>(), true));
        PathData::new(subpaths.filter(|sub| placing.encloses(sub)).collect())
    }
}

/// The outline around the pixels of `plane` above the threshold of `clip`, by its options, and a warning when the tolerance
/// had to be raised. Holes run the other way round than what they are in, so that a non-zero fill leaves them out;
/// without Include Inside Edges they are filled, and what lies in them goes with them. The error says in English why there
/// is none.
pub(super) fn outline(plane: &AlphaPlane, placing: &Placing, clip: &ClippingPath) -> Result<(PathData, Option<String>), String> {
    let part = part(plane, placing, clip).ok_or("The frame shows no part of the picture")?;
    let mut grid = Grid::new(plane, part, clip);
    if !clip.include_inside_edges {
        fill_holes(&mut grid.cells, grid.columns, grid.rows);
    }
    let first = clip.tolerance.max(MIN_TOLERANCE);
    let mut tolerance = first;
    for _ in 0..DOUBLINGS {
        let path = grid.outline(plane, placing, tolerance);
        if path.is_empty() {
            break;
        }
        if path.anchor_count() <= MAX_CLIP_ANCHORS {
            let raised = tolerance > first;
            // The corners of a trace are pixels: kept sharp, the inner ones would each eat further into the shape than the
            // inset, and the outer ones stand out further.
            let path = offset(path, placing, clip.inset, Join::Round)?;
            return Ok((path, raised.then(|| format!("Tolerance raised to {tolerance} to keep the path under {MAX_CLIP_ANCHORS} anchors"))));
        }
        tolerance *= 2.0;
    }
    Err("Nothing to trace: the picture is empty at this threshold".into())
}

/// The region `path` encloses (filled non-zero) made smaller by `inset` points of the frame, or larger by a negative one.
/// Its holes grow as the region shrinks, parts that meet become one, and a path that crosses itself comes back as the
/// outline of what it covers. Its corners, which were drawn, stay sharp. The error says that nothing is left.
pub(super) fn inset(path: PathData, placing: &Placing, inset: f64) -> Result<PathData, String> {
    offset(path, placing, inset, Join::Miter)
}

/// [`inset`], with `join` where the moved edges of a corner part.
fn offset(path: PathData, placing: &Placing, inset: f64, join: Join) -> Result<PathData, String> {
    if inset == 0.0 {
        return Ok(path);
    }
    let up = OFFSET_SIDE / placing.size.0.max(placing.size.1);
    let by = inset / placing.scale * up;
    if !(by.is_finite() && up.is_finite() && up > 0.0) {
        return Err("The picture is too small in its frame to inset its clipping path".into());
    }
    let source = craft_geom::PathData::from_bezpath(&path.transformed(Affine::scale(up)).to_bezpath());
    let moved = try_offset_path(&source, -by, join, MITER_LIMIT).map_err(|e| match e {
        PathOpsError::TooComplex => "The clipping path has too many points to inset; raise the tolerance".to_string(),
        e => format!("The clipping path can't be inset: {e}"),
    })?;
    let mut moved = PathData::from_bezpath(&moved.to_bezpath()).transformed(Affine::scale(1.0 / up));
    moved.subpaths.retain(|sub| placing.encloses(sub));
    if moved.is_empty() {
        return Err("Inset removes the whole clipping path".into());
    }
    if moved.anchor_count() > MAX_CLIP_ANCHORS {
        return Err("The clipping path has too many points to inset; raise the tolerance".into());
    }
    Ok(moved)
}

#[cfg(test)]
mod tests {
    use designcraft_doc::ClippingKind;
    use designcraft_geom::Shape as _;

    use super::*;

    fn plane(side: u32, inside: impl Fn(f64, f64) -> bool) -> AlphaPlane {
        let at = |i: u32| f64::from(i) + 0.5;
        AlphaPlane { width: side, height: side, data: (0..side * side).map(|i| if inside(at(i % side), at(i / side)) { 255 } else { 0 }).collect() }
    }

    fn options(change: impl FnOnce(&mut ClippingPath)) -> ClippingPath {
        let mut clip = ClippingPath::new(ClippingKind::DetectEdges, PathData::default());
        change(&mut clip);
        clip
    }

    fn traced(plane: &AlphaPlane, placing: &Placing, change: impl FnOnce(&mut ClippingPath)) -> PathData {
        outline(plane, placing, &options(change)).unwrap().0
    }

    fn winding(path: &PathData, x: f64, y: f64) -> i32 {
        path.to_bezpath().winding(Point::new(x, y))
    }

    /// A ring with an island in its hole: the options decide what of it is inside, and Inset moves each edge towards the
    /// inside, by lengths of the frame.
    #[test]
    fn options_shape_a_ring_with_an_island() {
        let ring = plane(200, |x, y| {
            let r = (x - 100.0).hypot(y - 100.0);
            r < 90.0 && r > 60.0 || r < 20.0
        });
        // Placed at half its size, so an inset of 5 in the frame is 10 here.
        let placing = Placing { scale: 0.5, ..Placing::natural((200.0, 200.0)) };
        let (island, hole, band) = (100.0, 140.0, 175.0);
        let filled = traced(&ring, &placing, |_| {});
        assert_eq!(filled.subpaths.len(), 1, "only the outer outline");
        assert_eq!(winding(&filled, hole, 100.0), winding(&filled, band, 100.0));
        for (inset, hole_edge, outer_edge) in [(0.0, 60.0, 90.0), (5.0, 70.0, 80.0), (-5.0, 50.0, 100.0)] {
            let path = traced(&ring, &placing, |c| (c.include_inside_edges, c.inset) = (true, inset));
            assert!(winding(&path, island, 100.0) != 0 && winding(&path, band, 100.0) != 0 && winding(&path, hole, 100.0) == 0, "{inset}");
            for r in [hole_edge - 4.0, outer_edge + 4.0] {
                assert_eq!(winding(&path, 100.0 + r, 100.0), 0, "{inset}: outside at {r}");
            }
            assert!(winding(&path, 100.0 + hole_edge + 4.0, 100.0) != 0 && winding(&path, 100.0 + outer_edge - 4.0, 100.0) != 0, "{inset}");
        }
        // Past the island and the ring's half width nothing is left; a widened ring closes its hole.
        let gone = outline(&ring, &placing, &options(|c| (c.include_inside_edges, c.inset) = (true, 12.0)));
        assert!(gone.unwrap_err().contains("Inset removes"));
        let closed = traced(&ring, &placing, |c| (c.include_inside_edges, c.inset) = (true, -25.0));
        assert!(winding(&closed, hole, 100.0) != 0);
    }

    /// An outline that crosses itself insets as the region a non-zero fill shows of it.
    #[test]
    fn a_path_that_crosses_itself_insets_as_what_it_covers() {
        let star = [(50.0, 0.0), (80.0, 95.0), (0.0, 35.0), (100.0, 35.0), (20.0, 95.0)];
        let star = PathData::single(SubPath::polyline(&star.map(|(x, y)| Point::new(x, y)), true));
        let placing = Placing::natural((100.0, 100.0));
        let smaller = inset(star.clone(), &placing, 4.0).unwrap();
        let larger = inset(star.clone(), &placing, -4.0).unwrap();
        let area = |p: &PathData| p.subpaths.iter().map(SubPath::area).sum::<f64>().abs();
        assert!(winding(&smaller, 50.0, 55.0) != 0, "the middle, wound twice, stays inside");
        assert!(area(&smaller) < area(&larger));
        let (a, b, c) = (smaller.bounds().unwrap(), star.bounds().unwrap(), larger.bounds().unwrap());
        assert!(a.width() < b.width() && b.width() < c.width());
    }

    /// Restrict to Frame traces what the frame shows; a coarser tolerance follows with fewer points; and a picture with too
    /// much detail keeps to the limit, and says so.
    #[test]
    fn an_outline_keeps_to_the_frame_and_the_limit() {
        let disc = plane(300, |x, y| (x - 150.0).hypot(y - 150.0) < 140.0);
        let shown = Rect::new(150.0, 100.0, 400.0, 200.0);
        let placing = Placing { shown: Some(shown), ..Placing::natural((300.0, 300.0)) };
        let part = traced(&disc, &placing, |c| c.restrict_to_frame = true).bounds().unwrap();
        assert!((part.x0 - 150.0).abs() < 1.0 && (part.y0 - 100.0).abs() < 1.0 && (part.y1 - 200.0).abs() < 1.0, "{part:?}");
        let anchors = |tolerance: f64| traced(&disc, &placing, |c| c.tolerance = tolerance).anchor_count();
        assert!(anchors(8.0) < anchors(2.0) && anchors(2.0) < anchors(0.0));
        let away = Placing { shown: None, ..placing };
        assert!(outline(&disc, &away, &options(|c| c.restrict_to_frame = true)).is_err());

        let grain = plane(1600, |x, y| ((x / 3.0) as u32).is_multiple_of(2) && ((y / 3.0) as u32).is_multiple_of(2));
        let (path, warning) = outline(&grain, &Placing::natural((1600.0, 1600.0)), &options(|c| c.tolerance = 0.1)).unwrap_or_default();
        assert!(path.anchor_count() <= MAX_CLIP_ANCHORS);
        assert!(path.is_empty() || warning.is_some());
    }
}
