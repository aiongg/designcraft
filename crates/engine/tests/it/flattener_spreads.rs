//! Spread Flattening: which spreads follow the output's preset, which are output without their
//! transparency and which have settings of their own, and what that leaves alone.

use std::sync::atomic::AtomicBool;

use designcraft_doc::{Document, FlattenerSettings, SpreadFlatten};
use designcraft_engine::Session;
use designcraft_engine::flattener::{self, PreviewedSpread};
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, params: Value) -> Value {
    s.execute(id, &params).unwrap_or_else(|e| panic!("{id} {params}: {e}"))
}

/// A document of `pages` single pages, 240 pt square.
fn pages(pages: usize) -> Session {
    let mut s = Session::new();
    run(&mut s, "file.new", json!({"pages": pages, "facingPages": false, "width": 240, "height": 240}));
    s
}

/// A 50 % black square on `spread` (`{"kind", "index"}`).
fn glass(s: &mut Session, spread: Value) -> u64 {
    let id = run(s, "frame.create", json!({"spread": spread, "rect": [40, 40, 120, 120], "content": "unassigned"}))["id"].as_u64().unwrap();
    run(s, "object.fill", json!({"swatch": "[Black]", "ids": [id]}));
    run(s, "object.opacity", json!({"ids": [id], "opacity": 0.5}));
    id
}

fn on(si: usize) -> Value {
    json!({"kind": "doc", "index": si})
}

fn set(s: &mut Session, spreads: Value, mode: &str) {
    let settings = (mode == "custom").then(|| json!({"gradientPpi": 100}));
    run(s, "layout.spreadFlattening", json!({"spreads": spreads, "mode": mode, "settings": settings}));
}

fn doc(s: &Session) -> &Document {
    &s.doc().unwrap().doc
}

/// Each spread's override, by its id.
fn overrides(d: &Document) -> Vec<&'static str> {
    d.spreads.iter().map(|sp| flattener::override_id(sp.flatten)).collect()
}

fn undo_steps(s: &Session) -> usize {
    s.doc().unwrap().history.undo.len()
}

/// Several spreads change in one undo step, a repeat of what they have in none, and the overrides
/// come back from a saved file with their settings.
#[test]
fn an_override_is_one_undo_step_and_is_saved() {
    let mut s = pages(3);
    let steps = undo_steps(&s);
    set(&mut s, json!([2, 0, 2]), "custom");
    set(&mut s, json!([0, 2]), "custom");
    assert_eq!((overrides(doc(&s)), undo_steps(&s)), (vec!["custom", "default", "custom"], steps + 1));
    set(&mut s, json!([1]), "none");

    let stored = serde_json::to_vec(doc(&s)).unwrap();
    let back: Document = serde_json::from_slice(&stored).unwrap();
    let flatten = |d: &Document| d.spreads.iter().map(|sp| sp.flatten).collect::<Vec<_>>();
    assert_eq!(flatten(&back), flatten(doc(&s)));
    let read = run(&mut s, "layout.getSpreadFlattening", json!({"spread": 2}));
    assert_eq!((&read["spreads"][0]["override"], &read["spreads"][0]["settings"]["gradientPpi"]), (&json!("custom"), &json!(100)));

    run(&mut s, "edit.undo", json!({}));
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(overrides(doc(&s)), ["default"; 3]);
}

/// A stored value this build can't use reads as no override; the document opens.
#[test]
fn a_stored_override_that_makes_no_sense_reads_as_default() {
    let mut s = pages(1);
    set(&mut s, json!([0]), "custom");
    let good = serde_json::to_value(doc(&s)).unwrap();
    assert_eq!(overrides(&serde_json::from_value(good.clone()).unwrap()), ["custom"]);
    for bad in [
        json!({"mode": "later"}),
        json!("none"),
        json!(7),
        json!(null),
        json!({"mode": "custom"}),
        json!({"mode": "custom", "settings": {"lineArtPpi": -1}}),
        json!({"mode": "custom", "settings": {"lineArtPpi": 1e300}}),
        json!({"mode": "custom", "settings": {"rasterVectorBalance": 101}}),
    ] {
        let mut stored = good.clone();
        stored["spreads"][0]["flatten"] = bad.clone();
        let d: Document = serde_json::from_value(stored).unwrap_or_else(|e| panic!("{bad}: {e}"));
        assert_eq!(overrides(&d), ["default"], "{bad}");
    }
}

#[test]
fn a_refused_override_changes_nothing() {
    let mut s = pages(2);
    let before = (overrides(doc(&s)), undo_steps(&s));
    for (params, says) in [
        (json!({"spreads": [0, 99], "mode": "none"}), "no such spread"),
        (json!({"spreads": [-1], "mode": "none"}), "whole number"),
        (json!({"spreads": [{"kind": "parent", "index": 0}], "mode": "none"}), "parent spreads are not exported"),
        (json!({"spreads": [], "mode": "none"}), "`spreads`"),
        (json!({"mode": "none"}), "`spreads`"),
        (json!({"spreads": [0], "mode": "sideways"}), "`mode`"),
        (json!({"spreads": [0], "mode": "custom"}), "`settings` needed"),
        (json!({"spreads": [0], "mode": "custom", "preset": "nope"}), "nope"),
        (json!({"spreads": [0], "mode": "custom", "settings": []}), "`settings`"),
        (json!({"spreads": [0], "mode": "custom", "settings": {"lineArtPpi": 10}}), "`lineArtPpi`"),
        (json!({"spreads": [0], "mode": "custom", "settings": {"lineArtPpi": 1e12}}), "`settings`"),
    ] {
        let e = s.execute("layout.spreadFlattening", &params).unwrap_err().to_string();
        assert!(e.contains(says), "{params}: {e}");
        assert_eq!((overrides(doc(&s)), undo_steps(&s)), before, "{params}");
    }
}

/// Pages keep the override of their spread while the spreads around them change, and no page gets
/// one it wasn't given: a spread put together from pages that differ follows the preset.
#[test]
fn overrides_stay_with_their_pages() {
    let mut s = pages(3);
    set(&mut s, json!([1]), "none");
    set(&mut s, json!([2]), "custom");
    run(&mut s, "layout.pages.insert", json!({"count": 1, "after": 0}));
    assert_eq!(overrides(doc(&s)), ["default", "default", "none", "custom"]);
    run(&mut s, "layout.pages.duplicateSpread", json!({"spread": 2}));
    assert_eq!(overrides(doc(&s)), ["default", "default", "none", "none", "custom"]);

    // Facing pages: 1, 2-3, 4-5.
    let mut s = Session::new();
    run(&mut s, "file.new", json!({"pages": 5, "facingPages": true}));
    set(&mut s, json!([1]), "none");
    let mut split = doc(&s).clone();
    split.split_spread(1).unwrap();
    assert_eq!(overrides(&split), ["default", "none", "none", "default"]);
    let mut joined = split.clone();
    joined.page_to_spread(1, 0).unwrap();
    assert_eq!(overrides(&joined), ["default", "none", "default"], "the spread a page joins keeps its own");
    let mut shifted = doc(&s).clone();
    shifted.insert_pages(None, 1, None).unwrap();
    assert!(!overrides(&shifted).contains(&"none"), "2 and 3 now share spreads with pages that had none");
}

/// However pages are inserted, deleted and moved: a spread has the override that all its earlier pages had,
/// and none when they differ or it has none. Kept beside the document: what each page had before the edit.
#[test]
fn no_edit_of_the_pages_loses_or_spreads_an_override() {
    let overrides = [
        None,
        Some(SpreadFlatten::None),
        Some(SpreadFlatten::Custom { settings: FlattenerSettings::from_ppi(100.0) }),
        Some(SpreadFlatten::Custom { settings: FlattenerSettings::from_ppi(200.0) }),
    ];
    for seed in 0..200_u64 {
        let mut s = Session::new();
        run(&mut s, "file.new", json!({"pages": 6, "facingPages": seed % 2 == 0}));
        let mut d = doc(&s).clone();
        let mut state = seed;
        // A linear congruential generator; its high bits are the random ones.
        let mut below = |n: usize| {
            state = state.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            (state >> 33) as usize % n
        };
        let mut done = Vec::new();
        for _ in 0..12 {
            let si = below(d.spreads.len());
            std::sync::Arc::make_mut(&mut d.spreads[si]).flatten = overrides[below(4)];
            let had: std::collections::HashMap<_, _> = d.spreads.iter().flat_map(|sp| sp.pages.iter().map(|p| (p.id, sp.flatten))).collect();
            let (n, a, b) = (d.page_count(), below(d.page_count()), below(d.page_count()));
            done.push(match below(4) {
                0 => {
                    let after = a.checked_sub(1);
                    d.insert_pages(after, 1 + b % 3, None).unwrap();
                    format!("insert {} after {after:?}", 1 + b % 3)
                }
                1 if n > 2 => {
                    d.delete_pages(&[a]).unwrap();
                    format!("delete {a}")
                }
                2 => {
                    d.move_pages(&[a, b], below(n + 1)).unwrap();
                    format!("move {a} and {b}")
                }
                _ => {
                    d.move_page(a, b).unwrap();
                    format!("move {a} to {b}")
                }
            });
            for (si, sp) in d.spreads.iter().enumerate() {
                let before: Vec<_> = sp.pages.iter().filter_map(|p| had.get(&p.id).copied()).collect();
                let agreed = before.first().copied().flatten().filter(|f| before.iter().all(|other| *other == Some(*f)));
                assert_eq!(sp.flatten, agreed, "seed {seed}, spread {si}, after {done:?}");
            }
        }
    }
}

fn preview(s: &Session, d: &Document, si: usize, default: Option<&FlattenerSettings>, ignore: bool) -> PreviewedSpread {
    flattener::preview(d, &s.cache, si, default, ignore, &AtomicBool::new(false)).unwrap().expect("not cancelled")
}

/// Which settings a spread is flattened with, for each override, with a preset chosen or none, and with overrides
/// followed or ignored. A spread set to None shows what it loses and isn't flattened.
#[test]
fn the_preview_follows_the_override_unless_told_to_ignore_it() {
    let mut s = pages(3);
    let ids: Vec<u64> = (0..3).map(|si| glass(&mut s, on(si))).collect();
    set(&mut s, json!([1]), "none");
    set(&mut s, json!([2]), "custom");
    let preset = FlattenerSettings { gradient_ppi: 77, ..Default::default() };
    for default in [None, Some(&preset)] {
        for ignore in [false, true] {
            let job = flattener::job(doc(&s), default, ignore);
            for (si, id) in ids.iter().enumerate() {
                let p = preview(&s, doc(&s), si, default, ignore);
                let case = format!("spread {si}, preset {}, ignore {ignore}: {p:?}", default.is_some());
                let own = (si == 2 && !ignore).then_some(100);
                assert_eq!(p.flattening.settings.map(|x| x.gradient_ppi), own.or(default.map(|x| x.gradient_ppi)), "{case}");
                assert_eq!(p.flattening.settings.as_ref(), job.job.settings(si), "{case}");
                assert_eq!(p.flattening.flattened, p.flattening.settings.is_some() && (si != 1 || ignore), "{case}");
                assert_eq!(p.transparent.iter().map(|(id, _)| id.0).collect::<Vec<_>>(), [*id], "{case}");
                assert_eq!((p.flatten.is_some(), p.ignored), (si != 0 && !ignore, si != 0 && ignore), "{case}");
            }
        }
    }
}

/// The copy that is output has no transparency on the spread set to None, neither its own nor its parent's nor of
/// objects anchored in its text; the spreads that share the parent and the story keep theirs, and the
/// document is untouched.
#[test]
fn only_the_spread_set_to_none_loses_its_transparency() {
    let mut s = pages(2);
    let own = glass(&mut s, on(0));
    let other = glass(&mut s, on(1));
    let on_parent = glass(&mut s, json!({"kind": "parent", "index": 0}));
    // A story of two frames, one on each page, with a transparent object anchored in each.
    let frame = |s: &mut Session, si: usize, text: &str| {
        run(s, "frame.create", json!({"spread": on(si), "rect": [20, 130, 220, 225], "content": "text", "text": text}))["id"].as_u64().unwrap()
    };
    let first = frame(&mut s, 0, "One\nTwo");
    let second = frame(&mut s, 1, "");
    run(&mut s, "text.thread", json!({"from": first, "to": second}));
    let sid = doc(&s).item(designcraft_doc::ItemId(first)).unwrap().text_frame().unwrap().story;
    let mut d = doc(&s).clone();
    let next = d.alloc();
    let anchored = |id: u64, d: &Document| {
        let mut it = d.item(designcraft_doc::ItemId(own)).unwrap().clone();
        it.id = designcraft_doc::ItemId(id);
        designcraft_doc::AnchoredObject::new(it, Default::default())
    };
    // 80 pt tall each: the frames hold one line each, so "Two" is in the second.
    let (one, two) = (anchored(next, &d), anchored(d.alloc(), &d));
    let (id_one, id_two) = (one.item.id, two.item.id);
    let st = d.story_mut(sid).unwrap();
    st.insert_object(4, two);
    st.insert_object(0, one);
    st.rev += 1;
    let placed = |id| s.cache.get(&d, sid, None).frames.iter().position(|f| f.objects.iter().any(|o| o.object.item.id == id));
    assert_eq!((placed(id_one), placed(id_two)), (Some(0), Some(1)), "one object in each frame");

    std::sync::Arc::make_mut(&mut d.spreads[0]).flatten = Some(SpreadFlatten::None);
    let before = serde_json::to_vec(&d).unwrap();
    let mut job = flattener::job(&d, None, false);
    let out = job.document(&d, &s.cache).unwrap().into_owned();
    assert_eq!(serde_json::to_vec(&d).unwrap(), before);

    let shown =
        |d: &Document, si: usize| d.shown_parent_items(designcraft_doc::SpreadRef::Doc(si), 0).iter().map(|p| p.item.opacity).collect::<Vec<_>>();
    let opacity = |id: u64| out.item(designcraft_doc::ItemId(id)).unwrap().opacity;
    assert_eq!((opacity(own), opacity(other), opacity(on_parent)), (1.0, 0.5, 0.5));
    assert_eq!((shown(&out, 0), shown(&out, 1)), (vec![1.0], vec![0.5]));
    let in_text = |id| out.anchored_items().into_iter().find(|(_, it)| it.id == id).unwrap().1.opacity;
    assert_eq!((in_text(id_one), in_text(id_two)), (1.0, 0.5));
}

/// What an export does to each spread, with and without a preset, at a version that keeps transparency and
/// at one that can't, with overrides followed and ignored.
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn exports_follow_the_overrides_unless_told_to_ignore_them() {
    let mut s = pages(3);
    for si in 0..3 {
        glass(&mut s, on(si));
    }
    set(&mut s, json!([1]), "none");
    set(&mut s, json!([2]), "custom");
    let before = serde_json::to_vec(doc(&s)).unwrap();
    let low = 72;
    // The export, whether each page keeps transparency, and the gradient resolution the first and last were flattened with.
    let cases = [
        (json!({}), [true, false, false], [None, Some(100)]),
        (json!({"ignoreSpreadOverrides": true}), [true, true, true], [None, None]),
        (json!({"compatibility": "1.3", "flatten": "low"}), [false; 3], [Some(low), Some(100)]),
        (json!({"compatibility": "1.3", "flatten": "low", "ignoreSpreadOverrides": true}), [false; 3], [Some(low), Some(low)]),
    ];
    for (params, live, ppi) in cases {
        let ignore = params["ignoreSpreadOverrides"] == true;
        let r = run(&mut s, "file.exportPdf", params.clone());
        let pdf = designcraft_engine::cmd::base64_decode(r["base64"].as_str().unwrap());
        let transparent = [0, 1, 2].map(|i| designcraft_pdf::analyze_page(&pdf, i, &FlattenerSettings::default()).unwrap().transparent);
        assert_eq!(transparent, live, "{params}");
        let spreads = &r["flattening"]["spreads"];
        assert_eq!([0, 2].map(|i| spreads[i]["settings"]["gradientPpi"].as_u64()), ppi, "{params}");
        let followed = [0, 1, 2].map(|i| spreads[i]["override"].as_str().unwrap().to_owned());
        assert_eq!(followed, if ignore { ["default"; 3] } else { ["default", "none", "custom"] }, "{params}");
        assert_eq!(r["flattening"]["ignoredOverrides"], if ignore { 2 } else { 0 }, "{params}");
        assert_eq!(r["warnings"].to_string().contains("were ignored"), ignore, "{params}");
    }
    assert_eq!(serde_json::to_vec(doc(&s)).unwrap(), before, "exporting leaves the document alone");
}

/// A placed file can keep transparency of its own on a spread set to None. The parent text under it
/// is output from a copy of the parent, and the report and the warnings name the parent's item.
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn an_export_names_parent_items_by_their_own_ids() {
    let mut s = pages(1);
    glass(&mut s, on(0));
    let placed = run(&mut s, "file.exportPdf", json!({}))["base64"].clone();

    let mut s = pages(1);
    let parent = json!({"kind": "parent", "index": 0});
    // Its opacity is why the parent is copied.
    glass(&mut s, parent.clone());
    let text = run(&mut s, "frame.create", json!({"spread": parent, "rect": [30, 50, 130, 110], "content": "text", "text": "Under it"}));
    let text = text["id"].as_u64().unwrap();
    run(&mut s, "file.place", json!({"base64": placed, "name": "glass.pdf", "x": 0, "y": 0}));
    set(&mut s, json!([0]), "none");

    let r = run(&mut s, "file.exportPdf", json!({"compatibility": "1.3"}));
    let affected = r["flattening"]["spreads"][0]["affected"].as_array().unwrap();
    assert!(affected.contains(&json!(text)), "{}", r["flattening"]);
    let warnings = r["warnings"].to_string();
    assert!(warnings.contains(&format!("because they overlap transparency: ids {text}.")), "{warnings}");
}
