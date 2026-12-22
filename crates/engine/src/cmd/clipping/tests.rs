use designcraft_doc::Selection;
use designcraft_geom::{Affine, Point, Shape as _};

use super::super::clip_source::tests::{path_records, plane, resource, tiff};
use super::*;
use crate::cmd::base64_encode;

fn png(width: u32, height: u32, pixel: impl Fn(f64, f64) -> [u8; 4]) -> Vec<u8> {
    let at = |i: u32| f64::from(i) + 0.5;
    let pixels = (0..width * height).flat_map(|i| pixel(at(i % width), at(i / width))).collect();
    designcraft_images::png_from_rgba(width, height, pixels).unwrap()
}

/// 80 × 60: a red disc of radius 25 on nothing, with a clear square of 20 × 20 in its middle.
fn cutout() -> Vec<u8> {
    png(80, 60, |x, y| {
        let hole = (x - 40.0).abs() < 10.0 && (y - 30.0).abs() < 10.0;
        if (x - 40.0).hypot(y - 30.0) < 25.0 && !hole { [200, 0, 0, 255] } else { [0; 4] }
    })
}

/// 80 × 60: a dark disc of radius 20 on white.
fn on_white() -> Vec<u8> {
    png(80, 60, |x, y| if (x - 40.0).hypot(y - 30.0) < 20.0 { [30, 30, 60, 255] } else { [255; 4] })
}

/// A 64 × 32 picture with the paths "Shape A" (left) and "Shape B" (right), the second marked when `marked`, and the
/// channel "Mask" (the middle).
fn with_paths(marked: bool) -> Vec<u8> {
    let path = |r| path_records(&[(true, r)], 0.0);
    let mut resources = vec![
        resource(1006, "", b"\x04Mask"),
        resource(2000, "Shape A", &path([4, 4, 20, 28])),
        resource(2001, "Shape B", &path([40, 4, 60, 28])),
    ];
    if marked {
        resources.push(resource(2999, "", b"\x07Shape B\0\0\0\0"));
    }
    tiff(&[(0, plane([24, 8, 40, 24]))], &resources, 1)
}

fn session() -> Session {
    let mut s = Session::new();
    s.execute("file.new", &json!({})).unwrap();
    s
}

/// `bytes` placed in a frame of its shape, twice its size in pixels.
fn placed(bytes: &[u8], name: &str) -> (Session, ItemId) {
    let mut s = session();
    let (w, h) = designcraft_images::pixel_size(bytes).unwrap();
    let rect = json!([100, 100, 100 + 2 * w, 100 + 2 * h]);
    let id = s.execute("frame.create", &json!({"rect": rect})).unwrap()["id"].as_u64().unwrap();
    s.execute("file.place", &json!({"base64": base64_encode(bytes), "name": name, "frame": id, "clip": "none"})).unwrap();
    (s, ItemId(id))
}

fn item(s: &Session, id: ItemId) -> Item {
    s.doc().unwrap().doc.item(id).unwrap().clone()
}

fn clip(s: &Session, id: ItemId) -> Option<ClippingPath> {
    item(s, id).graphic().unwrap().clip.as_deref().cloned()
}

/// Whether the clipping path lets the point through that lies at (`x`, `y`) pixels of the picture.
fn shows(s: &Session, id: ItemId, x: f64, y: f64) -> bool {
    let it = item(s, id);
    let g = it.graphic().unwrap();
    let (w, h) = s.doc().unwrap().doc.assets[&g.asset].pixels.unwrap();
    let Some((region, even_odd)) = g.clip_region() else { return true };
    let winding = region.winding(g.xf * Point::new(x / f64::from(w) * g.size.0, y / f64::from(h) * g.size.1));
    if even_odd { winding % 2 != 0 } else { winding != 0 }
}

fn undo_steps(s: &Session) -> usize {
    s.doc().unwrap().history.undo.len()
}

fn why(s: &mut Session, command: &str, p: Value) -> String {
    let before = s.doc().unwrap().doc.clone();
    let e = s.execute(command, &p).unwrap_err().to_string();
    assert!(Arc::ptr_eq(&before, &s.doc().unwrap().doc), "a refusal changes nothing: {e}");
    e
}

/// A clip hides the part of the picture outside it and leaves the frame as it is; holes stay only with Include Inside
/// Edges. It is one undo step, and asking for the same again is none.
#[test]
fn a_clip_hides_the_outside_and_leaves_the_frame() {
    let (mut s, id) = placed(&cutout(), "cutout.png");
    let (frame, steps) = (item(&s, id), undo_steps(&s));
    let r = s.execute("object.clippingPath", &json!({"ids": [id.0], "type": "alpha"})).unwrap();
    assert!(r["changed"] == 1 && r["anchors"].as_u64().unwrap() > 4, "{r}");
    assert!(shows(&s, id, 60.0, 30.0) && shows(&s, id, 40.0, 30.0) && !shows(&s, id, 5.0, 5.0));
    let it = item(&s, id);
    assert_eq!((&it.path, it.xf, it.shape, it.graphic().unwrap().xf), (&frame.path, frame.xf, frame.shape, frame.graphic().unwrap().xf));
    assert_eq!(undo_steps(&s), steps + 1);
    assert_eq!(s.execute("object.clippingPath", &json!({"ids": [id.0]})).unwrap()["changed"], 0);
    assert_eq!(undo_steps(&s), steps + 1);
    let dry = s.execute("object.clippingPath", &json!({"ids": [id.0], "includeInsideEdges": true, "preview": true})).unwrap();
    assert!(dry["wouldChange"] == 1 && undo_steps(&s) == steps + 1, "{dry}");
    s.execute("object.clippingPathOptions", &json!({"ids": [id.0], "includeInsideEdges": true})).unwrap();
    assert!(shows(&s, id, 60.0, 30.0) && !shows(&s, id, 40.0, 30.0), "the hole stays a hole");
    s.execute("edit.undo", &json!({})).unwrap();
    s.execute("edit.undo", &json!({})).unwrap();
    assert_eq!(clip(&s, id), None);
}

/// Detect Edges takes what is darker than the threshold leaves; Inset is measured in the frame, on both sides, and an
/// inset that leaves nothing is refused. Options not given stay as they were set.
#[test]
fn edges_follow_the_threshold_and_the_inset() {
    let (mut s, id) = placed(&on_white(), "white.png");
    let mut width = |options: Value| {
        s.execute("object.clippingPath", &options).unwrap();
        let clip = clip(&s, id).unwrap();
        (clip.path.transformed(item(&s, id).graphic().unwrap().xf).bounds().unwrap().width(), clip)
    };
    let (plain, made) = width(json!({"type": "edges", "tolerance": 0.5}));
    assert!((plain - 80.0).abs() < 6.0, "the disc at twice its size: {plain}");
    assert_eq!(made.kind, ClippingKind::DetectEdges);
    let (inset, made) = width(json!({"inset": 10}));
    assert!((plain - inset - 20.0).abs() < 3.0, "{plain} {inset}");
    let (outset, _) = width(json!({"inset": -10}));
    assert!((outset - plain - 20.0).abs() < 3.0, "{plain} {outset}");
    let (_, inverted) = width(json!({"invert": true}));
    assert!(inverted.invert && inverted.inset == -10.0 && made.inset == 10.0);
    // White is no darker than the threshold, whatever it is.
    let (all, fresh) = width(json!({"type": "edges", "threshold": 0}));
    assert!(all < 90.0 && fresh.inset == 0.0 && !fresh.invert, "a type starts from the defaults: {all}");
    assert!(why(&mut s, "object.clippingPath", json!({"inset": 500})).contains("Inset removes the whole clipping path"));
    assert!(why(&mut s, "object.clippingPath", json!({"type": "edges", "threshold": 255})).contains("Nothing to trace"));
    assert!(why(&mut s, "object.clippingPath", json!({"type": "alpha"})).contains("no transparency"));
    assert!(why(&mut s, "object.clippingPath", json!({"type": "edges", "threshold": 300})).contains("threshold"));
}

/// A path or channel of the file goes by its name or position; what the file has is reported, and what it hasn't refused.
#[test]
fn a_clip_follows_the_path_or_channel_chosen() {
    let (mut s, id) = placed(&with_paths(true), "paths.tif");
    let report = |s: &mut Session| s.execute("object.clippingPathOptions", &json!({})).unwrap()["items"][0].clone();
    let sources = report(&mut s)["sources"].clone();
    assert_eq!(sources["paths"], json!(["Shape A", "Shape B"]));
    assert_eq!((&sources["markedPath"], &sources["alphas"]), (&json!(1), &json!([{"index": 0, "name": "Mask"}])));
    let (left, middle, right) = ((12.0, 16.0), (32.0, 16.0), (50.0, 16.0));
    for (options, name, inside) in [
        (json!({"type": "savedPath"}), "Shape B", right),
        (json!({"path": "Shape A"}), "Shape A", left),
        (json!({"path": 1}), "Shape B", right),
        (json!({"type": "alpha", "alpha": "Mask"}), "Mask", middle),
        (json!({"type": "alpha"}), "Mask", middle),
    ] {
        s.execute("object.clippingPath", &options).unwrap();
        for (x, y) in [left, middle, right] {
            assert_eq!(shows(&s, id, x, y), (x, y) == inside, "{options} at {x}");
        }
        assert_eq!(report(&mut s)["sourceName"], name, "{options}");
    }
    assert!(why(&mut s, "object.clippingPath", json!({"path": "Shape C"})).contains("no saved path named Shape C"));
    assert!(why(&mut s, "object.clippingPath", json!({"alpha": 4})).contains("no alpha channel named 4"));
    assert!(why(&mut s, "object.clippingPath", json!({"type": "edges", "path": 0})).contains("savedPath"));
    let (mut s, _) = placed(&on_white(), "white.png");
    assert!(why(&mut s, "object.clippingPath", json!({"type": "savedPath"})).contains("no saved path"));
}

/// A path edited by hand is made anew only when asked to be, then from the source it had, and Invert leaves it as it is.
#[test]
fn an_edited_clip_is_replaced_only_when_asked() {
    for (file, options, made_from) in [
        (on_white(), json!({"type": "edges"}), "edges"),
        (cutout(), json!({"type": "alpha"}), "alpha"),
        (with_paths(true), json!({"path": 0}), "savedPath"),
        (with_paths(true), json!({"alpha": 0}), "alpha"),
    ] {
        let (mut s, id) = placed(&file, "a");
        s.execute("object.clippingPath", &options).unwrap();
        let made = clip(&s, id).unwrap();
        s.edit(|d, _| {
            let Some(Content::Graphic(g)) = d.item_mut(id).map(|it| &mut it.content) else { panic!("no graphic") };
            let clip = Arc::make_mut(g.clip.as_mut().unwrap());
            clip.kind = ClippingKind::UserModifiedPath;
            clip.path.transform(Affine::scale(0.5));
            Ok(())
        })
        .unwrap();
        let edited = clip(&s, id).unwrap();
        assert_eq!(s.execute("object.clippingPathOptions", &json!({})).unwrap()["items"][0]["madeFrom"], made_from);
        assert!(why(&mut s, "object.clippingPath", options.clone()).contains("edited by hand"));
        assert!(why(&mut s, "object.clippingPath", json!({"tolerance": 1})).contains("edited by hand"));
        s.execute("object.clippingPath", &json!({"invert": true})).unwrap();
        assert_eq!(clip(&s, id).unwrap(), ClippingPath { invert: true, ..edited });
        s.execute("object.clippingPath", &json!({"replaceEdits": true, "invert": false})).unwrap();
        assert_eq!(clip(&s, id).unwrap(), made, "{options}");
    }
}

/// Converting keeps the picture where it is and gives the frame the outline the clip had on the page.
#[test]
fn a_clip_becomes_the_frame() {
    let (mut s, id) = placed(&cutout(), "cutout.png");
    assert!(why(&mut s, "object.clippingPathToFrame", json!({"ids": [id.0]})).contains(NO_CLIP));
    s.execute("object.clippingPath", &json!({"type": "alpha", "invert": true})).unwrap();
    assert!(why(&mut s, "object.clippingPathToFrame", json!({})).contains("Turn off Invert first"));
    s.execute("object.clippingPathOptions", &json!({"invert": false})).unwrap();
    let before = item(&s, id);
    let picture = before.graphic().unwrap().clone();
    s.execute("object.clippingPathToFrame", &json!({})).unwrap();
    let after = item(&s, id);
    assert_eq!(after.path, picture.clip.as_ref().unwrap().path.transformed(picture.xf));
    let g = after.graphic().unwrap();
    assert_eq!((g.xf, after.xf, g.clip.is_none(), after.shape), (picture.xf, before.xf, true, Shape::Path));
    s.execute("edit.undo", &json!({})).unwrap();
    assert_eq!(item(&s, id), before);
}

/// With several objects those that can't have the clip are named and the others get it, in one step.
#[test]
fn objects_that_cant_be_clipped_are_skipped() {
    let (mut s, id) = placed(&with_paths(false), "paths.tif");
    let frame = |s: &mut Session, y: i32, content: Value| {
        let mut p = json!({"rect": [300, y, 380, y + 60]});
        if content["text"].is_string() {
            (p["content"], p["text"]) = (json!("text"), content["text"].clone());
        }
        let id = s.execute("frame.create", &p).unwrap()["id"].as_u64().unwrap();
        if content["png"] == true {
            s.execute("file.place", &json!({"base64": base64_encode(&on_white()), "name": "w.png", "frame": id})).unwrap();
        }
        id
    };
    let (plain, locked, text) =
        (frame(&mut s, 0, json!({"png": true})), frame(&mut s, 100, json!({"png": true})), frame(&mut s, 200, json!({"text": "x"})));
    s.execute("object.lock", &json!({"ids": [locked]})).unwrap();
    let steps = undo_steps(&s);
    let r = s.execute("object.clippingPath", &json!({"ids": [id.0, plain, locked, text], "type": "savedPath"})).unwrap();
    let mut skipped: Vec<u64> = r["skipped"].as_array().unwrap().iter().filter_map(|skip| skip["id"].as_u64()).collect();
    skipped.sort_unstable();
    assert_eq!((r["changed"].as_u64(), skipped), (Some(1), vec![plain, locked, text]), "{r}");
    assert_eq!(undo_steps(&s), steps + 1);
    let r = s.execute("object.clippingPath", &json!({"ids": [locked], "type": "edges"})).unwrap();
    assert_eq!((r["changed"].as_u64(), r["skipped"][0]["reason"].as_str()), (Some(0), Some("locked")));
    assert!(why(&mut s, "object.clippingPath", json!({"ids": [text]})).contains(NO_GRAPHIC));
    s.edit(|_, sel| {
        *sel = Selection::items(vec![ItemId(text)]);
        Ok(())
    })
    .unwrap();
    assert!(why(&mut s, "object.clippingPathToFrame", json!({})).contains(NO_CLIP));
}

/// Placing clips to the path the file marks and to nothing else, unless told otherwise; the command's own `clip` wins over
/// the import option; a path that can't be read is said and stops nothing.
#[test]
fn placing_clips_to_the_marked_path() {
    let mut s = session();
    let source = |s: &mut Session, bytes: &[u8], more: Value| {
        let mut p = json!({"base64": base64_encode(bytes), "name": "a", "x": 0, "y": 0});
        p.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        let r = s.execute("file.place", &p).unwrap();
        (clip(s, ItemId(r["id"].as_u64().unwrap())).map(|clip| clip.source_name).unwrap_or_default(), r["warnings"].clone())
    };
    let nothing = |found: (String, Value)| found.0.is_empty() && found.1.is_null();
    let marked = with_paths(true);
    assert_eq!(source(&mut s, &marked, json!({})), ("Shape B".into(), Value::Null));
    for (file, options) in
        [(&marked, json!({"clip": "none"})), (&with_paths(false), json!({})), (&cutout(), json!({})), (&marked, json!({"import": {"clip": "none"}}))]
    {
        assert!(nothing(source(&mut s, file, options.clone())), "{options}");
    }
    assert_eq!(source(&mut s, &marked, json!({"clip": {"savedPath": 0}, "import": {"clip": {"alphaChannel": 0}}})).0, "Shape A");
    assert_eq!(source(&mut s, &cutout(), json!({"clip": {"alphaChannel": "transparency"}})).0, TRANSPARENCY);
    let damaged = tiff(&[], &[resource(2000, "Box", &path_records(&[(true, [4, 4, 20, 28])], 0.0))[..20].to_vec()], 1);
    let (name, warnings) = source(&mut s, &damaged, json!({}));
    assert!(name.is_empty() && warnings[0].as_str().unwrap().contains("saved path could not be read"), "{warnings}");
    let bad = json!({"base64": base64_encode(&marked), "name": "a", "clip": "sideways"});
    assert!(why(&mut s, "file.place", bad).contains("clip must be auto, none"));

    // Through the place cursor: as it was loaded, or as the click says.
    let file = json!({"base64": base64_encode(&marked), "name": "a"});
    s.execute("place.load", &json!({"files": [file, file]})).unwrap();
    for (options, name) in [(json!({"x": 0, "y": 0}), "Shape B"), (json!({"x": 0, "y": 0, "clip": {"savedPath": 0}}), "Shape A")] {
        let id = s.execute("place.drop", &options).unwrap()["id"].as_u64().unwrap();
        assert_eq!(clip(&s, ItemId(id)).unwrap().source_name, name);
    }
}

/// A placed PDF whose crop box is too large to trace is skipped, not traced from the whole page.
#[test]
fn a_page_too_large_to_trace_is_refused() {
    let content = "0 0 0 rg 10 10 50 50 re f";
    let objs = [
        "<</Type/Catalog/Pages 2 0 R>>".to_string(),
        "<</Type/Pages/Kids[3 0 R]/Count 1>>".into(),
        "<</Type/Page/Parent 2 0 R/MediaBox[-30000 -30000 30000 30000]/CropBox[0 0 100 100]/Contents 4 0 R>>".into(),
        format!("<</Length {}>>\nstream\n{content}\nendstream", content.len()),
    ];
    let mut bytes = b"%PDF-1.7\n".to_vec();
    let mut offsets = Vec::new();
    for (i, body) in objs.iter().enumerate() {
        offsets.push(bytes.len());
        bytes.extend_from_slice(format!("{} 0 obj\n{body}\nendobj\n", i + 1).as_bytes());
    }
    let xref = bytes.len();
    bytes.extend_from_slice(b"xref\n0 5\n0000000000 65535 f\r\n");
    for at in offsets {
        bytes.extend_from_slice(format!("{at:010} 00000 n\r\n").as_bytes());
    }
    bytes.extend_from_slice(format!("trailer\n<</Size 5/Root 1 0 R>>\nstartxref\n{xref}\n%%EOF\n").as_bytes());
    let mut s = session();
    let f = s.execute("frame.create", &json!({"rect": [100, 100, 200, 200]})).unwrap()["id"].as_u64().unwrap();
    s.execute("file.place", &json!({"base64": base64_encode(&bytes), "name": "wide.pdf", "frame": f, "pdfCrop": "media"})).unwrap();
    assert!(why(&mut s, "object.clippingPath", json!({"ids": [f], "type": "alpha"})).contains("too large to trace"));
}
