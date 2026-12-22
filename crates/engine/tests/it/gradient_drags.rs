//! One drag of a gradient tool, or one gradient, across several objects and across the pieces of a compound path.

use designcraft_color::GradientKind;
use designcraft_color::swatch::resolve_gradient;
use designcraft_doc::{Document, Fill, ItemId};
use designcraft_engine::Session;
use designcraft_geom::{Affine, Point};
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

fn shape(s: &mut Session, spread: usize, x: f64) -> u64 {
    run(s, "frame.create", json!({"spread": spread, "rect": [x, 50, x + 60.0, 90], "content": "unassigned"}))["id"].as_u64().unwrap()
}

fn paint(d: &Document, id: u64, stroke: bool) -> Fill {
    let it = d.item(ItemId(id)).unwrap();
    if stroke { it.stroke.as_fill() } else { it.fill.clone() }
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
    fn one_in(&mut self, n: u32) -> bool {
        self.unit() * f64::from(n) < 1.0
    }
    fn point(&mut self) -> Point {
        Point::new(self.within(0.0, 500.0), self.within(0.0, 500.0))
    }
    /// Turned, stretched, slanted, mirrored and moved.
    fn placement(&mut self) -> Affine {
        let mirror = if self.one_in(3) { -1.0 } else { 1.0 };
        Affine::translate((self.within(-90.0, 90.0), self.within(-90.0, 90.0)))
            * Affine::rotate(self.within(0.0, 6.0))
            * Affine::new([1.0, 0.0, self.within(-0.8, 0.8), 1.0, 0.0, 0.0])
            * Affine::scale_non_uniform(self.within(0.4, 2.0) * mirror, self.within(0.4, 2.0))
    }
}

/// How far along its colours a gradient is at `q`, as an object with bounds `b` paints it, both in the object's space.
fn progress(fill: &Fill, radial: bool, b: designcraft_geom::Rect, q: Point) -> f64 {
    if radial {
        let (c, rx, ry) = fill.radial_ellipse(b);
        ((q.x - c.x) / rx).hypot((q.y - c.y) / ry)
    } else {
        let (a, b) = fill.linear_axis(b);
        (q - a).dot(b - a) / (b - a).hypot2()
    }
}

/// Generated: objects placed anyhow, some in groups, some locked, some on the other spread, some without a gradient, take
/// one drag on the fill or the stroke. The model is the drag itself: a point of the spread is as far along the gradient as
/// it is along the drag, whichever object is there. The rest stays as it was.
#[test]
fn one_drag_is_one_gradient_across_whatever_it_is_for() {
    let mut r = Rng(13);
    for case in 0..60 {
        let mut s = Session::new();
        run(&mut s, "file.new", json!({"pages": 2, "facingPages": false}));
        let radial = case % 3 == 2;
        let target = if r.one_in(2) { "stroke" } else { "fill" };
        let (mut selected, mut on, mut off, mut locked, mut elsewhere) = (vec![], vec![], vec![], 0, 0);
        for i in 0..5 {
            let spread = usize::from(r.one_in(4));
            let a = shape(&mut s, spread, 70.0 * f64::from(i));
            let grouped = r.one_in(3).then(|| shape(&mut s, spread, 70.0 * f64::from(i)));
            let mut ids = vec![a];
            ids.extend(grouped);
            // One without a gradient takes the default one, which is linear.
            if radial || !r.one_in(3) {
                run(&mut s, "object.gradient", json!({"ids": ids, "target": target, "kind": if radial { "radial" } else { "linear" }}));
            }
            let mut top = a;
            let mut places: Vec<(u64, Affine)> = ids.iter().map(|id| (*id, r.placement())).collect();
            if grouped.is_some() {
                top = run(&mut s, "object.group", json!({"ids": ids}))["id"].as_u64().unwrap();
                places.push((top, r.placement()));
            }
            s.edit(|d, _| {
                places.iter().for_each(|(id, xf)| d.item_mut(ItemId(*id)).unwrap().xf = *xf);
                Ok(())
            })
            .unwrap();
            let is_locked = r.one_in(4);
            if is_locked {
                run(&mut s, "object.lock", json!({"ids": [top]}));
            }
            selected.push(top);
            if spread == 1 {
                elsewhere += 1;
            } else if is_locked {
                locked += 1;
            }
            let list = if spread == 1 || is_locked { &mut off } else { &mut on };
            list.extend(ids);
        }
        let before = doc(&s).clone();
        let steps = undo_len(&s);
        let (from, to) = (r.point(), r.point());
        let done = run(
            &mut s,
            "object.gradient",
            json!({"ids": selected, "target": target, "from": [from.x, from.y], "to": [to.x, to.y], "spread": {"kind": "doc", "index": 0}}),
        );
        let told = |key: &str| done[key].as_u64().unwrap_or(0);
        assert_eq!((told("locked"), told("otherSpread")), (locked, elsewhere), "case {case}");
        assert_eq!(undo_len(&s), steps + usize::from(!on.is_empty()), "case {case}: one step, or none with nothing to change");
        let d = doc(&s);
        for id in &on {
            let it = d.item(ItemId(*id)).unwrap();
            let xf = d.parent_xf(&d.find(ItemId(*id)).unwrap()) * it.xf;
            let fill = paint(d, *id, target == "stroke");
            let kind = resolve_gradient(&d.swatches, &fill.swatch).unwrap().kind;
            assert_eq!(kind == GradientKind::Radial, radial, "case {case}");
            // A radial one is the drag's at its two ends: between them it is the object's own ellipse.
            let points = if radial { vec![from, to] } else { (0..8).map(|_| r.point()).collect() };
            for p in points {
                let want = if radial { (p - from).hypot() / (to - from).hypot() } else { (p - from).dot(to - from) / (to - from).hypot2() };
                let got = progress(&fill, radial, it.inner_bounds(), xf.inverse() * p);
                assert!((got - want).abs() < 1e-6 * (1.0 + want.abs()), "case {case}, object {id} at {p:?}: {got}, the drag {want}");
            }
            assert_eq!(paint(d, *id, target != "stroke"), paint(&before, *id, target != "stroke"), "case {case}: the other paint");
        }
        for id in &off {
            assert_eq!(d.item(ItemId(*id)), before.item(ItemId(*id)), "case {case}: {id} is left out");
        }
    }
}

/// The colours of the page along `y`, at each of `xs`.
fn colours(s: &Session, y: u32, xs: &[u32]) -> Vec<[u8; 4]> {
    let page = designcraft_render::Renderer::new().render_page(doc(s), &s.cache, 0, 1.0, false, &Default::default()).unwrap();
    xs.iter().map(|x| page.pixel(*x, y)).collect()
}

fn alike(a: &[[u8; 4]], b: &[[u8; 4]]) -> bool {
    a.iter().flatten().zip(b.iter().flatten()).all(|(a, b)| a.abs_diff(*b) <= 2)
}

/// A gradient spans all the pieces of a compound path together, dragged or not, and each piece goes on showing its part
/// of it once the path is released.
#[test]
fn a_compound_path_has_one_gradient_which_its_pieces_keep_when_released() {
    for drag in [None, Some(([20, 60], [180, 90]))] {
        let mut s = Session::new();
        run(&mut s, "file.new", json!({"width": 200, "height": 120, "facingPages": false, "margins": 0}));
        let ids = [20, 120].map(|x| {
            run(&mut s, "frame.create", json!({"rect": [x, 40, x + 60, 80], "content": "unassigned"}))["id"].as_u64().unwrap()
        });
        let one = run(&mut s, "object.makeCompoundPath", json!({"ids": ids}))["id"].clone();
        let stops = json!([{"location": 0, "color": "#ff0000"}, {"location": 100, "color": "#0000ff"}]);
        let mut p = json!({"ids": [one], "stops": stops});
        if let Some((from, to)) = drag {
            (p["from"], p["to"]) = (json!(from), json!(to));
        }
        run(&mut s, "object.gradient", p);
        let at = [25, 50, 75, 125, 150, 175];
        let whole = colours(&s, 60, &at);
        let reds: Vec<u8> = whole.iter().map(|c| c[0]).collect();
        assert!(reds.windows(2).all(|w| w[0] > w[1]), "one run from red to blue, not one for each piece: {reds:?}");

        let pieces = run(&mut s, "object.releaseCompoundPath", json!({"ids": [one]}))["ids"].as_array().unwrap().len();
        assert_eq!(pieces, 2);
        let released = colours(&s, 60, &at);
        assert!(alike(&whole, &released), "{whole:?}, released {released:?}");
    }
}
