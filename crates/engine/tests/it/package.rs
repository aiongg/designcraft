//! What File › Package does to files that are there already, and what it says of the documents.

use std::path::{Path, PathBuf};

use designcraft_engine::Session;
use designcraft_fonts::testing::font_with;
use serde_json::{Value, json};

const SVG: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" width="9" height="9"><rect width="9" height="9"/></svg>"##;

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

/// A picture of `side` by `side` pixels that doesn't compress: 8 is kept in the document when it is
/// placed, 200 is not.
fn png(side: u32, seed: u32) -> Vec<u8> {
    let mut x = seed | 1;
    let mut next = || {
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        x as u8
    };
    let pixels = (0..side * side).flat_map(|_| [next(), next(), next(), 255]).collect();
    designcraft_render::Rendered { width: side, height: side, pixels }.to_png()
}

/// Writes `bytes` to `name` in `folder`.
fn file(folder: &Path, name: &str, bytes: impl AsRef<[u8]>) -> PathBuf {
    let path = folder.join(name);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, bytes).unwrap();
    path
}

fn place(s: &mut Session, path: &Path) -> Value {
    run(s, "file.place", json!({"path": path, "x": 5, "y": 5}))
}

/// A document at `path` that links `link`, closed again.
fn closed_document(s: &mut Session, path: &Path, link: &Path) {
    run(s, "file.new", json!({}));
    place(s, link);
    run(s, "file.saveAs", json!({"path": path}));
    run(s, "file.close", json!({}));
}

/// Puts a file into the folder (its first path) that the session comes to use; the second path is a folder beside it.
type InUse = fn(&mut Session, &Path, &Path) -> PathBuf;

/// A folder is not replaced while it holds a file that an open document, the open book or one of its documents is or
/// follows, however its bytes are kept. One row for each kind of file.
#[test]
fn a_folder_that_holds_a_file_in_use_is_not_replaced() {
    let mut rows: Vec<(&str, InUse)> = vec![
        ("the document", |s, job, _| {
            let path = job.join("Annual.designcraft");
            run(s, "file.saveAs", json!({"path": path}));
            path
        }),
        ("a linked graphic", |s, job, _| {
            let path = file(job, "art.svg", SVG);
            place(s, &path);
            path
        }),
        ("a large linked image", |s, job, _| {
            let path = file(job, "photo.png", png(200, 3));
            place(s, &path);
            path
        }),
        ("a small image, which is kept in the document", |s, job, _| {
            let path = file(job, "logo.png", png(8, 7));
            place(s, &path);
            assert_eq!(run(s, "links.list", json!({}))[0]["autoEmbedded"], true, "the premise");
            path
        }),
        ("linked text", |s, job, _| {
            let path = file(job, "article.txt", "The only copy");
            run(s, "file.place", json!({"path": path, "rect": [72, 72, 300, 200], "link": true}));
            path
        }),
        ("the data source", |s, job, _| {
            let path = file(job, "people.csv", "name\nAda\n");
            run(s, "data.source.select", json!({"path": path}));
            path
        }),
        ("an image a record names", |s, job, beside| {
            let path = file(job, "ada.png", png(8, 11));
            let data = file(beside, "people.csv", format!("name,@photo\nAda,{}\n", path.display()));
            run(s, "data.source.select", json!({"path": data}));
            path
        }),
        ("a font of the document", |s, job, beside| {
            let family = "DocFont Package In Use";
            let path = file(job, "own.ttf", font_with(family, &['F']).unwrap());
            #[cfg(unix)]
            std::os::unix::fs::symlink(job, beside.join("Document Fonts")).unwrap();
            // The fonts folder itself, where there are no links.
            #[cfg(not(unix))]
            let path = {
                let _ = beside;
                file(job, "Document Fonts/own.ttf", std::fs::read(path).unwrap())
            };
            let home = if cfg!(unix) { beside } else { job };
            run(s, "file.saveAs", json!({"path": home.join("Fonts.designcraft")}));
            run(s, "file.close", json!({}));
            run(s, "file.open", json!({"path": home.join("Fonts.designcraft")}));
            path
        }),
        ("a link of another open document", |s, job, _| {
            let path = file(job, "art.svg", SVG);
            place(s, &path);
            run(s, "file.new", json!({"title": "Other"}));
            path
        }),
        ("a link the saved document still has", |s, job, beside| {
            let path = file(job, "art.svg", SVG);
            place(s, &path);
            run(s, "file.saveAs", json!({"path": beside.join("Saved.designcraft")}));
            let elsewhere = file(beside, "other.svg", SVG.replace('9', "8"));
            let asset = run(s, "links.list", json!({}))[0]["asset"].clone();
            run(s, "links.relink", json!({"asset": asset, "path": elsewhere}));
            path
        }),
        ("the open book", |s, job, _| {
            let path = job.join("Guide.dcbook");
            run(s, "book.new", json!({"path": path}));
            path
        }),
        ("a closed document of the book", |s, job, beside| {
            let (path, art) = (job.join("One.designcraft"), file(beside, "art.svg", SVG));
            closed_document(s, &path, &art);
            run(s, "book.new", json!({"path": beside.join("Guide.dcbook")}));
            run(s, "book.add", json!({"paths": [path]}));
            path
        }),
        ("a link of a closed document of the book", |s, job, beside| {
            let (document, path) = (beside.join("One.designcraft"), file(job, "art.svg", SVG));
            closed_document(s, &document, &path);
            run(s, "book.new", json!({"path": beside.join("Guide.dcbook")}));
            run(s, "book.add", json!({"paths": [document]}));
            path
        }),
    ];
    #[cfg(unix)]
    rows.push(("a link in the folder on the way to the file", |s, job, beside| {
        let art = file(beside, "art.svg", SVG);
        let path = job.join("alias.svg");
        std::os::unix::fs::symlink(art, &path).unwrap();
        place(s, &path);
        path
    }));
    for (what, put) in rows {
        let dir = tempfile::tempdir().unwrap();
        let (job, beside) = (dir.path().join("Job"), dir.path().join("beside"));
        let note = file(&job, "note.txt", "keep");
        std::fs::create_dir(&beside).unwrap();
        let mut s = Session::new();
        run(&mut s, "file.new", json!({"title": "Annual"}));
        let used = put(&mut s, &job, &beside);
        if s.active().is_none() {
            run(&mut s, "file.new", json!({"title": "Annual"}));
        }
        let r = s.execute("file.package", &json!({"dir": dir.path(), "folderName": "Job", "overwrite": true}));
        assert!(std::fs::symlink_metadata(&used).is_ok() && note.is_file(), "{what}: it is deleted: {r:?}");
        let why = r.expect_err(what).to_string();
        assert!(why.contains("in use"), "{what}: {why}");
    }
}

/// A file nothing follows does not keep a folder: here one whose image was embedded since.
#[test]
fn a_folder_of_files_nothing_follows_is_replaced() {
    let dir = tempfile::tempdir().unwrap();
    let job = dir.path().join("Job");
    let photo = file(&job, "photo.png", png(200, 5));
    let mut s = Session::new();
    run(&mut s, "file.new", json!({"title": "Annual"}));
    let placed = place(&mut s, &photo);
    run(&mut s, "links.embed", json!({"asset": placed["asset"]}));
    run(&mut s, "file.package", json!({"dir": dir.path(), "folderName": "Job", "overwrite": true}));
    assert!(!photo.exists() && job.join("Annual.designcraft").is_file());
}

/// Copy Link(s) To replaces a file of the same name and keeps its mode, but never writes through a link that has the name.
#[cfg(unix)]
#[test]
fn copy_links_to_keeps_the_mode_of_a_file_and_never_writes_through_a_link() {
    use std::os::unix::fs::PermissionsExt as _;
    let dir = tempfile::tempdir().unwrap();
    let art = file(dir.path(), "art.svg", SVG);
    let mut s = Session::new();
    run(&mut s, "file.new", json!({}));
    place(&mut s, &art);

    let old = file(dir.path(), "Files/art.svg", "old");
    std::fs::set_permissions(&old, std::fs::Permissions::from_mode(0o640)).unwrap();
    let kept = file(dir.path(), "kept.svg", "kept");
    let link = dir.path().join("Redirected/art.svg");
    std::fs::create_dir(link.parent().unwrap()).unwrap();
    std::os::unix::fs::symlink(&kept, &link).unwrap();
    assert!(s.execute("links.copyTo", &json!({"dir": link.parent()})).is_err());
    assert_eq!(std::fs::read(&kept).unwrap(), b"kept");
    assert_eq!(std::fs::read_link(&link).unwrap(), kept);

    run(&mut s, "links.copyTo", json!({"dir": old.parent()}));
    assert_eq!(std::fs::read(&old).unwrap(), SVG.as_bytes());
    assert_eq!(std::fs::metadata(&old).unwrap().permissions().mode() & 0o777, 0o640);
}

/// A PDF of one page with `content`, which has the font F1.
fn pdf(content: &str) -> Vec<u8> {
    let objects = [
        "<</Type/Catalog/Pages 2 0 R>>".to_owned(),
        "<</Type/Pages/Kids[3 0 R]/Count 1>>".to_owned(),
        "<</Type/Page/Parent 2 0 R/MediaBox[0 0 100 100]/Resources<</Font<</F1 5 0 R>>>>/Contents 4 0 R>>".to_owned(),
        format!("<</Length {}>>\nstream\n{content}\nendstream", content.len()),
        "<</Type/Font/Subtype/Type1/BaseFont/NoSuchFontAnywhere>>".to_owned(),
    ];
    let (mut out, mut table) = (String::from("%PDF-1.6\n"), String::from("0000000000 65535 f\r\n"));
    for (n, object) in objects.iter().enumerate() {
        table += &format!("{:010} 00000 n\r\n", out.len());
        out += &format!("{} 0 obj\n{object}\nendobj\n", n + 1);
    }
    let (at, size) = (out.len(), objects.len() + 1);
    out += &format!("xref\n0 {size}\n{table}trailer\n<</Size {size}/Root 1 0 R>>\nstartxref\n{at}\n%%EOF\n");
    out.into_bytes()
}

/// The fonts a placed PDF does not embed are listed, and one that is too long to be looked through is not passed off as
/// a PDF without such fonts.
#[test]
fn a_placed_pdf_that_was_not_looked_through_says_so() {
    let dir = tempfile::tempdir().unwrap();
    let text = "BT /F1 12 Tf (x) Tj ET";
    let short = file(dir.path(), "short.pdf", pdf(text));
    let long = file(dir.path(), "long.pdf", pdf(&format!("{}{text}", "q Q\n".repeat(120_000))));
    for (path, whole) in [(short, true), (long, false)] {
        let mut s = Session::new();
        run(&mut s, "file.new", json!({"title": "Annual"}));
        place(&mut s, &path);
        let inventory = run(&mut s, "package.inventory", json!({}));
        let link = &inventory["links"][0];
        assert_eq!((&link["fontsUnsure"], link["problem"] == true), (&json!(!whole), !whole), "{link}");
        let listed = inventory["fonts"].as_array().unwrap().iter().any(|f| f["family"] == "NoSuchFontAnywhere" && f["status"] == "missing");
        assert_eq!(listed, whole, "{inventory}");
        let out = dir.path().join(if whole { "Short" } else { "Long" });
        let made = run(&mut s, "file.package", json!({"dir": out, "idml": false}));
        for told in [made["report"].to_string(), made["warnings"].to_string()] {
            assert_eq!(told.contains("was not looked at completely"), !whole, "{told}");
        }
    }
}

/// An embedded image that only non-printing content uses stays in the packaged document and in its IDML copy when such
/// content's files are left out, so it does not count as left out.
#[test]
fn an_embedded_image_is_never_left_out() {
    let dir = tempfile::tempdir().unwrap();
    let photo = file(dir.path(), "photo.png", png(200, 99));
    let mut s = Session::new();
    run(&mut s, "file.new", json!({"title": "Hidden"}));
    let placed = place(&mut s, &photo);
    run(&mut s, "links.embed", json!({"asset": placed["asset"]}));
    let st = s.doc_mut().unwrap();
    let id = designcraft_doc::ItemId(placed["id"].as_u64().unwrap());
    std::sync::Arc::make_mut(&mut st.doc).item_mut(id).unwrap().nonprinting = true;
    st.bump_revision();
    let out = dir.path().join("Out");
    let made = run(&mut s, "file.package", json!({"dir": out, "includeHidden": false}));
    assert_eq!(made["leftOut"]["links"], 0, "{made}");
    let idml = std::fs::read(out.join("Hidden.idml")).unwrap();
    let copy = designcraft_idml::import_idml_with(&idml, &|_| None).unwrap();
    assert!(!copy.assets.is_empty() && copy.assets.values().all(|a| !a.data.is_empty()));
}
