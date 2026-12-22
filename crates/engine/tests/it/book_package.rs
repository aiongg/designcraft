//! Package Book, and the inventory of a document and of a book.

use std::path::{Path, PathBuf};

use designcraft_engine::Session;
use designcraft_fonts::testing::{font_with, with_fs_type};
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

fn refused(s: &mut Session, p: Value) -> String {
    s.execute("book.package", &p).expect_err("refused").to_string()
}

fn names(folder: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(folder).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
    names.sort();
    names
}

const SVG: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" width="9" height="9"><rect width="9" height="9"/></svg>"##;

/// A book of three documents in folders of their own, two of them with the same file name. Each
/// links the one logo and has a font of its own.
fn book() -> (tempfile::TempDir, Session, Vec<PathBuf>) {
    let dir = tempfile::Builder::new().prefix("dc-book-package-").tempdir().unwrap();
    std::fs::write(dir.path().join("logo.svg"), SVG).unwrap();
    let mut s = Session::new();
    let mut paths = Vec::new();
    for (n, name) in ["one/Chapter", "two/Chapter", "three/End"].iter().enumerate() {
        let path = dir.path().join(format!("{name}.designcraft"));
        let fonts = path.parent().unwrap().join("Document Fonts");
        std::fs::create_dir_all(&fonts).unwrap();
        // The third has the font of the first.
        let family = format!("DocFont Book Package {}", n % 2);
        std::fs::write(fonts.join("own.ttf"), font_with(&family, &['F']).unwrap()).unwrap();
        run(&mut s, "file.new", json!({}));
        run(&mut s, "file.place", json!({"path": dir.path().join("logo.svg"), "x": 5, "y": 5}));
        let frame = run(&mut s, "frame.create", json!({"rect": [72, 72, 200, 100], "content": "text", "text": "FFF"}));
        run(&mut s, "text.select", json!({"story": frame["story"], "anchor": 0, "focus": 3}));
        run(&mut s, "type.char", json!({"fontFamily": family, "fontStyle": "Regular"}));
        run(&mut s, "file.saveAs", json!({"path": path}));
        run(&mut s, "file.close", json!({}));
        paths.push(path);
    }
    run(&mut s, "book.new", json!({"path": dir.path().join("Guide.dcbook")}));
    run(&mut s, "book.add", json!({"paths": paths}));
    run(&mut s, "book.styleSource", json!({"index": 2}));
    run(&mut s, "book.syncOptions", json!({"swatches": false}));
    run(&mut s, "book.save", json!({}));
    (dir, s, paths)
}

#[test]
fn a_book_is_packaged_into_one_folder_with_each_shared_file_once() {
    let (dir, mut s, paths) = book();
    run(&mut s, "file.open", json!({"path": paths[1]}));
    run(&mut s, "frame.create", json!({"rect": [72, 200, 200, 300]}));
    let on_disk = std::fs::read(&paths[1]).unwrap();
    let r = run(&mut s, "book.package", json!({"dir": dir.path(), "folderName": ""}));
    let folder = dir.path().join("Guide Folder");
    assert_eq!(
        names(&folder),
        [
            "Chapter 2.designcraft",
            "Chapter 2.idml",
            "Chapter.designcraft",
            "Chapter.idml",
            "Document Fonts",
            "End.designcraft",
            "End.idml",
            "Guide.dcbook",
            "Instructions.txt",
            "Links"
        ]
    );
    assert_eq!(names(&folder.join("Links")), ["logo.svg"]);
    assert_eq!(names(&folder.join("Document Fonts")).len(), 2, "the font two documents bring is there once");
    let told = r["warnings"].to_string();
    assert_eq!(told.matches("unsaved changes").count(), 1, "{told}");
    assert_eq!(std::fs::read(&paths[1]).unwrap(), on_disk, "the open document's file is not saved");
    // A document is called what it is called in the package, and its section says where it came from.
    assert!(told.contains("Chapter 2.designcraft: it was packaged with unsaved changes"), "{told}");
    let report = r["report"].as_str().unwrap();
    let sections = ["Chapter.designcraft", "Chapter 2.designcraft", "End.designcraft"].map(|name| report.find(&format!("\n{name}\n==")).unwrap());
    assert!(sections.is_sorted(), "{report}");
    assert!(report[sections[1]..sections[2]].contains(&format!("Original: {}", paths[1].display())), "{report}");

    // Moved elsewhere and with the originals gone, the book opens complete.
    let moved = tempfile::tempdir().unwrap();
    std::fs::rename(&folder, moved.path().join("Guide")).unwrap();
    std::fs::remove_file(dir.path().join("logo.svg")).unwrap();
    let mut t = Session::new();
    run(&mut t, "book.open", json!({"path": moved.path().join("Guide/Guide.dcbook")}));
    let listed = run(&mut t, "book.list", json!({}));
    let documents = listed["documents"].as_array().unwrap();
    assert_eq!(
        documents.iter().map(|d| d["path"].as_str().unwrap()).collect::<Vec<_>>(),
        ["Chapter.designcraft", "Chapter 2.designcraft", "End.designcraft"]
    );
    assert!(documents.iter().all(|d| d["status"] == "available"), "{listed}");
    assert_eq!((&listed["styleSource"], &listed["syncOptions"]["swatches"]), (&json!(2), &json!(false)));
    let inventory = run(&mut t, "package.inventory", json!({"scope": "book"}));
    assert!(inventory["links"].as_array().unwrap().iter().all(|l| l["status"] == "ok"), "{inventory}");
    assert!(inventory["fonts"].as_array().unwrap().iter().all(|f| f["status"] == "ok"), "{inventory}");
    run(&mut t, "book.openDocument", json!({"index": 1}));
    assert_eq!(t.active().unwrap().doc.spreads[0].items.len(), 3, "the open document came with its unsaved frame");
}

#[test]
fn selected_documents_are_packaged_alone_and_a_missing_one_stops_the_package() {
    let (dir, mut s, paths) = book();
    let out = dir.path().join("Out");
    let package = |documents: Value| json!({"dir": out, "documents": documents, "idml": false});
    assert!(refused(&mut s, package(json!([]))).contains("leave it out"));
    assert!(refused(&mut s, package(json!([7]))).contains("no document 7"));
    std::fs::remove_file(&paths[0]).unwrap();
    assert!(refused(&mut s, json!({"dir": out})).contains("Chapter.designcraft is missing"));
    assert!(!out.exists(), "a refused package writes nothing");
    run(&mut s, "book.package", package(json!([1])));
    assert_eq!(names(&out), ["Chapter.designcraft", "Document Fonts", "Guide.dcbook", "Instructions.txt", "Links"]);
    let mut t = Session::new();
    run(&mut t, "book.open", json!({"path": out.join("Guide.dcbook")}));
    let listed = run(&mut t, "book.list", json!({}));
    assert_eq!((listed["documents"].as_array().unwrap().len(), &listed["styleSource"]), (1, &json!(0)));
    // Replacing the folder a document of the book is in would delete it, selected or not.
    let here = json!({"dir": dir.path(), "folderName": "three", "overwrite": true, "documents": [1]});
    assert!(refused(&mut s, here).contains("in use"));
    assert!(paths[2].is_file());
    run(&mut s, "book.close", json!({}));
    assert!(refused(&mut s, json!({"dir": out})).contains("no book open"));
}

/// A document that fails after others were written leaves nothing of them.
#[test]
fn a_document_that_fails_leaves_nothing_of_the_others() {
    let (dir, mut s, paths) = book();
    run(&mut s, "file.open", json!({"path": paths[0]}));
    run(&mut s, "layout.pages.insert", json!({"after": 1, "count": 2}));
    let out = dir.path().join("Out");
    // The first has the page; the second does not.
    let failed = refused(&mut s, json!({"dir": out, "pdf": {"pages": "2"}}));
    assert!(failed.contains("Chapter.designcraft"), "{failed}");
    assert!(!out.exists());
    assert!(!names(dir.path()).iter().any(|n| n.starts_with(".designcraft-package")));
}

/// An open document goes into the package as it is in its window, so that is what is checked.
#[test]
fn an_unsaved_error_in_an_open_document_blocks_the_package() {
    let (dir, mut s, paths) = book();
    run(&mut s, "file.open", json!({"path": paths[0]}));
    let blocked = json!({"dir": dir.path().join("Out"), "preflight": "block"});
    run(&mut s, "book.package", json!({"dir": dir.path().join("Clean"), "preflight": "block"}));
    run(&mut s, "frame.create", json!({"rect": [72, 200, 90, 210], "content": "text", "text": "more words than fit ".repeat(20)}));
    let told = refused(&mut s, blocked);
    assert!(told.contains("Preflight found 1 errors"), "{told}");
    assert!(!dir.path().join("Out").exists());
}

/// The check before a package becomes the book's latest preflight once the package is made, and not when it is only
/// prepared, as it is before the question whether a folder is replaced.
#[test]
fn the_check_before_the_package_is_the_books_preflight() {
    use designcraft_engine::cmd::PackageProgress;
    let (dir, mut s, _) = book();
    let p = json!({"dir": dir.path().join("Out"), "preflight": "warn"});
    drop(s.prepare_package("book.package", &p).unwrap());
    assert!(run(&mut s, "book.preflightResult", json!({})).is_null());
    let mut job = s.prepare_package("book.package", &p).unwrap();
    let progress = PackageProgress::default();
    job.begin(&mut s, &progress);
    let made = std::thread::scope(|threads| threads.spawn(|| job.run(&progress)).join().unwrap());
    made.unwrap();
    assert_eq!(run(&mut s, "book.preflightResult", json!({}))["running"], true);
    progress.end(&mut s);
    let found = run(&mut s, "book.preflightResult", json!({}));
    assert_eq!((&found["running"], &found["checked"]), (&json!(false), &json!(3)), "{found}");
}

/// Each font and link once, with where it is used and what is wrong with it.
#[test]
fn the_inventory_says_where_fonts_are_used_and_what_needs_attention() {
    let dir = tempfile::tempdir().unwrap();
    let fonts = dir.path().join("Document Fonts");
    std::fs::create_dir(&fonts).unwrap();
    let family = |name: &str| format!("DocFont Inventory {name}");
    for (name, bits) in [("Overset", 0), ("Aside", 0), ("Restricted", 2), ("Bitmap", 0x200)] {
        let font = with_fs_type(font_with(&family(name), &['F']).unwrap(), bits).unwrap();
        std::fs::write(fonts.join(format!("{name}.ttf")), font).unwrap();
    }
    let mut s = Session::new();
    run(&mut s, "file.new", json!({"width": 300, "height": 300}));
    let mut text = |rect: [i32; 4], from: usize, text: &str, font: &str| {
        let frame = run(&mut s, "frame.create", json!({"rect": rect, "content": "text", "text": text}));
        run(&mut s, "text.select", json!({"story": frame["story"], "anchor": from, "focus": text.len()}));
        run(&mut s, "type.char", json!({"fontFamily": font, "fontStyle": "Regular"}));
    };
    let long = format!("{}FFF", "plain words ".repeat(40));
    text([10, 10, 100, 40], long.len() - 3, &long, &family("Overset"));
    text([-200, 10, -100, 40], 0, "FFF", &family("Aside"));
    text([10, 100, 100, 130], 0, "FFF", &family("Restricted"));
    text([10, 140, 100, 170], 0, "FFF", &family("Bitmap"));
    text([10, 180, 100, 210], 0, "FFF", "No Such Family 7");
    let png = designcraft_render::Rendered { width: 4, height: 3, pixels: [30, 90, 180, 255].repeat(12) }.to_png();
    let (photo, gone) = (dir.path().join("photo.png"), dir.path().join("gone.svg"));
    std::fs::write(&photo, png).unwrap();
    std::fs::write(&gone, SVG).unwrap();
    for (n, path) in [&photo, &gone].into_iter().enumerate() {
        run(&mut s, "edit.deselectAll", json!({}));
        run(&mut s, "file.place", json!({"path": path, "x": 120 + 60 * n, "y": 10, "width": 40}));
    }
    let path = dir.path().join("Inventory.designcraft");
    run(&mut s, "file.saveAs", json!({"path": path}));
    std::fs::remove_file(&gone).unwrap();
    let mut s = Session::new();
    run(&mut s, "file.open", json!({"path": path}));

    let r = run(&mut s, "package.inventory", json!({}));
    let font = |name: &str| r["fonts"].as_array().unwrap().iter().find(|f| f["family"] == *name).unwrap_or_else(|| panic!("{name}: {r}")).clone();
    let of = |name: &str| {
        let f = font(name);
        (f["status"].as_str().unwrap().to_owned(), f["copy"].as_str().unwrap().to_owned(), f["uses"].clone())
    };
    let expected = |status: &str, copy: &str, used: &str| (status.to_owned(), copy.to_owned(), json!([used]));
    assert_eq!(of(&family("Overset")), expected("ok", "copied", "overset"));
    assert_eq!(of(&family("Aside")), expected("ok", "copied", "pasteboard"));
    assert_eq!(of(&family("Restricted")), expected("protected", "restricted", "text"));
    assert_eq!(of(&family("Bitmap")), expected("protected", "bitmapOnly", "text"));
    assert_eq!(of("No Such Family 7"), expected("missing", "missing", "text"));
    let link = |name: &str| r["links"].as_array().unwrap().iter().find(|l| l["name"] == *name).unwrap_or_else(|| panic!("{name}: {r}")).clone();
    let photo = link("photo.png");
    assert_eq!((&photo["colorSpace"], &photo["rgbInPrint"], &photo["problem"]), (&json!("rgb"), &json!(true), &json!(true)));
    assert_eq!(link("gone.svg")["problem"], true);
    assert!(!s.active().unwrap().is_dirty(), "looking changes nothing");

    // The command says the same of what it does.
    let out = dir.path().join("Out");
    let packed = run(&mut s, "file.package", json!({"dir": out, "copyFonts": false, "idml": false}));
    assert!(!out.join("Document Fonts").exists());
    assert!(packed["report"].as_str().unwrap().contains(&format!("{} Regular — not copied: Copy Fonts is off", family("Aside"))), "{packed}");
    let all_off = run(&mut s, "package.inventory", json!({"copyFonts": false}));
    assert!(all_off["fonts"].as_array().unwrap().iter().all(|f| f["copy"] != "copied"));
}
