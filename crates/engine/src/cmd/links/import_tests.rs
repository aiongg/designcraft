//! Relink, Update and Unlink of graphics with import options and chosen layers.

use std::path::PathBuf;
use std::sync::Arc;

use designcraft_doc::{Asset, AssetId, ImportOptions, Item, ItemId, PdfCrop, SpreadRef, StoryId, UpdateLayers};
use serde_json::{Value, json};

use super::tests::TempDir;
use crate::Session;
use crate::cmd::graphic_layers::tests::{Made, psd};
use crate::cmd::pdflayers::tests::two_layer_pdf;

/// The two-layer PDF (Blue, Red) with the layer Red called `name`, of as many letters.
fn layered(name: &str) -> Vec<u8> {
    assert_eq!(name.len(), 3, "the offsets of the file stay");
    String::from_utf8(two_layer_pdf()).unwrap().replace("(Red)", &format!("({name})")).into_bytes()
}

/// A PDF with a page for each of `pages`: its boxes, and what it draws.
fn pdf(pages: &[(&str, &str)]) -> Vec<u8> {
    let kids: Vec<String> = (0..pages.len()).map(|i| format!("{} 0 R", 3 + 2 * i)).collect();
    let mut objects = vec!["<</Type/Catalog/Pages 2 0 R>>".to_string(), format!("<</Type/Pages/Kids[{}]/Count {}>>", kids.join(" "), pages.len())];
    for (i, (boxes, content)) in pages.iter().enumerate() {
        objects.push(format!("<</Type/Page/Parent 2 0 R{boxes}/Resources<<>>/Contents {} 0 R>>", 4 + 2 * i));
        objects.push(format!("<</Length {}>>\nstream\n{content}\nendstream", content.len()));
    }
    let mut out = "%PDF-1.4\n".to_string();
    let mut table = format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1);
    for (i, object) in objects.iter().enumerate() {
        table.push_str(&format!("{:010} 00000 n \n", out.len()));
        out.push_str(&format!("{} 0 obj\n{object}\nendobj\n", i + 1));
    }
    let xref = out.len();
    out.push_str(&format!("{table}trailer\n<</Size {}/Root 1 0 R>>\nstartxref\n{xref}\n%%EOF\n", objects.len() + 1));
    out.into_bytes()
}

/// A page of 120 by 80 points that is 80 by 50 when trimmed.
const TRIMMED: (&str, &str) = ("/MediaBox[0 0 120 80]/TrimBox[20 20 100 70]", "");

fn png(width: u32, height: u32) -> Vec<u8> {
    designcraft_render::Rendered { width, height, pixels: [30, 90, 180, 255].repeat((width * height) as usize) }.to_png()
}

fn write(dir: &TempDir, name: &str, bytes: &[u8]) -> PathBuf {
    let path = dir.0.join(name);
    std::fs::write(&path, bytes).unwrap();
    path
}

fn session() -> Session {
    let mut s = Session::new();
    s.execute("file.new", &json!({"width": 600, "height": 600, "pages": 1})).unwrap();
    s
}

/// Places the file at `path` with its top left corner at (`x`, 0), linked.
fn place(s: &mut Session, path: &std::path::Path, x: u32, import: Value) -> (ItemId, AssetId) {
    let r = s.execute("file.place", &json!({"path": path.to_string_lossy(), "x": x, "y": 0, "import": import})).unwrap();
    crate::cmd::native_links::wait(s);
    let id = ItemId(r["id"].as_u64().unwrap());
    (id, item(s, id).graphic().unwrap().asset)
}

fn item(s: &Session, id: ItemId) -> &Item {
    s.doc().unwrap().doc.item(id).unwrap()
}

/// The graphic the item `id` shows.
fn shown(s: &Session, id: ItemId) -> &Asset {
    let d = &s.doc().unwrap().doc;
    &d.assets[&d.item(id).unwrap().graphic().unwrap().asset]
}

fn steps(s: &Session) -> usize {
    s.doc().unwrap().history.undo.len()
}

/// Another item on the page that shows the graphic of `id`, as `id` does.
fn copy(s: &mut Session, id: ItemId) -> ItemId {
    s.edit(|d, _| {
        let mut item = d.item(id).unwrap().clone();
        item.id = ItemId(d.alloc());
        let copy = item.id;
        d.insert_item(SpreadRef::Doc(0), item, None)?;
        Ok(copy)
    })
    .unwrap()
}

/// Copies the graphic of the item `id` into the text of a table cell.
fn anchor_in_a_cell(s: &mut Session, id: ItemId) {
    let r = s.execute("frame.create", &json!({"rect": [36, 300, 400, 560], "content": "text", "text": ""})).unwrap();
    let sid = StoryId(r["story"].as_u64().unwrap());
    s.execute("text.select", &json!({"story": sid.0, "anchor": 0, "focus": 0})).unwrap();
    s.execute("table.insert", &json!({"rows": 1, "cols": 1})).unwrap();
    s.edit(|d, _| {
        let mut item = d.item(id).unwrap().clone();
        item.id = ItemId(d.alloc());
        let table = d.story_mut(sid).unwrap().tables.values_mut().next().unwrap();
        let cell = &mut Arc::make_mut(table).cells[0];
        cell.text.insert_object(0, designcraft_doc::AnchoredObject { item, position: Default::default(), caption_id: None });
        Ok(())
    })
    .unwrap();
}

/// Whether each placement of a graphic hides layers of its own choice.
fn hiding(s: &Session) -> Vec<bool> {
    let items = s.doc().unwrap().doc.placed_items();
    items.into_iter().filter(|it| it.graphic().is_some()).map(Item::has_pdf_layer_override).collect()
}

/// A placement goes on hiding a layer when its graphic is relinked to another PDF with that layer. A PDF without it and
/// another kind of file end the choice, whichever way the graphic gets the file and wherever it is placed.
#[test]
fn a_relink_keeps_the_layers_chosen_only_where_the_file_has_them() {
    let dir = TempDir::new("relink-choice");
    let a = write(&dir, "a.pdf", &two_layer_pdf());
    write(&dir, "a.png", &png(20, 10));
    let mut s = session();
    let (first, asset) = place(&mut s, &a, 0, json!({"layers": [{"name": "Red", "visible": false}]}));
    let second = copy(&mut s, first);
    anchor_in_a_cell(&mut s, first);
    assert_eq!(hiding(&s), [true; 3]);

    let same = [two_layer_pdf(), b"\n".to_vec()].concat();
    let files = [("same.pdf", same, true), ("other.pdf", layered("Map"), false), ("flat.png", png(20, 10), false)];
    for (name, bytes, keeps) in files {
        let path = write(&dir, name, &bytes);
        let base64 = super::super::file::base64_encode(&bytes);
        let every = [
            ("links.relink", json!({"asset": asset.0, "path": path.to_string_lossy()})),
            ("links.relinkFiles", json!({"asset": asset.0, "files": [{"name": name, "base64": base64}]})),
        ];
        for (command, params) in every {
            s.execute(command, &params).unwrap();
            assert_eq!(hiding(&s), [keeps; 3], "{command} {name}");
            s.execute("edit.undo", &json!({})).unwrap();
            assert_eq!(hiding(&s), [true; 3], "{command} {name}: undone");
        }
        s.execute("links.relink", &json!({"item": second.0, "path": path.to_string_lossy()})).unwrap();
        assert_eq!((item(&s, second).has_pdf_layer_override(), item(&s, first).has_pdf_layer_override()), (keeps, true), "one item: {name}");
        s.execute("edit.undo", &json!({})).unwrap();
    }
    let r = s.execute("links.relinkFolder", &json!({"extension": "png", "missingOnly": false})).unwrap();
    assert_eq!((r["relinked"].clone(), hiding(&s)), (json!(1), vec![false; 3]), "Relink File Extension: {r}");
}

fn size(s: &Session, id: ItemId) -> (f64, f64) {
    let (w, h) = item(s, id).graphic().unwrap().size;
    (w.round(), h.round())
}

/// A relink with import options shows the page asked for, at the scale of the old one, and keeps the options left out. By
/// item the other placements keep their file, also when it is the file they show read another way. Each is one step.
#[test]
fn a_relink_shows_the_page_and_options_asked_for() {
    for by in ["asset", "item"] {
        let dir = TempDir::new(&format!("relink-import-{by}"));
        let a = write(&dir, "a.pdf", &pdf(&[("/MediaBox[0 0 300 100]", ""), ("/MediaBox[0 0 200 200]/TrimBox[10 10 110 60]", "")]));
        let b = write(&dir, "b.pdf", &pdf(&[("/MediaBox[0 0 90 90]", ""), ("/MediaBox[0 0 60 60]", ""), TRIMMED]));
        let mut s = session();
        let (first, asset) = place(&mut s, &a, 0, json!({"pages": 2, "crop": "trim", "transparentBackground": false}));
        let second = copy(&mut s, first);
        assert_eq!(size(&s, first), (100.0, 50.0));
        let relink = |s: &mut Session, id: ItemId, path: &std::path::Path, import: Value| {
            let of = if by == "asset" { shown(s, id).id.0 } else { id.0 };
            let before = steps(s);
            let params = json!({by: of, "path": path.to_string_lossy(), "import": import, "preserveDimensions": false});
            s.execute("links.relink", &params).unwrap();
            assert_eq!(steps(s), before + 1, "{by}");
        };

        let scale = item(&s, first).graphic().unwrap().xf;
        relink(&mut s, first, &b, json!({"pages": "3"}));
        let new = shown(&s, first);
        assert_eq!((new.page, new.pdf_crop, new.import_options().pdf_transparent), (2, PdfCrop::Trim, false), "{by}");
        assert_eq!((size(&s, first), item(&s, first).graphic().unwrap().xf), ((80.0, 50.0), scale), "{by}");
        let other = shown(&s, second).name.clone();
        assert_eq!(other, if by == "asset" { "b.pdf" } else { "a.pdf" });

        s.execute("links.relink", &json!({"item": second.0, "path": b.to_string_lossy(), "import": {"pages": 3}})).unwrap();
        relink(&mut s, first, &b, json!({"crop": "crop", "transparentBackground": true}));
        let (one, two) = (shown(&s, first), shown(&s, second));
        assert_eq!((one.page, one.pdf_crop, one.import_options().pdf_transparent), (2, PdfCrop::Crop, true), "{by}");
        assert_eq!(size(&s, first), (120.0, 80.0), "{by}: the file they share, read another way");
        assert_eq!(one.id == two.id, by == "asset", "{by}: one item takes a graphic of its own");
        if by == "item" {
            assert_eq!((two.pdf_crop, size(&s, second)), (PdfCrop::Trim, (80.0, 50.0)), "the other keeps its options");
        }

        for _ in 0..3 {
            s.execute("edit.undo", &json!({})).unwrap();
        }
        assert_eq!((shown(&s, first).id, shown(&s, first).name.as_str(), size(&s, first)), (asset, "a.pdf", (100.0, 50.0)), "{by}: undone");
    }
}

/// Import options that don't fit the new file refuse the relink, and nothing changes.
#[test]
fn a_refused_import_changes_nothing() {
    let dir = TempDir::new("relink-refused");
    let a = write(&dir, "a.pdf", &two_layer_pdf());
    let b = write(&dir, "b.pdf", &pdf(&[TRIMMED, TRIMMED]));
    let mut s = session();
    let (id, asset) = place(&mut s, &a, 0, json!({}));
    let story = s.execute("frame.create", &json!({"rect": [36, 300, 400, 560], "content": "text", "text": "Text"})).unwrap()["story"].clone();
    let text = write(&dir, "a.txt", b"Text");
    let (before, steps_before) = (Arc::clone(&s.doc().unwrap().doc), steps(&s));
    let refusals = [
        (json!({"pages": "1-2"}), "A placement shows one page."),
        (json!({"pages": 3}), "2 pages"),
        (json!({"png": {"gamma": 1.0}}), "a PDF"),
        (json!({"clip": {"savedPath": 0}}), "a PDF"),
        (json!({"layers": [{"name": "Red", "visible": false}]}), "Red"),
        (json!({"page": 1}), "page"),
    ];
    for (import, reason) in refusals {
        for (by, of) in [("asset", asset.0), ("item", id.0)] {
            let r = s.execute("links.relink", &json!({by: of, "path": b.to_string_lossy(), "import": import, "findOthers": true}));
            let e = r.unwrap_err().to_string();
            assert!(e.contains(reason), "{by} {import}: {e}");
        }
    }
    let base64 = super::super::file::base64_encode(&pdf(&[TRIMMED]));
    let files = json!({"files": [{"name": "a.pdf", "base64": base64}], "import": {"crop": "trim"}});
    assert!(s.execute("links.relinkFiles", &files).is_err(), "for no graphic in particular");
    let text = json!({"story": story, "path": text.to_string_lossy(), "import": {"pages": 1}});
    assert!(s.execute("links.relink", &text).unwrap_err().to_string().contains("text story"));
    assert!(Arc::ptr_eq(&before, &s.doc().unwrap().doc) && steps(&s) == steps_before);
}

/// Options of the old file stay for a file of its type and go with another type, which is read as when it is placed.
#[test]
fn options_go_with_the_type_of_file_they_are_for() {
    let dir = TempDir::new("relink-types");
    let first = write(&dir, "a.png", &png(20, 10));
    let second = write(&dir, "b.png", &png(30, 10));
    let page = write(&dir, "c.pdf", &pdf(&[TRIMMED]));
    let art = write(&dir, "d.ai", &pdf(&[("/MediaBox[0 0 120 80]", "1 0 0 rg 10 10 30 20 re f")]));
    let mut s = session();
    let (id, asset) = place(&mut s, &first, 0, json!({"png": {"gamma": 1.0}}));
    let mut relink = |path: &std::path::Path, import: Value| {
        let params = json!({"asset": asset.0, "path": path.to_string_lossy(), "import": import, "showImportOptions": true});
        s.execute("links.relink", &params).unwrap();
        (shown(&s, id).import_options().clone(), shown(&s, id).pdf_crop, size(&s, id))
    };
    assert_eq!(relink(&second, Value::Null).0.png_gamma, Some(1.0));
    let (options, crop, _) = relink(&art, Value::Null);
    assert_eq!((options, crop), (ImportOptions::STORED, PdfCrop::ContentVisible), "what an artboard shows");
    let (options, crop, art_size) = relink(&art, json!({"transparentBackground": false}));
    assert_eq!((options.pdf_transparent, crop, art_size), (false, PdfCrop::ContentVisible, (30.0, 20.0)));
    let (options, crop, _) = relink(&page, json!({"crop": "trim"}));
    assert_eq!((options.pdf_transparent, crop), (false, PdfCrop::Trim), "an .ai file counts as a PDF");
    let (options, crop, _) = relink(&first, Value::Null);
    assert_eq!((options, crop), (ImportOptions::STORED, PdfCrop::Crop));
    assert_eq!(relink(&page, Value::Null).1, PdfCrop::Crop);
}

/// The layers and the clip chosen go to every placement of the graphic, from the browser's files too. A clip that can't be
/// made is said, and the one of the old picture goes.
#[test]
fn a_relink_gives_the_layers_and_the_clip_chosen_to_every_placement() {
    let dir = TempDir::new("relink-choices");
    let a = write(&dir, "a.png", &png(20, 10));
    let b = write(&dir, "b.pdf", &two_layer_pdf());
    let mut s = session();
    let (id, asset) = place(&mut s, &a, 0, json!({}));
    anchor_in_a_cell(&mut s, id);
    let clips = |s: &Session| {
        let items = s.doc().unwrap().doc.placed_items();
        items.into_iter().filter_map(|it| Some(it.graphic()?.clip.is_some())).collect::<Vec<_>>()
    };
    let half_clear = (0..20u32 * 20).flat_map(|i| [200, 90, 40, if i % 20 < 10 { 0 } else { 255 }]).collect();
    let cut_out = super::super::file::base64_encode(&designcraft_images::png_from_rgba(20, 20, half_clear).unwrap());
    let files = |import: Value| json!({"asset": asset.0, "files": [{"name": "cut.png", "base64": cut_out}], "import": import});
    s.execute("links.relinkFiles", &files(json!({"clip": {"alphaChannel": "transparency"}}))).unwrap();
    assert_eq!(clips(&s), [true; 2]);
    s.execute("links.relinkFiles", &files(Value::Null)).unwrap();
    assert_eq!(clips(&s), [true; 2], "nothing said of the clip");
    let r = s.execute("links.relinkFiles", &files(json!({"clip": {"savedPath": 0}}))).unwrap();
    assert!(r["warnings"][0].is_string(), "{r}");
    assert_eq!(clips(&s), [false; 2]);

    let relink = json!({"asset": asset.0, "path": b.to_string_lossy(), "import": {"layers": [{"name": "Blue", "visible": false}]}});
    s.execute("links.relink", &relink).unwrap();
    assert_eq!(hiding(&s), [true; 2]);
    let as_stored = json!({"asset": asset.0, "path": b.to_string_lossy(), "import": {"layers": [{"name": "Blue", "visible": true}]}});
    s.execute("links.relink", &as_stored).unwrap();
    assert_eq!(hiding(&s), [false; 2], "the layers the file shows are no choice");
}

/// Placements that differ in the layers they hide go on differing in the ones the relink doesn't name.
#[test]
fn a_relink_changes_only_the_layers_named_in_each_placement() {
    let dir = TempDir::new("relink-layers-named");
    let a = write(&dir, "a.pdf", &two_layer_pdf());
    let b = write(&dir, "b.pdf", &[two_layer_pdf(), b"\n".to_vec()].concat());
    let mut s = session();
    let (first, asset) = place(&mut s, &a, 0, json!({}));
    let second = copy(&mut s, first);
    s.execute("object.layerOptions", &json!({"ids": [second.0], "layers": [{"name": "Blue", "visible": false}]})).unwrap();
    let import = json!({"layers": [{"name": "Red", "visible": false}]});
    s.execute("links.relink", &json!({"asset": asset.0, "path": b.to_string_lossy(), "import": import})).unwrap();
    let hides = |id: ItemId, name: &str| item(&s, id).pdf_hidden_layers.iter().any(|hidden| hidden == name);
    assert_eq!([hides(first, "Blue"), hides(first, "Red")], [false, true]);
    assert_eq!([hides(second, "Blue"), hides(second, "Red")], [true, true]);
}

/// The colour of the page at (`x`, 50).
fn pixel(s: &Session, x: u32) -> [u8; 4] {
    let mut renderer = designcraft_render::Renderer::new();
    renderer.threads = 0;
    let st = s.doc().unwrap();
    renderer.render_page(&st.doc, &s.cache, 0, 1.0, false, &Default::default()).unwrap().pixel(x, 50)
}

/// An update keeps the layers each placement hides, or shows them as the new version saves them, as its import options
/// say, in one undo step. The other options stay.
#[test]
fn an_update_keeps_the_layers_chosen_or_shows_the_file_s() {
    const WHITE: [u8; 4] = [255; 4];
    const RED: [u8; 4] = [255, 0, 0, 255];
    for (update, keeps) in [("keep", true), ("file", false)] {
        let dir = TempDir::new(&format!("update-{update}"));
        let a = write(&dir, "a.pdf", &two_layer_pdf());
        let mut s = session();
        let chosen = json!({"layers": [{"name": "Red", "visible": false}], "updateLayers": update, "transparentBackground": false});
        let (id, _) = place(&mut s, &a, 0, chosen);
        copy(&mut s, id);
        let options = shown(&s, id).import_options().clone();
        assert_eq!((hiding(&s), pixel(&s, 75)), (vec![true; 2], WHITE));

        write(&dir, "a.pdf", &[two_layer_pdf(), b"\n".to_vec()].concat());
        let before = steps(&s);
        assert_eq!(s.execute("links.update", &json!({})).unwrap(), json!({"updated": 1, "warnings": []}));
        assert_eq!((hiding(&s), steps(&s)), (vec![keeps; 2], before + 1), "{update}");
        assert_eq!(pixel(&s, 75), if keeps { WHITE } else { RED }, "{update}");
        assert_eq!(*shown(&s, id).import_options(), options, "{update}");
        s.execute("edit.undo", &json!({})).unwrap();
        assert_eq!(hiding(&s), [true; 2], "{update}: undone");
    }
}

/// A hidden layer the new version lacks stays in the choice without effect: the picture shows, an export names the layer,
/// and the choice counts again once the layer is back. A version without any layer can't be shown by a choice, which goes.
#[test]
fn a_hidden_layer_the_new_version_lacks_does_not_hide_the_picture() {
    let dir = TempDir::new("update-lacks");
    let a = write(&dir, "a.pdf", &two_layer_pdf());
    let mut s = session();
    let (id, _) = place(&mut s, &a, 0, json!({"layers": [{"name": "Red", "visible": false}]}));
    let mut update = |bytes: &[u8]| {
        write(&dir, "a.pdf", bytes);
        let r = s.execute("links.update", &json!({})).unwrap();
        assert_eq!(r["updated"], 1, "{r}");
        let export = s.execute("file.exportPdf", &json!({})).unwrap();
        let told = |r: &Value, what: &str| r["warnings"].as_array().unwrap().iter().any(|w| w.as_str().unwrap().contains(what));
        (pixel(&s, 75)[1] == 0, item(&s, id).pdf_hidden_layers.clone(), told(&r, "layers"), told(&export, "`Red`"))
    };
    let red = vec!["Red".to_string()];
    assert_eq!(update(&[layered("Map"), b"\n".to_vec()].concat()), (true, red.clone(), false, true), "its layer is called Map");
    assert_eq!(update(&two_layer_pdf()), (false, red, false, false), "Red is back, and hidden");
    let flat = pdf(&[("/MediaBox[0 0 100 100]", "1 0 0 rg 0 0 100 100 re f")]);
    assert_eq!(update(&flat), (true, Vec::new(), true, false), "a version without layers");
}

/// The layers chosen of a PSD stay with another PSD that has one of them, and with every new version of the file whose
/// layers can be chosen. A layer the version lacks has no effect until it is back.
#[test]
fn a_psd_keeps_the_layers_chosen_as_a_pdf_does() {
    let logo = psd(&[Made::new("Logo"), Made::new("Art")]);
    let other = psd(&[Made::new("City plan"), Made::new("Art")]);
    let flat = psd(&[]);
    let hides_logo = json!({"layers": [{"name": "Logo", "visible": false}]});

    let dir = TempDir::new("psd-relink");
    let mut s = session();
    let (id, asset) = place(&mut s, &write(&dir, "a.psd", &logo), 0, hides_logo.clone());
    let more = psd(&[Made::new("New"), Made::new("Logo"), Made::new("Art")]);
    let files = [
        ("more.psd", more.clone(), true),
        ("other.psd", other.clone(), false),
        ("flat.psd", flat.clone(), false),
        ("a.pdf", layered("Map"), false),
    ];
    for (name, bytes, keeps) in files {
        let path = write(&dir, name, &bytes);
        let base64 = super::super::file::base64_encode(&bytes);
        for (command, params) in [
            ("links.relink", json!({"asset": asset.0, "path": path.to_string_lossy()})),
            ("links.relink", json!({"item": id.0, "path": path.to_string_lossy()})),
            ("links.relinkFiles", json!({"asset": asset.0, "files": [{"name": name, "base64": base64}]})),
        ] {
            s.execute(command, &params).unwrap();
            assert_eq!(hiding(&s), [keeps], "{command} {name}");
            s.execute("edit.undo", &json!({})).unwrap();
        }
    }
    let path = write(&dir, "chosen.psd", &more);
    let import = json!({"layers": [{"name": "New", "visible": false}], "updateLayers": "file"});
    s.execute("links.relink", &json!({"asset": asset.0, "path": path.to_string_lossy(), "import": import})).unwrap();
    assert_eq!(item(&s, id).pdf_hidden_layers, ["New", "Logo"], "with the layer hidden before");
    assert_eq!(shown(&s, id).import_options().update_layers, UpdateLayers::File);

    for update in ["keep", "file"] {
        let dir = TempDir::new(&format!("psd-update-{update}"));
        let mut s = session();
        let mut import = hides_logo.clone();
        import["updateLayers"] = json!(update);
        let (id, _) = place(&mut s, &write(&dir, "a.psd", &logo), 0, import);
        let mut updated = |bytes: &[u8]| {
            write(&dir, "a.psd", bytes);
            let r = s.execute("links.update", &json!({})).unwrap();
            assert_eq!(r["updated"], 1, "{r}");
            (item(&s, id).pdf_hidden_layers.clone(), r["warnings"].as_array().unwrap().len())
        };
        let kept = if update == "keep" { vec!["Logo".to_string()] } else { Vec::new() };
        assert_eq!(updated(&other), (kept.clone(), 0), "{update}: a version without Logo");
        assert_eq!(updated(&more), (kept.clone(), 0), "{update}: a version with it");
        assert_eq!(updated(&flat), (Vec::new(), kept.len()), "{update}: a version without layers");
    }
}

/// Logo, with Sketch hidden, and the version of it with two more hidden layers, one of which the first showed.
fn working_files() -> (Vec<u8>, Vec<u8>) {
    let hidden = |name| Made { visible: false, ..Made::new(name) };
    let first = psd(&[Made::new("Logo"), hidden("Sketch"), Made::new("Art"), Made::new("Paper")]);
    (first, psd(&[hidden("Draft"), Made::new("Logo"), hidden("Sketch"), hidden("Art"), Made::new("Paper")]))
}

/// A choice that hides Logo and shows Sketch.
fn sketch_for_logo() -> Value {
    json!({"layers": [{"name": "Logo", "visible": false}, {"name": "Sketch", "visible": true}]})
}

/// A new version of a PSD hides layers that nobody chose to show: they stay hidden and are named, once. The layer chosen to
/// show shows. A document that doesn't say which layers were chosen to show shows them all.
#[test]
fn layers_a_new_version_hides_stay_hidden() {
    let (first, second) = working_files();
    for known in [true, false] {
        let dir = TempDir::new(&format!("psd-draft-{known}"));
        let mut s = session();
        let (id, _) = place(&mut s, &write(&dir, "a.psd", &first), 0, sketch_for_logo());
        assert_eq!(item(&s, id).psd_shown_layers.as_deref(), Some(["Sketch".to_string()].as_slice()));
        if !known {
            s.edit(|d, _| {
                d.item_mut(id).unwrap().psd_shown_layers = None;
                Ok(())
            })
            .unwrap();
        }
        let copy = copy(&mut s, id);
        write(&dir, "a.psd", &second);
        let r = s.execute("links.update", &json!({})).unwrap();
        let hidden: &[&str] = if known { &["Logo", "Draft", "Art"] } else { &["Logo"] };
        assert_eq!(item(&s, id).pdf_hidden_layers, hidden);
        assert_eq!(item(&s, copy).pdf_hidden_layers, hidden);
        let warnings = r["warnings"].as_array().unwrap();
        assert_eq!(warnings.len(), usize::from(known), "{r}");
        assert!(warnings.iter().all(|w| w.as_str().unwrap().contains("a.psd") && w.as_str().unwrap().contains("Draft")), "{r}");
    }
}

/// The same for Relink, of a graphic and of one placement; a relink that chooses the layers itself has nothing to warn of.
#[test]
fn layers_the_file_of_a_relink_hides_stay_hidden() {
    let (first, second) = working_files();
    let dir = TempDir::new("psd-relink-draft");
    let mut s = session();
    let (id, asset) = place(&mut s, &write(&dir, "a.psd", &first), 0, sketch_for_logo());
    let path = write(&dir, "b.psd", &second).to_string_lossy().into_owned();
    let base64 = super::super::file::base64_encode(&second);
    for (command, mut params) in [
        ("links.relink", json!({"asset": asset.0, "path": path})),
        ("links.relink", json!({"item": id.0, "path": path})),
        ("links.relinkFiles", json!({"asset": asset.0, "files": [{"name": "b.psd", "base64": base64}]})),
    ] {
        for chooses in [false, true] {
            if chooses {
                params["import"] = json!({"layers": [{"name": "Draft", "visible": true}]});
            }
            let r = s.execute(command, &params).unwrap();
            let hidden: &[&str] = if chooses { &["Logo", "Art"] } else { &["Logo", "Draft", "Art"] };
            assert_eq!(item(&s, id).pdf_hidden_layers, hidden, "{command}");
            let warned = r["warnings"].as_array().map_or(0, Vec::len);
            assert_eq!(warned, usize::from(!chooses), "{command}: {r}");
            s.execute("edit.undo", &json!({})).unwrap();
        }
    }
}

/// A page that is gone from one file doesn't stop the others from updating.
#[test]
fn a_vanished_page_is_told_and_the_others_update() {
    let dir = TempDir::new("update-page");
    let a = write(&dir, "a.pdf", &pdf(&[TRIMMED, TRIMMED]));
    let b = write(&dir, "b.pdf", &pdf(&[TRIMMED]));
    let mut s = session();
    let (first, _) = place(&mut s, &a, 0, json!({"pages": 2}));
    let (second, _) = place(&mut s, &b, 200, json!({}));
    let old = shown(&s, first).data.key();
    write(&dir, "a.pdf", &pdf(&[TRIMMED]));
    write(&dir, "b.pdf", &pdf(&[("/MediaBox[0 0 50 40]", "")]));
    let before = steps(&s);
    let r = s.execute("links.update", &json!({})).unwrap();
    assert_eq!((r["updated"].clone(), steps(&s)), (json!(1), before + 1), "{r}");
    assert_eq!(r["warnings"], json!(["a.pdf: page 2 no longer exists"]));
    assert_eq!((shown(&s, first).data.key(), shown(&s, second).pixels), (old, Some((50, 40))));
}

/// Unlinked, a graphic looks as it did: with its file there it goes on being read by its options, and with its file
/// missing the preview kept has them baked in.
#[test]
fn an_unlinked_graphic_draws_as_its_options_showed_it() {
    let half = pdf(&[("/MediaBox[0 0 100 100]", "0 0 1 rg 0 0 50 100 re f")]);
    let pixels = (0..100u32 * 100).flat_map(|i| if i % 100 < 50 { [0, 0, 255, 255] } else { [0, 0, 0, 0] }).collect();
    let clear = crate::tests::past_auto_embed(&designcraft_images::png_from_rgba(100, 100, pixels).unwrap());
    let kinds = [("a.pdf", half, json!({"transparentBackground": false})), ("a.png", clear, json!({"png": {"background": "white"}}))];
    for (name, bytes, import) in kinds {
        for missing in [true, false] {
            let dir = TempDir::new(&format!("unlink-{missing}-{name}"));
            let path = write(&dir, name, &bytes);
            let mut s = session();
            let under = s.execute("frame.create", &json!({"rect": [0, 0, 200, 200]})).unwrap()["id"].clone();
            s.execute("object.fill", &json!({"swatch": "[Black]", "ids": [under]})).unwrap();
            let (id, asset) = place(&mut s, &path, 0, import.clone());
            // Shown larger than any size of the picture itself, so that x = 75 is on its clear half.
            s.edit(|d, _| {
                let it = d.item_mut(id).unwrap();
                it.path = designcraft_geom::shapes::rectangle(designcraft_geom::Rect::new(0.0, 0.0, 100.0, 100.0));
                let designcraft_doc::Content::Graphic(g) = &mut it.content else { panic!("a graphic") };
                g.xf = designcraft_geom::Affine::scale_non_uniform(100.0 / g.size.0, 100.0 / g.size.1);
                Ok(())
            })
            .unwrap();
            let shows = |s: &Session| [pixel(s, 25), pixel(s, 75)];
            let before = shows(&s);
            assert_eq!(before[1], [255; 4], "{name}: white covers what is beneath");
            if missing {
                std::fs::remove_file(&path).unwrap();
            }
            let r = s.execute("links.unlink", &json!({"asset": asset.0})).unwrap();
            assert_eq!(r["warning"].is_string(), missing, "{name}: {r}");
            assert_eq!(shows(&s), before, "{name}, missing: {missing}");
            let own = shown(&s, id);
            assert_eq!(own.import.is_none(), missing, "{name}: baked into a preview, kept for the file's bytes");
            assert_eq!(own.data.load().unwrap() == Arc::new(bytes.clone()), !missing, "{name}");
        }
    }
}
