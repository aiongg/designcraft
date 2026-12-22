//! `document.hit`: the object and slot a colour dropped at a point lands on. Generated documents are
//! checked against a painter's list: every shape in the order it is painted, the last one under the
//! point winning.

use std::sync::Arc;

use designcraft_doc::anchored::{AnchorAlign, AnchorRelative};
use designcraft_doc::{
    AnchorPosition, AnchoredObject, CellAddr, Content, Document, Fill, Item, ItemId, LayerId, ParaFormat, Shape, SpreadRef, StoryId, Stroke,
};
use designcraft_engine::Session;
use designcraft_engine::compose::{Cache, find_cell_placed};
use designcraft_geom::{Affine, PathData, Point, Rect, Vec2, shapes};
use serde_json::{Value, json};

const SPREAD: SpreadRef = SpreadRef::Doc(0);
/// `document.hit`'s own edge tolerance.
const TOL: f64 = 4.0;

struct Rng(u64);

impl Rng {
    /// SplitMix64: 0 up to `n`, not included.
    fn below(&mut self, n: u64) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        (z ^ (z >> 31)) % n
    }

    fn one_in(&mut self, n: u64) -> bool {
        self.below(n) == 0
    }

    fn rect(&mut self, side: (u64, u64)) -> Rect {
        let (x, y) = (30 + self.below(420), 30 + self.below(600));
        let (w, h) = (side.0 + self.below(side.1 - side.0), side.0 + self.below(side.1 - side.0));
        Rect::new(x as f64, y as f64, (x + w) as f64, (y + h) as f64)
    }
}

/// Builds one document's objects, in stacking order.
struct Build<'a> {
    rng: &'a mut Rng,
    d: &'a mut Document,
    layers: Vec<LayerId>,
}

impl Build<'_> {
    fn dress(&mut self, it: &mut Item) {
        it.layer = self.layers[self.rng.below(self.layers.len() as u64) as usize];
        (it.locked, it.hidden, it.nonprinting) = (self.rng.one_in(9), self.rng.one_in(9), self.rng.one_in(9));
        let weight = if self.rng.one_in(2) { 6.0 } else { 0.0 };
        it.stroke = Stroke { swatch: "[Black]".into(), weight, ..Stroke::default() };
        it.fill = if self.rng.one_in(2) { Fill::swatch("[Black]") } else { Fill::none() };
    }

    fn shape(&mut self, r: Rect) -> Item {
        let mut it = Item::new(ItemId(self.d.alloc()), self.layers[0], Shape::Rectangle, shapes::rectangle(r));
        self.dress(&mut it);
        it
    }

    /// A text frame taken off the spread again, for the caller to put somewhere.
    fn text(&mut self, r: Rect, depth: usize) -> Item {
        // One frame in four is too low for its text, so its last object is overset.
        let r = if self.rng.one_in(4) { Rect { y1: r.y0 + 34.0, ..r } } else { r };
        let (id, sid) = self.d.add_text_frame(SPREAD, r, self.layers[0], &"Some words ".repeat(12), ParaFormat::default()).unwrap();
        for _ in 0..1 + self.rng.below(3) {
            let small = self.rng.rect((22, 60));
            let it = match self.rng.below(4) {
                0 => self.group(small, depth),
                1 if depth > 0 => self.text(Rect { x1: small.x0 + 90.0, y1: small.y0 + 90.0, ..small }, depth - 1),
                _ => self.shape(small),
            };
            let position = match self.rng.below(3) {
                0 => AnchorPosition::Inline { y_offset: -(self.rng.below(12) as f64) },
                1 => AnchorPosition::AboveLine { align: AnchorAlign::Center, space_before: 0.0, space_after: 2.0 },
                _ => AnchorPosition::Custom {
                    x_relative: AnchorRelative::TextFrame,
                    y_relative: AnchorRelative::Anchor,
                    x_offset: self.rng.below(90) as f64 - 30.0,
                    y_offset: self.rng.below(60) as f64 - 30.0,
                    object_point: 0,
                    ref_point: 0,
                    keep_within_column: false,
                    spine_relative: false,
                },
            };
            let st = self.d.story_mut(sid).unwrap();
            let at = [0, st.text.find("words").unwrap(), st.len()][self.rng.below(3) as usize];
            st.insert_object(at, AnchoredObject::new(it, position));
        }
        let mut it = Arc::unwrap_or_clone(self.d.take_item(id).unwrap());
        self.dress(&mut it);
        it
    }

    /// Two or three overlapping members, moved with the group; one group in three shows one state.
    fn group(&mut self, r: Rect, depth: usize) -> Item {
        let mut g = Item::new(ItemId(self.d.alloc()), self.layers[0], Shape::Group, PathData::default());
        self.dress(&mut g);
        let mut items = Vec::new();
        for k in 0..2 + self.rng.below(2) {
            let r = r + Vec2::new(14.0 * k as f64, 9.0 * k as f64);
            let member = if depth > 0 && self.rng.one_in(4) { self.text(r, depth - 1) } else { self.shape(r) };
            items.push(Arc::new(member));
        }
        if self.rng.one_in(3) {
            g.states = (0..items.len()).map(|k| format!("State {k}")).collect();
            g.active_state = self.rng.below(items.len() as u64) as usize;
        }
        g.content = Content::Group { items };
        g.xf = Affine::translate((11.0, -7.0));
        g
    }
}

/// One painted rectangle, in spread space.
#[derive(Debug)]
struct Leaf {
    id: u64,
    rect: Rect,
    weight: f64,
    locked: bool,
    /// The story and index of the anchored object it is or belongs to.
    anchored: Option<(u64, usize)>,
    /// How many texts it is anchored in, one in another.
    texts: usize,
}

/// What is around an object: where its parent space sits, and what it takes from there.
#[derive(Clone, Copy)]
struct Around {
    offset: Vec2,
    locked: bool,
    anchored: Option<(u64, usize)>,
    texts: usize,
}

/// `it` and what is in it as painted, back to front. Every transform is a move. Only the places of
/// anchored objects come from composition.
fn paint(d: &Document, cache: &Cache, it: &Item, around: Around, printing: bool, out: &mut Vec<Leaf>) {
    if it.hidden || printing && it.nonprinting {
        return;
    }
    let [.., x, y] = it.xf.as_coeffs();
    let own = Around { offset: around.offset + Vec2::new(x, y), locked: around.locked || it.locked || d.layer(it.layer).unwrap().locked, ..around };
    if let Content::Group { items } = &it.content {
        for (k, c) in items.iter().enumerate() {
            if it.states.is_empty() || k == it.active_state {
                paint(d, cache, c, own, printing, out);
            }
        }
        return;
    }
    let rect = it.path.bounds().unwrap() + own.offset;
    out.push(Leaf { id: it.id.0, rect, weight: it.stroke.weight, locked: own.locked, anchored: own.anchored, texts: own.texts });
    let Some(tf) = it.text_frame() else { return };
    let cs = cache.get(d, tf.story, None);
    for o in &cs.frame(it.id).unwrap().objects {
        let object = &d.story(tf.story).unwrap().objects[o.index].item;
        let inside = Around { offset: own.offset + o.origin.to_vec2(), anchored: Some((tf.story.0, o.index)), texts: own.texts + 1, ..own };
        paint(d, cache, object, inside, printing, out);
    }
}

/// How far `p` is outside the reach of `leaf`'s edge: its stroke's band and the tolerance round it.
/// Negative on the edge.
fn off_edge(leaf: &Leaf, p: Point) -> f64 {
    let (r, half) = (leaf.rect, leaf.weight / 2.0);
    let to_ring = if r.contains(p) {
        (p.x - r.x0).min(r.x1 - p.x).min(p.y - r.y0).min(r.y1 - p.y) - half
    } else {
        // The stroke's outer corners are square.
        let (dx, dy) = ((r.x0 - p.x).max(p.x - r.x1) - half, (r.y0 - p.y).max(p.y - r.y1) - half);
        dx.max(0.0).hypot(dy.max(0.0))
    };
    to_ring - TOL
}

fn hit(s: &mut Session, p: Point, printing: bool) -> Value {
    s.execute("document.hit", &json!({"at": [p.x, p.y], "printing": printing})).unwrap()
}

#[test]
fn generated_documents_hit_what_is_painted_last_under_the_point() {
    let mut rng = Rng(4238);
    // Every kind of answer has to come up, or the documents test nothing: on the page, in a text, in a
    // text in a text, locked on the page, locked in a text, nothing; and an overset object.
    let mut seen = [0usize; 6];
    let mut overset = 0;
    for round in 0..40 {
        let mut s = Session::new();
        s.execute("file.new", &json!({"pages": 1})).unwrap();
        s.edit(|d, _| {
            let base = d.layers[0].clone();
            for _ in 0..3 {
                let mut layer = base.clone();
                layer.id = LayerId(d.alloc());
                (layer.visible, layer.locked, layer.printable) = (!rng.one_in(6), rng.one_in(6), !rng.one_in(6));
                d.layers.insert(0, layer);
            }
            let layers = d.layers.iter().map(|l| l.id).collect();
            let mut b = Build { rng: &mut rng, d, layers };
            for _ in 0..5 {
                let r = b.rng.rect((60, 200));
                let it = match b.rng.below(4) {
                    0 => b.shape(r),
                    1 => b.group(r, 1),
                    _ => b.text(r, 1),
                };
                b.d.insert_item(SPREAD, it, None)?;
            }
            Ok(())
        })
        .unwrap();
        let d = s.doc().unwrap().doc.clone();
        overset += d
            .stories
            .iter()
            .filter(|(id, st)| {
                let cs = s.cache.get(&d, **id, None);
                cs.frames.iter().map(|f| f.objects.len()).sum::<usize>() < st.objects.len()
            })
            .count();

        for printing in [false, true] {
            // Back to front: the layers from the last, each with its objects in order.
            let mut leaves = Vec::new();
            for layer in d.layers.iter().rev().filter(|l| l.visible && (!printing || l.printable)) {
                for it in d.spread(SPREAD).unwrap().items.iter().filter(|it| it.layer == layer.id) {
                    let around = Around { offset: Vec2::ZERO, locked: false, anchored: None, texts: 0 };
                    paint(&d, &s.cache, it, around, printing, &mut leaves);
                }
            }
            let mut points: Vec<Point> = (0..6).map(|_| rng.rect((20, 40)).origin()).collect();
            for l in &leaves {
                let c = l.rect.center();
                let r = l.rect;
                points.extend([c, Point::new(r.x0, c.y), Point::new(c.x, r.y1 + 1.0), Point::new(r.x1 - 10.0, r.y0 + 10.0)]);
            }
            for p in points {
                // Too close to the end of an edge's reach to say which side of it the point is.
                if leaves.iter().any(|l| off_edge(l, p).abs() < 0.5) {
                    continue;
                }
                let want = leaves.iter().rev().find(|l| l.rect.contains(p) || off_edge(l, p) < 0.0);
                let got = hit(&mut s, p, printing);
                let what = format!("round {round}, printing {printing}, at {p:?}: {got} for {want:?}");
                let Some(l) = want else {
                    assert_eq!(got, json!({"target": null}), "{what}");
                    seen[5] += 1;
                    continue;
                };
                assert_eq!(got["id"], json!(l.id), "{what}");
                if l.locked {
                    assert_eq!((&got["refused"], &got["target"]), (&json!("locked"), &Value::Null), "{what}");
                    seen[if l.texts == 0 { 3 } else { 4 }] += 1;
                    continue;
                }
                assert_eq!(got["slot"], json!(if off_edge(l, p) < 0.0 { "stroke" } else { "fill" }), "{what}");
                match l.anchored {
                    None => assert_eq!(got["target"], json!(l.id), "{what}"),
                    Some((story, index)) => assert_eq!(got["target"], json!({"story": story, "index": index, "id": l.id}), "{what}"),
                }
                seen[l.texts.min(2)] += 1;
            }
        }
    }
    assert!(seen.iter().all(|n| *n > 0) && overset > 0, "every kind of answer comes up: {seen:?}, {overset} overset");
}

/// A 40 pt square, as the anchored object of the tests below.
fn square(d: &mut Document) -> Item {
    let layer = d.default_layer();
    Item::new(ItemId(d.alloc()), layer, Shape::Rectangle, shapes::rectangle(Rect::new(0.0, 0.0, 40.0, 40.0)))
}

/// An object in a table cell is hit where the cell shows it: the part reaching past the cell only
/// while the cell doesn't clip its contents.
#[test]
fn an_object_in_a_table_cell_is_hit_where_the_cell_shows_it() {
    let mut s = Session::new();
    s.execute("file.new", &json!({"pages": 1})).unwrap();
    let r = s.execute("frame.create", &json!({"rect": [36, 36, 336, 500], "content": "text"})).unwrap();
    let (frame, sid) = (r["id"].as_u64().unwrap(), StoryId(r["story"].as_u64().unwrap()));
    s.execute("text.insert", &json!({"text": "Intro"})).unwrap();
    let table = s.execute("table.insert", &json!({"rows": 1, "cols": 2})).unwrap()["table"].as_u64().unwrap();
    let cell = CellAddr { table, row: 0, col: 0 };
    let id = s
        .edit(|d, _| {
            let it = square(d);
            let id = it.id.0;
            let position = AnchorPosition::Custom {
                x_relative: AnchorRelative::Anchor,
                y_relative: AnchorRelative::Anchor,
                x_offset: 125.0,
                y_offset: 0.0,
                object_point: 0,
                ref_point: 0,
                keep_within_column: false,
                spine_relative: false,
            };
            let st = d.text_story_mut(sid, Some(cell)).unwrap();
            st.insert_object(0, AnchoredObject::new(it, position));
            st.rev += 1;
            Ok(id)
        })
        .unwrap();
    for clip in [false, true] {
        s.execute("table.setCell", &json!({"story": sid.0, "table": table, "row": 0, "col": 0, "clipText": clip})).unwrap();
        let (object, shown) = {
            let d = &s.doc().unwrap().doc;
            let cs = s.cache.get(d, sid, None);
            let f = find_cell_placed(&cs, table, 0, 0).unwrap();
            let o = &f.cell.text.frames[0].objects[0];
            let xf = d.text_xf(d.item(ItemId(frame)).unwrap());
            let at = xf * f.text_xf() * Affine::translate(o.origin.to_vec2());
            (o.object.item.bounds_under(at).unwrap(), xf.transform_rect_bbox(f.cell.rect))
        };
        let past = Point::new(object.x1 - 9.0, object.center().y);
        assert!(!shown.contains(past), "the fixture's object reaches past its cell: {object:?} {shown:?}");
        let got = hit(&mut s, past, false);
        assert_eq!(got["id"], json!(if clip { frame } else { id }), "clipped {clip}: {got}");
        if !clip {
            assert_eq!(got["target"], json!({"story": sid.0, "index": 0, "id": id, "table": table, "row": 0, "col": 0}));
        }
    }
}

/// An object in a footnote is hit before the frame, and is named by its note.
#[test]
fn an_object_in_a_footnote_is_hit_before_its_frame() {
    let mut s = Session::new();
    s.execute("file.new", &json!({"pages": 1})).unwrap();
    let r = s.execute("frame.create", &json!({"rect": [36, 36, 336, 500], "content": "text", "text": "Body text"})).unwrap();
    let (frame, sid) = (r["id"].as_u64().unwrap(), StoryId(r["story"].as_u64().unwrap()));
    let (note, id) = s
        .edit(|d, _| {
            let it = square(d);
            let id = it.id.0;
            let st = d.story_mut(sid).unwrap();
            let note = st.insert_note(4, "Note", ParaFormat::default()).unwrap();
            st.note_mut(note).unwrap().text.insert_object(0, AnchoredObject::new(it, AnchorPosition::default()));
            Ok((note, id))
        })
        .unwrap();
    let centre = {
        let d = &s.doc().unwrap().doc;
        let cs = s.cache.get(d, sid, None);
        let n = &cs.frames[0].notes[0];
        let o = &n.text.frames[0].objects[0];
        d.text_xf(d.item(ItemId(frame)).unwrap()) * (n.origin + o.origin.to_vec2() + Vec2::new(20.0, 20.0))
    };
    let got = hit(&mut s, centre, false);
    assert_eq!(got["target"], json!({"story": sid.0, "index": 0, "id": id, "note": note}), "{got}");
}
