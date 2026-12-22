//! Every way a file goes from the window into the document, against one rule for where it lands.

use super::files::browser_import_tests::pdf_pages;
use super::import_queue::CANT_PLACE;
use super::{DesignApp, ImportRequest, ImportedFile, dialogs, json};
use crate::Inbox;
use crate::tests::app_with_drop_item;
use designcraft_doc::{Content, ItemId};
use egui::{Pos2, pos2};

/// A way to place a file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Route {
    Place,
    WithOptions,
    /// Dropped where the pointer isn't known.
    DropAnywhere,
    DropOnPage,
    DropOnFrame,
    BrowserPlace,
    BrowserWithOptions,
    BrowserDrop,
    /// Replace Image and Import Image, in Properties and the task bar.
    Button,
    BrowserButton,
}

use Route::{BrowserButton, BrowserDrop, BrowserPlace, BrowserWithOptions, Button, DropAnywhere, DropOnFrame, DropOnPage, Place, WithOptions};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    /// A picture of one page, which joins the files waiting when it is dropped on the page.
    Picture,
    /// A PDF or an .ai file, and how many of its pages are chosen in the import options; 0: they stay as they open.
    Paged(usize),
    Media,
    Text,
    /// Objects that land over what is on the page, never in a frame, and get no caption.
    Snippet,
}

/// What became of a file.
#[derive(Debug, PartialEq, Eq)]
struct Seen {
    /// The selected frame holds it.
    filled: bool,
    new_objects: usize,
    /// How many entries the place cursor got after the file that waited.
    loaded: usize,
    /// The next click places the picture's caption.
    caption_next: bool,
    /// How many of the new entries ask for a caption once they are placed.
    captions_later: usize,
    refused: bool,
}

/// Where a file goes, from the rules alone.
fn expected(route: Route, kind: Kind, (replace, waiting, captions): (bool, bool, bool)) -> Seen {
    enum Goes {
        Frame,
        NewObject,
        Cursor,
        Nowhere,
    }
    let named = matches!(route, Button | BrowserButton);
    let dropped = matches!(route, DropAnywhere | DropOnPage | DropOnFrame | BrowserDrop);
    let pages = if let Kind::Paged(chosen) = kind { chosen.max(1) } else { 1 };
    let picture = matches!(kind, Kind::Picture | Kind::Paged(_));
    let goes = if kind == Kind::Snippet {
        match route {
            Button | BrowserButton => Goes::Nowhere,
            DropOnPage | DropOnFrame if !waiting => Goes::NewObject,
            _ => Goes::Cursor,
        }
    } else if named {
        if picture { Goes::Frame } else { Goes::Nowhere }
    } else if kind == Kind::Text && dropped {
        Goes::NewObject
    } else if route == DropOnFrame {
        Goes::Frame
    } else if route == DropOnPage {
        if pages > 1 || (kind == Kind::Picture && waiting) { Goes::Cursor } else { Goes::NewObject }
    } else if replace && !waiting && pages == 1 {
        Goes::Frame
    } else if picture {
        Goes::Cursor
    } else {
        Goes::NewObject
    };
    let filled = matches!(goes, Goes::Frame);
    let loaded = match goes {
        Goes::Cursor => pages,
        Goes::Frame => pages - 1,
        Goes::NewObject | Goes::Nowhere => 0,
    };
    let new_objects = usize::from(matches!(goes, Goes::NewObject));
    Seen {
        filled,
        new_objects,
        loaded,
        caption_next: captions && picture && (filled || new_objects > 0),
        captions_later: if captions && picture { loaded } else { 0 },
        refused: matches!(goes, Goes::Nowhere),
    }
}

fn svg(width: u32) -> Vec<u8> {
    format!(r##"<svg xmlns="http://www.w3.org/2000/svg" width="{width}" height="10"><rect width="{width}" height="10" fill="#ff0000"/></svg>"##)
        .into_bytes()
}

fn png() -> Vec<u8> {
    designcraft_render::Rendered { width: 10, height: 10, pixels: vec![200; 400] }.to_png()
}

fn spreadsheet() -> Vec<u8> {
    use std::io::Write;
    let content = r#"<office:document-content xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:table="urn:oasis:names:tc:opendocument:xmlns:table:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0"><office:body><office:spreadsheet><table:table table:name="S"><table:table-row><table:table-cell office:value-type="string"><text:p>a</text:p></table:table-cell></table:table-row></table:table></office:spreadsheet></office:body></office:document-content>"#;
    let mut z = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let stored = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    z.start_file("mimetype", stored).unwrap();
    z.write_all(b"application/vnd.oasis.opendocument.spreadsheet").unwrap();
    z.start_file("content.xml", stored).unwrap();
    z.write_all(content.as_bytes()).unwrap();
    z.finish().unwrap().into_inner()
}

/// A snippet of one object.
fn snippet() -> Vec<u8> {
    let mut s = designcraft_engine::Session::new();
    s.execute("file.new", &json!({})).unwrap();
    s.execute("frame.create", &json!({"rect": [10, 10, 50, 40]})).unwrap();
    designcraft_engine::cmd::base64_decode(s.execute("snippet.export", &json!({})).unwrap()["base64"].as_str().unwrap())
}

const OLD_WORDS: &str = "Old words";

/// A window with one frame, selected, that holds a picture or, for `text`, words; with the frame, a point on it and one
/// on the empty page.
fn window(text: bool) -> (DesignApp, u64, Pos2, Pos2) {
    let content = if text { json!({"content": "text", "text": OLD_WORDS}) } else { json!({}) };
    let mut params = json!({"rect": [36, 36, 136, 136]});
    params.as_object_mut().unwrap().extend(content.as_object().unwrap().clone());
    let (mut app, frame, inside, outside) = app_with_drop_item("frame.create", params);
    app.services.inbox = Some(Inbox::default());
    app.services.read = Some(Box::new(|p| std::fs::read(p).map_err(|e| e.to_string())));
    if !text {
        app.run("file.place", json!({"base64": base64(&svg(20)), "name": "old.svg", "frame": frame})).unwrap();
    }
    app.run("selection.set", json!({"ids": [frame]})).unwrap();
    (app, frame, inside, outside)
}

fn base64(bytes: &[u8]) -> String {
    designcraft_engine::cmd::base64_encode(bytes)
}

fn deliver(app: &mut DesignApp, request: &ImportRequest, files: &[(&str, Vec<u8>)]) {
    let inbox = app.services.inbox.clone().unwrap();
    inbox.lock().unwrap().extend(files.iter().map(|(name, bytes)| ImportedFile {
        request: request.clone(),
        name: (*name).to_string(),
        bytes: bytes.clone(),
    }));
    app.drain_inbox();
}

fn objects(app: &DesignApp) -> usize {
    app.session.doc().unwrap().doc.spreads.iter().map(|s| s.items.len()).sum()
}

/// The names of what waits in the place cursor.
fn loaded_names(app: &DesignApp) -> Vec<String> {
    let doc = &app.session.doc().unwrap().doc;
    app.session.loaded.iter().chain(&app.session.loaded_queue).map(|entry| entry.name(doc).to_string()).collect()
}

/// Whether `frame` holds what it held first.
fn unchanged(app: &DesignApp, frame: u64) -> bool {
    let doc = &app.session.doc().unwrap().doc;
    match &doc.item(ItemId(frame)).unwrap().content {
        Content::Graphic(g) => doc.assets[&g.asset].name == "old.svg",
        Content::Text(t) => doc.story(t.story).unwrap().text.trim_end() == OLD_WORDS,
        _ => false,
    }
}

/// The title of the alert shown, if any.
fn alert(app: &DesignApp) -> Option<String> {
    app.ui.dialog.as_ref().filter(|d| d.id == "alert").map(|d| d.s("title"))
}

/// Each way of `routes` to place a file x every kind of file x File › Place Options x a file waiting in the place cursor: the file
/// goes where one rule says, and the file that waited still waits.
fn check(routes: &[Route]) {
    let dir = tempfile::tempdir().unwrap();
    let ai = [pdf_pages(1), b"\n% /AIPrivateData1\n".to_vec()].concat();
    let kinds = [
        ("new.svg", Kind::Picture, svg(30)),
        ("new.png", Kind::Picture, png()),
        ("one.pdf", Kind::Paged(0), pdf_pages(1)),
        ("three.pdf", Kind::Paged(0), pdf_pages(3)),
        ("three.pdf", Kind::Paged(3), pdf_pages(3)),
        ("one.ai", Kind::Paged(0), ai),
        ("clip.mp4", Kind::Media, b"video".to_vec()),
        ("song.mp3", Kind::Media, b"sound".to_vec()),
        ("notes.txt", Kind::Text, b"New words".to_vec()),
        ("notes.rtf", Kind::Text, br"{\rtf1 New words}".to_vec()),
        ("cells.ods", Kind::Text, spreadsheet()),
        ("part.idms", Kind::Snippet, snippet()),
    ];
    let mut wrong = Vec::new();
    for (r, route) in routes.iter().copied().enumerate() {
        for (k, (name, kind, bytes)) in kinds.iter().enumerate() {
            for case in 0..8usize {
                let [replace, ask, waiting] = [1, 2, 4].map(|bit| case & bit != 0);
                // Each route and kind meets both, in half of its cases.
                let captions = (r + k + case.count_ones() as usize).is_multiple_of(2);
                let options = matches!(route, WithOptions | BrowserWithOptions);
                // The switch adds nothing to Place with Options, and without a dialog no pages are chosen.
                if (options && ask) || (*kind == Kind::Paged(3) && !options && !ask) {
                    continue;
                }
                let (mut app, frame, inside, outside) = window(*kind == Kind::Text);
                if waiting {
                    app.run("place.load", json!({"base64": base64(&svg(40)), "name": "waiting.svg"})).unwrap();
                }
                app.run("place.options", json!({"replaceSelected": replace, "showImportOptions": ask, "createStaticCaptions": captions})).unwrap();
                assert_eq!(app.session.active().unwrap().selection.items, [ItemId(frame)]);
                let before = objects(&app);

                let path = dir.path().join(name).to_string_lossy().to_string();
                std::fs::write(&path, bytes).unwrap();
                let request = app.import_request(if route == BrowserDrop { "drop" } else { "place" });
                let files = [(*name, bytes.clone())];
                // A file that can't be placed answers with an error and shows its alert, which `Seen` tells.
                match route {
                    Place => drop(app.run("app.placeDialog", json!({"path": path}))),
                    WithOptions => drop(app.run("app.placeWithOptions", json!({"path": path}))),
                    DropAnywhere => app.open_dropped_batch(vec![(path, None)]),
                    DropOnPage => app.open_dropped_batch(vec![(path, Some(outside))]),
                    DropOnFrame => app.open_dropped_batch(vec![(path, Some(inside))]),
                    BrowserPlace | BrowserDrop => deliver(&mut app, &request, &files),
                    BrowserWithOptions => deliver(&mut app, &ImportRequest { options: true, ..request }, &files),
                    Button => drop(app.place_path_into(&path, frame)),
                    BrowserButton => deliver(&mut app, &ImportRequest { frame: Some(frame), ..request }, &files),
                }
                let row = format!("{route:?} {name} {kind:?}, replace {replace}, ask {ask}, waiting {waiting}, captions {captions}");
                if app.ui.dialog.is_some() && alert(&app).is_none() {
                    if let (Kind::Paged(3), Some(d)) = (kind, app.ui.dialog.as_mut()) {
                        d.fields.insert("pageChoice".into(), json!("range"));
                        d.fields.insert("range".into(), json!("1-3"));
                    }
                    if let Err(e) = dialogs::confirm(&mut app) {
                        wrong.push(format!("{row}: OK is refused: {e}"));
                    }
                }

                let entries: Vec<_> = app.session.loaded.iter().chain(&app.session.loaded_queue).collect();
                if waiting && loaded_names(&app).first().map(String::as_str) != Some("waiting.svg") {
                    wrong.push(format!("{row}: the file that waited is gone"));
                }
                let new = entries.get(usize::from(waiting)..).unwrap_or_default();
                let seen = Seen {
                    filled: !unchanged(&app, frame),
                    new_objects: objects(&app) - before,
                    loaded: new.len(),
                    caption_next: app.session.waiting_caption().is_some(),
                    captions_later: new.iter().filter(|entry| entry.as_graphic().is_some_and(|g| g.caption)).count(),
                    refused: alert(&app).as_deref() == Some(CANT_PLACE),
                };
                let expected = expected(route, *kind, (replace, waiting, captions));
                if seen != expected {
                    wrong.push(format!("{row}:\n  {seen:?}, not\n  {expected:?}"));
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{} rows:\n{}", wrong.len(), wrong.join("\n"));
}

#[test]
fn file_place_follows_the_rule() {
    check(&[Place, WithOptions]);
}

#[test]
fn a_drop_off_the_page_follows_the_rule() {
    check(&[DropAnywhere, BrowserDrop]);
}

#[test]
fn a_drop_on_the_page_follows_the_rule() {
    check(&[DropOnPage, DropOnFrame]);
}

#[test]
fn a_browsers_place_follows_the_rule() {
    check(&[BrowserPlace, BrowserWithOptions]);
}

#[test]
fn replace_image_follows_the_rule() {
    check(&[Button, BrowserButton]);
}

/// Text dropped while words are selected gets a frame of its own, wherever it was dropped: the story it was in keeps
/// its words.
#[test]
fn dropped_text_leaves_the_selected_words_alone() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("notes.txt").to_string_lossy().to_string();
    std::fs::write(&path, "New words").unwrap();
    let off_canvas = pos2(-50.0, -50.0);
    for place in ["browser", "unknown", "off the canvas", "on the frame"] {
        let (mut app, frame, inside, _) = window(true);
        let story = app.session.doc().unwrap().doc.item(ItemId(frame)).and_then(|it| it.text_frame()).unwrap().story;
        app.run("text.select", json!({"story": story.0, "anchor": 0, "focus": 3})).unwrap();
        let pointer = match place {
            "off the canvas" => Some(off_canvas),
            "on the frame" => Some(inside),
            _ => None,
        };
        if place == "browser" {
            let request = app.import_request("drop");
            deliver(&mut app, &request, &[("notes.txt", b"New words".to_vec())]);
        } else {
            app.open_dropped_batch(vec![(path.clone(), pointer)]);
        }
        assert!(unchanged(&app, frame), "{place}");
        assert_eq!(objects(&app), 2, "{place}: the text has a frame of its own");
    }
}

/// Files dropped together where no place is known wait in the place cursor: none of them takes the selected frame.
#[test]
fn files_dropped_together_with_no_place_leave_the_selected_frame() {
    let dir = tempfile::tempdir().unwrap();
    let names = ["one.pdf", "two.pdf"];
    let paths = names.map(|name| dir.path().join(name).to_string_lossy().to_string());
    // A comment after the end tells them apart: files with the same bytes and no path share one asset, and its name.
    let bytes = |name: &str| [pdf_pages(1), format!("% {name}\n").into_bytes()].concat();
    for (name, path) in names.into_iter().zip(&paths) {
        std::fs::write(path, bytes(name)).unwrap();
    }
    for browser in [false, true] {
        let (mut app, frame, _, _) = window(false);
        if browser {
            let request = app.import_request("drop");
            deliver(&mut app, &request, &names.map(|name| (name, bytes(name))));
        } else {
            app.open_dropped_batch(paths.iter().map(|path| (path.clone(), None)).collect());
        }
        assert!(unchanged(&app, frame), "in a browser: {browser}");
        assert_eq!(loaded_names(&app), names, "in a browser: {browser}");
    }
}

/// The alert about dropped files says what couldn't be done with them: opened, placed, or some of both.
#[test]
fn the_alert_about_dropped_files_says_what_failed() {
    let dir = tempfile::tempdir().unwrap();
    let (document, picture) = ("cut.idml", "cut.png");
    for (name, bytes) in [(document, &b"not a package"[..]), (picture, &b"\x89PNG\r\n\x1a\n"[..])] {
        std::fs::write(dir.path().join(name), bytes).unwrap();
    }
    for (names, title) in [
        (&[document][..], "Can't Open the File"),
        (&[picture][..], "Can't Place the File"),
        (&[document, picture][..], "Can't Open or Place Some Files"),
    ] {
        let (mut app, ..) = window(false);
        app.open_dropped_batch(names.iter().map(|name| (dir.path().join(name).to_string_lossy().to_string(), None)).collect());
        assert_eq!(alert(&app).as_deref(), Some(title), "{names:?}");
        let message = app.ui.dialog.as_ref().map(|d| d.s("message")).unwrap_or_default();
        assert!(names.iter().all(|name| message.contains(name)), "{names:?}: {message}");
    }
}

/// More files than the place cursor holds load none, and automation is told so.
#[test]
fn a_batch_that_loads_nothing_is_an_error() {
    let (mut app, ..) = window(false);
    let paths = (0..=1000).map(|i| format!("/nowhere/{i}.svg")).collect();
    assert!(app.place_paths(paths).is_err());
    assert!(app.session.loaded.is_none());
}
