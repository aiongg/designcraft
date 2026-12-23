//! How letters stand on a path: the effects, the side of the stroke and the spacing.

use super::path_type::{Numbers, line_of, on_path};
use super::*;
use designcraft_doc::{PathAlign, PathEffect, PathSide, PathType, Stroke};
use designcraft_geom::{BezPath, PathData, PathEl, Shape as _, SubPath, Vec2, kurbo, shapes};

const EFFECTS: [PathEffect; 5] = [PathEffect::Rainbow, PathEffect::Skew, PathEffect::Ribbon3d, PathEffect::StairStep, PathEffect::Gravity];

/// An open or closed polyline, or an ellipse.
fn some_path(rng: &mut Numbers) -> PathData {
    match rng.below(4) {
        0 => shapes::ellipse(Rect::new(0.0, 0.0, 120.0 + rng.up_to(200.0), 120.0 + rng.up_to(200.0))),
        kind => {
            let count = if kind == 1 { 3 } else { kind } + rng.below(2);
            let corners: Vec<Point> = (0..count).map(|_| Point::new(rng.up_to(400.0), rng.up_to(400.0))).collect();
            PathData::single(SubPath::polyline(&corners, kind == 1))
        }
    }
}

fn pick<T: Copy>(rng: &mut Numbers, of: &[T]) -> T {
    of[rng.below(of.len() as u64) as usize]
}

/// The visible letters of a line, each with its left and right edge.
fn letters(line: &Line) -> Vec<(&PlacedGlyph, f64, f64)> {
    line.glyphs.iter().filter(|g| g.visible && g.len > 0 && g.adv > 0.0).map(|g| (g, g.x - g.dx, g.x - g.dx + g.adv)).collect()
}

fn line_on_path(line: &Line, align: PathAlign) -> f64 {
    match align {
        PathAlign::Baseline => line.baseline,
        PathAlign::Ascender => line.baseline - line.ascent,
        PathAlign::Descender => line.baseline + line.descent,
        PathAlign::Center => line.baseline - (line.ascent - line.descent) / 2.0,
    }
}

/// Type with options from `rng` on [`some_path`]: left to right, with a drop cap or not, or right to
/// left, under either set of composition rules.
fn some_type_on_a_path(rng: &mut Numbers) -> (Document, StoryId, ItemId, PathType) {
    let rtl = rng.below(4) == 0;
    let text = if rtl { "\u{5E9}\u{5DC}\u{5D5}\u{5DD} \u{5E2}\u{5D5}\u{5DC}\u{5DD}" } else { "Will a mole map nine ink jam lines?" };
    let mut para = ParaAttrs::default();
    if rtl {
        para.direction = Some(designcraft_doc::TextDirection::RightToLeft);
        para.align = Some(Align::Right);
    } else if rng.below(4) == 0 {
        (para.drop_cap_lines, para.drop_cap_chars) = (Some(2), Some(1));
    }
    let (mut d, sid, id) = doc_with(text, Rect::new(0.0, 0.0, 200.0, 100.0), para);
    d.settings.composition_revision = 1 + rng.below(3).min(1) as u32;
    let options = PathType {
        flip: rng.below(2) == 1,
        align: pick(rng, &[PathAlign::Baseline, PathAlign::Ascender, PathAlign::Descender, PathAlign::Center]),
        to_path: pick(rng, &[PathSide::Top, PathSide::Center, PathSide::Bottom]),
        spacing: pick(rng, &[0.0, 0.0, 2.0, PathType::MAX_SPACING]),
        ..Default::default()
    };
    let it = d.item_mut(id).unwrap();
    it.shape = designcraft_doc::Shape::Path;
    it.path = some_path(rng);
    it.stroke = Stroke { weight: pick(rng, &[0.0, 1.0, 24.0]), ..Default::default() };
    it.text_frame_mut().unwrap().options.path = Some(options.clone());
    (d, sid, id, options)
}

/// One composed line of type on a path.
struct Laid<'a> {
    path: BezPath,
    warp: designcraft_geom::warp::PathWarp,
    stroke: f64,
    ft: &'a FrameText,
    /// The line's top and bottom, and the height that is on the path.
    top: f64,
    bottom: f64,
    on: f64,
}

impl Laid<'_> {
    fn map(&self, options: &PathType) -> PathTextMap {
        PathTextMap::on_path(&self.path, options, self.stroke, self.ft)
    }

    fn letters(&self) -> Vec<(&PlacedGlyph, f64, f64)> {
        letters(&self.ft.lines[0])
    }

    /// Without any option a letter turns with the path about its middle, a caret about its foot, and
    /// a click goes to the nearest point of the path.
    fn check_plain(&self, options: &PathType, what: &str) {
        let map = self.map(&PathType { effect: PathEffect::Rainbow, to_path: PathSide::Center, spacing: 0.0, ..options.clone() });
        for (g, x0, _) in self.letters() {
            let centre = g.x + g.adv / 2.0;
            let (q, a) = self.warp.at(centre).unwrap();
            let turned = Affine::translate(q.to_vec2()) * Affine::rotate(a) * Affine::translate((-centre, -self.on));
            assert_eq!(map.place_glyph(g).unwrap().as_coeffs(), turned.as_coeffs(), "{what}");
            let (q, a) = self.warp.at(x0).unwrap();
            let caret = q + Vec2::new(-a.sin(), a.cos()) * (self.top - self.on);
            assert!(map.to_path(Point::new(x0, self.top)).distance(caret) < 1e-9, "{what}");
            let hit = map.to_line(caret);
            assert!(self.warp.is_closed() || (hit.x - self.warp.nearest(caret)).abs() < 1e-9, "{what}: {hit:?}");
        }
    }

    /// The letters stand on the path as the effect says, on the asked side of the stroke, and read in
    /// the direction the text runs. How many of them stand where that is leftwards.
    fn check_stance(&self, options: &PathType) -> usize {
        let (effect, stairs) = (options.effect, options.effect == PathEffect::StairStep);
        let map = self.map(options);
        // Where the letters are and which way the text runs there, with spacing.
        let turning = self.map(&PathType { effect: PathEffect::Rainbow, to_path: PathSide::Center, ..options.clone() });
        let (weight, towards) = match options.to_path {
            PathSide::Top => (self.stroke / 2.0, 1.0),
            PathSide::Center => (0.0, 1.0),
            PathSide::Bottom => (self.stroke / 2.0, -1.0),
        };
        let middle = middle_of(&self.path);
        let mut leftwards = 0;
        for (g, x0, _) in self.letters() {
            let foot = Point::new(if stairs { x0 } else { g.x + g.adv / 2.0 }, self.on);
            // Where a letter lands, and the directions to its right and to its top there.
            let directions = |m: Affine| (m * foot, m * (foot + Vec2::new(1.0, 0.0)) - m * foot, m * (foot - Vec2::new(0.0, 1.0)) - m * foot);
            let (landed, across, up) = directions(map.place_glyph(g).unwrap());
            let rest = if options.spacing == 0.0 {
                self.warp.at(foot.x).map(|(q, a)| (q, Vec2::new(a.cos(), a.sin())))
            } else {
                // Stair Step's letters rest on another point than the turned ones.
                turning.place_glyph(g).filter(|_| !stairs).map(directions).map(|(q, along, _)| (q, along))
            };
            let Some((q, along)) = rest else { continue };
            leftwards += usize::from(along.x < -0.1);
            let what = format!("byte {}, stroke {}: {options:?} where the path runs {along:?}", g.byte, self.stroke);
            let lift = landed - q;
            assert!((lift.hypot() - weight).abs() < 1e-6 && lift.dot(along).abs() < 1e-6, "{what}: off the path by {lift:?}");
            assert!(lift.dot(up) * towards >= -1e-4, "{what}: {lift:?} is on the other side");
            let side = Vec2::new(along.y, -along.x);
            assert!(across.dot(along) > -1e-5 && up.dot(side) > -1e-5, "{what}: reads the other way");
            assert!(stands(effect, along, across, up, q - middle), "{what}: across {across:?}, up {up:?}");
        }
        leftwards
    }

    /// The caret and the highlight stand on the letter, and a click on a letter finds it.
    fn check_uses(&self, options: &PathType) {
        let stairs = options.effect == PathEffect::StairStep;
        let default = options.effect == PathEffect::Rainbow && options.spacing == 0.0 && (self.stroke == 0.0 || options.to_path == PathSide::Center);
        let map = self.map(options);
        for (g, x0, x1) in self.letters() {
            let what = format!("byte {}, stroke {}: {options:?}", g.byte, self.stroke);
            let m = map.place_glyph(g).unwrap();
            let centre = g.x + g.adv / 2.0;
            for y in [self.top, self.bottom] {
                let p = Point::new(centre, y);
                assert!(map.to_path(p).distance(m * p) < 1e-6, "{what}: the line is not on its letter");
                let caret = Point::new(if g.rtl { x1 } else { x0 }, y);
                assert!(!stairs || map.to_path(caret).distance(m * caret) < 1e-6, "{what}: the caret stands on another step");
            }
            if stairs {
                let band = map.band((x0, x1), (self.top, self.bottom));
                let step = [(x0, self.top), (x1, self.top), (x1, self.bottom), (x0, self.bottom)].map(|(x, y)| m * Point::new(x, y));
                assert!(band.len() == 1 && band[0].iter().zip(step).all(|(a, b)| a.distance(b) < 1e-6), "{what}: {band:?}, not {step:?}");
            }
            // A letter shows over a space, so a click there may be for the letter.
            if default || g.rendered_char.is_whitespace() {
                continue;
            }
            let clicked = m * Point::new(centre, (self.top + self.bottom) / 2.0);
            let hit = map.to_line(clicked).x;
            // At a corner two letters can cross in their middles.
            let same_place = self.letters().iter().any(|(other, a, b)| {
                let middle = Point::new(other.x + other.adv / 2.0, (self.top + self.bottom) / 2.0);
                (a - 1e-6..=b + 1e-6).contains(&hit) && (map.place_glyph(other).unwrap() * middle).distance(clicked) < 1e-6
            });
            assert!(same_place || (x0 - 1e-6..=x1 + 1e-6).contains(&hit), "{what}: a click on {x0}..{x1} finds {hit}");
        }
    }
}

/// The centre of mass of what `path` and the straight line between its ends enclose, or the middle of
/// its box where that is nothing or its parts cancel out.
fn middle_of(path: &BezPath) -> Point {
    let mut corners: Vec<Point> = Vec::new();
    kurbo::flatten(path.iter(), 1e-6, |el| {
        if let PathEl::MoveTo(p) | PathEl::LineTo(p) = el {
            corners.push(p);
        }
    });
    let (mut twice, mut sum) = (0.0, Vec2::ZERO);
    for edge in corners.windows(2) {
        let (a, b) = (edge[0] - corners[0], edge[1] - corners[0]);
        twice += a.cross(b);
        sum += (a + b) / 3.0 * a.cross(b);
    }
    let bounds = path.bounding_box();
    let of_mass = corners[0] + sum / twice;
    if twice.abs() > 1e-6 && bounds.contains(of_mass) { of_mass } else { bounds.center() }
}

/// Whether a letter whose right and top point `across` and `up` stands as `effect` says, where the
/// path runs `along` and lies `from_middle` of what it encloses.
fn stands(effect: PathEffect, along: Vec2, across: Vec2, up: Vec2, from_middle: Vec2) -> bool {
    // Steeper stretches than 80 degrees lean the letters no further.
    let steep = along.x.abs() < 0.18;
    match effect {
        PathEffect::Rainbow => (across - along).hypot() < 1e-9,
        PathEffect::Skew => up.x.abs() < 1e-9 && (steep || across.cross(along).abs() < 1e-6),
        PathEffect::Ribbon3d => across.y.abs() < 1e-9 && (steep || up.dot(along).abs() < 1e-6),
        PathEffect::StairStep => up.x.abs() < 1e-9 && across.y.abs() < 1e-9,
        PathEffect::Gravity => {
            let side = Vec2::new(along.y, -along.x);
            // Towards a middle in the direction the path runs, letters lean no further than 80 degrees.
            let leans_most = up.dot(along).abs() > 5.6;
            let on_its_line = from_middle.dot(side).abs() < 1e-5 * from_middle.hypot();
            let in_line = up.cross(from_middle).abs() < 1e-3 || leans_most || on_its_line;
            (across - along).hypot() < 1e-6 && (up.dot(side) - 1.0).abs() < 1e-6 && in_line
        }
    }
}

/// Whatever the options, on straight, bent and round paths, flipped or not, in either direction of
/// writing, letters, carets, highlights and clicks agree.
#[test]
fn letters_carets_highlights_and_hits_agree_under_every_option() {
    let mut rng = Numbers(0x9E37_79B9_7F4A_7C15);
    let (mut leftwards, mut right_to_left, mut spaced) = (0, 0, 0);
    for case in 0..300 {
        let (d, sid, id, options) = some_type_on_a_path(&mut rng);
        let it = d.item(id).unwrap();
        let cs = compose_story(&d, sid, &ComposeOptions::default());
        let ft = &cs.frames[0];
        // Nothing shows where no word fits.
        let Some(line) = ft.lines.first() else { continue };
        let laid = Laid {
            path: it.path.to_bezpath(),
            warp: d.path_type_warp(it, &options),
            stroke: it.stroke.drawn_weight(),
            ft,
            top: line.baseline - line.ascent,
            bottom: line.baseline + line.descent,
            on: line_on_path(line, options.align),
        };
        right_to_left += usize::from(laid.letters().iter().any(|(g, ..)| g.rtl));
        spaced += usize::from(options.spacing > 0.0);
        laid.check_plain(&options, &format!("case {case}"));
        for effect in EFFECTS {
            let options = PathType { effect, ..options.clone() };
            leftwards += laid.check_stance(&options);
            laid.check_uses(&options);
        }
    }
    assert!(leftwards > 100 && right_to_left > 10 && spaced > 10, "{leftwards} leftwards, {right_to_left} right to left, {spaced} spaced");
}

/// The line `text` in Gravity and in Rainbow on `path`: for each letter its middle on the line, and
/// how the two place it.
fn gravity_and_rainbow(text: &str, path: PathData, flip: bool) -> Vec<(Point, Affine, Affine)> {
    let (mut d, sid, id) = on_path(text, ParaAttrs::default(), &line_of(1.0), false, PathType { flip, ..Default::default() }, 2);
    d.item_mut(id).unwrap().path = path;
    let cs = compose_story(&d, sid, &ComposeOptions::default());
    let (ft, path) = (&cs.frames[0], d.item(id).unwrap().path.to_bezpath());
    let map = |effect| PathTextMap::on_path(&path, &PathType { effect, flip, ..Default::default() }, 0.0, ft);
    let (gravity, rainbow) = (map(PathEffect::Gravity), map(PathEffect::Rainbow));
    let line = &ft.lines[0];
    letters(line)
        .iter()
        .map(|(g, ..)| (Point::new(g.x + g.adv / 2.0, line.baseline), gravity.place_glyph(g).unwrap(), rainbow.place_glyph(g).unwrap()))
        .collect()
}

/// On an arch Gravity slants the letters: their level edges stay along the path, their height across
/// it stays, and the upright edges of all of them point at one place, the centre of what the arch
/// encloses. The further from the arch's middle, the more a letter leans outwards.
#[test]
fn gravity_slants_the_letters_of_an_arch_towards_its_centre() {
    let (width, height) = (400.0, 100.0);
    // The upper half of an ellipse, from left to right.
    let arch = kurbo::Arc::new((width / 2.0, height), (width / 2.0, height), std::f64::consts::PI, std::f64::consts::PI, 0.0);
    let arch = PathData::from_bezpath(&arch.to_path(1e-4));
    // The centre of mass of half an ellipse lies this far above its straight side.
    let centre = Point::new(width / 2.0, height - height * 4.0 / (3.0 * std::f64::consts::PI));
    let mut leans = Vec::new();
    for (foot, gravity, rainbow) in gravity_and_rainbow(&"n ".repeat(80), arch, false) {
        let to = |m: Affine, by: Vec2| m * (foot + by) - m * foot;
        let (along, side) = (to(rainbow, Vec2::new(1.0, 0.0)), to(rainbow, Vec2::new(0.0, -1.0)));
        let (across, up) = (to(gravity, Vec2::new(1.0, 0.0)), to(gravity, Vec2::new(0.0, -1.0)));
        let at = gravity * foot;
        assert!(at.distance(rainbow * foot) < 1e-9 && (across - along).hypot() < 1e-9, "at {at:?}: the baseline left the path");
        assert!((up.dot(side) - 1.0).abs() < 1e-9, "at {at:?}: {} times as tall", up.dot(side));
        let off = up.cross(centre - at) / up.hypot();
        assert!(off.abs() < 0.5, "at {at:?}: its upright edges miss the centre by {off}");
        if (at.x - centre.x).abs() < width / 4.0 {
            leans.push(up.dot(along));
        }
    }
    assert!(leans.len() > 10 && leans.is_sorted(), "{leans:?}");
    assert!(leans[0] < -0.5 && leans[leans.len() - 1] > 0.5, "{leans:?}");
}

/// Gravity stands letters as Rainbow does on a circle, whose middle lies straight below each of them,
/// and on a straight line, which has no middle beside it.
#[test]
fn gravity_is_rainbow_on_a_circle_and_on_a_straight_line() {
    let circle = shapes::ellipse(Rect::new(30.0, 50.0, 230.0, 250.0));
    let slope = PathData::single(SubPath::polyline(&[Point::new(10.0, 20.0), Point::new(310.0, 137.0)], false));
    for (path, flip) in [(&circle, false), (&circle, true), (&slope, false), (&slope, true)] {
        let placed = gravity_and_rainbow(&"n ".repeat(80), path.clone(), flip);
        assert!(placed.len() > 10);
        for (foot, gravity, rainbow) in placed {
            for corner in [Vec2::ZERO, Vec2::new(5.0, 0.0), Vec2::new(-5.0, -10.0)] {
                let (a, b) = (gravity * (foot + corner), rainbow * (foot + corner));
                // A circle of four curves is a hair off a true one.
                assert!(a.distance(b) < 0.05, "flip {flip}: {a:?}, not {b:?}");
            }
        }
    }
}

/// Spacing closes one gap at a corner, the letters keep their order and those on the straight parts
/// their distances. The end the paragraph is set to stays where it is. On a straight line it does
/// nothing.
#[test]
fn spacing_closes_letters_up_at_a_corner_only() {
    let text = "n ".repeat(24);
    let bent = [Point::ZERO, Point::new(150.0, 0.0), Point::new(150.0, 150.0)];
    // How far along the path each letter stands.
    let places = |corners: &[Point], align: Align, spacing: f64| -> Vec<f64> {
        let para = ParaAttrs { align: Some(align), ..Default::default() };
        let (d, sid, id) = on_path(&text, para, corners, false, PathType { spacing, ..Default::default() }, 2);
        let cs = compose_story(&d, sid, &ComposeOptions::default());
        let ft = &cs.frames[0];
        let map = PathTextMap::new(d.item(id).unwrap(), ft).unwrap();
        letters(&ft.lines[0])
            .iter()
            .filter(|(g, ..)| text.as_bytes()[g.byte] == b'n')
            .map(|(g, ..)| map.place_glyph(g).unwrap() * Point::new(g.x + g.adv / 2.0, ft.lines[0].baseline))
            .map(|p| p.x + p.y)
            .collect()
    };
    let same = |a: &[f64], b: &[f64]| a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-6);
    let gaps = |places: &[f64]| places.windows(2).map(|p| p[1] - p[0]).collect::<Vec<_>>();
    for align in [Align::Left, Align::Center, Align::Right] {
        let loose = places(&bent, align, 0.0);
        let n = loose.len() - 1;
        assert!(loose[0] < 140.0 && loose[n] > 160.0, "{align:?}: no letters on one side of the corner");
        let mut before = 0.0;
        for spacing in [0.5, 6.0, PathType::MAX_SPACING] {
            let close = places(&bent, align, spacing);
            let closed: Vec<f64> = gaps(&loose).iter().zip(gaps(&close)).map(|(a, b)| a - b).collect();
            assert_eq!(closed.iter().filter(|by| by.abs() > 1e-6).count(), 1, "{align:?}, {spacing}: {closed:?}");
            assert!(gaps(&close).iter().all(|gap| *gap > 0.0), "{align:?}, {spacing}: letters change places");
            let by: f64 = closed.iter().sum();
            assert!(by >= before && by > 0.0 && by <= spacing + 1e-6, "{align:?}, {spacing}: {by}");
            before = by;
            assert!(close[0] >= loose[0] - 1e-6 && close[n] <= loose[n] + 1e-6, "{align:?}, {spacing}");
            assert!(align != Align::Left || (close[0] - loose[0]).abs() < 1e-6, "{spacing}: the start moved");
            assert!(align != Align::Right || (close[n] - loose[n]).abs() < 1e-6, "{spacing}: the end moved");
        }
    }
    let straight = |spacing: f64| places(&line_of(400.0), Align::Left, spacing);
    assert!(same(&straight(0.0), &straight(PathType::MAX_SPACING)));
}

/// An accent set on a letter goes with it to its step.
#[test]
fn an_accent_stays_with_its_letter_on_the_steps() {
    // No font has these pairs as one glyph.
    let text = "m\u{302}m\u{302}m\u{302}m";
    let slope = [Point::ZERO, Point::new(120.0, 120.0)];
    let (d, sid, id) = on_path(text, ParaAttrs::default(), &slope, false, PathType { effect: PathEffect::StairStep, ..Default::default() }, 2);
    let cs = compose_story(&d, sid, &ComposeOptions::default());
    let ft = &cs.frames[0];
    let map = PathTextMap::new(d.item(id).unwrap(), ft).unwrap();
    let step = |g: &PlacedGlyph| map.place_glyph(g).unwrap().translation();
    let glyphs = &ft.lines[0].glyphs;
    let accents: Vec<&PlacedGlyph> = glyphs.iter().filter(|g| g.visible && g.adv == 0.0).collect();
    assert!(!accents.is_empty());
    for accent in accents {
        let letter = glyphs.iter().filter(|g| g.adv > 0.0 && g.byte <= accent.byte).max_by_key(|g| g.byte).unwrap();
        assert!((step(accent) - step(letter)).hypot() < 1e-9, "the accent at {} stands at {:?}, not {:?}", accent.byte, step(accent), step(letter));
    }
}
