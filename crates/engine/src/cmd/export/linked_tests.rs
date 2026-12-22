//! Export, preflight, package and alpha wrap with linked images: synthetic files in a temp dir.
#![cfg(not(target_arch = "wasm32"))]

use std::path::{Path, PathBuf};
use std::sync::Arc;

use designcraft_doc::{AssetData, AssetId, LinkedSource, Proxy, Storage};
use serde_json::{Value, json};

use crate::Session;
use crate::asset_io::{content_hash, fingerprint_from};

struct Dir(PathBuf);

impl Dir {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("dc-linked-output-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Dir(dir)
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A `w` × `h` PNG; transparent in its left half when `cut`.
fn png(w: usize, h: usize, cut: bool) -> Vec<u8> {
    let mut pixels = Vec::new();
    for _ in 0..h {
        for x in 0..w {
            pixels.extend([200, 40, 40, if cut && x < w / 2 { 0 } else { 255 }]);
        }
    }
    designcraft_render::Rendered { width: w as u32, height: h as u32, pixels }.to_png()
}

/// A session with `bytes` placed, then made a linked asset to `file` (holding `bytes`) with a
/// proxy of them → the asset.
fn linked_session(file: &Path, bytes: &[u8]) -> (Session, AssetId) {
    linked_in(&json!({}), file, bytes)
}

/// [`linked_session`] in a document made with `file.new`'s params `new`.
fn linked_in(new: &Value, file: &Path, bytes: &[u8]) -> (Session, AssetId) {
    std::fs::write(file, bytes).unwrap();
    let mut s = Session::new();
    s.execute("file.new", new).unwrap();
    s.execute("file.place", &json!({"base64": crate::cmd::base64_encode(bytes), "name": "art.png", "x": 10, "y": 10, "width": 100})).unwrap();
    let id = *s.doc().unwrap().doc.assets.keys().next().unwrap();
    let proxy = designcraft_render::proxy::make_proxy(bytes, 0).unwrap();
    let st = s.doc_mut().unwrap();
    let a = Arc::make_mut(Arc::make_mut(&mut st.doc).assets.get_mut(&id).unwrap());
    a.link = Some(file.to_string_lossy().into_owned());
    a.link_fingerprint = Some(fingerprint_from(&std::fs::metadata(file).unwrap()));
    a.link_hash = Some(content_hash(bytes));
    a.storage = Storage::Linked;
    a.data = AssetData::linked(LinkedSource::of(a, None).unwrap());
    a.proxy = Some(Proxy { mime: proxy.mime.into(), pixels: proxy.pixels, data: AssetData::embedded(proxy.data) });
    (s, id)
}

fn warnings(r: &Value) -> String {
    r["warnings"].to_string()
}

fn pdf_text(r: &Value) -> String {
    String::from_utf8_lossy(&crate::cmd::base64_decode(r["base64"].as_str().unwrap())).into_owned()
}

#[test]
fn a_missing_link_is_a_preflight_error_and_exports_its_proxy() {
    let dir = Dir::new("missing");
    let file = dir.0.join("art.png");
    let (mut s, _) = linked_session(&file, &png(40, 20, false));
    std::fs::remove_file(&file).unwrap();
    let issues = s.execute("preflight.run", &json!({})).unwrap();
    assert!(issues.to_string().contains("missingLink"), "{issues}");
    let r = s.execute("file.exportPdf", &json!({})).unwrap();
    assert!(warnings(&r).contains("art.png") && warnings(&r).contains("preview"), "{}", warnings(&r));
    assert!(pdf_text(&r).contains("/Subtype /Image") || pdf_text(&r).contains("/Subtype/Image"), "the proxy is in the PDF");
}

/// The first item of the first page.
fn placed(s: &Session) -> designcraft_doc::Item {
    (*s.doc().unwrap().doc.spreads[0].items[0]).clone()
}

/// `item` at the end of spread `spread`, or of the first parent.
fn put(s: &mut Session, item: &designcraft_doc::Item, spread: Option<usize>) {
    s.edit(|d, _| {
        let mut item = item.clone();
        item.id = designcraft_doc::ItemId(d.alloc());
        let to = match spread {
            Some(i) => &mut d.spreads[i],
            None => &mut d.parents[0],
        };
        Arc::make_mut(to).items.push(Arc::new(item));
        Ok(())
    })
    .unwrap();
}

fn places(r: &Value) -> Vec<(&str, &str)> {
    r["missingLinks"].as_array().unwrap().iter().map(|m| (m["page"].as_str().unwrap(), m["used"].as_str().unwrap())).collect()
}

/// #2992: each page a missing image is on is named, with what stands in for it; the pages left
/// out aren't.
#[test]
fn a_missing_image_is_a_warning_for_every_page_it_is_on() {
    let dir = Dir::new("pages");
    let file = dir.0.join("art.png");
    let (mut s, id) = linked_in(&json!({"pages": 4, "facingPages": false}), &file, &png(200, 100, false));
    let art = placed(&s);
    let mut half = art.clone();
    half.xf = designcraft_geom::Affine::scale(0.5) * half.xf;
    // Page 2 has it twice, page 3 at half the size.
    put(&mut s, &art, Some(1));
    put(&mut s, &half, Some(1));
    put(&mut s, &half, Some(2));
    put(&mut s, &art, Some(3));
    let shown = |r: &Value| r["warnings"].as_array().unwrap().iter().filter(|w| w.as_str().unwrap().contains("art.png")).count();
    let r = s.execute("file.exportPdf", &json!({})).unwrap();
    assert_eq!((places(&r), shown(&r)), (vec![], 0), "the file is there");

    std::fs::remove_file(&file).unwrap();
    let r = s.execute("file.exportPdf", &json!({"pages": "1-3"})).unwrap();
    assert_eq!(places(&r), [("1", "preview"), ("2", "preview"), ("3", "preview")]);
    assert_eq!(shown(&r), 3, "one warning a page: {}", warnings(&r));
    let ppi = |i: usize| r["missingLinks"][i]["ppi"].as_f64().unwrap();
    assert!(ppi(0) == ppi(1) && (ppi(2) - 2.0 * ppi(0)).abs() <= 1.0, "the resolution is that of the largest placement: {r}");
    let separate = s.execute("file.exportPdf", &json!({"pages": "1-3", "separateFiles": true, "dryRun": true})).unwrap();
    assert_eq!(separate["missingLinks"], r["missingLinks"]);

    // Flattening makes a picture of the area, so the PDF writer never meets the image.
    let see_through = placed(&s).id.0;
    s.execute("object.opacity", &json!({"ids": [see_through], "opacity": 0.5})).unwrap();
    let r = s.execute("file.exportPdf", &json!({"pages": "1", "flatten": "low"})).unwrap();
    assert_eq!((places(&r), shown(&r)), (vec![("1", "preview")], 1), "{}", warnings(&r));

    // Without a preview nothing is drawn.
    s.edit(|d, _| {
        Arc::make_mut(d.assets.get_mut(&id).unwrap()).proxy = None;
        Ok(())
    })
    .unwrap();
    let r = s.execute("file.exportPdf", &json!({"pages": "2"})).unwrap();
    assert_eq!((places(&r), shown(&r)), (vec![("2", "skipped")], 1), "{}", warnings(&r));
    assert!(warnings(&r).contains("on page 2") && warnings(&r).contains("skipped"), "{}", warnings(&r));
}

/// Page 3's image starts at the spine: page 2 shows nothing of it.
#[test]
fn a_missing_image_beside_a_page_is_not_on_it() {
    let dir = Dir::new("beside");
    let file = dir.0.join("art.png");
    let (mut s, _) = linked_in(&json!({"pages": 3, "facingPages": true}), &file, &png(40, 20, false));
    let mut art = placed(&s);
    s.edit(|d, _| {
        Arc::make_mut(&mut d.spreads[0]).items = Default::default();
        Ok(())
    })
    .unwrap();
    let right = s.doc().unwrap().doc.spreads[1].pages[1].x;
    art.xf = designcraft_geom::Affine::translate((right - art.bounds().x0, 0.0)) * art.xf;
    put(&mut s, &art, Some(1));
    std::fs::remove_file(&file).unwrap();
    let r = s.execute("file.exportPdf", &json!({"pages": "2"})).unwrap();
    assert_eq!(places(&r), [], "{r}");
    assert_eq!(s.execute("file.exportCheck", &json!({"pages": "2"})).unwrap()["ready"], true);
    let r = s.execute("file.exportPdf", &json!({"pages": "2-3", "separateFiles": true, "dryRun": true})).unwrap();
    assert_eq!(places(&r), [("3", "preview")], "{r}");
}

/// Both pages show some of it, in one file or two.
#[test]
fn a_missing_image_over_the_spine_is_on_both_pages() {
    let dir = Dir::new("spine");
    let file = dir.0.join("art.png");
    let (mut s, _) = linked_in(&json!({"pages": 3, "facingPages": true}), &file, &png(40, 20, false));
    let mut art = placed(&s);
    s.edit(|d, _| {
        Arc::make_mut(&mut d.spreads[0]).items = Default::default();
        Ok(())
    })
    .unwrap();
    let right = s.doc().unwrap().doc.spreads[1].pages[1].x;
    art.xf = designcraft_geom::Affine::translate((right - 30.0 - art.bounds().x0, 0.0)) * art.xf;
    put(&mut s, &art, Some(1));
    std::fs::remove_file(&file).unwrap();
    for separate in [false, true] {
        let r = s.execute("file.exportPdf", &json!({"pages": "2-3", "separateFiles": separate, "dryRun": true})).unwrap();
        assert_eq!(places(&r), [("2", "preview"), ("3", "preview")], "separate {separate}: {r}");
    }
}

/// Whichever pages its PDF has.
#[test]
fn a_package_names_every_missing_file_whatever_its_pdf_shows() {
    let dir = Dir::new("package-range");
    let file = dir.0.join("art.png");
    let (mut s, _) = linked_in(&json!({"pages": 2, "facingPages": false}), &file, &png(40, 20, false));
    std::fs::remove_file(&file).unwrap();
    let out = dir.0.join("out").to_string_lossy().into_owned();
    let r = s.execute("file.package", &json!({"dir": out, "idml": false, "pdf": {"pages": "2"}})).unwrap();
    assert!(r["missingLinks"].as_array().unwrap().iter().any(|m| m["name"] == "art.png"), "{r}");
    assert!(warnings(&r).contains("art.png"), "{r}");
}

#[cfg(unix)]
#[test]
fn the_check_and_the_export_agree_on_a_file_that_cannot_be_read() {
    use std::os::unix::fs::PermissionsExt;
    let dir = Dir::new("unreadable");
    let file = dir.0.join("art.png");
    let (mut s, _) = linked_session(&file, &png(40, 20, false));
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o000)).unwrap();
    if std::fs::read(&file).is_ok() {
        return;
    } // root
    let missing = !places(&s.execute("file.exportPdf", &json!({})).unwrap()).is_empty();
    assert_eq!(s.execute("file.exportCheck", &json!({})).unwrap()["ready"], !missing);
}

/// An image that is hidden, set not to print or off the page isn't in the file.
#[test]
fn a_missing_image_the_export_leaves_out_is_no_warning() {
    let dir = Dir::new("left-out");
    let file = dir.0.join("art.png");
    let (mut s, _) = linked_session(&file, &png(40, 20, false));
    std::fs::remove_file(&file).unwrap();
    let art = placed(&s);
    let export = |s: &mut Session, p: Value| {
        let r = s.execute("file.exportPdf", &p).unwrap();
        (places(&r).len(), warnings(&r).contains("art.png"))
    };
    let set = |s: &mut Session, f: &dyn Fn(&mut designcraft_doc::Item)| {
        s.edit(|d, _| {
            let mut item = art.clone();
            f(&mut item);
            Arc::make_mut(&mut d.spreads[0]).items = vec![Arc::new(item)].into();
            Ok(())
        })
        .unwrap();
    };
    set(&mut s, &|it| it.hidden = true);
    assert_eq!(export(&mut s, json!({})), (0, false));
    set(&mut s, &|it| it.xf = designcraft_geom::Affine::translate((-2000.0, 0.0)) * it.xf);
    assert_eq!(export(&mut s, json!({})), (0, false));
    set(&mut s, &|it| it.nonprinting = true);
    assert_eq!(export(&mut s, json!({})), (0, false));
    assert_eq!(export(&mut s, json!({"includeNonPrinting": true})), (1, true), "asked for, so drawn");
}

/// An image pages show through their parent is one entry, however many pages show it, and an image
/// in a table cell counts as any other.
#[test]
fn missing_images_on_parents_and_in_table_cells_are_named() {
    let dir = Dir::new("parent");
    let file = dir.0.join("art.png");
    let (mut s, _) = linked_in(&json!({"pages": 3, "facingPages": false}), &file, &png(40, 20, false));
    std::fs::remove_file(&file).unwrap();
    let art = placed(&s);
    let graphic = art.graphic().unwrap().clone();
    put(&mut s, &art, None);
    s.edit(|d, _| {
        Arc::make_mut(&mut d.spreads[0]).items = Default::default();
        Ok(())
    })
    .unwrap();
    let r = s.execute("file.exportPdf", &json!({})).unwrap();
    let parent = format!("parent {}", s.doc().unwrap().doc.parents[0].parent.as_ref().unwrap().label());
    assert_eq!(places(&r), [(parent.as_str(), "preview")], "{r}");

    s.edit(|d, _| {
        Arc::make_mut(&mut d.parents[0]).items = Default::default();
        Ok(())
    })
    .unwrap();
    let frame = s.execute("frame.create", &json!({"rect": [40, 40, 400, 400], "content": "text", "text": " "})).unwrap();
    s.execute("text.select", &json!({"story": frame["story"], "anchor": 0, "focus": 0})).unwrap();
    s.execute("table.insert", &json!({"rows": 1, "cols": 1})).unwrap();
    let story = designcraft_doc::StoryId(frame["story"].as_u64().unwrap());
    s.edit(|d, _| {
        let table = d.story_mut(story).unwrap().tables.values_mut().next().unwrap();
        Arc::make_mut(table).cells[0].graphic = Some(graphic.clone());
        Ok(())
    })
    .unwrap();
    let r = s.execute("file.exportPdf", &json!({})).unwrap();
    assert_eq!(places(&r), [("1", "preview")], "{r}");
}

/// A book and a package say it too: the book with the document it is in, the package also when it
/// makes no PDF.
#[test]
fn books_and_packages_name_missing_images() {
    let dir = Dir::new("collected");
    let file = dir.0.join("art.png");
    let (mut s, _) = linked_session(&file, &png(40, 20, false));
    let chapter = dir.0.join("chapter.designcraft").to_string_lossy().into_owned();
    s.execute("file.saveAs", &json!({"path": chapter})).unwrap();
    std::fs::remove_file(&file).unwrap();
    for (name, pdf, used) in [("with", json!(true), "preview"), ("without", json!(false), "none")] {
        let r = s.execute("file.package", &json!({"dir": dir.0.join(name).to_string_lossy(), "pdf": pdf, "idml": false})).unwrap();
        assert_eq!(places(&r), [("1", used)], "{r}");
        assert_eq!(warnings(&r).matches("art.png` on page 1").count(), 1, "{}", warnings(&r));
    }
    s.execute("file.close", &json!({})).unwrap();
    s.execute("book.new", &json!({"path": dir.0.join("book.dcbook").to_string_lossy()})).unwrap();
    s.execute("book.add", &json!({"path": chapter})).unwrap();
    let r = s.execute("book.exportPdf", &json!({})).unwrap();
    assert_eq!(places(&r), [("1", "preview")]);
    let document = r["missingLinks"][0]["document"].as_str().unwrap();
    assert!(document.ends_with("chapter.designcraft"));
    assert!(r["warnings"].as_array().unwrap().iter().any(|w| w.as_str().unwrap().starts_with(&format!("{document}: image `art.png`"))), "{r}");
}

#[test]
fn a_modified_link_is_a_preflight_warning_and_exports_the_file_on_disk() {
    let dir = Dir::new("modified");
    let file = dir.0.join("art.png");
    let (mut s, _) = linked_session(&file, &png(40, 20, false));
    std::fs::write(&file, png(77, 33, false)).unwrap();
    let issues = s.execute("preflight.run", &json!({})).unwrap();
    assert!(issues.to_string().contains("modifiedLink"), "{issues}");
    let r = s.execute("file.exportPdf", &json!({})).unwrap();
    assert!(warnings(&r).contains("file on disk"), "{}", warnings(&r));
    assert!(places(&r).is_empty(), "it isn't missing");
    let text = pdf_text(&r);
    assert!(text.contains("/Width 77") || text.contains("/Width%2077") || text.contains("/Width\n77"), "the new file's pixels are in the PDF");
}

#[test]
fn a_package_copies_a_linked_file_from_disk_and_links_to_the_copy() {
    let dir = Dir::new("package");
    let file = dir.0.join("art.png");
    let bytes = png(40, 20, false);
    let (mut s, id) = linked_session(&file, &bytes);
    let out = dir.0.join("out");
    s.execute("file.package", &json!({"dir": out.to_string_lossy(), "pdf": false, "idml": false})).unwrap();
    let copy = out.join("Links/art.png");
    assert_eq!(std::fs::read(&copy).unwrap(), bytes);
    let doc = std::fs::read_dir(&out)
        .unwrap()
        .filter_map(Result::ok)
        .map(|e| e.path())
        .find(|p| p.extension().is_some_and(|e| e == "designcraft"))
        .unwrap();
    std::fs::remove_file(&file).unwrap();
    let mut t = Session::new();
    t.execute("file.open", &json!({"path": doc.to_string_lossy()})).unwrap();
    let a = &t.doc().unwrap().doc.assets[&id];
    assert_eq!((a.storage, a.link_relative.as_deref()), (Storage::Linked, Some("Links/art.png")));
    assert_eq!(a.data.load().unwrap().as_slice(), bytes.as_slice());
}

#[test]
fn opening_a_document_with_a_linked_alpha_wrap_image_reads_no_original() {
    let dir = Dir::new("alpha");
    let file = dir.0.join("art.png");
    let (mut s, _) = linked_session(&file, &png(64, 64, true));
    let image = s.doc().unwrap().doc.spreads[0].items[0].id.0;
    s.execute("object.textWrap", &json!({"ids": [image], "mode": "contour", "contour": "alphaChannel"})).unwrap();
    let path = dir.0.join("doc.designcraft");
    s.execute("file.save", &json!({"path": path.to_string_lossy()})).unwrap();
    let mut t = Session::new();
    t.execute("file.open", &json!({"path": path.to_string_lossy()})).unwrap();
    let d = &t.doc().unwrap().doc;
    let a = d.assets.values().next().unwrap();
    assert!(a.data.is_linked() && a.data.resident().is_none(), "no original was read");
    let o = d.alpha_outlines.first().expect("the outline is traced from the proxy");
    assert_eq!((o.width, o.height), (64, 64), "scaled to the original's size");
}

#[test]
fn epub_and_html_carry_a_linked_graphic_and_a_modified_one_from_disk() {
    let dir = Dir::new("epub");
    let file = dir.0.join("art.png");
    let (mut s, _) = linked_session(&file, &png(40, 20, false));
    let html = s.execute("file.exportHtml", &json!({})).unwrap();
    assert!(html["text"].as_str().unwrap().contains("<img"), "the linked graphic is in the HTML");
    let r = s.execute("file.exportEpub", &json!({})).unwrap();
    let z = zip::ZipArchive::new(std::io::Cursor::new(crate::cmd::base64_decode(r["base64"].as_str().unwrap()))).unwrap();
    let names: Vec<String> = z.file_names().map(|n| n.unwrap().into_owned()).collect();
    let image = names.iter().find(|n| n.starts_with("OEBPS/images/")).unwrap_or_else(|| panic!("no image in {names:?}")).clone();
    // A modified link exports the file on disk, with a warning.
    std::fs::write(&file, png(77, 33, false)).unwrap();
    let r = s.execute("file.exportEpub", &json!({})).unwrap();
    assert!(warnings(&r).contains("file on disk"), "{}", warnings(&r));
    let mut z = zip::ZipArchive::new(std::io::Cursor::new(crate::cmd::base64_decode(r["base64"].as_str().unwrap()))).unwrap();
    let mut bytes = Vec::new();
    std::io::Read::read_to_end(&mut z.by_name(&image).unwrap(), &mut bytes).unwrap();
    assert_eq!(bytes, std::fs::read(&file).unwrap());
}

#[test]
fn a_package_copies_a_modified_link_from_disk_with_a_warning() {
    let dir = Dir::new("package-modified");
    let file = dir.0.join("art.png");
    let (mut s, _) = linked_session(&file, &png(40, 20, false));
    let changed = png(77, 33, false);
    std::fs::write(&file, &changed).unwrap();
    let out = dir.0.join("out");
    let r = s.execute("file.package", &json!({"dir": out.to_string_lossy(), "pdf": false, "idml": false})).unwrap();
    assert_eq!(std::fs::read(out.join("Links/art.png")).unwrap(), changed);
    assert!(r.to_string().contains("file on disk"), "{r}");
}

#[test]
fn html_and_epub_export_linked_inline_anchored_image_and_report_changes_or_missing() {
    use std::io::Read;

    let dir = Dir::new("anchored-svg");
    let svg_path = dir.0.join("dot.svg");
    let svg = br#"<svg xmlns="http://www.w3.org/2000/svg" width="12" height="12"><circle cx="6" cy="6" r="5"/></svg>"#;
    std::fs::write(&svg_path, svg).unwrap();

    let mut s = Session::new();
    s.execute("file.new", &json!({})).unwrap();
    let text_frame = s.execute("frame.create", &json!({"rect": [72, 72, 400, 200], "content": "text", "text": " Text"})).unwrap();
    let story = text_frame["story"].as_u64().unwrap();
    let graphic_frame = s.execute("frame.create", &json!({"rect": [500, 72, 512, 84], "content": "graphic"})).unwrap()["id"].as_u64().unwrap();
    let placed = s.execute("file.place", &json!({"path": svg_path.to_string_lossy(), "frame": graphic_frame})).unwrap();
    let aid = AssetId(placed["asset"].as_u64().unwrap());
    s.execute("anchored.insert", &json!({"ids": [graphic_frame], "story": story, "pos": 0, "position": "inline"})).unwrap();
    assert!(s.doc().unwrap().doc.assets[&aid].data.is_linked());

    // Linked inline anchored SVG exports cleanly in HTML and EPUB without mutating the document.
    let before = s.doc().unwrap().doc.clone();
    let html = s.execute("file.exportHtml", &json!({})).unwrap();
    assert!(html["warnings"].as_array().unwrap().is_empty(), "{}", warnings(&html));
    let body = html["text"].as_str().unwrap();
    let encoded = body.split("data:image/svg+xml;base64,").nth(1).expect("inline SVG data URI").split('"').next().unwrap();
    assert_eq!(crate::cmd::base64_decode(encoded), svg);
    assert!(Arc::ptr_eq(&before, &s.doc().unwrap().doc));

    let epub = s.execute("file.exportEpub", &json!({})).unwrap();
    let mut z = zip::ZipArchive::new(std::io::Cursor::new(crate::cmd::base64_decode(epub["base64"].as_str().unwrap()))).unwrap();
    let mut xhtml = String::new();
    z.by_name("OEBPS/content.xhtml").unwrap().read_to_string(&mut xhtml).unwrap();
    assert!(xhtml.contains("<img"), "anchored linked image in EPUB: {xhtml}");
    let mut packaged = Vec::new();
    z.by_name(&format!("OEBPS/images/dot-{}.svg", aid.0)).unwrap().read_to_end(&mut packaged).unwrap();
    assert_eq!(packaged, svg);

    // Wait for link hash & proxy, then modify the file on disk: HTML exports the new file with a warning.
    crate::cmd::native_links::wait(&mut s);
    let updated = br#"<svg xmlns="http://www.w3.org/2000/svg" width="12" height="12"><rect width="12" height="12"/></svg>"#;
    std::fs::write(&svg_path, updated).unwrap();
    let html = s.execute("file.exportHtml", &json!({})).unwrap();
    assert!(warnings(&html).contains("file on disk"), "{}", warnings(&html));
    let encoded = html["text"].as_str().unwrap().split("data:image/svg+xml;base64,").nth(1).expect("updated SVG data URI").split('"').next().unwrap();
    assert_eq!(crate::cmd::base64_decode(encoded), updated);

    // Delete the linked file while a proxy exists: exports the proxy with the proxy's MIME type and warns.
    let proxy_mime = s.doc().unwrap().doc.assets[&aid].proxy.as_ref().expect("proxy built").mime.clone();
    assert_ne!(proxy_mime, "image/svg+xml");
    std::fs::remove_file(&svg_path).unwrap();
    let html = s.execute("file.exportHtml", &json!({})).unwrap();
    assert!(warnings(&html).contains("preview"), "{}", warnings(&html));
    let body = html["text"].as_str().unwrap();
    assert!(body.contains(&format!("data:{proxy_mime};base64,")), "proxy MIME used: {body}");
    assert!(!body.contains("data:image/svg+xml;base64,"));

    // Without a proxy, the missing linked graphic is omitted with an explicit warning.
    s.edit(|d, _| {
        Arc::make_mut(d.assets.get_mut(&aid).unwrap()).proxy = None;
        Ok(())
    })
    .unwrap();
    let html = s.execute("file.exportHtml", &json!({})).unwrap();
    assert!(!html["text"].as_str().unwrap().contains("<img"));
    assert!(warnings(&html).contains("unavailable"), "{}", warnings(&html));

    // When the anchor's run is hidden by a condition, the missing link must not warn.
    s.execute("condition.new", &json!({"name": "Hide", "visible": false})).unwrap();
    s.execute("text.select", &json!({"story": story, "anchor": 0, "focus": designcraft_doc::OBJECT_MARK.len_utf8()})).unwrap();
    s.execute("condition.apply", &json!({"name": "Hide"})).unwrap();
    let html = s.execute("file.exportHtml", &json!({})).unwrap();
    assert!(!html["text"].as_str().unwrap().contains("<img"));
    assert!(html["warnings"].as_array().unwrap().is_empty(), "hidden anchored graphic must not warn: {}", warnings(&html));
}
