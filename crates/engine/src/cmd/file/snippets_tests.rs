//! Snippets: written from a selection, read back, and placed in other documents and from the place cursor.

use std::sync::Arc;

use designcraft_doc::{Document, ItemId};
use designcraft_geom::{Point, Rect};
use serde_json::{Value, json};

use super::place_replace_tests::{png, session};
use super::{base64_decode, base64_encode};
use crate::Session;

fn document(s: &Session) -> &Arc<Document> {
    &s.doc().unwrap().doc
}

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

fn message(s: &mut Session, id: &str, p: Value) -> String {
    s.execute(id, &p).unwrap_err().to_string()
}

/// A rectangle in "Brand Red" on layer "Art", a frame of text in "Heading" on layer "Text" and a picture, all selected.
fn source() -> Session {
    let mut s = session();
    run(&mut s, "swatch.create", json!({"name": "Brand Red", "color": "#ff0000"}));
    run(&mut s, "swatch.create", json!({"name": "Unused", "color": "#00ff00"}));
    let [text, art] = ["Text", "Art"].map(|name| run(&mut s, "layer.new", json!({"name": name}))["id"].clone());
    run(&mut s, "layer.activate", json!({"id": art}));
    run(&mut s, "frame.create", json!({"rect": [60, 70, 160, 130]}));
    run(&mut s, "object.fill", json!({"swatch": "Brand Red"}));
    run(&mut s, "layer.activate", json!({"id": text}));
    run(&mut s, "style.paragraph.create", json!({"name": "Heading"}));
    run(&mut s, "style.paragraph.create", json!({"name": "Unused"}));
    let frame = run(&mut s, "frame.create", json!({"rect": [80, 200, 280, 260], "content": "text", "text": "Title", "caret": false}));
    run(&mut s, "text.select", json!({"story": frame["story"], "anchor": 0, "focus": 5}));
    run(&mut s, "style.paragraph.apply", json!({"name": "Heading"}));
    run(&mut s, "file.place", json!({"base64": png(40, 40), "name": "photo.png", "x": 300, "y": 90, "width": 40}));
    run(&mut s, "edit.selectAll", json!({}));
    assert_eq!(s.doc().unwrap().selection.items.len(), 3);
    s
}

fn snippet(s: &mut Session) -> Value {
    run(s, "snippet.export", json!({}))["base64"].clone()
}

fn boxes(s: &Session) -> Vec<Rect> {
    let st = s.doc().unwrap();
    let mut boxes: Vec<Rect> = st.selection.items.iter().map(|id| st.doc.item(*id).unwrap().bounds()).collect();
    boxes.sort_by(|a, b| a.x0.total_cmp(&b.x0));
    boxes
}

fn union(boxes: &[Rect]) -> Rect {
    boxes.iter().copied().reduce(|a, b| a.union(b)).unwrap()
}

/// `a` are `b` moved so that the top left of their union is at `at`.
fn assert_moved(a: &[Rect], b: &[Rect], at: Point) {
    assert_eq!(a.len(), b.len());
    let by = at - union(b).origin();
    for (a, b) in a.iter().zip(b) {
        let b = *b + by;
        let off = [a.x0 - b.x0, a.y0 - b.y0, a.x1 - b.x1, a.y1 - b.y1];
        assert!(off.iter().all(|v| v.abs() < 0.01), "{a:?} is not {b:?}");
    }
}

/// The way of the place: x and y, the `position` named, the preference, and what is left without a point.
#[test]
fn a_snippet_lands_at_the_point_or_where_it_was() {
    let mut a = source();
    let (before, undo) = (Arc::clone(document(&a)), a.doc().unwrap().history.undo.len());
    let there = boxes(&a);
    let r = run(&mut a, "snippet.export", json!({}));
    assert_eq!((&r["items"], &r["warnings"]), (&json!(3), &json!([])));
    assert!(Arc::ptr_eq(&before, document(&a)) && a.doc().unwrap().history.undo.len() == undo);
    let own = run(&mut a, "snippet.export", json!({"format": "designcraft"}))["base64"].clone();
    let at = |x: f64, y: f64| Point::new(x, y);
    let (here, home) = (at(200.0, 300.0), union(&there).origin());
    let given = json!({"x": 200, "y": 300});
    // Preference on original location, the parameters, where the objects go, whether a note says why.
    let cases = [
        (false, given.clone(), here, false),
        (true, given.clone(), here, false),
        (false, json!({}), home, true),
        (true, json!({}), home, false),
        (false, json!({"x": 200, "y": 300, "position": "original"}), home, false),
        (true, json!({"x": 200, "y": 300, "position": "cursor"}), here, false),
    ];
    for bytes in [r["base64"].clone(), own] {
        // Another page size and binding than the source's: a snippet says where its own spread began.
        for size in [json!({}), json!({"width": 900, "height": 300, "facingPages": false})] {
            for (original, p, to, noted) in &cases {
                let mut b = Session::new();
                run(&mut b, "file.new", size.clone());
                run(&mut b, "prefs.set", json!({"snippetImportOriginalLocation": original}));
                let r = run(&mut b, "snippet.place", crate::cmd::with_param(p, "base64", bytes.clone()));
                assert_moved(&boxes(&b), &there, *to);
                assert_eq!((&r["position"], r["note"].is_string()), (&json!(if *to == here { "cursor" } else { "original" }), *noted), "{p}");
                run(&mut b, "edit.undo", json!({}));
                assert!(document(&b).spreads[0].items.is_empty(), "one step");
            }
        }
    }
    let mut b = session();
    let refused = message(&mut b, "snippet.place", json!({"base64": r["base64"], "position": "cursor"}));
    assert!(refused.contains("needs `x` and `y`"), "{refused}");
    assert!(message(&mut b, "prefs.set", json!({"snippetImportOriginalLocation": "maybe"})).contains("must be true or false"));
}

/// The document's own definitions stay, what it lacks comes along, unused things don't, and a locked layer gets nothing.
#[test]
fn a_snippet_takes_the_definitions_and_layers_of_the_document() {
    let bytes = snippet(&mut source());
    let mut s = session();
    run(&mut s, "swatch.create", json!({"name": "Brand Red", "color": "#0000ff"}));
    let blue = document(&s).swatch("Brand Red").unwrap().value.clone();
    let active = s.doc().unwrap().active_layer;
    let locked = run(&mut s, "layer.new", json!({"name": "Text"}))["id"].clone();
    run(&mut s, "layer.set", json!({"id": locked, "locked": true}));
    run(&mut s, "layer.activate", json!({"id": active.0}));
    let layers = document(&s).layers.len();
    let r = run(&mut s, "snippet.place", json!({"base64": bytes, "x": 0, "y": 0}));
    assert_eq!((&r["conflicts"], &r["lockedLayers"], &r["layersCreated"]), (&json!(["Brand Red"]), &json!(["Text"]), &json!(["Art"])));
    let d = document(&s);
    assert_eq!(d.swatch("Brand Red").unwrap().value, blue);
    assert!(d.styles.para("Heading").is_some() && d.styles.para("Unused").is_none() && d.swatch("Unused").is_none());
    let on = |name: &str| {
        r["ids"].as_array().unwrap().iter().filter_map(|id| d.item(ItemId(id.as_u64()?))).filter(|it| d.layer(it.layer).unwrap().name == name).count()
    };
    assert_eq!((on("Art"), on("Text"), d.layers[0].name.as_str()), (1, 0, "Art"), "the new layer is in front");
    run(&mut s, "edit.undo", json!({}));
    let d = document(&s);
    assert!(d.styles.para("Heading").is_none() && d.layers.len() == layers);

    // Back where it came from, nothing differs, though the file keeps less of a style than the document does.
    let mut s = source();
    let names = document(&s).layers.len();
    let r = run(&mut s, "snippet.place", json!({"base64": bytes}));
    assert!(r.get("conflicts").is_none() && r.get("layersCreated").is_none(), "{r}");
    assert_eq!(document(&s).layers.len(), names);
}

/// A picture's bytes and the objects' places survive a second snippet made from the placed objects.
#[test]
fn a_snippet_of_placed_objects_is_the_same_again() {
    let mut a = source();
    let there = boxes(&a);
    let mut bytes = snippet(&mut a);
    for _ in 0..2 {
        let mut b = session();
        run(&mut b, "snippet.place", json!({"base64": bytes}));
        assert_moved(&boxes(&b), &there, union(&there).origin());
        let picture = document(&b).assets.values().next().unwrap().data.load().unwrap();
        assert_eq!(*picture, base64_decode(&png(40, 40)));
        assert!(document(&b).stories.values().any(|story| story.text == "Title"));
        bytes = snippet(&mut b);
    }
}

#[test]
fn what_is_no_snippet_is_refused_with_the_reason_and_changes_nothing() {
    let mut a = source();
    let idml = run(&mut a, "file.exportIdml", json!({}))["base64"].clone();
    let good = String::from_utf8(base64_decode(snippet(&mut a).as_str().unwrap())).unwrap();
    let deep = format!("{}{}{}</Document>", "<?aid SnippetType=\"PageItem\"?><Document>", "<Group>".repeat(70), "</Group>".repeat(70));
    let old = "<?aid SnippetType=\"PageItem\"?><SnippetRoot/>";
    let files = [
        ("bad.idms", good.replace("SnippetType", "Other").into_bytes(), "marks the file"),
        ("trunc.idms", good.as_bytes()[..good.len() / 2].to_vec(), ""),
        ("package.idms", base64_decode(idml.as_str().unwrap()), "as a layout page"),
        ("deep.idms", deep.into_bytes(), ""),
        ("noise.idms", vec![7; 300], ""),
        ("empty.idms", Vec::new(), ""),
        ("old.inds", good.clone().into_bytes(), "older snippet format"),
        ("old.xml", old.into(), "older snippet format"),
    ];
    let mut s = session();
    let before = Arc::clone(document(&s));
    let mut queue = Vec::new();
    for (name, bytes, reason) in files {
        let file = json!({"base64": base64_encode(&bytes), "name": name});
        for command in ["snippet.place", "file.place"] {
            let refused = message(&mut s, command, file.clone());
            assert!(refused.contains("Not a snippet file: ") && refused.contains(reason), "{name}: {refused}");
        }
        queue.push(file);
    }
    let bad = queue.len();
    queue.push(json!({"base64": base64_encode(good.as_bytes()), "name": "good.idms"}));
    let r = run(&mut s, "place.load", json!({"files": queue}));
    assert_eq!((r["refused"].as_array().unwrap().len(), &r["remaining"]), (bad, &json!(1)), "the rest of the files load");
    assert!(Arc::ptr_eq(&before, document(&s)));
}

/// Files wait in the order they were chosen, and each click is a step of its own. The click's `position` is for that click.
#[test]
fn snippets_and_pictures_take_turns_in_the_place_cursor() {
    let mut a = source();
    let there = boxes(&a);
    let one = json!({"base64": snippet(&mut a), "name": "one.idms"});
    let mut s = session();
    let files = [one.clone(), json!({"base64": png(30, 20), "name": "two.png"}), one.clone()];
    run(&mut s, "place.load", json!({"files": files}));
    assert!(message(&mut s, "place.drop", json!({"x": 0, "y": 0, "frame": 1})).contains("isn't placed into a frame"));
    run(&mut s, "place.drop", json!({"x": 50, "y": 60}));
    assert_moved(&boxes(&s), &there, Point::new(50.0, 60.0));
    let label = |s: &Session| s.doc().unwrap().history.undo.last().unwrap().label.clone();
    assert_eq!(label(&s), "Place Snippet");
    run(&mut s, "place.drop", json!({"x": 10, "y": 10}));
    assert_eq!(label(&s), "Place");
    // Undo takes away nothing that a waiting snippet needs.
    run(&mut s, "edit.undo", json!({}));
    run(&mut s, "place.drop", json!({"x": 5, "y": 5, "position": "original"}));
    assert_moved(&boxes(&s), &there, union(&there).origin());
    assert!(s.loaded.is_none() && s.tool_id() == "selection");

    run(&mut s, "file.place", crate::cmd::with_param(&one, "loadCursor", json!(true)));
    let steps = s.doc().unwrap().history.undo.len();
    run(&mut s, "place.cancel", json!({}));
    assert!(s.loaded.is_none() && s.doc().unwrap().history.undo.len() == steps);
}

#[test]
fn a_snippet_needs_objects_and_writes_its_file_by_the_name() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = source();
    let there = boxes(&s);
    for name in ["part.idms", "part.designcraft"] {
        let path = dir.path().join(name);
        run(&mut s, "snippet.export", json!({"path": path}));
        let bytes = std::fs::read(&path).unwrap();
        assert_eq!(designcraft_idml::snippet::is_snippet(&bytes), name.ends_with(".idms"), "{name}");
        let mut b = session();
        run(&mut b, "snippet.place", json!({"path": path, "position": "original"}));
        assert_moved(&boxes(&b), &there, union(&there).origin());
    }
    run(&mut s, "edit.deselectAll", json!({}));
    let path = dir.path().join("none.idms");
    assert!(message(&mut s, "snippet.export", json!({"path": path})).contains("Select the objects to save as a snippet"));
    assert!(!path.exists());
}

/// A picture the file only links to is linked to its file, which is looked for beside the snippet too.
#[test]
fn a_linked_picture_of_a_snippet_is_found_beside_it() {
    let dir = tempfile::tempdir().unwrap();
    let picture = base64_decode(&png(40, 40));
    std::fs::write(dir.path().join("photo.png"), &picture).unwrap();
    let file = r#"<?aid SnippetType="PageItem"?><Document><Spread Self="s"><Rectangle Self="r" ItemTransform="1 0 0 1 0 0"><Properties><PathGeometry><GeometryPathType PathOpen="false"><PathPointArray><PathPointType Anchor="0 0" LeftDirection="0 0" RightDirection="0 0"/><PathPointType Anchor="0 40" LeftDirection="0 40" RightDirection="0 40"/><PathPointType Anchor="40 40" LeftDirection="40 40" RightDirection="40 40"/></PathPointArray></GeometryPathType></PathGeometry></Properties><Image Self="i" ItemTransform="1 0 0 1 0 0"><Properties><GraphicBounds Left="0" Top="0" Right="40" Bottom="40"/></Properties><Link Self="l" LinkResourceURI="file:/gone/photo.png"/></Image></Rectangle></Spread></Document>"#;
    let path = dir.path().join("linked.idms");
    std::fs::write(&path, file).unwrap();
    let mut s = session();
    let r = run(&mut s, "snippet.place", json!({"path": path, "x": 10, "y": 20}));
    assert_eq!(r["items"], 1);
    // Without layers in the file, the active one takes the objects.
    let d = document(&s);
    let it = d.item(ItemId(r["ids"][0].as_u64().unwrap())).unwrap();
    assert_eq!(it.layer, s.doc().unwrap().active_layer);
    let asset = d.assets.values().next().unwrap();
    assert!(std::path::Path::new(asset.link.as_deref().unwrap()).is_file(), "{:?}", asset.link);
    assert_eq!(*asset.data.load().unwrap(), picture);
}
