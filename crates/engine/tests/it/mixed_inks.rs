//! Mixed inks and their groups through the commands: what is refused, what follows an edit or a
//! deletion, and what must hold after any sequence of them.

use std::collections::{BTreeMap, BTreeSet};

use designcraft_color::InkRef;
use designcraft_color::mixed::{MixFault, check_inks};
use designcraft_doc::Document;
use designcraft_engine::Session;
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

fn refused(s: &mut Session, id: &str, p: Value, why: &str) {
    let before = (s.doc().unwrap().doc.clone(), undo_len(s));
    let error = s.execute(id, &p).expect_err(why).to_string();
    assert!(error.contains(why), "{id} {p}: {error}, not {why}");
    assert!(*s.doc().unwrap().doc == *before.0 && undo_len(s) == before.1, "{id} {p} changed the document");
}

fn undo_len(s: &Session) -> usize {
    s.doc().unwrap().history.undo.len()
}

fn doc(s: &Session) -> &Document {
    &s.doc().unwrap().doc
}

/// The spot swatches Gold and Navy and the process swatch Red.
fn palette() -> Session {
    let mut s = Session::new();
    run(&mut s, "file.new", json!({}));
    run(&mut s, "swatch.create", json!({"name": "Gold", "spot": true, "color": {"c": 0, "m": 20, "y": 80, "k": 10}}));
    run(&mut s, "swatch.create", json!({"name": "Navy", "spot": true, "color": {"c": 100, "m": 70, "y": 0, "k": 40}}));
    run(&mut s, "swatch.create", json!({"name": "Red", "color": {"c": 0, "m": 90, "y": 80, "k": 0}}));
    s
}

fn mix(s: &mut Session, name: &str, parts: Value) -> String {
    run(s, "swatch.create", json!({"name": name, "mixedInk": {"parts": parts}}))["name"].as_str().unwrap().to_string()
}

/// Group "Tints": Cyan 20 to 80 by Gold 10 to 50, twenty swatches.
fn tints(s: &mut Session) -> Value {
    let inks = json!([
        {"process": "cyan", "initial": 20, "repeat": 3, "increment": 20},
        {"ink": "Gold", "initial": 10, "repeat": 4, "increment": 10},
    ]);
    run(s, "swatch.createMixedInkGroup", json!({"name": "Tints", "inks": inks}))
}

/// The percentages `name` prints with, by ink, without those at 0.
fn inks(s: &mut Session, name: &str) -> BTreeMap<String, f64> {
    let r = run(s, "swatch.inkMix", json!({"name": name}));
    let process = r["process"].as_object().unwrap().iter().map(|(k, v)| (k.clone(), v.as_f64().unwrap()));
    let spots = r["spots"].as_array().unwrap().iter().map(|v| (v["ink"].as_str().unwrap().to_string(), v["percent"].as_f64().unwrap()));
    process.chain(spots).filter(|(_, v)| *v > 0.0).collect()
}

fn of(pairs: &[(&str, f64)]) -> BTreeMap<String, f64> {
    pairs.iter().map(|(k, v)| (k.to_string(), *v)).collect()
}

fn filled(s: &mut Session, swatch: &str) -> u64 {
    let id = run(s, "frame.create", json!({"rect": [10, 10, 60, 60]}))["id"].as_u64().unwrap();
    run(s, "object.fill", json!({"swatch": swatch, "ids": [id]}));
    id
}

fn fill(s: &Session, id: u64) -> String {
    doc(s).item(designcraft_doc::ItemId(id)).unwrap().fill.swatch.clone()
}

#[test]
fn what_makes_no_mixed_ink_is_refused_and_changes_nothing() {
    let mut s = palette();
    let long = "x".repeat(200);
    let cyan = |percent: Value| json!({"process": "cyan", "percent": percent});
    let gold = json!({"ink": "Gold", "percent": 50});
    for (parts, why) in [
        (json!([cyan(json!(20)), {"process": "magenta", "percent": 10}]), "a mixed ink needs at least one spot ink"),
        (json!([gold]), "a mixed ink needs at least two inks"),
        (json!([]), "a mixed ink needs at least two inks"),
        (json!([gold, {"ink": "Red", "percent": 10}]), "`Red` isn't a spot swatch"),
        (json!([gold, {"ink": long, "percent": 10}]), "isn't a spot swatch"),
        (json!([gold, {"ink": "", "percent": 10}]), "isn't a spot swatch"),
        (json!([gold, gold, cyan(json!(1))]), "`Gold` is there twice"),
        (json!([gold, cyan(json!(120))]), "percent: 0 to 100"),
        (json!([gold, cyan(json!(-1))]), "percent: 0 to 100"),
        (json!([gold, cyan(json!(1e9))]), "percent: 0 to 100"),
        (json!([gold, cyan(Value::Null)]), "percent: 0 to 100"),
        (json!([gold, {"process": "orange", "percent": 1}]), "cyan, magenta, yellow or black"),
    ] {
        refused(&mut s, "swatch.create", json!({"name": "Mix", "mixedInk": {"parts": parts}}), why);
    }

    let group = |inks: Value| json!({"name": "G", "inks": inks});
    let series = |initial: u32, repeat: u32, increment: u32| json!({"process": "cyan", "initial": initial, "repeat": repeat, "increment": increment});
    let gold = json!({"ink": "Gold", "initial": 10});
    refused(&mut s, "swatch.createMixedInkGroup", group(json!([series(80, 3, 20), gold])), "`Cyan` reaches 120% (step 2); give cap:true");
    let every = |ink: Value| json!([{"process": "cyan", "repeat": 99}, {"process": "black", "repeat": 99}, ink]);
    refused(&mut s, "swatch.createMixedInkGroup", group(every(json!({"ink": "Gold", "repeat": 99}))), "this would create 1000000 swatches");
    refused(&mut s, "swatch.createMixedInkGroup", group(json!([series(0, 100, 0), gold])), "repeat: 0 to 99");
    refused(&mut s, "swatch.createMixedInkGroup", json!({"name": " ", "inks": [series(0, 0, 0), gold]}), "needs a name");

    // With the cap the values over 100 are 100, and the plan makes no swatch.
    let capped = json!({"name": "G", "cap": true, "inks": [series(80, 3, 20), gold]});
    let mut plan = capped.clone();
    plan["plan"] = json!(true);
    let before = undo_len(&s);
    let planned = run(&mut s, "swatch.createMixedInkGroup", plan);
    assert_eq!((undo_len(&s), doc(&s).mixed_ink_groups.len()), (before, 0));
    let made = run(&mut s, "swatch.createMixedInkGroup", capped);
    assert_eq!((made["capped"].clone(), planned["capped"].clone()), (json!(true), json!(true)));
    let cyan: Vec<f64> = made["names"].as_array().unwrap().iter().map(|n| inks(&mut s, n.as_str().unwrap())["c"]).collect();
    assert_eq!(cyan, [80.0, 100.0, 100.0, 100.0]);

    mix(&mut s, "Mix", json!([{"ink": "Gold", "percent": 50}, {"ink": "Navy", "percent": 10}]));
    refused(&mut s, "swatch.create", json!({"base": "Mix", "tint": 0.5}), "a tint's base must be a colour or spot swatch");
    refused(&mut s, "swatch.merge", json!({"names": ["Mix", "Red"]}), "mixed inks can't be merged");
    refused(&mut s, "swatch.duplicate", json!({"names": ["G"]}), "can't be duplicated");
    run(&mut s, "swatch.newColorGroup", json!({"name": "Colors"}));
    refused(&mut s, "swatch.move", json!({"names": ["G Swatch 1"], "group": "Colors"}), "a mixed ink group's swatches stay in the group");
}

/// S06, S08, S09: an ink of the group changes in every swatch, each keeps its own percentage of it, also
/// while the ink is off, and an edit of one swatch stays with it.
#[test]
fn a_groups_inks_change_in_all_its_swatches_which_keep_their_percentages() {
    let mut s = palette();
    let names: Vec<String> = tints(&mut s)["names"].as_array().unwrap().iter().map(|n| n.as_str().unwrap().to_string()).collect();
    assert_eq!(names.len(), 20);
    assert_eq!(inks(&mut s, &names[5]), of(&[("c", 40.0), ("Gold", 10.0)]), "the last ink changes fastest");

    run(&mut s, "swatch.options", json!({"name": names[0], "mixedInk": {"parts": [{"ink": "Gold", "percent": 90}]}}));
    assert_eq!(inks(&mut s, &names[0]), of(&[("c", 20.0), ("Gold", 90.0)]));
    let was: Vec<_> = names.iter().map(|n| inks(&mut s, n)).collect();
    assert_eq!(was[1], of(&[("c", 20.0), ("Gold", 20.0)]), "its neighbour is as it was");

    let edit = |s: &mut Session, inks: Value| run(s, "swatch.mixedInkGroup", json!({"name": "Tints", "inks": inks}));
    refused(&mut s, "swatch.mixedInkGroup", json!({"name": "Tints", "inks": [{"process": "cyan", "include": false}]}), "needs two inks");
    refused(&mut s, "swatch.mixedInkGroup", json!({"name": "Tints", "inks": [{"process": "cyan", "repeat": 5}]}), "can't be changed");
    refused(
        &mut s,
        "swatch.mixedInkGroup",
        json!({"name": "Tints", "inks": [{"ink": "Gold", "replaceWith": {"process": "cyan"}}]}),
        "already in the group",
    );

    edit(&mut s, json!([{"ink": "Gold", "replaceWith": {"ink": "Navy"}}]));
    for (name, was) in names.iter().zip(&was) {
        assert_eq!(inks(&mut s, name), of(&[("c", was["c"]), ("Navy", was["Gold"])]), "{name}");
    }
    run(&mut s, "edit.undo", json!({}));
    let back: Vec<_> = names.iter().map(|n| inks(&mut s, n)).collect();
    assert_eq!(back, was, "one undo step");

    // A third ink to turn off, which a swatch added meanwhile doesn't get to use.
    let three =
        json!([{"process": "cyan", "initial": 5, "repeat": 1, "increment": 5}, {"ink": "Gold", "initial": 30}, {"ink": "Navy", "initial": 40}]);
    run(&mut s, "swatch.createMixedInkGroup", json!({"name": "Three", "inks": three}));
    run(&mut s, "swatch.mixedInkGroup", json!({"name": "Three", "inks": [{"ink": "Navy", "include": false}]}));
    assert_eq!(inks(&mut s, "Three Swatch 2"), of(&[("c", 10.0), ("Gold", 30.0)]));
    let add = |parts: Value| json!({"mixedInk": {"group": "Three", "parts": parts}});
    refused(&mut s, "swatch.create", add(json!([{"ink": "Navy", "percent": 1}])), "`Navy` isn't an ink of this group");
    let added = run(&mut s, "swatch.create", add(json!([{"ink": "Gold", "percent": 15}])))["name"].as_str().unwrap().to_string();
    assert_eq!((added.as_str(), inks(&mut s, &added)), ("Three Swatch 3", of(&[("Gold", 15.0)])));
    run(&mut s, "swatch.mixedInkGroup", json!({"name": "Three", "to": "Four", "inks": [{"ink": "Navy", "include": true}]}));
    assert_eq!(inks(&mut s, "Three Swatch 2"), of(&[("c", 10.0), ("Gold", 30.0), ("Navy", 40.0)]));
    assert_eq!(doc(&s).mixed_ink_children("Four"), ["Three Swatch 1", "Three Swatch 2", "Three Swatch 3"]);
}

/// S13: what a spot ink that goes leaves in the mixed inks that hold it.
#[test]
fn a_deleted_spot_ink_leaves_its_mixed_inks_with_the_replacement() {
    let mut s = palette();
    mix(&mut s, "Gold Sky", json!([{"process": "cyan", "percent": 20}, {"ink": "Gold", "percent": 50}]));
    mix(&mut s, "Two Spots", json!([{"ink": "Gold", "percent": 30}, {"ink": "Navy", "percent": 40}]));
    let id = filled(&mut s, "Gold Sky");
    let delete = |more: Value| {
        let mut p = json!({"names": ["Gold"]});
        p.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        p
    };
    refused(&mut s, "swatch.delete", delete(json!({})), "`Gold` is in use");
    refused(&mut s, "swatch.delete", delete(json!({"replaceWith": "Navy"})), "`Two Spots` already uses `Navy`");
    refused(&mut s, "swatch.delete", delete(json!({"replaceWith": "Cyan"})), "`Gold Sky` already uses `Cyan`");
    refused(&mut s, "swatch.delete", delete(json!({"replaceWith": "Red"})), "must be a spot swatch or a process ink");

    let r = run(&mut s, "swatch.delete", delete(json!({"replaceWith": "Magenta"})));
    assert_eq!(r["converted"], json!(["Gold Sky"]), "no spot is left in it");
    assert_eq!(inks(&mut s, "Two Spots"), of(&[("m", 30.0), ("Navy", 40.0)]));
    run(&mut s, "edit.undo", json!({}));

    // Both ways to take the ink's process color instead.
    for (command, p) in [("swatch.delete", delete(json!({"unnamed": true}))), ("swatch.options", json!({"name": "Gold", "spot": false}))] {
        let r = run(&mut s, command, p);
        assert_eq!(r["converted"], json!(["Gold Sky"]), "{command}");
        assert!(doc(&s).swatch("Gold Sky").unwrap().mixed.is_none() && fill(&s, id) == "Gold Sky", "{command}");
        let two = inks(&mut s, "Two Spots");
        assert!(two["Navy"] == 40.0 && two["y"] > two["m"] && two["m"] > 0.0 && !two.contains_key("Gold"), "{command}: {two:?}");
        run(&mut s, "edit.undo", json!({}));
        assert_eq!(inks(&mut s, "Gold Sky"), of(&[("c", 20.0), ("Gold", 50.0)]), "{command}: one undo step");
    }
}

/// S10 to S12: a swatch, or a group, that goes leaves objects with its replacement or its inks.
#[test]
fn a_group_is_deleted_or_converted_as_a_whole() {
    let mut s = palette();
    tints(&mut s);
    let ids = [filled(&mut s, "Tints Swatch 1"), filled(&mut s, "Tints Swatch 2")];
    let before = s.doc().unwrap().doc.clone();
    refused(&mut s, "swatch.delete", json!({"groups": ["Tints"]}), "is in use; give replaceWith or unnamed");
    refused(&mut s, "swatch.delete", json!({"groups": ["Tints"], "replaceWith": "Tints Swatch 5"}), "no swatch `Tints Swatch 5` to replace with");

    run(&mut s, "swatch.delete", json!({"groups": ["Tints"], "replaceWith": "Red"}));
    assert!(ids.iter().all(|id| fill(&s, *id) == "Red") && doc(&s).mixed_ink_groups.is_empty());
    assert!(!doc(&s).swatches.iter().any(|w| w.mixed.is_some()));
    run(&mut s, "edit.undo", json!({}));
    assert!(*doc(&s) == *before, "the group, its order and the fills are back");

    let was = [inks(&mut s, "Tints Swatch 1"), inks(&mut s, "Tints Swatch 2")];
    run(&mut s, "swatch.delete", json!({"groups": ["Tints"], "unnamed": true}));
    let fills = ids.map(|id| fill(&s, id));
    assert_eq!([inks(&mut s, &fills[0]), inks(&mut s, &fills[1])], was, "unnamed mixed inks print the same");
    assert!(fills.iter().all(|n| doc(&s).swatch(n).unwrap().hidden) && doc(&s).mixed_ink_groups.is_empty());
    run(&mut s, "edit.undo", json!({}));

    // What becomes a process colour needs no spot ink any more.
    mix(&mut s, "Alone", json!([{"process": "cyan", "percent": 20}, {"ink": "Navy", "percent": 50}]));
    let cyan = json!({"parts": [{"process": "cyan", "percent": 30}]});
    refused(&mut s, "swatch.options", json!({"name": "Alone", "mixedInk": cyan}), "at least two inks");
    let r = run(&mut s, "swatch.options", json!({"name": "Alone", "mixedInk": cyan, "toProcess": true}));
    assert_eq!((r["spotPlatesLost"].clone(), inks(&mut s, "Alone")), (json!(["Navy"]), of(&[("c", 30.0)])));

    let r = run(&mut s, "swatch.options", json!({"name": "Tints Swatch 3", "toProcess": true}));
    assert_eq!(r["spotPlatesLost"], json!([]), "the group still prints Gold");
    assert_eq!(doc(&s).mixed_ink_children("Tints").len(), 19);
    let r = run(&mut s, "swatch.convertMixedInk", json!({"group": "Tints"}));
    assert_eq!((r["converted"].as_array().unwrap().len(), r["spotPlatesLost"].clone()), (19, json!(["Gold"])));
    assert!(doc(&s).mixed_ink_groups.is_empty() && fill(&s, ids[0]) == "Tints Swatch 1");
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(doc(&s).mixed_ink_children("Tints").len(), 19);
}

/// S20: a mixed ink copied to a document that defines one of its spot inks otherwise keeps its own.
#[test]
fn a_copied_mixed_ink_brings_its_spot_inks() {
    let mut s = palette();
    let inks_of = json!([{"ink": "Gold", "initial": 50}, {"ink": "Navy", "initial": 10}]);
    run(&mut s, "swatch.createMixedInkGroup", json!({"name": "G", "inks": inks_of}));
    run(&mut s, "file.new", json!({}));
    run(&mut s, "swatch.create", json!({"name": "Navy", "spot": true, "color": {"c": 0, "m": 100, "y": 0, "k": 0}}));
    let r = run(&mut s, "swatch.copy", json!({"names": ["G Swatch 1"], "from": 0, "to": 1}));
    assert_eq!(r["renamed"], json!({"Navy": "Navy 2"}));
    assert_eq!(inks(&mut s, "G Swatch 1"), of(&[("Gold", 50.0), ("Navy 2", 10.0)]));
    assert!(doc(&s).swatch("Gold").is_some_and(|w| w.is_spot_color()) && doc(&s).mixed_ink_groups.is_empty());
    let again = run(&mut s, "swatch.copy", json!({"names": ["G Swatch 1"], "from": 0, "to": 1}));
    assert_eq!(again["added"], json!([]), "the same mixed ink is there already");
}

/// What holds in a document whatever was done to its mixed inks.
fn sound(d: &Document, after: &str) {
    let names: BTreeSet<&str> = d.swatches.iter().map(|w| w.name.as_str()).collect();
    assert_eq!(names.len(), d.swatches.len(), "{after}: one swatch a name");
    let mut members: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
    for w in &d.swatches {
        let Some(mix) = &w.mixed else { continue };
        let made = check_inks(mix.parts.iter().map(|p| (&p.ink, p.included)), &|n| d.is_spot_swatch(n));
        assert!(matches!(made, Ok(()) | Err(MixFault::TooMany)), "{after}: `{}` {made:?} {mix:?}", w.name);
        assert!(mix.parts.iter().all(|p| (0.0..=100.0).contains(&p.percent)), "{after}: {mix:?}");
        let spot = |n: &str| d.resolve_color(n, 1.0);
        assert_eq!(d.swatch(&w.name).unwrap().value, designcraft_color::Swatch::color("", mix.as_process(&spot)).value, "{after}: `{}`", w.name);
        let Some(name) = &mix.group else { continue };
        members.entry(name).or_default().insert(&w.name);
        let group = d.mixed_ink_group(name).unwrap_or_else(|| panic!("{after}: `{}` is in no group", w.name));
        let of_group: BTreeMap<String, bool> = group.inks.iter().map(|i| (format!("{:?}", i.ink), i.included)).collect();
        let own: BTreeMap<String, bool> = mix.parts.iter().map(|p| (format!("{:?}", p.ink), p.included)).collect();
        assert_eq!(own, of_group, "{after}: `{}` has the group's inks", w.name);
        assert!(!d.color_groups.iter().any(|g| g.swatches.contains(&w.name)), "{after}: `{}` is in a color group", w.name);
    }
    assert_eq!(members.len(), d.mixed_ink_groups.len(), "{after}: no group without swatches");
    for g in &d.mixed_ink_groups {
        let listed: BTreeSet<&str> = g.children.iter().map(String::as_str).collect();
        assert_eq!((listed.len(), Some(&listed)), (g.children.len(), members.get(g.name.as_str())), "{after}: `{}`", g.name);
        let order = d.swatch_display_order();
        let at: Vec<usize> = g.children.iter().filter_map(|n| order.iter().position(|o| o == n)).collect();
        assert!(at.windows(2).all(|w| w[1] == w[0] + 1) && at.len() == g.children.len(), "{after}: `{}` stands together: {order:?}", g.name);
    }
}

/// Random commands on mixed inks, their spot inks and groups: the document stays sound after each, a
/// refusal changes nothing, and Undo goes back to every state on the way.
#[test]
fn any_sequence_of_commands_leaves_sound_mixed_inks() {
    let mut seed = 0x517c_c1b7_2722_0a95_u64;
    let mut done: BTreeMap<&str, usize> = BTreeMap::new();
    for _ in 0..18 {
        let mut s = palette();
        run(&mut s, "swatch.newColorGroup", json!({"name": "Colors"}));
        let mut states = Vec::new();
        for _ in 0..40 {
            let mut below = |n: usize| {
                seed ^= seed << 13;
                seed ^= seed >> 7;
                seed ^= seed << 17;
                (seed % n.max(1) as u64) as usize
            };
            let d = doc(&s);
            let pick = |names: Vec<String>, at: usize| names.get(at % names.len().max(1)).cloned().unwrap_or_default();
            let spots: Vec<String> = d.swatches.iter().filter(|w| w.is_spot_color()).map(|w| w.name.clone()).collect();
            let mixes: Vec<String> = d.swatches.iter().filter(|w| w.mixed.is_some()).map(|w| w.name.clone()).collect();
            let any: Vec<String> = d.swatches.iter().filter(|w| !w.locked && !w.hidden).map(|w| w.name.clone()).collect();
            let (spot, other) = (pick(spots.clone(), below(9)), pick(spots, below(9)));
            let (one, two) = (pick(mixes.clone(), below(99)), pick(any, below(99)));
            let group = d.mixed_ink_groups.get(below(3)).cloned();
            let process = ["cyan", "magenta", "yellow", "black"][below(4)];
            let percent = below(101);
            let group_ink = group.as_ref().and_then(|g| g.inks.get(below(4))).map(|i| match &i.ink {
                InkRef::Spot(n) => json!({"ink": n}),
                InkRef::Process(p) => json!({"process": p}),
            });
            let group = group.map(|g| g.name).unwrap_or_default();
            let (id, p) = match below(20) {
                0 | 1 => (
                    "swatch.create",
                    json!({"name": format!("Spot {}", below(9)), "spot": true, "color": {"c": below(99), "m": below(99), "y": 0, "k": 9}}),
                ),
                2 | 3 => (
                    "swatch.create",
                    json!({"mixedInk": {"parts": [{"ink": spot, "percent": percent}, {"process": process, "percent": below(101)}]}}),
                ),
                4 => ("swatch.create", json!({"mixedInk": {"parts": [{"ink": spot, "percent": percent}, {"ink": other, "percent": below(101)}]}})),
                5 | 6 => {
                    let series = |repeat: usize| json!({"process": process, "initial": 10, "repeat": repeat, "increment": 7});
                    let inks = json!([series(below(3)), {"ink": spot, "initial": percent}, {"ink": other, "initial": 5, "include": below(2) == 0}]);
                    ("swatch.createMixedInkGroup", json!({"name": format!("G{}", below(3)), "inks": inks}))
                }
                7 => ("swatch.create", json!({"mixedInk": {"group": group, "parts": []}})),
                8 => (
                    "swatch.options",
                    json!({"name": one, "to": format!("Named {}", below(5)), "mixedInk": {"parts": [{"ink": spot, "percent": percent}, {"process": process, "percent": 3}]}}),
                ),
                9 => ("swatch.mixedInkGroup", {
                    let mut ink = group_ink.unwrap_or_else(|| json!({"ink": spot}));
                    ink["include"] = json!(below(2) == 0);
                    if below(2) == 0 {
                        ink["replaceWith"] = json!({"ink": other});
                    }
                    json!({"name": group, "to": format!("G{}", below(4)), "inks": [ink]})
                }),
                10 => ("swatch.delete", json!({"names": [spot], "unnamed": true})),
                11 => ("swatch.delete", json!({"names": [spot, two], "replaceWith": other})),
                12 => ("swatch.delete", json!({"names": [spot], "replaceWith": "Black"})),
                13 => ("swatch.options", json!({"name": spot, "spot": false})),
                14 => {
                    ("swatch.options", json!({"name": spot, "to": format!("Ink {}", below(6)), "color": {"c": below(99), "m": 5, "y": 50, "k": 0}}))
                }
                15 => ("swatch.convertMixedInk", json!({"names": [one]})),
                16 => ("swatch.delete", json!({"groups": [group], "unnamed": true})),
                17 => ("swatch.merge", json!({"names": [spot, two]})),
                18 => ("swatch.sort", json!({"by": if below(2) == 0 { "name" } else { "value" }, "scope": "all"})),
                _ => ("swatch.move", json!({"names": [one], "before": two})),
            };
            if below(4) == 0 && !one.is_empty() {
                filled(&mut s, &one);
            }
            let before = s.doc().unwrap().doc.clone();
            match s.execute(id, &p) {
                Ok(r) => {
                    *done.entry(id).or_default() += 1;
                    sound(doc(&s), &format!("{id} {p} → {r}"));
                }
                Err(_) => assert!(*doc(&s) == *before, "{id} {p} was refused and changed the document"),
            }
            states.push((undo_len(&s), s.doc().unwrap().doc.clone()));
        }
        for (steps, state) in states.iter().rev() {
            while undo_len(&s) > *steps {
                run(&mut s, "edit.undo", json!({}));
            }
            assert!(undo_len(&s) != *steps || doc(&s).swatches == state.swatches && doc(&s).mixed_ink_groups == state.mixed_ink_groups);
        }
    }
    assert!(done.len() >= 9 && done.values().all(|n| *n > 3), "every command went through: {done:?}");
}

/// A mixed ink takes the colour its spot ink prints as: here that of the process ink the spot is aliased to.
#[test]
fn a_mixed_ink_made_process_follows_an_alias_to_a_process_ink() {
    let mut s = palette();
    let name = mix(&mut s, "Haze", json!([{"process": "cyan", "percent": 20}, {"ink": "Gold", "percent": 50}]));
    run(&mut s, "ink.options", json!({"ink": "Gold", "alias": "Cyan"}));
    assert_eq!(inks(&mut s, &name), of(&[("c", 70.0)]));
    run(&mut s, "swatch.convertMixedInk", json!({"names": [name]}));
    let made = inks(&mut s, "Haze");
    assert!(made.keys().eq(["c"]) && made["c"] > 50.0, "{made:?}");
}
