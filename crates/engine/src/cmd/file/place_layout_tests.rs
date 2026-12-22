//! Pages of other layout documents: read, loaded into the place cursor and placed.

use std::sync::Arc;

use designcraft_doc::{Document, ItemId, LayerId};
use designcraft_geom::Rect;
use serde_json::{Value, json};

use super::place_replace_tests::{png, session};
use super::{base64_encode, to_bytes};
use crate::cmd::LayoutSource;
use crate::{STEP_PLACE, Session};

const SIZES: [(f64, f64); 4] = [(200.0, 200.0), (400.0, 300.0), (100.0, 100.0), (300.0, 150.0)];

fn document(s: &Session) -> &Arc<Document> {
    &s.doc().unwrap().doc
}

/// A document of single pages of [`SIZES`]: on each but the last, a frame as large as the page and one inside it.
fn four_pages() -> Document {
    let mut s = Session::new();
    s.execute("file.new", &json!({"pages": SIZES.len(), "facingPages": false})).unwrap();
    for (spread, (w, h)) in SIZES.iter().enumerate().take(SIZES.len() - 1) {
        for rect in [[0.0, 0.0, *w, *h], [10.0, 10.0, 50.0, 40.0]] {
            s.execute("frame.create", &json!({"rect": rect, "spread": spread})).unwrap();
        }
    }
    let mut d = Document::clone(document(&s));
    for (spread, size) in d.spreads.iter_mut().zip(SIZES) {
        let page = &mut Arc::make_mut(spread).pages[0];
        (page.width, page.height) = size;
    }
    d
}

fn file(d: &Document) -> Value {
    json!({"base64": base64_encode(&to_bytes(d).unwrap()), "name": "four.designcraft"})
}

/// `file` with the `more` parameters.
fn with(file: &Value, more: Value) -> Value {
    let mut p = file.clone();
    p.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
    p
}

fn bounds(s: &Session, r: &Value) -> Rect {
    document(s).item(ItemId(r["id"].as_u64().unwrap())).unwrap().bounds()
}

fn assert_near(a: Rect, b: Rect) {
    let off = [a.x0 - b.x0, a.y0 - b.y0, a.x1 - b.x1, a.y1 - b.y1];
    assert!(off.iter().all(|d| d.abs() < 1e-6), "{a:?} is not {b:?}");
}

/// The pages listed wait in their order and change nothing in the document. A click puts each down as one group of its
/// page's size, a drag scales it to fit, and each is one undo step that leaves the pages still waiting.
#[test]
fn pages_load_in_order_and_land_as_groups_of_their_own_size() {
    let mut s = session();
    let before = Arc::clone(document(&s));
    let r = s.execute("file.place", &with(&file(&four_pages()), json!({"loadCursor": true, "import": {"pages": "3, 1-2, 3"}}))).unwrap();
    assert_eq!((r["pages"].clone(), r["remaining"].clone(), r["name"].clone()), (json!(4), json!(4), json!("four.designcraft")));
    assert!(Arc::ptr_eq(&before, document(&s)) && s.doc().unwrap().history.undo.is_empty(), "loading isn't an edit");

    for (w, h) in [SIZES[2], SIZES[0]] {
        assert_eq!(s.loaded_cursor().unwrap().size, (w, h));
        let r = s.execute("place.drop", &json!({"x": 20, "y": 30})).unwrap();
        assert_near(bounds(&s, &r), Rect::new(20.0, 30.0, 20.0 + w, 30.0 + h));
        let id = ItemId(r["id"].as_u64().unwrap());
        assert_eq!((document(&s).item(id).unwrap().children().len(), &s.doc().unwrap().selection.items), (2, &vec![id]));
    }
    // 400 by 300 fits this rect by its width.
    let r = s.execute("place.drop", &json!({"x": 0, "y": 0, "rect": [10, 10, 210, 410]})).unwrap();
    assert_near(bounds(&s, &r), Rect::new(10.0, 10.0, 210.0, 160.0));

    for left in [2, 1, 0] {
        assert_eq!(s.execute("edit.undo", &json!({})).unwrap()["undone"], STEP_PLACE);
        assert_eq!(document(&s).spreads[0].items.iter().count(), left);
    }
    assert_eq!(s.loaded_cursor().unwrap().size, SIZES[2], "the last page still waits");
    s.execute("place.drop", &json!({"x": 0, "y": 0})).unwrap();
    assert!(s.loaded.is_none());
}

/// A page waiting in the cursor goes only on the page: every other target is refused, and it keeps waiting.
#[test]
fn a_page_goes_into_no_frame_cell_or_grid() {
    let mut s = session();
    let frame = s.execute("frame.create", &json!({"rect": [50, 50, 150, 150]})).unwrap()["id"].clone();
    let source = file(&four_pages());
    let r = s.execute("file.place", &with(&source, json!({"frame": frame}))).unwrap();
    assert!(r["loaded"] == true && r["note"].as_str().unwrap().contains("frame"), "{r}");
    let before = Arc::clone(document(&s));
    for (command, p, why) in [
        ("place.drop", json!({"frame": frame}), "frame"),
        ("place.drop", json!({"story": 1, "table": 1, "row": 0, "col": 0}), "table cell"),
        ("place.drop", json!({"allPages": true, "x": 0, "y": 0}), "one page"),
        ("place.grid", json!({"rect": [0, 0, 100, 100]}), "only pictures"),
        ("place.contactSheet", json!({}), "only pictures"),
    ] {
        let e = s.execute(command, &p).unwrap_err().to_string();
        assert!(e.contains(why), "{command} {p}: {e}");
        assert!(s.loaded.is_some() && Arc::ptr_eq(&before, document(&s)), "{command} {p}");
    }
    // Without the cursor there is room for one page only.
    let e = s.execute("file.place", &with(&source, json!({"import": {"pages": "1-2"}}))).unwrap_err().to_string();
    assert!(e.contains("loadCursor"), "{e}");
}

/// A page without objects is refused alone and skipped among others. Of several files, a damaged one and one with nothing
/// to place are named and the others load.
#[test]
fn empty_pages_are_skipped_and_unusable_files_named() {
    let mut s = session();
    let source = file(&four_pages());
    let place = |s: &mut Session, pages: &str| s.execute("file.place", &with(&source, json!({"loadCursor": true, "import": {"pages": pages}})));
    for pages in ["4", "4, 4"] {
        assert!(place(&mut s, pages).unwrap_err().to_string().contains("page 4 has no objects"));
        assert!(s.loaded.is_none());
    }
    let r = place(&mut s, "all").unwrap();
    assert_eq!((r["pages"].clone(), r["skipped"].clone()), (json!(3), json!([4])));
    assert!(r["warnings"][0].as_str().unwrap().ends_with("skipped: 4."), "{r}");

    let empty = with(&file(document(&session())), json!({"name": "empty.designcraft"}));
    let files = json!([
        {"base64": base64_encode(b"PK, but no package"), "name": "broken.idml"},
        source,
        empty,
        {"base64": png(20, 10), "name": "a.png"},
    ]);
    let r = s.execute("place.load", &json!({"files": files})).unwrap();
    let refused: Vec<&str> = r["refused"].as_array().unwrap().iter().filter_map(Value::as_str).collect();
    assert!(matches!(refused.as_slice(), [a, b] if a.starts_with("broken.idml: ") && b.starts_with("empty.designcraft: ")), "{refused:?}");
    let waiting: Vec<&str> = s.loaded.iter().chain(&s.loaded_queue).map(|item| item.name(document(&s))).collect();
    assert_eq!(waiting, ["four.designcraft", "a.png"]);
}

/// Each page brings the part of a story it shows, not the start of the whole one.
#[test]
fn a_page_brings_its_own_part_of_a_threaded_story() {
    let mut a = Session::new();
    a.execute("file.new", &json!({"pages": 2, "facingPages": false})).unwrap();
    let text = (0..200).map(|i| format!("Sentence {i} of the story.")).collect::<Vec<_>>().join(" ");
    let first = a.execute("frame.create", &json!({"rect": [36, 36, 300, 120], "content": "text", "text": text})).unwrap();
    let second = a.execute("frame.create", &json!({"rect": [36, 36, 300, 700], "content": "text", "text": "", "spread": 1})).unwrap();
    a.execute("text.thread", &json!({"from": first["id"], "to": second["id"]})).unwrap();

    let mut s = session();
    s.execute("file.place", &with(&file(document(&a)), json!({"loadCursor": true, "import": {"pages": "all"}}))).unwrap();
    let mut part = || {
        let r = s.execute("place.drop", &json!({"x": 0, "y": 0})).unwrap();
        let d = document(&s);
        d.story(d.item(ItemId(r["id"].as_u64().unwrap())).unwrap().text_frame().unwrap().story).unwrap().text.clone()
    };
    let (first, second) = (part(), part());
    assert!(!first.is_empty() && !second.is_empty());
    assert_eq!(format!("{first}{second}"), text);
}

/// What doesn't show on the page doesn't come along, in the preview or on the page. The rest lands on the active layer,
/// free to move.
#[test]
fn only_what_shows_on_the_page_is_previewed_and_placed() {
    let mut a = Session::new();
    a.execute("file.new", &json!({"facingPages": false, "width": 200, "height": 100})).unwrap();
    let rects = [[0, 0, 100, 100], [100, 0, 200, 100], [150, 0, 200, 100], [300, 0, 400, 100]];
    let ids = rects.map(|rect| ItemId(a.execute("frame.create", &json!({"rect": rect})).unwrap()["id"].as_u64().unwrap()));
    let mut d = Document::clone(document(&a));
    let layer = LayerId(d.alloc());
    let hidden = designcraft_doc::Layer { id: layer, visible: false, ..d.layers[0].clone() };
    d.layers.push(hidden);
    for id in ids {
        let it = d.item_mut(id).unwrap();
        it.fill.swatch = "[Black]".into();
        it.locked = true;
    }
    d.item_mut(ids[1]).unwrap().layer = layer;
    d.item_mut(ids[2]).unwrap().hidden = true;

    let bytes = to_bytes(&d).unwrap();
    let preview = LayoutSource::read("a.designcraft", &bytes, None).unwrap().preview(0, 80, &|| false).unwrap();
    assert_eq!((preview.width, preview.height), (80, 40));
    assert!(preview.pixel(20, 20)[0] < 100 && preview.pixel(70, 20)[0] > 200, "the left half is drawn, the right half isn't");

    let mut s = session();
    let r = s.execute("file.place", &json!({"base64": base64_encode(&bytes), "name": "a.designcraft"})).unwrap();
    assert_eq!(r["items"], 1);
    let it = document(&s).item(ItemId(r["id"].as_u64().unwrap())).unwrap();
    assert_eq!((it.layer, it.locked), (s.doc().unwrap().active_layer, false));
    assert_near(it.bounds(), Rect::new(0.0, 0.0, 100.0, 100.0));
}

/// INDD goes through the converter, whose error names the file and is this command's.
#[test]
fn an_indd_file_is_converted_and_its_error_is_the_command_s() {
    let mut s = session();
    let broken = json!({"base64": base64_encode(&[0; 4096]), "name": "Brochure.indd"});
    for (command, p) in [
        ("file.place", with(&broken, json!({"loadCursor": true}))),
        ("place.load", broken.clone()),
        ("import.inspect", broken.clone()),
    ] {
        let e = s.execute(command, &p).unwrap_err();
        assert!(matches!(&e, crate::EngineError::BadParams { cmd, msg } if cmd == command && msg.starts_with("Brochure.indd: can't convert")), "{e}");
    }
    assert!(s.loaded.is_none());
}

#[test]
fn a_document_s_facts_are_its_pages() {
    let mut s = Session::new();
    let facts = s.execute("import.inspect", &file(&four_pages())).unwrap();
    assert_eq!((facts["format"].clone(), facts["pages"].clone()), (json!("designcraft"), json!(4)));
    assert_eq!(facts["pageSizes"], json!(SIZES));
}

#[cfg(not(target_arch = "wasm32"))]
mod files {
    use super::*;

    /// The active document is refused by whatever name its file goes, before it is read as a document.
    #[test]
    fn a_document_isn_t_placed_into_itself() {
        let dir = tempfile::TempDir::new().unwrap();
        std::fs::create_dir(dir.path().join("sub")).unwrap();
        let path = dir.path().join("a.designcraft");
        let mut s = session();
        s.execute("frame.create", &json!({"rect": [0, 0, 50, 50]})).unwrap();
        s.execute("file.saveAs", &json!({"path": path})).unwrap();
        let mut spellings = vec![path.clone(), dir.path().join("sub/../a.designcraft")];
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(&path, dir.path().join("link.designcraft")).unwrap();
            spellings.push(dir.path().join("link.designcraft"));
        }
        for path in spellings {
            for command in ["file.place", "place.load"] {
                let e = s.execute(command, &json!({"path": path})).unwrap_err().to_string();
                assert!(e.contains("A document can't be placed into itself."), "{command} {path:?}: {e}");
            }
        }
    }

    /// A picture on a placed page links to its file by a path from the folder of the document it is in, also after the
    /// source's folder has moved.
    #[test]
    fn pictures_link_from_the_folder_of_the_document_they_are_placed_in() {
        let dir = tempfile::TempDir::new().unwrap();
        let (before, after) = (dir.path().join("before"), dir.path().join("after"));
        for folder in [before.join("pics"), dir.path().join("elsewhere/deep")] {
            std::fs::create_dir_all(folder).unwrap();
        }
        // Too large to be embedded on its own: pixels that don't compress.
        let mut seed = 7u32;
        let mut noise = || {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            seed.to_be_bytes()[0]
        };
        let pixels = (0..200 * 200).flat_map(|_| [noise(), noise(), noise(), 255]).collect();
        let picture = designcraft_render::Rendered { width: 200, height: 200, pixels }.to_png();
        std::fs::write(before.join("pics/photo.png"), picture).unwrap();
        let mut a = session();
        a.execute("file.saveAs", &json!({"path": before.join("source.designcraft")})).unwrap();
        a.execute("file.place", &json!({"path": before.join("pics/photo.png"), "x": 40, "y": 40})).unwrap();
        a.execute("file.save", &json!({})).unwrap();
        std::fs::rename(&before, &after).unwrap();

        let mut s = session();
        s.execute("file.saveAs", &json!({"path": dir.path().join("elsewhere/deep/other.designcraft")})).unwrap();
        s.execute("place.load", &json!({"path": after.join("source.designcraft")})).unwrap();
        s.execute("place.drop", &json!({"x": 0, "y": 0})).unwrap();
        assert!(document(&s).assets.values().next().unwrap().data.load().is_ok(), "its file is found");
        s.execute("file.save", &json!({})).unwrap();
        let stored = designcraft_format::load(&std::fs::read(dir.path().join("elsewhere/deep/other.designcraft")).unwrap()).unwrap();
        assert_eq!(stored.assets.values().next().unwrap().link_relative.as_deref(), Some("../../after/pics/photo.png"));
    }
}
