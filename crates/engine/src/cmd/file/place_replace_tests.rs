//! Which selection a place replaces the picture of, and what a replacement leaves behind.

use designcraft_doc::{Asset, Content, ItemId};
use serde_json::{Value, json};

use super::base64_encode;
use crate::{STEP_PLACE, STEP_REPLACE, Session};

pub(super) fn png(width: u32, height: u32) -> String {
    let rgba = (0..width * height).flat_map(|i| [(i % 251) as u8, 90, 160, 255]).collect();
    base64_encode(&designcraft_images::png_from_rgba(width, height, rgba).unwrap())
}

pub(super) fn session() -> Session {
    let mut s = Session::new();
    s.execute("file.new", &json!({})).unwrap();
    s
}

fn frame(s: &mut Session, x: f64, content: &str) -> u64 {
    s.execute("frame.create", &json!({"rect": [x, 100, x + 80.0, 160], "content": content})).unwrap()["id"].as_u64().unwrap()
}

/// The picture frame `id` shows, by its file name.
pub(super) fn shown(s: &Session, id: u64) -> Option<String> {
    let d = &s.doc().unwrap().doc;
    match &d.item(ItemId(id))?.content {
        Content::Graphic(g) => d.assets.get(&g.asset).map(|a| a.name.clone()),
        _ => None,
    }
}

fn names(s: &Session) -> Vec<String> {
    s.doc().unwrap().doc.assets.values().map(|a: &std::sync::Arc<Asset>| a.name.clone()).collect()
}

/// One replacement is one step named for it: the old file leaves with its picture and Undo brings both back, while a
/// file another frame shows stays.
#[test]
fn a_replacement_is_one_named_step_and_takes_the_unused_file_with_it() {
    let mut s = session();
    let (a, b) = (frame(&mut s, 50.0, "graphic"), frame(&mut s, 200.0, "graphic"));
    s.execute("file.place", &json!({"base64": png(20, 10), "name": "a.png", "frame": a})).unwrap();
    assert_eq!(s.doc().unwrap().history.undo.last().unwrap().label, STEP_PLACE, "an empty frame's first picture replaces nothing");
    let before = s.doc().unwrap().doc.item(ItemId(a)).unwrap().bounds();
    s.execute("selection.set", &json!({"ids": [a]})).unwrap();
    let r = s.execute("file.place", &json!({"base64": png(10, 20), "name": "b.png", "loadCursor": true})).unwrap();
    assert_eq!(r["replaced"], true);
    assert!(s.loaded.is_none(), "nothing waits in the cursor");
    assert_eq!(names(&s), ["b.png"]);
    assert_eq!(s.doc().unwrap().doc.item(ItemId(a)).unwrap().bounds(), before);
    assert_eq!(s.execute("edit.undo", &json!({})).unwrap()["undone"], STEP_REPLACE);
    assert_eq!((shown(&s, a).as_deref(), names(&s)), (Some("a.png"), vec!["a.png".to_string()]));

    // The same file in two frames: replacing one leaves the other's.
    let asset = s.doc().unwrap().doc.item(ItemId(a)).unwrap().graphic().unwrap().clone();
    s.edit(|d, _| {
        d.item_mut(ItemId(b)).unwrap().content = Content::Graphic(asset);
        Ok(())
    })
    .unwrap();
    s.execute("file.place", &json!({"base64": png(10, 20), "name": "c.png", "frame": a})).unwrap();
    assert_eq!((shown(&s, a).as_deref(), shown(&s, b).as_deref()), (Some("c.png"), Some("a.png")));
}

/// Only one unlocked frame that takes a picture is replaced through the selection. Anything else keeps what it holds,
/// and the picture waits in the cursor with the reason.
#[test]
fn only_one_unlocked_graphic_frame_is_replaced_through_the_selection() {
    let mut s = session();
    let (a, b, text, locked) =
        (frame(&mut s, 50.0, "graphic"), frame(&mut s, 150.0, "graphic"), frame(&mut s, 250.0, "text"), frame(&mut s, 350.0, "graphic"));
    for id in [a, locked] {
        s.execute("file.place", &json!({"base64": png(20, 10), "name": "a.png", "frame": id})).unwrap();
    }
    s.execute("object.lock", &json!({"ids": [locked]})).unwrap();
    let place = |s: &mut Session, extra: Value| {
        let mut p = json!({"base64": png(10, 20), "name": "b.png", "loadCursor": true});
        p.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        s.execute("file.place", &p)
    };
    for ids in [vec![], vec![a, b], vec![text], vec![locked]] {
        s.edit(|_, sel| {
            *sel = designcraft_doc::Selection::items(ids.iter().copied().map(ItemId).collect());
            Ok(())
        })
        .unwrap();
        let r = place(&mut s, json!({})).unwrap();
        assert_eq!(r["replaced"], false, "{ids:?}");
        assert!(r["note"].is_string() && s.loaded.is_some(), "{ids:?}");
        assert_eq!((shown(&s, a).as_deref(), shown(&s, b), shown(&s, locked).as_deref()), (Some("a.png"), None, Some("a.png")), "{ids:?}");
        s.execute("place.cancel", &json!({})).unwrap();
    }
    s.execute("selection.set", &json!({"ids": [a]})).unwrap();
    let r = place(&mut s, json!({"replace": false})).unwrap();
    assert_eq!((r["replaced"].clone(), shown(&s, a).as_deref()), (json!(false), Some("a.png")), "asked not to");
    assert!(s.loaded.is_some());
    // Named outright, the frame wins over `replace: false`, but a locked one is refused.
    assert_eq!(place(&mut s, json!({"replace": false, "frame": a})).unwrap()["replaced"], true);
    assert!(place(&mut s, json!({"frame": locked})).unwrap_err().to_string().contains("locked"));
    assert!(place(&mut s, json!({"replace": "no"})).is_err());
}
