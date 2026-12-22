use super::*;

fn cover(pixels: Vec<u8>, w: usize, h: usize) -> Cover {
    Cover { pixels, w, h, scale: 1.0, to_spread: Affine::IDENTITY }
}

/// Small numbers that look random, the same in every run.
struct Dice(u64);

impl Dice {
    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % n as u64) as usize
    }

    /// A few rectangles, some with pixels of `edge` coverage along one row or column, and holes cut in them.
    fn picture(&mut self, edge: &[u8]) -> (Vec<u8>, usize, usize) {
        let (w, h) = (3 + self.below(10), 3 + self.below(10));
        let mut px = vec![0u8; w * h];
        for k in 0..1 + self.below(4) {
            let (x0, y0) = (self.below(w), self.below(h));
            let (x1, y1) = (x0 + 1 + self.below(w - x0), y0 + 1 + self.below(h - y0));
            let value = if k > 0 && self.below(3) == 0 { 0 } else { 255 };
            let soft = edge[self.below(edge.len())];
            for y in y0..y1 {
                for x in x0..x1 {
                    px[y * w + x] = if value > 0 && (y == y0 && soft % 2 == 0 || x == x0 && soft % 2 == 1) { soft } else { value };
                }
            }
        }
        (px, w, h)
    }
}

fn rows(px: &[u8], w: usize) -> String {
    px.chunks(w).map(|r| format!("{r:?}\n")).collect()
}

/// The ramps against distances found by walking from each pixel towards the side: over generated pictures with holes,
/// gaps, soft edges and paint that runs out of the picture, for every width and both ways to start.
#[test]
fn ramps_measure_from_the_edges_along_each_ray() {
    /// How far the centre of (`x`, `y`) lies behind the edge its fade from the side in direction `back` starts at.
    fn walked(px: &[u8], w: usize, h: usize, (x, y): (usize, usize), back: (i64, i64), again: bool) -> Option<f64> {
        let at = |k: i64| {
            let (x, y) = (x as i64 + back.0 * k, y as i64 + back.1 * k);
            (x >= 0 && y >= 0 && x < w as i64 && y < h as i64).then(|| px[y as usize * w + x as usize])
        };
        let edge_at = |k: i64| -> f64 {
            // Paint that reaches the border has its edge outside.
            if at(k + 1).is_none() { f64::INFINITY } else { k as f64 + f64::from(at(k).unwrap()) / 255.0 - 0.5 }
        };
        // Edges: painted pixels with nothing painted before them. The nearest going back, or the farthest.
        let edges = (0..).take_while(|k| at(*k).is_some()).filter(|&k| at(k) > Some(0) && at(k + 1).is_none_or(|v| v == 0));
        let mut edges: Vec<i64> = edges.collect();
        if !again {
            edges.reverse();
        }
        edges.first().map(|k| edge_at(*k))
    }
    let mut dice = Dice(0x9E37_79B9_7F4A_7C15);
    for case in 0..1500 {
        let (px, w, h) = dice.picture(&[255, 255, 200, 61]);
        if px.iter().all(|c| *c == 0) {
            continue;
        }
        let widths: [f64; 4] = std::array::from_fn(|_| [0.0, 0.5, 2.0, 3.7, 9.0][dice.below(5)]);
        let again = dice.below(2) == 1;
        let got = cover(px.clone(), w, h).ramps(widths, again);
        let paint = |x: usize, y: usize| px[y * w + x] > 0;
        for y in 0..h {
            for x in 0..w {
                // Off the paint only the fade's running on counts, not where: skip rays without any.
                let mut want = 1.0;
                let mut met = true;
                for (width, back) in widths.into_iter().zip([(0, -1), (-1, 0), (0, 1), (1, 0)]) {
                    if width > 0.0 {
                        let ray_painted = if back.0 == 0 { (0..h).any(|y| paint(x, y)) } else { (0..w).any(|x| paint(x, y)) };
                        met &= ray_painted;
                        want *= walked(&px, w, h, (x, y), back, again).map_or(0.0, |d| (d / width).clamp(0.0, 1.0));
                    }
                }
                let got = f64::from(got[y * w + x]);
                assert!(
                    !met || (got - want).abs() < 1e-5,
                    "case {case}, ({x}, {y}), widths {widths:?}, again {again}: {got}, not {want}, in\n{}",
                    rows(&px, w)
                );
            }
        }
    }
}

/// An inset picture against the distance from each painted pixel to every unpainted one: straight, and with square
/// corners the greater of the two along the axes.
#[test]
fn an_inset_takes_the_width_off_every_edge() {
    let mut dice = Dice(0xD1B5_4A32_D192_ED03);
    for case in 0..1500 {
        let (px, w, h) = dice.picture(&[255]);
        let (by, square) = (dice.below(4), dice.below(2) == 1);
        let got = cover(px.clone(), w, h).inset(by as f64, square);
        for (i, got) in got.iter().enumerate() {
            let (x, y) = ((i % w) as f64, (i / w) as f64);
            let to_unpainted = px.iter().enumerate().filter(|(_, c)| **c == 0).map(|(k, _)| {
                let (dx, dy) = ((k % w) as f64 - x, (k / w) as f64 - y);
                if square { dx.abs().max(dy.abs()) } else { dx.hypot(dy) }
            });
            let d = to_unpainted.fold(f64::INFINITY, f64::min);
            // The edge lies half a pixel nearer than the unpainted pixel's centre; a pixel fades as it passes over.
            let left = if square { d - by as f64 } else { d - by as f64 + 0.5 }.clamp(0.0, 1.0);
            let want = if px[i] == 0 { 0.0 } else { left * 255.0 };
            assert!(
                (f64::from(*got) - want).abs() <= 1.0,
                "case {case}, pixel {i}, {by} off, square {square}: {got}, not {want}, in\n{}",
                rows(&px, w)
            );
        }
    }
}

/// The shape of something painted at half opacity, or half of it so, is that of an opaque one: only the pixels its edge
/// crosses are partly covered.
#[test]
fn a_painted_shape_does_not_depend_on_opacity() {
    let (w, h) = (9, 5);
    // Columns 1 to 7 painted, the first of them half covered; from column 4 on at half opacity.
    let row = |solid: u32, thin: u32| [0, solid / 2, solid, solid, thin, thin, thin, thin, 0].map(|v| v as u8);
    let picture = |solid, thin| -> Vec<u8> { (0..h).flat_map(|y| if y == 0 || y == h - 1 { [0; 9] } else { row(solid, thin) }).collect() };
    let opaque = shape_cover(&picture(255, 255), w, h);
    assert_eq!(opaque[2 * w..3 * w], [0, 127, 255, 255, 255, 255, 255, 255, 0]);
    for (solid, thin) in [(128, 128), (3, 3)] {
        let other = shape_cover(&picture(solid, thin), w, h);
        assert!(other.iter().zip(&opaque).all(|(a, b)| a.abs_diff(*b) <= 45), "{solid}, {thin}: {other:?}");
    }
    // Where the two meet, away from the outer edge, there is no edge; nor does a trace of paint vanish.
    let mixed = shape_cover(&picture(255, 128), w, h);
    assert_eq!(mixed[2 * w + 2..2 * w + 8], [255; 6]);
    assert!(shape_cover(&[0, 1, 0, 0, 255, 0], 3, 2).iter().filter(|c| **c > 0).count() == 2);
}
