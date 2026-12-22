//! Captions made while placing: with the picture, or with a click of their own.

use designcraft_doc::ItemId;
use designcraft_geom::Rect;
use serde_json::{Value, json};

use super::place_replace_tests::{png, session, shown};
use crate::{STEP_PLACE, Session};

fn load(s: &mut Session, names: &[&str], caption: bool) {
    let files: Vec<Value> = names.iter().map(|name| json!({"base64": png(40, 20), "name": name})).collect();
    s.execute("place.load", &json!({"files": files, "caption": caption})).unwrap();
}

fn text(s: &Session, id: u64) -> String {
    let d = &s.doc().unwrap().doc;
    d.stories[&d.item(ItemId(id)).unwrap().text_frame().unwrap().story].text.clone()
}

fn bounds(s: &Session, id: u64) -> Rect {
    s.doc().unwrap().doc.item(ItemId(id)).unwrap().bounds()
}

/// The picture and its caption are two steps, the caption comes before the next file, and it is as wide as the
/// picture where it is clicked.
#[test]
fn a_caption_waits_for_its_own_click_before_the_next_file() {
    let mut s = session();
    load(&mut s, &["a.png", "b.png"], true);
    let picture = s.execute("place.drop", &json!({"x": 100, "y": 100})).unwrap()["id"].as_u64().unwrap();
    assert_eq!(s.waiting_caption().unwrap().name, "a.png");
    let caption = s.execute("place.caption", &json!({"x": 60, "y": 300})).unwrap()["id"].as_u64().unwrap();
    assert_eq!(text(&s, caption), "a.png");
    let (p, c) = (bounds(&s, picture), bounds(&s, caption));
    assert_eq!((c.x0, c.y0, c.width()), (60.0, 300.0, p.width()));
    assert!(s.waiting_caption().is_none() && s.loaded.is_some(), "b.png is next");
    assert!(s.execute("place.caption", &json!({"x": 0, "y": 0})).is_err(), "one caption per picture");
    assert_eq!(s.execute("edit.undo", &json!({})).unwrap()["undone"], "Place Caption");
    assert_eq!(shown(&s, picture).as_deref(), Some("a.png"), "the picture stays");
    assert_eq!(s.execute("edit.undo", &json!({})).unwrap()["undone"], STEP_PLACE);
}

/// Whatever ends the wait leaves the picture as it is and adds nothing; the tool is only kept while something waits.
#[test]
fn a_waiting_caption_ends_without_a_trace() {
    for end in ["cancel", "tool", "place", "undo", "delete", "document"] {
        let mut s = session();
        load(&mut s, &["a.png"], true);
        s.execute("place.drop", &json!({"x": 100, "y": 100})).unwrap();
        assert_eq!(s.tool_id(), "placeGun", "{end}: the last picture's caption waits");
        let items = s.doc().unwrap().doc.spreads[0].items.iter().count();
        match end {
            "cancel" => drop(s.execute("place.cancelCaption", &json!({})).unwrap()),
            "tool" => s.set_tool("type"),
            "place" => load(&mut s, &["b.png"], false),
            "undo" => drop(s.execute("edit.undo", &json!({})).unwrap()),
            "delete" => drop(s.execute("edit.clear", &json!({})).unwrap()),
            _ => drop(s.execute("file.new", &json!({})).unwrap()),
        }
        assert!(s.waiting_caption().is_none(), "{end}");
        assert!(s.execute("place.caption", &json!({"x": 0, "y": 0})).is_err(), "{end}");
        assert_eq!(s.tool_id() == "placeGun", end == "place", "{end}");
        if matches!(end, "cancel" | "tool" | "place") {
            assert_eq!(s.doc().unwrap().doc.spreads[0].items.iter().count(), items, "{end}");
        }
    }
}

/// A grid, and a place that asks for it, makes the captions with the pictures: one step, one caption each, and a word
/// when one lies over a picture.
#[test]
fn captions_at_once_share_the_pictures_step() {
    let mut s = session();
    let before = s.doc().unwrap().doc.spreads[0].items.iter().count();
    let r = s
        .execute("file.place", &json!({"base64": png(40, 20), "name": "a.png", "x": 50, "y": 50, "caption": {"text": "Photo: {name}", "offset": 6}}))
        .unwrap();
    let (picture, caption) = (r["id"].as_u64().unwrap(), r["captionIds"][0].as_u64().unwrap());
    assert_eq!(text(&s, caption), "Photo: a.png");
    assert!(bounds(&s, caption).y0 > bounds(&s, picture).y1);
    s.execute("edit.undo", &json!({})).unwrap();
    assert_eq!(s.doc().unwrap().doc.spreads[0].items.iter().count(), before);

    for (gutter, overlaps) in [(6, true), (40, false)] {
        load(&mut s, &["a.png", "b.png", "c.png", "d.png"], true);
        let r = s.execute("place.grid", &json!({"rect": [50, 50, 350, 350], "columns": 2, "rows": 2, "gutter": gutter})).unwrap();
        let texts: Vec<String> = r["captionIds"].as_array().unwrap().iter().map(|id| text(&s, id.as_u64().unwrap())).collect();
        assert_eq!(texts, ["a.png", "b.png", "c.png", "d.png"]);
        assert_eq!(r["note"].is_string(), overlaps, "gutter {gutter}");
        assert!(s.waiting_caption().is_none());
        assert_eq!(s.execute("edit.undo", &json!({})).unwrap()["undone"], STEP_PLACE);
        assert_eq!(s.doc().unwrap().doc.spreads[0].items.iter().count(), before);
    }
}

/// `fitAll` gives every loaded image a cell, also when one of columns and rows is given.
#[test]
fn a_fitted_grid_takes_every_image() {
    let mut s = session();
    for extra in [json!({}), json!({"columns": 2}), json!({"rows": 1})] {
        load(&mut s, &["1.png", "2.png", "3.png", "4.png", "5.png", "6.png"], false);
        let mut p = json!({"rect": [50, 50, 550, 450], "fitAll": true});
        p.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        let r = s.execute("place.grid", &p).unwrap();
        assert_eq!((r["ids"].as_array().unwrap().len(), r["remaining"].as_u64()), (6, Some(0)), "{extra}");
        for id in r["ids"].as_array().unwrap() {
            let b = bounds(&s, id.as_u64().unwrap());
            assert!(b.x0 >= 50.0 - 1e-6 && b.y0 >= 50.0 - 1e-6 && b.x1 <= 550.0 + 1e-6 && b.y1 <= 450.0 + 1e-6, "{extra}: {b:?}");
        }
    }
}
