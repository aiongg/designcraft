//! What the Preflight panel shows and the output commands ask of a preflight: the help for each
//! kind of issue, the page range, the row limit, the reports and the `preflight` key.

use designcraft_engine::Session;
use designcraft_engine::cmd::preflight::info::info_of;
use designcraft_engine::preflight_profile::RULES;
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id}: {e}"))
}

/// A frame of text; `rect` too small for `text` leaves some of it overset.
fn text_frame(s: &mut Session, rect: Value, text: &str) -> Value {
    run(s, "frame.create", json!({"rect": rect, "content": "text", "text": text}))["id"].clone()
}

/// A document with one error (overset text) and one warning (an empty text frame). Returns the
/// overset frame.
fn one_error_one_warning(s: &mut Session) -> Value {
    run(s, "file.new", json!({"pages": 1}));
    text_frame(s, json!([72, 400, 200, 500]), "");
    text_frame(s, json!([72, 72, 200, 100]), &"more words than fit ".repeat(20))
}

/// A folder for one test's files, emptied first.
fn folder(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("dc-preflight-panel-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn every_kind_of_issue_has_its_help() {
    for kind in RULES.iter().flat_map(|r| r.kinds) {
        assert!(info_of(kind).is_some_and(|i| !i.why.is_empty() && !i.fix.is_empty()), "{kind}");
    }
}

#[test]
fn the_preflight_key_warns_about_errors_or_stops_the_output() {
    let mut s = Session::new();
    let overset = one_error_one_warning(&mut s);
    let dir = folder("gate");
    let (pdf, package) = (dir.join("out.pdf"), dir.join("package"));
    let preflight_warnings = |r: &Value| r["warnings"].as_array().unwrap().iter().filter(|w| w.as_str().unwrap().starts_with("Preflight")).count();
    let export = |s: &mut Session, gate: Value| s.execute("file.exportPdf", &json!({"path": pdf.to_string_lossy(), "preflight": gate}));

    assert!(export(&mut s, json!("maybe")).unwrap_err().to_string().contains("off, warn or block"));
    let refused = export(&mut s, json!("block")).unwrap_err().to_string();
    assert!(refused.contains("1 errors") && refused.contains("[Basic]"), "{refused}");
    let packed = s.execute("file.package", &json!({"dir": package.to_string_lossy(), "preflight": "block"}));
    assert!(packed.is_err());
    assert!(s.execute("file.print", &json!({"dryRun": true, "preflight": "block"})).is_err());
    assert!(std::fs::read_dir(&dir).unwrap().next().is_none(), "a refused output writes nothing");

    assert_eq!(preflight_warnings(&export(&mut s, json!("warn")).unwrap()), 1);
    assert_eq!(preflight_warnings(&export(&mut s, Value::Null).unwrap()), 0, "no check without the key");

    // Only the warning is left.
    run(&mut s, "selection.set", json!({"ids": [overset]}));
    run(&mut s, "edit.clear", json!({}));
    export(&mut s, json!("block")).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// The issues of `kind` in a result of `preflight.run`.
fn of_kind(r: &Value, kind: &str) -> Vec<Value> {
    r["issues"].as_array().unwrap().iter().filter(|i| i["kind"] == kind).cloned().collect()
}

fn select_text(s: &mut Session, story: &Value, from: usize, to: usize) {
    run(s, "text.select", json!({"story": story, "anchor": from, "focus": to}));
}

/// Text that is not on a page is in none of the other rules: what a frame has no room for, and
/// what a condition hides.
#[test]
fn text_that_does_not_show_is_not_examined() {
    let mut s = Session::new();
    run(&mut s, "file.new", json!({"pages": 1}));
    // No font has the last character of the first story, whose end is overset.
    let long = format!("{}\u{F0B00}", "words that do not fit ".repeat(30));
    text_frame(&mut s, json!([72, 72, 200, 100]), &long);
    let shown = "Shown. ";
    let text = format!("{shown}\u{F0B01} in a font nobody has");
    let story = run(&mut s, "frame.create", json!({"rect": [72, 200, 500, 300], "content": "text", "text": text}))["story"].clone();
    select_text(&mut s, &story, shown.len(), text.len());
    run(&mut s, "type.char", json!({"attrs": {"fontFamily": "Not Installed Anywhere", "fill": "[Registration]"}}));
    run(&mut s, "condition.new", json!({"name": "Draft"}));
    run(&mut s, "condition.apply", json!({"name": "Draft"}));

    let kinds = ["missingGlyphs", "missingFont", "registrationUsed"];
    let found = |s: &mut Session| {
        let r = run(s, "preflight.run", json!({}));
        assert_eq!(of_kind(&r, "overset").len(), 1, "{r}");
        kinds.map(|k| of_kind(&r, k).len())
    };
    assert_eq!(found(&mut s), [1, 1, 1], "the condition is visible");
    run(&mut s, "condition.options", json!({"name": "Draft", "visible": false}));
    assert_eq!(found(&mut s), [0, 0, 0], "the condition is hidden");
}

#[test]
fn lost_table_rows_are_named_alike_by_preflight_and_the_export() {
    let mut s = Session::new();
    run(&mut s, "file.new", json!({"pages": 1}));
    let story = run(&mut s, "frame.create", json!({"rect": [50, 50, 300, 150], "content": "text", "text": ""}))["story"].clone();
    select_text(&mut s, &story, 0, 0);
    run(&mut s, "table.insert", json!({"rows": 7, "cols": 2}));
    run(&mut s, "table.setRowHeight", json!({"rows": [0, 6], "height": 19, "mode": "atLeast"}));
    let r = run(&mut s, "preflight.run", json!({}));
    let message = of_kind(&r, "overset")[0]["message"].as_str().unwrap().to_owned();
    assert!(message.starts_with("Overset table: ") && message.contains("of 7") && !message.contains("character"), "{message}");
    let r = run(&mut s, "file.exportPdf", json!({}));
    assert!(r["warnings"].as_array().unwrap().iter().any(|w| w.as_str().unwrap().contains(&message)), "{message}: {r}");
}

#[test]
fn registration_is_reported_once_per_object_but_for_thin_strokes() {
    let mut s = Session::new();
    run(&mut s, "file.new", json!({"pages": 2, "facingPages": false}));
    let frame = |s: &mut Session, p: Value| run(s, "frame.create", p)["id"].clone();
    let filled = frame(&mut s, json!({"rect": [72, 72, 172, 172]}));
    run(&mut s, "object.fill", json!({"swatch": "[Registration]", "ids": [filled]}));
    let stroked = frame(&mut s, json!({"rect": [72, 200, 172, 300]}));
    run(&mut s, "object.stroke", json!({"swatch": "[Registration]", "weight": 0.25, "ids": [stroked]}));
    let plain = frame(&mut s, json!({"rect": [72, 320, 172, 420]}));
    run(&mut s, "object.fill", json!({"swatch": "[Black]", "ids": [plain]}));
    let text = run(&mut s, "frame.create", json!({"rect": [72, 440, 300, 500], "content": "text", "text": "Marks"}));
    select_text(&mut s, &text["story"], 0, 5);
    run(&mut s, "type.char", json!({"attrs": {"fill": "[Registration]"}}));
    let parent = frame(&mut s, json!({"spread": {"kind": "parent", "index": 0}, "rect": [300, 72, 400, 172]}));
    run(&mut s, "object.fill", json!({"swatch": "[Registration]", "ids": [parent]}));

    let items = |s: &mut Session| {
        let r = run(s, "preflight.run", json!({}));
        let mut ids: Vec<u64> = of_kind(&r, "registrationUsed").iter().map(|i| i["item"].as_u64().unwrap()).collect();
        ids.sort_unstable();
        ids
    };
    let expect = |ids: &[&Value]| {
        let mut ids: Vec<u64> = ids.iter().map(|i| i.as_u64().unwrap()).collect();
        ids.sort_unstable();
        ids
    };
    assert_eq!(items(&mut s), expect(&[&filled, &stroked, &text["id"], &parent]));
    let profile = json!({"color": {"registration": {"on": true, "strokeAllowedUpTo": 0.5}}});
    run(&mut s, "preset.save", json!({"kind": "preflight", "name": "Marks by hand", "settings": profile}));
    run(&mut s, "preflight.setProfile", json!({"name": "Marks by hand"}));
    assert_eq!(items(&mut s), expect(&[&filled, &text["id"], &parent]));
}

#[test]
fn a_report_has_every_issue_and_the_help_once_per_kind() {
    let mut s = Session::new();
    one_error_one_warning(&mut s);
    for i in 0..30 {
        text_frame(&mut s, json!([300 + i, 72, 320 + i, 100]), "");
    }
    let r = run(&mut s, "preflight.run", json!({"rowLimit": 25}));
    assert_eq!(of_kind(&r, "emptyText").len(), 25);
    assert_eq!(r["capped"], json!([{"kind": "emptyText", "total": 31, "shown": 25}]));
    assert_eq!(r["warnings"], 31, "the counts are of what was found");

    let dir = folder("report");
    let write = |s: &mut Session, name: &str| {
        let path = dir.join(name);
        run(s, "preflight.report", json!({"path": path.to_string_lossy()}));
        std::fs::read(path).unwrap()
    };
    let text = String::from_utf8(write(&mut s, "check.txt")).unwrap();
    assert_eq!(text.matches("Warning, page 1: Empty text frame").count(), 31);
    assert_eq!(text.matches(info_of("emptyText").unwrap().why).count(), 1);
    let at = |part: &str| text.find(part).unwrap_or_else(|| panic!("{part} in {text}"));
    let order = ["Preflight report", "Profile: [Basic]", "Statistics", "Text (32)", "Overset text (1)", "This report lists"].map(at);
    assert!(order.is_sorted(), "{order:?}");
    assert!(write(&mut s, "check.pdf").starts_with(b"%PDF"));

    let gone = dir.join("no such folder").join("check.txt");
    let e = s.execute("preflight.report", &json!({"path": gone.to_string_lossy()})).unwrap_err().to_string();
    assert!(e.contains("no such folder"), "{e}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// Pseudo-random numbers, the same on every run.
struct Random(u64);

impl Random {
    fn below(&mut self, n: usize) -> usize {
        self.0 = self.0.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        ((self.0 >> 33) as usize) % n
    }
    fn one_in(&mut self, n: usize) -> bool {
        self.below(n) == 0
    }
}

/// An object of a generated document with one issue, as the test knows it.
struct Known {
    kind: &'static str,
    item: u64,
    /// The pages it is on: its page, or those that show the parent page it is on. None on the
    /// pasteboard.
    pages: Vec<usize>,
    /// On pages that hide parent objects only.
    hidden_on: Vec<usize>,
    on_parent: bool,
    layer: usize,
    nonprinting: bool,
    pasteboard: bool,
}

/// Page ranges, the scope and the row limit together, against a filter written from the rules
/// alone: over documents with objects on pages, parent pages, hidden and nonprinting layers and
/// the pasteboard.
#[test]
fn page_range_scope_and_row_limit_match_an_independent_filter() {
    const PAGES: usize = 7;
    for seed in 0..12 {
        let mut rnd = Random(seed);
        let mut s = Session::new();
        run(&mut s, "file.new", json!({"pages": PAGES, "facingPages": false, "width": 400, "height": 400}));
        run(&mut s, "layout.parents.new", json!({}));
        let layers = generated_layers(&mut s);
        let mut known = generated_objects(&mut s, &mut rnd, PAGES, &layers);
        generated_parents(&mut s, &mut rnd, &mut known);
        for _ in 0..12 {
            let named: Vec<usize> = (0..PAGES).filter(|_| rnd.one_in(3)).collect();
            let range = named.iter().rev().map(|p| (p + 1).to_string()).collect::<Vec<_>>().join(", ");
            let layer_scope = rnd.below(3);
            let (nonprinting, pasteboard, limit) = (rnd.one_in(2), rnd.one_in(2), 1 + rnd.below(4));
            let r = run(
                &mut s,
                "preflight.run",
                json!({"pages": range, "rowLimit": limit, "nonPrinting": nonprinting, "pasteboard": pasteboard,
                    "layers": ["all", "visible", "visiblePrintable"][layer_scope]}),
            );
            // Layer 1 is hidden and layer 2 doesn't print.
            let in_scope = |k: &&Known| {
                (layer_scope == 0 || k.layer != 1)
                    && (layer_scope != 2 || k.layer != 2)
                    && (nonprinting || !k.nonprinting)
                    && (pasteboard || !k.pasteboard)
                    && (!k.on_parent || !k.pages.is_empty() || (nonprinting && !k.hidden_on.is_empty()))
            };
            let on = |k: &&Known| {
                let pages = if k.pages.is_empty() { &k.hidden_on } else { &k.pages };
                named.is_empty() || pages.iter().any(|p| named.contains(p))
            };
            let scoped: Vec<&Known> = known.iter().filter(in_scope).collect();
            let listed: Vec<&Known> = scoped.iter().copied().filter(on).collect();
            let says = format!("seed {seed}, pages {range:?}, {layer_scope} {nonprinting} {pasteboard} {limit}: {r}");
            if !named.is_empty() {
                assert_eq!(r["outOfRange"], scoped.len() - listed.len(), "{says}");
            }
            for kind in ["emptyText", "registrationUsed"] {
                // By page, objects of parent pages last; the messages are alike, so then by id.
                let mut rows: Vec<(bool, usize, u64)> = listed
                    .iter()
                    .filter(|k| k.kind == kind)
                    .map(|k| (k.on_parent, if k.on_parent { 0 } else { k.pages.first().copied().unwrap_or(0) }, k.item))
                    .collect();
                rows.sort_unstable();
                let capped = r["capped"].as_array().unwrap().iter().find(|c| c["kind"] == kind);
                assert_eq!(capped.map(|c| c["total"].as_u64().unwrap() as usize), (rows.len() > limit).then_some(rows.len()), "{kind}, {says}");
                rows.truncate(limit);
                let mut expected: Vec<u64> = rows.iter().map(|r| r.2).collect();
                let mut got: Vec<u64> = of_kind(&r, kind).iter().map(|i| i["item"].as_u64().unwrap()).collect();
                expected.sort_unstable();
                got.sort_unstable();
                assert_eq!(got, expected, "{kind}, {says}");
            }
        }
    }
}

/// The document's layer, a hidden one and one that doesn't print.
fn generated_layers(s: &mut Session) -> Vec<designcraft_doc::LayerId> {
    run(s, "layer.new", json!({}));
    run(s, "layer.new", json!({}));
    let d = std::sync::Arc::make_mut(&mut s.doc_mut().unwrap().doc);
    d.layers[1].visible = false;
    d.layers[2].printable = false;
    d.layers.iter().map(|l| l.id).collect()
}

/// Empty text frames and objects filled with [Registration] on the pages, the pasteboard and the
/// two parent pages. `pages` of one on a parent page is that parent's index until
/// [`generated_parents`] sets it.
fn generated_objects(s: &mut Session, rnd: &mut Random, pages: usize, layers: &[designcraft_doc::LayerId]) -> Vec<Known> {
    let mut known = Vec::new();
    for n in 0..14 {
        let on_parent = rnd.one_in(3);
        let at = if on_parent { rnd.below(2) } else { rnd.below(pages) };
        let spread = if on_parent { json!({"kind": "parent", "index": at}) } else { json!(at) };
        let pasteboard = !on_parent && rnd.one_in(5);
        let x = if pasteboard { 500 } else { 20 };
        // An empty text frame on a parent page is no issue.
        let empty = !on_parent && rnd.one_in(2);
        let mut p = json!({"spread": spread, "rect": [x, 20 + n * 20, x + 60, 35 + n * 20]});
        if empty {
            p["content"] = json!("text");
            p["text"] = json!("");
        }
        let id = run(s, "frame.create", p)["id"].as_u64().unwrap();
        if !empty {
            run(s, "object.fill", json!({"swatch": "[Registration]", "ids": [id]}));
        }
        let (layer, nonprinting) = (rnd.below(3), rnd.one_in(4));
        let d = std::sync::Arc::make_mut(&mut s.doc_mut().unwrap().doc);
        let it = d.item_mut(designcraft_doc::ItemId(id)).unwrap();
        it.layer = layers[layer];
        it.nonprinting = nonprinting;
        let kind = if empty { "emptyText" } else { "registrationUsed" };
        known.push(Known { kind, item: id, pages: vec![at], hidden_on: vec![], on_parent, layer, nonprinting, pasteboard });
    }
    known
}

/// Bases each page on a parent page or none and lets some hide the parent objects, in the
/// document and in `known`.
fn generated_parents(s: &mut Session, rnd: &mut Random, known: &mut [Known]) {
    let st = s.doc_mut().unwrap();
    let d = std::sync::Arc::make_mut(&mut st.doc);
    let parents: Vec<_> = d.parents.iter().map(|p| p.id).collect();
    // By parent: the pages that show it and those that hide it.
    let mut based = vec![(vec![], vec![]); parents.len()];
    for (at, sp) in d.spreads.iter_mut().enumerate() {
        let page = &mut sp.pages[0];
        let parent = rnd.below(3);
        page.parent = parents.get(parent).copied();
        page.show_parent_items = !rnd.one_in(3);
        if let Some((shown, hidden)) = based.get_mut(parent) {
            if page.show_parent_items { shown.push(at) } else { hidden.push(at) }
        }
    }
    st.bump_revision();
    for k in known.iter_mut().filter(|k| k.on_parent) {
        (k.pages, k.hidden_on) = based[k.pages[0]].clone();
    }
}
