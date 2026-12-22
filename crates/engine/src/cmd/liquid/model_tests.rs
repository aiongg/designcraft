//! Page rules against a small model of their own over generated pages: every rule, kind of object, set of pins and
//! place on or beside the page, for several size changes and reference points.
//!
//! The model measures from the page's top left corner before and after the change. There most of what a rule does is
//! independent of where the page lies in its spread and of the point that stays put.

use std::sync::Arc;

use designcraft_doc::{Item, ItemId, LiquidRule, ObjectLiquid, Orientation, ParaFormat, Shape, SpreadRef};
use designcraft_geom::{Affine, PathData, Point, Rect, Vec2, shapes};
use serde_json::{Value, json};

use crate::Session;

const PAGE: (f64, f64) = (600.0, 800.0);

const RULES: [LiquidRule; 6] = [
    LiquidRule::Off,
    LiquidRule::Scale,
    LiquidRule::ReCenter,
    LiquidRule::GuideBased,
    LiquidRule::ObjectBased,
    LiquidRule::ControlledByParent,
];

const SIZES: [(f64, f64); 7] = [(900.0, 800.0), (600.0, 1000.0), (800.0, 600.0), (400.0, 500.0), (1200.0, 1600.0), (601.0, 400.0), (3.0, 4.0)];

#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    Frame,
    Text,
    Ellipse,
    Turned,
    Group,
    /// With a turned member.
    TurnedGroup,
    LevelLine,
}

const KINDS: [Kind; 7] = [Kind::Frame, Kind::Text, Kind::Ellipse, Kind::Turned, Kind::Group, Kind::TurnedGroup, Kind::LevelLine];

/// Boxes from the page's corner. Upright liquid guides are at 200 and 450, a level one at 300; a locked one is at 320.
const PLACES: [[f64; 4]; 10] = [
    [100.0, 250.0, 300.0, 350.0],
    [330.0, 400.0, 430.0, 480.0],
    [260.0, 100.0, 380.0, 200.0],
    [-40.0, 500.0, 60.0, 580.0],
    [560.0, 760.0, 700.0, 860.0],
    [-120.0, 310.0, -20.0, 360.0],
    [600.0, 100.0, 660.0, 160.0],
    [210.0, -90.0, 320.0, -30.0],
    [700.0, 900.0, 760.0, 950.0],
    [60.0, 620.0, 61.0, 621.0],
];

struct Made {
    id: ItemId,
    kind: Kind,
    pins: ObjectLiquid,
    /// Its box from the page's corner, before.
    was: Rect,
}

/// The pins and resize settings numbered `n`; every 64 in a row are all of them.
fn pins(n: usize) -> ObjectLiquid {
    let on = |bit: usize| (n >> bit) & 1 == 1;
    ObjectLiquid { resize_width: on(0), resize_height: on(1), pin_top: on(2), pin_bottom: on(3), pin_left: on(4), pin_right: on(5) }
}

fn make(s: &mut Session, spread: usize, corner: f64, kind: Kind, place: [f64; 4]) -> ItemId {
    let r = Rect::new(place[0] + corner, place[1], place[2] + corner, place[3]);
    s.edit(|d, _| {
        let layer = d.default_layer();
        let sr = SpreadRef::Doc(spread);
        if kind == Kind::Text {
            return Ok(d.add_text_frame(sr, r, layer, "Text", ParaFormat::default())?.0);
        }
        let mut item = |shape: Shape, path: PathData| Item::new(ItemId(d.alloc()), layer, shape, path);
        let c = r.center();
        let it = match kind {
            Kind::Frame | Kind::Text => item(Shape::Rectangle, shapes::rectangle(r)),
            Kind::Ellipse => item(Shape::Oval, shapes::ellipse(r)),
            Kind::Turned => {
                let mut it = item(Shape::Rectangle, shapes::rectangle(r));
                it.xf = Affine::rotate_about(0.4, c);
                it
            }
            Kind::LevelLine => item(Shape::GraphicLine, shapes::line(Point::new(r.x0, c.y), Point::new(r.x1, c.y))),
            Kind::Group | Kind::TurnedGroup => {
                let mut left = item(Shape::Rectangle, shapes::rectangle(Rect::new(r.x0, r.y0, r.x0 + r.width() / 3.0, r.y1)));
                let right = item(Shape::Rectangle, shapes::rectangle(Rect::new(r.x1 - r.width() / 3.0, r.y0, r.x1, c.y)));
                if kind == Kind::TurnedGroup {
                    left.xf = Affine::rotate_about(0.4, left.path.bounds().unwrap_or(r).center());
                }
                let mut group = item(Shape::Group, Default::default());
                group.content = designcraft_doc::Content::Group { items: vec![Arc::new(left), Arc::new(right)] };
                group
            }
        };
        Ok(d.insert_item(sr, it, None)?)
    })
    .unwrap()
}

/// One axis of the model: the page's old and new length.
#[derive(Clone, Copy)]
struct Side {
    old: f64,
    new: f64,
}

/// Where a box goes along one axis: its size, and what of it goes where.
#[derive(Clone, Copy, Debug)]
struct Goal {
    size: f64,
    hold: Hold,
}

#[derive(Clone, Copy, Debug)]
enum Hold {
    Start(f64),
    End(f64),
    Middle(f64),
}

impl Goal {
    /// The box with this goal and size `size`.
    fn placed(self, size: f64) -> (f64, f64) {
        match self.hold {
            Hold::Start(at) => (at, at + size),
            Hold::End(at) => (at - size, at),
            Hold::Middle(at) => (at - size / 2.0, at + size / 2.0),
        }
    }
}

/// The spec's rules 11 to 13 for the edges `lo` and `hi`.
fn goal(rule: LiquidRule, page: Side, (lo, hi): (f64, f64), guides: &[f64], (pin_lo, pin_hi, resizes): (bool, bool, bool)) -> Goal {
    let (size, k) = (hi - lo, page.new / page.old);
    let middle = (lo + hi) / 2.0;
    let gap = page.old - hi;
    let (wanted, hold) = if rule == LiquidRule::GuideBased {
        let crossed = guides.iter().any(|g| lo < *g && *g < hi);
        (if crossed { size * k } else { size }, Hold::Middle(middle * k))
    } else {
        let grown = if resizes { size * k } else { size };
        match (pin_lo, pin_hi) {
            (true, true) => {
                let between = page.new - gap - lo;
                (if resizes { between } else { size }, Hold::Middle(lo + between / 2.0))
            }
            (true, false) => (grown, Hold::Start(lo)),
            (false, true) => (grown, Hold::End(page.new - gap)),
            (false, false) => (grown, Hold::Middle(middle * k)),
        }
    };
    // Never flat or turned inside out, unless it was flat.
    Goal { size: if wanted < 0.01 { size } else { wanted }, hold }
}

fn on_page(b: Rect) -> bool {
    let meets = |lo: f64, hi: f64, page: f64| lo < page - 1e-6 && hi > 1e-6;
    meets(b.x0, b.x1, PAGE.0) && meets(b.y0, b.y1, PAGE.1)
}

/// Where an object beside the page goes along one axis; `carried` is how far the resize itself moved the page's objects.
fn beside((lo, hi): (f64, f64), page: Side, carried: f64) -> (f64, f64) {
    let by = if hi <= 1e-6 {
        0.0
    } else if lo >= page.old - 1e-6 {
        page.new - page.old
    } else {
        carried
    };
    (lo + by, hi + by)
}

/// The object's box from the new page's corner.
fn expected(rule: LiquidRule, o: &Made, (x, y): (Side, Side), carried: (f64, f64)) -> Rect {
    let b = o.was;
    if rule == LiquidRule::Off {
        return b + Vec2::new(carried.0, carried.1);
    }
    let build = |(x0, x1): (f64, f64), (y0, y1): (f64, f64)| Rect::new(x0, y0, x1, y1);
    if !on_page(b) {
        return build(beside((b.x0, b.x1), x, carried.0), beside((b.y0, b.y1), y, carried.1));
    }
    if matches!(rule, LiquidRule::Scale | LiquidRule::ReCenter) {
        let k = if rule == LiquidRule::Scale { (x.new / x.old).min(y.new / y.old) } else { 1.0 };
        // Objects are scaled by the page's factor, or by the one that leaves their shorter side visible.
        let own = [b.width(), b.height()].into_iter().filter(|side| *side >= 0.01).map(|side| 0.01 / side).fold(k, f64::max);
        let along = |lo: f64, hi: f64, page: Side| {
            let size = (hi - lo) * own;
            Goal { size, hold: Hold::Middle(page.new / 2.0 + ((lo + hi) / 2.0 - page.old / 2.0) * k) }.placed(size)
        };
        return build(along(b.x0, b.x1, x), along(b.y0, b.y1, y));
    }
    let l = o.pins;
    let across = goal(rule, x, (b.x0, b.x1), &[200.0, 450.0], (l.pin_left, l.pin_right, l.resize_width));
    let down = goal(rule, y, (b.y0, b.y1), &[300.0], (l.pin_top, l.pin_bottom, l.resize_height));
    if matches!(o.kind, Kind::Ellipse | Kind::Turned | Kind::TurnedGroup) {
        let k = (across.size / b.width()).min(down.size / b.height());
        let k = k.max(0.01 / b.width()).max(0.01 / b.height());
        return build(across.placed(b.width() * k), down.placed(b.height() * k));
    }
    build(across.placed(across.size), down.placed(if o.kind == Kind::LevelLine { 0.0 } else { down.size }))
}

/// The document pages 1 to 3 are facing pages; the rules run on page `on` (1-based).
fn open(on: usize) -> (Session, Vec<Made>) {
    let mut s = Session::new();
    s.execute("file.new", &json!({"pages": 3, "facingPages": true, "width": PAGE.0, "height": PAGE.1})).unwrap();
    let (si, pi) = s.doc().unwrap().doc.page_loc(on - 1).unwrap();
    let corner = s.doc().unwrap().doc.spreads[si].pages[pi].x;
    for (orientation, at, liquid) in
        [("vertical", 200.0, true), ("vertical", 450.0, true), ("horizontal", 300.0, true), ("vertical", 320.0, true), ("vertical", 120.0, false)]
    {
        let position = if orientation == "vertical" { at + corner } else { at };
        s.execute("guide.add", &json!({"spread": si, "page": pi, "orientation": orientation, "position": position, "liquid": liquid})).unwrap();
    }
    s.edit(|d, _| {
        Arc::make_mut(&mut d.spreads[si]).pages[pi].guides[3].locked = true;
        Ok(())
    })
    .unwrap();
    let mut made = Vec::new();
    for kind in KINDS {
        for place in PLACES {
            let id = make(&mut s, si, corner, kind, place);
            let d = &s.doc().unwrap().doc;
            let was = d.item(id).unwrap().bounds();
            if d.spreads[si].page_at_x(was.center().x) == Some(pi) {
                made.push(Made { id, kind, pins: pins(0), was: was - Vec2::new(corner, 0.0) });
            }
        }
    }
    (s, made)
}

/// Gives the objects the next pins, and some of them a lock or none of them shown, which changes nothing.
fn dress(s: &mut Session, made: &mut [Made], seed: usize) {
    s.edit(|d, _| {
        for (n, o) in made.iter_mut().enumerate() {
            o.pins = pins(n * 5 + seed * 11);
            let it = d.item_mut(o.id).unwrap();
            it.liquid = Some(o.pins);
            (it.locked, it.hidden) = (n % 3 == 1, n % 4 == 2);
        }
        Ok(())
    })
    .unwrap();
}

fn check(s: &mut Session, made: &[Made], (on, rule): (usize, LiquidRule), size: (f64, f64), anchor: usize) -> usize {
    let case = format!("page {on}, {rule:?}, {size:?}, reference point {anchor}");
    let result: Value = s.execute("layout.pageSize", &json!({"pages": [on], "width": size.0, "height": size.1, "anchor": anchor})).unwrap();
    let d = s.doc().unwrap().doc.clone();
    let (si, pi) = d.page_loc(on - 1).unwrap();
    let page = &d.spreads[si].pages[pi];
    let (x, y) = (Side { old: PAGE.0, new: size.0 }, Side { old: PAGE.1, new: size.1 });
    let carried = ((anchor % 3) as f64 / 2.0 * (x.new - x.old), (anchor / 3) as f64 / 2.0 * (y.new - y.old));
    // The parent page these pages follow has the Scale rule.
    let effective = if rule == LiquidRule::ControlledByParent { LiquidRule::Scale } else { rule };
    let (mut moved, mut resized) = (0, 0);
    for o in made {
        let is = d.item(o.id).unwrap().bounds() - Vec2::new(page.x, 0.0);
        let want = expected(effective, o, (x, y), carried);
        let off = [is.x0 - want.x0, is.y0 - want.y0, is.x1 - want.x1, is.y1 - want.y1].into_iter().fold(0.0, |m: f64, v| m.max(v.abs()));
        assert!(off < 1e-6, "{case}: {:?} with {:?} from {:?} is at {is:?}, not {want:?}", o.kind, o.pins, o.was);
        if (want.width() - o.was.width()).abs().max((want.height() - o.was.height()).abs()) > 1e-4 {
            resized += 1;
        } else if (want.x0 - o.was.x0 - carried.0).abs().max((want.y0 - o.was.y0 - carried.1).abs()) > 1e-4 {
            moved += 1;
        }
    }
    let mut guides_moved = 0;
    for (g, (was, follows)) in page.guides.iter().zip([(200.0, true), (450.0, true), (300.0, true), (320.0, false), (120.0, false)]) {
        let upright = g.orientation == Orientation::Vertical;
        let (side, carried, is) = if upright { (x, carried.0, g.position - page.x) } else { (y, carried.1, g.position) };
        let k = (x.new / x.old).min(y.new / y.old);
        let want = match effective {
            _ if !follows => was + carried,
            LiquidRule::Off | LiquidRule::ControlledByParent => was + carried,
            LiquidRule::Scale => side.new / 2.0 + (was - side.old / 2.0) * k,
            LiquidRule::ReCenter => was + (side.new - side.old) / 2.0,
            LiquidRule::GuideBased | LiquidRule::ObjectBased => was * side.new / side.old,
        };
        assert!((is - want).abs() < 1e-6, "{case}: the guide at {was} is at {is}, not {want}");
        guides_moved += usize::from((want - was - carried).abs() > 1e-4);
    }
    if effective == LiquidRule::Off {
        assert!(result.get("adapted").is_none(), "{case}: {result}");
    } else {
        assert_eq!(result["adapted"], json!({"pages": 1, "moved": moved, "resized": resized, "guidesMoved": guides_moved}), "{case}");
    }
    made.len()
}

#[test]
fn objects_and_guides_follow_the_model() {
    let mut checked = 0;
    for on in [1, 2, 3] {
        let (mut s, mut made) = open(on);
        let parent = s.doc().unwrap().doc.parents[0].id.0;
        for page in [0, 1] {
            s.execute("liquid.pageRule", &json!({"rule": "scale", "parent": parent, "page": page})).unwrap();
        }
        for (r, rule) in RULES.into_iter().enumerate() {
            s.execute("liquid.pageRule", &json!({"rule": rule, "pages": [on]})).unwrap();
            for (n, size) in SIZES.into_iter().enumerate() {
                for anchor in [0, 2, 4, 7] {
                    dress(&mut s, &mut made, r + n * 4 + anchor);
                    checked += check(&mut s, &made, (on, rule), size, anchor);
                    s.execute("edit.undo", &json!({})).unwrap();
                }
            }
        }
    }
    assert!(checked > 15_000, "{checked} objects checked");
}
