use serde_json::{Value, json};

use crate::Session;

fn with_spots(names: &[&str]) -> Session {
    let mut s = Session::new();
    s.execute("file.new", &json!({})).unwrap();
    for n in names {
        s.execute("swatch.create", &json!({"name": n, "spot": true, "color": {"c": 0, "m": 20, "y": 80, "k": 10}})).unwrap();
    }
    s
}

fn ink(s: &mut Session, name: &str) -> Option<Value> {
    let list = s.execute("ink.list", &json!({})).unwrap();
    list["inks"].as_array().unwrap().iter().find(|i| i["name"] == name).cloned()
}

fn inks(s: &Session) -> designcraft_doc::InkManager {
    s.doc().unwrap().doc.inks.clone()
}

#[test]
fn a_batch_applies_whole_or_not_at_all_and_undoes_in_one_step() {
    let mut s = with_spots(&["Gold", "Navy"]);
    let before = inks(&s);
    let navy_default = ink(&mut s, "Navy").unwrap()["neutralDensity"].clone();
    let mixed = json!({"inks": [{"ink": "Gold", "print": false}, {"ink": "All", "neutralDensity": 5}]});
    assert!(s.execute("ink.options", &mixed).is_err());
    assert_eq!(inks(&s), before, "the valid entry is not applied either");
    let batch = json!({"inks": [{"ink": "Gold", "print": false}, {"ink": "Navy", "neutralDensity": 0.9}]});
    s.execute("ink.options", &batch).unwrap();
    assert_eq!(ink(&mut s, "Gold").unwrap()["print"], false);
    assert_ne!(ink(&mut s, "Navy").unwrap()["neutralDensity"], navy_default, "the typed density replaces the default");
    s.execute("edit.undo", &json!({})).unwrap();
    assert_eq!(inks(&s), before, "one undo step reverts the whole batch");
}

#[test]
fn hostile_ink_options_are_refused_without_change() {
    let mut s = with_spots(&["Gold"]);
    let before = inks(&s);
    let long = "x".repeat(200);
    for params in [
        json!({"ink": "", "print": false}),
        json!({"ink": "All", "print": false}),
        json!({"ink": "None", "neutralDensity": 1}),
        json!({"ink": long, "print": false}),
        json!({"ink": "Gold", "neutralDensity": "NaN"}),
        json!({"ink": "Gold", "neutralDensity": -1}),
        json!({"ink": "Gold", "neutralDensity": 1e9}),
        json!({"ink": "Gold", "inks": [{"ink": "Gold", "print": false}]}),
        json!({"print": false}),
        json!({"neutralDensity": 2}),
        json!({"toProcess": true}),
        json!({"alias": "Gold"}),
        json!({"print": false, "inks": [{"ink": "Gold", "neutralDensity": 2}]}),
        json!({"ink": "Gold", "type": ""}),
        json!({"ink": "Gold", "type": 3}),
        json!({"ink": "Gold", "sequence": 0}),
        json!({"ink": "Gold", "sequence": 2.5}),
        json!({"ink": "Gold", "sequence": 1e9}),
        json!({"ink": "Gold", "sequence": 6}),
        json!({"ink": "Gold", "angle": "NaN"}),
        json!({"ink": "Gold", "angle": 1e30}),
        json!({"ink": "Gold", "frequency": 0}),
        json!({"ink": "Gold", "frequency": "abc"}),
        json!({"ink": "Gold", "alias": "None"}),
        json!({"ink": "Foil", "alias": "Gold"}),
        json!({"ink": "Foil", "toProcess": true}),
        json!({"ink": "Cyan", "alias": "Gold"}),
        json!({"disableAliases": 1}),
        json!({"useLabForSpots": "yes"}),
    ] {
        assert!(s.execute("ink.options", &params).is_err(), "{params}");
        assert_eq!(inks(&s), before, "{params}");
    }
}

/// The entries of a batch count as one change: what one of them frees another may take, in either order.
#[test]
fn a_batch_is_judged_by_what_it_leaves() {
    for swap in [
        json!([{"ink": "Gold", "alias": null}, {"ink": "Navy", "alias": "Gold"}]),
        json!([{"ink": "Navy", "alias": "Gold"}, {"ink": "Gold", "alias": null}]),
    ] {
        let mut s = with_spots(&["Gold", "Navy"]);
        s.execute("ink.options", &json!({"ink": "Gold", "alias": "Navy"})).unwrap();
        assert!(s.execute("ink.options", &json!({"ink": "Navy", "alias": "Gold"})).is_err(), "a loop");
        s.execute("ink.options", &json!({"inks": swap})).unwrap();
        assert_eq!(ink(&mut s, "Navy").unwrap()["plate"], "Gold", "{swap}");
    }

    let mut s = with_spots(&["Gold", "Navy"]);
    s.execute("ink.options", &json!({"ink": "Gold", "toProcess": true})).unwrap();
    for key in [json!({"ink": "Gold", "type": "opaque"}), json!({"ink": "Gold", "sequence": 1})] {
        assert!(s.execute("ink.options", &key).is_err(), "no plate of its own: {key}");
    }
    let back = json!({"inks": [{"ink": "Gold", "sequence": 1, "type": "opaque"}, {"ink": "Gold", "toProcess": false}]});
    s.execute("ink.options", &back).unwrap();
    let gold = ink(&mut s, "Gold").unwrap();
    assert_eq!((&gold["sequence"], &gold["inkType"]), (&json!(1), &json!("opaque")));
    assert_eq!(ink(&mut s, "Cyan").unwrap()["sequence"], 2, "the others move along");
    // Every setting back at its default leaves nothing stored.
    let defaults = json!({"ink": "Gold", "sequence": 5, "type": "normal", "angle": 405, "frequency": null});
    s.execute("ink.options", &defaults).unwrap();
    assert!(inks(&s).inks.is_empty(), "{:?}", inks(&s));
}

/// Of a setting given twice for an ink in one batch the last counts, `null` included: the document ends as if the first
/// entry weren't there.
#[test]
fn the_last_value_of_a_setting_in_a_batch_counts() {
    for (key, values) in [
        ("print", json!([true, false])),
        ("neutralDensity", json!([0.9, 2.5, null])),
        ("toProcess", json!([true, false])),
        ("alias", json!(["Navy", "Cyan", null])),
        ("type", json!(["opaque", "transparent", null])),
        ("sequence", json!([1, 3, null])),
        ("angle", json!([10, 20, null])),
        ("frequency", json!([85, 133, null])),
        ("varnish", json!([true, false])),
    ] {
        let values = values.as_array().unwrap();
        for (first, last) in values.iter().flat_map(|first| values.iter().map(move |last| (first, last))) {
            let after = |entries: &[&Value]| {
                let mut s = with_spots(&["Gold", "Navy"]);
                let entries: Vec<Value> = entries.iter().map(|value| json!({"ink": "Gold", key: value})).collect();
                s.execute("ink.options", &json!({"inks": entries})).unwrap();
                inks(&s)
            };
            assert_eq!(after(&[first, last]), after(&[last]), "{key}: {first}, then {last}");
        }
    }
}

/// A call that leaves the Ink Manager as it was makes no undo step.
#[test]
fn ink_options_that_change_nothing_make_no_undo_step() {
    let mut s = with_spots(&["Gold", "Navy"]);
    let steps = |s: &Session| s.doc().unwrap().history.undo.len();
    let set = json!({"inks": [{"ink": "Gold", "sequence": 1, "angle": 15}, {"ink": "Navy", "alias": "Gold"}]});
    let untouched = [
        json!({}),
        json!({"ink": "Gold", "type": "normal"}),
        json!({"ink": "Gold", "alias": null}),
        json!({"ink": "Gold", "sequence": 5}),
        json!({"allToProcess": false}),
    ];
    let before = steps(&s);
    for params in untouched {
        s.execute("ink.options", &params).unwrap();
        assert_eq!(steps(&s), before, "{params}");
    }
    s.execute("ink.options", &set).unwrap();
    assert_eq!(steps(&s), before + 1);
    s.execute("ink.options", &set).unwrap();
    assert_eq!(steps(&s), before + 1, "the same settings again");
}

/// An alias that closes a loop shows nowhere. Taking away the alias it loops with must not put it into effect.
#[test]
fn removing_one_alias_of_a_stored_loop_wakes_no_other() {
    let mut s = with_spots(&["Gold", "Navy"]);
    s.edit(|d, _| {
        d.inks.aliases = vec![("Gold".into(), "Navy".into()), ("Navy".into(), "Gold".into())];
        Ok(())
    })
    .unwrap();
    assert_eq!(ink(&mut s, "Navy").unwrap()["plate"], "Navy");
    s.execute("ink.options", &json!({"ink": "Gold", "alias": null})).unwrap();
    assert_eq!(ink(&mut s, "Navy").unwrap()["plate"], "Navy");
}

/// An IDML package, which has neither switch, prints each spot as the document does, and an alias left out for that is
/// counted as lost.
#[test]
fn an_idml_package_prints_aliased_spots_as_the_document_does() {
    use designcraft_pdf::inks::{ink_set, spot_output};
    let output = |d: &designcraft_doc::Document| {
        let set = ink_set(d);
        ["Gold", "Navy"].map(|name| {
            let (ink, process) = spot_output(d, &set, name);
            (ink.to_owned(), process)
        })
    };
    for (switches, lost) in [(json!({}), 0), (json!({"allToProcess": true}), 1), (json!({"disableAliases": true}), 1)] {
        for converted in [false, true] {
            let mut s = with_spots(&["Gold", "Navy"]);
            let batch = json!({"inks": [{"ink": "Gold", "alias": "Navy"}, {"ink": "Navy", "toProcess": converted}]});
            s.execute("ink.options", &batch).unwrap();
            s.execute("ink.options", &switches).unwrap();
            let d = &s.doc().unwrap().doc;
            let back = designcraft_idml::import_idml(&designcraft_idml::export_idml(d)).unwrap();
            assert_eq!(output(&back), output(d), "{switches}, Navy converted: {converted}");
            assert_eq!(designcraft_idml::unwritten(d).ink_settings, lost, "{switches}");
        }
    }
}

/// A varnish has the type Transparent until one is chosen. A chosen type wins, Normal included, also when it comes in
/// one batch with the flag, and stays when the flag goes.
#[test]
fn a_varnish_is_transparent_until_a_type_is_chosen() {
    let mut s = with_spots(&["Gloss"]);
    for (change, now, default) in [
        (json!({"varnish": true}), "transparent", "transparent"),
        (json!({"type": "normal"}), "normal", "transparent"),
        (json!({"type": null}), "transparent", "transparent"),
        (json!({"type": "opaque"}), "opaque", "transparent"),
        (json!({"varnish": false}), "opaque", "normal"),
        (json!({"type": "normal", "varnish": true}), "normal", "transparent"),
        (json!({"type": "transparent"}), "transparent", "transparent"),
        (json!({"varnish": false}), "normal", "normal"),
    ] {
        let mut params = change.clone();
        params["ink"] = json!("Gloss");
        s.execute("ink.options", &params).unwrap();
        let gloss = ink(&mut s, "Gloss").unwrap();
        assert_eq!((&gloss["inkType"], &gloss["defaultInkType"]), (&json!(now), &json!(default)), "{change}");
        let bytes = crate::cmd::file_bytes(&s.doc().unwrap().doc).unwrap();
        assert_eq!(crate::cmd::file_from(&bytes).unwrap().inks, inks(&s), "{change}");
    }
    assert!(inks(&s).inks.is_empty(), "{:?}", inks(&s));
}

/// A varnish flag on a name that is no spot swatch, which only an edited file has, gives the ink no default of its own.
#[test]
fn a_varnish_flag_without_a_spot_swatch_changes_no_type() {
    let mut s = with_spots(&[]);
    s.edit(|d, _| {
        for name in ["Foil", "Cyan"] {
            d.inks.set(name, |i| (i.varnish, i.print) = (true, false));
        }
        Ok(())
    })
    .unwrap();
    for name in ["Foil", "Cyan"] {
        let ink = ink(&mut s, name).unwrap();
        assert_eq!((&ink["varnish"], &ink["inkType"], &ink["defaultInkType"]), (&json!(false), &json!("normal"), &json!("normal")), "{name}");
    }
}

#[test]
fn ink_settings_survive_a_save() {
    let mut s = with_spots(&["Gold", "Navy"]);
    let gold = json!({"ink": "Gold", "type": "opaqueIgnore", "sequence": 1, "angle": -15.5, "frequency": 133.3});
    let set = json!({"disableAliases": true, "useLabForSpots": true, "inks": [gold, {"ink": "Navy", "alias": "cyan"}]});
    s.execute("ink.options", &set).unwrap();
    let bytes = crate::cmd::file_bytes(&s.doc().unwrap().doc).unwrap();
    assert_eq!(crate::cmd::file_from(&bytes).unwrap().inks, inks(&s));
}

#[test]
fn ink_settings_follow_swatch_rename_and_delete() {
    let mut s = with_spots(&["Gold"]);
    s.execute("ink.options", &json!({"ink": "Gold", "print": false})).unwrap();
    s.execute("swatch.options", &json!({"name": "Gold", "to": "Brass"})).unwrap();
    assert_eq!(ink(&mut s, "Brass").unwrap()["print"], false, "the setting follows the rename");
    assert!(ink(&mut s, "Gold").is_none());
    s.execute("swatch.delete", &json!({"name": "Brass"})).unwrap();
    assert!(inks(&s).settings("Brass").is_none(), "deleting the swatch drops its settings");
    assert!(ink(&mut s, "Brass").is_none(), "no settings-only row is left behind");
    s.execute("edit.undo", &json!({})).unwrap();
    assert_eq!(ink(&mut s, "Brass").unwrap()["print"], false, "undo restores swatch and setting together");
    s.execute("ink.options", &json!({"ink": "Cyan", "neutralDensity": 0.9})).unwrap();
    let cyan = inks(&s).settings("Cyan").cloned();
    s.execute("swatch.options", &json!({"name": "Brass", "to": "Cyan"})).unwrap();
    assert_eq!(inks(&s).settings("Cyan").cloned(), cyan, "a spot renamed to a process name leaves the process ink's settings alone");
    assert!(inks(&s).settings("Brass").is_none(), "the renamed spot's own settings go");
}

#[test]
fn only_a_spot_swatch_is_a_varnish_and_it_takes_no_conversion_or_alias() {
    let mut s = with_spots(&["Gloss", "Gold"]);
    s.execute("swatch.create", &json!({"name": "Red", "color": {"c": 0, "m": 100, "y": 100, "k": 0}})).unwrap();
    let before = inks(&s);
    for name in ["Red", "Cyan", "Unlisted"] {
        assert!(s.execute("ink.options", &json!({"ink": name, "varnish": true})).is_err(), "{name}");
    }
    assert!(s.execute("swatch.options", &json!({"name": "Red", "varnish": true})).is_err());
    assert_eq!(inks(&s), before);

    // The colour type and the flag go together, and one undo takes both back.
    s.execute("swatch.options", &json!({"name": "Red", "spot": true, "varnish": true})).unwrap();
    assert_eq!(ink(&mut s, "Red").unwrap()["varnish"], true);
    s.execute("edit.undo", &json!({})).unwrap();
    assert!(ink(&mut s, "Red").is_none() && inks(&s) == before);

    s.execute("ink.options", &json!({"ink": "Gloss", "varnish": true})).unwrap();
    for p in [json!({"ink": "Gloss", "toProcess": true}), json!({"ink": "Gloss", "alias": "Gold"})] {
        assert!(s.execute("ink.options", &p).is_err(), "{p}");
    }
    s.execute("swatch.options", &json!({"name": "Gloss", "spot": false})).unwrap();
    assert!(ink(&mut s, "Gloss").is_none(), "a process swatch is no ink");
    s.execute("swatch.options", &json!({"name": "Gloss", "spot": true})).unwrap();
    assert_eq!(ink(&mut s, "Gloss").unwrap()["varnish"], false, "a swatch made spot again starts without the flag");
}
