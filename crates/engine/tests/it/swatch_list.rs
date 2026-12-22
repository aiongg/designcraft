//! The Swatches panel's list commands as a script runs them: one undo step each, refusals that
//! change nothing, and copies between documents. The list rules themselves are tested on generated
//! documents in `designcraft-doc`.

use designcraft_engine::Session;
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

fn color(s: &mut Session, name: &str, c: u32, spot: bool) {
    run(s, "swatch.create", json!({"name": name, "color": {"c": c, "m": 0, "y": 0, "k": 0}, "spot": spot}));
}

fn filled(s: &mut Session, swatch: &str) -> u64 {
    let id = run(s, "frame.create", json!({"rect": [10, 10, 60, 60]}))["id"].as_u64().unwrap();
    run(s, "object.fill", json!({"swatch": swatch, "ids": [id]}));
    id
}

fn fill(s: &Session, id: u64) -> String {
    s.doc().unwrap().doc.item(designcraft_doc::ItemId(id)).unwrap().fill.swatch.clone()
}

fn names(s: &Session) -> Vec<String> {
    s.doc().unwrap().doc.swatches.iter().map(|w| w.name.clone()).collect()
}

fn undo_len(s: &Session) -> usize {
    s.doc().unwrap().history.undo.len()
}

/// "Base" with a tint and a group, "Red" on a frame and in a paragraph style, "Spare" unused.
fn palette() -> (Session, u64) {
    let mut s = Session::new();
    run(&mut s, "file.new", json!({}));
    for (name, c, spot) in [("Base", 80, true), ("Red", 40, false), ("Spare", 20, false)] {
        color(&mut s, name, c, spot);
    }
    s.edit(|d, _| {
        let value = designcraft_color::SwatchValue::Tint { base: "Base".into(), tint: 0.5 };
        d.swatches.push(designcraft_color::Swatch { value, ..designcraft_color::Swatch::color("Base 50%", designcraft_color::Color::BLACK) });
        Ok(())
    })
    .unwrap();
    run(&mut s, "swatch.newColorGroup", json!({"name": "G", "swatches": ["Base", "Red"]}));
    run(&mut s, "style.paragraph.create", json!({"name": "In red", "chars": {"fill": "Red"}}));
    let id = filled(&mut s, "Red");
    (s, id)
}

/// Each command changes the document in one undo step, and Undo brings back the swatches, their
/// uses, groups and order.
#[test]
fn list_commands_are_one_undo_step_each() {
    let (mut s, id) = palette();
    for (command, params) in [
        ("swatch.duplicate", json!({"names": ["Red", "Base 50%"]})),
        ("swatch.delete", json!({"names": ["Red", "Spare"], "replaceWith": "Base"})),
        ("swatch.delete", json!({"names": ["Red", "Base"], "unnamed": true})),
        ("swatch.merge", json!({"names": ["Spare", "Red", "Base"]})),
        ("swatch.sort", json!({"by": "value", "scope": "all"})),
        ("swatch.sort", json!({"by": "name", "scope": "selected", "names": ["Spare", "Base 50%"]})),
        ("swatch.move", json!({"names": ["Spare"], "before": "Red"})),
        ("swatch.move", json!({"names": ["Red"], "group": null})),
        ("swatch.moveToGroup", json!({"swatches": ["Spare"], "group": "G", "before": "Red"})),
        ("swatch.newColorGroup", json!({"swatches": ["Spare", "Red"]})),
        ("swatch.duplicateColorGroup", json!({"name": "G"})),
        ("swatch.renameColorGroup", json!({"name": "G", "to": "g"})),
        ("swatch.ungroupColorGroup", json!({"name": "G"})),
        ("swatch.deleteColorGroup", json!({"name": "G", "unnamed": true})),
        ("swatch.deleteColorGroup", json!({"names": ["G"], "replaceWith": "Spare"})),
    ] {
        let (before, steps) = (s.doc().unwrap().doc.clone(), undo_len(&s));
        run(&mut s, command, params.clone());
        assert_ne!(*s.doc().unwrap().doc, *before, "{command} {params}");
        assert_eq!(undo_len(&s), steps + 1, "{command} {params}");
        assert!(names(&s).contains(&fill(&s, id)), "{command} {params}: the frame names a swatch of the document");
        run(&mut s, "edit.undo", json!({}));
        assert_eq!(*s.doc().unwrap().doc, *before, "{command} {params}");
    }
}

/// What a command can't do changes nothing and adds no undo step, and so does a call with nothing
/// to change.
#[test]
fn refused_and_empty_list_commands_leave_the_document_alone() {
    let (mut s, _) = palette();
    s.edit(|d, _| {
        let gradient = designcraft_color::SwatchValue::Gradient { gradient: designcraft_color::Gradient::default() };
        d.swatches.push(designcraft_color::Swatch { value: gradient, ..designcraft_color::Swatch::color("Sky", designcraft_color::Color::BLACK) });
        Ok(())
    })
    .unwrap();
    run(&mut s, "swatch.newColorGroup", json!({"name": "Other"}));
    run(&mut s, "swatch.sort", json!({"by": "name", "scope": "all"}));
    let (before, steps) = (s.doc().unwrap().doc.clone(), undo_len(&s));
    for (command, params, says) in [
        ("swatch.duplicate", json!({"names": ["Red", "[None]"]}), "can't be duplicated"),
        ("swatch.duplicate", json!({"names": ["Red", 1]}), "must be strings"),
        ("swatch.duplicate", json!({"names": ["Missing"]}), "no swatch"),
        ("swatch.delete", json!({"names": ["Base"]}), "`Base` is in use; give replaceWith or unnamed"),
        ("swatch.delete", json!({"name": "Red"}), "in use"),
        ("swatch.delete", json!({"names": ["Base"], "replaceWith": "[None]"}), "must be a colour swatch"),
        ("swatch.delete", json!({"names": ["Red"], "replaceWith": "Red"}), "no swatch `Red` to replace with"),
        ("swatch.delete", json!({"names": ["Red"], "replaceWith": "Base", "unnamed": true}), "not both"),
        ("swatch.delete", json!({"names": ["Red", "[Black]"], "unnamed": true}), "special swatches"),
        ("swatch.merge", json!({"names": []}), "two or more"),
        ("swatch.merge", json!({"names": ["Red", "Red", "Missing"]}), "two or more"),
        ("swatch.merge", json!({"names": ["Red", "[Paper]"]}), "special swatches"),
        ("swatch.merge", json!({"names": ["Red", "Sky"]}), "gradient with a colour"),
        ("swatch.merge", json!({"names": ["Red", "Spare"], "into": "Base"}), "`into` must be one"),
        ("swatch.sort", json!({"by": "size", "scope": "all"}), "by must be"),
        ("swatch.sort", json!({"by": "name", "scope": "selected"}), "give names"),
        ("swatch.move", json!({"names": ["Red"]}), "give before or group"),
        ("swatch.move", json!({"names": ["[Black]"], "group": "G"}), "can't be moved"),
        ("swatch.move", json!({"names": ["Spare"], "before": "[None]"}), "nothing can go before"),
        ("swatch.move", json!({"names": ["Spare"], "group": null, "before": "Red"}), "no swatch `Red` there"),
        ("swatch.move", json!({"names": ["Spare"], "group": "Missing"}), "no color group"),
        ("swatch.moveToGroup", json!({"swatches": ["Spare"], "group": "Missing"}), "no color group `Missing`"),
        ("swatch.moveToGroup", json!({"swatches": ["Spare", "[Black]"], "group": "G"}), "`[Black]` can't go in a group"),
        ("swatch.moveToGroup", json!({"swatches": ["Missing"], "group": "G"}), "no swatch `Missing`"),
        ("swatch.newColorGroup", json!({"name": " G "}), "a group named `G` exists"),
        ("swatch.newColorGroup", json!({"name": 1}), "must be a string"),
        ("swatch.newColorGroup", json!({"swatches": ["Spare", "[Black]"]}), "`[Black]` can't go in a group"),
        ("swatch.newColorGroup", json!({"swatches": ["Missing"]}), "`Missing` can't go in a group"),
        ("swatch.newColorGroup", json!({"fromItems": [999_999]}), "no object"),
        ("swatch.duplicateColorGroup", json!({"name": "Missing"}), "no color group `Missing`"),
        ("swatch.renameColorGroup", json!({"name": "G", "to": " "}), "can't be empty"),
        ("swatch.renameColorGroup", json!({"name": "G", "to": "Other"}), "a group named `Other` exists"),
        ("swatch.renameColorGroup", json!({"name": "Missing", "to": "New"}), "no color group"),
        ("swatch.ungroupColorGroup", json!({"name": "g"}), "no color group `g`"),
        ("swatch.deleteColorGroup", json!({"name": "G"}), "`Base` is in use; give replaceWith or unnamed"),
        ("swatch.deleteColorGroup", json!({"names": ["Other", "Missing"]}), "no color group `Missing`"),
        ("swatch.deleteColorGroup", json!({"name": "G", "replaceWith": "Red"}), "no swatch `Red` to replace with"),
        ("swatch.deleteColorGroup", json!({"name": "G", "replaceWith": "[None]"}), "must be a colour swatch"),
        ("swatch.copy", json!({"names": ["Red"], "to": 0}), "choose another document"),
        ("swatch.copy", json!({"names": ["Red"], "to": 9}), "no such document"),
    ] {
        let e = s.execute(command, &params).expect_err(command).to_string();
        assert!(e.contains(says), "{command} {params}: {e}");
        assert!(std::sync::Arc::ptr_eq(&s.doc().unwrap().doc, &before), "{command} {params}");
    }
    assert_eq!(run(&mut s, "swatch.sort", json!({"by": "name", "scope": "all"}))["moved"], 0);
    assert_eq!(run(&mut s, "swatch.move", json!({"names": ["Red"], "group": "G"}))["moved"], 0, "already the last of its group");
    assert_eq!(run(&mut s, "swatch.moveToGroup", json!({"swatches": ["Red"], "group": "G"}))["moved"], 0);
    assert_eq!(run(&mut s, "swatch.renameColorGroup", json!({"name": "G", "to": "G"}))["name"], "G");
    assert_eq!(run(&mut s, "swatch.addUnnamed", json!({}))["added"], 0);
    assert_eq!(run(&mut s, "swatch.delete", json!({"names": ["Missing"]}))["deleted"], 0);
    assert_eq!(undo_len(&s), steps);
}

/// The Ink Manager follows: a merged spot ink's settings pass to the one that stays when it has none, an ink printed on
/// a deleted one's plate prints on its own, and the deleted ink's settings go.
#[test]
fn ink_settings_follow_a_merge_and_a_deletion() {
    let mut s = Session::new();
    run(&mut s, "file.new", json!({}));
    for (i, name) in ["Gold", "Old Gold", "Bronze"].into_iter().enumerate() {
        color(&mut s, name, 30 + 10 * i as u32, true);
    }
    run(&mut s, "ink.options", json!({"ink": "Old Gold", "print": false}));
    run(&mut s, "ink.options", json!({"ink": "Bronze", "alias": "Old Gold"}));
    let inks = |s: &Session| s.doc().unwrap().doc.inks.clone();
    run(&mut s, "swatch.merge", json!({"names": ["Gold", "Old Gold"]}));
    assert!(!inks(&s).prints("Gold"));
    assert!(inks(&s).settings("Old Gold").is_none());
    assert_eq!(inks(&s).aliases, [("Bronze".to_string(), "Gold".to_string())]);
    run(&mut s, "swatch.delete", json!({"name": "Gold"}));
    assert!(inks(&s).prints("Gold") && inks(&s).aliases.is_empty());
}

/// Only the unnamed colours something uses are listed; one left behind by an edit stays hidden.
#[test]
fn add_unnamed_lists_only_the_colours_in_use() {
    let mut s = Session::new();
    run(&mut s, "file.new", json!({}));
    let id = filled(&mut s, "[Black]");
    let unnamed = |s: &mut Session, m: u32| {
        run(s, "object.color", json!({"color": {"c": 20, "m": m, "y": 0, "k": 0}, "ids": [id]}))["swatch"].as_str().unwrap().to_string()
    };
    let (stale, used) = (unnamed(&mut s, 10), unnamed(&mut s, 80));
    assert_eq!(run(&mut s, "swatch.addUnnamed", json!({}))["names"], json!([used]));
    let hidden = |n: &str| s.doc().unwrap().doc.swatch(n).unwrap().hidden;
    assert!(hidden(&stale) && !hidden(&used));
}

/// An unnamed colour that a script moves into a group is listed there, as in a new group.
#[test]
fn an_unnamed_colour_moved_into_a_group_becomes_listed() {
    let (mut s, _) = palette();
    for (m, command, key) in [(80, "swatch.moveToGroup", "swatches"), (60, "swatch.move", "names")] {
        let id = filled(&mut s, "[Paper]");
        run(&mut s, "object.color", json!({"color": {"c": 20, "m": m, "y": 0, "k": 0}, "ids": [id]}));
        let unnamed = fill(&s, id);
        let hidden = |s: &Session| s.doc().unwrap().doc.swatch(&unnamed).unwrap().hidden;
        assert!(hidden(&s));
        run(&mut s, command, json!({key: [unnamed], "group": "G"}));
        assert!(!hidden(&s), "{command}");
        run(&mut s, "edit.undo", json!({}));
        assert!(hidden(&s), "{command}: Undo");
    }
}

/// A colour group made from objects holds what they and their text are painted with, styles, tint
/// bases and unnamed colours included, in the panel's order, and nothing of the other objects.
#[test]
fn a_color_group_from_objects_holds_the_swatches_they_use() {
    let (mut s, red) = palette();
    for (name, c) in [("Text", 10), ("Edge", 15), ("Elsewhere", 5)] {
        color(&mut s, name, c, false);
    }
    run(&mut s, "style.paragraph.create", json!({"name": "In text colour", "chars": {"fill": "Text"}}));
    run(&mut s, "object.stroke", json!({"swatch": "Edge", "weight": 2, "ids": [red]}));
    let tinted = filled(&mut s, "Base 50%");
    let mixed = filled(&mut s, "[Paper]");
    run(&mut s, "object.color", json!({"color": {"c": 20, "m": 80, "y": 0, "k": 0}, "ids": [mixed]}));
    let unnamed = fill(&s, mixed);
    let text = run(&mut s, "frame.create", json!({"rect": [72, 300, 300, 400], "content": "text", "text": "Hello"}));
    run(&mut s, "text.select", json!({"story": text["story"], "anchor": 0, "focus": 5}));
    run(&mut s, "style.paragraph.apply", json!({"name": "In text colour"}));
    filled(&mut s, "Elsewhere");
    let before = s.doc().unwrap().doc.clone();
    assert!(before.swatch(&unnamed).unwrap().hidden);

    let ids = json!([red, tinted, mixed, text["id"]]);
    let made = run(&mut s, "swatch.newColorGroup", json!({"name": "Art", "fromItems": ids}));
    let groups = run(&mut s, "swatch.colorGroups", json!({}))["groups"].clone();
    // The top level first, then what group "G" held.
    let mut held: Vec<String> = names(&s).into_iter().filter(|n| ["Base 50%", "Text", "Edge", unnamed.as_str()].contains(&n.as_str())).collect();
    held.extend(["Base".to_string(), "Red".to_string()]);
    assert_eq!(groups, json!([{"name": "G", "swatches": []}, {"name": "Art", "swatches": held}]));
    assert_eq!(made["added"], held.len());
    assert!(!s.doc().unwrap().doc.swatch(&unnamed).unwrap().hidden);
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(*s.doc().unwrap().doc, *before);

    run(&mut s, "selection.set", json!({"ids": [red]}));
    assert_eq!(run(&mut s, "swatch.newColorGroup", json!({"fromItems": true}))["added"], 2, "the selected object's fill and stroke");
}

/// Swatches copied to another document: one it lacks is added, one it defines alike is reused, one
/// it defines differently is numbered. It is one undo step there and none here.
#[test]
fn copies_to_another_document_number_a_name_clash() {
    let mut s = Session::new();
    run(&mut s, "file.new", json!({}));
    color(&mut s, "Brand", 90, false);
    color(&mut s, "Match", 30, false);
    let theirs = names(&s);
    run(&mut s, "file.new", json!({}));
    for (name, c) in [("Brand", 10), ("Accent", 50), ("Match", 30)] {
        color(&mut s, name, c, false);
    }
    let steps = undo_len(&s);
    let copied = json!({"names": ["Accent", "Match", "Brand", "brand", "[Black]"], "to": 0});
    let r = run(&mut s, "swatch.copy", copied.clone());
    assert_eq!(r["reused"], json!(["Match"]));
    assert_eq!(r["renamed"], json!({"Brand": "Brand 2"}));
    assert_eq!(r["unknown"], json!(["brand"]), "names are compared exactly");
    let again = run(&mut s, "swatch.copy", copied);
    assert_eq!((&again["added"], &again["renamed"]), (&json!([]), &r["renamed"]), "copied again, the same swatches are used");
    assert!(again["reused"].as_array().unwrap().contains(&json!("Brand 2")));
    assert_eq!((s.active_index(), undo_len(&s)), (Some(1), steps));
    let brand = s.doc().unwrap().doc.resolve_color("Brand", 1.0);

    s.set_active(0);
    let d = &s.doc().unwrap().doc;
    assert_eq!(d.resolve_color("Brand 2", 1.0), brand);
    assert_ne!(d.resolve_color("Brand", 1.0), brand, "this document's own keeps its colour");
    assert!(d.swatch("Accent").is_some());
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(names(&s), theirs, "one undo step for both copies");

    // Copying only what is there already leaves no undo step.
    let steps = undo_len(&s);
    s.set_active(1);
    run(&mut s, "swatch.copy", json!({"names": ["Match"], "to": 0}));
    s.set_active(0);
    assert_eq!(undo_len(&s), steps);
}

/// New documents start with the default swatches as edited, the special ones always leading them;
/// open documents keep theirs, and a reset brings back the ones the application comes with.
#[test]
fn default_swatches_are_what_new_documents_start_with() {
    let mut s = Session::new();
    run(&mut s, "file.new", json!({}));
    let factory = names(&s);
    let mut list = run(&mut s, "swatch.defaults", json!({}))["swatches"].clone();
    let list = list.as_array_mut().unwrap();
    let mut house = list.pop().unwrap();
    house["name"] = json!("House Blue");
    list.insert(0, house);
    run(&mut s, "swatch.setDefaults", json!({"swatches": list}));
    assert_eq!(names(&s), factory, "the open document");

    run(&mut s, "file.new", json!({}));
    let now = names(&s);
    let specials = s.doc().unwrap().doc.swatches.iter().take_while(|w| w.locked).count();
    assert_eq!(now[..specials], factory[..specials]);
    assert_eq!(now[specials], "House Blue");
    assert_eq!(now.len(), factory.len());

    assert!(s.execute("swatch.setDefaults", &json!({"swatches": [{"name": 1}]})).is_err());
    run(&mut s, "swatch.setDefaults", json!({"swatches": null}));
    run(&mut s, "file.new", json!({}));
    assert_eq!(names(&s), factory);
}

/// Colour chosen for the next typed text follows a deletion of several swatches, also when an unnamed colour that takes
/// one's place gets the name another of them had.
#[test]
fn the_next_typed_text_keeps_its_colour_when_names_change_hands() {
    let mut s = Session::new();
    run(&mut s, "file.new", json!({}));
    color(&mut s, "Pick", 10, false);
    color(&mut s, "C=10 M=0 Y=0 K=0", 20, false);
    for name in ["Pick", "C=10 M=0 Y=0 K=0"] {
        filled(&mut s, name);
    }
    let wanted = s.doc().unwrap().doc.resolve_color("Pick", 1.0);
    let story = run(&mut s, "frame.create", json!({"rect": [72, 72, 300, 200], "content": "text", "text": "ab"}))["story"].as_u64().unwrap();
    run(&mut s, "text.select", json!({"story": story, "anchor": 2, "focus": 2}));
    run(&mut s, "type.char", json!({"attrs": {"fill": "Pick"}}));
    run(&mut s, "swatch.delete", json!({"names": ["Pick", "C=10 M=0 Y=0 K=0"], "unnamed": true}));
    run(&mut s, "text.insert", json!({"text": "x"}));
    let d = &s.doc().unwrap().doc;
    let fill = d.story(designcraft_doc::StoryId(story)).unwrap().char_format_of(2).over.fill.clone().unwrap();
    assert_eq!(d.resolve_color(&fill, 1.0), wanted, "{fill}");
}
