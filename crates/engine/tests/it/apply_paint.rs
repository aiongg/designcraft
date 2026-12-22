//! Colour on an object named by id, on one anchored in text, and on the image inside a frame.
use designcraft_doc::{AnchoredObject, AnchoredSel, CellAddr, Item, ItemId};
use designcraft_engine::{
    Session,
    cmd::{base64_encode, paint::target_ref},
};
use image::ImageEncoder;
use serde_json::{Value, json};

const CYAN: &str = "C=100 M=0 Y=0 K=0";

fn session() -> Session {
    let mut s = Session::new();
    s.execute("file.new", &json!({})).unwrap();
    s
}

fn frame(s: &mut Session, params: Value) -> u64 {
    s.execute("frame.create", &params).unwrap()["id"].as_u64().unwrap()
}

fn undo_len(s: &Session) -> usize {
    s.active().unwrap().history.undo.len()
}

fn deselect(s: &mut Session) {
    s.execute("selection.set", &json!({"ids": []})).unwrap();
}

/// A text frame holding a box in its text, a group in its text, a box in a footnote and a box in a
/// table cell: the frame, and each box with the anchored object it is or is in.
fn hosts() -> (Session, ItemId, Vec<(ItemId, AnchoredSel)>) {
    let mut s = session();
    let host = ItemId(frame(&mut s, json!({"rect": [72, 72, 400, 500], "content": "text", "text": "One two three four."})));
    let sid = s.doc().unwrap().doc.item(host).unwrap().text_frame().unwrap().story;
    let ids: Vec<u64> = (0..5).map(|k| frame(&mut s, json!({"rect": [450 + 30 * k, 450, 470 + 30 * k, 470], "content": "unassigned"}))).collect();
    let group = s.execute("object.group", &json!({"ids": [ids[1], ids[2]]})).unwrap()["id"].clone();
    for id in [json!(ids[0]), group] {
        s.execute("anchored.insert", &json!({"ids": [id], "story": sid.0, "pos": 4})).unwrap();
    }
    s.execute("table.insert", &json!({"story": sid.0, "pos": 0, "rows": 1, "cols": 1})).unwrap();
    let table = *s.doc().unwrap().doc.story(sid).unwrap().tables.keys().next().unwrap();
    s.execute("anchored.insert", &json!({"ids": [ids[3]], "story": sid.0, "table": table, "row": 0, "col": 0, "pos": 0})).unwrap();
    let note = s
        .edit(|d, _| {
            let boxed: Item = (*d.take_item(ItemId(ids[4])).unwrap()).clone();
            let st = d.story_mut(sid).unwrap();
            let at = st.text.find("three").unwrap();
            let note = st.insert_note(at, "note", Default::default()).unwrap();
            st.note_mut(note).unwrap().text.insert_object(0, AnchoredObject::new(boxed, Default::default()));
            Ok(note)
        })
        .unwrap();
    deselect(&mut s);
    let mut found = Vec::new();
    let d = s.doc().unwrap().doc.clone();
    for cell in [None, Some(CellAddr { table, row: 0, col: 0 }), Some(CellAddr::footnote(note))] {
        for (index, o) in d.text_story(sid, cell).unwrap().objects.iter().enumerate() {
            let id = o.item.children().last().map_or(o.item.id, |c| c.id);
            found.push((id, AnchoredSel { story: sid, index, cell }));
        }
    }
    assert_eq!(found.len(), 4);
    (s, host, found)
}

/// Each object anchored in text takes the paint itself, by the name `document.hit` gives it and by its
/// id: not the frame around it, and not the selection. One undo step; the same paint again is none.
#[test]
fn paint_on_an_anchored_object_changes_it_and_not_its_host() {
    let (mut s, host, found) = hosts();
    for (id, sel) in found {
        for to in [target_ref(id, Some(sel)), json!(id.0)] {
            let before = s.doc().unwrap().doc.clone();
            let undo = undo_len(&s);
            let params = json!({"to": to, "slot": "stroke", "paint": {"swatch": CYAN, "tint": 0.5}});
            assert_eq!(s.execute("object.applyPaint", &params).unwrap()["changed"], 1, "{to}");
            let d = s.doc().unwrap().doc.clone();
            let stroke = &d.anchored_item(id).unwrap().stroke;
            assert_eq!((stroke.swatch.as_str(), stroke.tint), (CYAN, 0.5), "{to}");
            assert!(stroke.weight > 0.0, "{to}: a weight to show it with");
            assert_eq!(d.item(host), before.item(host), "{to}: the frame around it stays");
            assert_ne!(d.story(sel.story).unwrap().rev, before.story(sel.story).unwrap().rev, "{to}: its text is composed again");
            assert!(s.doc().unwrap().selection.is_empty());
            assert_eq!(undo_len(&s), undo + 1, "{to}");
            s.execute("object.applyPaint", &params).unwrap();
            assert_eq!(undo_len(&s), undo + 1, "{to}: the same paint again");
            s.execute("edit.undo", &json!({})).unwrap();
            assert_eq!(s.doc().unwrap().doc.anchored_item(id), before.anchored_item(id), "{to}");
        }
    }
}

/// A lock on the object, its layer or the frame around it refuses the paint, and leaves no swatch.
#[test]
fn paint_on_a_locked_object_is_refused_and_leaves_nothing() {
    let (mut s, host, found) = hosts();
    let boxed = ItemId(frame(&mut s, json!({"rect": [10, 10, 40, 40], "content": "unassigned"})));
    let layer = s.execute("layer.new", &json!({"name": "Locked"})).unwrap()["id"].clone();
    let layered = frame(&mut s, json!({"rect": [10, 50, 40, 90], "content": "unassigned"}));
    s.execute("object.setLayer", &json!({"ids": [layered], "layer": layer})).unwrap();
    s.execute("layer.set", &json!({"id": layer, "locked": true})).unwrap();
    s.execute("object.setFlags", &json!({"ids": [host.0, boxed.0], "locked": true})).unwrap();
    let names = found.iter().map(|(id, sel)| target_ref(*id, Some(*sel))).chain([json!(boxed.0), json!(layered)]);
    for to in names.collect::<Vec<_>>() {
        let before = s.doc().unwrap().doc.clone();
        let paint = json!({"color": {"model": "rgb", "r": 0.2, "g": 0.4, "b": 0.6}});
        let e = s.execute("object.applyPaint", &json!({"to": to, "slot": "fill", "paint": paint})).unwrap_err();
        assert_eq!(e.to_string(), "That object is locked", "{to}");
        assert_eq!(s.doc().unwrap().doc, before, "{to}");
    }
}

/// Colour commands act on a selected anchored object, not on the colours of new shapes.
#[test]
fn a_selected_anchored_object_takes_the_colour_commands() {
    let (mut s, _, found) = hosts();
    let (id, sel) = found.into_iter().find(|(_, sel)| sel.cell.is_none() && sel.index == 0).unwrap();
    let id = sel.object(&s.doc().unwrap().doc).map_or(id, |o| o.item.id);
    s.execute("anchored.select", &json!({"story": sel.story.0, "index": sel.index})).unwrap();
    let new = s.doc().unwrap().doc.settings.new_object.clone();
    let look = |s: &Session| s.doc().unwrap().doc.anchored_item(id).map(|i| (i.fill.clone(), i.stroke.clone())).unwrap();
    for (cmd, params) in [
        ("object.fill", json!({"swatch": CYAN})),
        ("object.stroke", json!({"swatch": CYAN, "weight": 3})),
        ("object.color", json!({"color": "#336699"})),
        ("object.swapFillStroke", json!({})),
        ("object.gradient", json!({"angle": 30})),
        ("object.defaultFillStroke", json!({})),
    ] {
        let before = look(&s);
        s.execute(cmd, &params).unwrap();
        assert_ne!(look(&s), before, "{cmd}");
    }
    assert_eq!(s.doc().unwrap().doc.settings.new_object, new);
}

fn png(color: image::ExtendedColorType, px: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    image::codecs::png::PngEncoder::new(&mut out).write_image(px, 2, 2, color).unwrap();
    out
}

fn place(s: &mut Session, name: &str, bytes: &[u8]) -> ItemId {
    deselect(s);
    let placed = s.execute("file.place", &json!({"base64": base64_encode(bytes), "name": name, "x": 20, "y": 20, "width": 100})).unwrap();
    ItemId(placed["id"].as_u64().unwrap())
}

/// With the images selected inside their frames, only the greyscale one takes a colour; a gradient, a
/// colour image, a vector graphic and a stroke are refused. The frames keep their own paint.
#[test]
fn only_a_greyscale_image_inside_its_frame_takes_a_colour() {
    let mut s = session();
    let grey = place(&mut s, "grey.png", &png(image::ExtendedColorType::L8, &[0, 80, 160, 255]));
    let rgb = place(&mut s, "rgb.png", &png(image::ExtendedColorType::Rgb8, &[200, 30, 60, 10, 90, 40, 5, 6, 70, 255, 255, 0]));
    let svg = place(&mut s, "art.svg", br#"<svg xmlns="http://www.w3.org/2000/svg" width="20" height="20"><rect width="20" height="20"/></svg>"#);
    let gradient = s.execute("object.gradient", &json!({"ids": [rgb.0], "angle": 0})).unwrap()["swatch"].clone();
    let frames = |s: &Session| [grey, rgb, svg].map(|id| s.doc().unwrap().doc.item(id).map(|i| (i.fill.clone(), i.stroke.clone())));
    let image_fill = |s: &Session, id| s.doc().unwrap().doc.item(id).unwrap().graphic().unwrap().fill.clone();
    let paint = frames(&s);

    for (ids, cmd, params) in [
        (vec![rgb], "object.fill", json!({"swatch": CYAN})),
        (vec![svg], "object.fill", json!({"swatch": CYAN})),
        (vec![rgb], "object.color", json!({"color": "#123456"})),
        (vec![grey], "object.fill", json!({"swatch": gradient})),
        (vec![grey], "object.gradient", json!({"angle": 10})),
        (vec![grey], "object.stroke", json!({"swatch": CYAN})),
    ] {
        s.execute("selection.set", &json!({"ids": ids.iter().map(|i| i.0).collect::<Vec<_>>(), "content": true})).unwrap();
        let before = s.doc().unwrap().doc.clone();
        s.execute(cmd, &params).unwrap_err();
        assert_eq!(s.doc().unwrap().doc, before, "{cmd} {params} on {ids:?}");
    }

    s.execute("selection.set", &json!({"ids": [grey.0, rgb.0, svg.0], "content": true})).unwrap();
    let undo = undo_len(&s);
    let r = s.execute("object.fill", &json!({"swatch": CYAN, "tint": 0.5})).unwrap();
    assert_eq!((&r["changed"], &r["total"], &r["target"]), (&json!(1), &json!(3), &json!("graphic")));
    assert_eq!((image_fill(&s, grey).swatch.as_str(), image_fill(&s, grey).tint), (CYAN, 0.5));
    assert!(image_fill(&s, rgb).is_none() && image_fill(&s, svg).is_none());
    assert_eq!(frames(&s), paint, "the frames keep their paint");
    assert_eq!(undo_len(&s), undo + 1);
    s.execute("object.fill", &json!({"ids": [grey.0], "content": true, "swatch": "[None]"})).unwrap();
    assert!(image_fill(&s, grey).is_none(), "[None] takes the colour off");
}
