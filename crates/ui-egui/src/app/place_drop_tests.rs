//! Ways into the document the route table (`place_routes_tests`) leaves out.

use super::{DesignApp, ImportedFile, json};
use crate::Inbox;
use crate::tests::app_with_drop_item;
use designcraft_doc::{Content, ItemId};
use serde_json::Value;

fn png() -> Vec<u8> {
    designcraft_render::Rendered { width: 10, height: 10, pixels: vec![200; 400] }.to_png()
}

/// A window with one selected frame, empty or, for `text`, with words; and a point on it.
fn window(text: bool) -> (DesignApp, u64, egui::Pos2) {
    let mut params = json!({"rect": [36, 36, 136, 136]});
    if text {
        params["content"] = json!("text");
        params["text"] = json!("Old words");
    }
    let (mut app, frame, inside, _) = app_with_drop_item("frame.create", params);
    app.services.inbox = Some(Inbox::default());
    app.services.read = Some(Box::new(|p| std::fs::read(p).map_err(|e| e.to_string())));
    app.run("selection.set", json!({"ids": [frame]})).unwrap();
    (app, frame, inside)
}

fn deliver(app: &mut DesignApp, purpose: &str, files: &[(&str, Vec<u8>)]) {
    let request = app.import_request(purpose);
    let inbox = app.services.inbox.clone().unwrap();
    inbox.lock().unwrap().extend(files.iter().map(|(name, bytes)| ImportedFile {
        request: request.clone(),
        name: (*name).to_string(),
        bytes: bytes.clone(),
    }));
    app.drain_inbox();
}

fn waiting(app: &DesignApp) -> Vec<String> {
    let doc = &app.session.doc().unwrap().doc;
    app.session.loaded.iter().chain(&app.session.loaded_queue).map(|entry| entry.name(doc).to_string()).collect()
}

fn objects(app: &DesignApp) -> usize {
    app.session.doc().unwrap().doc.spreads.iter().map(|s| s.items.len()).sum()
}

fn holds_picture(app: &DesignApp, frame: u64) -> bool {
    matches!(app.session.doc().unwrap().doc.item(ItemId(frame)).unwrap().content, Content::Graphic(_))
}

/// A file dropped on a floating panel's window, at a position that would be over a frame in the main window, goes where a
/// drop with no point goes; the same position in the main window is on the frame.
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn a_drop_on_a_floating_panel_has_no_point() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.png").to_string_lossy().to_string();
    std::fs::write(&path, png()).unwrap();
    for (from_system, floating) in [(false, false), (false, true), (true, false), (true, true)] {
        let (mut app, frame, inside) = window(false);
        // Nothing selected: File > Place loads the cursor, and only a drop on the frame fills it.
        app.run("selection.set", json!({"ids": []})).unwrap();
        let viewport = if floating { egui::ViewportId::from_hash_of("floating panel") } else { egui::ViewportId::ROOT };
        let (pointer, system) = if from_system { (None, Some(inside)) } else { (Some(inside), None) };
        let generation = app.input_generation();
        app.pending_drops.push(crate::PendingDrop { path: path.clone(), pointer, system, batch: 0, viewport, generation });
        app.take_pending_drops();
        let case = format!("from the system: {from_system}, floating: {floating}");
        assert_eq!(holds_picture(&app, frame), !floating, "{case}");
        assert_eq!(waiting(&app).len(), usize::from(floating), "{case}");
        assert_eq!(objects(&app), 1, "{case}");
    }
}

/// Replace Selected Item is on and the one frame selected holds words: a picture waits in the cursor and the words stay,
/// whichever way it came.
#[test]
fn a_picture_leaves_a_selected_text_frame_alone_by_every_route() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.png").to_string_lossy().to_string();
    std::fs::write(&path, png()).unwrap();
    for route in ["place", "options", "drop", "browser place", "browser drop", "browser open"] {
        let (mut app, frame, _) = window(true);
        match route {
            "place" => drop(app.run("app.placeDialog", json!({"path": path}))),
            "options" => {
                app.run("app.placeWithOptions", json!({"path": path})).unwrap();
                if app.ui.dialog.is_some() {
                    super::dialogs::confirm(&mut app).unwrap();
                }
            }
            "drop" => app.open_dropped_batch(vec![(path.clone(), None)]),
            other => deliver(&mut app, other.trim_start_matches("browser "), &[("a.png", png())]),
        }
        let doc = &app.session.doc().unwrap().doc;
        let Content::Text(t) = &doc.item(ItemId(frame)).unwrap().content else { panic!("{route}: the frame holds a picture") };
        assert_eq!(doc.story(t.story).unwrap().text.trim_end(), "Old words", "{route}");
        assert_eq!(waiting(&app), ["a.png"], "{route}");
        assert_eq!(objects(&app), 1, "{route}");
    }
}

/// A picture and a text file dropped together with no point: the picture waits, the text gets a frame of its own, and the
/// selected frame stays empty.
#[test]
fn a_mixed_drop_with_no_point_leaves_the_selected_frame() {
    let dir = tempfile::tempdir().unwrap();
    let files = [("a.png", png()), ("notes.txt", b"New words".to_vec())];
    for (name, bytes) in &files {
        std::fs::write(dir.path().join(name), bytes).unwrap();
    }
    for reversed in [false, true] {
        for browser in [false, true] {
            let mut files = files.clone();
            if reversed {
                files.reverse();
            }
            let (mut app, frame, _) = window(false);
            if browser {
                deliver(&mut app, "drop", &files);
            } else {
                app.open_dropped_batch(files.iter().map(|(name, _)| (dir.path().join(name).to_string_lossy().to_string(), None)).collect());
            }
            let case = format!("in a browser: {browser}, text first: {reversed}");
            assert!(matches!(app.session.doc().unwrap().doc.item(ItemId(frame)).unwrap().content, Content::Unassigned), "{case}");
            assert_eq!(waiting(&app), ["a.png"], "{case}");
            assert_eq!(objects(&app), 2, "{case}");
        }
    }
}

/// A file whose load was undone doesn't count when the window places the next: it goes into the frame selected.
#[test]
fn a_place_after_an_undone_load_fills_the_selected_frame() {
    for several in [false, true] {
        let (mut app, frame, _) = window(false);
        let file = |name: &str, side: u8| -> Value {
            let bytes = designcraft_render::Rendered { width: 10, height: 10, pixels: vec![side; 400] }.to_png();
            json!({"base64": designcraft_engine::cmd::base64_encode(&bytes), "name": name})
        };
        let files = if several { json!([file("a.png", 10), file("b.png", 20)]) } else { json!([file("a.png", 10)]) };
        app.run("place.load", json!({"files": files})).unwrap();
        app.run("edit.undo", json!({})).unwrap();
        app.run("selection.set", json!({"ids": [frame]})).unwrap();
        deliver(&mut app, "place", &[("c.png", png())]);
        assert!(holds_picture(&app, frame), "several: {several}");
        assert!(waiting(&app).is_empty(), "several: {several}");
    }
}
