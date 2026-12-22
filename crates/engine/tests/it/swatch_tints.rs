//! Tint swatches: `swatch.create {base, tint}`, and New Swatch and Add to Swatches with a tint in
//! front. The page looks the same after each, and a tint swatch is never based on another tint.

use designcraft_color::{Color, ColorType, Gradient, Swatch, SwatchValue};
use designcraft_doc::{ItemId, StoryId};
use designcraft_engine::Session;
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

/// The swatches a test paints with: the colour each one is made from and how much ink of it, or no
/// colour where a tint of it can't be a swatch.
const KINDS: [(&str, Option<&str>, f32); 8] = [
    ("Brand", Some("Brand"), 1.0),
    ("Gold", Some("Gold"), 1.0),
    ("Half", Some("Brand"), 0.5),
    ("Fifth", Some("Brand"), 0.2),
    ("Mixed", Some("Mixed"), 1.0),
    ("[Black]", Some("[Black]"), 1.0),
    ("Fade", None, 1.0),
    ("[Paper]", None, 1.0),
];

fn palette() -> Session {
    let mut s = Session::new();
    run(&mut s, "file.new", json!({}));
    s.edit(|d, _| {
        let swatch = |name: &str, value| Swatch { value, ..Swatch::color(name, Color::BLACK) };
        let tint = |name: &str, base: &str, tint| swatch(name, SwatchValue::Tint { base: base.into(), tint });
        d.swatches.extend([
            Swatch::color("Brand", Color::cmyk(0.0, 0.8, 1.0, 0.1)),
            swatch("Gold", SwatchValue::Color { color: Color::cmyk(0.0, 0.2, 0.7, 0.1), color_type: ColorType::Spot }),
            tint("Half", "Brand", 0.5),
            tint("Fifth", "Half", 0.4),
            Swatch { hidden: true, named: false, ..Swatch::color("Mixed", Color::rgb(0.1, 0.4, 0.6)) },
            swatch("Fade", SwatchValue::Gradient { gradient: Gradient::default() }),
            tint("Lost", "Nowhere", 0.5),
            tint("Round", "Trip", 0.5),
            tint("Trip", "Round", 0.5),
        ]);
        Ok(())
    })
    .unwrap();
    s
}

/// A frame filled and stroked with `swatch` at `tint`.
fn painted(s: &mut Session, swatch: &str, tint: f32) -> u64 {
    let id = run(s, "frame.create", json!({"rect": [10, 10, 60, 60], "content": "unassigned"}))["id"].as_u64().unwrap();
    paint(s, id, swatch, tint);
    id
}

fn paint(s: &mut Session, id: u64, swatch: &str, tint: f32) {
    s.edit(|d, _| {
        let it = d.item_mut(ItemId(id)).unwrap();
        (it.fill.swatch, it.fill.tint) = (swatch.into(), tint);
        (it.stroke.swatch, it.stroke.tint) = (swatch.into(), tint);
        Ok(())
    })
    .unwrap();
}

/// The fill or stroke of frame `id`.
fn paint_of(s: &Session, id: u64, target: &str) -> (String, f32) {
    let it = s.doc().unwrap().doc.item(ItemId(id)).unwrap();
    if target == "stroke" { (it.stroke.swatch.clone(), it.stroke.tint) } else { (it.fill.swatch.clone(), it.fill.tint) }
}

fn look(s: &Session, id: u64, target: &str) -> Option<Color> {
    let (swatch, tint) = paint_of(s, id, target);
    s.doc().unwrap().doc.resolve_color(&swatch, tint)
}

/// The base and tint of swatch `name`.
fn tint_swatch(s: &Session, name: &str) -> (String, f32) {
    match &s.doc().unwrap().doc.swatch(name).unwrap().value {
        SwatchValue::Tint { base, tint } => (base.clone(), *tint),
        other => panic!("{name} is {other:?}"),
    }
}

#[test]
fn a_swatch_made_from_the_paint_in_front_keeps_the_look_in_one_undo_step() {
    let mut s = palette();
    let selected = painted(&mut s, "Brand", 1.0);
    let bystander = painted(&mut s, "Brand", 1.0);
    run(&mut s, "selection.set", json!({"ids": [selected]}));
    for kind in KINDS {
        for tint in [0.0, 1.0 / 3.0, 0.4, 0.5, 1.0] {
            for target in ["fill", "stroke"] {
                for command in ["swatch.new", "swatch.addToSwatches"] {
                    check(&mut s, [selected, bystander], kind, tint, target, command);
                }
            }
        }
    }
}

/// Runs `command` with `kind` at `tint` on both frames, of which the first is selected, then Undo.
fn check(s: &mut Session, frames: [u64; 2], (kind, color, ink): (&str, Option<&str>, f32), tint: f32, target: &str, command: &str) {
    let case = format!("{command} on the {target}: {kind} at {tint}");
    for id in frames {
        paint(s, id, kind, tint);
    }
    let before = s.doc().unwrap().doc.clone();
    let undo = s.doc().unwrap().history.undo.len();
    let looks = |s: &Session| frames.map(|id| ["fill", "stroke"].map(|t| look(s, id, t)));
    let looked = looks(s);
    let Ok(made) = s.execute(command, &json!({"target": target})) else {
        assert!(color.is_none() || tint == 1.0, "{case}: refused");
        assert_eq!(*s.doc().unwrap().doc, *before, "{case}");
        assert_eq!(s.doc().unwrap().history.undo.len(), undo, "{case}");
        return;
    };
    assert_eq!(looks(s), looked, "{case}");
    assert_eq!(s.doc().unwrap().history.undo.len(), undo + 1, "{case}");
    if let Some(color) = color.filter(|_| tint < 1.0) {
        let name = made["name"].as_str().unwrap();
        let (base, value) = tint_swatch(s, name);
        assert_eq!(base, color, "{case}");
        assert!((value - ink * tint).abs() < 1e-6, "{case}: {value}");
        assert!(!s.doc().unwrap().doc.swatch(&base).unwrap().hidden, "{case}: the base is listed");
        assert_eq!(paint_of(s, frames[0], target), (name.to_string(), 1.0), "{case}");
        assert_eq!(paint_of(s, frames[1], target), (kind.to_string(), tint), "{case}: not selected");
    } else {
        assert!(made.get("base").is_none(), "{case}: {made}");
    }
    run(s, "edit.undo", json!({}));
    assert_eq!(*s.doc().unwrap().doc, *before, "{case}");
}

#[test]
fn only_the_paint_in_front_takes_the_tint_swatch() {
    let mut s = palette();
    let paints = [("Brand", 0.4), ("Brand", 0.7), ("Gold", 0.4), ("Brand", 0.4)];
    let ids = paints.map(|(swatch, tint)| painted(&mut s, swatch, tint));
    run(&mut s, "selection.set", json!({"ids": ids}));
    let name = run(&mut s, "swatch.new", json!({}))["name"].as_str().unwrap().to_string();
    for (id, (swatch, tint)) in ids.into_iter().zip(paints) {
        let now = paint_of(&s, id, "fill");
        let expected = if (swatch, tint) == paints[0] { (name.clone(), 1.0) } else { (swatch.to_string(), tint) };
        assert_eq!(now, expected);
        assert_eq!(paint_of(&s, id, "stroke"), (swatch.to_string(), tint), "the stroke isn't in front");
    }
    // Nothing selected: the colour of new shapes.
    run(&mut s, "edit.deselectAll", json!({}));
    run(&mut s, "object.fill", json!({"swatch": "Gold", "tint": 0.6}));
    let name = run(&mut s, "swatch.new", json!({}))["name"].as_str().unwrap().to_string();
    assert_eq!(tint_swatch(&s, &name).0, "Gold");
    let c = &s.doc().unwrap().doc.settings.new_object;
    assert_eq!((c.fill.as_str(), c.fill_tint), (name.as_str(), 1.0));
}

#[test]
fn a_created_tint_is_of_a_listed_colour() {
    let mut s = palette();
    for base in ["Brand", "Gold", "Fifth", "[Black]"] {
        let made = run(&mut s, "swatch.create", json!({"base": base, "tint": 0.4}));
        let name = made["name"].as_str().unwrap();
        let d = &s.doc().unwrap().doc;
        assert_eq!(d.resolve_color(name, 1.0), d.resolve_color(base, 0.4), "{base}");
        assert!(matches!(d.swatch(&tint_swatch(&s, name).0).unwrap().value, SwatchValue::Color { .. }), "{base}");
    }
    let before = s.doc().unwrap().doc.clone();
    for base in ["[None]", "[Paper]", "[Registration]", "Fade", "Mixed", "Lost", "Round", "Unknown"] {
        assert!(s.execute("swatch.create", &json!({"base": base, "tint": 0.4})).is_err(), "{base}");
    }
    for bad in [
        json!({"base": "Brand"}),
        json!({"base": "Brand", "tint": 1.5}),
        json!({"base": "Brand", "tint": 0.4, "color": "#ff0000"}),
        json!({"base": "Brand", "tint": 0.4, "name": 5}),
        json!({"color": "#ff0000", "spot": 1}),
        json!({"color": "#ff0000", "nameWithValue": "yes"}),
    ] {
        assert!(s.execute("swatch.create", &bad).is_err(), "{bad}");
    }
    assert_eq!(*s.doc().unwrap().doc, *before);
}

/// The panel doesn't list an unnamed colour, so its name is free for a swatch; what the colour paints keeps its look.
#[test]
fn an_unnamed_colour_gives_up_its_name_to_a_new_or_renamed_swatch() {
    let mut s = palette();
    s.edit(|d, _| {
        // Unnamed colours with the names that the commands give by themselves.
        for name in ["Brand 30%", "New Gradient Swatch", "Other"] {
            d.swatches.push(Swatch { hidden: true, named: false, ..Swatch::color(name, Color::rgb(0.1, 0.4, 0.6)) });
        }
        Ok(())
    })
    .unwrap();
    let stops = json!([{"location": 0, "swatch": "Brand"}, {"location": 100, "color": "#ffffff"}]);
    for (taken, command, p) in [
        ("Mixed", "swatch.create", json!({"name": "Mixed", "color": "#ff0000"})),
        ("Mixed", "swatch.create", json!({"name": "Mixed", "base": "Brand", "tint": 0.3})),
        ("Brand 30%", "swatch.create", json!({"base": "Brand", "tint": 0.3})),
        ("Mixed", "swatch.create", json!({"name": "Mixed", "gradient": {"stops": stops}})),
        ("New Gradient Swatch", "swatch.create", json!({"gradient": {"stops": stops}})),
        ("Mixed", "swatch.options", json!({"name": "Half", "to": "Mixed"})),
        ("Mixed", "swatch.addToSwatches", json!({"swatch": "Other", "name": "Mixed"})),
        ("Mixed", "swatch.addToSwatches", json!({"swatch": "Brand", "tint": 0.3, "name": "Mixed"})),
    ] {
        let id = painted(&mut s, taken, 1.0);
        let looked = look(&s, id, "fill");
        run(&mut s, "edit.deselectAll", json!({}));
        assert_eq!(run(&mut s, command, p.clone())["name"], taken, "{command} {p}");
        assert!(!s.doc().unwrap().doc.swatch(taken).unwrap().hidden);
        assert_ne!(paint_of(&s, id, "fill").0, taken);
        assert_eq!(look(&s, id, "fill"), looked, "{command} {p}");
        run(&mut s, "edit.undo", json!({}));
    }
}

/// The fill the character at `pos` of story `sid` resolves to.
fn text_fill(s: &Session, sid: u64, pos: usize) -> (String, f32) {
    let d = &s.doc().unwrap().doc;
    let st = d.story(StoryId(sid)).unwrap();
    let (_, base) = d.styles.resolve_para(&st.paras[st.para_at(pos)]);
    let c = d.styles.resolve_char(&base, st.format_after(pos));
    (c.fill, c.fill_tint)
}

#[test]
fn selected_text_and_the_caret_take_the_tint_swatch_over_a_style() {
    let mut s = palette();
    run(&mut s, "style.paragraph.create", json!({"name": "Tinted", "chars": {"fill": "Brand", "fillTint": 0.4}}));
    let made = run(&mut s, "frame.create", json!({"rect": [72, 72, 400, 300], "content": "text", "text": "one\ntwo"}));
    let sid = made["story"].as_u64().unwrap();
    s.edit(|d, _| {
        d.story_mut(StoryId(sid)).unwrap().paras[0].style = "Tinted".into();
        Ok(())
    })
    .unwrap();
    let other = text_fill(&s, sid, 5);
    let undo = s.doc().unwrap().history.undo.len();

    run(&mut s, "text.select", json!({"story": sid, "anchor": 0, "focus": 7}));
    let name = run(&mut s, "swatch.new", json!({}))["name"].as_str().unwrap().to_string();
    assert_eq!(text_fill(&s, sid, 1), (name, 1.0));
    assert_eq!(text_fill(&s, sid, 5), other, "text with another paint keeps it");
    assert_eq!(s.doc().unwrap().history.undo.len(), undo + 1);
    run(&mut s, "edit.undo", json!({}));

    run(&mut s, "text.select", json!({"story": sid, "anchor": 2, "focus": 2}));
    let name = run(&mut s, "swatch.new", json!({}))["name"].as_str().unwrap().to_string();
    run(&mut s, "text.insert", json!({"text": "X"}));
    assert_eq!(text_fill(&s, sid, 2), (name, 1.0), "typed next");
    assert_eq!(text_fill(&s, sid, 0), ("Brand".to_string(), 0.4), "a caret changes no text");
}

#[test]
fn selected_cells_take_the_tint_swatch_in_their_fill_or_chosen_edges() {
    let mut s = palette();
    let made = run(&mut s, "frame.create", json!({"rect": [72, 72, 500, 400], "content": "text", "text": ""}));
    let sid = made["story"].as_u64().unwrap();
    run(&mut s, "text.select", json!({"story": sid, "anchor": 0, "focus": 0}));
    let table = run(&mut s, "table.insert", json!({"rows": 2, "cols": 2}))["table"].as_u64().unwrap();
    run(&mut s, "table.setCell", json!({"table": table, "fill": "Brand", "tint": 0.4, "stroke": {"color": "Brand", "tint": 0.4}}));
    run(&mut s, "table.setCell", json!({"table": table, "row": 1, "col": 1, "fill": "Gold", "tint": 0.4}));
    run(&mut s, "table.select", json!({"story": sid, "table": table, "rows": [0, 1], "cols": [0, 1]}));

    let name = run(&mut s, "swatch.new", json!({"cells": true}))["name"].as_str().unwrap().to_string();
    let fill = |s: &Session, r: usize, c: usize| {
        let cell = s.doc().unwrap().doc.story(StoryId(sid)).unwrap().tables[&table].cell(r, c).unwrap().clone();
        (cell.fill, cell.fill_tint)
    };
    assert_eq!(fill(&s, 0, 1), (name, 1.0));
    assert_eq!(fill(&s, 1, 1), ("Gold".to_string(), 0.4), "a cell with another paint keeps it");

    let name = run(&mut s, "swatch.new", json!({"cells": true, "target": "stroke", "edges": ["innerHorizontal"]}))["name"].clone();
    // The line between the rows is a side of the cells above and below it.
    for (rows, edge) in [([0, 0], "bottom"), ([1, 1], "top")] {
        let shown = run(&mut s, "table.getCellStroke", json!({"table": table, "rows": rows, "cols": [0, 1], "edges": edge}));
        assert_eq!((&shown["color"], shown["tint"].as_f64()), (&name, Some(1.0)), "{edge}");
    }
    let shown = run(&mut s, "table.getCellStroke", json!({"table": table, "rows": [0, 0], "cols": [0, 1], "edges": "top"}));
    assert_eq!(shown["color"], "Brand", "an edge not chosen keeps its paint");
}
