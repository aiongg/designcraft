//! What the Links panel reads and runs: details, paths, metadata, lists of graphics, Go To.

use designcraft_doc::{Shape, SpreadRef};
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
    // Each reads the same on every system.
    let mut cases = vec![
        (r"C:\jobs\q.png", ["C:/jobs/q.png", r"C:\jobs\q.png", r"C:\jobs"]),
        (r"C:\q.png", ["C:/q.png", r"C:\q.png", r"C:\"]),
        (r"\\server\art\q.png", ["//server/art/q.png", r"\\server\art\q.png", r"\\server\art"]),
        // The long spelling of the two.
        (r"\\?\C:\jobs\q.png", ["C:/jobs/q.png", r"C:\jobs\q.png", r"C:\jobs"]),
        (r"\\?\unc\server\art\q.png", ["//server/art/q.png", r"\\server\art\q.png", r"\\server\art"]),
        // What only means something as it is written stays so in every form.
        (r"\\?\Volume{12}\q.png", [r"\\?\Volume{12}\q.png", r"\\?\Volume{12}\q.png", r"\\?\Volume{12}\"]),
        (r"\\?\Volume{12}\art\q.png", [r"\\?\Volume{12}\art\q.png", r"\\?\Volume{12}\art\q.png", r"\\?\Volume{12}\art"]),
        (r"C:art\q.png", [r"C:art\q.png", r"C:art\q.png", "C:art"]),
        ("file://host/art/q.png", ["file://host/art/q.png", "file://host/art/q.png", "file://host/art"]),
        (r"https://host/art\q.png", [r"https://host/art\q.png", r"https://host/art\q.png", "https://host/art"]),
        // Relative, in a document that isn't saved.
        (r"art\p.png", ["art/p.png", r"art\p.png", "art"]),
    ];
    if cfg!(unix) {
        cases.extend([
            ("/home/u/art/p.png", ["/home/u/art/p.png", "/home/u/art/p.png", "/home/u/art"]),
            ("/p.png", ["/p.png", "/p.png", "/"]),
            // A `\` is part of a name here.
            (r"/home/u/a\b.png", [r"/home/u/a\b.png", r"/home/u/a\b.png", "/home/u"]),
            // As imported documents store them.
            ("file:///home/u/my%20art/p.png", ["/home/u/my art/p.png", "/home/u/my art/p.png", "/home/u/my art"]),
            ("file:///C:/jobs/q.png", ["C:/jobs/q.png", r"C:\jobs\q.png", r"C:\jobs"]),
            ("art/p.png", ["art/p.png", "art/p.png", "art"]),
        ]);
    }
    for (stored, expected) in cases {
        link(&mut s, stored);
        assert_eq!(forms(&mut s), expected.map(|t| Ok(t.to_string())), "{stored}");
    }
    link(&mut s, "C:q.png");
    let [full, _, folder] = forms(&mut s);
    assert_eq!(full.as_deref(), Ok("C:q.png"));
    assert!(folder.is_err_and(|e| e.contains("names no folder")));
    for stored in ["", " ", "\0", "a\0b.png", "two\nlines.png"] {
        link(&mut s, stored);
        assert!(forms(&mut s).iter().all(|r| r.is_err()), "{stored:?}: {:?}", forms(&mut s));
    }
    for stored in [
        "/",
        "//",
        r"\\",
        r"\\?\",
        r"\\?\UNC\",
        r"\\?\a",
        r"\\.\",
        r"\\.\COM1",
        "C:",
        r"C:\",
        "file:",
        "file:///",
        "file://host",
        "/home/u/art/",
        "..",
        "é",
    ] {
        link(&mut s, stored);
        for text in forms(&mut s).into_iter().flatten() {
            assert!(!text.is_empty(), "{stored:?}");
        }
    }
    if cfg!(unix) {
        s.doc_mut().unwrap().path = Some("/home/u/doc/book.designcraft".into());
        for relative in ["art/p.png", r"art\p.png"] {
            link(&mut s, relative);
            assert_eq!(forms(&mut s)[0].as_deref(), Ok("/home/u/doc/art/p.png"), "resolved against the document's folder");
        }
        link(&mut s, "../art/p.png");
        assert_eq!(forms(&mut s)[0].as_deref(), Ok("/home/u/art/p.png"), "out of the document's folder");
    }
    if cfg!(windows) {
        s.doc_mut().unwrap().path = Some(r"C:\jobs\book.designcraft".into());
        link(&mut s, r"C:art\q.png");
        assert_eq!(forms(&mut s), ["C:/jobs/art/q.png", r"C:\jobs\art\q.png", r"C:\jobs\art"].map(|t| Ok(t.to_string())), "the document's drive");
        link(&mut s, r"D:art\q.png");
        assert_eq!(forms(&mut s), [r"D:art\q.png", r"D:art\q.png", "D:art"].map(|t| Ok(t.to_string())), "another drive");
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
            // Null is not given: the list alone counts, and is refused for what it holds.
            (json!({"assets": [999_999], "asset": null}), "no such graphic"),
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

    s.execute("links.embed", &json!({"assets": [a.0, b.0], "asset": null})).unwrap();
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

/// `links.update` with graphics and text files listed together reloads those in one undo step, or
/// changes nothing: when the lists don't name links, and when one of the files can't be read.
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn listed_graphics_and_text_files_update_together_or_not_at_all() {
    let dir = TempDir::new("update-lists");
    let at = |name: &str| dir.0.join(name);
    let mut s = session(json!({}));
    let [a, b] = [("a.png", 10), ("b.png", 11)].map(|(name, width)| {
        std::fs::write(at(name), png(width, 10)).unwrap();
        set_age(&at(name), 60);
        s.doc_mut().unwrap().selection = Default::default();
        placed(&mut s, json!({"path": at(name).to_string_lossy()})).0
    });
    let [t, u] = ["t.txt", "u.txt"].map(|name| {
        std::fs::write(at(name), "Old").unwrap();
        s.doc_mut().unwrap().selection = Default::default();
        let r = s.execute("file.place", &json!({"path": at(name).to_string_lossy(), "link": true, "rect": [72, 72, 200, 200]})).unwrap();
        r["story"].as_u64().unwrap()
    });
    let plain = s.execute("frame.create", &json!({"rect": [300, 72, 400, 200], "content": "text", "text": "Typed"})).unwrap()["story"].clone();
    std::fs::write(at("a.png"), png(20, 10)).unwrap();
    set_age(&at("a.png"), 30);
    std::fs::write(at("t.txt"), "New text").unwrap();
    std::fs::write(at("b.png"), "not a picture").unwrap();
    std::fs::File::create(at("u.txt")).unwrap().set_len(MAX_TEXT_LINK_BYTES + 1).unwrap();
    let text = |s: &Session, id: u64| s.doc().unwrap().doc.story(StoryId(id)).unwrap().text.clone();
    let width = |s: &Session, id: u64| asset_of(s, AssetId(id)).pixels.unwrap().0;

    let before = Arc::clone(&s.doc().unwrap().doc);
    let steps = s.doc().unwrap().history.undo.len();
    for (params, why) in [
        (json!({"assets": [a, 999_999], "stories": [t]}), "no such graphic"),
        (json!({"assets": [a], "stories": [t, 999_999]}), "no such story"),
        (json!({"assets": [a], "stories": [t, plain]}), "isn't linked"),
        (json!({"asset": 999_999}), "no such graphic"),
        (json!({"story": 999_999}), "no such story"),
        (json!({"story": plain}), "isn't linked"),
        (json!({"asset": a, "story": 999_999}), "no such story"),
        (json!({"stories": []}), "empty"),
        (json!({"stories": t}), "list of ids"),
        (json!({"assets": [a], "stories": ["t"]}), "list of ids"),
        (json!({"stories": [t], "asset": a}), "can't be given with"),
        (json!({"stories": [t], "story": t}), "can't be given with"),
        // Not taken for "every link".
        (json!({"asset": "a"}), "integer id"),
        (json!({"story": -1}), "integer id"),
        // One of the files can't be read.
        (json!({"assets": [a, b], "stories": [t]}), ""),
        (json!({"assets": [a], "stories": [t, u]}), ""),
    ] {
        let e = error(&mut s, "links.update", params.clone());
        assert!(e.contains(why), "{params}: {e}");
        let st = s.doc().unwrap();
        assert!(Arc::ptr_eq(&before, &st.doc) && st.history.undo.len() == steps, "{params} changed something");
    }

    let r = s.execute("links.update", &json!({"assets": [a, a], "stories": [t, t], "asset": null, "story": null})).unwrap();
    assert_eq!((&r["updated"], s.doc().unwrap().history.undo.len()), (&json!(2), steps + 1), "each once, in one step");
    assert_eq!((width(&s, a), text(&s, t).as_str()), (20, "New text"));
    assert_eq!((width(&s, b), text(&s, u).as_str()), (11, "Old"), "only what is listed");
    s.execute("edit.undo", &json!({})).unwrap();
    assert_eq!((width(&s, a), text(&s, t).as_str()), (10, "Old"));
}

/// A null id isn't given, in each command that takes one; anything else that is no id is refused.
#[test]
fn a_null_id_is_not_given() {
    let mut s = session(json!({}));
    let id = place_bytes(&mut s, "p.png", &png(10, 10)).1;
    for command in ["links.info", "links.goTo", "links.metadata"] {
        s.execute(command, &json!({"asset": id.0, "item": null})).unwrap();
        let e = error(&mut s, command, json!({"asset": null, "item": null}));
        assert!(e.contains("give exactly one"), "{command}: {e}");
        let e = error(&mut s, command, json!({"asset": id.0, "item": "p"}));
        assert!(e.contains("integer id"), "{command}: {e}");
    }
    s.execute("links.info", &json!({"asset": id.0, "story": null})).unwrap();
    for command in ["links.embed", "links.unembed"] {
        let e = error(&mut s, command, json!({"asset": null, "assets": null}));
        assert!(e.contains("missing asset"), "{command}: {e}");
    }
    let missing = json!({"extension": "tif", "assets": null});
    assert_eq!(s.execute("links.relinkFolder", &missing).unwrap()["relinked"], 0);
    assert!(error(&mut s, "links.relinkFolder", json!({"extension": "tif", "assets": id.0})).contains("list of ids"));
}

/// An Unembed that can't write one of its files takes back those it wrote for the others, and
/// leaves alone a file it found there with the right bytes.
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn a_failed_unembed_leaves_no_files_behind() {
    let dir = TempDir::new("unembed-partly");
    let mut s = session(json!({}));
    let ids = [("there.png", 10), ("new.png", 11), ("bad.png", 12)].map(|(name, width)| place_bytes(&mut s, name, &png(width, 10)).1);
    std::fs::write(dir.0.join("there.png"), png(10, 10)).unwrap();
    s.edit(|d, _| {
        // Longer than any file system takes.
        Arc::make_mut(d.assets.get_mut(&ids[2]).unwrap()).name = format!("{}.png", "x".repeat(4000));
        Ok(())
    })
    .unwrap();
    let before = Arc::clone(&s.doc().unwrap().doc);
    let list: Vec<u64> = ids.iter().map(|id| id.0).collect();
    let params = |list: &[u64]| json!({"assets": list, "dir": dir.0.to_string_lossy()});
    let files = || {
        let mut names: Vec<_> = std::fs::read_dir(&dir.0).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
        names.sort();
        names
    };
    s.execute("links.unembed", &params(&list)).unwrap_err();
    assert!(Arc::ptr_eq(&before, &s.doc().unwrap().doc));
    assert_eq!(files(), ["there.png"]);
    s.execute("links.unembed", &params(&list[..2])).unwrap();
    assert_eq!(files(), ["new.png", "there.png"], "kept once it succeeds");
}

/// A link has its name whatever it leads to: Unembed neither writes through one nor takes it for
/// a file it wrote, also when it leads nowhere or to the same bytes.
#[cfg(unix)]
#[test]
fn unembed_leaves_links_in_the_folder_alone() {
    use std::os::unix::fs::symlink;
    let dir = TempDir::new("unembed-links");
    let folder = dir.0.join("folder");
    std::fs::create_dir(&folder).unwrap();
    let mut s = session(json!({}));
    let ids = [("nowhere.png", 10), ("other.png", 11), ("bad.png", 12)].map(|(name, width)| place_bytes(&mut s, name, &png(width, 10)).1);
    s.edit(|d, _| {
        // Longer than any file system takes.
        Arc::make_mut(d.assets.get_mut(&ids[2]).unwrap()).name = format!("{}.png", "x".repeat(4000));
        Ok(())
    })
    .unwrap();
    std::fs::write(dir.0.join("other"), png(20, 10)).unwrap();
    symlink(dir.0.join("nothing"), folder.join("nowhere.png")).unwrap();
    symlink(dir.0.join("other"), folder.join("other.png")).unwrap();
    let names = |dir: &Path| {
        let mut names: Vec<_> = std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
        names.sort();
        names
    };
    let params = |ids: &[AssetId]| json!({"assets": ids.iter().map(|id| id.0).collect::<Vec<_>>(), "dir": folder.to_string_lossy()});
    s.execute("links.unembed", &params(&ids)).unwrap_err();
    assert_eq!(names(&folder), ["nowhere.png", "other.png"], "the links stay when it fails");
    s.execute("links.unembed", &params(&ids[..2])).unwrap();
    assert_eq!(names(&folder), ["nowhere-1.png", "nowhere.png", "other-1.png", "other.png"]);
    assert_eq!(names(&dir.0), ["folder", "other"], "nothing is written through a link");
    assert_eq!(std::fs::read(dir.0.join("other")).unwrap(), png(20, 10));

    // Put there by someone else while the command ran.
    let bytes = Arc::new(png(20, 10));
    drop(CreatedFiles(vec![(folder.join("other.png"), bytes)]));
    assert!(names(&folder).contains(&"other.png".to_string()));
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
    for (command, params) in [("links.relink", json!({"item": shown.0, "path": "x.png"})), ("links.unlink", json!({"item": shown.0}))] {
        assert!(error(&mut s, command, params).contains("anchored in text"), "{command}");
    }
}

/// A graphic in a table cell or a footnote shows like one in the story's own text: `links.list`
/// gives its page and `links.info` its use, and Go To reaches it. That holds through a frame that
/// is itself anchored there, whose own place in the text decides whether it is overset. The
/// picture of a graphic cell is no item: it has no id, and Go To selects the frame showing it.
#[test]
fn graphics_in_cells_and_footnotes_are_placements_too() {
    let mut s = session(json!({"pages": 2, "facingPages": false}));
    let created = s.execute("frame.create", &json!({"spread": 1, "rect": [36, 36, 400, 500], "content": "text"})).unwrap();
    let (frame, story) = (ItemId(created["id"].as_u64().unwrap()), created["story"].as_u64().unwrap());
    s.execute("text.insert", &json!({"text": "Intro"})).unwrap();
    let table = s.execute("table.insert", &json!({"rows": 1, "cols": 3})).unwrap()["table"].as_u64().unwrap();
    let picture = json!({"story": story, "table": table, "row": 0, "col": 2, "base64": super::super::super::file::base64_encode(&png(14, 10)), "name": "cell.png"});
    let picture = AssetId(s.execute("table.placeGraphic", &picture).unwrap()["asset"].as_u64().unwrap());
    let anchor = |s: &mut Session, id: ItemId, text: Value| {
        let mut params = text;
        params["ids"] = json!([id.0]);
        params["pos"] = json!(0);
        s.execute("anchored.insert", &params).unwrap();
    };
    let cell = |col: usize| json!({"story": story, "table": table, "row": 0, "col": col});
    let (in_cell, _) = place_bytes(&mut s, "in-cell.png", &png(10, 10));
    anchor(&mut s, in_cell, cell(0));

    // In a frame anchored in the next cell.
    let inner = s.execute("frame.create", &json!({"spread": 0, "rect": [36, 36, 96, 96], "content": "text", "text": "Inner"})).unwrap();
    let (inner, inner_story) = (ItemId(inner["id"].as_u64().unwrap()), inner["story"].clone());
    let (nested, _) = place_bytes(&mut s, "nested.png", &png(11, 10));
    anchor(&mut s, nested, json!({"story": inner_story}));
    anchor(&mut s, inner, cell(1));

    // In a footnote.
    let (noted, noted_asset) = place_bytes(&mut s, "noted.png", &png(12, 10));
    s.edit(|d, _| {
        let loc = d.find(noted).unwrap();
        let item = (*d.spread_mut(loc.spread).unwrap().items.remove(loc.path[0])).clone();
        let st = d.story_mut(StoryId(story)).unwrap();
        let note = st.insert_note(5, "Note", Default::default()).unwrap();
        let note = st.notes.iter_mut().find(|n| n.id == note).unwrap();
        Arc::make_mut(note).text.insert_object(0, designcraft_doc::AnchoredObject::new(item, Default::default()));
        Ok(())
    })
    .unwrap();

    for id in [in_cell, nested, noted] {
        let info = s.execute("links.info", &json!({"item": id.0})).unwrap();
        let used = &info["uses"][0];
        assert_eq!((&used["id"], &used["page"], &used["anchored"]), (&json!(id.0), &json!("2"), &json!(true)), "{info}");
        let r = s.execute("links.goTo", &json!({"item": id.0})).unwrap();
        assert!(r.get("overset").is_none(), "{r}");
        assert_eq!(if id == in_cell { &r["frame"] } else { &r["ids"][0] }, &json!(frame.0), "{r}");
    }
    let r = s.execute("links.goTo", &json!({"asset": noted_asset.0})).unwrap();
    assert_eq!(r["ids"], json!([frame.0]));

    let used = row(&mut s, picture)["uses"][0].clone();
    assert_eq!((&used["id"], &used["page"], &used["cell"]), (&Value::Null, &json!("2"), &cell(2)), "{used}");
    assert!(used["ppi"].as_f64().is_some_and(|ppi| ppi > 0.0), "{used}");
    assert_eq!(s.execute("links.goTo", &json!({"asset": picture.0})).unwrap()["ids"], json!([frame.0]));

    // Too low for the table and its footnote's line: nothing of it is laid out.
    s.edit(|d, _| {
        let st = d.story_mut(StoryId(story)).unwrap();
        st.insert(0, &"Before it all. ".repeat(900));
        Ok(())
    })
    .unwrap();
    for id in [in_cell, nested, noted] {
        let r = s.execute("links.goTo", &json!({"item": id.0})).unwrap();
        assert_eq!((&r["ids"], &r["overset"]), (&json!([frame.0]), &json!(true)), "{r}");
    }
    let r = s.execute("links.goTo", &json!({"asset": picture.0})).unwrap();
    assert_eq!((&r["ids"], &r["overset"]), (&json!([frame.0]), &json!(true)), "{r}");
}

/// A graphic that isn't laid out has the size it would show at, which the group it is anchored in
/// takes part in.
#[test]
fn an_overset_graphic_keeps_the_scale_of_its_group() {
    use designcraft_doc::{AnchoredObject, Item, Shape};
    let mut uses = Vec::new();
    for overset in [true, false] {
        let mut s = session(json!({}));
        let text = "Before after and more words. ".repeat(40);
        let created = s.execute("frame.create", &json!({"rect": [72, 72, 200, 160], "content": "text", "text": text})).unwrap();
        let story = StoryId(created["story"].as_u64().unwrap());
        let (id, asset) = place_bytes(&mut s, "dot.png", &png(50, 50));
        assert_eq!(row(&mut s, asset)["uses"][0]["ppi"], 100.0);
        s.edit(|d, _| {
            let item = d.take_item(id)?;
            let mut group = Item::new(ItemId(d.alloc()), item.layer, Shape::Group, Default::default());
            group.xf = Affine::scale(0.5);
            group.content = Content::Group { items: vec![item] };
            let st = d.story_mut(story).unwrap();
            let at = if overset { st.text.len() } else { 0 };
            st.insert_object(at, AnchoredObject::new(group, Default::default()));
            Ok(())
        })
        .unwrap();
        let used = row(&mut s, asset)["uses"][0].clone();
        assert_eq!((used["page"].is_null(), &used["ppi"]), (overset, &json!(200.0)), "{used}");
        uses.push(used);
    }
    let scale = |u: &Value| u["scale"][0].as_f64().unwrap();
    assert!((scale(&uses[0]) - scale(&uses[1])).abs() < 1e-9, "{uses:?}");
}

/// A graphic in an endnote is a placement that no frame lays out: it is listed without a page,
/// and Go To selects a frame of the story with the endnote, by its asset as by its item.
#[test]
fn a_graphic_in_an_endnote_is_a_placement_without_a_page() {
    let mut s = session(json!({}));
    let created = s.execute("frame.create", &json!({"rect": [72, 72, 200, 160], "content": "text", "text": "Words"})).unwrap();
    let (frame, story) = (&created["id"], StoryId(created["story"].as_u64().unwrap()));
    let (id, asset) = place_bytes(&mut s, "noted.png", &png(10, 10));
    s.edit(|d, _| {
        let item = (*d.take_item(id)?).clone();
        let st = d.story_mut(story).unwrap();
        let note = st.insert_endnote(5, "Note", Default::default()).unwrap();
        st.endnote_mut(note).unwrap().text.insert_object(0, designcraft_doc::AnchoredObject::new(item, Default::default()));
        Ok(())
    })
    .unwrap();
    let uses = row(&mut s, asset)["uses"].clone();
    assert_eq!((&uses[0]["id"], &uses[0]["page"], &uses[0]["anchored"]), (&json!(id.0), &Value::Null, &json!(true)), "{uses}");
    for params in [json!({"asset": asset.0}), json!({"item": id.0})] {
        let r = s.execute("links.goTo", &params).unwrap();
        assert_eq!((&r["ids"], &r["overset"]), (&json!([frame]), &json!(true)), "{params}: {r}");
    }
}

/// A graphic placed from `bytes` written to `name` in `dir`, its link checked.
#[cfg(not(target_arch = "wasm32"))]
fn place_file(s: &mut Session, dir: &TempDir, name: &str, bytes: &[u8]) -> (ItemId, AssetId) {
    let path = dir.0.join(name);
    std::fs::write(&path, bytes).unwrap();
    set_age(&path, 60);
    s.execute("selection.set", &json!({"ids": []})).unwrap();
    let r = s.execute("file.place", &json!({"path": path.to_string_lossy(), "x": 72, "y": 72})).unwrap();
    crate::cmd::native_links::wait(s);
    (ItemId(r["id"].as_u64().unwrap()), AssetId(r["asset"].as_u64().unwrap()))
}

#[cfg(not(target_arch = "wasm32"))]
fn undo_steps(s: &Session) -> usize {
    s.doc().unwrap().history.undo.len()
}

#[cfg(not(target_arch = "wasm32"))]
fn width(s: &Session, id: AssetId) -> u32 {
    asset_of(s, id).pixels.unwrap().0
}

/// The text frame's own bounds are on the left page; its group moves it onto the right one, where its text and the
/// graphic anchored in it show.
#[test]
fn a_graphic_anchored_in_a_frame_of_a_moved_group_is_on_the_page_it_shows_on() {
    let mut s = session(json!({"pages": 3, "facingPages": true}));
    let created = s.execute("frame.create", &json!({"rect": [72, 72, 300, 300], "content": "text", "text": "Words before and after."})).unwrap();
    let (frame, story) = (ItemId(created["id"].as_u64().unwrap()), created["story"].as_u64().unwrap());
    let (dot, asset) = place_bytes(&mut s, "dot.png", &png(10, 10));
    s.execute("anchored.insert", &json!({"ids": [dot.0], "story": story, "pos": 5})).unwrap();
    s.edit(|d, _| {
        let mut host = (*d.take_item(frame)?).clone();
        let (left, right) = {
            let spread = &d.spreads[1];
            assert_eq!(spread.pages.len(), 2, "the test needs a two-page spread");
            (spread.pages[0].clone(), spread.pages[1].clone())
        };
        let centre = host.bounds().center().x;
        host.xf = Affine::translate((left.x + left.width / 2.0 - centre, 0.0)) * host.xf;
        let mut group = Item::new(ItemId(d.alloc()), host.layer, Shape::Group, Default::default());
        group.xf = Affine::translate((right.x - left.x, 0.0));
        group.content = Content::Group { items: vec![Arc::new(host)] };
        d.spread_mut(SpreadRef::Doc(1)).unwrap().items.push(Arc::new(group));
        Ok(())
    })
    .unwrap();
    let used = row(&mut s, asset)["uses"][0].clone();
    assert_eq!((&used["anchored"], &used["pageIndex"]), (&json!(true), &json!(2)), "{used}");
    assert!(used.get("pasteboard").is_none(), "{used}");
}

/// Modified, missing and embedded graphics in one list: Update takes the modified one in one step that undo and redo
/// carry whole; Embed takes all or none.
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn a_mixed_list_updates_the_modified_one_and_embeds_all_or_none() {
    let dir = TempDir::new("mixed");
    let mut s = session(json!({}));
    let (_, changed) = place_file(&mut s, &dir, "changed.png", &png(10, 10));
    let (_, gone) = place_file(&mut s, &dir, "gone.png", &png(11, 10));
    let (_, fine) = place_file(&mut s, &dir, "fine.png", &png(12, 10));
    let (_, embedded) = place_bytes(&mut s, "embedded.png", &png(13, 10));
    std::fs::write(dir.0.join("changed.png"), png(20, 10)).unwrap();
    std::fs::remove_file(dir.0.join("gone.png")).unwrap();
    let list = json!({"assets": [embedded.0, gone.0, changed.0, fine.0]});
    let steps = undo_steps(&s);

    let r = s.execute("links.update", &list).unwrap();
    assert_eq!((&r["updated"], undo_steps(&s)), (&json!(1), steps + 1), "{r}");
    assert_eq!([changed, gone, fine, embedded].map(|id| width(&s, id)), [20, 11, 12, 13]);
    s.execute("edit.undo", &json!({})).unwrap();
    assert_eq!(width(&s, changed), 10);
    s.execute("edit.redo", &json!({})).unwrap();
    assert_eq!(width(&s, changed), 20);

    let before = Arc::clone(&s.doc().unwrap().doc);
    let steps = undo_steps(&s);
    let e = s.execute("links.embed", &json!({"assets": [fine.0, gone.0]})).unwrap_err().to_string();
    assert!(e.contains("gone.png") && e.contains("missing"), "{e}");
    assert!(Arc::ptr_eq(&before, &s.doc().unwrap().doc) && undo_steps(&s) == steps, "nothing was embedded");
}

/// Two graphics of one name go into the folder as two files; doing it again after an undo writes no third.
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn unembed_gives_graphics_of_one_name_a_file_each_and_reuses_them() {
    let dir = TempDir::new("same-name");
    let mut s = session(json!({}));
    let ids = [10, 11].map(|w| place_bytes(&mut s, "a.png", &png(w, 10)).1);
    assert_ne!(ids[0], ids[1]);
    let params = json!({"assets": [ids[0].0, ids[1].0], "dir": dir.0.to_string_lossy()});
    let steps = undo_steps(&s);
    for round in ["first", "again"] {
        let r = s.execute("links.unembed", &params).unwrap();
        for (at, w) in [10, 11].into_iter().enumerate() {
            let path = r["paths"][at]["path"].as_str().unwrap();
            assert_eq!(std::fs::read(path).unwrap(), png(w, 10), "{round}: {path}");
            assert_eq!(row(&mut s, ids[at])["status"], "ok", "{round}");
        }
        assert_eq!(std::fs::read_dir(&dir.0).unwrap().count(), 2, "{round}");
        assert_eq!(undo_steps(&s), steps + 1, "{round}");
        s.execute("edit.undo", &json!({})).unwrap();
        assert!(ids.iter().all(|id| asset_of(&s, *id).storage == Storage::Embedded), "{round}");
    }
}

/// The picture of a table cell shares its graphic with an object on the page: both are uses, and Unlink of the object
/// leaves the cell's picture linked.
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn unlinking_an_object_leaves_a_cell_picture_of_the_same_graphic_linked() {
    let dir = TempDir::new("cell-shared");
    let mut s = session(json!({}));
    let created = s.execute("frame.create", &json!({"rect": [36, 36, 400, 300], "content": "text"})).unwrap();
    let story = created["story"].as_u64().unwrap();
    s.execute("text.insert", &json!({"text": "Intro"})).unwrap();
    let table = s.execute("table.insert", &json!({"rows": 1, "cols": 2})).unwrap()["table"].as_u64().unwrap();
    let base64 = super::super::super::file::base64_encode(&png(14, 10));
    s.execute("table.placeGraphic", &json!({"story": story, "table": table, "row": 0, "col": 1, "base64": base64, "name": "cell.png"})).unwrap();
    let (item, asset) = place_file(&mut s, &dir, "shared.png", &png(10, 10));
    s.edit(|d, _| {
        let st = d.story_mut(StoryId(story)).unwrap();
        let cells = &mut Arc::make_mut(st.tables.get_mut(&table).unwrap()).cells;
        cells.iter_mut().find_map(|c| c.graphic.as_mut()).unwrap().asset = asset;
        Ok(())
    })
    .unwrap();
    let uses = row(&mut s, asset)["uses"].clone();
    let ids: Vec<&Value> = uses.as_array().unwrap().iter().map(|u| &u["id"]).collect();
    assert_eq!(ids, [&json!(item.0), &Value::Null], "{uses}");

    let steps = undo_steps(&s);
    let own = AssetId(s.execute("links.unlink", &json!({"item": item.0})).unwrap()["asset"].as_u64().unwrap());
    assert_eq!(undo_steps(&s), steps + 1);
    assert_ne!(own, asset);
    assert!(asset_of(&s, own).link.is_none() && asset_of(&s, asset).link.is_some());
    let left = row(&mut s, asset)["uses"].clone();
    assert!(left.as_array().unwrap().len() == 1 && left[0]["id"].is_null(), "{left}");
    s.execute("edit.undo", &json!({})).unwrap();
    assert_eq!(row(&mut s, asset)["uses"].as_array().unwrap().len(), 2);
}

/// What the bytes say follows them through an update that changes the kind of file, and back through undo.
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn details_follow_the_bytes_through_update_and_undo() {
    let cmyk = export("file.exportJpeg", json!({"ppi": 300, "colorSpace": "cmyk"}));
    let dir = TempDir::new("details");
    let mut s = session(json!({}));
    let (_, id) = place_file(&mut s, &dir, "photo.png", &png(10, 10));
    let said = |s: &mut Session| {
        let info = s.execute("links.info", &json!({"asset": id.0})).unwrap();
        ["type", "colorSpace", "actualPpi"].map(|key| info[key].clone())
    };
    let first = said(&mut s);
    assert_eq!(first, [json!("PNG"), json!("RGB"), Value::Null]);
    std::fs::write(dir.0.join("photo.png"), &cmyk).unwrap();
    assert_eq!(said(&mut s), first, "the document's bytes, not the file's newer ones");
    s.execute("links.update", &json!({"asset": id.0})).unwrap();
    assert_eq!(said(&mut s), [json!("JPEG"), json!("CMYK"), json!([300.0, 300.0])]);
    s.execute("edit.undo", &json!({})).unwrap();
    assert_eq!(said(&mut s), first);
}
