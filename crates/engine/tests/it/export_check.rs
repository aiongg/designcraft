//! `file.exportCheck`: what it finds before an export, and that it is what the export then does.

use std::path::Path;
use std::sync::Arc;

use designcraft_engine::Session;
use serde_json::{Value, json};

/// A document of single pages, with a bleed.
fn session(pages: usize) -> Session {
    let mut s = Session::new();
    s.execute("file.new", &json!({"pages": pages, "facingPages": false})).unwrap();
    s.execute("layout.documentSetup", &json!({"bleed": 9})).unwrap();
    s
}

/// A picture file `width` pixels wide, too large for the document to keep a copy of. Another width is another size.
fn picture(path: &Path, width: u32) {
    let (w, h) = (width, 60u32);
    let pixels = (0..w * h).flat_map(|i| [(i % 251) as u8, (i % 13) as u8, 90, 255]).collect();
    let mut png = designcraft_render::Rendered { width: w, height: h, pixels }.to_png();
    png.resize(100_000 + w as usize, 0);
    std::fs::write(path, png).unwrap();
}

/// The file `path` placed 72 pt wide on the first page.
fn place(s: &mut Session, path: &Path) {
    s.execute("file.place", &json!({"path": path.to_string_lossy(), "x": 36, "y": 36, "width": 72})).unwrap();
}

fn check(s: &mut Session, params: &Value) -> Value {
    s.execute("file.exportCheck", params).unwrap()
}

/// The severity of each item about `id`, in order.
fn about(r: &Value, id: &str) -> Vec<String> {
    r["items"].as_array().unwrap().iter().filter(|i| i["id"] == id).map(|i| i["severity"].as_str().unwrap().to_owned()).collect()
}

fn item(r: &Value, id: &str) -> Value {
    r["items"].as_array().unwrap().iter().find(|i| i["id"] == id).unwrap_or_else(|| panic!("no {id} in {r}")).clone()
}

/// Options merged one level deep, as the dialog sets an action's.
fn with(params: &Value, more: &Value) -> Value {
    let mut out = params.clone();
    for (k, v) in more.as_object().unwrap() {
        match (out[k].as_object_mut(), v.as_object()) {
            (Some(old), Some(new)) => old.extend(new.clone()),
            _ => out[k] = v.clone(),
        }
    }
    out
}

#[test]
fn the_print_check_finds_links_and_bleed_and_forgets_them_once_fixed() {
    let dir = tempfile::tempdir().unwrap();
    let [gone, changed, good] = ["gone.png", "changed.png", "good.png"].map(|n| dir.path().join(n));
    let mut s = session(2);
    for (i, path) in [&gone, &changed, &good].into_iter().enumerate() {
        picture(path, 60 + 10 * i as u32);
        place(&mut s, path);
    }
    s.execute("layout.documentSetup", &json!({"bleed": 0})).unwrap();
    std::fs::remove_file(&gone).unwrap();
    picture(&changed, 200);

    let commercial = json!({"preset": "Commercial Printing"});
    let r = check(&mut s, &commercial);
    assert_eq!((&r["workflow"], &r["inferred"], &r["ready"]), (&json!("print"), &json!(true), &json!(false)));
    assert_eq!(item(&r, "links.missing")["count"], 1);
    assert_eq!(
        (about(&r, "links.missing"), about(&r, "links.modified"), about(&r, "bleed.none")),
        (vec!["error".to_owned()], vec!["warning".to_owned()], vec!["warning".to_owned()])
    );
    let order: Vec<Value> = r["items"].as_array().unwrap().iter().map(|i| i["severity"].clone()).collect();
    assert!(order.is_sorted_by_key(|s| ["error", "warning", "info"].iter().position(|x| s == x)), "the worst first: {order:?}");
    // A page without the images has nothing wrong with its links.
    let second = check(&mut s, &with(&commercial, &json!({"pages": "2"})));
    assert!(about(&second, "links.missing").is_empty() && about(&second, "links.modified").is_empty(), "{second}");

    let action = item(&r, "links.modified")["action"].clone();
    assert_eq!(s.execute(action["command"].as_str().unwrap(), &action["params"]).unwrap()["updated"], 1);
    picture(&gone, 60);
    s.execute("layout.documentSetup", &json!({"bleed": 9})).unwrap();
    let r = check(&mut s, &commercial);
    for id in ["links.missing", "links.modified", "bleed.none"] {
        assert!(about(&r, id).is_empty(), "{id} is fixed: {r}");
    }
    assert_eq!(r["ready"], true);
}

/// It reads the document only: nothing to undo or save, and nothing written.
#[test]
fn a_check_changes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let image = dir.path().join("a.png");
    picture(&image, 90);
    let mut s = session(1);
    place(&mut s, &image);
    s.execute("file.saveAs", &json!({"path": dir.path().join("a.designcraft").to_string_lossy()})).unwrap();
    let files = || std::fs::read_dir(dir.path()).unwrap().count();
    let (doc, journal, written) = (Arc::clone(&s.active().unwrap().doc), s.journal.len(), files());
    for workflow in ["print", "screen", "review"] {
        check(&mut s, &json!({"workflow": workflow, "estimate": true, "path": dir.path().join("a.pdf").to_string_lossy()}));
    }
    let now = s.active().unwrap();
    assert!(Arc::ptr_eq(&doc, &now.doc) && !now.is_dirty());
    assert_eq!((s.journal.len(), files()), (journal, written));
}

#[test]
fn the_workflow_follows_the_options_unless_it_is_given() {
    let mut s = session(1);
    let small = json!({"color": {"downsample": "average", "ppi": 150}, "gray": {"downsample": "average", "ppi": 72}});
    for (params, workflow) in [
        (json!({}), "print"),
        (json!({"preset": "Screen and Email"}), "screen"),
        (json!({"preset": "Screen and Email", "standard": "x4", "output": null}), "print"),
        (json!({"preset": "Screen and Email", "marks": {"crop": true}}), "print"),
        (json!({"compression": small}), "screen"),
        (json!({"compression": with(&small, &json!({"gray": {"downsample": "none"}}))}), "print"),
        (json!({"preset": "review copy"}), "review"),
        (json!({"preset": "PDF/X-4"}), "print"),
    ] {
        let r = check(&mut s, &params);
        assert_eq!((&r["workflow"], &r["inferred"]), (&json!(workflow), &json!(true)), "{params}");
        let r = check(&mut s, &with(&params, &json!({"workflow": "review"})));
        assert_eq!((&r["workflow"], &r["inferred"]), (&json!("review"), &json!(false)), "{params}");
    }
    for bad in [json!("fax"), json!(1), json!(["print"]), json!("")] {
        let e = s.execute("file.exportCheck", &json!({"workflow": bad})).unwrap_err().to_string();
        assert!(e.contains("workflow must be print, screen or review"), "{e}");
    }
}

/// The counts and the size are those of the file the same options write.
#[test]
fn the_screen_check_says_what_the_file_holds() {
    let dir = tempfile::tempdir().unwrap();
    let image = dir.path().join("photo.png");
    picture(&image, 600);
    let mut s = session(3);
    place(&mut s, &image);
    let url = |s: &mut Session, spread: usize| {
        let rect = json!({"spread": {"kind": "doc", "index": spread}, "rect": [36, 200, 200, 300], "content": "unassigned"});
        let id = s.execute("frame.create", &rect).unwrap()["id"].clone();
        s.execute("hyperlink.create", &json!({"url": "https://example.com", "ids": [id]})).unwrap();
    };
    url(&mut s, 0);
    url(&mut s, 2);
    for page in 1..=3 {
        s.execute("bookmark.add", &json!({"name": format!("Part {page}"), "page": page})).unwrap();
    }
    for pages in ["1-3", "1-2"] {
        let params = json!({"preset": "Screen and Email", "pages": pages, "created": 0});
        let r = check(&mut s, &with(&params, &json!({"estimate": true})));
        let path = dir.path().join("out.pdf");
        s.execute("file.exportPdf", &with(&params, &json!({"path": path.to_string_lossy()}))).unwrap();
        let pdf = std::fs::read(&path).unwrap();
        assert_eq!(r["estimate"]["bytes"], pdf.len());
        let text: String = String::from_utf8_lossy(&pdf).chars().filter(|c| !c.is_ascii_whitespace()).collect();
        let holds = |what: &str| text.matches(what).count();
        assert_eq!(item(&r, "hyperlinks")["count"], holds("/Subtype/Link"), "{pages}");
        assert_eq!(item(&r, "bookmarks")["count"], holds("/Title(Part"), "{pages}");
        assert!(about(&r, "images.ppi").is_empty(), "the preset keeps no more than a screen shows: {r}");
    }

    let pdfx = json!({"standard": "x4", "created": 0});
    let r = check(&mut s, &with(&pdfx, &json!({"workflow": "screen"})));
    let file = s.execute("file.exportPdf", &pdfx).unwrap()["base64"].as_str().map(designcraft_engine::cmd::base64_decode).unwrap();
    let text: String = String::from_utf8_lossy(&file).chars().filter(|c| !c.is_ascii_whitespace()).collect();
    assert_eq!((about(&r, "hyperlinks"), text.contains("/Subtype/Link")), (vec!["warning".to_owned()], false), "PDF/X has no links");

    let lost = json!({"preset": "Screen and Email", "workflow": "screen", "bookmarks": false, "hyperlinks": false,
        "compression": {"color": {"downsample": "none"}}, "security": {"openPassword": "sesame"}});
    let r = check(&mut s, &lost);
    for id in ["bookmarks", "hyperlinks", "images.ppi"] {
        assert_eq!(about(&r, id), ["warning"], "{id}");
    }
    assert!(item(&r, "security")["message"].as_str().unwrap().contains("set") && !r.to_string().contains("sesame"));
    let fixed = with(&lost, &item(&r, "images.ppi")["action"]["options"]);
    let r = check(&mut s, &fixed);
    assert!(about(&r, "images.ppi").is_empty(), "its action settles it: {r}");
    assert_eq!(about(&r, "bookmarks"), ["warning"], "and changes nothing else");
}

/// Spot colours on the exported pages count once for each ink the file holds.
#[test]
fn spot_colors_that_stay_spot_colors_are_counted() {
    let mut s = session(2);
    for name in ["Gold", "Silver", "Unused"] {
        s.execute("swatch.create", &json!({"name": name, "spot": true, "color": {"c": 0, "m": 20, "y": 80, "k": 10}})).unwrap();
    }
    for (spread, swatch) in [(0, "Gold"), (0, "Gold"), (1, "Silver")] {
        let rect = json!({"spread": {"kind": "doc", "index": spread}, "rect": [36, 36, 90, 90], "content": "unassigned"});
        let id = s.execute("frame.create", &rect).unwrap()["id"].clone();
        s.execute("object.fill", &json!({"swatch": swatch, "ids": [id]})).unwrap();
    }
    let count = |s: &mut Session, params: Value| {
        let r = check(s, &with(&json!({"workflow": "screen"}), &params));
        r["items"].as_array().unwrap().iter().find(|i| i["id"] == "spots").map(|i| i["count"].clone())
    };
    assert_eq!(count(&mut s, json!({})), Some(json!(2)));
    assert_eq!(count(&mut s, json!({"pages": "2"})), Some(json!(1)));
    assert_eq!(count(&mut s, json!({"preset": "Screen and Email"})), None, "sRGB has no inks");
}

#[test]
fn the_review_check_names_what_hinders_comments() {
    let mut s = Session::new();
    s.execute("file.new", &json!({"pages": 6, "facingPages": true})).unwrap();
    let review = |s: &mut Session, more: Value| check(s, &with(&json!({"preset": "Review Copy"}), &more));
    let r = review(&mut s, json!({}));
    assert_eq!((&r["workflow"], &r["ready"]), (&json!("review"), &json!(true)));
    assert!(about(&r, "pages.offset").is_empty() && about(&r, "comments.blocked").is_empty(), "{r}");

    let r = review(&mut s, json!({"pages": "4-6"}));
    assert!(item(&r, "pages.offset")["message"].as_str().unwrap().contains("first PDF page to 4"), "{r}");
    assert_eq!(about(&review(&mut s, json!({"spreads": true})), "pages.offset"), ["warning"]);
    assert_eq!(about(&review(&mut s, json!({"pages": "1,3-4"})), "pages.offset"), ["warning"], "a gap");

    let locked = |changes: &str| json!({"security": {"permissionsPassword": "owner", "changes": changes}});
    for (changes, blocked) in [("none", 1), ("pages", 1), ("forms", 1), ("comments", 0), ("any", 0)] {
        assert_eq!(about(&review(&mut s, locked(changes)), "comments.blocked").len(), blocked, "{changes}");
    }
    // Without a password no permission is withheld.
    let r = review(&mut s, json!({"security": {"changes": "none"}}));
    assert!(about(&r, "comments.blocked").is_empty() && about(&r, "security") == ["warning"], "{r}");
}

/// What the export refuses is an error of the check, which still checks the rest.
#[test]
fn an_export_that_would_be_refused_is_not_ready() {
    let mut s = session(1);
    for params in [
        json!({"standard": "x4", "security": {"openPassword": "a"}}),
        json!({"compatibility": "1.4", "createLayers": true}),
        json!({"standard": "x4", "compatibility": "1.7"}),
        json!({"output": {"conversion": "destination", "destination": "No Such Profile"}}),
        json!({"standard": "x4", "output": {"outputIntent": "No Such Profile"}}),
        json!({"flatten": "No Such Preset"}),
    ] {
        assert!(s.execute("file.exportPdf", &params).is_err(), "{params}");
        let r = check(&mut s, &with(&params, &json!({"workflow": "screen", "estimate": true})));
        assert_eq!(r["ready"], false, "{params}: {r}");
        assert!(r.get("estimate").is_none() && !about(&r, "bookmarks").is_empty(), "{r}");
    }
    // An output intent only PDF/X would have stops nothing.
    let idle = json!({"output": {"outputIntent": "No Such Profile"}});
    assert!(s.execute("file.exportPdf", &idle).is_ok() && check(&mut s, &idle)["ready"] == true);
}

/// Many links, each with a very long path, are one item and one short message each.
#[test]
fn many_missing_links_with_long_paths_stay_bounded() {
    let dir = tempfile::tempdir().unwrap();
    let image = dir.path().join("a.png");
    picture(&image, 20);
    let mut s = session(1);
    place(&mut s, &image);
    let doc = Arc::make_mut(&mut s.active_mut().unwrap().doc);
    let asset = doc.assets.values().next().unwrap().clone();
    let item_of = (*doc.spreads[0].items[0]).clone();
    let spread = Arc::make_mut(&mut doc.spreads[0]);
    for i in 0..2000u64 {
        let id = designcraft_doc::AssetId(1_000_000 + i);
        let mut a = (*asset).clone();
        a.id = id;
        a.link = Some(format!("/nowhere/{}/{i}.png", "x".repeat(10_000)));
        a.data = Vec::new().into();
        a.proxy = None;
        doc.assets.insert(id, Arc::new(a));
        let mut it = item_of.clone();
        it.id = designcraft_doc::ItemId(2_000_000 + i);
        if let designcraft_doc::Content::Graphic(g) = &mut it.content {
            g.asset = id;
        }
        spread.items.push(Arc::new(it));
    }
    let r = check(&mut s, &json!({}));
    assert_eq!(item(&r, "links.missing")["count"], 2000);
    assert!(r.to_string().len() < 10_000);
    let r = s.execute("file.exportPdf", &json!({})).unwrap();
    assert!(r["missingLinks"].as_array().unwrap().len() == 2000 && r["warnings"].to_string().len() < 2000 * 1000);
}

/// The window's check runs beside the session: it answers as the command does, for the document as it was.
#[test]
fn a_check_on_its_own_thread_answers_as_the_command() {
    use designcraft_engine::cmd::ExportCheck;
    let dir = tempfile::tempdir().unwrap();
    let image = dir.path().join("a.png");
    picture(&image, 400);
    let mut s = session(3);
    place(&mut s, &image);
    let params = json!({"preset": "Screen and Email", "estimate": true, "created": 0});
    let expected = check(&mut s, &params);
    let (tx, rx) = std::sync::mpsc::channel();
    let running = ExportCheck::start(&s, params, Default::default(), move || tx.send(()).unwrap()).unwrap();
    s.execute("layout.pages.insert", &json!({"count": 1})).unwrap();
    rx.recv_timeout(std::time::Duration::from_secs(60)).unwrap();
    assert_eq!(running.end().expect("it woke with the result there").result.unwrap(), expected);

    let refused = ExportCheck::start(&s, json!({"preset": "No Such Preset"}), Default::default(), || ()).unwrap();
    let end = loop {
        match refused.end() {
            Some(end) => break end,
            None => std::thread::yield_now(),
        }
    };
    assert!(end.result.is_err());
}

/// The check and the export refuse the same: every option with values of every kind, alone.
#[test]
fn the_check_is_ready_exactly_when_the_export_goes_on() {
    const OPTIONS: [&str; 34] = [
        "pages",
        "pageNumbering",
        "flatten",
        "ignoreSpreadOverrides",
        "spotOverlapsToProcess",
        "spreads",
        "fullScreen",
        "bookmarksPanel",
        "pageLayout",
        "view",
        "bleed",
        "marks",
        "standard",
        "compatibility",
        "compressImages",
        "compression",
        "output",
        "tagged",
        "media",
        "title",
        "author",
        "created",
        "thumbnails",
        "fastWebView",
        "createLayers",
        "exportLayers",
        "bookmarks",
        "hyperlinks",
        "guides",
        "includeNonPrinting",
        "includeHiddenSpreads",
        "fontSubsetPercent",
        "security",
        "oversized",
    ];
    let values = [json!("nope"), json!(""), json!(10), json!(-1), json!(true), json!([]), json!({"noSuchKey": 1}), Value::Null];
    let mut s = session(1);
    let (mut refused, mut taken) = (0, 0);
    for option in OPTIONS {
        for value in &values {
            let params = json!({option: value});
            let export = s.execute("file.exportPdf", &with(&params, &json!({"dryRun": true})));
            let ready = s.execute("file.exportCheck", &params).is_ok_and(|r| r["ready"] == true);
            assert_eq!(ready, export.is_ok(), "{params}: {:?}", export.err().map(|e| e.to_string()));
            *(if ready { &mut taken } else { &mut refused }) += 1;
        }
    }
    assert!(refused > 100 && taken > 50, "{refused} refused, {taken} taken");
    // Those that need a document or a second option.
    for params in [
        json!({"view": "fitPage", "standard": "x4"}),
        json!({"fullScreen": true, "bookmarksPanel": 3}),
        json!({"security": {"openPassword": "a", "permissionsPassword": "a"}}),
        json!({"tagged": true, "security": {"screenReader": false}}),
        json!({"pages": "9", "view": "sideways"}),
    ] {
        assert!(s.execute("file.exportPdf", &params).is_err(), "{params}");
        assert_eq!(check(&mut s, &params)["ready"], false, "{params}");
    }
    s.execute("layout.documentSetup", &json!({"width": 14_500})).unwrap();
    assert!(s.execute("file.exportPdf", &json!({})).is_err());
    let r = check(&mut s, &json!({}));
    assert_eq!((about(&r, "pages.size"), &r["ready"]), (vec!["error".to_owned()], &json!(false)));
    assert_eq!(check(&mut s, &json!({"oversized": "crop"}))["ready"], true);
}

/// A placed PDF newer than the file is refused by the export, and so by the check.
#[test]
fn a_placed_pdf_too_new_for_the_file_is_not_ready() {
    let mut s = session(2);
    let pdf = s.execute("file.exportPdf", &json!({"pages": "1"})).unwrap()["base64"].as_str().map(designcraft_engine::cmd::base64_decode).unwrap();
    assert!(pdf.starts_with(b"%PDF-1.7"));
    let logo = designcraft_engine::cmd::base64_encode(&pdf);
    s.execute("file.place", &json!({"base64": logo, "name": "logo.pdf", "x": 72, "y": 72})).unwrap();
    // PDF 1.7 goes into 1.6 as such.
    for (params, fits) in [
        (json!({}), true),
        (json!({"compatibility": "1.6"}), true),
        (json!({"compatibility": "1.5"}), false),
        (json!({"compatibility": "1.5", "pages": "2"}), true),
    ] {
        assert_eq!(s.execute("file.exportPdf", &params).is_ok(), fits, "{params}");
        let r = check(&mut s, &params);
        assert_eq!((&r["ready"], about(&r, "placed.version").len()), (&json!(fits), usize::from(!fits)), "{params}: {r}");
    }
}

/// Options that can't be read are items too, not a failed command.
#[test]
fn a_check_of_unreadable_options_names_them() {
    let mut s = session(1);
    let r = check(&mut s, &json!({"pages": "99", "view": "sideways", "workflow": "review"}));
    assert_eq!((&r["workflow"], &r["ready"], about(&r, "options").len()), (&json!("review"), &json!(false), 2), "{r}");
}
