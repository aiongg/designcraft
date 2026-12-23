//! Object › Fitting, Select Container and Content, When Scaling and the display settings of single graphics, through
//! the commands.

use designcraft_doc::{Content, Fitting, Graphic, ItemId, ObjectDisplay};
use designcraft_engine::{Session, cmd::base64_encode};
use designcraft_geom::Rect;
use designcraft_render::Rendered;
use serde_json::{Value, json};

fn session() -> Session {
    let mut s = Session::new();
    s.execute("file.new", &json!({})).unwrap();
    s
}

/// A grey picture, with red in the columns `red`.
fn picture(width: u32, height: u32, red: std::ops::Range<u32>) -> Vec<u8> {
    let column = |x: u32| if red.contains(&x) { [230, 20, 20, 255] } else { [128, 128, 128, 255] };
    let pixels = (0..height).flat_map(|_| (0..width).flat_map(column)).collect();
    Rendered { width, height, pixels }.to_png()
}

/// A graphic frame `rect` showing the file `bytes`.
fn placed(s: &mut Session, rect: [f64; 4], bytes: &[u8], name: &str) -> u64 {
    let id = s.execute("frame.create", &json!({"rect": rect})).unwrap()["id"].as_u64().unwrap();
    s.execute("file.place", &json!({"base64": base64_encode(bytes), "name": name, "frame": id})).unwrap();
    id
}

fn graphic(s: &Session, id: u64) -> Graphic {
    s.doc().unwrap().doc.item(ItemId(id)).unwrap().graphic().unwrap().clone()
}

/// The frame's inner rectangle, and the graphic's bounds in the same space.
fn frame_and_content(s: &Session, id: u64) -> (Rect, Rect) {
    let it = s.doc().unwrap().doc.item(ItemId(id)).unwrap().clone();
    let g = it.graphic().unwrap();
    (it.inner_bounds(), g.xf.transform_rect_bbox(Rect::new(0.0, 0.0, g.size.0, g.size.1)))
}

fn covers(outer: Rect, inner: Rect) -> bool {
    outer.x0 <= inner.x0 + 1e-6 && outer.y0 <= inner.y0 + 1e-6 && outer.x1 >= inner.x1 - 1e-6 && outer.y1 >= inner.y1 - 1e-6
}

fn centred(content: Rect, frame: Rect) -> bool {
    (content.center() - frame.center()).hypot() < 1e-6
}

fn steps(s: &Session) -> usize {
    s.doc().unwrap().history.undo.len()
}

/// How much of the red columns `red` (fractions of the picture's width) the frame shows.
fn shown(s: &Session, id: u64, red: (f64, f64)) -> f64 {
    let (frame, content) = frame_and_content(s, id);
    let (a, b) = (content.x0 + red.0 * content.width(), content.x0 + red.1 * content.width());
    (b.min(frame.x1) - a.max(frame.x0)).max(0.0) / (b - a)
}

#[test]
fn content_aware_fit_keeps_the_subject_in_view_and_fills_the_frame() {
    let mut s = session();
    let wide = placed(&mut s, [100.0, 100.0, 200.0, 200.0], &picture(400, 200, 300..360), "wide.png");
    let red = (0.75, 0.9);
    s.execute("object.fittingOptions", &json!({"ids": [wide], "align": 0})).unwrap();
    s.execute("object.fit", &json!({"ids": [wide], "mode": "fillProportionally"})).unwrap();
    let (filled, before) = (graphic(&s, wide), shown(&s, wide, red));
    let undo = steps(&s);
    let r = s.execute("object.fit", &json!({"ids": [wide], "mode": "contentAwareFit"})).unwrap();
    assert_eq!((&r["contentAware"], steps(&s)), (&json!(true), undo + 1));
    let (frame, content) = frame_and_content(&s, wide);
    assert!(covers(content, frame), "{content:?} covers {frame:?}");
    assert!(shown(&s, wide, red) > before + 0.5, "{before} -> {}", shown(&s, wide, red));
    let fitted = graphic(&s, wide);
    s.execute("object.fit", &json!({"ids": [wide], "mode": "contentAwareFit"})).unwrap();
    assert_eq!((graphic(&s, wide), steps(&s)), (fitted, undo + 1), "the same again, without a step");
    s.execute("edit.undo", &json!({})).unwrap();
    assert_eq!(graphic(&s, wide), filled);

    let plain = placed(&mut s, [100.0, 300.0, 200.0, 400.0], &picture(200, 100, 0..0), "plain.png");
    s.execute("object.fit", &json!({"ids": [plain], "mode": "contentAwareFit"})).unwrap();
    let (frame, content) = frame_and_content(&s, plain);
    assert!(covers(content, frame) && centred(content, frame), "nothing stands out: {content:?}");
}

/// The preference changes how a picture first goes into an empty frame, and nothing else: not the frame's options, a
/// frame that shows a picture, one whose object style sets a fitting, or a new frame made for the picture.
#[test]
fn content_aware_fit_is_the_default_of_empty_frames_when_preferred() {
    let (wide, red) = (picture(400, 200, 300..360), (0.75, 0.9));
    let frame = [100.0, 100.0, 200.0, 200.0];
    let mut s = session();
    let off = placed(&mut s, frame, &wide, "wide.png");
    s.execute("prefs.set", &json!({"defaultContentAwareFit": true})).unwrap();
    let on = placed(&mut s, frame, &wide, "wide.png");
    let (inner, content) = frame_and_content(&s, on);
    assert!(covers(content, inner) && shown(&s, on, red) > shown(&s, off, red) + 0.5, "{content:?} in {inner:?}");
    assert_eq!(graphic(&s, on).fitting_options(), Default::default(), "fitted once");

    let png = json!({"base64": base64_encode(&wide), "name": "wide.png"});
    let place = |s: &mut Session, more: Value| {
        let mut p = png.clone();
        p.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        s.execute("file.place", &p).unwrap()
    };
    let before = graphic(&s, off).xf;
    place(&mut s, json!({"frame": off}));
    assert_eq!(graphic(&s, off).xf, before, "over the picture it replaces");

    s.execute("style.object.create", &json!({"name": "Photo", "fromSelection": false, "frameFitting": {"fitting": "fillProportionally"}})).unwrap();
    let styled = s.execute("frame.create", &json!({"rect": frame})).unwrap()["id"].as_u64().unwrap();
    s.execute("style.object.apply", &json!({"name": "Photo", "ids": [styled]})).unwrap();
    place(&mut s, json!({"frame": styled}));
    assert!(shown(&s, styled, red) < shown(&s, on, red) - 0.5, "its style says how");

    place(&mut s, json!({"loadCursor": true, "replace": false}));
    let dropped = s.execute("frame.create", &json!({"rect": frame})).unwrap()["id"].as_u64().unwrap();
    s.execute("place.drop", &json!({"frame": dropped})).unwrap();
    assert_eq!(graphic(&s, dropped).xf, graphic(&s, on).xf, "from the place cursor too");

    let new = place(&mut s, json!({"x": 10, "y": 10}))["id"].as_u64().unwrap();
    let (inner, content) = frame_and_content(&s, new);
    assert!(covers(content, inner) && covers(inner, content), "a frame made for it: {content:?} in {inner:?}");
}

/// With Auto-Fit, a resized frame and a relinked picture keep the subject in view too.
#[test]
fn auto_fit_with_content_aware_fit_follows_a_resized_frame() {
    let mut s = session();
    let id = placed(&mut s, [100.0, 100.0, 200.0, 200.0], &picture(400, 200, 300..360), "wide.png");
    s.execute("object.fittingOptions", &json!({"ids": [id], "autoFit": true, "fitting": "contentAwareFit"})).unwrap();
    s.execute("transform.resize", &json!({"ids": [id], "from": [100, 100, 200, 200], "to": [100, 100, 160, 200]})).unwrap();
    let (frame, content) = frame_and_content(&s, id);
    assert!(covers(content, frame) && shown(&s, id, (0.75, 0.9)) > 0.9, "{content:?} in {frame:?}");
    s.execute("object.fittingOptions", &json!({"ids": [id], "fitting": "fitProportionally"})).unwrap();
    assert!(!graphic(&s, id).content_aware, "another fitting ends it");
}

#[test]
fn content_aware_fit_fills_a_vector_graphic_and_says_why() {
    let mut s = session();
    let svg = br##"<svg xmlns="http://www.w3.org/2000/svg" width="200" height="100"><rect width="50" height="50" fill="#f00"/></svg>"##;
    let id = placed(&mut s, [100.0, 100.0, 200.0, 200.0], svg, "logo.svg");
    s.execute("object.fittingOptions", &json!({"ids": [id], "align": 0})).unwrap();
    s.execute("object.fit", &json!({"ids": [id], "mode": "fillProportionally"})).unwrap();
    let filled = graphic(&s, id);
    let r = s.execute("object.fit", &json!({"ids": [id], "mode": "contentAwareFit"})).unwrap();
    assert_eq!((&r["contentAware"], &r["reason"]), (&json!(false), &json!("vector")));
    assert_eq!(graphic(&s, id).xf, filled.xf);
}

#[test]
fn frames_that_cannot_be_fitted_are_listed_and_fail_only_together() {
    let mut s = session();
    let png = picture(40, 20, 0..0);
    let free = placed(&mut s, [100.0, 100.0, 200.0, 200.0], &png, "a.png");
    let locked = placed(&mut s, [250.0, 100.0, 350.0, 200.0], &png, "b.png");
    s.execute("object.lock", &json!({"ids": [locked]})).unwrap();
    let text = s.execute("frame.create", &json!({"rect": [400, 100, 500, 200], "content": "text", "text": "Hi"})).unwrap()["id"].clone();
    let before = graphic(&s, locked);
    let r = s.execute("object.fit", &json!({"ids": [free, locked, text], "mode": "fitProportionally"})).unwrap();
    assert_eq!(r["changed"], 1);
    assert_eq!(r["skipped"], json!([{"id": locked, "reason": "locked"}, {"id": text, "reason": "no graphic"}]));
    assert_eq!(graphic(&s, locked), before);
    let undo = steps(&s);
    let err = s.execute("object.fit", &json!({"ids": [locked, text], "mode": "fitProportionally"})).unwrap_err().to_string();
    assert_eq!((err.as_str(), steps(&s)), ("Nothing to fit: locked", undo));
}

/// Align From places the picture at once, and again whenever Auto-Fit fits it.
#[test]
fn align_from_holds_when_the_frame_is_resized() {
    for (align, middle) in [(0, false), (4, true)] {
        let mut s = session();
        let id = placed(&mut s, [100.0, 100.0, 400.0, 400.0], &picture(200, 100, 0..0), "plain.png");
        s.execute("object.fittingOptions", &json!({"ids": [id], "autoFit": true, "fitting": "fillProportionally", "align": align})).unwrap();
        for resized in [false, true] {
            if resized {
                s.execute("transform.resize", &json!({"ids": [id], "from": [100, 100, 400, 400], "to": [100, 100, 400, 300]})).unwrap();
            }
            let (frame, content) = frame_and_content(&s, id);
            assert!(covers(content, frame));
            let at_corner = (content.x0 - frame.x0).abs() < 1e-6 && (content.y0 - frame.y0).abs() < 1e-6;
            assert_eq!((centred(content, frame), at_corner), (middle, !middle), "{align} resized={resized}: {content:?} in {frame:?}");
        }
    }
}

/// Refused options leave the document as it was.
#[test]
fn options_that_cannot_be_met_are_refused() {
    let mut s = session();
    let id = placed(&mut s, [100.0, 100.0, 200.0, 200.0], &picture(40, 20, 0..0), "a.png");
    let doc = s.doc().unwrap().doc.clone();
    let err = s.execute("object.fittingOptions", &json!({"ids": [id], "crop": [-60, 0, -60, 0]})).unwrap_err().to_string();
    assert_eq!(err, designcraft_engine::cmd::NO_ROOM);
    for bad in [
        json!({"ids": [id], "crop": [1, 2, 3]}),
        json!({"ids": [id], "crop": ["1", 0, 0, 0]}),
        json!({"ids": [id], "crop": 1e300}),
        json!({"ids": [id], "autoFit": "yes"}),
    ] {
        assert!(s.execute("object.fittingOptions", &bad).is_err(), "{bad}");
    }
    assert!(s.execute("object.displayQuality", &json!({"ids": [id], "mode": "best"})).is_err());
    assert!(std::sync::Arc::ptr_eq(&s.doc().unwrap().doc, &doc), "nothing changed");
}

/// Every option and the display setting survive a save, and a graphic without them writes none of the new fields.
#[test]
fn fitting_options_and_display_settings_survive_a_save() {
    let mut s = session();
    let png = picture(40, 20, 0..0);
    let [aware, aligned, plain] = [100, 250, 400].map(|x| placed(&mut s, [f64::from(x), 100.0, f64::from(x) + 100.0, 200.0], &png, "a.png"));
    s.execute("object.fittingOptions", &json!({"ids": [aware], "autoFit": true, "fitting": "contentAwareFit"})).unwrap();
    s.execute("object.fittingOptions", &json!({"ids": [aligned], "autoFit": true, "fitting": "fitProportionally", "align": 8})).unwrap();
    s.execute("object.displayQuality", &json!({"ids": [aligned], "mode": "fast"})).unwrap();
    let bytes = designcraft_engine::cmd::file_bytes(&s.doc().unwrap().doc).unwrap();
    let back = designcraft_engine::cmd::file_from(&bytes).unwrap();
    for id in [aware, aligned, plain] {
        assert_eq!(back.item(ItemId(id)).unwrap().graphic().unwrap(), &graphic(&s, id));
    }
    let written = serde_json::to_value(graphic(&s, plain)).unwrap();
    assert!(["contentAware", "display"].iter().all(|key| written.get(key).is_none()), "{written}");
    s.execute("prefs.set", &json!({"preserveObjectDisplay": true})).unwrap();
    let warnings = s.execute("file.exportIdml", &json!({})).unwrap()["warnings"].to_string();
    assert!(warnings.contains("Content-Aware Fit") && warnings.contains("display settings"), "{warnings}");
}

#[test]
fn clear_frame_fitting_options_clears_every_option() {
    let mut s = session();
    let id = placed(&mut s, [100.0, 100.0, 200.0, 200.0], &picture(40, 20, 0..0), "a.png");
    let options = json!({"ids": [id], "autoFit": true, "fitting": "fitProportionally", "align": 0, "crop": 5});
    s.execute("object.fittingOptions", &options).unwrap();
    let before = graphic(&s, id);
    s.execute("object.clearFittingOptions", &json!({"ids": [id]})).unwrap();
    let g = graphic(&s, id);
    assert_eq!((g.fitting_options(), g.xf), (Default::default(), before.xf), "the content stays");
}

/// An anchored graphic takes every fitting a graphic frame takes, and the text makes room for a new frame size.
#[test]
fn an_anchored_graphic_takes_every_fitting() {
    let mut s = session();
    let host = s.execute("frame.create", &json!({"rect": [36, 36, 300, 300], "content": "text", "text": "Before and after."})).unwrap();
    let id = placed(&mut s, [350.0, 36.0, 390.0, 96.0], &picture(40, 20, 0..0), "a.png");
    s.execute("anchored.insert", &json!({"ids": [id], "story": host["story"], "pos": 7})).unwrap();
    s.execute("anchored.select", &json!({"story": host["story"], "index": 0})).unwrap();
    let object = |s: &Session| {
        let d = &s.doc().unwrap().doc;
        d.stories.values().find_map(|st| st.objects.first()).unwrap().item.clone()
    };
    let content = |s: &Session| {
        let it = object(s);
        let g = it.graphic().unwrap();
        (it.inner_bounds(), g.xf.transform_rect_bbox(Rect::new(0.0, 0.0, g.size.0, g.size.1)))
    };
    for mode in ["fitContentToFrame", "fillProportionally", "contentAwareFit"] {
        s.execute("object.fit", &json!({"mode": mode})).unwrap();
        let (frame, picture) = content(&s);
        assert!(covers(picture, frame), "{mode}: {picture:?} in {frame:?}");
    }
    s.execute("object.fit", &json!({"mode": "fitProportionally"})).unwrap();
    s.execute("object.fit", &json!({"mode": "fitFrameToContent"})).unwrap();
    let (frame, picture) = content(&s);
    assert!(covers(picture, frame) && covers(frame, picture), "{picture:?} and {frame:?}");
    let at = object(&s).bounds();
    assert!(at.x0.abs() < 1e-6 && at.y0.abs() < 1e-6, "placed by its top left: {at:?}");
}

#[test]
fn container_and_content_step_through_a_group() {
    let mut s = session();
    let png = picture(40, 20, 0..0);
    let photo = placed(&mut s, [100.0, 100.0, 200.0, 200.0], &png, "a.png");
    let other = placed(&mut s, [250.0, 100.0, 350.0, 200.0], &png, "b.png");
    let group = s.execute("object.group", &json!({"ids": [photo, other]})).unwrap()["id"].as_u64().unwrap();
    let undo = steps(&s);
    let selected = |s: &Session| {
        let selection = &s.doc().unwrap().selection;
        (selection.items.iter().map(|id| id.0).collect::<Vec<_>>(), selection.content)
    };
    let select = |s: &mut Session, ids: &[u64]| {
        s.doc_mut().unwrap().selection = designcraft_doc::Selection::items(ids.iter().map(|&id| ItemId(id)).collect());
    };
    select(&mut s, &[photo, other]);
    let r = s.execute("select.content", &json!({})).unwrap();
    assert_eq!((selected(&s), &r["id"], &r["ids"]), ((vec![photo, other], true), &Value::Null, &json!([photo, other])), "both graphics");
    s.execute("select.container", &json!({})).unwrap();
    assert_eq!(selected(&s), (vec![photo, other], false));
    let r = s.execute("select.container", &json!({})).unwrap();
    assert_eq!((selected(&s), &r["id"], &r["ids"]), ((vec![group], false), &json!(group), &json!([group])), "their group, once");
    let r = s.execute("select.container", &json!({})).unwrap();
    assert_eq!((&r["changed"], &r["reason"], &r["unchanged"]), (&json!(false), &json!("Already at the top level"), &json!([group])));
    assert_eq!((&r["id"], &r["ids"]), (&Value::Null, &json!([group])), "no `id` where nothing moved");
    assert_eq!(selected(&s), (vec![group], false));
    let text = s.execute("frame.create", &json!({"rect": [400, 100, 500, 200], "content": "text", "caret": false})).unwrap()["id"].as_u64().unwrap();
    select(&mut s, &[text]);
    let r = s.execute("select.content", &json!({})).unwrap();
    assert_eq!((&r["changed"], &r["reason"]), (&json!(false), &json!("This frame has no separate content")));
    assert_eq!(steps(&s), undo + 1, "only the new frame is a step");
}

/// When Scaling: the text and the graphic take the scale, or the frames show the percentage.
#[test]
fn when_scaling_applies_to_the_content_or_adjusts_the_percentage() {
    for adjust in [false, true] {
        let mut s = session();
        s.execute("prefs.set", &json!({"whenScaling": if adjust { "adjustPercentage" } else { "applyToContent" }})).unwrap();
        let text = s.execute("frame.create", &json!({"rect": [100, 100, 200, 200], "content": "text", "text": "Scale me"})).unwrap();
        let photo = placed(&mut s, [250.0, 100.0, 350.0, 200.0], &picture(40, 20, 0..0), "a.png");
        let size = |s: &Session| {
            let d = &s.doc().unwrap().doc;
            let st = d.story(designcraft_doc::StoryId(text["story"].as_u64().unwrap())).unwrap();
            let (_, base) = d.styles.resolve_para(&st.paras[0]);
            d.styles.resolve_char(&base, st.char_format_at(0)).size
        };
        let percent = |s: &mut Session, id: &Value| s.execute("transform.info", &json!({"ids": [id]})).unwrap()["scaleX"].as_f64().unwrap();
        let (before, wide) = (size(&s), frame_and_content(&s, photo).1.width());
        s.execute("transform.set", &json!({"ids": [text["id"], photo], "scaleX": 150, "scaleY": 150})).unwrap();
        let shown = if adjust { 150.0 } else { 100.0 };
        for id in [&text["id"], &json!(photo)] {
            assert!((percent(&mut s, id) - shown).abs() < 1e-6, "adjust={adjust}: {}", percent(&mut s, id));
        }
        let grown = if adjust { 1.0 } else { 1.5 };
        assert!((size(&s) - before * grown).abs() < 1e-6, "adjust={adjust}: {} from {before}", size(&s));
        assert!((frame_and_content(&s, photo).1.width() - wide * grown).abs() < 1e-6);
        let bounds = s.doc().unwrap().doc.item(ItemId(photo)).unwrap().bounds();
        assert!((bounds.width() - 150.0).abs() < 1e-6, "the frame grows either way: {bounds:?}");
    }
    let mut s = session();
    let err = s.execute("prefs.set", &json!({"whenScaling": "sideways"})).unwrap_err().to_string();
    assert!(err.contains("whenScaling must be applyToContent or adjustPercentage"), "{err}");
}

#[test]
fn clearing_display_settings_reaches_parents_groups_and_text_in_one_step() {
    let mut s = session();
    let png = picture(40, 20, 0..0);
    let [grouped, other, anchored] = [100, 250, 400].map(|x| placed(&mut s, [f64::from(x), 400.0, f64::from(x) + 50.0, 450.0], &png, "a.png"));
    let r = s.execute("frame.create", &json!({"rect": [36, 36, 90, 90], "spread": {"kind": "parent", "index": 0}})).unwrap();
    let on_parent = r["id"].as_u64().unwrap();
    s.execute("file.place", &json!({"base64": base64_encode(&png), "name": "a.png", "frame": on_parent})).unwrap();
    let r = s.execute("object.displayQuality", &json!({"ids": [grouped, anchored, on_parent], "mode": "high"})).unwrap();
    assert_eq!(r, json!({"changed": 3, "skipped": []}));
    s.execute("object.group", &json!({"ids": [grouped, other]})).unwrap();
    let host = s.execute("frame.create", &json!({"rect": [36, 100, 300, 300], "content": "text", "text": "Before and after."})).unwrap();
    s.execute("anchored.insert", &json!({"ids": [anchored], "story": host["story"], "pos": 7})).unwrap();
    let own = |s: &Session| {
        let mut n = 0;
        for it in s.doc().unwrap().doc.placed_items() {
            n += usize::from(matches!(&it.content, Content::Graphic(g) if g.display != ObjectDisplay::UseView));
        }
        n
    };
    assert_eq!(own(&s), 3);
    let undo = steps(&s);
    assert_eq!(s.execute("object.clearDisplayQuality", &json!({})).unwrap(), json!({"cleared": 3}));
    assert_eq!((own(&s), steps(&s)), (0, undo + 1));
    assert_eq!(s.execute("object.clearDisplayQuality", &json!({})).unwrap(), json!({"cleared": 0}));
    assert_eq!(steps(&s), undo + 1, "nothing to clear, no step");
    s.execute("edit.undo", &json!({})).unwrap();
    assert_eq!(own(&s), 3);
}

/// Preserve Object-Level Display Settings decides whether a file holds the display settings of single graphics and
/// whether an opened one brings them. The open document keeps them either way, and so does its recovery data.
#[test]
fn display_settings_are_saved_only_while_they_are_preserved() {
    let dir = tempfile::tempdir().unwrap();
    let path = |name: &str| dir.path().join(name).to_string_lossy().into_owned();
    let mut s = session();
    let id = placed(&mut s, [100.0, 100.0, 200.0, 200.0], &picture(40, 20, 0..0), "a.png");
    s.execute("object.displayQuality", &json!({"ids": [id], "mode": "fast"})).unwrap();
    let preserve = |s: &mut Session, on: bool| s.execute("prefs.set", &json!({"preserveObjectDisplay": on})).unwrap();
    let held = |file: &str| {
        let d = designcraft_engine::cmd::file_from(&std::fs::read(file).unwrap()).unwrap();
        d.item(ItemId(id)).unwrap().graphic().unwrap().display
    };
    for (on, stored) in [(false, ObjectDisplay::UseView), (true, ObjectDisplay::Fast), (false, ObjectDisplay::UseView)] {
        preserve(&mut s, on);
        s.execute("file.saveACopy", &json!({"path": path("copy.designcraft")})).unwrap();
        s.execute("file.save", &json!({"path": path("own.designcraft")})).unwrap();
        assert_eq!((held(&path("copy.designcraft")), held(&path("own.designcraft"))), (stored, stored), "{on}");
        assert_eq!((graphic(&s, id).display, s.doc().unwrap().is_dirty()), (ObjectDisplay::Fast, false), "{on}");
    }
    preserve(&mut s, true);
    s.execute("file.save", &json!({})).unwrap();
    for (on, shown) in [(false, ObjectDisplay::UseView), (true, ObjectDisplay::Fast)] {
        let mut other = Session::new();
        preserve(&mut other, on);
        other.execute("file.open", &json!({"path": path("own.designcraft")})).unwrap();
        assert_eq!((graphic(&other, id).display, other.doc().unwrap().is_dirty()), (shown, false), "{on}");
    }
    preserve(&mut s, false);
    s.execute("transform.move", &json!({"ids": [id], "dx": 5, "dy": 0})).unwrap();
    s.execute("file.recovery.save", &json!({"dir": path("recovery")})).unwrap();
    let mut after = Session::new();
    after.execute("file.recovery.open", &json!({"dir": path("recovery")})).unwrap();
    assert_eq!(graphic(&after, id).display, ObjectDisplay::Fast, "recovered as it was open");
}

/// A graphic's display setting is for the screen: an exported picture of the page is the same with it.
#[test]
fn an_export_ignores_display_settings() {
    let mut s = session();
    let id = placed(&mut s, [100.0, 100.0, 200.0, 200.0], &picture(40, 20, 10..30), "a.png");
    let export = |s: &mut Session| s.execute("file.exportPng", &json!({"ppi": 72})).unwrap()["images"][0]["base64"].clone();
    let before = export(&mut s);
    s.execute("object.displayQuality", &json!({"ids": [id], "mode": "fast"})).unwrap();
    assert!(before.is_string() && export(&mut s) == before);
}

/// An object style gives frames its Frame Fitting Options and refits them; frames with options of their own keep them
/// when the style changes.
#[test]
fn an_object_style_gives_frames_its_fitting_options() {
    let mut s = session();
    let png = picture(40, 20, 0..0);
    let [follows, own] = [100, 250].map(|x| placed(&mut s, [f64::from(x), 100.0, f64::from(x) + 100.0, 200.0], &png, "a.png"));
    let fitting = json!({"fitting": "fitProportionally", "align": 0});
    s.execute("style.object.create", &json!({"name": "Photo", "fromSelection": false, "frameFitting": fitting})).unwrap();
    s.execute("style.object.apply", &json!({"name": "Photo", "ids": [follows, own]})).unwrap();
    let (frame, content) = frame_and_content(&s, follows);
    assert!(covers(frame, content) && (content.y0 - frame.y0).abs() < 1e-6, "{content:?} in {frame:?}");
    s.execute("object.fittingOptions", &json!({"ids": [own], "align": 8})).unwrap();
    s.execute("style.object.edit", &json!({"name": "Photo", "frameFitting": {"fitting": "fillProportionally"}})).unwrap();
    assert_eq!((graphic(&s, follows).auto_fit, graphic(&s, own).auto_fit), (Fitting::FillProportionally, Fitting::FitProportionally));
    let (frame, content) = frame_and_content(&s, follows);
    assert!(covers(content, frame), "fitted again: {content:?} in {frame:?}");
    assert!(s.execute("style.object.edit", &json!({"name": "Photo", "frameFitting": {"size": 3}})).is_err());
    let bytes = designcraft_engine::cmd::file_bytes(&s.doc().unwrap().doc).unwrap();
    let back = designcraft_engine::cmd::file_from(&bytes).unwrap();
    let style = |d: &designcraft_doc::Document| d.styles.object_style("Photo").unwrap().frame_fitting;
    assert_eq!(style(&back), style(&s.doc().unwrap().doc));
    let idml = designcraft_idml::import_idml(&designcraft_idml::export_idml(&back)).unwrap();
    assert_eq!(style(&idml), style(&back));
}
