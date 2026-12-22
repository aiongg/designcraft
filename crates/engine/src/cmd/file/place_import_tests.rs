//! Import options: `import` of `file.place` and `place.load`, and `import.inspect`.

use std::sync::Arc;

use designcraft_doc::{Asset, Document, Item, ItemId, StoryId};
use serde_json::{Value, json};

use super::base64_encode;
use super::place_pages_tests::{pdf, pdf_of};
use super::place_replace_tests::{png, session};
use crate::cmd::graphic_layers::tests::{COMPS, Made, poster, psd};
use crate::cmd::pdflayers::tests::two_layer_pdf;
use crate::{LoadedGraphic, STEP_PLACE, Session};

fn document(s: &Session) -> &Document {
    &s.doc().unwrap().doc
}

fn waiting(s: &Session) -> Vec<LoadedGraphic> {
    s.loaded.iter().chain(&s.loaded_queue).filter_map(|item| item.as_graphic()).collect()
}

fn item(s: &Session, id: &Value) -> Item {
    document(s).item(ItemId(id.as_u64().unwrap())).unwrap().clone()
}

fn asset(s: &Session, id: &Value) -> Arc<Asset> {
    document(s).assets[&item(s, id).graphic().unwrap().asset].clone()
}

/// Three pages with a trim box on all but the second.
fn trimmed_pdf() -> Vec<u8> {
    pdf_of(&[
        ("/MediaBox [0 0 200 200] /TrimBox [10 10 110 60]".into(), ""),
        ("/MediaBox [0 0 300 100]".into(), ""),
        ("/MediaBox [0 0 120 80] /TrimBox [20 20 100 70]".into(), ""),
    ])
}

/// Each page listed is an entry of the cursor with its own page and crop, in the order given and as often as given. They
/// share the file's bytes, and undoing one placement leaves the others.
#[test]
fn chosen_pages_load_in_the_order_listed() {
    let mut s = session();
    let file = json!({"base64": base64_encode(&trimmed_pdf()), "name": "a.pdf", "import": {"pages": "3, 1-2, 3", "crop": "trim"}});
    let r = s.execute("file.place", &file).unwrap();
    assert_eq!((r["pages"].clone(), r["remaining"].clone(), r["assets"].as_array().unwrap().len()), (json!(4), json!(4), 4));
    assert!(r["warnings"][0].as_str().unwrap().contains("Trim box missing"), "page 2 has none: {r}");
    let loaded = waiting(&s);
    let entries: Vec<_> = loaded.iter().map(|g| (g.page, g.pages, (g.size.0.round(), g.size.1.round()))).collect();
    assert_eq!(entries, [(2, 1, (80.0, 50.0)), (0, 1, (100.0, 50.0)), (1, 1, (300.0, 100.0)), (2, 1, (80.0, 50.0))]);
    assert_eq!(loaded[0].asset, loaded[3].asset, "a page listed twice is one asset");
    let keys: std::collections::BTreeSet<_> = loaded.iter().map(|g| document(&s).assets[&g.asset].data.key()).collect();
    assert_eq!(keys.len(), 1, "the bytes are kept once");

    let ids: Vec<Value> = [10, 120, 300].map(|x| s.execute("place.drop", &json!({"x": x, "y": 10})).unwrap()["id"].clone()).into();
    assert_eq!(ids.iter().map(|id| asset(&s, id).page).collect::<Vec<_>>(), [2, 0, 1]);
    assert_eq!(s.execute("edit.undo", &json!({})).unwrap()["undone"], STEP_PLACE);
    assert_eq!(document(&s).spreads[0].items.iter().count(), 2);
}

/// Several pages go into a frame only when it is named: the first fills it and the others wait. A text frame with text
/// refuses them, as it does one page.
#[test]
fn the_first_of_several_pages_fills_the_frame_named() {
    let mut s = session();
    let frame = s.execute("frame.create", &json!({"rect": [50, 50, 150, 150], "content": "graphic"})).unwrap()["id"].clone();
    s.execute("selection.set", &json!({"ids": [frame]})).unwrap();
    let b64 = base64_encode(&trimmed_pdf());
    let place = |s: &mut Session, extra: Value| {
        let mut p = json!({"base64": b64, "name": "a.pdf", "import": {"pages": "2-3"}});
        p.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        s.execute("file.place", &p)
    };
    place(&mut s, json!({})).unwrap();
    assert_eq!((waiting(&s).len(), item(&s, &frame).graphic().is_none()), (2, true), "a selection alone isn't filled");
    let r = place(&mut s, json!({"frame": frame, "append": true})).unwrap();
    assert_eq!((r["replaced"].clone(), r["pages"].clone(), r["remaining"].clone()), (json!(true), json!(2), json!(3)));
    assert_eq!(asset(&s, &frame).page, 1);
    assert_eq!(waiting(&s).iter().map(|g| g.page).collect::<Vec<_>>(), [1, 2, 2]);
    assert!(place(&mut s, json!({"x": 10})).unwrap_err().to_string().contains("place cursor"));

    let text = s.execute("frame.create", &json!({"rect": [200, 50, 300, 150], "content": "text", "text": "Kept"})).unwrap()["id"].clone();
    let before = s.doc().unwrap().doc.clone();
    for pages in ["1", "2-3"] {
        let e = place(&mut s, json!({"frame": text, "import": {"pages": pages}})).unwrap_err().to_string();
        assert!(e.contains("holds text"), "{pages}: {e}");
        assert!(Arc::ptr_eq(&before, &s.doc().unwrap().doc) && waiting(&s).len() == 3, "{pages}");
    }
}

/// The cursor's limit counts every page, and a load over it changes nothing.
#[test]
fn pages_past_the_cursors_limit_change_nothing() {
    let mut s = session();
    let file = json!({"base64": base64_encode(&pdf(&[(20, 20); 600])), "name": "long.pdf", "import": {"pages": "all"}});
    s.execute("place.load", &file).unwrap();
    let before = s.doc().unwrap().doc.clone();
    let mut more = file.clone();
    more["append"] = json!(true);
    for (command, params) in [("file.place", more.clone()), ("place.load", more), ("place.load", json!({"files": [file, file]}))] {
        assert!(s.execute(command, &params).unwrap_err().to_string().contains("1000"), "{command}");
        assert!(Arc::ptr_eq(&before, &s.doc().unwrap().doc) && waiting(&s).len() == 600, "{command}");
    }
}

/// The layers chosen reach the item by a click, in a frame, in a grid and in a text cell; a choice that shows what the
/// file shows is none. In a frame, a new file keeps the old one's choice only when it has these layers.
#[test]
fn chosen_layers_reach_every_item_made() {
    let mut s = session();
    let file = |red: bool| {
        let layers = json!([{"name": "Red", "visible": red}]);
        json!({"base64": base64_encode(&two_layer_pdf()), "name": "layers.pdf", "import": {"layers": layers}})
    };
    let hidden = |s: &Session, id: &Value| Some(item(s, id)).filter(|it| it.has_pdf_layer_override()).map(|it| it.pdf_hidden_layers);
    let red = Some(vec!["Red".to_string()]);

    s.execute("place.load", &json!({"files": [file(false), file(true), file(false)]})).unwrap();
    let clicked: Vec<Value> = [10, 120].map(|x| s.execute("place.drop", &json!({"x": x, "y": 10})).unwrap()["id"].clone()).into();
    let grid = s.execute("place.grid", &json!({"rect": [10, 200, 110, 300]})).unwrap()["ids"][0].clone();
    assert_eq!([&clicked[0], &clicked[1], &grid].map(|id| hidden(&s, id)), [red.clone(), None, red.clone()]);

    let sid = s.execute("frame.create", &json!({"rect": [72, 320, 500, 700], "content": "text", "text": ""})).unwrap()["story"].as_u64().unwrap();
    s.execute("text.select", &json!({"story": sid, "anchor": 0, "focus": 0})).unwrap();
    s.execute("table.insert", &json!({"rows": 1, "cols": 2})).unwrap();
    s.execute("table.setCell", &json!({"rows": [0, 0], "cols": [0, 0], "text": "Map"})).unwrap();
    let tid = *document(&s).story(StoryId(sid)).unwrap().tables.keys().next().unwrap();
    s.execute("place.load", &file(false)).unwrap();
    s.execute("place.drop", &json!({"story": sid, "table": tid, "row": 0, "col": 0})).unwrap();
    let table = document(&s).story(StoryId(sid)).unwrap().find_table(tid).unwrap();
    assert_eq!(table.cell(0, 0).unwrap().text.objects[0].item.pdf_hidden_layers, ["Red"]);
    s.execute("place.load", &file(false)).unwrap();
    let r = s.execute("place.drop", &json!({"story": sid, "table": tid, "row": 0, "col": 1})).unwrap();
    assert!(r["note"].as_str().unwrap().contains("layers"), "a graphic cell can't keep them: {r}");

    let frame = s.execute("frame.create", &json!({"rect": [300, 10, 400, 110], "content": "graphic"})).unwrap()["id"].clone();
    let fill = |s: &mut Session, mut p: Value| {
        p["frame"] = frame.clone();
        s.execute("file.place", &p).unwrap();
        hidden(s, &frame)
    };
    assert_eq!(fill(&mut s, file(false)), red);
    let mut same = file(false);
    same["import"] = Value::Null;
    assert_eq!(fill(&mut s, same), red, "the same layers, and nothing chosen");
    assert_eq!(fill(&mut s, file(true)), None, "chosen as the file shows them");
    for other in [json!({"base64": png(20, 10), "name": "a.png"}), json!({"base64": base64_encode(&trimmed_pdf()), "name": "a.pdf"})] {
        assert_eq!(fill(&mut s, file(false)), red);
        assert_eq!(fill(&mut s, other), None, "a file without these layers");
    }
}

/// A file read with other options is another asset, and with the same ones the same.
#[test]
fn placements_share_an_asset_when_their_options_match() {
    let mut s = session();
    let b64 = base64_encode(&two_layer_pdf());
    let mut place = |import: Value| {
        let r = s.execute("file.place", &json!({"base64": b64, "name": "a.pdf", "x": 0, "y": 0, "import": import})).unwrap();
        (r["asset"].as_u64().unwrap(), asset(&s, &r["id"]).import_options().pdf_transparent)
    };
    let (plain, paper) = (place(json!({})), place(json!({"transparentBackground": false})));
    assert_eq!((plain.1, paper.1), (true, false));
    assert_ne!(plain.0, paper.0);
    assert_eq!(place(json!({"transparentBackground": false})), paper);
    assert_eq!(place(json!({"transparentBackground": true})), plain);
}

/// A clip goes to the picture wherever it is placed; one that can't be made is said, and the picture placed without it.
#[test]
fn a_chosen_clip_goes_with_the_picture() {
    let mut s = session();
    let pixels = (0..20u32 * 20).flat_map(|i| [200, 90, 40, if i % 20 < 10 { 0 } else { 255 }]).collect();
    let cut_out = base64_encode(&designcraft_images::png_from_rgba(20, 20, pixels).unwrap());
    s.execute("place.load", &json!({"base64": cut_out, "name": "cut.png", "import": {"clip": {"alphaChannel": "transparency"}}})).unwrap();
    let id = s.execute("place.drop", &json!({"x": 10, "y": 10})).unwrap()["id"].clone();
    assert!(item(&s, &id).graphic().unwrap().clip.is_some());
    let r = s.execute("file.place", &json!({"base64": png(20, 10), "name": "a.png", "x": 0, "y": 0, "import": {"clip": {"savedPath": 0}}})).unwrap();
    assert!(r["warnings"][0].is_string() && item(&s, &r["id"]).graphic().unwrap().clip.is_none(), "{r}");
}

/// An .ai file comes in as large as its drawing, each artboard for itself; one with nothing drawn as large as the artboard.
#[test]
fn an_artboard_shows_what_is_drawn_on_it() {
    let mut s = session();
    let boards = pdf_of(&[("/MediaBox [0 0 200 200]".into(), "1 0 0 rg 20 30 50 40 re f"), ("/MediaBox [0 0 90 70]".into(), "")]);
    let b64 = base64_encode(&boards);
    let sized = |s: &Session, id: &Value| {
        let b = item(s, id).bounds();
        (b.width().round(), b.height().round())
    };
    let r = s.execute("file.place", &json!({"base64": b64, "name": "two.ai", "x": 10, "y": 10})).unwrap();
    assert_eq!(sized(&s, &r["id"]), (50.0, 40.0));
    let whole = s.execute("file.place", &json!({"base64": b64, "name": "two.ai", "x": 10, "y": 10, "import": {"crop": "crop"}})).unwrap();
    assert_eq!(sized(&s, &whole["id"]), (200.0, 200.0));
    s.execute("place.load", &json!({"base64": b64, "name": "two.ai"})).unwrap();
    let all = s.execute("place.drop", &json!({"x": 10, "y": 10, "allPages": true})).unwrap();
    assert_eq!([0usize, 1].map(|page| sized(&s, &all["ids"][page])), [(50.0, 40.0), (90.0, 70.0)]);
}

/// Without a width, `file.place` limits a graphic by the box it shows: a small box of a page wider than the limit keeps its
/// size, a box over the limit is as wide as any other graphic over it. A width given is the whole page's.
#[test]
fn a_placed_graphic_is_limited_by_the_box_it_shows() {
    let mut s = session();
    let limit = document(&s).settings.page_width * 0.6;
    // The media box is 2000 by 1000 points, the crop box 1000 by 500, the trim box 90 by 60 and the drawing 100 by 50.
    let boxes = "/MediaBox [0 0 2000 1000] /CropBox [0 0 1000 500] /TrimBox [10 10 100 70]";
    let b64 = base64_encode(&pdf_of(&[(boxes.into(), "1 0 0 rg 20 30 100 50 re f")]));
    let mut size = |name: &str, extra: Value| {
        let mut p = json!({"base64": b64, "name": name, "x": 0, "y": 0});
        p.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        let r = s.execute("file.place", &p).unwrap();
        let b = item(&s, &r["id"]).bounds();
        (b.width(), b.height())
    };
    let near = |(w, h): (f64, f64), (x, y): (f64, f64)| (w - x).abs() < 2.0 && (h - y).abs() < 2.0;
    for (name, extra, want) in [
        ("a.ai", json!({}), (100.0, 50.0)),
        ("a.pdf", json!({"import": {"crop": "trim"}}), (90.0, 60.0)),
        ("a.pdf", json!({"pdfCrop": "contentVisible"}), (100.0, 50.0)),
        ("a.pdf", json!({}), (limit, limit / 2.0)),
        ("a.pdf", json!({"import": {"crop": "media"}}), (limit, limit / 2.0)),
        ("a.pdf", json!({"import": {"crop": "trim"}, "width": 500}), (45.0, 30.0)),
    ] {
        let got = size(name, extra.clone());
        assert!(near(got, want), "{name} {extra}: {got:?}, not {want:?}");
    }
}

#[test]
fn options_a_file_does_not_have_are_refused_and_change_nothing() {
    let mut s = session();
    let (pdf, png) = (json!({"base64": base64_encode(&trimmed_pdf()), "name": "a.pdf"}), json!({"base64": png(20, 10), "name": "a.png"}));
    let text = json!({"base64": base64_encode(b"Hello"), "name": "a.txt"});
    let psd = json!({"base64": base64_encode(&poster()), "name": "a.psd"});
    let before = s.doc().unwrap().doc.clone();
    for (file, import, reason) in [
        (&pdf, json!({"png": {}}), "`png` doesn't apply to a PDF"),
        (&pdf, json!({"clip": {"savedPath": 0}}), "`clip` doesn't apply to a PDF"),
        (&png, json!({"crop": "trim"}), "`crop` doesn't apply to a PNG"),
        (&png, json!({"pages": 1}), "`pages` doesn't apply to a PNG"),
        (&png, json!({"png": {"gamma": 9}}), "Gamma must be from 0.01 to 3.0."),
        (&png, json!({"png": {"background": "file"}}), "names no background colour"),
        (&png, json!({"png": {"hue": 1}}), "`hue`"),
        (&pdf, json!({"page": 2}), "`page`"),
        (&pdf, json!({"pages": "2-9"}), "Page 9 does not exist; the file has 3 pages."),
        (&pdf, json!({"layers": [{"name": "Red", "visible": false}]}), "no layer named \"Red\""),
        (&pdf, json!({"layerComp": "Winter"}), "`layerComp` doesn't apply to a PDF"),
        (&png, json!({"layers": []}), "`layers` doesn't apply to a PNG"),
        (&psd, json!({"layerComp": "Winter"}), "no layer comp named \"Winter\""),
        (&psd, json!({"layerComp": ""}), "no layer comp named \"\""),
        (&psd, json!({"layerComp": 1}), "`layerComp` must be text"),
        (&psd, json!({"layerComp": "Web", "layers": [{"name": "Red", "visible": false}]}), "no layer named \"Red\""),
        (&text, json!({}), "`import` doesn't apply to a text file"),
        (&pdf, json!([]), "`import` must be an object"),
    ] {
        let mut p = file.clone();
        p["import"] = import.clone();
        for (command, params) in [("file.place", p.clone()), ("place.load", p.clone()), ("place.load", json!({"files": [png, p]}))] {
            let e = s.execute(command, &params).unwrap_err().to_string();
            assert!(e.contains(reason), "{command} {import}: {e}");
            assert!(Arc::ptr_eq(&before, &s.doc().unwrap().doc) && s.loaded.is_none(), "{command} {import}");
        }
    }
    let mut twice = pdf.clone();
    twice["pdfPage"] = json!(1);
    twice["import"] = json!({"pages": 2});
    assert!(s.execute("file.place", &twice).unwrap_err().to_string().contains("not both"));
}

/// A PSD comes with the layers of a comp, and those changed in it, whichever way it is placed. In the place of another
/// PSD it hides the layers chosen for that one, until others are chosen.
#[test]
fn a_psd_is_placed_with_the_layers_chosen() {
    let mut s = session();
    let file = |import: Value| json!({"base64": base64_encode(&poster()), "name": "poster.psd", "import": import});
    let print = json!({"layerComp": "Print", "layers": [{"name": "Notes", "visible": true}], "updateLayers": "file"});
    s.execute("place.load", &file(print)).unwrap();
    let loaded = s.execute("place.drop", &json!({"x": 10, "y": 10})).unwrap()["id"].clone();
    assert_eq!(item(&s, &loaded).pdf_hidden_layers, ["Logo"]);
    assert_eq!(asset(&s, &loaded).import_options().update_layers, designcraft_doc::UpdateLayers::File);

    let mut placed = |params: Value| {
        let r = s.execute("file.place", &params).unwrap();
        let it = item(&s, &r["id"]);
        (r["id"].clone(), it.has_pdf_layer_override().then_some(it.pdf_hidden_layers))
    };
    let alone = |import: Value| {
        let mut params = file(import);
        params["x"] = json!(0);
        params["y"] = json!(0);
        params
    };
    let into = |frame: &Value, import: Value| {
        let mut params = file(import);
        params["frame"] = frame.clone();
        params
    };
    let web = json!({"layerComp": "Web"});
    assert_eq!(placed(alone(web.clone())).1, Some(vec!["Shadow".to_string()]), "the first comp of that name");
    let as_saved = json!({"layerComp": "Print", "layers": [{"name": "Logo", "visible": true}]});
    let (id, hidden) = placed(alone(as_saved.clone()));
    assert_eq!(hidden, None, "the layers the file shows are no choice");

    placed(into(&id, web.clone()));
    let another = |layers: &[Made]| json!({"base64": base64_encode(&psd(layers)), "name": "b.psd", "frame": id});
    assert_eq!(placed(another(&[Made::new("Shadow"), Made::new("Art")])).1, Some(vec!["Shadow".to_string()]));
    assert_eq!(placed(another(&[Made::new("City"), Made::new("Art")])).1, None);
    placed(into(&id, web));
    assert_eq!(placed(into(&id, as_saved)).1, None, "the file's own layers were chosen");
}

/// A PSD is described whatever is wrong with its layers or comps, and says so.
#[test]
fn inspect_lists_the_layers_and_comps_of_a_psd() {
    let mut s = Session::new();
    let mut inspect = |bytes: &[u8]| s.execute("import.inspect", &json!({"base64": base64_encode(bytes), "name": "a.psd"})).unwrap();
    let facts = inspect(&poster());
    assert_eq!(facts["layers"][0], json!({"name": "Notes", "depth": 0, "visible": false}));
    let comps: Vec<&str> = facts["comps"].as_array().unwrap().iter().map(|comp| comp["name"].as_str().unwrap()).collect();
    assert_eq!((comps, &facts["comps"][0]["hidden"]), (COMPS.to_vec(), &json!(["Shadow"])));
    assert_eq!((&facts["layerProblem"], &facts["warnings"]), (&Value::Null, &json!([])));
    let twice = inspect(&psd(&[Made::new("Logo"), Made::new("Logo")]));
    assert_eq!((&twice["layers"][0]["key"], &twice["layers"][1]["key"]), (&Value::Null, &json!("Logo#2")));

    let made = craft_psd::PsdFile::from_bytes(&poster()).unwrap();
    let mut lab = made.clone();
    lab.header.color_mode = craft_psd::ColorMode::Lab;
    let mut comps_cut = made;
    comps_cut.resources.iter_mut().find(|r| r.id == 1065).unwrap().data.truncate(9);
    let header_only = poster()[..30].to_vec();
    for (what, bytes, layers, problem, warned) in [
        ("flat", psd(&[]), 0, false, 0),
        ("one layer", psd(&[Made::new("")]), 1, false, 0),
        ("Lab", lab.to_bytes().unwrap(), 4, true, 0),
        ("damaged comps", comps_cut.to_bytes().unwrap(), 4, false, 1),
        ("cut off", header_only, 0, true, 0),
    ] {
        let facts = inspect(&bytes);
        let count = |key: &str| facts[key].as_array().unwrap().len();
        assert_eq!((count("layers"), facts["layerProblem"].is_string(), count("warnings")), (layers, problem, warned), "{what}: {facts}");
    }
}

/// What a file offers is read without a document open.
#[test]
fn inspect_lists_what_a_file_offers() {
    let mut s = Session::new();
    let mut inspect = |bytes: String, name: &str| s.execute("import.inspect", &json!({"base64": bytes, "name": name})).unwrap();
    let layered = inspect(base64_encode(&two_layer_pdf()), "map.pdf");
    assert_eq!((layered["format"].clone(), layered["pages"].clone()), (json!("pdf"), json!(1)));
    assert_eq!(layered["pageSizes"], json!([[100.0, 100.0]]));
    assert_eq!(layered["layers"][1], json!({"name": "Red", "depth": 0, "visible": true}));
    let boards = inspect(base64_encode(&trimmed_pdf()), "map.AI");
    assert_eq!((boards["format"].clone(), boards["artboards"].clone(), boards["pages"].clone()), (json!("ai"), json!(true), json!(3)));
    let picture = inspect(png(20, 10), "a.png");
    assert!(picture["options"] == true && picture["png"]["transparency"].is_boolean() && layered["png"].is_null());
    assert_eq!(inspect(base64_encode(b"Hello"), "a.txt")["options"], false);
}
