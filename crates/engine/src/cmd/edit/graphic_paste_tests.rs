use std::path::Path;
use std::sync::Arc;

use designcraft_doc::{Asset, AssetId, ClippingKind, ClippingPath, Content, Document, Fitting, Graphic, GraphicLayerOptions, ItemId, WrapMode};
use serde_json::json;

use crate::Session;

/// A file too large to be auto-embedded: pixels that don't compress.
fn photo(path: &Path) {
    noise(path, 7);
}

fn noise(path: &Path, mut seed: u32) {
    let mut pixels = Vec::with_capacity(200 * 200 * 4);
    for _ in 0..200 * 200 {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        let [r, g, b, _] = seed.to_be_bytes();
        pixels.extend([r, g, b, 255]);
    }
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, designcraft_render::Rendered { width: 200, height: 200, pixels }.to_png()).unwrap();
}

/// The one graphic on the page, anchored in its text or pasted into a frame on it, and its asset.
fn graphic(d: &Document) -> (Graphic, Asset) {
    let mut found: Vec<Graphic> = Vec::new();
    let anchored = d.anchored_items();
    for item in d.spreads[0].items.iter().map(|item| &**item).chain(anchored.iter().map(|(_, item)| &**item)) {
        item.walk(&mut |i| {
            if let Content::Graphic(g) = &i.content {
                found.push(g.clone());
            }
        });
    }
    assert_eq!(found.len(), 1);
    let g = found.remove(0);
    let asset = Asset::clone(&d.assets[&g.asset]);
    (g, asset)
}

fn new_doc(s: &mut Session, file: Option<&Path>) {
    s.execute("file.new", &json!({})).unwrap();
    if let Some(file) = file {
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        s.execute("file.saveAs", &json!({"path": file})).unwrap();
    }
}

fn status(s: &mut Session) -> String {
    s.execute("links.list", &json!({})).unwrap()[0]["status"].as_str().unwrap().to_string()
}

#[test]
fn a_linked_graphic_pasted_into_another_folder_s_document_keeps_its_attributes_and_rebases_its_link() {
    let dir = tempfile::TempDir::new().unwrap();
    let file = dir.path().join("a/pics/photo.png");
    photo(&file);
    let mut s = Session::new();
    new_doc(&mut s, Some(&dir.path().join("a/source.designcraft")));
    let id = ItemId(s.execute("file.place", &json!({"path": file, "x": 40, "y": 40, "width": 100})).unwrap()["id"].as_u64().unwrap());
    s.edit(|d, _| {
        let Content::Graphic(g) = &mut d.item_mut(id).unwrap().content else { panic!("a graphic") };
        g.auto_fit = Fitting::FitProportionally;
        g.fit_align = 0;
        g.crop = [4.0; 4];
        g.wrap.mode = WrapMode::BoundingBox;
        g.layer_options = Some(Box::new(GraphicLayerOptions {
            attributes: [("UpdateLinkOption".to_string(), "KeepOverrides".to_string())].into(),
            ..Default::default()
        }));
        g.clip = Some(Arc::new(ClippingPath {
            kind: ClippingKind::UserModifiedPath,
            path: designcraft_geom::shapes::rectangle(designcraft_geom::Rect::new(10.0, 10.0, 150.0, 120.0)),
            invert: false,
            include_inside_edges: false,
            restrict_to_frame: false,
            use_high_resolution: true,
            threshold: 25.0,
            tolerance: 2.0,
            inset: 0.0,
            source_name: String::new(),
            source_index: -1,
        }));
        Ok(())
    })
    .unwrap();
    s.execute("file.save", &json!({})).unwrap();
    let (original, asset) = graphic(&s.doc().unwrap().doc);
    assert_eq!(asset.link_relative.as_deref(), Some("pics/photo.png"));
    s.execute("selection.set", &json!({"ids": [id.0]})).unwrap();
    s.execute("edit.copy", &json!({})).unwrap();

    let same_graphic = |pasted: &Graphic| assert_eq!(Graphic { asset: original.asset, ..pasted.clone() }, original);
    // On the page, into a frame, and anchored at a caret.
    for (name, command) in [("page", "edit.paste"), ("frame", "edit.pasteInto"), ("text", "edit.paste")] {
        new_doc(&mut s, Some(&dir.path().join(format!("b/deep/{name}.designcraft"))));
        match name {
            "frame" => {
                let frame = s.execute("frame.create", &json!({"rect": [0, 0, 300, 300]})).unwrap()["id"].clone();
                s.execute("selection.set", &json!({"ids": [frame]})).unwrap();
            }
            "text" => {
                let story = s.execute("frame.create", &json!({"rect": [0, 0, 300, 300], "content": "text"})).unwrap()["story"].clone();
                s.execute("text.select", &json!({"story": story, "anchor": 0, "focus": 0})).unwrap();
            }
            _ => {}
        }
        s.execute(command, &json!({})).unwrap();
        let (pasted, here) = graphic(&s.doc().unwrap().doc);
        same_graphic(&pasted);
        assert_eq!((&here.link, here.storage), (&asset.link, asset.storage), "{name}");
        assert_eq!(here.link_relative.as_deref(), Some("../../a/pics/photo.png"), "{name}");
        assert_eq!(status(&mut s), "ok", "{name}");
    }

    // A document never saved has no folder: its first save records the path.
    new_doc(&mut s, None);
    s.execute("edit.paste", &json!({})).unwrap();
    let (pasted, here) = graphic(&s.doc().unwrap().doc);
    same_graphic(&pasted);
    assert_eq!((&here.link, here.link_relative), (&asset.link, None));
    s.execute("file.saveAs", &json!({"path": dir.path().join("later.designcraft")})).unwrap();
    assert_eq!(graphic(&s.doc().unwrap().doc).1.link_relative.as_deref(), Some("a/pics/photo.png"));

    // A missing file stays missing, also where the source's relative path names another file.
    std::fs::remove_file(&file).unwrap();
    photo(&dir.path().join("c/pics/photo.png"));
    new_doc(&mut s, Some(&dir.path().join("c/other.designcraft")));
    s.execute("edit.paste", &json!({})).unwrap();
    assert_eq!(graphic(&s.doc().unwrap().doc).1.link, asset.link);
    assert_eq!(status(&mut s), "missing");
}

#[test]
fn a_paste_in_the_same_document_reuses_the_linked_asset() {
    let dir = tempfile::TempDir::new().unwrap();
    let file = dir.path().join("pics/photo.png");
    photo(&file);
    let mut s = Session::new();
    new_doc(&mut s, Some(&dir.path().join("source.designcraft")));
    let placed = s.execute("file.place", &json!({"path": file, "x": 40, "y": 40})).unwrap();
    s.execute("selection.set", &json!({"ids": [placed["id"]]})).unwrap();
    s.execute("edit.copy", &json!({})).unwrap();
    s.execute("edit.paste", &json!({})).unwrap();
    let assets = &s.doc().unwrap().doc.assets;
    assert_eq!(assets.keys().collect::<Vec<_>>(), [&AssetId(placed["asset"].as_u64().unwrap())]);
}

/// What an asset gives a reader and an export: the bytes its links find, and the bytes written out, with whether those
/// are only the stored preview.
fn found(asset: &Asset) -> (Option<Vec<u8>>, Option<(Vec<u8>, bool)>) {
    // What an earlier load left in memory would hide a path that leads nowhere.
    asset.data.evict();
    let read = asset.data.load().ok().map(|bytes| bytes.to_vec());
    asset.data.evict();
    (read, asset.output_bytes().ok().map(|out| (out.bytes.to_vec(), out.proxied)))
}

fn reopened(file: &Path) -> Asset {
    let mut s = Session::new();
    s.execute("file.open", &json!({"path": file})).unwrap();
    graphic(&s.doc().unwrap().doc).1
}

/// A document moved or copied away from where it was saved records two paths for each picture. Whichever of the two
/// files are there, and however far the background check has come, a paste into another folder finds what the document
/// finds, at once and after a save, and so does the document itself once it is saved. Nothing looks at the disk to
/// decide it.
#[test]
fn pasted_and_saved_links_find_what_the_source_finds() {
    #[derive(Clone, Copy, Debug, PartialEq)]
    enum At {
        Nothing,
        Original,
        Changed,
    }
    #[derive(Clone, Copy, Debug)]
    enum Check {
        Pending,
        Done,
        Undone,
    }
    let put = |file: &Path, at: At| match at {
        At::Nothing => drop(std::fs::remove_file(file)),
        At::Original => photo(file),
        At::Changed => noise(file, 99),
    };
    for recorded in [At::Nothing, At::Original, At::Changed] {
        for beside in [At::Nothing, At::Original, At::Changed] {
            for check in [Check::Pending, Check::Done, Check::Undone] {
                let case = format!("{recorded:?} at the recorded path, {beside:?} beside the document, check {check:?}");
                let dir = tempfile::TempDir::new().unwrap();
                let (before, after) = (dir.path().join("before"), dir.path().join("after"));
                photo(&before.join("pics/photo.png"));
                let mut s = Session::new();
                new_doc(&mut s, Some(&before.join("source.designcraft")));
                s.execute("file.place", &json!({"path": before.join("pics/photo.png"), "x": 40, "y": 40})).unwrap();
                s.execute("file.save", &json!({})).unwrap();
                std::fs::create_dir_all(after.join("pics")).unwrap();
                let source = after.join("source.designcraft");
                std::fs::copy(before.join("source.designcraft"), &source).unwrap();
                put(&before.join("pics/photo.png"), recorded);
                put(&after.join("pics/photo.png"), beside);
                let expected = found(&reopened(&source));

                let mut s = Session::new();
                s.execute("file.open", &json!({"path": source})).unwrap();
                match check {
                    Check::Pending => {}
                    Check::Done => crate::cmd::native_links::wait(&mut s),
                    Check::Undone => {
                        s.execute("guide.add", &json!({"orientation": "vertical", "position": 20})).unwrap();
                        crate::cmd::native_links::wait(&mut s);
                        s.execute("edit.undo", &json!({})).unwrap();
                    }
                }
                s.execute("edit.selectAll", &json!({})).unwrap();
                s.execute("edit.copy", &json!({})).unwrap();
                let target = dir.path().join("elsewhere/target.designcraft");
                new_doc(&mut s, Some(&target));
                let (pasted, looked_at) = crate::io::touched(|| s.execute("edit.paste", &json!({})));
                pasted.unwrap();
                assert!(!looked_at.iter().any(|path| path.ends_with("photo.png")), "{case}: {looked_at:?}");
                assert_eq!(found(&graphic(&s.doc().unwrap().doc).1), expected, "{case}: pasted");
                s.execute("file.save", &json!({})).unwrap();
                assert_eq!(found(&reopened(&target)), expected, "{case}: pasted, saved and reopened");

                s.execute("file.activate", &json!({"index": 0})).unwrap();
                s.execute("file.save", &json!({})).unwrap();
                assert_eq!(found(&reopened(&source)), expected, "{case}: the source, saved and reopened");
            }
        }
    }
}
