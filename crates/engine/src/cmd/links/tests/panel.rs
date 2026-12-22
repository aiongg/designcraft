//! What the Links panel reads and runs: details, paths, metadata, lists of graphics, Go To.

use designcraft_geom::Affine;

use super::*;

fn session(params: Value) -> Session {
    let mut s = Session::new();
    s.execute("file.new", &params).unwrap();
    s
}

/// A blank 72 × 36 pt page exported by `command`: what it writes records its resolution.
fn export(command: &str, params: Value) -> Vec<u8> {
    let mut s = session(json!({"width": 72, "height": 36, "facingPages": false}));
    let r = s.execute(command, &params).unwrap();
    let base64 = r["base64"].as_str().or_else(|| r["images"][0]["base64"].as_str()).unwrap();
    super::super::super::file::base64_decode(base64)
}

fn place_bytes(s: &mut Session, name: &str, bytes: &[u8]) -> (ItemId, AssetId) {
    // Deselected, or the graphic would replace the one placed before.
    s.execute("selection.set", &json!({"ids": []})).unwrap();
    let base64 = super::super::super::file::base64_encode(bytes);
    let r = s.execute("file.place", &json!({"base64": base64, "name": name, "x": 72, "y": 72, "width": 36})).unwrap();
    (ItemId(r["id"].as_u64().unwrap()), AssetId(r["asset"].as_u64().unwrap()))
}

fn error(s: &mut Session, command: &str, params: Value) -> String {
    s.execute(command, &params).unwrap_err().to_string()
}

/// Resolution and scale are the image's own, so turning or mirroring a placement changes neither
/// and stretching it one way changes one number. A flattened placement has none. Each use names
/// its object and layer.
#[test]
fn placements_are_measured_along_the_image() {
    let mut s = session(json!({}));
    let (id, asset) = place_bytes(&mut s, "dot.png", &png(10, 10));
    let turns = [
        ("plain", Affine::IDENTITY),
        ("turned", Affine::rotate(0.5)),
        ("mirrored", Affine::scale_non_uniform(-1.0, 1.0)),
        ("tall", Affine::scale_non_uniform(1.0, 2.0)),
        ("flat", Affine::scale_non_uniform(1.0, 0.0)),
        ("broken", Affine::scale(f64::NAN)),
    ];
    s.edit(|d, _| {
        let item = d.item(id).unwrap().clone();
        let spread = d.find(id).unwrap().spread;
        for (name, turn) in turns {
            let mut copy = item.clone();
            copy.id = ItemId(d.alloc());
            copy.name = name.into();
            let Content::Graphic(g) = &mut copy.content else { panic!("a graphic") };
            g.xf = turn * g.xf;
            d.spread_mut(spread).unwrap().items.push(Arc::new(copy));
        }
        let mut beside = item.clone();
        beside.id = ItemId(d.alloc());
        beside.name = "beside".into();
        beside.xf = Affine::translate((-5000.0, 0.0)) * item.xf;
        d.spread_mut(spread).unwrap().items.push(Arc::new(beside));
        Ok(())
    })
    .unwrap();
    let r = row(&mut s, asset);
    let named = |name: &str| r["uses"].as_array().unwrap().iter().find(|u| u["name"] == name).unwrap().clone();
    let plain = named("plain");
    assert_eq!(plain["ppi"], 20.0);
    assert!(plain.get("ppiY").is_none() && plain["anchored"] == false && plain["layer"].as_str().is_some_and(|l| !l.is_empty()), "{plain}");
    assert!(named("beside")["pasteboard"] == true && plain.get("pasteboard").is_none(), "only the graphic beside the page is on no page");
    let scale = |u: &Value| [0, 1].map(|i| u["scale"][i].as_f64().unwrap());
    let [across, down] = scale(&plain);
    for name in ["turned", "mirrored"] {
        let u = named(name);
        assert_eq!((&u["ppi"], u.get("ppiY")), (&plain["ppi"], None), "{name}");
        assert!((scale(&u)[0] - across).abs() < 1e-9 && (scale(&u)[1] - down).abs() < 1e-9, "{name}: {u}");
    }
    let tall = named("tall");
    assert_eq!((&tall["ppi"], &tall["ppiY"]), (&json!(20.0), &json!(10.0)));
    assert!((scale(&tall)[1] - 2.0 * down).abs() < 1e-9, "{tall}");
    for name in ["flat", "broken"] {
        let u = named(name);
        assert!(u["ppi"].is_null() && u["scale"].is_null(), "{name}: {u}");
    }
}

/// `details` says what each file stores and records; a file that records nothing gives null. It
/// is asked for: the plain list has none of it. What was read is remembered for the bytes, so an
/// unrelated edit reads nothing again.
#[test]
fn details_say_what_the_files_record_and_are_read_once() {
    let mut s = session(json!({}));
    let rgb = place_bytes(&mut s, "photo.png", &export("file.exportPng", json!({"ppi": 300}))).1;
    let cmyk = place_bytes(&mut s, "press.jpg", &export("file.exportJpeg", json!({"ppi": 300, "colorSpace": "cmyk"}))).1;
    let plain = place_bytes(&mut s, "plain.png", &png(10, 10)).1;
    let vector = place_bytes(&mut s, "page.pdf", &export("file.exportPdf", json!({}))).1;
    let list = |s: &mut Session| s.execute("links.list", &json!({"details": true})).unwrap();
    let rows = list(&mut s);
    let find = |id: AssetId| rows.as_array().unwrap().iter().find(|r| r["asset"] == id.0).unwrap();
    for (id, kind, space, ppi) in [
        (rgb, "PNG", json!("RGB"), json!([300.0, 300.0])),
        (cmyk, "JPEG", json!("CMYK"), json!([300.0, 300.0])),
        (plain, "PNG", json!("RGB"), Value::Null),
        (vector, "PDF", Value::Null, Value::Null),
    ] {
        let r = find(id);
        assert_eq!((&r["type"], r.get("colorSpace"), r.get("actualPpi")), (&json!(kind), Some(&space), Some(&ppi)), "{r}");
        assert!(r["bytes"].as_u64().is_some_and(|n| n > 0), "{r}");
    }
    assert!(find(vector)["uses"][0]["ppi"].is_null());
    assert!(row(&mut s, rgb).get("colorSpace").is_none(), "only with `details`");

    let read = s.link_checks.details.len();
    s.execute("frame.create", &json!({"rect": [300, 300, 340, 340]})).unwrap();
    assert_eq!(list(&mut s), rows);
    assert_eq!(s.link_checks.details.len(), read, "nothing is read again");
}

/// Details never read a linked file: until its bytes are in memory they are left out, which is
/// not the null of a file that records none. `links.metadata` does read it, once asked for this
/// one graphic, and says so when there is nothing to read.
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn a_linked_file_is_read_for_its_metadata_and_not_for_its_details() {
    let dir = TempDir::new("details-linked");
    let path = dir.0.join("photo.png");
    std::fs::write(&path, crate::tests::past_auto_embed(&png(30, 20))).unwrap();
    set_age(&path, 60);
    let mut s = session(json!({}));
    let id = placed(&mut s, json!({"path": path.to_string_lossy()}));
    asset_of(&s, id).data.evict();

    let info = s.execute("links.info", &json!({"asset": id.0})).unwrap();
    assert!(info.get("colorSpace").is_none() && info.get("profile").is_none(), "{info}");
    assert!(asset_of(&s, id).data.resident().is_none(), "the file wasn't read for it");
    let recorded = asset_of(&s, id).link_fingerprint.unwrap();
    assert_eq!((&info["bytes"], &info["modifiedAt"]), (&json!(recorded.size), &json!(recorded.mtime * 1000)));

    let r = s.execute("links.metadata", &json!({"asset": id.0})).unwrap();
    assert_eq!(r["groups"], json!([]), "the file has none");
    assert!(r["note"].as_str().is_some_and(|n| n.contains("doesn't write")), "{r}");
    assert_eq!(s.execute("links.info", &json!({"asset": id.0})).unwrap()["colorSpace"], "RGB", "known once the bytes are in memory");

    asset_of(&s, id).data.evict();
    std::fs::remove_file(&path).unwrap();
    let e = error(&mut s, "links.metadata", json!({"asset": id.0}));
    assert!(e.contains("the graphic has no data to read"), "{e}");
}

/// The three forms of a stored path, whichever system it comes from. Text that can't be a path
/// gives an error or some text, never a panic.
#[test]
fn path_text_gives_the_stored_path_in_each_form() {
    let mut s = session(json!({}));
    let id = place_bytes(&mut s, "p.png", &png(10, 10)).1;
    let e = error(&mut s, "links.pathText", json!({"asset": id.0, "form": "full"}));
    assert!(e.contains("the graphic is embedded and has no file path"), "{e}");

    let link = |s: &mut Session, path: &str| {
        s.edit(|d, _| {
            let a = Arc::make_mut(d.assets.get_mut(&id).unwrap());
            (a.link, a.auto_embedded) = (Some(path.to_string()), true);
            Ok(())
        })
        .unwrap();
    };
    let forms = |s: &mut Session| {
        ["full", "platform", "folder"].map(|form| {
            let r = s.execute("links.pathText", &json!({"asset": id.0, "form": form}));
            r.map(|r| r["text"].as_str().unwrap().to_string()).map_err(|e| e.to_string())
        })
    };
    let mut cases = vec![
        (r"C:\jobs\q.png", ["C:/jobs/q.png", r"C:\jobs\q.png", r"C:\jobs"]),
        (r"C:\q.png", ["C:/q.png", r"C:\q.png", r"C:\"]),
        (r"\\server\art\q.png", ["//server/art/q.png", r"\\server\art\q.png", r"\\server\art"]),
    ];
    if cfg!(unix) {
        cases.extend([
            ("/home/u/art/p.png", ["/home/u/art/p.png", "/home/u/art/p.png", "/home/u/art"]),
            ("/p.png", ["/p.png", "/p.png", "/"]),
            // A `\` is part of a name here.
            (r"/home/u/a\b.png", [r"/home/u/a\b.png", r"/home/u/a\b.png", "/home/u"]),
            // Relative, in a document that isn't saved: as stored.
            ("art/p.png", ["art/p.png", "art/p.png", "art"]),
        ]);
    }
    for (stored, expected) in cases {
        link(&mut s, stored);
        assert_eq!(forms(&mut s), expected.map(|t| Ok(t.to_string())), "{stored}");
    }
    for stored in ["", " ", "\0", "a\0b.png", "two\nlines.png"] {
        link(&mut s, stored);
        assert!(forms(&mut s).iter().all(|r| r.is_err()), "{stored:?}: {:?}", forms(&mut s));
    }
    for stored in ["/", "//", r"\\", r"\\?\", r"\\?\UNC\", "C:", r"C:\", "C:q.png", "file:", "file:///", "/home/u/art/", "..", "é"] {
        link(&mut s, stored);
        for text in forms(&mut s).into_iter().flatten() {
            assert!(!text.is_empty(), "{stored:?}");
        }
    }
    if cfg!(unix) {
        s.doc_mut().unwrap().path = Some("/home/u/doc/book.designcraft".into());
        link(&mut s, "art/p.png");
        assert_eq!(forms(&mut s)[0].as_deref(), Ok("/home/u/doc/art/p.png"), "resolved against the document's folder");
    }
}

/// `assets` acts on the listed graphics alone, in one undo step, or on none of them.
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn a_list_of_graphics_is_updated_embedded_and_unembedded_as_one_step() {
    let dir = TempDir::new("asset-lists");
    let mut s = session(json!({}));
    let ids: Vec<AssetId> = ["a.png", "b.png", "c.png"]
        .iter()
        .zip(10u32..)
        .map(|(name, width)| {
            let path = dir.0.join(name);
            std::fs::write(&path, png(width, 10)).unwrap();
            set_age(&path, 60);
            s.execute("selection.set", &json!({"ids": []})).unwrap();
            placed(&mut s, json!({"path": path.to_string_lossy(), "x": width * 20, "y": 72}))
        })
        .collect();
    let [a, b, c] = [ids[0], ids[1], ids[2]];
    for (name, width) in [("a.png", 20), ("b.png", 21)] {
        std::fs::write(dir.0.join(name), png(width, 10)).unwrap();
        set_age(&dir.0.join(name), 30);
    }
    let statuses = |s: &mut Session| [a, b, c].map(|id| row(s, id)["status"].as_str().unwrap().to_string());
    assert_eq!(statuses(&mut s), ["modified", "modified", "ok"]);

    // Refused whole.
    let before = Arc::clone(&s.doc().unwrap().doc);
    for command in ["links.update", "links.embed", "links.unembed"] {
        for (params, why) in [
            (json!({"assets": [c.0, 999_999]}), "no such graphic"),
            (json!({"assets": []}), "empty"),
            (json!({"assets": a.0}), "list of ids"),
            (json!({"assets": [c.0], "asset": c.0}), "can't be given with"),
        ] {
            let e = error(&mut s, command, params);
            assert!(e.contains(why), "{command}: {e}");
        }
    }
    let e = error(&mut s, "links.embed", json!({"assets": [c.0, b.0]}));
    assert!(e.contains("b.png") && e.contains("has changed"), "{e}");
    assert!(Arc::ptr_eq(&before, &s.doc().unwrap().doc), "nothing changed");

    // Listed twice, and one that isn't modified.
    assert_eq!(s.execute("links.update", &json!({"assets": [a.0, a.0, c.0]})).unwrap()["updated"], 1);
    assert_eq!(statuses(&mut s), ["ok", "modified", "ok"]);
    s.execute("links.update", &json!({"assets": [a.0, b.0]})).unwrap();
    assert_eq!(statuses(&mut s), ["ok", "ok", "ok"]);

    s.execute("links.embed", &json!({"assets": [a.0, b.0]})).unwrap();
    assert_eq!(statuses(&mut s), ["embedded", "embedded", "ok"]);
    let e = error(&mut s, "links.pathText", json!({"asset": a.0, "form": "full"}));
    assert!(e.contains("has no file path"), "also with the link record Unembed uses: {e}");
    let r = s.execute("links.unembed", &json!({"assets": [b.0, a.0]})).unwrap();
    let linked: Vec<_> = r["paths"].as_array().unwrap().iter().map(|p| p["asset"].clone()).collect();
    assert_eq!(linked, [json!(b.0), json!(a.0)]);
    assert_eq!(statuses(&mut s), ["ok", "ok", "ok"]);
    s.execute("edit.undo", &json!({})).unwrap();
    assert_eq!(statuses(&mut s), ["embedded", "embedded", "ok"], "one step");
    s.execute("edit.undo", &json!({})).unwrap();
    assert_eq!(statuses(&mut s), ["ok", "ok", "ok"], "one step");
}

/// Go To reaches a graphic anchored in text by its item or its asset: the object itself where
/// its text shows, a frame of the story where it is overset. Relink and Unlink of that one
/// placement stay refused.
#[test]
fn go_to_reaches_graphics_in_text() {
    let mut s = session(json!({}));
    let words = "Before after and more words. ".repeat(40);
    let created = s.execute("frame.create", &json!({"rect": [72, 72, 200, 160], "content": "text", "text": words})).unwrap();
    let frame = ItemId(created["id"].as_u64().unwrap());
    let story = s.doc().unwrap().doc.item(frame).unwrap().text_frame().unwrap().story;
    let (shown, shown_asset) = place_bytes(&mut s, "shown.png", &png(10, 10));
    let (hidden, hidden_asset) = place_bytes(&mut s, "hidden.png", &png(12, 10));
    let end = s.doc().unwrap().doc.story(story).unwrap().text.len();
    s.execute("anchored.insert", &json!({"ids": [hidden.0], "story": story.0, "pos": end})).unwrap();
    s.execute("anchored.insert", &json!({"ids": [shown.0], "story": story.0, "pos": 7})).unwrap();

    let info = s.execute("links.info", &json!({"item": hidden.0})).unwrap();
    let used = &info["uses"][0];
    assert_eq!((&used["id"], &used["anchored"], &used["page"]), (&json!(hidden.0), &json!(true), &Value::Null), "{info}");
    assert!(used["anchoredIn"].as_str().is_some_and(|t| t.starts_with("Before after") && t.chars().count() <= 40), "{used}");

    for params in [json!({"item": shown.0}), json!({"asset": shown_asset.0})] {
        s.execute("selection.set", &json!({"ids": []})).unwrap();
        let r = s.execute("links.goTo", &params).unwrap();
        assert_eq!((&r["ids"], &r["frame"], r.get("overset")), (&json!([shown.0]), &json!(frame.0), None), "{r}");
        let st = s.doc().unwrap();
        let object = st.selection.anchored.and_then(|a| a.object(&st.doc)).map(|o| o.item.id);
        assert_eq!((object, st.selection.items.len()), (Some(shown), 0));
    }
    for params in [json!({"item": hidden.0}), json!({"asset": hidden_asset.0})] {
        s.execute("selection.set", &json!({"ids": []})).unwrap();
        let r = s.execute("links.goTo", &params).unwrap();
        assert_eq!((&r["ids"], &r["overset"]), (&json!([frame.0]), &json!(true)), "{r}");
        assert_eq!(s.doc().unwrap().selection.items, [frame]);
    }
    let selection = s.doc().unwrap().selection.clone();
    assert!(error(&mut s, "links.goTo", json!({"asset": 999_999})).contains("the graphic isn't placed"));
    assert_eq!(s.doc().unwrap().selection, selection);
    for command in ["links.relink", "links.unlink"] {
        assert!(error(&mut s, command, json!({"item": shown.0, "path": "x.png"})).contains("anchored in text"), "{command}");
    }
}
