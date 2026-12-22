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
    let host = ItemId(frame(&mut s, json!({"rect": [72, 72, 400, 500], "content": "text"})));
    let sid = s.doc().unwrap().doc.item(host).unwrap().text_frame().unwrap().story;
    s.execute("text.insert", &json!({"text": "One two three four."})).unwrap();
    let table = s.execute("table.insert", &json!({"rows": 1, "cols": 1})).unwrap()["table"].as_u64().unwrap();
    let ids: Vec<u64> = (0..5).map(|k| frame(&mut s, json!({"rect": [450 + 30 * k, 450, 470 + 30 * k, 470], "content": "unassigned"}))).collect();
    let group = s.execute("object.group", &json!({"ids": [ids[1], ids[2]]})).unwrap()["id"].clone();
    for id in [json!(ids[0]), group] {
        s.execute("anchored.insert", &json!({"ids": [id], "story": sid.0, "pos": 4})).unwrap();
    }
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
    // The special swatches and a spot colour are colours like any other.
    s.execute("swatch.create", &json!({"name": "Spot", "color": "#c02010", "spot": true})).unwrap();
    for name in ["[Paper]", "[Registration]", "[Black]", "Spot"] {
        s.execute("object.fill", &json!({"ids": [grey.0], "content": true, "swatch": name})).unwrap();
        assert_eq!(image_fill(&s, grey).swatch, name);
    }
}

/// A swatch named `from` another document means that document's swatch wherever the paint lands (an
/// object, a gradient stop, the list): one defined differently here comes in as "<name> 2", one
/// defined alike is used as it is. One undo step here, and the other document stays as it was.
#[test]
fn a_swatch_from_another_document_is_brought_in_with_the_paint() {
    let mut s = session();
    for (name, color) in [("Accent", "#1020c0"), ("Match", "#108040")] {
        s.execute("swatch.create", &json!({"name": name, "color": color})).unwrap();
    }
    let from = s.doc().unwrap();
    let (key, source) = (json!([from.uid, from.identity_epoch]), from.doc.clone());
    s.execute("file.new", &json!({})).unwrap();
    for (name, color) in [("Accent", "#c02010"), ("Match", "#108040")] {
        s.execute("swatch.create", &json!({"name": name, "color": color})).unwrap();
    }
    let here = s.doc().unwrap();
    let to = json!([here.uid, here.identity_epoch]);
    let id = frame(&mut s, json!({"rect": [10, 10, 60, 60], "content": "unassigned"}));
    let before = s.doc().unwrap().doc.clone();

    for (name, named_here) in [("Accent", "Accent 2"), ("Match", "Match")] {
        let stops = json!([{"location": 0, "swatch": "Accent"}, {"location": 100, "swatch": name, "from": key}]);
        let routes = [
            ("object.applyPaint", json!({"to": id, "slot": "fill", "paint": {"swatch": name, "from": key}})),
            ("object.gradient", json!({"ids": [id], "stops": stops})),
            ("swatch.copy", json!({"names": [name], "from": key, "to": to})),
        ];
        for (cmd, params) in routes {
            let undo = undo_len(&s);
            s.execute(cmd, &params).unwrap();
            let d = s.doc().unwrap().doc.clone();
            let brought = d.swatch(named_here).unwrap();
            assert!(brought.same_definition(source.swatch(name).unwrap()), "{cmd} {name}");
            assert_eq!(d.swatch("Accent"), before.swatch("Accent"), "{cmd} {name}: this document's own stays");
            let fill = &d.item(ItemId(id)).unwrap().fill.swatch;
            match cmd {
                "object.applyPaint" => assert_eq!(fill, named_here),
                "object.gradient" => {
                    let gradient = designcraft_color::swatch::resolve_gradient(&d.swatches, fill).unwrap();
                    let stops: Vec<_> = gradient.stops.iter().map(|stop| stop.swatch.as_deref()).collect();
                    assert_eq!(stops, [Some("Accent"), Some(named_here)], "the other stop keeps this document's swatch");
                }
                _ => assert_eq!(d.swatches.len(), before.swatches.len() + usize::from(name != named_here)),
            }
            if d != before {
                assert_eq!(undo_len(&s), undo + 1, "{cmd} {name}");
                s.execute("edit.undo", &json!({})).unwrap();
            }
            assert_eq!(s.doc().unwrap().doc.swatches, before.swatches, "{cmd} {name}: undone in one step");
        }
    }
    assert_eq!(s.documents()[0].doc, source);
}

/// Two stops of one gradient that name the same swatch of another document share it: it comes in once,
/// though this document has a different one of that name.
#[test]
fn a_swatch_two_stops_bring_from_another_document_comes_in_once() {
    let mut s = session();
    s.execute("swatch.create", &json!({"name": "Brand", "color": "#1020c0"})).unwrap();
    let from = s.doc().unwrap();
    let key = json!([from.uid, from.identity_epoch]);
    s.execute("file.new", &json!({})).unwrap();
    s.execute("swatch.create", &json!({"name": "Brand", "color": "#c02010"})).unwrap();
    let id = frame(&mut s, json!({"rect": [10, 10, 60, 60], "content": "unassigned"}));
    let listed = |s: &Session| s.doc().unwrap().doc.swatches.iter().filter(|w| !w.hidden).count();
    let before = listed(&s);

    let brand = |at: u32| json!({"location": at, "swatch": "Brand", "from": key});
    let stops = json!([brand(0), {"location": 50, "swatch": "Brand"}, brand(100)]);
    s.execute("object.gradient", &json!({"ids": [id], "stops": stops})).unwrap();

    let d = &s.doc().unwrap().doc;
    let gradient = designcraft_color::swatch::resolve_gradient(&d.swatches, &d.item(ItemId(id)).unwrap().fill.swatch).unwrap();
    let names: Vec<_> = gradient.stops.iter().map(|stop| stop.swatch.as_deref()).collect();
    assert_eq!((names[0], names[1]), (names[2], Some("Brand")));
    assert_ne!(names[0], names[1]);
    assert_eq!(listed(&s), before + 1, "one swatch came in");
}

/// The same clashing swatch dropped again comes in no second time, and a drop that changes nothing
/// leaves no undo step.
#[test]
fn a_clashing_swatch_dropped_again_from_another_document_is_reused() {
    let mut s = session();
    s.execute("swatch.create", &json!({"name": "Brand", "color": "#1020c0"})).unwrap();
    let from = s.doc().unwrap();
    let key = json!([from.uid, from.identity_epoch]);
    s.execute("file.new", &json!({})).unwrap();
    s.execute("swatch.create", &json!({"name": "Brand", "color": "#c02010"})).unwrap();
    let a = frame(&mut s, json!({"rect": [10, 10, 60, 60], "content": "unassigned"}));
    let b = frame(&mut s, json!({"rect": [80, 10, 130, 60], "content": "unassigned"}));
    let drop = |s: &mut Session, id: u64| {
        s.execute("object.applyPaint", &json!({"to": id, "slot": "fill", "paint": {"swatch": "Brand", "from": key}})).unwrap()
    };
    let first = drop(&mut s, a)["swatch"].clone();
    let count = s.doc().unwrap().doc.swatches.len();
    assert_eq!(drop(&mut s, b)["swatch"], first);
    assert_eq!(s.doc().unwrap().doc.swatches.len(), count);
    let undo = undo_len(&s);
    assert_eq!(drop(&mut s, a)["changed"], 0);
    assert_eq!(undo_len(&s), undo);
}

/// A gradient of another document whose swatch is gone there is applied by the stops given with it.
/// Those name that document's swatches too, never this one's of the same name.
#[test]
fn a_gradient_whose_swatch_is_gone_from_its_document_is_applied_by_its_stops() {
    let mut s = session();
    s.execute("swatch.create", &json!({"name": "Brand", "color": "#1020c0"})).unwrap();
    let from = s.doc().unwrap();
    let (key, source) = (json!([from.uid, from.identity_epoch]), from.doc.clone());
    s.execute("file.new", &json!({})).unwrap();
    s.execute("swatch.create", &json!({"name": "Brand", "color": "#c02010"})).unwrap();
    s.execute("swatch.create", &json!({"name": "Deleted", "color": "#c0c0c0"})).unwrap();
    let id = frame(&mut s, json!({"rect": [10, 10, 60, 60], "content": "unassigned"}));
    let stop = |at: u32, name: &str| json!({"location": at, "swatch": name, "color": "#1020c0", "from": key});
    let gradient = json!({"kind": "linear", "stops": [stop(0, "Brand"), stop(100, "Deleted")]});
    let paint = json!({"swatch": "Deleted", "from": key, "gradient": gradient});
    s.execute("object.applyPaint", &json!({"to": id, "slot": "fill", "paint": paint})).unwrap();
    let d = &s.doc().unwrap().doc;
    let applied = designcraft_color::swatch::resolve_gradient(&d.swatches, &d.item(ItemId(id)).unwrap().fill.swatch).unwrap();
    let brought = d.swatch(applied.stops[0].swatch.as_deref().unwrap()).unwrap();
    assert!(brought.same_definition(source.swatch("Brand").unwrap()));
    assert_eq!(applied.stops[1].swatch, None, "a plain colour, not this document's swatch");
}

/// Default takes the colour off an image selected inside its frame, and Swap isn't for it; the frame
/// stays as it is. Beside another object, that object changes and the result says why the image didn't.
#[test]
fn default_and_swap_leave_the_frame_of_a_selected_image_alone() {
    let mut s = session();
    let grey = place(&mut s, "grey.png", &png(image::ExtendedColorType::L8, &[0, 80, 160, 255]));
    let other = ItemId(frame(&mut s, json!({"rect": [200, 10, 260, 60], "content": "unassigned"})));
    s.execute("object.fill", &json!({"ids": [grey.0, other.0], "swatch": CYAN})).unwrap();
    s.execute("object.fill", &json!({"ids": [grey.0], "content": true, "swatch": "[Black]"})).unwrap();
    let look = |s: &Session, id| s.doc().unwrap().doc.item(id).map(|i| (i.fill.clone(), i.stroke.clone())).unwrap();
    let image_fill = |s: &Session| s.doc().unwrap().doc.item(grey).unwrap().graphic().unwrap().fill.clone();
    let framed = look(&s, grey);

    s.execute("selection.set", &json!({"ids": [grey.0], "content": true})).unwrap();
    let before = s.doc().unwrap().doc.clone();
    s.execute("object.swapFillStroke", &json!({})).unwrap_err();
    assert_eq!(s.doc().unwrap().doc, before);
    s.execute("object.defaultFillStroke", &json!({})).unwrap();
    assert!(image_fill(&s).is_none());
    let undo = undo_len(&s);
    assert_eq!(s.execute("object.defaultFillStroke", &json!({})).unwrap()["changed"], 0);
    assert_eq!(undo_len(&s), undo, "nothing left to clear");

    s.execute("selection.set", &json!({"ids": [grey.0, other.0], "content": true})).unwrap();
    let plain = look(&s, other);
    let r = s.execute("object.swapFillStroke", &json!({})).unwrap();
    assert_eq!(r["changed"], 1);
    assert!(r["refusal"].is_string(), "{r}");
    assert_ne!(look(&s, other), plain);
    assert_eq!(look(&s, grey), framed, "the frame stays through all of it");
}

/// Every colour command reads its targets alike: `ids` with `anchored` is refused, null is left out,
/// and an anchored object in a locked frame is refused however it is named.
#[test]
fn colour_commands_agree_on_what_they_are_given() {
    let (mut s, host, found) = hosts();
    let (id, sel) = found[0];
    let anchored = json!({"story": sel.story.0, "index": sel.index});
    let commands = [
        ("object.fill", json!({"swatch": CYAN})),
        ("object.stroke", json!({"swatch": CYAN})),
        ("object.color", json!({"color": "#336699"})),
        ("object.gradient", json!({"angle": 30})),
        ("object.swapFillStroke", json!({})),
        ("object.defaultFillStroke", json!({})),
    ];
    let with = |params: &Value, more: Value| {
        let mut params = params.clone();
        params.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        params
    };
    s.execute("selection.set", &json!({"ids": [host.0]})).unwrap();
    for (cmd, params) in &commands {
        let before = s.doc().unwrap().doc.clone();
        s.execute(cmd, &with(params, json!({"ids": [host.0], "anchored": anchored}))).unwrap_err();
        assert_eq!(s.doc().unwrap().doc, before, "{cmd}: ids and anchored");
        s.execute(cmd, &with(params, json!({"ids": null, "anchored": null}))).unwrap();
        assert_ne!(s.doc().unwrap().doc.item(host), before.item(host), "{cmd}: null is the selection");
    }
    s.execute("text.select", &json!({"story": sel.story.0, "anchor": 0, "focus": 3})).unwrap();
    let frame = s.doc().unwrap().doc.item(host).cloned();
    s.execute("object.color", &json!({"color": "#123456", "anchored": null})).unwrap();
    assert_eq!(s.doc().unwrap().doc.item(host).cloned(), frame, "the selected text, not its frame");
    assert!(s.doc().unwrap().doc.story(sel.story).unwrap().runs().any(|(_, f)| f.over.fill.is_some()));

    s.execute("anchored.select", &json!({"story": sel.story.0, "index": sel.index})).unwrap();
    s.edit(|d, _| {
        d.item_mut(host).unwrap().locked = true;
        Ok(())
    })
    .unwrap();
    for (cmd, params) in &commands {
        for named in [json!({}), json!({"anchored": anchored}), json!({"ids": [id.0]})] {
            // Swap and Default name objects by `ids` only.
            if named.get("anchored").is_some() && params == &json!({}) {
                continue;
            }
            let before = s.doc().unwrap().doc.clone();
            let e = s.execute(cmd, &with(params, named.clone())).unwrap_err();
            assert_eq!(e.to_string(), "That object is locked", "{cmd} {named}");
            assert_eq!(s.doc().unwrap().doc, before, "{cmd} {named}");
        }
    }
}

/// A gradient swatch made or edited with a stop on another document's swatch gets that swatch, not this
/// document's of the same name: it comes in once, in the command's undo step, and a refusal leaves nothing.
#[test]
fn a_gradient_swatch_takes_stops_from_another_document() {
    let mut s = session();
    s.execute("swatch.create", &json!({"name": "Brand", "color": "#1020c0"})).unwrap();
    let from = s.doc().unwrap();
    let (key, source) = (json!([from.uid, from.identity_epoch]), from.doc.clone());
    s.execute("file.new", &json!({})).unwrap();
    s.execute("swatch.create", &json!({"name": "Brand", "color": "#c02010"})).unwrap();
    let plain = json!([{"location": 0, "color": "#ffffff"}, {"location": 100, "color": "#000000"}]);
    s.execute("swatch.create", &json!({"name": "Fade", "gradient": {"stops": plain}})).unwrap();
    let before = s.doc().unwrap().doc.clone();

    let theirs = |at: u32, name: &str| json!({"location": at, "swatch": name, "from": key});
    let good = json!([theirs(0, "Brand"), {"location": 50, "swatch": "Brand"}, theirs(100, "Brand")]);
    let gone = json!([theirs(0, "Brand"), theirs(100, "Gone")]);
    for (cmd, name) in [("swatch.create", "Dusk"), ("swatch.options", "Fade")] {
        let undo = undo_len(&s);
        s.execute(cmd, &json!({"name": name, "gradient": {"stops": gone}})).unwrap_err();
        assert_eq!((&s.doc().unwrap().doc, undo_len(&s)), (&before, undo), "{cmd}: a refusal changes nothing");

        let params = json!({"name": name, "gradient": {"stops": good}});
        s.execute(cmd, &params).unwrap();
        let d = s.doc().unwrap().doc.clone();
        let stops: Vec<_> = designcraft_color::swatch::resolve_gradient(&d.swatches, name).unwrap().stops.iter().map(|s| s.swatch.clone()).collect();
        assert_eq!((&stops[0], stops[1].as_deref()), (&stops[2], Some("Brand")), "{cmd}");
        let brought = d.swatch(stops[0].as_deref().unwrap()).unwrap();
        assert!(brought.same_definition(source.swatch("Brand").unwrap()), "{cmd}: {brought:?}");
        assert_eq!(d.swatch("Brand"), before.swatch("Brand"), "{cmd}");
        assert_eq!(undo_len(&s), undo + 1, "{cmd}");
        s.execute("edit.undo", &json!({})).unwrap();
        assert_eq!(s.doc().unwrap().doc.swatches, before.swatches, "{cmd}: undone in one step");

        // The default swatches, edited with no document open, have no document to take a swatch from.
        designcraft_engine::cmd::edit_swatches(&mut (*before).clone(), cmd, &params).unwrap_err();
    }
}
