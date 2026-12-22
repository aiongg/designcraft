//! Where a gradient on text starts and ends: along a drag, or fitted to the characters.

use std::sync::Arc;

use designcraft_doc::{Document, Fill, ItemId, StoryId};
use designcraft_engine::Session;
use designcraft_geom::{Affine, Point, Rect};
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

fn doc(s: &Session) -> &Document {
    &s.doc().unwrap().doc
}

fn undo_len(s: &Session) -> usize {
    s.doc().unwrap().history.undo.len()
}

fn text_frame(s: &mut Session, rect: [f64; 4], text: &str) -> (ItemId, StoryId) {
    let made = run(s, "frame.create", json!({"rect": rect, "content": "text", "text": text}));
    (ItemId(made["id"].as_u64().unwrap()), StoryId(made["story"].as_u64().unwrap()))
}

fn select(s: &mut Session, story: StoryId, range: std::ops::Range<usize>) {
    run(s, "text.select", json!({"story": story.0, "anchor": range.start, "focus": range.end}));
}

fn vector(s: &Session, story: StoryId, at: usize, stroke: bool) -> Option<[f64; 4]> {
    let own = &doc(s).story(story).unwrap().format_after(at).over;
    let vector = if stroke { own.stroke_gradient } else { own.fill_gradient };
    vector.flatten()
}

/// How far along its colours a gradient on text is at `q`, both in the text space of its frame.
fn progress(vector: [f64; 4], radial: bool, q: Point) -> f64 {
    let (fill, area) = Fill::on_text("any", 1.0, Some(vector), Rect::new(0.0, 0.0, 30.0, 700.0));
    if radial {
        let (c, rx, ry) = fill.radial_ellipse(area);
        ((q.x - c.x) / rx).hypot((q.y - c.y) / ry)
    } else {
        let (a, b) = fill.linear_axis(area);
        (q - a).dot(b - a) / (b - a).hypot2()
    }
}

struct Rng(u64);

impl Rng {
    /// 0 to 1.
    fn unit(&mut self) -> f64 {
        self.0 = self.0.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 40) as f64 / (1u64 << 24) as f64
    }
    fn within(&mut self, a: f64, b: f64) -> f64 {
        a + (b - a) * self.unit()
    }
    fn below(&mut self, n: usize) -> usize {
        ((self.unit() * n as f64) as usize).min(n - 1)
    }
    fn point(&mut self) -> Point {
        Point::new(self.within(0.0, 500.0), self.within(0.0, 500.0))
    }
}

/// Generated: a range over any lines of two threaded frames, placed anyhow, takes a drag or is fitted. The model of a drag
/// is the drag: a point of the spread is as far along the gradient in either frame. The model of a fit is the letters: in
/// each frame the gradient starts at the left of the leftmost one selected there and ends at the right of the rightmost.
#[test]
fn a_range_across_lines_and_frames_is_placed_where_it_shows() {
    let mut r = Rng(7);
    for case in 0..40 {
        let mut s = Session::new();
        run(&mut s, "file.new", json!({"facingPages": false}));
        let (radial, stroke, fit) = (r.below(3) == 0, r.below(2) == 0, r.below(2) == 0);
        let (a, story) = text_frame(&mut s, [36.0, 36.0, 136.0, 90.0], &"some words of text ".repeat(12));
        let (b, _) = text_frame(&mut s, [200.0, 200.0, 320.0, 500.0], "");
        run(&mut s, "text.thread", json!({"from": a.0, "to": b.0}));
        let places = [a, b].map(|id| {
            let turn = Affine::rotate(r.within(0.0, 6.0)) * Affine::new([r.within(0.5, 2.0), 0.0, r.within(-0.5, 0.5), 1.0, 0.0, 0.0]);
            (id, Affine::translate((r.within(-50.0, 50.0), r.within(-50.0, 50.0))) * turn)
        });
        s.edit(|d, _| {
            places.iter().for_each(|(id, xf)| d.item_mut(*id).unwrap().xf = *xf);
            Ok(())
        })
        .unwrap();
        let len = doc(&s).story(story).unwrap().len();
        let (x, y) = (r.below(len - 1), r.below(len - 1));
        let range = x.min(y)..x.max(y) + 1;
        select(&mut s, story, range.clone());
        let target = if stroke { "stroke" } else { "fill" };
        run(&mut s, "object.gradient", json!({"target": target, "kind": if radial { "radial" } else { "linear" }}));
        let (before, steps) = (doc(&s).clone(), undo_len(&s));
        let shown = s.cache.get(doc(&s), story, None);
        let letters: Vec<(ItemId, usize, f64, f64)> = shown
            .frames
            .iter()
            .flat_map(|ft| ft.lines.iter().map(move |l| (ft.frame, l)))
            .flat_map(|(id, l)| l.glyphs.iter().map(move |g| (id, g.byte, g.x, g.x + g.adv)))
            .filter(|(_, at, ..)| range.contains(at) && before.story(story).unwrap().text.as_bytes()[*at] != b' ')
            .collect();
        let (from, to) = (r.point(), r.point());
        let p =
            if fit { json!({"fit": "selection", "target": target}) } else { json!({"from": [from.x, from.y], "to": [to.x, to.y], "target": target}) };
        if fit && letters.is_empty() {
            assert!(s.execute("type.gradient", &p).is_err(), "case {case}: only spaces");
            continue;
        }
        run(&mut s, "type.gradient", p);
        assert_eq!(undo_len(&s), steps + 1, "case {case}");
        for (id, ..) in places {
            let here: Vec<_> = letters.iter().filter(|(frame, ..)| *frame == id).collect();
            let Some((_, first, ..)) = here.first() else { continue };
            let v = vector(&s, story, *first, stroke).unwrap_or_else(|| panic!("case {case}: a vector"));
            assert!(here.iter().all(|(_, at, ..)| vector(&s, story, *at, stroke) == Some(v)), "case {case}: one gradient in a frame");
            if fit {
                let left = here.iter().map(|l| l.2).fold(f64::INFINITY, f64::min);
                let right = here.iter().map(|l| l.3).fold(f64::NEG_INFINITY, f64::max);
                if radial {
                    assert!((v[0] - (left + right) / 2.0).abs() < 1e-6, "case {case}: centred on the letters");
                } else {
                    let ends = [left, right].map(|x| progress(v, false, Point::new(x, v[1])));
                    assert!(ends[0].abs() < 1e-6 && (ends[1] - 1.0).abs() < 1e-6, "case {case}: {ends:?}");
                }
                continue;
            }
            let d = doc(&s);
            let it = d.item(id).unwrap();
            let xf = d.parent_xf(&d.find(id).unwrap()) * d.text_xf(it);
            let points = if radial { vec![from, to] } else { vec![r.point(), r.point(), from, to] };
            for p in points {
                let want = if radial { (p - from).hypot() / (to - from).hypot() } else { (p - from).dot(to - from) / (to - from).hypot2() };
                let got = progress(v, radial, xf.inverse() * p);
                assert!((got - want).abs() < 1e-6 * (1.0 + want.abs()), "case {case} at {p:?}: {got}, the drag {want}");
            }
        }
        // Only the range, and only that paint.
        for at in (0..len).filter(|at| !range.contains(at)) {
            assert_eq!(doc(&s).story(story).unwrap().format_after(at), before.story(story).unwrap().format_after(at), "case {case}: {at}");
        }
        assert!(range.clone().all(|at| vector(&s, story, at, !stroke).is_none()), "case {case}");
        assert!([a, b].iter().all(|id| doc(&s).item(*id) == before.item(*id)), "case {case}: the frames");
    }
}

/// A page of 300 by 60 with thirty letters, of which 10 to 20 have a gradient from red to blue on their fill or stroke.
fn page(stroke: bool) -> (Session, ItemId, StoryId) {
    let mut s = Session::new();
    run(&mut s, "file.new", json!({"width": 300, "height": 60, "facingPages": false, "margins": 0}));
    let (frame, story) = text_frame(&mut s, [0.0, 0.0, 300.0, 60.0], &"I".repeat(30));
    select(&mut s, story, 0..30);
    run(&mut s, "type.char", json!({"size": 30, "tracking": 0}));
    select(&mut s, story, 10..20);
    if stroke {
        run(&mut s, "type.char", json!({"fill": "[Paper]", "strokeWeight": 3}));
    }
    let stops = json!([{"location": 0, "color": "#ff0000"}, {"location": 100, "color": "#0000ff"}]);
    run(&mut s, "object.gradient", json!({"stops": stops, "target": if stroke { "stroke" } else { "fill" }}));
    (s, frame, story)
}

/// Red, green and blue of the page over white, on screen and as the PDF shows it.
fn pictures(s: &Session) -> [Vec<[u8; 3]>; 2] {
    let page = designcraft_render::Renderer::new().render_page(doc(s), &s.cache, 0, 1.0, false, &Default::default()).unwrap();
    let screen = (0..60).flat_map(|y| (0..300).map(move |x| (x, y))).map(|(x, y)| page.pixel(x, y)).map(|[r, g, b, _]| [r, g, b]).collect();
    let pdf = designcraft_pdf::export_pdf(doc(s), &s.cache, &Default::default()).unwrap();
    let pdf = designcraft_render::render_pdf_page(&pdf, 0, 300).unwrap();
    let white = |c: u8, a: u8| c + (255 - a);
    let pdf = pdf.data().iter().take(300 * 60).map(|p| [white(p.r, p.a), white(p.g, p.a), white(p.b, p.a)]).collect();
    [screen, pdf]
}

/// The red and the blue of the first and of the last column with ink that is no grey.
fn ends(picture: &[[u8; 3]]) -> [(u8, u8); 2] {
    let strong =
        |x: usize| (0..60).map(|y| picture[y * 300 + x]).filter(|[r, g, b]| r.abs_diff(*b) > 90 && *g < 50).max_by_key(|[r, _, b]| r.abs_diff(*b));
    let columns: Vec<[u8; 3]> = (0..300).filter_map(strong).collect();
    [columns.first(), columns.last()].map(|c| c.map_or((0, 0), |[r, _, b]| (*r, *b)))
}

/// Fitted to the letters, the first is red and the last blue, on the fill as on the stroke, on screen as in PDF; across the
/// frame again, neither is.
#[test]
fn a_fitted_text_gradient_shows_all_its_colours_on_screen_and_in_pdf() {
    for stroke in [false, true] {
        let (mut s, ..) = page(stroke);
        let target = if stroke { "stroke" } else { "fill" };
        for (fit, whole) in [("selection", true), ("frame", false)] {
            run(&mut s, "type.gradient", json!({"fit": fit, "target": target}));
            for (picture, what) in pictures(&s).iter().zip(["screen", "pdf"]) {
                let [(r0, b0), (r1, b1)] = ends(picture);
                let all = r0 > 190 && b0 < 90 && r1 < 90 && b1 > 190;
                assert_eq!(all, whole, "{what}, {target}, {fit}: red {r0} blue {b0} to red {r1} blue {b1}");
            }
        }
    }
}

/// A gradient on text stays where it shows when the text becomes outlines, and goes along when its frame is scaled.
#[test]
fn a_text_gradient_survives_create_outlines_and_scaling() {
    for fitted in [false, true] {
        let (mut s, frame, story) = page(false);
        if fitted {
            run(&mut s, "type.gradient", json!({"fit": "selection"}));
        }
        let [before, _] = pictures(&s);
        run(&mut s, "selection.set", json!({"ids": [frame.0]}));
        run(&mut s, "type.createOutlines", json!({}));
        let [after, _] = pictures(&s);
        let differ = before.iter().zip(&after).filter(|(a, b)| a.iter().zip(*b).any(|(a, b)| a.abs_diff(*b) > 40)).count();
        assert!(differ < 30, "fitted {fitted}: {differ} pixels differ");

        if fitted {
            run(&mut s, "edit.undo", json!({}));
            run(&mut s, "transform.scale", json!({"ids": [frame.0], "sx": 1.5, "sy": 1.5}));
            select(&mut s, story, 10..20);
            let scaled = vector(&s, story, 12, false).unwrap();
            run(&mut s, "type.gradient", json!({"fit": "selection"}));
            let fits = vector(&s, story, 12, false).unwrap();
            assert!((scaled[0] - fits[0]).abs() < 0.5 && (scaled[2] - fits[2]).abs() < 0.5, "{scaled:?}, the letters are at {fits:?}");
        }
    }
}

/// What can't be placed is refused and changes nothing: a caret, text in a table cell, a drag of no length, and a fit of
/// text without a gradient.
#[test]
fn a_text_gradient_without_a_place_changes_nothing() {
    let mut s = Session::new();
    run(&mut s, "file.new", json!({}));
    let (_, story) = text_frame(&mut s, [36.0, 36.0, 300.0, 200.0], "hello world");
    let drag = json!({"from": [40, 50], "to": [90, 50]});
    let refuse = |s: &mut Session, p: &Value, why: &str| {
        let (before, steps) = (s.doc().unwrap().doc.clone(), undo_len(s));
        let error = s.execute("type.gradient", p).unwrap_err().to_string();
        assert!(error.contains(why), "{p}: {error}");
        assert!(Arc::ptr_eq(&before, &s.doc().unwrap().doc) && undo_len(s) == steps, "{p}");
    };
    select(&mut s, story, 4..4);
    refuse(&mut s, &drag, "select the text first");
    refuse(&mut s, &json!({"fit": "selection"}), "select the text first");
    select(&mut s, story, 0..5);
    refuse(&mut s, &json!({"from": [10, 10], "to": [10, 10]}), "from and to are the same point");
    refuse(&mut s, &json!({"fit": "selection"}), "the range has no gradient fill");
    select(&mut s, story, 11..11);
    run(&mut s, "table.insert", json!({"rows": 1, "cols": 1}));
    run(&mut s, "text.insert", json!({"text": "cell", "raw": true}));
    for _ in 0..4 {
        run(&mut s, "text.move", json!({"dir": "left", "extend": true}));
    }
    refuse(&mut s, &drag, "table cells");
}
