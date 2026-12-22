//! Type on a path: the one line it sets, and which stretch of the path the line covers.

use super::*;
use designcraft_doc::PathType;
use designcraft_geom::{PathData, SubPath};

/// `text` on the polyline `corners` of a document of `revision`.
pub(super) fn on_path(
    text: &str,
    para: ParaAttrs,
    corners: &[Point],
    closed: bool,
    brackets: PathType,
    revision: u32,
) -> (Document, StoryId, ItemId) {
    let (mut d, sid, id) = doc_with(text, Rect::new(0.0, 0.0, 200.0, 100.0), para);
    d.settings.composition_revision = revision;
    put_on_path(&mut d, id, corners, closed, brackets);
    (d, sid, id)
}

fn put_on_path(d: &mut Document, id: ItemId, corners: &[Point], closed: bool, brackets: PathType) {
    let it = d.item_mut(id).unwrap();
    it.shape = designcraft_doc::Shape::Path;
    it.path = PathData::single(SubPath::polyline(corners, closed));
    it.text_frame_mut().unwrap().options.path = Some(brackets);
}

pub(super) fn line_of(length: f64) -> [Point; 2] {
    [Point::ZERO, Point::new(length, 0.0)]
}

/// A path as a list of the corners the text passes, in its direction.
fn walk(corners: &[Point], closed: bool, flip: bool) -> Vec<Point> {
    let mut points = corners.to_vec();
    if closed {
        points.push(corners[0]);
    }
    if flip {
        points.reverse();
    }
    points
}

fn walk_length(points: &[Point]) -> f64 {
    points.windows(2).map(|p| p[0].distance(p[1])).sum()
}

fn walk_to(points: &[Point], mut distance: f64) -> Point {
    for p in points.windows(2) {
        let side = p[0].distance(p[1]);
        if distance <= side {
            return p[0].lerp(p[1], distance / side);
        }
        distance -= side;
    }
    points[points.len() - 1]
}

/// The stretches of a path `length` long that type between the brackets covers, in the order the text
/// runs through them.
fn covered(length: f64, wraps: bool, start: f64, end: Option<f64>) -> Vec<(f64, f64)> {
    match end {
        None if wraps => vec![(start, length), (0.0, start)],
        None => vec![(start, length)],
        Some(end) if end >= start => vec![(start, end)],
        Some(end) if wraps => vec![(start, length), (0.0, end)],
        Some(_) => vec![],
    }
}

/// Numbers from a fixed seed (xorshift).
pub(super) struct Numbers(pub(super) u64);

impl Numbers {
    pub(super) fn below(&mut self, n: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % n
    }
    pub(super) fn up_to(&mut self, max: f64) -> f64 {
        self.below(1_000_001) as f64 / 1e6 * max
    }
}

/// Type covers the stretch between its brackets, starts at the start bracket and leaves no room for
/// another word at the end: on open and closed paths, flipped or not, with the end after, at or before
/// the start or absent, under both sets of composition rules.
#[test]
fn type_covers_the_stretch_between_its_brackets() {
    // Every word is one letter, narrower than this with its space.
    const WORD: f64 = 12.0;
    let text = "n ".repeat(300);
    let mut rng = Numbers(0x2545_F491_4F6C_DD1D);
    let (mut over_first_anchor, mut whole_loops) = (0, 0);
    for case in 0..240 {
        let closed = rng.below(3) > 0;
        let corners: Vec<Point> = (0..3 + rng.below(3)).map(|_| Point::new(rng.up_to(300.0), rng.up_to(300.0))).collect();
        let flip = rng.below(2) == 1;
        let revision = 1 + rng.below(4).min(1) as u32;
        let points = walk(&corners, closed, flip);
        let length = walk_length(&points);
        let start = match rng.below(6) {
            0 => 0.0,
            1 => length,
            _ => rng.up_to(length),
        };
        let end = match rng.below(7) {
            0 | 1 => None,
            2 => Some(0.0),
            3 => Some(length),
            4 => Some(start),
            _ => Some(rng.up_to(length)),
        };
        let wraps = closed && revision >= 2;
        let stretches = covered(length, wraps, start, end);
        let total: f64 = stretches.iter().map(|(a, b)| b - a).sum();
        over_first_anchor += usize::from(wraps && end.is_some_and(|e| e < start) && total > WORD);
        whole_loops += usize::from(wraps && end.is_none());
        let what = format!("case {case}: {length} long, closed {closed}, flip {flip}, revision {revision}, {start} to {end:?}");

        let (d, sid, id) = on_path(&text, ParaAttrs::default(), &corners, closed, PathType { start, end, flip, ..Default::default() }, revision);
        // Where the distance `x` from the start bracket is on the path.
        let place = |x: f64| if wraps && start + x > length { start + x - length } else { start + x };
        let (_, stretch) = d.path_type_stretch(d.item(id).unwrap()).unwrap();
        assert!((stretch.length - total).abs() < 1e-3, "{what}: covers {} of {total}", stretch.length);
        let centre = walk_to(&points, place(total / 2.0));
        assert!(walk_to(&points, stretch.centre).distance(centre) < 1e-2, "{what}: the centre is at {}", stretch.centre);

        let cs = compose_story(&d, sid, &ComposeOptions::default());
        let ft = &cs.frames[0];
        assert!(cs.is_overset(), "{what}");
        if revision >= 2 {
            assert!(ft.lines.len() <= 1, "{what}: {} lines", ft.lines.len());
            assert!(total > 3.0 || ft.lines.is_empty(), "{what}: a letter shows where none fits");
        }
        if total <= WORD {
            continue;
        }
        let letters: Vec<&PlacedGlyph> = ft.lines[0].glyphs.iter().filter(|g| text.as_bytes().get(g.byte) == Some(&b'n')).collect();
        assert!(letters[0].x.abs() < 0.01, "{what}: starts {} after the bracket", letters[0].x);
        let last = letters.iter().map(|g| g.x + g.adv).fold(0.0, f64::max);
        assert!(revision == 1 || total - last < WORD, "{what}: {last} of {total} used");
        let map = PathTextMap::new(d.item(id).unwrap(), ft).unwrap();
        for x in letters.iter().flat_map(|g| [g.x, g.x + g.adv]) {
            let at = place(x);
            let outside = stretches.iter().map(|(a, b)| (a - at).max(at - b)).fold(f64::INFINITY, f64::min);
            assert!(outside < 0.2, "{what}: {at} is outside {stretches:?}");
            let drawn = map.to_path(Point::new(x, ft.lines[0].baseline));
            assert!(drawn.distance(walk_to(&points, at)) < 0.05, "{what}: {at} is drawn at {drawn:?}");
        }
    }
    assert!(over_first_anchor > 10 && whole_loops > 10, "{over_first_anchor} over the first anchor, {whole_loops} all round");
}

/// At composition revision 2 a path holds one line of whole words without a hyphen, however tall the
/// largest letter of the story makes its line area; the rest is overset from the start of a word.
/// Under the first rules more lines go on the path.
#[test]
fn a_path_holds_one_line_of_whole_words() {
    let text = "electronics and furniture\u{2028}for the home\nA";
    let set = |length: f64, revision: u32, align: Align| {
        let para = ParaAttrs { hyphenate: Some(true), align: Some(align), ..Default::default() };
        let (mut d, sid, _) = on_path(text, para, &line_of(length), false, PathType::default(), revision);
        d.story_mut(sid).unwrap().format_chars(text.len() - 1..text.len(), |f| f.over.size = Some(60.0));
        compose_story(&d, sid, &ComposeOptions::default())
    };
    let mut lines = 0;
    for length in (20..260).step_by(6).map(f64::from) {
        let cs = set(length, 2, Align::Left);
        let shown = cs.overset_at.expect("the second line never shows");
        assert!(cs.line_count() <= 1, "{length}: {} lines", cs.line_count());
        assert!(shown == 0 || text[..shown].ends_with([' ', '\u{2028}']), "{length}: {:?} shows", &text[..shown]);
        assert!(all_lines(&cs).iter().all(|l| !l.hyphenated), "{length}");
        lines += cs.line_count();
    }
    assert!(lines > 10);
    assert!(set(105.0, 1, Align::Left).line_count() > 1, "the first rules keep their lines");
    // The line is the paragraph's last one on this path: justified text isn't stretched to the end bracket.
    let end = |revision: u32| set(105.0, revision, Align::LeftJustified).frames[0].lines[0].end_x;
    assert!(end(2) < 100.0 && end(1) > 103.0, "{} and {}", end(2), end(1));
}

/// A word that doesn't fit goes on whole, past a path too short for it.
#[test]
fn text_goes_on_from_a_path_to_the_next_frame_by_whole_words() {
    let text = "electronics and furniture for the home";
    let (mut d, sid, first) = on_path(text, ParaAttrs::default(), &line_of(15.0), false, PathType::default(), 2);
    let lid = d.default_layer();
    let mut add = |after: ItemId, y: f64| {
        let (id, _) = d.add_text_frame(SpreadRef::Doc(0), Rect::new(0.0, y, 300.0, y + 80.0), lid, "", ParaFormat::default()).unwrap();
        d.thread(after, id).unwrap();
        id
    };
    let second = add(first, 200.0);
    let third = add(second, 400.0);
    put_on_path(&mut d, second, &line_of(100.0), false, PathType::default());
    let cs = compose_story(&d, sid, &ComposeOptions::default());
    let shown = |id: ItemId| cs.frame(id).unwrap().lines.iter().map(|l| &text[l.range.clone()]).collect::<String>();
    assert_eq!((shown(first).as_str(), cs.overset_at), ("", None));
    assert!(shown(second).starts_with("electronics ") && shown(second).ends_with(' '), "{:?}", shown(second));
    assert_eq!(shown(second) + &shown(third), text);
}
