//! Find/Change › Object by color, on generated documents checked against a plain model of what each object, run and
//! style is given, and on the cases that model leaves out.

use std::sync::Arc;

use designcraft_doc::color::{Color, Gradient, GradientKind, GradientStop, Swatch, SwatchValue};
use designcraft_doc::{
    AnchoredObject, CellStroke, CellStyle, CharAttrs, CharacterStyle, Document, Fill, Item, ItemId, ObjectStyle, ParaAttrs, ParagraphStyle, StoryId,
    Stroke, StyleKind, SwatchSite, TableStyle,
};
use designcraft_engine::Session;
use proptest::prelude::*;
use serde_json::{Value, json};

const BRAND: &str = "Brand";
const ACCENT: &str = "Accent";
const TINT: &str = "Brand 40%";
const UNNAMED: &str = "R=10 G=20 B=30";
const SWEEP: &str = "Sweep";
const NONE: &str = "[None]";
/// What the generated documents use and look for.
const PALETTE: [&str; 6] = [BRAND, ACCENT, TINT, UNNAMED, SWEEP, NONE];

fn doc_mut(s: &mut Session) -> &mut Document {
    Arc::make_mut(&mut s.doc_mut().unwrap().doc)
}

/// A new document with the palette, in which nothing else has a color of it.
fn session() -> Session {
    let mut s = Session::new();
    new_document(&mut s);
    s
}

fn new_document(s: &mut Session) {
    s.execute("file.new", &json!({})).unwrap();
    let d = doc_mut(s);
    let stops =
        vec![GradientStop { swatch: Some(BRAND.into()), ..GradientStop::new(0.0, Color::rgb(1.0, 0.0, 0.0)) }, GradientStop::new(1.0, Color::WHITE)];
    d.swatches.extend([
        Swatch::color(BRAND, Color::rgb(1.0, 0.0, 0.0)),
        Swatch::color(ACCENT, Color::rgb(0.0, 0.0, 1.0)),
        Swatch { value: SwatchValue::Tint { base: BRAND.into(), tint: 0.4 }, ..Swatch::color(TINT, Color::WHITE) },
        Swatch { hidden: true, ..Swatch::color(UNNAMED, Color::rgb(0.04, 0.08, 0.12)) },
        Swatch { value: SwatchValue::Gradient { gradient: Gradient { kind: GradientKind::Linear, stops } }, ..Swatch::color(SWEEP, Color::WHITE) },
    ]);
    d.settings.new_object.fill = "[Black]".into();
    d.settings.new_object.stroke = "[Black]".into();
    for o in &mut d.styles_mut().object {
        (o.fill, o.stroke) = (None, None);
    }
    for p in &mut d.styles_mut().paragraph {
        p.chars.fill = None;
    }
}

/// Characters given a fill of their own or not, and an underline in a color or not.
#[derive(Clone, Debug, PartialEq)]
struct Run {
    fill: Option<usize>,
    underline: Option<usize>,
}

#[derive(Clone, Debug, PartialEq)]
struct Object {
    fill: usize,
    fill_tint: bool,
    stroke: usize,
    weight: bool,
    shadow: usize,
    shadow_on: bool,
    locked: bool,
    /// It has the object style `Box`.
    boxed: bool,
    /// The paragraphs of its text: whether they have the style `Heads`, and two runs.
    text: Vec<(bool, [Run; 2])>,
}

#[derive(Clone, Debug, PartialEq)]
struct Model {
    objects: Vec<Object>,
    heads: Option<usize>,
    boxes: Option<usize>,
    new_object: usize,
}

#[derive(Clone, Copy, Debug)]
struct Look {
    objects: bool,
    text: bool,
    styles: bool,
    defaults: bool,
}

fn swatch() -> impl Strategy<Value = usize> {
    prop_oneof![3 => Just(0usize), 2 => 0..PALETTE.len()]
}

fn run() -> impl Strategy<Value = Run> {
    (prop::option::of(swatch()), prop::option::of(swatch())).prop_map(|(fill, underline)| Run { fill, underline })
}

fn object() -> impl Strategy<Value = Object> {
    let paint = (swatch(), any::<bool>(), swatch(), any::<bool>(), swatch(), any::<bool>());
    let text = prop::collection::vec((any::<bool>(), [run(), run()]), 0..3);
    (paint, prop::bool::weighted(0.2), any::<bool>(), text).prop_map(|((fill, fill_tint, stroke, weight, shadow, shadow_on), locked, boxed, text)| {
        Object { fill, fill_tint, stroke, weight, shadow, shadow_on, locked, boxed, text }
    })
}

fn model() -> impl Strategy<Value = Model> {
    (prop::collection::vec(object(), 1..4), prop::option::of(swatch()), prop::option::of(swatch()), swatch())
        .prop_map(|(objects, heads, boxes, new_object)| Model { objects, heads, boxes, new_object })
}

fn look() -> impl Strategy<Value = Look> {
    (any::<bool>(), any::<bool>(), any::<bool>(), any::<bool>()).prop_map(|(objects, text, styles, defaults)| Look {
        objects,
        text,
        styles,
        defaults,
    })
}

const TEXT: &str = "aabb";

/// The document of `m`: its frames in order, with the story of each that has text.
fn build(m: &Model) -> (Session, Vec<(ItemId, StoryId)>) {
    let mut s = session();
    let mut frames = Vec::new();
    for (i, o) in m.objects.iter().enumerate() {
        let x = 36.0 + 70.0 * i as f64;
        let text = vec![TEXT; o.text.len()].join("\n");
        let r = s.execute("frame.create", &json!({"rect": [x, 36.0, x + 60.0, 236.0], "content": "text", "text": text})).unwrap();
        frames.push((ItemId(r["id"].as_u64().unwrap()), StoryId(r["story"].as_u64().unwrap())));
    }
    s.execute("style.paragraph.create", &json!({"name": "Heads"})).unwrap();
    s.execute("selection.set", &json!({"ids": []})).unwrap();
    let d = doc_mut(&mut s);
    let name = |i: usize| PALETTE[i].to_string();
    d.settings.new_object.fill = name(m.new_object);
    d.styles_mut().paragraph.iter_mut().find(|p| p.name == "Heads").unwrap().chars.fill = m.heads.map(name);
    d.styles_mut().object.push(ObjectStyle { name: "Box".into(), fill: m.boxes.map(|b| Fill::swatch(PALETTE[b])), ..ObjectStyle::default() });
    for (o, (id, sid)) in m.objects.iter().zip(&frames) {
        let it = d.item_mut(*id).unwrap();
        it.fill = Fill { tint: if o.fill_tint { 0.4 } else { 1.0 }, ..Fill::swatch(PALETTE[o.fill]) };
        it.stroke = Stroke { swatch: name(o.stroke), weight: if o.weight { 2.0 } else { 0.0 }, ..Stroke::default() };
        it.effects.drop_shadow.color = name(o.shadow);
        it.effects.drop_shadow.on = o.shadow_on;
        it.locked = o.locked;
        it.object_style = if o.boxed { "Box".into() } else { String::new() };
        let st = d.story_mut(*sid).unwrap();
        for (k, (heads, runs)) in o.text.iter().enumerate() {
            st.paras[k].style = if *heads { "Heads".into() } else { String::new() };
            for (j, run) in runs.iter().enumerate() {
                let at = k * (TEXT.len() + 1) + j * 2;
                st.format_chars(at..at + 2, |f| {
                    f.over.fill = run.fill.map(name);
                    f.over.underline = Some(run.underline.is_some());
                    f.over.underline_color = run.underline.map(name);
                });
            }
        }
    }
    (s, frames)
}

fn index(name: &str) -> usize {
    PALETTE.iter().position(|p| *p == name).unwrap()
}

/// What the document gives everything `m` has, read back.
fn read(d: &Document, m: &Model, frames: &[(ItemId, StoryId)]) -> Model {
    let objects = m.objects.iter().zip(frames).map(|(o, (id, sid))| {
        let it = d.item(*id).unwrap();
        let st = d.story(*sid).unwrap();
        let run = |at: usize| {
            let (_, f) = st.runs().find(|(r, _)| r.contains(&at)).unwrap();
            Run { fill: f.over.fill.as_deref().map(index), underline: f.over.underline_color.as_deref().map(index) }
        };
        Object {
            fill: index(&it.fill.swatch),
            fill_tint: it.fill.tint < 1.0,
            stroke: index(&it.stroke.swatch),
            weight: it.stroke.weight > 0.0,
            shadow: index(&it.effects.drop_shadow.color),
            shadow_on: it.effects.drop_shadow.on,
            locked: it.locked,
            boxed: it.object_style == "Box",
            text: o.text.iter().enumerate().map(|(k, (heads, _))| (*heads, [run(k * 5), run(k * 5 + 2)])).collect(),
        }
    });
    Model {
        objects: objects.collect(),
        heads: d.styles.para("Heads").unwrap().chars.fill.as_deref().map(index),
        boxes: d.styles.object.iter().find(|o| o.name == "Box").unwrap().fill.as_ref().map(|f| index(&f.swatch)),
        new_object: index(&d.settings.new_object.fill),
    }
}

#[derive(Debug, Default, PartialEq)]
struct Counts {
    objects: u64,
    text: u64,
    styles: u64,
    defaults: u64,
}

/// Puts `to` for `from` in `m`: what is found, what is changed, and how many uses were left for a lock or a gradient.
fn change(m: &mut Model, look: Look, from: usize, to: usize) -> (Counts, Counts, u64, u64) {
    let (mut found, mut changed, mut locked, mut gradient) = (Counts::default(), Counts::default(), 0, 0);
    let none = PALETTE[from] == NONE;
    let to_gradient = PALETTE[to] == SWEEP;
    // Text is searched before anything changes for `found`, and after the styles have changed for `changed`.
    let text = |m: &Model| -> Vec<(usize, usize, Vec<(usize, bool, bool)>)> {
        let mut out = Vec::new();
        for (i, o) in m.objects.iter().enumerate() {
            for (k, (heads, runs)) in o.text.iter().enumerate() {
                let hit = |r: &Run| (r.fill.or(m.heads.filter(|_| *heads)) == Some(from), r.underline == Some(from) && !none);
                let hits: Vec<_> = runs.iter().enumerate().map(|(j, r)| (j, hit(r).0, hit(r).1)).filter(|(_, f, u)| *f || *u).collect();
                if !hits.is_empty() {
                    out.push((i, k, hits));
                }
            }
        }
        out
    };
    if look.text {
        found.text = text(m).len() as u64;
    }
    if look.styles {
        let box_changes = m.boxes == Some(from);
        for style in [&mut m.heads, &mut m.boxes] {
            if *style == Some(from) {
                *style = Some(to);
                found.styles += 1;
                changed.styles += 1;
            }
        }
        // Objects of the style that still have its fill follow when they are not searched themselves.
        if !look.objects && box_changes {
            for o in m.objects.iter_mut().filter(|o| o.boxed && o.fill == from && !o.fill_tint) {
                o.fill = to;
            }
        }
    }
    if look.defaults && m.new_object == from {
        m.new_object = to;
        found.defaults = 1;
        changed.defaults = 1;
    }
    for o in m.objects.iter_mut().filter(|_| look.objects) {
        let shadow = o.shadow_on && o.shadow == from && !none;
        let (fill, stroke) = (o.fill == from, o.weight && o.stroke == from);
        found.objects += u64::from(fill || stroke || shadow);
        if o.locked {
            locked += u64::from(fill || stroke || shadow);
            continue;
        }
        o.fill = if fill { to } else { o.fill };
        o.stroke = if stroke { to } else { o.stroke };
        o.shadow = if shadow && !to_gradient { to } else { o.shadow };
        gradient += u64::from(shadow && to_gradient);
        changed.objects += u64::from(fill || stroke || (shadow && !to_gradient));
    }
    if look.text {
        for (i, k, hits) in text(m) {
            let mut any = false;
            for (j, fill, underline) in &hits {
                let run = &mut m.objects[i].text[k].1[*j];
                if *fill {
                    run.fill = Some(to);
                }
                if *underline && !to_gradient {
                    run.underline = Some(to);
                }
                any |= *fill || (*underline && !to_gradient);
            }
            changed.text += u64::from(any);
            gradient += u64::from(to_gradient && hits.iter().any(|(_, _, underline)| *underline));
        }
    }
    (found, changed, locked, gradient)
}

fn request(look: Look, from: &str) -> Value {
    json!({
        "color": {"swatch": from}, "objects": look.objects, "text": look.text, "styles": look.styles, "defaults": look.defaults,
    })
}

fn with(mut p: Value, extra: Value) -> Value {
    p.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
    p
}

fn find(s: &mut Session, p: &Value) -> Counts {
    let r = s.execute("find.objects", &with(p.clone(), json!({"select": false}))).unwrap();
    let n = |v: &Value| v.as_array().unwrap().len() as u64;
    Counts { objects: n(&r["ids"]) + n(&r["anchored"]), text: n(&r["text"]), styles: n(&r["styles"]), defaults: u64::from(r["defaults"] == true) }
}

fn skipped(r: &Value, reason: &str) -> u64 {
    r["skipped"].as_array().unwrap().iter().find(|s| s["reason"] == reason).map_or(0, |s| s["count"].as_u64().unwrap())
}

/// Find Next until it stops: how many uses of each kind it goes through, and their order.
fn walk(s: &mut Session, p: &Value, most: u64) -> (Counts, Vec<u8>) {
    let (mut n, mut order) = (Counts::default(), Vec::new());
    loop {
        let r = s.execute("find.nextObject", p).unwrap();
        let (count, pass) = match &r {
            Value::Null => return (n, order),
            r if r.get("defaults").is_some() => (&mut n.defaults, 3),
            r if r.get("style").is_some() => (&mut n.styles, 2),
            r if r.get("start").is_some() => (&mut n.text, 1),
            _ => (&mut n.objects, 0),
        };
        *count += 1;
        order.push(pass);
        assert!(order.len() as u64 <= most, "Find Next doesn't wrap: {order:?}");
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(192))]

    #[test]
    fn a_color_is_found_and_changed_wherever_it_is_given(m in model(), look in look(), from in 0..PALETTE.len(), other in 1..PALETTE.len()) {
        let to = (from + other) % PALETTE.len();
        let (mut s, frames) = build(&m);
        let before = Arc::clone(&s.doc().unwrap().doc);
        prop_assert_eq!(&read(&before, &m, &frames), &m, "the document is the one meant");
        let p = request(look, PALETTE[from]);
        let mut after = m.clone();
        let (found, changed, locked, gradient) = change(&mut after, look, from, to);

        prop_assert_eq!(&find(&mut s, &p), &found);
        let all = found.objects + found.text + found.styles + found.defaults;
        let (walked, order) = walk(&mut s, &p, all);
        prop_assert_eq!(&walked, &found, "Find Next goes through what Find All finds");
        prop_assert!(order.is_sorted(), "objects, text, styles, defaults: {:?}", order);

        let steps = s.doc().unwrap().history.undo.len();
        let r = s.execute("find.changeObjects", &with(p.clone(), json!({"change": {"color": {"swatch": PALETTE[to]}}}))).unwrap();
        prop_assert_eq!(&read(&s.doc().unwrap().doc, &m, &frames), &after);
        let n = |k: &str| r["changed"][k].as_u64().unwrap();
        let counted = Counts { objects: n("objects"), text: n("text"), styles: n("styles"), defaults: n("defaults") };
        prop_assert_eq!((&counted, skipped(&r, "locked"), skipped(&r, "gradient")), (&changed, locked, gradient));
        prop_assert_eq!(&s.doc().unwrap().doc.swatches, &before.swatches, "no swatch definition changes");
        if changed == Counts::default() {
            prop_assert!(s.doc().unwrap().history.undo.len() == steps && Arc::ptr_eq(&before, &s.doc().unwrap().doc), "no step without a change");
        } else {
            s.execute("edit.undo", &json!({})).unwrap();
            prop_assert_eq!(&*s.doc().unwrap().doc, &*before, "one undo step");
        }
    }
}

/// A document with `Brand` in every place an item, a text and a style can have it, but for paragraph rules.
fn everywhere() -> Session {
    let mut s = session();
    let r = s.execute("frame.create", &json!({"rect": [36, 36, 300, 400], "content": "text", "text": "one two\nthree"})).unwrap();
    let story = r["story"].as_u64().unwrap();
    s.execute("text.select", &json!({"story": story, "anchor": 13, "focus": 13})).unwrap();
    s.execute("table.insert", &json!({"rows": 2, "cols": 2})).unwrap();
    s.execute("text.select", &json!({"story": story, "anchor": 3, "focus": 3})).unwrap();
    s.execute("footnote.insert", &json!({"text": "note"})).unwrap();
    let a = s.execute("frame.create", &json!({"rect": [320, 36, 360, 76], "content": "unassigned"})).unwrap()["id"].clone();
    let b = s.execute("frame.create", &json!({"rect": [380, 36, 420, 76], "content": "unassigned"})).unwrap()["id"].clone();
    s.execute("object.group", &json!({"ids": [a, b]})).unwrap();
    let d = doc_mut(&mut s);
    // The second frame's twin, anchored in the text as a member of a group.
    let mut group = d.spreads.iter().flat_map(|sp| &sp.items).find(|it| !it.children().is_empty()).map(|it| Item::clone(it)).unwrap();
    let mut next = 900_000;
    fn renumber(it: &mut Item, next: &mut u64) {
        *next += 1;
        it.id = ItemId(*next);
        for child in it.children_mut().into_iter().flatten() {
            renumber(Arc::make_mut(child), next);
        }
    }
    renumber(&mut group, &mut next);
    d.story_mut(StoryId(story)).unwrap().insert_object(0, AnchoredObject::new(group, Default::default()));
    // Colored through and through, the ends of its paragraphs too.
    d.story_mut(StoryId(story)).unwrap().for_each_text_mut(&mut |st| {
        let all = 0..st.len();
        st.format_chars(all, |f| f.over.fill = Some(BRAND.into()));
    });
    // A style of each kind that gives a color.
    let name = || "Colored".to_string();
    let chars = CharAttrs { fill: Some(BRAND.into()), ..CharAttrs::default() };
    let styles = d.styles_mut();
    styles.paragraph.push(ParagraphStyle {
        name: name(),
        based_on: None,
        next_style: None,
        para: ParaAttrs::default(),
        chars: chars.clone(),
        shortcut: String::new(),
    });
    styles.character.push(CharacterStyle { name: name(), based_on: None, chars, shortcut: String::new() });
    styles.object.push(ObjectStyle { name: name(), fill: Some(Fill::swatch(BRAND)), stroke: Some(Stroke::default()), ..ObjectStyle::default() });
    styles.cell.push(CellStyle { name: name(), fill: Some(BRAND.into()), ..CellStyle::default() });
    styles.table.push(TableStyle { name: name(), border: Some(CellStroke::default()), ..TableStyle::default() });
    d.map_swatch_slots(&mut |slot, name| {
        if !matches!(slot.site, SwatchSite::Swatch | SwatchSite::ColorGroup | SwatchSite::Ink | SwatchSite::Paragraph) {
            *name = BRAND.into();
        }
    });
    for id in d.all_items() {
        let it = d.item_mut(id).unwrap();
        it.stroke.weight = 1.0;
        it.effects.drop_shadow.on = true;
    }
    s.execute("selection.set", &json!({"ids": []})).unwrap();
    s
}

#[test]
fn change_all_leaves_the_color_nowhere() {
    let mut s = everywhere();
    let p = json!({"color": {"swatch": BRAND}, "text": true, "defaults": true});
    let found = s.execute("find.objects", &with(p.clone(), json!({"select": false}))).unwrap();
    let count = |key: &str| found[key].as_array().unwrap().len();
    assert_eq!((count("anchored"), count("styles")), (1, StyleKind::ALL.len()), "{found}");
    s.execute("find.changeObjects", &with(p, json!({"change": {"color": {"swatch": ACCENT}}}))).unwrap();
    let mut left = Vec::new();
    let mut accent = std::collections::HashSet::new();
    (*s.doc().unwrap().doc).clone().map_swatch_slots(&mut |slot, name| {
        if slot.on && name == BRAND && !matches!(slot.site, SwatchSite::Swatch) {
            left.push(slot);
        }
        if name == ACCENT {
            accent.insert(slot.site);
        }
    });
    assert_eq!(left, []);
    for site in [SwatchSite::Table, SwatchSite::Anchored, SwatchSite::Effect, SwatchSite::Style, SwatchSite::NewObject, SwatchSite::FootnoteRule] {
        assert!(accent.contains(&site), "{site:?} has the new color");
    }
}

/// Text that has the color from its style: with the style it follows, without a color of its own; without, it gets one.
#[test]
fn styled_text_follows_the_changed_style() {
    let mut s = session();
    let story =
        s.execute("frame.create", &json!({"rect": [36, 36, 300, 300], "content": "text", "text": "Title"})).unwrap()["story"].as_u64().unwrap();
    s.execute("style.paragraph.create", &json!({"name": "Heads"})).unwrap();
    let d = doc_mut(&mut s);
    d.styles_mut().paragraph.iter_mut().find(|p| p.name == "Heads").unwrap().chars.fill = Some(BRAND.into());
    d.story_mut(StoryId(story)).unwrap().paras[0].style = "Heads".into();
    let own = |s: &Session| s.doc().unwrap().doc.story(StoryId(story)).unwrap().runs().filter_map(|(_, f)| f.over.fill.clone()).collect::<Vec<_>>();
    let p = json!({"color": {"swatch": BRAND}, "text": true, "change": {"color": {"swatch": ACCENT}}});
    let r = s.execute("find.changeObjects", &p).unwrap();
    assert!(own(&s).is_empty() && r["changed"]["styles"] == 1 && r["changed"]["text"] == 0, "{r}");
    s.execute("edit.undo", &json!({})).unwrap();
    let r = s.execute("find.changeObjects", &with(p, json!({"styles": false}))).unwrap();
    assert_eq!(own(&s), [ACCENT]);
    assert_eq!(r["left"]["styles"], 1, "the style still has it: {r}");
}

/// Change changes the use Find Next stopped at alone, the style with nothing selected too, and Find Next goes on after it.
#[test]
fn change_and_find_next_go_one_use_at_a_time() {
    let mut s = session();
    let mut frame =
        |x: f64| s.execute("frame.create", &json!({"rect": [x, 36.0, x + 50.0, 86.0], "content": "unassigned"})).unwrap()["id"].as_u64().unwrap();
    let ids = [frame(36.0), frame(120.0)];
    s.execute("style.paragraph.create", &json!({"name": "Heads"})).unwrap();
    s.execute("selection.set", &json!({"ids": []})).unwrap();
    let d = doc_mut(&mut s);
    d.styles_mut().paragraph.iter_mut().find(|p| p.name == "Heads").unwrap().chars.fill = Some(BRAND.into());
    ids.iter().for_each(|id| d.item_mut(ItemId(*id)).unwrap().fill = Fill::swatch(BRAND));
    let p = json!({"color": {"swatch": BRAND}, "text": true});
    let one = with(p.clone(), json!({"selected": true, "change": {"color": {"swatch": ACCENT}}}));
    let total = |r: &Value| r["changed"].as_object().unwrap().values().map(|v| v.as_u64().unwrap()).sum::<u64>();

    assert_eq!(total(&s.execute("find.changeObjects", &one).unwrap()), 0, "nothing was found yet");
    let mut seen = Vec::new();
    loop {
        let hit = s.execute("find.nextObject", &p).unwrap();
        if hit.is_null() {
            break;
        }
        seen.push(hit);
        let left = find(&mut s, &p);
        let steps = s.doc().unwrap().history.undo.len();
        assert_eq!(total(&s.execute("find.changeObjects", &one).unwrap()), 1);
        assert_eq!(s.doc().unwrap().history.undo.len(), steps + 1);
        let now = find(&mut s, &p);
        assert_eq!(now.objects + now.styles + 1, left.objects + left.styles, "one use changed");
        assert!(seen.len() <= 3, "{seen:?}");
    }
    assert_eq!(seen, [json!({"id": ids[0]}), json!({"id": ids[1]}), json!({"style": {"kind": "paragraph", "name": "Heads"}})]);
}

/// A search in the selection keeps to it while Find Next moves the selection.
#[test]
fn a_selection_stays_the_scope_while_find_next_steps_through_it() {
    let mut s = session();
    let mut frame =
        |x: f64| s.execute("frame.create", &json!({"rect": [x, 36.0, x + 50.0, 86.0], "content": "unassigned"})).unwrap()["id"].as_u64().unwrap();
    let ids = [frame(36.0), frame(120.0), frame(200.0)];
    let d = doc_mut(&mut s);
    ids.iter().for_each(|id| d.item_mut(ItemId(*id)).unwrap().fill = Fill::swatch(BRAND));
    s.execute("selection.set", &json!({"ids": [ids[0], ids[1]]})).unwrap();
    let p = json!({"color": {"swatch": BRAND}, "scope": "selection"});
    assert_eq!(s.execute("find.nextObject", &p).unwrap()["id"], ids[0]);
    assert_eq!(s.execute("find.nextObject", &p).unwrap()["id"], ids[1]);
    assert!(s.execute("find.nextObject", &p).unwrap().is_null(), "the third frame wasn't selected");
    let r = s.execute("find.changeObjects", &with(p, json!({"change": {"color": {"swatch": ACCENT}}}))).unwrap();
    assert_eq!(r["changed"]["objects"], 2);
    assert_eq!(s.doc().unwrap().doc.item(ItemId(ids[2])).unwrap().fill.swatch, BRAND);
}

#[test]
fn all_documents_are_searched_and_changed_with_a_step_each() {
    let mut s = Session::new();
    for uses in [true, false, true] {
        new_document(&mut s);
        let id = s.execute("frame.create", &json!({"rect": [36, 36, 90, 90], "content": "unassigned"})).unwrap()["id"].as_u64().unwrap();
        doc_mut(&mut s).item_mut(ItemId(id)).unwrap().fill = Fill::swatch(if uses { BRAND } else { TINT });
        s.execute("selection.set", &json!({"ids": []})).unwrap();
    }
    s.execute("file.activate", &json!({"index": 0})).unwrap();
    let p = json!({"color": {"swatch": BRAND}, "scope": "allDocuments"});
    let mut visited = Vec::new();
    while let Some(i) = s.execute("find.nextObject", &p).unwrap().get("document").and_then(Value::as_u64) {
        assert_eq!(s.active_index(), Some(i as usize), "the document of the use is active");
        visited.push(i);
        assert!(visited.len() <= 2, "{visited:?}");
    }
    assert_eq!(visited, [0, 2]);

    let steps = |s: &Session| s.documents().iter().map(|d| d.history.undo.len()).collect::<Vec<_>>();
    let before = steps(&s);
    let change = with(p.clone(), json!({"change": {"color": {"swatch": ACCENT}}}));
    // A document without the new swatch is refused before any changes.
    s.execute("file.activate", &json!({"index": 0})).unwrap();
    doc_mut(&mut s).swatches.retain(|w| w.name != ACCENT);
    s.execute("file.activate", &json!({"index": 2})).unwrap();
    assert!(s.execute("find.changeObjects", &change).unwrap_err().to_string().contains(ACCENT));
    assert_eq!(steps(&s), before);
    s.execute("file.activate", &json!({"index": 0})).unwrap();
    doc_mut(&mut s).swatches.push(Swatch::color(ACCENT, Color::rgb(0.0, 0.0, 1.0)));

    let r = s.execute("find.changeObjects", &change).unwrap();
    assert_eq!(r["changed"]["objects"], 2);
    assert_eq!(r["documents"].as_array().unwrap().iter().map(|d| d["document"].as_u64().unwrap()).collect::<Vec<_>>(), [0, 2]);
    assert_eq!(steps(&s), [before[0] + 1, before[1], before[2] + 1]);
    assert_eq!(s.active_index(), Some(0), "the active document stays active");
    let labels: Vec<_> = [0, 2].iter().map(|i| s.documents()[*i].history.undo.last().unwrap().label.clone()).collect();
    assert_eq!(labels[0], labels[1]);
}

#[test]
fn a_change_that_makes_no_sense_is_refused_without_a_change() {
    let mut s = everywhere();
    let before = Arc::clone(&s.doc().unwrap().doc);
    for (p, named) in [
        (json!({"color": {"swatch": BRAND}, "change": {"color": {"swatch": BRAND}}}), "different"),
        (json!({"color": {"swatch": BRAND}, "change": {"color": {"swatch": "Nope"}}}), "Nope"),
        (json!({"color": {"swatch": "Nope"}, "change": {"color": {"swatch": BRAND}}}), "Nope"),
        (json!({"color": {"swatch": BRAND, "roots": ["fil"]}, "change": {"color": {"swatch": ACCENT}}}), "fil"),
        (json!({"color": {"swatch": BRAND}, "scope": "selection", "change": {"color": {"swatch": ACCENT}}}), "selected"),
        // Without a color to find these would change every object, or be dropped.
        (json!({"change": {"color": {"swatch": ACCENT}, "opacity": 0.5}}), "change.color"),
        (json!({"text": true, "change": {"opacity": 0.5}}), "text"),
    ] {
        let e = s.execute("find.changeObjects", &p).unwrap_err().to_string();
        assert!(e.contains(named), "{p}: {e}");
    }
    assert!(Arc::ptr_eq(&before, &s.doc().unwrap().doc));
}
