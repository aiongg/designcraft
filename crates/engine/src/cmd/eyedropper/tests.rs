//! Tests of the Eyedropper commands.

use designcraft_color::BlendMode;
use designcraft_doc::{
    BASIC_PARAGRAPH, CellAddr, CharAttrs, CharFormat, CharProps, Document, GrepStyle, Item, ItemId, Leading, NO_CHAR_STYLE, NestedStyle, ParaAttrs,
    ParaProps, SpreadRef, Story, StoryId,
};
use designcraft_geom::Point;
use designcraft_tools::{Mods, PointerEvent, PointerKind, ToolKey};
use serde_json::{Value, json};

use super::options::{ATTRIBUTES, AttributeSet, char_option, para_option};
use crate::{Session, ViewInfo};

fn session() -> Session {
    let mut s = Session::new();
    s.execute("file.new", &json!({"facingPages": false})).unwrap();
    s
}

fn exec(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

fn rect(s: &mut Session, x: f64, fill: &str) -> ItemId {
    let id = exec(s, "frame.create", json!({"rect": [x, 50, x + 80.0, 130], "shape": "rectangle", "content": "unassigned"}))["id"].as_u64().unwrap();
    exec(s, "object.fill", json!({"ids": [id], "swatch": fill}));
    ItemId(id)
}

/// A text frame, with its story.
fn text(s: &mut Session, y: f64, text: &str) -> (ItemId, StoryId) {
    let r = exec(s, "frame.create", json!({"rect": [50, y, 450, y + 100.0], "content": "text", "text": text}));
    (ItemId(r["id"].as_u64().unwrap()), StoryId(r["story"].as_u64().unwrap()))
}

fn doc(s: &Session) -> &Document {
    &s.doc().unwrap().doc
}

fn item(s: &Session, id: ItemId) -> &Item {
    doc(s).item(id).unwrap()
}

fn steps(s: &Session) -> usize {
    s.doc().unwrap().history.undo.len()
}

fn event(s: &mut Session, kind: PointerKind, x: f64, y: f64, mods: Mods) -> crate::Result<()> {
    let p = s.layout().to_canvas(SpreadRef::Doc(0), Point::new(x, y));
    s.pointer(&PointerEvent::new(kind, p.x, p.y).with_mods(mods), ViewInfo::at_zoom(1.0))
}

fn click(s: &mut Session, x: f64, y: f64) -> crate::Result<()> {
    let r = event(s, PointerKind::Down, x, y, Mods::default());
    r.and(event(s, PointerKind::Up, x, y, Mods::default()))
}

/// The look of the character at byte `at` of story `st` of `d`, and of its paragraph: the character's own format over the
/// drop cap, nested and GREP styles that cover it, over the paragraph's.
fn look_in(d: &Document, st: &Story, at: usize) -> (ParaProps, CharProps) {
    let pi = st.para_at(at);
    let (para, mut base) = d.styles.resolve_para(&st.paras[pi]);
    let r = st.para_ranges()[pi].clone();
    for (_, style) in designcraft_compose::paragraph_style_overlays(&st.text, r, &para, st.vertical).into_iter().filter(|(r, _)| r.contains(&at)) {
        base = d.styles.resolve_char(&base, &CharFormat { style, over: CharAttrs::default() });
    }
    (para, d.styles.resolve_char(&base, st.char_format_of(at)))
}

fn look(d: &Document, story: StoryId, at: usize) -> (ParaProps, CharProps) {
    look_in(d, d.story(story).unwrap(), at)
}

/// Where the caret at byte `at` of `story` stands, half way up, on its spread. None in overset text.
fn caret(s: &mut Session, story: StoryId, at: usize) -> Option<Point> {
    exec(s, "text.select", json!({"story": story.0, "anchor": at, "focus": at}));
    let (p, q) = s.text_caret(ViewInfo::at_zoom(1.0))?;
    Some(s.layout().to_spread(SpreadRef::Doc(0), p.midpoint(q)))
}

#[test]
fn every_text_attribute_has_an_option() {
    let left_out: Vec<&str> = CharAttrs::all_keys().iter().copied().filter(|k| char_option(k).is_none()).collect();
    assert_eq!(left_out, ["ruby", "conditions", "change", "xml_tag"], "a new character attribute needs an option");
    let left_out: Vec<&str> = ParaAttrs::all_keys().iter().copied().filter(|k| para_option(k).is_none()).collect();
    assert!(left_out.is_empty(), "a new paragraph attribute needs an option: {left_out:?}");
}

#[test]
fn a_loaded_eyedropper_applies_to_each_object_clicked() {
    let mut s = session();
    let (a, b, c, d) = (rect(&mut s, 50.0, "[Black]"), rect(&mut s, 150.0, "[None]"), rect(&mut s, 250.0, "[None]"), rect(&mut s, 350.0, "[Paper]"));
    exec(&mut s, "object.stroke", json!({"ids": [a.0], "weight": 6}));
    exec(&mut s, "object.stroke", json!({"ids": [b.0, c.0], "weight": 2}));
    s.set_tool("eyedropper");
    // Nothing selected: the click selects and changes no object, and new shapes take the attributes.
    exec(&mut s, "selection.set", json!({"ids": []}));
    let before = steps(&s);
    click(&mut s, 90.0, 90.0).unwrap();
    assert!(s.doc().unwrap().selection.items.is_empty());
    assert_eq!(doc(&s).settings.new_object.stroke_weight, item(&s, a).stroke.weight);
    assert_eq!(steps(&s), before + 1);
    // Inside an unfilled shape there is nothing to click; its outline is.
    click(&mut s, 190.0, 90.0).unwrap();
    assert_eq!(steps(&s), before + 1, "the empty inside of a shape");
    click(&mut s, 150.0, 90.0).unwrap();
    click(&mut s, 250.0, 90.0).unwrap();
    for id in [b, c] {
        assert_eq!((&item(&s, id).fill, &item(&s, id).stroke), (&item(&s, a).fill, &item(&s, a).stroke));
    }
    assert_eq!((steps(&s), &s.doc().unwrap().selection.items), (before + 3, &vec![c]), "one step each, the clicked object selected");
    // The source itself, and a locked object: no change and no step.
    click(&mut s, 90.0, 90.0).unwrap();
    exec(&mut s, "object.lock", json!({"ids": [d.0]}));
    let (kept, before) = (item(&s, d).clone(), steps(&s));
    assert!(click(&mut s, 390.0, 90.0).unwrap_err().to_string().contains("locked"));
    assert_eq!((item(&s, d), steps(&s)), (&kept, before));
    exec(&mut s, "eyedropper.clear", json!({}));
    assert!(s.execute("eyedropper.apply", &json!({"to": b.0})).is_err(), "emptied");
}

#[test]
fn an_eyedropper_with_no_attribute_chosen_says_so() {
    let mut s = session();
    let (a, b) = (rect(&mut s, 50.0, "[Black]"), rect(&mut s, 150.0, "[Paper]"));
    exec(&mut s, "selection.set", json!({"ids": [b.0]}));
    let none: serde_json::Map<String, Value> = ATTRIBUTES.iter().map(|a| (a.key.to_string(), json!(false))).collect();
    exec(&mut s, "tool.eyedropperSettings", json!({"set": none}));
    assert!(s.execute("eyedropper.pickUp", &json!({"from": a.0})).unwrap_err().to_string().contains("Eyedropper Options"));
    assert_eq!(item(&s, b).fill.swatch, "[Paper]");
    let e = s.execute("tool.eyedropperSettings", &json!({"set": {"fill.color": true, "fill.nonsense": true}})).unwrap_err().to_string();
    assert!(e.contains("unknown attribute `fill.nonsense`"), "{e}");
    assert_eq!(exec(&mut s, "tool.eyedropperSettings", json!({}))["fill.color"], json!(false), "a refused call changes nothing");
}

#[test]
fn dragging_the_loaded_eyedropper_formats_the_text_it_passes() {
    let mut s = session();
    let (head, head_story) = text(&mut s, 50.0, "Title");
    exec(&mut s, "text.select", json!({"story": head_story.0, "anchor": 0, "focus": 5}));
    exec(&mut s, "type.char", json!({"attrs": {"size": 24}}));
    exec(&mut s, "type.para", json!({"attrs": {"spaceAfter": 12}}));
    let (body, story) = text(&mut s, 200.0, "One line here\nTwo");
    let (_, other) = text(&mut s, 350.0, "Elsewhere");
    exec(&mut s, "selection.set", json!({"ids": []}));
    s.set_tool("eyedropper");
    exec(&mut s, "eyedropper.pickUp", json!({"from": {"frame": head.0, "point": [55, 60]}}));
    let size = |s: &Session, story, at| look(doc(s), story, at).1.size;

    // Across the first three letters.
    let v = ViewInfo::at_zoom(1.0);
    let end = {
        exec(&mut s, "text.select", json!({"story": story.0, "anchor": 3, "focus": 3}));
        let (p, _) = s.text_caret(v).unwrap();
        exec(&mut s, "selection.set", json!({"ids": []}));
        s.layout().to_spread(SpreadRef::Doc(0), p)
    };
    let (before, y) = (steps(&s), end.y + 5.0);
    event(&mut s, PointerKind::Down, 50.5, y, Mods::default()).unwrap();
    event(&mut s, PointerKind::Drag, end.x, y, Mods::default()).unwrap();
    assert_eq!((s.doc().unwrap().selection.text.map(|t| t.range()), steps(&s)), (Some(0..3), before), "the drag shows what it will format");
    event(&mut s, PointerKind::Up, end.x, y, Mods::default()).unwrap();
    assert_eq!((size(&s, story, 1), size(&s, story, 5)), (24.0, 12.0));
    let space = |s: &Session, at| look(doc(s), story, at).0.space_after;
    assert_eq!((space(&s, 0), space(&s, 14)), (12.0, 0.0), "the paragraph touched, not the next");
    assert_eq!(steps(&s), before + 1);

    // A click takes the whole paragraph.
    exec(&mut s, "text.select", json!({"story": story.0, "anchor": 15, "focus": 15}));
    let (p, q) = s.text_caret(v).unwrap();
    let p = s.layout().to_spread(SpreadRef::Doc(0), p.midpoint(q));
    click(&mut s, p.x, p.y).unwrap();
    assert_eq!((size(&s, story, 14), size(&s, story, 16), space(&s, 14)), (24.0, 24.0, 12.0));
    assert_eq!(steps(&s), before + 2);

    // Escape in mid-drag ends the drag, and the Eyedropper stays loaded.
    let (kept, selected) = (doc(&s).clone(), s.doc().unwrap().selection.clone());
    event(&mut s, PointerKind::Down, 51.0, y, Mods::default()).unwrap();
    event(&mut s, PointerKind::Drag, end.x, y, Mods::default()).unwrap();
    s.tool_key(ToolKey::Escape, Mods::default(), v).unwrap();
    event(&mut s, PointerKind::Up, end.x, y, Mods::default()).unwrap();
    assert_eq!((doc(&s), &s.doc().unwrap().selection), (&kept, &selected));
    assert!(s.eyedropper_load().is_some());

    // Into another story: refused, nothing changes.
    event(&mut s, PointerKind::Down, 51.0, y, Mods::default()).unwrap();
    event(&mut s, PointerKind::Drag, 60.0, 360.0, Mods::default()).unwrap();
    assert!(event(&mut s, PointerKind::Up, 60.0, 360.0, Mods::default()).unwrap_err().to_string().contains("one story"));
    assert_eq!((doc(&s), steps(&s)), (&kept, before + 2));
    assert_eq!(size(&s, other, 0), 12.0);
    // Beside the characters the frame is clicked, which type attributes don't fit.
    assert!(click(&mut s, 440.0, 290.0).unwrap_err().to_string().contains("type attributes"));
    assert!(item(&s, body).fill.is_none());
}

#[test]
fn type_attributes_reach_another_document_as_they_looked() {
    let mut s = session();
    exec(&mut s, "swatch.create", json!({"name": "Brand", "color": {"c": 0, "m": 100, "y": 100, "k": 0}}));
    exec(&mut s, "style.paragraph.create", json!({"name": "Head", "chars": {"size": 24, "fill": "Brand"}, "para": {"align": "right"}}));
    exec(&mut s, "style.paragraph.create", json!({"name": "Only Here", "basedOn": "Head", "chars": {"tracking": 50}}));
    let (frame, story) = text(&mut s, 50.0, "Title");
    let (lone, lone_story) = text(&mut s, 200.0, "Lone");
    s.edit(|d, _| {
        d.story_mut(story).unwrap().paras[0].style = "Head".into();
        d.story_mut(lone_story).unwrap().paras[0].style = "Only Here".into();
        Ok(())
    })
    .unwrap();
    let source = doc(&s).clone();
    exec(&mut s, "selection.set", json!({"ids": []}));

    exec(&mut s, "file.new", json!({"facingPages": false}));
    exec(&mut s, "swatch.create", json!({"name": "Brand", "color": {"c": 0, "m": 80, "y": 80, "k": 0}}));
    exec(&mut s, "style.paragraph.create", json!({"name": "Head", "chars": {"size": 18}, "para": {"align": "center"}}));
    let (_, target) = text(&mut s, 50.0, "Target");
    exec(&mut s, "text.select", json!({"story": target.0, "anchor": 0, "focus": 6}));
    let (own, before) = (doc(&s).clone(), steps(&s));
    exec(&mut s, "eyedropper.pickUp", json!({"from": {"frame": frame.0, "point": [440, 60]}, "doc": 0}));

    let d = doc(&s);
    let (para, chars) = look(d, target, 0);
    let (want_para, want) = look(&source, story, 0);
    assert_eq!((para.align, chars.size), (want_para.align, want.size));
    assert_eq!(d.story(target).unwrap().paras[0].style, "Head");
    assert_eq!(d.styles.para("Head"), own.styles.para("Head"), "this document's style stays");
    assert_eq!(d.swatch("Brand").unwrap().value, own.swatch("Brand").unwrap().value, "and its swatch");
    assert_ne!(chars.fill, "Brand");
    assert_eq!(d.swatch(&chars.fill).unwrap().value, source.swatch("Brand").unwrap().value);
    assert_eq!(steps(&s), before + 1, "one step");
    exec(&mut s, "edit.undo", json!({}));
    assert_eq!((&doc(&s).swatches, &doc(&s).styles), (&own.swatches, &own.styles));
    assert_eq!(*s.documents()[0].doc, source);

    // From the snapshot once the source document is closed; a style this document lacks comes along.
    exec(&mut s, "eyedropper.pickUp", json!({"from": {"frame": lone.0, "point": [440, 210]}, "doc": 0, "apply": false}));
    exec(&mut s, "file.close", json!({"index": 0}));
    exec(&mut s, "eyedropper.apply", json!({}));
    let d = doc(&s);
    assert_eq!(d.story(target).unwrap().paras[0].style, "Only Here");
    assert_eq!(look(d, target, 0).1.tracking, look(&source, lone_story, 0).1.tracking);
}

/// A swatch that clashes is numbered once, however many targets one apply has and however many times the loaded
/// Eyedropper is used.
#[test]
fn a_clashing_swatch_from_another_document_comes_in_once() {
    let mut s = session();
    let brand = |s: &mut Session, m: u32| exec(s, "swatch.create", json!({"name": "Brand", "color": {"c": 0, "m": m, "y": m, "k": 0}}));
    brand(&mut s, 100);
    let shape = rect(&mut s, 50.0, "Brand");
    let (frame, story) = text(&mut s, 200.0, "Title");
    exec(&mut s, "text.select", json!({"story": story.0, "anchor": 0, "focus": 5}));
    exec(&mut s, "type.char", json!({"attrs": {"fill": "Brand"}}));
    exec(&mut s, "file.new", json!({"facingPages": false}));
    brand(&mut s, 80);
    let named = |s: &Session| doc(s).swatches.iter().filter(|w| w.name.starts_with("Brand")).count();

    let shapes = [50.0, 150.0, 250.0, 350.0].map(|x| rect(&mut s, x, "[Paper]"));
    exec(&mut s, "eyedropper.pickUp", json!({"from": shape.0, "doc": 0, "apply": false}));
    exec(&mut s, "eyedropper.apply", json!({"to": [shapes[0].0, shapes[1].0, shapes[2].0]}));
    exec(&mut s, "eyedropper.apply", json!({"to": shapes[3].0}));
    assert_eq!(named(&s), 2, "this document's and the source's");
    let fill = item(&s, shapes[0]).fill.swatch.clone();
    assert_ne!(fill, "Brand");
    assert!(shapes.iter().all(|id| item(&s, *id).fill.swatch == fill));

    // Three table cells at once, then a text of its own.
    let r = exec(&mut s, "frame.create", json!({"rect": [50, 200, 450, 300], "content": "text"}));
    let table = exec(&mut s, "table.insert", json!({"rows": 1, "cols": 3}))["table"].as_u64().unwrap();
    exec(&mut s, "table.select", json!({"rows": [0, 0], "cols": [0, 2]}));
    exec(&mut s, "eyedropper.pickUp", json!({"from": {"frame": frame.0, "point": [55, 208]}, "doc": 0, "apply": true}));
    let (_, own) = text(&mut s, 350.0, "Own");
    exec(&mut s, "text.select", json!({"story": own.0, "anchor": 0, "focus": 3}));
    exec(&mut s, "eyedropper.apply", json!({}));
    assert_eq!(named(&s), 2);
    let cells = doc(&s).story(StoryId(r["story"].as_u64().unwrap())).unwrap().find_table(table).unwrap();
    assert_eq!(cells.cells.len(), 3);
    assert!(cells.cells.iter().all(|c| c.text.char_format_of(0).over.fill.as_deref() == Some(fill.as_str())));
    assert_eq!(look(doc(&s), own, 0).1.fill, fill);
}

/// The character picked up is the one selected or clicked, where a run starts too.
#[test]
fn picking_up_takes_the_character_itself_at_the_start_of_a_run() {
    let mut s = session();
    let (frame, story) = text(&mut s, 50.0, "plainBOLD");
    let (_, target) = text(&mut s, 200.0, "Target");
    exec(&mut s, "text.select", json!({"story": story.0, "anchor": 5, "focus": 9}));
    exec(&mut s, "type.char", json!({"attrs": {"size": 24}}));
    exec(&mut s, "eyedropper.pickUp", json!({}));
    exec(&mut s, "text.select", json!({"story": target.0, "anchor": 0, "focus": 6}));
    exec(&mut s, "eyedropper.apply", json!({}));
    assert_eq!(look(doc(&s), target, 0).1.size, 24.0);
    // The one-shot command, on the B.
    let at = caret(&mut s, story, 5).unwrap();
    exec(&mut s, "text.select", json!({"story": target.0, "anchor": 3, "focus": 6}));
    exec(&mut s, "type.char", json!({"attrs": {"size": 12}}));
    exec(&mut s, "type.pickUpFormat", json!({"frame": frame.0, "point": [at.x + 2.0, at.y]}));
    assert_eq!(look(doc(&s), target, 4).1.size, 24.0);
}

/// An empty paragraph, in the middle or at the end, is itself what a click on it formats and picks up from.
#[test]
fn a_click_on_an_empty_paragraph_means_that_paragraph() {
    for (content, at, others) in [("One\n\nTwo", 4, [0, 5]), ("One\nTwo\n", 8, [0, 4])] {
        let mut s = session();
        let (head, head_story) = text(&mut s, 50.0, "Title");
        exec(&mut s, "text.select", json!({"story": head_story.0, "anchor": 0, "focus": 5}));
        exec(&mut s, "type.para", json!({"attrs": {"spaceAfter": 12}}));
        exec(&mut s, "eyedropper.pickUp", json!({"from": {"frame": head.0, "point": [55, 60]}, "apply": false}));
        let (frame, story) = text(&mut s, 200.0, content);
        let p = caret(&mut s, story, at).unwrap();
        exec(&mut s, "eyedropper.apply", json!({"to": {"frame": frame.0, "point": [p.x, p.y]}}));
        let space = |s: &Session, story, at| look(doc(s), story, at).0.space_after;
        assert_eq!((space(&s, story, at), others.map(|at| space(&s, story, at))), (12.0, [0.0, 0.0]), "{content:?}");

        let (_, target) = text(&mut s, 350.0, "Target");
        exec(&mut s, "text.select", json!({"story": target.0, "anchor": 0, "focus": 6}));
        exec(&mut s, "eyedropper.pickUp", json!({"from": {"frame": frame.0, "point": [p.x, p.y]}, "apply": true}));
        assert_eq!(space(&s, target, 0), 12.0, "{content:?}");
    }
}

/// As composed: paragraph attributes alone leave the characters a GREP style colours, and picking up from one takes the
/// colour it shows.
#[test]
fn a_grep_styled_character_keeps_and_gives_the_colour_it_shows() {
    let mut s = session();
    exec(&mut s, "style.character.create", json!({"name": "Num", "chars": {"fill": "C=100 M=0 Y=0 K=0"}}));
    exec(&mut s, "style.paragraph.create", json!({"name": "Body", "para": {"grepStyles": [{"style": "Num", "pattern": "\\d+"}]}}));
    exec(&mut s, "style.paragraph.create", json!({"name": "Head", "basedOn": "Body", "chars": {"fill": "C=0 M=100 Y=0 K=0"}}));
    let (head, head_story) = text(&mut s, 50.0, "Title");
    let (_, story) = text(&mut s, 200.0, "in 2026");
    let (_, plain) = text(&mut s, 350.0, "Plain");
    s.edit(|d, _| {
        d.story_mut(head_story).unwrap().paras[0].style = "Head".into();
        d.story_mut(story).unwrap().paras[0].style = "Body".into();
        Ok(())
    })
    .unwrap();
    let fill = |s: &Session, story, byte| {
        let cs = designcraft_compose::compose_story(doc(s), story, &Default::default());
        let g = cs.frames[0].lines.iter().flat_map(|l| &l.glyphs).find(|g| g.byte == byte).unwrap();
        cs.styles[g.style as usize].fill.clone()
    };
    let before = fill(&s, story, 3);
    assert_ne!(before, fill(&s, story, 0));
    exec(&mut s, "eyedropper.pickUp", json!({"from": {"frame": head.0, "point": [55, 60]}, "apply": false}));
    exec(&mut s, "text.select", json!({"story": story.0, "anchor": 0, "focus": 7}));
    exec(&mut s, "eyedropper.apply", json!({"shift": true}));
    assert_eq!(doc(&s).story(story).unwrap().paras[0].style, "Head");
    assert_eq!(fill(&s, story, 3), before);

    exec(&mut s, "text.select", json!({"story": story.0, "anchor": 3, "focus": 7}));
    exec(&mut s, "eyedropper.pickUp", json!({}));
    exec(&mut s, "text.select", json!({"story": plain.0, "anchor": 0, "focus": 5}));
    exec(&mut s, "eyedropper.apply", json!({}));
    assert_eq!(fill(&s, plain, 0), before);
}

/// An object anchored in text is a selected object: it takes the attributes, unless what holds it is locked, and new
/// objects keep theirs.
#[test]
fn a_selected_anchored_object_takes_the_attributes() {
    let mut s = session();
    let a = rect(&mut s, 50.0, "[Black]");
    let (host, story) = text(&mut s, 200.0, "Before after");
    let inner = rect(&mut s, 250.0, "[Paper]");
    exec(&mut s, "anchored.insert", json!({"ids": [inner.0], "story": story.0, "pos": 7}));
    let fill = |s: &Session| doc(s).story(story).unwrap().objects[0].item.fill.swatch.clone();
    let defaults = doc(&s).settings.new_object.clone();
    exec(&mut s, "anchored.select", json!({"story": story.0, "index": 0}));
    exec(&mut s, "eyedropper.pickUp", json!({"from": a.0}));
    assert_eq!((fill(&s).as_str(), &doc(&s).settings.new_object), ("[Black]", &defaults));

    exec(&mut s, "object.fill", json!({"ids": [a.0], "swatch": "[Paper]"}));
    s.edit(|d, _| {
        d.item_mut(host).unwrap().locked = true;
        Ok(())
    })
    .unwrap();
    exec(&mut s, "eyedropper.pickUp", json!({"from": a.0, "apply": true}));
    assert_eq!((fill(&s).as_str(), &doc(&s).settings.new_object), ("[Black]", &defaults));
    assert!(s.take_eyedropper_notices().iter().any(|n| n.value.as_deref().is_some_and(|v| v.contains("locked"))));
}

/// Text in a locked frame takes nothing: neither type attributes nor an object's colour.
#[test]
fn locked_text_takes_nothing() {
    let mut s = session();
    let shape = rect(&mut s, 50.0, "[Paper]");
    let (_, source) = text(&mut s, 200.0, "Source");
    let (frame, story) = text(&mut s, 350.0, "Locked");
    exec(&mut s, "text.select", json!({"story": source.0, "anchor": 0, "focus": 6}));
    exec(&mut s, "type.char", json!({"attrs": {"size": 24}}));
    s.edit(|d, _| {
        d.item_mut(frame).unwrap().locked = true;
        Ok(())
    })
    .unwrap();
    for from in [json!(shape.0), json!({"frame": frame.0, "point": [55, 360]}), Value::Null] {
        exec(&mut s, "text.select", json!({"story": source.0, "anchor": 0, "focus": 6}));
        exec(&mut s, "eyedropper.pickUp", json!({"from": from, "apply": false}));
        exec(&mut s, "text.select", json!({"story": story.0, "anchor": 0, "focus": 6}));
        let kept = doc(&s).clone();
        assert!(s.execute("eyedropper.apply", &json!({})).unwrap_err().to_string().contains("locked"), "{from}");
        assert_eq!(doc(&s), &kept, "{from}");
    }
}

/// A style that comes along leaves its keyboard shortcut behind when a style here has it.
#[test]
fn an_adopted_style_takes_no_shortcut_in_use() {
    let mut s = session();
    exec(&mut s, "style.paragraph.create", json!({"name": "Head", "shortcut": "Cmd+Alt+1"}));
    let (frame, story) = text(&mut s, 50.0, "Title");
    s.edit(|d, _| {
        d.story_mut(story).unwrap().paras[0].style = "Head".into();
        Ok(())
    })
    .unwrap();
    exec(&mut s, "file.new", json!({"facingPages": false}));
    exec(&mut s, "style.paragraph.create", json!({"name": "Own", "shortcut": "Cmd+Alt+1"}));
    let (_, target) = text(&mut s, 50.0, "Target");
    exec(&mut s, "text.select", json!({"story": target.0, "anchor": 0, "focus": 6}));
    exec(&mut s, "eyedropper.pickUp", json!({"from": {"frame": frame.0, "point": [55, 60]}, "doc": 0}));
    let styles = &doc(&s).styles;
    assert!(styles.para("Head").unwrap().shortcut.is_empty());
    assert!(!styles.para("Own").unwrap().shortcut.is_empty());
}

/// A swatch or style renamed after the pick-up is applied under its new name, and doesn't come back under the old one.
#[test]
fn a_renamed_swatch_or_style_is_followed() {
    let mut s = session();
    exec(&mut s, "swatch.create", json!({"name": "Red", "color": {"c": 0, "m": 100, "y": 100, "k": 0}}));
    exec(&mut s, "style.paragraph.create", json!({"name": "Head", "para": {"align": "right"}}));
    let (a, b) = (rect(&mut s, 50.0, "Red"), rect(&mut s, 150.0, "[Paper]"));
    let (frame, story) = text(&mut s, 200.0, "Title");
    let (_, target) = text(&mut s, 350.0, "Target");
    s.edit(|d, _| {
        d.story_mut(story).unwrap().paras[0].style = "Head".into();
        Ok(())
    })
    .unwrap();
    exec(&mut s, "eyedropper.pickUp", json!({"from": a.0, "apply": false}));
    exec(&mut s, "swatch.options", json!({"name": "Red", "to": "Crimson"}));
    exec(&mut s, "eyedropper.apply", json!({"to": b.0}));
    assert_eq!((item(&s, b).fill.swatch.as_str(), doc(&s).swatch("Red")), ("Crimson", None));

    exec(&mut s, "eyedropper.pickUp", json!({"from": {"frame": frame.0, "point": [440, 210]}, "apply": false}));
    s.edit(|d, _| {
        d.styles_mut().para_mut("Head").unwrap().name = "Heading".into();
        d.story_mut(story).unwrap().paras[0].style = "Heading".into();
        Ok(())
    })
    .unwrap();
    exec(&mut s, "text.select", json!({"story": target.0, "anchor": 0, "focus": 6}));
    exec(&mut s, "eyedropper.apply", json!({}));
    assert_eq!(doc(&s).story(target).unwrap().paras[0].style, "Heading");
    assert!(doc(&s).styles.para("Head").is_none());
}

/// The result and the notices tell what changed, what was locked, and why nothing could be applied; notices nobody takes
/// don't pile up.
#[test]
fn an_apply_says_what_it_changed() {
    let mut s = session();
    let [a, b, c] = [50.0, 150.0, 250.0].map(|x| rect(&mut s, x, "[Paper]"));
    exec(&mut s, "object.fill", json!({"ids": [a.0], "swatch": "[Black]"}));
    exec(&mut s, "object.lock", json!({"ids": [c.0]}));
    exec(&mut s, "eyedropper.pickUp", json!({"from": a.0, "apply": false}));
    s.take_eyedropper_notices();
    assert_eq!(exec(&mut s, "eyedropper.apply", json!({"to": [b.0, c.0]}))["applied"], json!(1));
    let said = s.take_eyedropper_notices().len();
    assert_eq!(exec(&mut s, "eyedropper.apply", json!({"to": b.0}))["applied"], json!(0), "it had them already");
    assert_eq!(said, s.take_eyedropper_notices().len() + 1, "one more for the locked object");
    for _ in 0..20 {
        exec(&mut s, "eyedropper.apply", json!({"to": b.0}));
    }
    assert!(s.take_eyedropper_notices().len() < 5);

    // Loaded with only a fill colour, asked for the stroke's tint: the options aren't to blame.
    exec(&mut s, "tool.eyedropperSettings", json!({"set": {"stroke.color": false, "stroke.tint": false}}));
    exec(&mut s, "eyedropper.pickUp", json!({"from": a.0, "apply": false}));
    exec(&mut s, "tool.eyedropperSettings", json!({"reset": true}));
    let e = s.execute("eyedropper.apply", &json!({"to": b.0, "shift": true, "target": "stroke"})).unwrap_err().to_string();
    assert!(!e.contains("Options"), "{e}");
}

/// A sampled colour shows as it did where it was clicked, whatever RGB the document's numbers mean: from a raster, an SVG
/// and a PDF, by either command, and in another document it is applied in later.
#[test]
fn a_sampled_colour_looks_as_clicked_in_a_wide_gamut_document() {
    use designcraft_color::cms;
    let _settings = crate::colormgmt::lock_settings();
    let mut art = session();
    let shape = rect(&mut art, 50.0, "[Paper]");
    exec(&mut art, "object.color", json!({"ids": [shape.0], "color": "#c8783c"}));
    let pdf = designcraft_pdf::export_pdf(doc(&art), &art.cache, &Default::default()).unwrap();
    let png = designcraft_render::Rendered { width: 1, height: 1, pixels: vec![200, 120, 60, 255] }.to_png();
    let svg = br##"<svg xmlns="http://www.w3.org/2000/svg" width="100" height="100"><rect width="100" height="100" fill="#c8783c"/></svg>"##.to_vec();
    // Where the colour is on each, placed at (50, 50): the PDF is a whole page.
    for (name, bytes, width, at) in [("a.png", png, 100, [100, 100]), ("a.svg", svg, 100, [100, 100]), ("a.pdf", pdf, 612, [140, 140])] {
        let mut s = session();
        let tag = |s: &mut Session, rgb: &str| exec(s, "color.assignProfiles", json!({"rgb": rgb}));
        tag(&mut s, cms::PROPHOTO_RGB);
        let data = crate::cmd::base64_encode(&bytes);
        exec(&mut s, "file.place", json!({"base64": data, "name": name, "x": 50, "y": 50, "width": width}));
        let (b, c) = (rect(&mut s, 150.0, "[Paper]"), rect(&mut s, 250.0, "[Paper]"));
        for id in [b, c] {
            // Away from where the graphic is clicked.
            s.edit(|d, _| {
                d.item_mut(id).unwrap().xf = designcraft_geom::Affine::translate((0.0, 700.0));
                Ok(())
            })
            .unwrap();
        }
        let shows = |s: &Session, id| {
            let d = doc(s);
            d.resolve_color(&item(s, id).fill.swatch, 1.0).unwrap().to_rgba8(1.0)
        };
        let near = |a: [u8; 4], b: [u8; 4]| a.iter().zip(b).all(|(a, b)| a.abs_diff(b) <= 3);
        let r = exec(&mut s, "color.sample", json!({"at": at, "ids": [b.0]}));
        let clicked = designcraft_color::Color::from_hex(r["color"].as_str().unwrap()).unwrap();
        let designcraft_color::Color::Rgb { r: red, g, b: blue } = clicked else { panic!("{clicked:?}") };
        let clicked_shown = [red, g, blue, 1.0].map(|v| (v * 255.0).round() as u8);
        assert!(!near(clicked.to_rgba8(1.0), clicked_shown), "{name}: the same numbers show as another colour in this document");
        assert!(near(shows(&s, b), clicked_shown), "{name}: {:?} for {clicked_shown:?}", shows(&s, b));

        exec(&mut s, "selection.set", json!({"ids": [c.0]}));
        exec(&mut s, "eyedropper.pickUp", json!({"from": {"at": at}}));
        assert!(near(shows(&s, c), clicked_shown), "{name}: {:?} for {clicked_shown:?}", shows(&s, c));
        exec(&mut s, "file.new", json!({"facingPages": false}));
        tag(&mut s, cms::SRGB);
        let other = rect(&mut s, 50.0, "[Paper]");
        exec(&mut s, "eyedropper.apply", json!({"to": other.0}));
        assert!(near(shows(&s, other), clicked_shown), "{name}: {:?} for {clicked_shown:?}", shows(&s, other));
    }
}

// ---------------------------------------------------------------------------------------------------------------------
// Generated cases against a model: each attribute of the target is the source's when its option was on at every step that
// can restrict it, and its own otherwise.

struct Rng(u64);

impl Rng {
    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 16) as usize % n
    }
    fn yes(&mut self) -> bool {
        self.below(2) == 0
    }
    fn pick<T: Clone>(&mut self, of: &[T]) -> T {
        of[self.below(of.len())].clone()
    }
}

/// Random options, set through the command: which keys are on.
fn random_options(s: &mut Session, r: &mut Rng) -> Vec<&'static str> {
    let on: Vec<&str> = ATTRIBUTES.iter().map(|a| a.key).filter(|_| r.below(3) > 0).collect();
    let set: serde_json::Map<String, Value> = ATTRIBUTES.iter().map(|a| (a.key.to_string(), json!(on.contains(&a.key)))).collect();
    exec(s, "tool.eyedropperSettings", json!({"set": set}));
    on
}

/// Where an object keeps what each option covers, as JSON pointers into [`flat`].
fn object_fields(key: &str) -> &'static [&'static str] {
    match key {
        "fill.color" => &["/item/fill/swatch", "/item/fill/gradientAngle"],
        "fill.tint" => &["/item/fill/tint"],
        "fill.overprint" => &["/item/fill/overprint"],
        "stroke.color" => &["/item/stroke/swatch", "/item/stroke/gradientAngle"],
        "stroke.tint" => &["/item/stroke/tint"],
        "stroke.weight" => &["/item/stroke/weight"],
        "stroke.type" => &["/item/stroke/type"],
        "stroke.align" => &["/item/stroke/align"],
        "stroke.cap" => &["/item/stroke/cap"],
        "stroke.join" => &["/item/stroke/join"],
        "stroke.miterLimit" => &["/item/stroke/miterLimit"],
        "stroke.start" => &["/item/stroke/start"],
        "stroke.end" => &["/item/stroke/end"],
        "stroke.gapColor" => &["/item/stroke/gapSwatch"],
        "stroke.gapTint" => &["/item/stroke/gapTint"],
        "stroke.overprint" => &["/item/stroke/overprint"],
        "stroke.gapOverprint" => &["/item/stroke/gapOverprint"],
        "object.transparency" => {
            &["/item/opacity", "/item/blend", "/fill/opacity", "/fill/blend", "/stroke/opacity", "/stroke/blend", "/text/opacity", "/text/blend"]
        }
        "object.isolation" => &["/item/isolate", "/item/knockout"],
        "object.dropShadow" => &["/item/effects/dropShadow", "/fill/effects/dropShadow", "/stroke/effects/dropShadow", "/text/effects/dropShadow"],
        "object.innerShadow" => &["/item/effects/innerShadow", "/fill/effects/innerShadow"],
        "object.outerGlow" => &["/item/effects/outerGlow", "/stroke/effects/outerGlow"],
        "object.innerGlow" => &["/item/effects/innerGlow", "/fill/effects/innerGlow"],
        "object.bevel" => &["/item/effects/bevel", "/fill/effects/bevel"],
        "object.satin" => &["/item/effects/satin", "/stroke/effects/satin"],
        "object.basicFeather" => &["/item/effects/feather", "/item/effects/featherOptions", "/text/effects/feather"],
        "object.directionalFeather" => &["/item/effects/directionalFeather", "/fill/effects/directionalFeather"],
        "object.gradientFeather" => &["/item/effects/gradientFeather", "/stroke/effects/gradientFeather"],
        "object.corners" => &["/item/corners"],
        "object.textWrap" => &["/item/wrap/mode", "/item/wrap/offsets", "/item/wrap/invert"],
        other => panic!("{other} has no fields here"),
    }
}

/// The item as JSON, its transparency levels beside it with their defaults written out.
fn flat(it: &Item) -> Value {
    json!({"item": it, "fill": it.levels.fill, "stroke": it.levels.stroke, "text": it.levels.text})
}

fn randomize(it: &mut Item, r: &mut Rng) {
    use designcraft_doc::{Arrowhead, Cap, Join, StrokeAlign, StrokeType, WrapMode};
    let swatches = ["[None]", "[Black]", "[Paper]", "Blue", "Fade"].map(String::from);
    it.fill.swatch = r.pick(&swatches);
    it.fill.tint = r.pick(&[0.3, 0.6, 1.0]);
    it.fill.gradient_angle = r.pick(&[None, Some(30.0)]);
    it.fill.gradient_vector = r.pick(&[None, Some([0.0, 0.0, 9.0, 9.0])]);
    it.fill.overprint = r.yes();
    let k = &mut it.stroke;
    k.swatch = r.pick(&swatches);
    k.tint = r.pick(&[0.2, 1.0]);
    k.weight = r.pick(&[0.0, 1.0, 4.0]);
    k.kind = r.pick(&[StrokeType::Solid, StrokeType::Dotted]);
    k.align = r.pick(&[StrokeAlign::Center, StrokeAlign::Inside]);
    k.cap = r.pick(&[Cap::Butt, Cap::Round]);
    k.join = r.pick(&[Join::Miter, Join::Round]);
    k.miter_limit = r.pick(&[4.0, 7.0]);
    k.start = r.pick(&[Arrowhead::None, Arrowhead::Bar]);
    k.end = r.pick(&[Arrowhead::None, Arrowhead::SquareSolid]);
    k.gap_swatch = r.pick(&swatches[..4]);
    k.gap_tint = r.pick(&[0.5, 1.0]);
    (k.overprint, k.gap_overprint) = (r.yes(), r.yes());
    k.gradient_angle = r.pick(&[None, Some(60.0)]);
    it.opacity = r.pick(&[0.4, 1.0]);
    it.blend = r.pick(&[BlendMode::Normal, BlendMode::Multiply]);
    let group = it.is_group();
    (it.isolate, it.knockout) = (group && r.yes(), group && r.yes());
    let levels = &mut *it.levels;
    for effects in [&mut it.effects, &mut levels.fill.effects, &mut levels.stroke.effects, &mut levels.text.effects] {
        effects.drop_shadow.on = r.yes();
        effects.inner_shadow.on = r.yes();
        effects.outer_glow.on = r.yes();
        effects.inner_glow.on = r.yes();
        effects.bevel.on = r.yes();
        effects.satin.on = r.yes();
        effects.feather = r.pick(&[0.0, 3.0]);
        effects.feather_options.choke = r.pick(&[0.0, 20.0]);
        effects.directional_feather.on = r.yes();
        effects.gradient_feather.on = r.yes();
    }
    for level in [&mut levels.fill, &mut levels.stroke, &mut levels.text] {
        level.opacity = r.pick(&[0.7, 1.0]);
        level.blend = r.pick(&[BlendMode::Normal, BlendMode::Screen]);
    }
    let radius = r.pick(&[0.0, 9.0]);
    it.corners.corners.iter_mut().for_each(|c| c.size = radius);
    it.wrap.mode = r.pick(&[WrapMode::None, WrapMode::BoundingBox]);
    it.wrap.invert = r.yes();
}

#[test]
fn generated_objects_take_exactly_the_chosen_attributes() {
    let mut s = session();
    exec(&mut s, "swatch.create", json!({"name": "Blue", "color": {"c": 100, "m": 60, "y": 0, "k": 0}}));
    let id = rect(&mut s, 400.0, "[Black]");
    let stops = json!([{"location": 0, "color": "#ff0000"}, {"location": 100, "color": "#0000ff"}]);
    exec(&mut s, "object.gradient", json!({"ids": [id.0], "stops": stops}));
    s.edit(|d, _| {
        let made = d.swatches.last_mut().unwrap();
        (made.name, made.named, made.hidden) = ("Fade".into(), true, false);
        Ok(())
    })
    .unwrap();
    let shape = |s: &mut Session, x: f64| {
        let (a, b) = (rect(s, x, "[Paper]"), rect(s, x + 20.0, "[Paper]"));
        let group = exec(s, "object.group", json!({"ids": [a.0, b.0]}))["id"].as_u64().unwrap();
        [rect(s, x, "[Paper]"), text(s, 300.0 + x, "x").0, ItemId(group)]
    };
    let (sources, targets) = (shape(&mut s, 50.0), shape(&mut s, 200.0));
    let mut r = Rng(0x5EED_CAFE);
    for case in 0..250 {
        let (src, dst) = (r.pick(&sources), r.pick(&targets));
        s.edit(|d, _| {
            randomize(d.item_mut(src).unwrap(), &mut r);
            randomize(d.item_mut(dst).unwrap(), &mut r);
            Ok(())
        })
        .unwrap();
        let (source, before) = (flat(item(&s, src)), flat(item(&s, dst)));
        let (picked, applied) = (random_options(&mut s, &mut r), r.below(3) == 0);
        let (shift, shift_later) = (r.below(4) == 0, r.below(4) == 0);
        let (slot, slot_later) = (r.pick(&["fill", "stroke"]), r.pick(&["fill", "stroke"]));
        let color_of = |key: &str, slot: &str| key == format!("{slot}.color") || key == format!("{slot}.tint");
        let object = |key: &str| ATTRIBUTES.iter().any(|a| a.key == key && !matches!(a.set, AttributeSet::Character | AttributeSet::Paragraph));
        let mut on: Vec<&str> = picked.into_iter().filter(|k| object(k) && (!shift || color_of(k, slot))).collect();
        let what = format!("case {case}: {src:?} to {dst:?}, shift {shift} {slot}, then {shift_later} {slot_later}");

        exec(&mut s, "eyedropper.clear", json!({}));
        exec(&mut s, "selection.set", json!({"ids": [dst.0]}));
        // Applied to the selection at once, or by a later click under other options and modifiers.
        let r1 = s.execute("eyedropper.pickUp", &json!({"from": src.0, "shift": shift, "target": slot, "apply": applied}));
        assert_eq!(r1.is_err(), on.is_empty(), "{what}: {on:?} {r1:?}");
        if on.is_empty() {
            continue;
        }
        if !applied {
            assert_eq!(flat(item(&s, dst)), before, "{what}: picking up alone changes nothing");
            let later = random_options(&mut s, &mut r);
            let slot = if shift { slot } else { slot_later };
            on.retain(|k| later.contains(k) && (!shift_later || color_of(k, slot)));
            let r2 = s.execute("eyedropper.apply", &json!({"to": dst.0, "shift": shift_later, "target": slot_later}));
            assert_eq!(r2.is_err(), on.is_empty(), "{what}: {on:?} {r2:?}");
        }
        let (now, texts, groups) = (flat(item(&s, dst)), src == sources[1] && dst == targets[1], src == sources[2] && dst == targets[2]);
        for a in ATTRIBUTES.iter().filter(|a| object(a.key)) {
            for field in object_fields(a.key) {
                let takes = on.contains(&a.key) && (texts || !field.starts_with("/text")) && (groups || a.key != "object.isolation");
                let want = if takes { &source } else { &before };
                assert_eq!(now.pointer(field), want.pointer(field), "{what}: {field} with {on:?}");
            }
        }
        assert_eq!(now["item"]["path"], before["item"]["path"], "{what}");
        assert_eq!(flat(item(&s, src)), source, "{what}: the source stays");
    }
}

/// `props` with each swatch it names replaced by the swatch's definition in `d`, so looks compare across documents.
fn shown(props: &impl serde::Serialize, d: &Document) -> Value {
    fn walk(v: &mut Value, d: &Document) {
        match v {
            Value::String(name) => {
                if let Some(w) = d.swatch(name) {
                    *v = json!(w.value);
                }
            }
            Value::Array(a) => a.iter_mut().for_each(|v| walk(v, d)),
            Value::Object(o) => o.values_mut().for_each(|v| walk(v, d)),
            _ => {}
        }
    }
    let mut v = serde_json::to_value(props).unwrap();
    walk(&mut v, d);
    v
}

/// Formats every paragraph and random pieces of `st` at random, with an attribute of most options and with drop cap,
/// nested and GREP styles. `para_styles` are the paragraph styles of its document.
fn randomize_text(st: &mut Story, para_styles: &[&str], r: &mut Rng) {
    let len = st.text.len();
    st.format_paras(0..len, |p| {
        p.style = r.pick(para_styles).into();
        p.para = ParaAttrs {
            align: r.pick(&[None, Some(designcraft_doc::Align::Center)]),
            space_after: r.pick(&[None, Some(0.0), Some(7.0)]),
            hyphenate: r.pick(&[None, Some(false)]),
            keep_with_next: r.pick(&[None, Some(2)]),
            drop_cap_lines: r.pick(&[None, Some(3)]),
            drop_cap_chars: r.pick(&[None, Some(1), Some(2)]),
            drop_cap_style: r.pick(&[None, Some("Loud".into())]),
            nested_styles: r.pick(&[None, Some(vec![NestedStyle { style: "Num".into(), ..Default::default() }])]),
            grep_styles: r.pick(&[None, Some(vec![GrepStyle { style: "Num".into(), pattern: "[aeo]n?".into() }])]),
            shading_on: r.pick(&[None, Some(true)]),
            shading_color: r.pick(&[None, Some("Blue".into())]),
            list_level: r.pick(&[None, Some(2)]),
            grid_gyoudori: r.pick(&[None, Some(1)]),
            tabs: r.pick(&[None, Some(vec![])]),
            ..Default::default()
        };
    });
    for a in (0..len).step_by(3) {
        st.format_chars(a..(a + 3).min(len), |f| {
            f.style = r.pick(&[NO_CHAR_STYLE, "Loud"]).into();
            f.over = CharAttrs {
                font_style: r.pick(&[None, Some("Bold".into())]),
                size: r.pick(&[None, Some(12.0), Some(30.0)]),
                leading: r.pick(&[None, Some(Leading::Points(20.0))]),
                tracking: r.pick(&[None, Some(40.0)]),
                baseline_shift: r.pick(&[None, Some(2.0)]),
                fill: r.pick(&[None, Some("Blue".into()), Some("[Black]".into())]),
                fill_tint: r.pick(&[None, Some(0.5)]),
                underline: r.pick(&[None, Some(true)]),
                ligatures: r.pick(&[None, Some(false)]),
                no_break: r.pick(&[None, Some(true)]),
                ruby: r.pick(&[None, Some("r".into())]),
                xml_tag: r.pick(&[None, Some("tag".into())]),
                ..Default::default()
            };
        });
    }
}

#[test]
fn generated_text_takes_exactly_the_chosen_attributes() {
    let mut s = session();
    let mut docs = Vec::new();
    // Two documents whose swatch and styles of the same names differ; only the first has the style Note.
    for (doc, (cyan, size)) in [(100, 24), (30, 18)].into_iter().enumerate() {
        if doc > 0 {
            exec(&mut s, "file.new", json!({"facingPages": false}));
        }
        exec(&mut s, "swatch.create", json!({"name": "Blue", "color": {"c": cyan, "m": 60, "y": 0, "k": 0}}));
        exec(&mut s, "style.character.create", json!({"name": "Loud", "chars": {"tracking": size, "underline": true}}));
        exec(&mut s, "style.character.create", json!({"name": "Num", "chars": {"skew": size, "fill": "Blue", "baselineShift": 1}}));
        let grep = json!([{"style": "Num", "pattern": "t"}]);
        exec(
            &mut s,
            "style.paragraph.create",
            json!({"name": "Head", "chars": {"size": size, "fill": "Blue"}, "para": {"spaceBefore": size, "grepStyles": grep}}),
        );
        let mut para_styles = vec![BASIC_PARAGRAPH, "Head"];
        if doc == 0 {
            exec(&mut s, "style.paragraph.create", json!({"name": "Note", "basedOn": "Head", "chars": {"skew": 5}, "para": {"align": "right"}}));
            para_styles.push("Note");
        }
        let (source, target) = (text(&mut s, 50.0, "Source text\nof two paragraphs"), text(&mut s, 200.0, "Target one\n\nand two\nand three"));
        // A table of three cells, the last one empty.
        let grid = StoryId(exec(&mut s, "frame.create", json!({"rect": [50, 350, 450, 450], "content": "text"}))["story"].as_u64().unwrap());
        let table = exec(&mut s, "table.insert", json!({"rows": 1, "cols": 3}))["table"].as_u64().unwrap();
        s.edit(|d, _| {
            for (col, content) in ["a ton", "one\ntwo"].into_iter().enumerate() {
                d.text_story_mut(grid, Some(CellAddr { table, row: 0, col })).unwrap().insert(0, content);
            }
            Ok(())
        })
        .unwrap();
        docs.push((source, target.1, (grid, table), para_styles));
    }
    let mut r = Rng(0xD15E_A5E5);
    let mut compared = 0;
    for case in 0..240 {
        let (from, to) = (r.below(2), r.below(2));
        let (frame, source) = docs[from].0;
        let (_, target, (grid, table), _) = docs[to];
        exec(&mut s, "file.activate", json!({"index": from}));
        let styles = &docs[from].3;
        s.edit(|d, _| {
            randomize_text(d.story_mut(source).unwrap(), styles, &mut r);
            Ok(())
        })
        .unwrap();
        exec(&mut s, "file.activate", json!({"index": to}));
        let styles = &docs[to].3;
        let cells: Vec<Option<CellAddr>> = (0..3).map(|col| Some(CellAddr { table, row: 0, col })).collect();
        s.edit(|d, _| {
            randomize_text(d.story_mut(target).unwrap(), styles, &mut r);
            for cell in &cells {
                randomize_text(d.text_story_mut(grid, *cell).unwrap(), styles, &mut r);
            }
            Ok(())
        })
        .unwrap();
        // A range of the text, or some cells: each text looked at, with the part that takes the attributes.
        let part = |s: &Session, story, cell| doc(s).text_story(story, cell).unwrap().text.len();
        let in_cells = r.below(3) == 0;
        let parts: Vec<(StoryId, Option<CellAddr>, Option<std::ops::Range<usize>>)> = if in_cells {
            let (a, b) = (r.below(3), r.below(3));
            let taken = a.min(b)..=a.max(b);
            cells.iter().enumerate().map(|(col, cell)| (grid, *cell, taken.contains(&col).then(|| 0..part(&s, grid, *cell)))).collect()
        } else {
            let len = part(&s, target, None);
            let (a, b) = (r.below(len), r.below(len));
            vec![(target, None, Some(a.min(b)..a.max(b) + 1))]
        };
        let at = r.below(10);
        let shift = r.below(4) == 0;
        let on = random_options(&mut s, &mut r);
        let src = s.documents()[from].doc.clone();
        let (para, chars) = look(&src, source, at);
        let (para, chars) = (shown(&para, &src), shown(&chars, &src));
        let was = doc(&s).clone();
        let before = steps(&s);

        // The character at byte `at`, wherever it was laid out.
        exec(&mut s, "file.activate", json!({"index": from}));
        let Some(point) = caret(&mut s, source, at) else { continue };
        let picked = super::super::text::char_under(&s, frame, Point::new(point.x + 0.5, point.y), "test").unwrap();
        if picked.1 != at {
            continue;
        }
        compared += 1;
        exec(&mut s, "file.activate", json!({"index": to}));
        if in_cells {
            let cols: Vec<usize> = parts.iter().enumerate().filter(|(_, p)| p.2.is_some()).map(|(col, _)| col).collect();
            exec(&mut s, "table.select", json!({"story": grid.0, "table": table, "rows": [0, 0], "cols": [cols[0], cols[cols.len() - 1]]}));
        } else {
            let range = parts[0].2.clone().unwrap();
            exec(&mut s, "text.select", json!({"story": target.0, "anchor": range.start, "focus": range.end}));
        }
        exec(&mut s, "eyedropper.clear", json!({}));
        let result =
            s.execute("eyedropper.pickUp", &json!({"from": {"frame": frame.0, "point": [point.x + 0.5, point.y]}, "doc": from, "shift": shift}));
        let on = |attr: Option<super::options::Attr>, set: AttributeSet| {
            attr.is_some_and(|attr| ATTRIBUTES.iter().any(|a| a.attr == attr && a.set == set && on.contains(&a.key)))
                && !(shift && set == AttributeSet::Character)
        };
        let any = ATTRIBUTES.iter().any(|a| matches!(a.set, AttributeSet::Character | AttributeSet::Paragraph) && on(Some(a.attr), a.set));
        let what = format!("case {case}: document {from} byte {at} to document {to} {parts:?}, shift {shift}");
        assert_eq!(result.is_ok(), any, "{what}: {result:?}");
        let now = doc(&s);
        for (story, cell, range) in &parts {
            let (st, old) = (now.text_story(*story, *cell).unwrap(), was.text_story(*story, *cell).unwrap());
            assert_eq!(st.text, old.text, "{what}");
            for i in 0..st.text.len().max(1) {
                let touched = |range: &std::ops::Range<usize>| {
                    old.para_at(range.start) <= old.para_at(i) && old.para_at(i) <= old.para_at(range.end.saturating_sub(1))
                };
                let takes_para = any && range.as_ref().is_some_and(touched);
                let takes_chars = any && range.as_ref().is_some_and(|r| r.contains(&i) || old.text.is_empty());
                let ((now_para, now_chars), (was_para, was_chars)) = (look_in(now, st, i), look_in(&was, old, i));
                let (now_para, now_chars) = (shown(&now_para, now), shown(&now_chars, now));
                let (was_para, was_chars) = (shown(&was_para, &was), shown(&was_chars, &was));
                for key in ParaAttrs::all_keys() {
                    let k = camel(key);
                    let want = if takes_para && on(para_option(key), AttributeSet::Paragraph) { &para } else { &was_para };
                    assert_eq!(now_para[&k], want[&k], "{what}: {key} of the paragraph at {i} of {cell:?}");
                }
                for key in CharAttrs::all_keys() {
                    let k = camel(key);
                    let want = if takes_chars && on(char_option(key), AttributeSet::Character) { &chars } else { &was_chars };
                    assert_eq!(now_chars[&k], want[&k], "{what}: {key} at {i} of {cell:?}");
                }
            }
        }
        assert!(steps(&s) <= before + 1, "{what}: at most one step");
        if from != to {
            assert_eq!(*s.documents()[from].doc, *src, "{what}: the source document stays");
            // The next case starts from the documents as they were made.
            if steps(&s) > before {
                exec(&mut s, "edit.undo", json!({}));
            }
        }
    }
    assert!(compared > 100, "enough cases picked the character they meant to: {compared}");
}

fn camel(snake: &str) -> String {
    let mut words = snake.split('_');
    let first = words.next().unwrap_or_default().to_string();
    words.fold(first, |out, w| out + &w[..1].to_uppercase() + &w[1..])
}
