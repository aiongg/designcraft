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
