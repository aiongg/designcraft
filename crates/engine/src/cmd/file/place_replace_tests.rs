//! Which selection a place replaces the picture of, and what a replacement leaves behind.

use designcraft_doc::{Asset, Content, ItemId, StoryId};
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
        assert_eq!((r["note"].is_string(), s.loaded.is_some()), (!ids.is_empty(), true), "{ids:?}: a selection passed over is explained");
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

/// Every kind of file goes by the same rule: with `replace` off, several frames or a locked one selected, no frame that
/// was there changes, whatever is placed.
#[test]
fn no_kind_of_file_goes_into_a_frame_the_rule_passes_over() {
    let files = [
        ("b.png", png(10, 20)),
        ("clip.mp4", base64_encode(b"video")),
        ("clip.mp3", base64_encode(b"sound")),
        ("notes.txt", base64_encode(b"Words")),
    ];
    for (name, data) in &files {
        let mut s = session();
        let (a, b, locked) = (frame(&mut s, 50.0, "graphic"), frame(&mut s, 150.0, "graphic"), frame(&mut s, 250.0, "graphic"));
        s.execute("object.lock", &json!({"ids": [locked]})).unwrap();
        let empty = |s: &Session| {
            let d = &s.doc().unwrap().doc;
            [a, b, locked].iter().all(|id| matches!(d.item(ItemId(*id)).unwrap().content, Content::Unassigned))
        };
        for (ids, replace) in [(vec![a], false), (vec![a, b], true), (vec![locked], true)] {
            s.edit(|_, sel| {
                *sel = designcraft_doc::Selection::items(ids.iter().copied().map(ItemId).collect());
                Ok(())
            })
            .unwrap();
            let r = s.execute("file.place", &json!({"base64": data, "name": name, "replace": replace})).unwrap();
            assert!(empty(&s), "{name} with {ids:?} selected, replace {replace}");
            assert_eq!((&r["replaced"], r["note"].is_string()), (&json!(false), replace), "{name}: a selection passed over is explained");
        }
        s.execute("selection.set", &json!({"ids": [a]})).unwrap();
        s.execute("file.place", &json!({"base64": data, "name": name})).unwrap();
        assert!(!matches!(s.doc().unwrap().doc.item(ItemId(a)).unwrap().content, Content::Unassigned), "{name} fills the one frame selected");
    }
}

/// A frame named outright keeps contents of another kind: text never takes a picture's place nor a picture that of text,
/// and a place that asks for a picture refuses anything else. An empty text frame has nothing to lose.
#[test]
fn a_named_frame_keeps_contents_of_another_kind() {
    let mut s = session();
    let a = frame(&mut s, 50.0, "graphic");
    s.execute("file.place", &json!({"base64": png(20, 10), "name": "a.png", "frame": a})).unwrap();
    let text = json!({"base64": base64_encode(b"Words"), "name": "notes.txt", "frame": a});
    assert!(s.execute("file.place", &text).is_err());
    let picture_only = json!({"base64": text["base64"], "name": "notes.txt", "frame": a, "graphic": true});
    let refusal = s.execute("file.place", &picture_only).unwrap_err().to_string();
    assert!(designcraft_render::placeable_formats().iter().all(|f| refusal.contains(f.label)), "{refusal}");
    assert_eq!(shown(&s, a).as_deref(), Some("a.png"));

    let mut text_frame = |text: &str| {
        s.execute("frame.create", &json!({"rect": [200, 100, 280, 160], "content": "text", "text": text})).unwrap()["id"].as_u64().unwrap()
    };
    let (full, blank) = (text_frame("Words"), text_frame(""));
    for (name, data) in [("b.png", png(10, 20)), ("clip.mp4", base64_encode(b"video"))] {
        assert!(s.execute("file.place", &json!({"base64": data, "name": name, "frame": full})).is_err(), "{name}");
    }
    s.execute("place.load", &json!({"base64": png(10, 20), "name": "b.png"})).unwrap();
    assert!(s.execute("place.drop", &json!({"frame": full})).is_err());
    s.execute("place.drop", &json!({"frame": blank})).unwrap();
    assert_eq!(shown(&s, blank).as_deref(), Some("b.png"));
}

/// A video takes a picture's place as another picture would: the step is named for it and the unused file leaves.
#[test]
fn a_video_replaces_a_picture_as_a_picture_does() {
    let mut s = session();
    let a = frame(&mut s, 50.0, "graphic");
    s.execute("file.place", &json!({"base64": png(20, 10), "name": "a.png", "frame": a})).unwrap();
    s.execute("file.place", &json!({"base64": base64_encode(b"video"), "name": "clip.mp4", "frame": a})).unwrap();
    assert_eq!((names(&s), s.execute("edit.undo", &json!({})).unwrap()["undone"].clone()), (vec!["clip.mp4".to_string()], json!(STEP_REPLACE)));
    assert_eq!(names(&s), ["a.png"]);
}

/// A PDF's layer choice and a video's playback belong to what the frame showed: another kind of file starts without
/// them.
#[test]
fn a_replacement_of_another_kind_drops_what_the_old_file_set_on_the_frame() {
    let mut s = session();
    let a = frame(&mut s, 50.0, "graphic");
    s.execute("file.place", &json!({"base64": base64_encode(b"video"), "name": "clip.mp4", "frame": a})).unwrap();
    s.edit(|d, _| {
        let it = d.item_mut(ItemId(a)).unwrap();
        assert!(it.media.is_some());
        it.pdf_hidden_layers = vec!["Notes".into()];
        it.pdf_layer_override = true;
        Ok(())
    })
    .unwrap();
    s.execute("file.place", &json!({"base64": png(20, 10), "name": "a.png", "frame": a})).unwrap();
    let it = s.doc().unwrap().doc.item(ItemId(a)).unwrap().clone();
    assert!(it.media.is_none() && !it.has_pdf_layer_override());
}

/// Whatever is loaded, undone, redone and placed, the cursor holds only files that can still be placed, its tool only
/// while something waits, and the next file placed after it lands.
#[test]
fn a_cursor_never_holds_a_file_undo_took_away() {
    const STEPS: [&str; 4] = ["load", "undo", "redo", "drop"];
    for sequence in 0..STEPS.len().pow(4) {
        let steps: Vec<&str> = (0..4).map(|at| STEPS[sequence / STEPS.len().pow(at) % STEPS.len()]).collect();
        for batch in [false, true] {
            let mut s = session();
            for (n, step) in steps.iter().enumerate() {
                // Undo, Redo and a click may have nothing to do.
                let _ = match *step {
                    "load" => {
                        let file = |k: u32| json!({"base64": png(20 + 2 * n as u32 + k, 10), "name": format!("{n}-{k}.png")});
                        let files: Vec<Value> = (0..if batch { 2 } else { 1 }).map(file).collect();
                        s.execute("place.load", &json!({"files": files, "append": true}))
                    }
                    "drop" => s.execute("place.drop", &json!({"x": 50, "y": 50})),
                    step => s.execute(&format!("edit.{step}"), &json!({})),
                };
                let d = &s.doc().unwrap().doc;
                let waiting = s.loaded.iter().chain(&s.loaded_queue).filter_map(crate::LoadedPlace::asset);
                assert!(waiting.into_iter().all(|id| d.assets.contains_key(&id)), "{steps:?} at {n}");
                assert!(s.loaded.is_some() || s.loaded_queue.is_empty(), "{steps:?} at {n}");
                assert_eq!(s.tool_id() == "placeGun", s.loaded.is_some(), "{steps:?} at {n}");
            }
            let waiting = s.loaded_queue.len() + usize::from(s.loaded.is_some());
            s.execute("file.place", &json!({"base64": png(10, 20), "name": "new.png", "loadCursor": true, "append": true})).unwrap();
            for _ in 0..waiting {
                s.execute("place.skip", &json!({})).unwrap();
            }
            let placed = s.execute("place.drop", &json!({"x": 90, "y": 90})).unwrap()["id"].as_u64().unwrap();
            assert_eq!(shown(&s, placed).as_deref(), Some("new.png"), "{steps:?}, then a click");
        }
    }
}

/// Every parameter that names a place wins over what is selected and over the insertion point, for a picture and a text
/// file, and so does a frame named outright: nothing that was there changes, and the file gets an object of its own.
#[test]
fn a_named_place_wins_over_the_selection() {
    let places = [
        ("x", json!(300)),
        ("y", json!(300)),
        ("spread", json!(0)),
        ("page", json!(1)),
        ("rect", json!([300, 300, 400, 400])),
        ("width", json!(50)),
        ("height", json!(50)),
        ("frame", Value::Null),
    ];
    for (name, data) in [("b.png", png(10, 20)), ("notes.txt", base64_encode(b"New words"))] {
        for (key, value) in &places {
            for selected in ["text frame", "empty frame", "insertion point"] {
                let case = format!("{name}, {key} given, {selected}");
                let mut s = session();
                let made = s.execute("frame.create", &json!({"rect": [50, 100, 150, 160], "content": "text", "text": "Old words"})).unwrap();
                let (empty, named) = (frame(&mut s, 200.0, "unassigned"), frame(&mut s, 300.0, "unassigned"));
                let story = StoryId(made["story"].as_u64().unwrap());
                match selected {
                    "text frame" => s.execute("selection.set", &json!({"ids": [made["id"]]})).unwrap(),
                    "empty frame" => s.execute("selection.set", &json!({"ids": [empty]})).unwrap(),
                    _ => s.execute("text.select", &json!({"story": story.0, "anchor": 3, "focus": 3})).unwrap(),
                };
                let mut p = json!({"base64": data, "name": name});
                p[*key] = if *key == "frame" { json!(named) } else { value.clone() };
                let r = s.execute("file.place", &p).unwrap();

                let d = &s.doc().unwrap().doc;
                assert_eq!(d.story(story).unwrap().text.trim_end(), "Old words", "{case}");
                assert!(matches!(d.item(ItemId(empty)).unwrap().content, Content::Unassigned), "{case}");
                assert_eq!(matches!(d.item(ItemId(named)).unwrap().content, Content::Unassigned), *key != "frame", "{case}");
                assert_eq!(d.spreads[0].items.len(), if *key == "frame" { 3 } else { 4 }, "{case}");
                assert_eq!((&r["replaced"], &r["note"]), (&json!(*key == "frame"), &Value::Null), "{case}");
                if (name, *key) == ("notes.txt", "rect") {
                    let there = designcraft_geom::Rect::new(300.0, 300.0, 400.0, 400.0);
                    assert!(d.spreads[0].items.iter().any(|item| item.bounds() == there), "{case}");
                }
            }
        }
    }
}
