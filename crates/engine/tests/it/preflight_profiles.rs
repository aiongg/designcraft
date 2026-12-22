//! Preflight profiles: what each rule reports and stops reporting, the objects a check looks at,
//! which profile a document is checked with, and the one it keeps.

use std::sync::Arc;

use designcraft_doc::{BlendSpace, Document, ItemId, PageId, SpreadId};
use designcraft_engine::Session;
use designcraft_engine::cmd::base64_encode;
use designcraft_geom::Affine;
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, params: Value) -> Value {
    s.execute(id, &params).unwrap_or_else(|e| panic!("{id} {params}: {e}"))
}

fn new(params: Value) -> Session {
    let mut s = Session::new();
    run(&mut s, "file.new", params);
    s
}

fn edit(s: &mut Session, f: impl FnOnce(&mut Document)) {
    s.edit(|d, _| {
        f(d);
        Ok(())
    })
    .unwrap();
}

/// Saves a user profile: every rule off but `rules`.
fn profile(s: &mut Session, name: &str, rules: &Value) {
    let mut settings = json!({});
    for rule in run(s, "preflight.rules", json!({})).as_array().unwrap() {
        settings[rule["category"].as_str().unwrap()][rule["id"].as_str().unwrap()]["on"] = json!(false);
    }
    for (category, given) in rules.as_object().unwrap() {
        for (id, set) in given.as_object().unwrap() {
            settings[category][id] = set.clone();
        }
    }
    run(s, "preset.save", json!({"kind": "preflight", "name": name, "settings": settings}));
}

fn issues(s: &mut Session, params: Value) -> Vec<Value> {
    run(s, "preflight.run", params)["issues"].as_array().unwrap().clone()
}

/// Each rule about the document and its pages reports what breaks it under its category and id,
/// with the profile's severity, and stops when the document or the rule's limit changes.
#[test]
fn document_rules_follow_their_limits_and_severity() {
    type Fix = fn(&mut Document);
    // Category, rule, its parameters, a document that breaks it, and one that doesn't.
    let cases: [(&str, &str, Value, Fix, Fix); 8] = [
        (
            "color",
            "blendSpace",
            json!({"require": "cmyk"}),
            |d| d.settings.blend_space = BlendSpace::Rgb,
            |d| {
                d.settings.blend_space = BlendSpace::Cmyk;
            },
        ),
        ("document", "bleed", json!({"minPt": 9}), |d| d.settings.bleed = [9.0, 9.0, 3.0, 9.0], |d| d.settings.bleed = [9.0; 4]),
        ("document", "slug", json!({"minPt": 20}), |d| d.settings.slug = [20.0, 0.0, 20.0, 20.0], |d| d.settings.slug = [20.0; 4]),
        ("document", "pageCount", json!({"min": 2}), |_| {}, add_page),
        ("document", "pageCount", json!({"parity": "even"}), |_| {}, add_page),
        ("document", "pageSize", json!({"sizes": [{"width": 595, "height": 842}]}), |d| resize(d, 600.0, 842.0), |d| resize(d, 842.0, 595.2)),
        ("document", "pageSize", json!({"orientation": "portrait"}), |d| resize(d, 842.0, 595.0), |d| resize(d, 595.0, 842.0)),
        ("document", "pageSize", json!({"orientation": "landscape"}), |d| resize(d, 595.0, 842.0), |d| resize(d, 500.0, 500.0)),
    ];
    for (category, rule, params, broken, fine) in cases {
        let mut s = new(json!({"width": 595, "height": 842, "pages": 1, "facingPages": false}));
        for severity in ["error", "warning"] {
            let mut set = params.clone();
            set["on"] = json!(true);
            set["severity"] = json!(severity);
            profile(&mut s, "Rule", &json!({category: {rule: set}}));
            edit(&mut s, broken);
            let found = issues(&mut s, json!({"profile": "Rule"}));
            assert_eq!(found.len(), 1, "{rule} {params}: {found:?}");
            assert_eq!([&found[0]["category"], &found[0]["rule"], &found[0]["severity"]], [category, rule, severity]);
        }
        edit(&mut s, fine);
        assert_eq!(issues(&mut s, json!({"profile": "Rule"})), Vec::<Value>::new(), "{rule} {params}");
    }
}

/// Adds a copy of the first page's spread, without items, at the end.
fn add_page(d: &mut Document) {
    let mut spread = (*d.spreads[0]).clone();
    spread.items = Default::default();
    spread.id = SpreadId(d.alloc());
    for page in &mut spread.pages {
        page.id = PageId(d.alloc());
    }
    d.spreads.push(Arc::new(spread));
}

fn resize(d: &mut Document, width: f64, height: f64) {
    for spread in &mut d.spreads {
        for page in &mut Arc::make_mut(spread).pages {
            (page.width, page.height) = (width, height);
        }
    }
}

/// Two spot inks of one colour are one issue, not one for each of them.
#[test]
fn duplicate_spots_are_reported_once() {
    let mut s = new(json!({}));
    let spot = |name: &str| json!({"name": name, "spot": true, "color": {"c": 0, "m": 100, "y": 80, "k": 0}});
    run(&mut s, "swatch.create", spot("Brand"));
    let count = |s: &mut Session| issues(s, json!({"profile": "[Basic]"})).iter().filter(|i| i["kind"] == "duplicateSpot").count();
    assert_eq!(count(&mut s), 0);
    run(&mut s, "swatch.create", spot("Logo"));
    assert_eq!(count(&mut s), 1);
}

/// A stroke is measured as it prints: scaled with its object, in the direction scaled down most.
#[test]
fn thin_strokes_are_measured_as_they_print() {
    let mut s = new(json!({}));
    profile(&mut s, "Rule", &json!({"objects": {"strokeWeight": {"on": true, "minPt": 0.25}}}));
    let id = ItemId(run(&mut s, "frame.create", json!({"rect": [100, 20, 110, 30]}))["id"].as_u64().unwrap());
    let mut thin = |weight: f64, xf: Affine| {
        edit(&mut s, |d| {
            let it = d.item_mut(id).unwrap();
            (it.stroke.swatch, it.stroke.weight, it.xf) = ("[Black]".into(), weight, xf);
        });
        !issues(&mut s, json!({"profile": "Rule"})).is_empty()
    };
    assert!(thin(0.2, Affine::IDENTITY));
    assert!(!thin(0.25, Affine::rotate(0.3)), "at the limit");
    assert!(!thin(0.2, Affine::scale(2.0)));
    assert!(thin(1.0, Affine::scale_non_uniform(0.1, 10.0)), "lines across the narrow direction print at a tenth");
    assert!(!thin(0.0, Affine::IDENTITY), "a hairline is asked for as such");
}

/// A cross-reference is reported once its destination is deleted, at the frame that shows it.
#[test]
fn cross_references_without_a_destination_are_reported() {
    let mut s = new(json!({}));
    profile(&mut s, "Rule", &json!({"text": {"crossReferences": {"on": true}}}));
    let text =
        |s: &mut Session, y: f64, text: &str| run(s, "frame.create", json!({"rect": [72, y, 400, y + 100.0], "content": "text", "text": text}));
    let heading = text(&mut s, 72.0, "Results");
    let refers = text(&mut s, 300.0, "See ");
    run(&mut s, "text.select", json!({"story": refers["story"], "anchor": 4, "focus": 4}));
    run(&mut s, "xref.insert", json!({"paragraph": "Results"}));
    assert_eq!(issues(&mut s, json!({"profile": "Rule"})), Vec::<Value>::new());
    let end = s.doc().unwrap().doc.item(ItemId(heading["id"].as_u64().unwrap())).and_then(|it| it.text_frame()).map(|t| t.story).unwrap();
    let end = s.doc().unwrap().doc.story(end).unwrap().text.len();
    run(&mut s, "text.select", json!({"story": heading["story"], "anchor": 0, "focus": end}));
    run(&mut s, "text.delete", json!({}));
    let found = issues(&mut s, json!({"profile": "Rule"}));
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!((&found[0]["item"], &found[0]["page"]), (&refers["id"], &json!(0)));
}

/// A page is blank when nothing reaches it: not an object that comes over from the facing page,
/// and not a parent page's object, unless the page hides those.
#[test]
fn blank_pages_have_nothing_on_them() {
    let mut s = new(json!({"pages": 3, "facingPages": true, "width": 400, "height": 600}));
    profile(&mut s, "Rule", &json!({"document": {"blankPages": {"on": true}}}));
    let blank = |s: &mut Session| -> Vec<u64> { issues(s, json!({"profile": "Rule"})).iter().map(|i| i["page"].as_u64().unwrap()).collect() };
    assert_eq!(blank(&mut s), [0, 1, 2]);
    // Pages 2 and 3 are one spread: the frame starts on the left page and ends on the right one.
    run(&mut s, "frame.create", json!({"spread": 1, "rect": [300, 100, 500, 200]}));
    assert_eq!(blank(&mut s), [0]);
    edit(&mut s, |d| {
        let mut item = d.spreads[1].items[0].as_ref().clone();
        item.id = ItemId(d.alloc());
        // On the right-hand parent page, which the first page is based on.
        item.xf = Affine::translate((200.0, 0.0));
        Arc::make_mut(&mut d.parents[0]).items.push(Arc::new(item));
    });
    assert_eq!(blank(&mut s), Vec::<u64>::new());
    edit(&mut s, |d| Arc::make_mut(&mut d.spreads[0]).pages[0].show_parent_items = false);
    assert_eq!(blank(&mut s), [0]);
}

/// The options let in, one after the other, objects on nonprinting and hidden layers, nonprinting
/// objects and objects on the pasteboard; a group counts for what is in it, and an issue that
/// names no object is always there.
#[test]
fn the_scope_decides_which_objects_are_checked() {
    let mut s = new(json!({"width": 400, "height": 600, "facingPages": false}));
    let frame = |s: &mut Session, y: f64| {
        ItemId(run(s, "frame.create", json!({"rect": [50, y, 150, y + 40.0], "content": "text", "text": ""}))["id"].as_u64().unwrap())
    };
    let shown = frame(&mut s, 50.0);
    let [on_nonprinting_layer, on_hidden_layer] = ["Guides", "Hidden"].map(|name| {
        run(&mut s, "layer.new", json!({"name": name}));
        frame(&mut s, 100.0)
    });
    let nonprinting = frame(&mut s, 200.0);
    let below_the_page = frame(&mut s, 700.0);
    edit(&mut s, |d| {
        let base = d.item(shown).unwrap().layer;
        for layer in &mut d.layers {
            layer.visible = layer.name != "Hidden";
            layer.printable = layer.name != "Guides";
        }
        for id in [nonprinting, below_the_page] {
            d.item_mut(id).unwrap().layer = base;
        }
    });
    let marker = run(&mut s, "frame.create", json!({"rect": [200, 200, 210, 210]}))["id"].clone();
    edit(&mut s, |d| d.item_mut(ItemId(marker.as_u64().unwrap())).unwrap().layer = d.item(shown).unwrap().layer);
    let group = run(&mut s, "object.group", json!({"ids": [nonprinting.0, marker]}))["id"].as_u64().unwrap();
    edit(&mut s, |d| d.item_mut(ItemId(group)).unwrap().nonprinting = true);
    run(&mut s, "swatch.create", json!({"name": "Screen", "color": {"r": 10, "g": 20, "b": 200}}));

    let mut expected = vec![shown];
    for (params, added) in [
        (json!({}), None),
        (json!({"layers": "visible"}), Some(on_nonprinting_layer)),
        (json!({"layers": "all"}), Some(on_hidden_layer)),
        (json!({"nonPrinting": true}), Some(nonprinting)),
        (json!({"pasteboard": true}), Some(below_the_page)),
    ] {
        run(&mut s, "preflight.options", params.clone());
        expected.extend(added);
        let found = issues(&mut s, json!({}));
        let mut empty: Vec<u64> = found.iter().filter(|i| i["kind"] == "emptyText").map(|i| i["item"].as_u64().unwrap()).collect();
        let mut wanted: Vec<u64> = expected.iter().map(|id| id.0).collect();
        empty.sort_unstable();
        wanted.sort_unstable();
        assert_eq!(empty, wanted, "{params}");
        assert!(found.iter().any(|i| i["kind"] == "rgbColor"), "{params}: an issue without an object stays");
    }
}

/// Opens the active document's bytes as a document of its own, as another machine would.
fn reopen(s: &mut Session) {
    let bytes = run(s, "file.serialize", json!({}))["base64"].clone();
    run(s, "file.openBytes", json!({"name": "Again.designcraft", "base64": bytes}));
}

fn used(s: &mut Session) -> Value {
    run(s, "preflight.profile", json!({}))["name"].clone()
}

/// How a document opens is the options' business and never reaches the file: opened, edited, saved
/// and opened again under either policy, it still has the profile and switch chosen for it.
#[test]
fn opening_a_document_does_not_change_what_it_keeps() {
    let mut s = new(json!({}));
    for name in ["House", "Proof", "Chosen"] {
        profile(&mut s, name, &json!({}));
    }
    run(&mut s, "preflight.options", json!({"workingProfile": "House"}));
    run(&mut s, "preflight.embed", json!({"name": "Proof"}));
    run(&mut s, "preflight.setProfile", json!({"name": "Chosen"}));
    run(&mut s, "preflight.setOn", json!({"on": true}));
    for (on_open, expected) in [("useWorking", "House"), ("useEmbedded", "Proof")] {
        run(&mut s, "preflight.options", json!({"onOpen": on_open, "enableForAll": false}));
        reopen(&mut s);
        assert_eq!(used(&mut s), expected, "{on_open}");
        assert!(!s.doc().unwrap().is_dirty(), "{on_open}: opening is no change");
        run(&mut s, "frame.create", json!({"rect": [10, 10, 50, 50]}));
        reopen(&mut s);
        let kept = &s.doc().unwrap().doc.preflight_state;
        assert_eq!((kept.profile.as_deref(), kept.on), (Some("Chosen"), Some(true)), "{on_open}");
    }
}

/// Choosing a profile is no undo step and no unsaved change; a document that never had a choice
/// made writes nothing about it.
#[test]
fn a_choice_is_neither_undone_nor_unsaved() {
    let mut s = new(json!({}));
    run(&mut s, "frame.create", json!({"rect": [10, 10, 50, 50]}));
    reopen(&mut s);
    assert!(s.doc().unwrap().doc.preflight_state.is_empty());
    let steps = s.doc().unwrap().history.undo.len();
    run(&mut s, "preflight.setProfile", json!({"name": "[Print Ready]"}));
    run(&mut s, "preflight.setOn", json!({"on": false}));
    assert_eq!((s.doc().unwrap().is_dirty(), s.doc().unwrap().history.undo.len()), (false, steps));
    run(&mut s, "frame.create", json!({"rect": [10, 10, 50, 50]}));
    run(&mut s, "edit.undo", json!({}));
    assert_eq!((used(&mut s), s.doc().unwrap().preflight.on), (json!("[Print Ready]"), false));
    assert!(s.execute("preflight.setProfile", &json!({"name": "Nowhere"})).is_err());
    assert_eq!(used(&mut s), "[Print Ready]");
}

/// A document keeps one profile. It wins over the user's of that name, goes with the file, and is
/// replaced only when asked to be, in one undo step. One this version can't read, which a newer one may
/// have written, is never replaced; removing it makes room.
#[test]
fn a_document_keeps_one_profile() {
    let mut s = new(json!({}));
    for name in ["Proof", "Other"] {
        profile(&mut s, name, &json!({}));
    }
    let held = |s: &Session| -> Vec<String> { s.doc().unwrap().doc.presets.get("preflight").iter().map(|e| e.name.clone()).collect() };
    run(&mut s, "preflight.setProfile", json!({"name": "Proof"}));
    run(&mut s, "preflight.embed", json!({}));
    let e = s.execute("preflight.embed", &json!({"name": "Other"})).unwrap_err().to_string();
    assert!(e.contains("Proof"), "names the one it has: {e}");
    assert!(s.execute("preflight.embed", &json!({"name": "[Basic]", "replace": true})).is_err(), "built-ins are not embedded");
    assert!(s.execute("preset.embed", &json!({"kind": "preflight", "name": "Other"})).is_err(), "nor is a second by the general command");
    assert_eq!(held(&s), ["Proof"]);
    run(&mut s, "preflight.embed", json!({"name": "Other", "replace": true}));
    assert_eq!(held(&s), ["Other"]);
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(held(&s), ["Proof"], "one step");
    let newer = json!({"links": {"missing": {"severity": "notice"}}});
    edit(&mut s, |d| d.presets.0.get_mut("preflight").unwrap()[0].settings = newer.clone());
    for name in ["Other", "Proof"] {
        for (id, params) in
            [("preflight.embed", json!({"name": name, "replace": true})), ("preset.embed", json!({"kind": "preflight", "name": name}))]
        {
            assert!(s.execute(id, &params).is_err(), "{id} {name}");
            assert_eq!(s.doc().unwrap().doc.presets.get("preflight")[0].settings, newer, "{id} {name}");
        }
    }
    let e = s.execute("preflight.embed", &json!({"name": "Other", "replace": true})).unwrap_err().to_string();
    assert!(e.contains("Proof") && e.contains("can't be read"), "says which one and why: {e}");
    run(&mut s, "preflight.unembed", json!({}));
    run(&mut s, "preflight.embed", json!({"name": "Proof"}));
    run(&mut s, "preset.delete", json!({"kind": "preflight", "names": ["Proof"]}));
    reopen(&mut s);
    assert_eq!(run(&mut s, "preflight.profile", json!({}))["source"], "document", "the copy went with the file");
}

/// The profile in use follows the embedded one through its removal, replacement and renaming, and
/// back through undo and redo, saved in between or not.
#[test]
fn undo_and_redo_bring_the_profile_in_use_along() {
    for (step, params, after) in [
        ("preflight.unembed", json!({}), "[Basic]"),
        ("preflight.embed", json!({"name": "Other", "replace": true}), "Other"),
        ("preset.rename", json!({"kind": "preflight", "name": "Proof", "newName": "Final", "source": "document"}), "Final"),
    ] {
        let mut s = new(json!({}));
        for name in ["Proof", "Other"] {
            profile(&mut s, name, &json!({}));
        }
        run(&mut s, "preflight.setProfile", json!({"name": "Proof"}));
        run(&mut s, "preflight.embed", json!({}));
        run(&mut s, "preset.delete", json!({"kind": "preflight", "names": ["Proof"]}));
        run(&mut s, step, params);
        for _ in 0..2 {
            let now = run(&mut s, "preflight.profile", json!({}));
            assert_eq!((&now["name"], &now["missing"]), (&json!(after), &Value::Null), "{step}");
            run(&mut s, "file.serialize", json!({}));
            run(&mut s, "edit.undo", json!({}));
            assert_eq!(used(&mut s), "Proof", "{step}: undone");
            run(&mut s, "edit.redo", json!({}));
        }
    }
}

/// A chosen profile that is deleted leaves its name in the document: the working profile stands in
/// and the answer says so. A deleted working profile gives way to [Basic].
#[test]
fn a_deleted_profile_falls_back_to_the_working_one() {
    let mut s = new(json!({}));
    for name in ["House", "Gone"] {
        profile(&mut s, name, &json!({}));
    }
    run(&mut s, "preflight.options", json!({"workingProfile": "House"}));
    run(&mut s, "preflight.setProfile", json!({"name": "Gone"}));
    run(&mut s, "preset.rename", json!({"kind": "preflight", "name": "Gone", "newName": "Going"}));
    assert_eq!(used(&mut s), "Going", "a renamed profile stays chosen");
    run(&mut s, "preset.delete", json!({"kind": "preflight", "names": ["Going"]}));
    let now = run(&mut s, "preflight.profile", json!({}));
    assert_eq!((&now["name"], &now["missing"]), (&json!("House"), &json!("Going")));
    run(&mut s, "preset.delete", json!({"kind": "preflight", "names": ["House"]}));
    assert_eq!(used(&mut s), "[Basic]");
    assert_eq!(run(&mut s, "preflight.options", json!({}))["workingProfile"], "[Basic]");
}

/// New documents get a copy of the working profile when the options ask for it, as part of being
/// made: nothing to undo or save.
#[test]
fn new_documents_embed_a_user_working_profile() {
    let mut s = new(json!({}));
    profile(&mut s, "House", &json!({}));
    for (working, kept) in [("[Print Ready]", 0), ("House", 1)] {
        run(&mut s, "preflight.options", json!({"workingProfile": working, "embedWorking": true}));
        run(&mut s, "file.new", json!({}));
        let st = s.doc().unwrap();
        assert_eq!((st.doc.presets.get("preflight").len(), st.is_dirty(), st.history.undo.len()), (kept, false, 0), "{working}");
        assert_eq!(used(&mut s), working);
    }
}

/// A profile file puts values out of range in range, keeps limits that belong together in order
/// and drops what it doesn't know; one with a value of the wrong type is refused whole.
#[test]
fn profile_files_are_clamped_or_refused() {
    let mut s = Session::new();
    let import = |s: &mut Session, fields: Value| {
        let mut file = json!({"format": "preflight", "version": 1});
        file.as_object_mut().unwrap().extend(fields.as_object().unwrap().clone());
        s.execute("preset.import", &json!({"base64": base64_encode(file.to_string().as_bytes()), "name": "P.json", "onConflict": "replace"}))
    };
    let odd = json!({
        "images": {"lowResolution": {"minPpi": 99999}, "highResolution": {"maxPpi": 5}},
        "document": {"pageCount": {"min": 30, "max": 4}, "volume": {"on": true}}, "smell": {},
    });
    import(&mut s, odd).unwrap();
    let rules = run(&mut s, "preflight.profile", json!({"name": "P"}))["rules"].clone();
    let table = run(&mut s, "preflight.rules", json!({}));
    let top = table.as_array().unwrap().iter().find(|r| r["id"] == "lowResolution").unwrap()["params"][0]["max"].as_f64();
    let number = |category: &str, rule: &str, id: &str| rules[category][rule][id].as_f64();
    assert_eq!(number("images", "lowResolution", "minPpi"), top);
    assert!(number("images", "highResolution", "maxPpi") >= top);
    assert!(number("document", "pageCount", "max") >= number("document", "pageCount", "min"));
    assert!(rules["document"].get("volume").is_none());

    let before = run(&mut s, "preset.list", json!({"kind": "preflight", "settings": true}));
    for bad in [
        json!({"links": {"missing": {"severity": "fatal"}}}),
        json!({"links": {"missing": {"on": "yes"}}}),
        json!({"links": {"missing": true}}),
        json!({"links": []}),
        json!({"images": {"lowResolution": {"minPpi": "high"}}}),
        json!({"document": {"pageCount": {"min": 1.5}}}),
        json!({"document": {"pageSize": {"sizes": [{"width": 100}]}}}),
        json!({"document": {"pageSize": {"sizes": vec![json!({"width": 100, "height": 100}); 5000]}}}),
        json!({"color": {"blendSpace": {"require": "lab"}}}),
        json!({"description": 4}),
    ] {
        assert!(import(&mut s, bad.clone()).is_err(), "{}", bad.to_string().chars().take(80).collect::<String>());
    }
    assert_eq!(run(&mut s, "preset.list", json!({"kind": "preflight", "settings": true})), before);
}

/// A save as IDML would leave the embedded profile out, so it asks first.
#[test]
fn an_embedded_profile_counts_as_lost_in_idml() {
    let mut s = new(json!({}));
    let lost = |s: &mut Session| run(s, "file.idmlLosses", json!({}))["presets"].as_u64().unwrap();
    assert_eq!(lost(&mut s), 0);
    profile(&mut s, "Proof", &json!({}));
    run(&mut s, "preflight.embed", json!({"name": "Proof"}));
    assert_eq!(lost(&mut s), 1);
}
