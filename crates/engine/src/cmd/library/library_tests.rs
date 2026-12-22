//! Object libraries through their commands: the file, the items, and placing.

use designcraft_doc::Document;
use designcraft_geom::Rect;
use serde_json::{Value, json};

use crate::Session;

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

fn message(s: &mut Session, id: &str, p: Value) -> String {
    s.execute(id, &p).unwrap_err().to_string()
}

fn session() -> Session {
    let mut s = Session::new();
    run(&mut s, "file.new", json!({"pages": 2, "facingPages": false}));
    s
}

/// A selected frame at `x`, 40 wide, with `text` in it or without any.
fn frame(s: &mut Session, x: f64, text: Option<&str>) -> Value {
    let content = if text.is_some() { "text" } else { "shape" };
    let rect = [x, 72.0, x + 40.0, 112.0];
    run(s, "frame.create", json!({"rect": rect, "content": content, "text": text.unwrap_or_default(), "caret": false}))["id"].clone()
}

/// A library in memory with an item for each name, a text frame with the name in it, 60 points from the one before.
fn library(s: &mut Session, names: &[&str]) -> Value {
    let library = run(s, "library.new", json!({}))["library"].clone();
    for (i, name) in names.iter().enumerate() {
        frame(s, 72.0 + 60.0 * i as f64, Some(name));
        run(s, "library.add", json!({"name": name}));
    }
    library
}

fn list(s: &mut Session, library: &Value) -> Vec<Value> {
    run(s, "library.list", json!({"library": library})).as_array().unwrap().clone()
}

fn column(rows: &[Value], key: &str) -> Vec<Value> {
    rows.iter().map(|row| row[key].clone()).collect()
}

fn document(s: &Session) -> &Document {
    &s.doc().unwrap().doc
}

fn steps(s: &Session) -> usize {
    s.doc().unwrap().history.undo.len()
}

fn boxes(s: &Session) -> Vec<Rect> {
    let st = s.doc().unwrap();
    st.selection.items.iter().map(|id| st.doc.item(*id).unwrap().bounds()).collect()
}

fn texts(s: &Session) -> Vec<String> {
    let d = document(s);
    let frames = s.doc().unwrap().selection.items.iter().map(|id| d.item(*id).unwrap().text_frame().unwrap().story);
    frames.map(|story| d.stories[&story].text.clone()).collect()
}

/// The text of a library file of version 1 with `items` (name, snippet).
fn version_1(items: &[(&str, &str)]) -> String {
    let items: Vec<Value> = items.iter().map(|(name, snippet)| json!({"name": name, "description": "d", "snippet": snippet})).collect();
    json!({"items": items}).to_string()
}

fn snippet(s: &mut Session) -> String {
    run(s, "snippet.export", json!({"format": "designcraft"}))["base64"].as_str().unwrap().to_string()
}

#[test]
fn an_item_keeps_its_name_when_updated_and_its_type_once_it_was_chosen() {
    let mut s = session();
    let lib = library(&mut s, &["Logo", "Other"]);
    let ids = column(&list(&mut s, &lib), "id");
    assert_ne!(ids[0], ids[1]);
    let [chosen, plain] = [&ids[0], &ids[1]];
    assert_eq!(run(&mut s, "library.setInfo", json!({"item": chosen, "type": "image", "description": "Primary"})), json!({"changed": true}));
    let before = list(&mut s, &lib);
    assert_eq!(run(&mut s, "library.setInfo", json!({"item": chosen, "name": " Logo ", "type": "image"})), json!({"changed": false}));
    assert!(message(&mut s, "library.setInfo", json!({"item": chosen, "name": "  ", "description": "x"})).contains("Enter a name"));
    assert_eq!(list(&mut s, &lib), before);

    let undo = steps(&s);
    let shape = frame(&mut s, 300.0, None);
    for id in [chosen, plain] {
        run(&mut s, "library.update", json!({"item": id}));
    }
    let after = list(&mut s, &lib);
    assert_eq!(steps(&s), undo + 1, "only the new frame is an edit");
    for key in ["id", "name", "description", "created"] {
        assert_eq!(column(&after, key), column(&before, key), "{key}");
    }
    assert_eq!(column(&after, "type"), ["image", "geometry"]);
    run(&mut s, "library.place", json!({"item": plain}));
    assert_eq!(boxes(&s)[0].x0, 300.0, "the objects are the new ones");
    // Set back to what the objects are, the type follows them again.
    run(&mut s, "library.setInfo", json!({"item": chosen, "type": "geometry"}));
    let text = frame(&mut s, 400.0, Some("t"));
    run(&mut s, "library.update", json!({"item": chosen}));
    assert_eq!(list(&mut s, &lib)[0]["type"], "text");
    // Two objects of different kinds.
    run(&mut s, "selection.set", json!({"ids": [shape, text]}));
    let at = run(&mut s, "library.add", json!({}))["index"].clone();
    let row = list(&mut s, &lib)[at.as_u64().unwrap() as usize].clone();
    assert_eq!((&row["type"], &row["objects"], &row["name"]), (&json!("mixed"), &json!(2), &json!("2 objects")));

    run(&mut s, "selection.set", json!({"ids": []}));
    let before = list(&mut s, &lib);
    for p in [json!({"item": chosen}), json!({})] {
        assert!(message(&mut s, "library.update", p).contains("Select one library item and the objects that replace it"));
    }
    assert!(message(&mut s, "library.add", json!({})).contains("nothing selected"));
    assert_eq!(list(&mut s, &lib), before);
}

#[test]
fn a_page_is_added_whole_or_object_by_object_without_what_isnt_its_own() {
    let mut s = session();
    let lib = library(&mut s, &[]);
    run(&mut s, "frame.create", json!({"spread": {"kind": "parent", "index": 0}, "rect": [10, 10, 60, 30], "content": "text", "text": "Folio"}));
    frame(&mut s, 72.0, Some("Back"));
    let front = frame(&mut s, 150.0, None);
    run(&mut s, "object.lock", json!({"ids": [front]}));
    let hidden = frame(&mut s, 230.0, None);
    run(&mut s, "object.hide", json!({"ids": [hidden]}));
    frame(&mut s, -200.0, None);
    let selection = s.doc().unwrap().selection.clone();

    let r = run(&mut s, "library.addPage", json!({"page": "1", "separate": true}));
    assert_eq!(r["count"], 2);
    assert_eq!(column(&list(&mut s, &lib), "type"), ["text", "geometry"], "back to front");
    let r = run(&mut s, "library.addPage", json!({"page": 0}));
    let row = list(&mut s, &lib).pop().unwrap();
    assert_eq!((&r["count"], &row["name"], &row["type"], &row["objects"]), (&json!(1), &json!("Page 1"), &json!("page"), &json!(2)));
    let r = run(&mut s, "library.addPage", json!({"page": "2", "separate": true}));
    assert_eq!((&r["count"], &r["ids"]), (&json!(0), &json!([])));
    assert!(message(&mut s, "library.addPage", json!({"page": "3"})).contains("no page"));
    assert_eq!(list(&mut s, &lib).len(), 3);
    assert_eq!(s.doc().unwrap().selection, selection);
}

#[test]
fn several_items_are_placed_in_one_step_or_not_at_all() {
    let mut s = session();
    library(&mut s, &["A", "B"]);
    let mut stored: Value = serde_json::from_str(run(&mut s, "library.json", json!({}))["json"].as_str().unwrap()).unwrap();
    let mut broken = stored["items"][0].clone();
    (broken["id"], broken["name"], broken["snippet"]) = (json!("broken"), json!("Broken"), json!("AAAA"));
    stored["items"].as_array_mut().unwrap().push(broken);
    let mut t = session();
    run(&mut t, "library.open", json!({"json": stored.to_string()}));
    let ids = column(run(&mut t, "library.list", json!({})).as_array().unwrap(), "id");

    let undo = steps(&t);
    let refused = message(&mut t, "library.place", json!({"items": ids}));
    assert!(refused.contains("Broken") && document(&t).spreads[0].items.is_empty(), "{refused}");
    assert_eq!(steps(&t), undo);
    // In the order of the call, with the distance they had.
    let own = run(&mut t, "library.bounds", json!({"items": [ids[0], ids[1]]}));
    run(&mut t, "library.place", json!({"items": [ids[1], ids[0]]}));
    assert_eq!(texts(&t), ["B", "A"]);
    let (first, second) = (boxes(&t)[1], boxes(&t)[0]);
    assert_eq!((json!(first.x0), json!(first.y0), json!(second.x1 - first.x0)), (own["x"].clone(), own["y"].clone(), own["width"].clone()));
    assert_eq!(steps(&t), undo + 1);
    let r = run(&mut t, "library.place", json!({"items": [ids[1], ids[0]], "spread": 1, "x": 200, "y": 300}));
    assert!(r.get("pasteboard").is_none());
    assert_eq!((boxes(&t)[1].x0, boxes(&t)[1].y0), (200.0, 300.0), "the top left of them all");
    assert_eq!(boxes(&t)[0].x0 - boxes(&t)[1].x0, second.x0 - first.x0);
    assert_eq!(document(&t).spreads[1].items.len(), 2);
    run(&mut t, "edit.undo", json!({}));
    assert!(document(&t).spreads[1].items.is_empty());
    assert_eq!(run(&mut t, "library.place", json!({"items": [ids[0], ids[1]], "x": -500, "y": 0}))["pasteboard"], 2);
    let undo = steps(&t);
    for p in [json!({"index": 0, "x": 5}), json!({"index": 9}), json!({"item": "nobody"}), json!({"items": []}), json!({})] {
        message(&mut t, "library.place", p);
    }
    assert_eq!(steps(&t), undo);
}

#[test]
fn tagged_items_are_placed_into_a_structure_element_in_one_step() {
    let mut s = session();
    library(&mut s, &["Plain"]);
    let [second, first] = [("Second", 300.0), ("First", 72.0)].map(|(tag, x)| {
        let id = frame(&mut s, x, Some(tag));
        run(&mut s, "xml.tag", json!({"tag": tag, "ids": [id]}));
        run(&mut s, "xml.setAttribute", json!({"node": {"item": id}, "name": "lang", "value": tag}));
        id
    });
    // The structure has them in another order than the page.
    run(&mut s, "xml.moveElement", json!({"node": {"item": second}, "index": 0}));
    run(&mut s, "selection.set", json!({"ids": [first, second]}));
    let tagged = run(&mut s, "library.add", json!({"name": "Tagged"}))["id"].clone();
    let text = run(&mut s, "library.json", json!({}))["json"].clone();

    let mut t = session();
    run(&mut t, "library.open", json!({"json": text}));
    let article = run(&mut t, "xml.newElement", json!({}))["element"].clone();
    let there = frame(&mut t, 72.0, Some("There"));
    run(&mut t, "xml.tag", json!({"tag": "There", "ids": [there]}));
    let leaf = run(&mut t, "xml.moveElement", json!({"node": {"item": there}, "parent": article, "index": 0}))["element"].clone();
    let (undo, before) = (steps(&t), document(&t).clone());
    for p in [
        json!({"item": tagged, "parent": leaf}),
        json!({"item": tagged, "parent": 9999}),
        json!({"index": 0, "parent": article}),
        json!({"items": [tagged], "parent": article, "spread": {"kind": "parent", "index": 0}}),
    ] {
        message(&mut t, "library.place", p);
        assert!(*document(&t) == before && steps(&t) == undo);
    }

    run(&mut t, "library.place", json!({"item": tagged, "parent": article, "childIndex": 0}));
    assert_eq!(steps(&t), undo + 1);
    let xml = run(&mut t, "file.exportXml", json!({}))["text"].as_str().unwrap().to_string();
    let at = |what: &str| xml.find(what).unwrap_or_else(|| panic!("no {what} in {xml}"));
    let order = [at("<Article"), at("<Second lang=\"Second\""), at("<First lang=\"First\""), at("<There"), at("</Article>")];
    assert!(order.is_sorted(), "{xml}");
    run(&mut t, "edit.undo", json!({}));
    assert!(document(&t).spreads[0].items.len() == 1 && document(&t).xml == before.xml);
    run(&mut t, "library.place", json!({"item": tagged}));
    let placed = t.doc().unwrap().selection.items[0];
    assert!(!document(&t).item(placed).unwrap().xml_tag.is_empty(), "without a parent the objects keep their tags");
}

#[test]
fn lists_are_sorted_and_filtered_without_changing_the_library() {
    const DAY: i64 = 86_400_000;
    let mut s = session();
    frame(&mut s, 72.0, None);
    let shape = snippet(&mut s);
    let item = |name: &str, kind: &str, created: Value, description: &str| {
        let id = name.replace(' ', "");
        json!({"id": id, "name": name, "description": description, "type": kind, "created": created, "objects": 1, "xml": false, "snippet": shape})
    };
    // 2026-12-18 is 20,805 days after 1970; one hour before midnight and one after.
    let evening = 20_805 * DAY + 23 * 3_600_000;
    let items = [
        item("Item 10", "text", json!(evening), "the LOGO in text"),
        item("item 2", "geometry", json!(evening + 2 * 3_600_000), "logo"),
        item("Zebra", "text", json!(evening - 5 * DAY), ""),
        item("Alpha", "image", Value::Null, "a mark"),
    ];
    let text = json!({"format": "designcraft-library", "version": 2, "id": "a", "items": items}).to_string();
    run(&mut s, "library.open", json!({"json": text}));
    let mut names = |p: Value| -> Vec<String> {
        let rows = run(&mut s, "library.list", p);
        rows.as_array().unwrap().iter().map(|row| row["name"].as_str().unwrap().to_string()).collect()
    };
    for (sort, order) in [
        ("custom", ["Item 10", "item 2", "Zebra", "Alpha"]),
        ("name", ["Alpha", "item 2", "Item 10", "Zebra"]),
        ("newest", ["item 2", "Item 10", "Zebra", "Alpha"]),
        ("oldest", ["Zebra", "Item 10", "item 2", "Alpha"]),
        ("type", ["item 2", "Alpha", "Item 10", "Zebra"]),
    ] {
        assert_eq!(names(json!({"sort": sort})), order, "{sort}");
    }
    let row = |category: &str, include: bool, value: &str| json!({"category": category, "include": include, "value": value});
    let logo = row("description", true, "Logo");
    let day = row("created", true, "2026-12-18");
    for (filter, found) in [
        (json!({"rows": [logo]}), vec!["Item 10", "item 2"]),
        (json!({"rows": [logo, row("type", false, "text")]}), vec!["item 2"]),
        (json!({"mode": "any", "rows": [logo, row("type", true, "text")]}), vec!["Item 10", "item 2", "Zebra"]),
        (json!({"rows": [row("name", false, "item")]}), vec!["Zebra", "Alpha"]),
        (json!({"rows": [day]}), vec!["Item 10"]),
        (json!({"rows": [day], "utcOffset": 120}), vec![]),
        (json!({"rows": [row("created", true, "2026-12-18 to 2026-12-19")]}), vec!["Item 10", "item 2"]),
        (json!({"rows": [row("created", false, "2026-12-18 to 2026-12-19")]}), vec!["Zebra", "Alpha"]),
        (json!({"mode": "any", "rows": [row("name", true, "")]}), vec!["Item 10", "item 2", "Zebra", "Alpha"]),
        (json!([{"rows": [logo]}, {"rows": [row("name", true, "10")]}]), vec!["Item 10"]),
    ] {
        assert_eq!(names(json!({"filter": filter})), found, "{filter}");
    }
    let indices = run(&mut s, "library.list", json!({"sort": "name", "filter": {"rows": [logo]}}));
    assert_eq!(column(indices.as_array().unwrap(), "index"), [1, 0], "an index is the place in the library");
    for value in ["2026-02-30", "18.12.2026", "2026-12-19 to 2026-12-18", ""] {
        message(&mut s, "library.list", json!({"filter": {"rows": [row("created", true, value)]}}));
    }
}

/// Text that is no library, and libraries with values nobody writes: refused with a reason, or open with what can be used.
#[test]
fn damaged_files_are_refused_or_open_without_what_is_broken() {
    let mut s = session();
    frame(&mut s, 72.0, Some("Good"));
    let good = snippet(&mut s);
    let whole = version_1(&[("Good", &good)]);
    let many: Vec<Value> = vec![json!({"name": "n", "description": "", "snippet": ""}); super::MAX_ITEMS + 1];
    let v2 = |items: Value| json!({"format": "designcraft-library", "version": 2, "items": items});
    for text in [
        String::new(),
        "PK\u{3}\u{4}".into(),
        "[]".into(),
        "{}".into(),
        "null".into(),
        whole[..whole.len() / 2].into(),
        "[".repeat(100_000),
        format!("{{\"items\": {}", "[".repeat(100_000)),
        json!({"items": {}}).to_string(),
        json!({"items": [[]]}).to_string(),
        json!({"items": [{"name": 1, "description": "", "snippet": ""}]}).to_string(),
        json!({"items": [{"name": "n", "description": "", "snippet": []}]}).to_string(),
        json!({"items": many}).to_string(),
        json!({"format": "other", "version": 2, "items": []}).to_string(),
        json!({"format": "designcraft-library", "version": "2", "items": []}).to_string(),
        json!({"format": "designcraft-library", "version": -1, "items": []}).to_string(),
    ] {
        let e = message(&mut s, "library.open", json!({"json": text}));
        assert!(e.contains("not a library"), "{e}: {}", text.chars().take(80).collect::<String>());
    }
    let newer = json!({"format": "designcraft-library", "version": 3, "items": "in another form"}).to_string();
    assert!(message(&mut s, "library.open", json!({"json": newer})).contains("newer DesignCraft"));
    assert_eq!(run(&mut s, "library.libraries", json!({})), json!([]), "none of them opens");

    let odd = json!({
        "id": "same", "name": "n".repeat(100_000), "description": "", "type": "sculpture", "typeSet": "yes", "created": "today", "modified": 1e300,
        "objects": -4, "xml": 7, "thumb": "bm90IGEgcGljdHVyZQ==", "snippet": good, "later": {"key": 1}
    });
    let broken = |snippet: &str| json!({"id": "same", "name": "Broken", "description": "", "snippet": snippet});
    let cut: String = good.chars().take(good.len() / 2).collect();
    let r = run(&mut s, "library.open", json!({"json": v2(json!([broken(&cut), odd, broken("AAAA"), broken("")])).to_string()}));
    assert_eq!((&r["items"], r["warnings"].as_array().map(Vec::len)), (&json!(4), Some(2)));
    let rows = list(&mut s, &r["library"]);
    let ids: std::collections::BTreeSet<String> = column(&rows, "id").iter().map(Value::to_string).collect();
    assert_eq!(ids.len(), 4, "each item has an id of its own");
    assert_eq!(rows.iter().map(|row| row["problem"].is_string()).collect::<Vec<_>>(), [true, false, true, true]);
    assert_eq!((&rows[1]["type"], &rows[1]["objects"], &rows[1]["created"]), (&json!("text"), &json!(1), &Value::Null), "read from its objects");
    assert!(rows[1]["name"].as_str().unwrap().len() <= super::MAX_NAME);
    run(&mut s, "library.place", json!({"index": 1}));
    assert_eq!(texts(&s), ["Good"]);
    message(&mut s, "library.place", json!({"index": 0}));
    // What can't be read is kept for a build that can.
    let text = run(&mut s, "library.json", json!({}))["json"].as_str().unwrap().to_string();
    let stored: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(stored["items"][0]["snippet"], json!(cut));
    let again = run(&mut s, "library.open", json!({"json": text}))["library"].clone();
    assert_eq!(column(&list(&mut s, &again), "problem"), column(&rows, "problem"));
}

#[test]
fn a_closed_library_leaves_the_one_before_it_in_front() {
    let mut s = session();
    let [a, b, c] = ["a", "b", "c"].map(|name| library(&mut s, &[name]));
    run(&mut s, "library.activate", json!({"library": b}));
    let front = |s: &mut Session| {
        let rows = run(s, "library.libraries", json!({}));
        rows.as_array().unwrap().iter().find(|row| row["active"] == true).map(|row| row["library"].clone())
    };
    run(&mut s, "library.close", json!({}));
    assert_eq!(front(&mut s).as_ref(), Some(&a));
    run(&mut s, "library.close", json!({"library": a}));
    assert_eq!(front(&mut s).as_ref(), Some(&c));
    let d = library(&mut s, &[]);
    assert!(![&a, &b, &c].contains(&&d), "a number is never given twice");
    run(&mut s, "library.close", json!({"library": c}));
    assert_eq!(front(&mut s).as_ref(), Some(&d));
    run(&mut s, "library.close", json!({}));
    assert!(message(&mut s, "library.add", json!({})).contains("no library open"));
    assert!(message(&mut s, "library.list", json!({"library": 1})).contains("no library open"));
}

/// The window asks for the name and type before it adds the objects: what it shows is what the command would use.
#[test]
fn the_defaults_of_the_selection_are_what_adding_it_gives() {
    let mut s = session();
    let lib = library(&mut s, &[]);
    let first = frame(&mut s, 72.0, Some("Logo"));
    let second = frame(&mut s, 172.0, None);
    for ids in [json!([first]), json!([second]), json!([first, second])] {
        run(&mut s, "selection.set", json!({"ids": ids}));
        let told = run(&mut s, "library.defaults", json!({}));
        run(&mut s, "library.add", json!({}));
        let added = list(&mut s, &lib).pop().unwrap();
        for key in ["name", "type", "objects"] {
            assert_eq!(told[key], added[key], "{key} of {ids}");
        }
    }
    let text = run(&mut s, "library.json", json!({}))["json"].clone();
    run(&mut s, "library.open", json!({"json": text, "name": "Brand kit.dclib"}));
    assert_eq!(s.libraries.front().unwrap().name(), "Brand kit");
    assert!(message(&mut s, "library.open", json!({"json": text, "name": "Old.indl"})).contains("another application"));
}

#[test]
fn an_item_goes_out_as_a_snippet_file_and_comes_back_as_an_item() {
    let mut s = session();
    let lib = library(&mut s, &["Logo"]);
    for format in ["idms", "designcraft"] {
        let bytes = run(&mut s, "library.exportItem", json!({"index": 0, "format": format}))["base64"].clone();
        let at = run(&mut s, "library.addFile", json!({"base64": bytes, "name": "Brand mark.idms"}))["index"].clone();
        let row = list(&mut s, &lib).pop().unwrap();
        assert_eq!((&row["index"], &row["name"], &row["type"]), (&at, &json!("Brand mark"), &json!("text")), "{format}");
        run(&mut s, "library.place", json!({"index": at}));
        assert_eq!(texts(&s), ["Logo"]);
        assert!((boxes(&s)[0].x0 - 72.0).abs() < 0.01 && (boxes(&s)[0].y0 - 72.0).abs() < 0.01, "{format}: {:?}", boxes(&s));
    }
    let text = crate::cmd::base64_encode(b"just text");
    let e = message(&mut s, "library.addFile", json!({"base64": text, "name": "notes.txt"}));
    assert!(e.contains("notes.txt is not a snippet"), "{e}");
    assert_eq!(list(&mut s, &lib).len(), 3);
}

#[test]
fn a_thumbnail_is_stored_with_an_item_and_drawn_when_the_file_has_none() {
    let mut s = session();
    let id = frame(&mut s, 72.0, None);
    run(&mut s, "object.fill", json!({"ids": [id], "swatch": "[Black]"}));
    let bytes = snippet(&mut s);
    run(&mut s, "library.new", json!({}));
    run(&mut s, "library.add", json!({}));
    let stored = run(&mut s, "library.list", json!({"thumbs": true}))[0]["thumb"].clone();
    let picture = image::load_from_memory(&crate::cmd::base64_decode(stored.as_str().unwrap())).unwrap();
    assert!(picture.width().max(picture.height()) <= super::THUMB_SIDE);
    run(&mut s, "library.open", json!({"json": version_1(&[("Old", &bytes), ("Broken", "AAAA")])}));
    assert!(run(&mut s, "library.list", json!({"thumbs": true}))[0].get("thumb").is_none());
    assert!(run(&mut s, "library.thumbnail", json!({"index": 0}))["png"].is_string());
    assert!(run(&mut s, "library.thumbnail", json!({"index": 1}))["png"].is_null());
}

#[cfg(not(target_arch = "wasm32"))]
mod files {
    use std::path::Path;

    use designcraft_doc::ItemId;
    use serde_json::{Value, json};

    use super::{boxes, column, document, frame, library, list, message, run, session, snippet, texts, version_1};
    use crate::Session;

    fn stored(path: &Path) -> Value {
        serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap()
    }

    #[test]
    fn a_library_is_in_its_file_after_every_change_and_opens_in_another_session() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("brand.dclib");
        let mut s = session();
        let made = run(&mut s, "library.new", json!({"path": path}));
        let file = stored(&path);
        assert_eq!((&file["version"], &file["id"], &file["items"]), (&json!(2), &made["id"], &json!([])));
        frame(&mut s, 72.0, Some("Logo"));
        run(&mut s, "library.add", json!({"name": "Logo block"}));
        // What a build that reads only version 1 needs.
        let item = &stored(&path)["items"][0];
        assert!(["name", "description", "snippet"].iter().all(|key| item[*key].is_string()));

        let mut t = session();
        let opened = run(&mut t, "library.open", json!({"path": path}));
        assert_eq!((&opened["id"], &opened["items"], &opened["readOnly"]), (&made["id"], &json!(1), &json!(false)));
        let placed = run(&mut t, "library.place", json!({"index": 0, "x": 300, "y": 300}));
        assert_eq!((boxes(&t)[0].x0, boxes(&t)[0].y0), (300.0, 300.0));
        assert_eq!(document(&t).item(ItemId(placed["ids"][0].as_u64().unwrap())).map(|it| it.id), Some(t.doc().unwrap().selection.items[0]));
        assert_eq!(texts(&t), ["Logo"]);
        run(&mut t, "library.remove", json!({"index": 0}));
        assert_eq!(stored(&path)["items"], json!([]));
        assert!(s.execute("library.new", &json!({"path": dir.path().join("missing/x.dclib")})).is_err());
        assert_eq!(run(&mut s, "library.libraries", json!({})).as_array().unwrap().len(), 1);
    }

    #[test]
    fn a_version_1_file_is_written_anew_only_by_a_change() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("old.dclib");
        let mut s = session();
        frame(&mut s, 72.0, Some("Old"));
        let old = snippet(&mut s);
        let text = version_1(&[("First", &old), ("Broken", "AAAA")]);
        std::fs::write(&path, &text).unwrap();
        let r = run(&mut s, "library.open", json!({"path": path}));
        assert_eq!(r["converted"], true);
        let rows = list(&mut s, &r["library"]);
        assert_eq!((&rows[0]["type"], &rows[0]["objects"], &rows[0]["created"]), (&json!("text"), &json!(1), &Value::Null));
        assert_eq!(std::fs::read_to_string(&path).unwrap(), text);
        run(&mut s, "library.add", json!({"name": "New"}));
        let file = stored(&path);
        assert_eq!(file["version"], 2);
        let items = file["items"].as_array().unwrap();
        assert_eq!(column(items, "name"), ["First", "Broken", "New"]);
        assert_eq!((&items[0]["snippet"], &items[1]["snippet"], &items[0]["id"]), (&json!(old), &json!("AAAA"), &rows[0]["id"]));
        assert!(items[0]["thumb"].is_string() && items[0].get("created").is_none() && items[2]["created"].is_i64());
    }

    #[test]
    fn a_file_changed_by_another_program_is_never_overwritten() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("shared.dclib");
        let mut s = session();
        run(&mut s, "library.new", json!({"path": path}));
        frame(&mut s, 72.0, Some("Mine"));
        let mut other = session();
        run(&mut other, "library.open", json!({"path": path}));
        frame(&mut other, 72.0, Some("Theirs"));
        run(&mut other, "library.add", json!({"name": "Theirs"}));
        let bytes = std::fs::read(&path).unwrap();

        let e = message(&mut s, "library.add", json!({"name": "Mine"}));
        assert!(e.contains("changed by another program"), "{e}");
        assert_eq!(std::fs::read(&path).unwrap(), bytes);
        let r = run(&mut s, "library.open", json!({"path": path}));
        assert_eq!((&r["alreadyOpen"], &r["reloaded"], &r["items"]), (&json!(true), &json!(true), &json!(1)));
        run(&mut s, "library.add", json!({"name": "Mine"}));
        assert_eq!(column(stored(&path)["items"].as_array().unwrap(), "name"), ["Theirs", "Mine"]);
        let r = run(&mut s, "library.open", json!({"path": path}));
        assert!(r["alreadyOpen"] == true && r.get("reloaded").is_none(), "the library's own change isn't another's");
        assert_eq!(run(&mut s, "library.libraries", json!({})).as_array().unwrap().len(), 1);
        assert!(message(&mut s, "library.new", json!({"path": path})).contains("is open"));
        // A file that is gone is written again.
        std::fs::remove_file(&path).unwrap();
        run(&mut s, "library.remove", json!({"index": 0}));
        assert_eq!(column(stored(&path)["items"].as_array().unwrap(), "name"), ["Mine"]);
    }

    #[test]
    fn a_read_only_library_opens_and_takes_no_change() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("locked.dclib");
        let mut s = session();
        run(&mut s, "library.new", json!({"path": path}));
        frame(&mut s, 72.0, Some("Kept"));
        run(&mut s, "library.add", json!({"name": "Kept"}));
        run(&mut s, "library.close", json!({}));
        let mut permissions = std::fs::metadata(&path).unwrap().permissions();
        permissions.set_readonly(true);
        std::fs::set_permissions(&path, permissions).unwrap();
        let bytes = std::fs::read(&path).unwrap();

        let locked = run(&mut s, "library.open", json!({"path": path}));
        assert_eq!(locked["readOnly"], true);
        let locked = locked["library"].clone();
        let other = library(&mut s, &["Other"]);
        for (command, p) in [
            ("library.add", json!({"library": locked})),
            ("library.addPage", json!({"library": locked})),
            ("library.setInfo", json!({"library": locked, "index": 0, "name": "x"})),
            ("library.update", json!({"library": locked, "index": 0})),
            ("library.remove", json!({"library": locked, "index": 0})),
            ("library.copy", json!({"from": other, "to": locked, "index": 0})),
            ("library.copy", json!({"from": locked, "to": other, "index": 0, "move": true})),
        ] {
            assert!(message(&mut s, command, p).contains("read-only: nothing was changed"), "{command}");
        }
        assert_eq!(list(&mut s, &other).len(), 1);
        run(&mut s, "library.copy", json!({"from": locked, "to": other, "index": 0}));
        assert_eq!(column(&list(&mut s, &other), "name"), ["Other", "Kept"]);
        assert_eq!(std::fs::read(&path).unwrap(), bytes);
        // So the folder can be deleted on every system.
        let mut permissions = std::fs::metadata(&path).unwrap().permissions();
        #[allow(clippy::permissions_set_readonly_false)]
        permissions.set_readonly(false);
        std::fs::set_permissions(&path, permissions).unwrap();
    }

    #[test]
    fn items_leave_a_library_only_once_the_other_has_them() {
        let dir = tempfile::tempdir().unwrap();
        let [from, to] = ["from", "to"].map(|name| dir.path().join(name));
        let mut s = session();
        let [a, b] = [&from, &to].map(|folder| {
            std::fs::create_dir(folder).unwrap();
            run(&mut s, "library.new", json!({"path": folder.join("x.dclib")}))["library"].clone()
        });
        for name in ["One", "Two", "Three"] {
            frame(&mut s, 72.0, Some(name));
            run(&mut s, "library.add", json!({"library": a, "name": name, "description": name}));
        }
        let rows = list(&mut s, &a);
        let ids = column(&rows, "id");
        let away = dir.path().join("away");

        // The target can't be written: nothing moves.
        std::fs::rename(&to, &away).unwrap();
        message(&mut s, "library.copy", json!({"from": a, "to": b, "items": ids, "move": true}));
        assert_eq!((list(&mut s, &a), list(&mut s, &b).len()), (rows.clone(), 0));
        std::fs::rename(&away, &to).unwrap();
        // An unknown item: none is copied.
        message(&mut s, "library.copy", json!({"from": a, "to": b, "items": [ids[0], "nobody"]}));
        message(&mut s, "library.copy", json!({"from": a, "to": a, "items": [ids[0]]}));
        message(&mut s, "library.remove", json!({"library": a, "items": [ids[0], "nobody"]}));
        assert_eq!((list(&mut s, &a), list(&mut s, &b).len()), (rows.clone(), 0));

        run(&mut s, "library.copy", json!({"from": a, "to": b, "items": [ids[2], ids[0]]}));
        let copied = list(&mut s, &b);
        for key in ["name", "description", "type", "created", "bytes"] {
            assert_eq!(column(&copied, key), [rows[0][key].clone(), rows[2][key].clone()], "{key}, in the order of the source");
        }
        assert!(column(&copied, "id").iter().all(|id| !ids.contains(id)));
        run(&mut s, "library.copy", json!({"from": a, "to": b, "items": [ids[1]], "move": true}));
        assert_eq!(column(stored(&from.join("x.dclib"))["items"].as_array().unwrap(), "name"), ["One", "Three"]);
        assert_eq!(column(stored(&to.join("x.dclib"))["items"].as_array().unwrap(), "name"), ["One", "Three", "Two"]);

        // The source can't be written: the copies stay, and the message says so.
        std::fs::rename(&from, &away).unwrap();
        let e = message(&mut s, "library.copy", json!({"from": a, "to": b, "items": [ids[0]], "move": true}));
        assert!(e.contains("could not be removed from x"), "{e}");
        assert_eq!((list(&mut s, &a).len(), list(&mut s, &b).len()), (2, 4));
    }

    #[test]
    fn a_library_in_memory_gets_a_file_or_gives_its_text() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("later.dclib");
        let mut s = session();
        library(&mut s, &["One"]);
        let unsaved = |s: &mut Session| run(s, "library.libraries", json!({}))[0]["unsaved"].clone();
        assert_eq!(unsaved(&mut s), true);
        let text = run(&mut s, "library.save", json!({}))["json"].clone();
        assert_eq!((unsaved(&mut s), run(&mut s, "library.json", json!({}))["json"].clone()), (json!(false), text));
        run(&mut s, "library.save", json!({"path": path}));
        run(&mut s, "library.setInfo", json!({"index": 0, "name": "Uno"}));
        assert_eq!((stored(&path)["items"][0]["name"].clone(), unsaved(&mut s)), (json!("Uno"), json!(false)));
    }

    #[test]
    fn a_library_of_another_application_is_named_as_one() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("foreign.INDL");
        std::fs::write(&path, [0xFF, 0x00, 0x9C]).unwrap();
        let mut s = session();
        assert!(message(&mut s, "library.open", json!({"path": path})).contains("from another application"));
        let path = dir.path().join("noise.dclib");
        std::fs::write(&path, [0xFF, 0x00, 0x9C]).unwrap();
        assert!(message(&mut s, "library.open", json!({"path": path})).contains("not a library"));
    }
}
