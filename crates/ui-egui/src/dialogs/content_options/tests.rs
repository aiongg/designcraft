use serde_json::json;

use super::*;

/// Two links that differ in one option, and the dialog over them.
fn over_two() -> (DesignApp, Vec<u64>, Dialog) {
    let mut app = DesignApp::new(designcraft_engine::Session::new(), crate::Services::default());
    app.run("file.new", json!({})).unwrap();
    let parent = app.run("frame.create", json!({"rect": [10, 10, 60, 40]})).unwrap()["id"].as_u64().unwrap();
    let place = |x: i32| app.run("content.placeAndLink", json!({"ids": [parent], "x": x, "y": 10})).unwrap()["ids"][0].as_u64().unwrap();
    let ids: Vec<u64> = [100, 200].map(place).to_vec();
    app.run("content.setOptions", json!({"ids": [ids[0]], "options": {"updateOnSave": true, "preserve": {"others": true}}})).unwrap();
    open(&mut app, &json!({"ids": ids})).unwrap();
    let d = app.ui.dialog.take().unwrap();
    (app, ids, d)
}

fn options(app: &mut DesignApp, id: u64) -> Value {
    app.session.execute("content.info", &json!({"item": id})).unwrap()["options"].clone()
}

/// What the links differ in shows neither state and is left alone until it is touched.
#[test]
fn only_what_was_touched_changes_on_every_link_in_one_step() {
    let (mut app, ids, mut d) = over_two();
    assert!(d.fields[UPDATE_ON_SAVE].is_null() && d.fields["preserve.others"].is_null() && d.fields[WARN] == true);
    d.fields.insert(WARN.into(), json!(false));
    d.fields.insert("preserve.appearance".into(), json!(true));
    let steps = app.session.active().unwrap().history.undo.len();
    confirm(&mut app, d).unwrap();
    assert_eq!(app.session.active().unwrap().history.undo.len(), steps + 1);
    for (id, first) in [(ids[0], true), (ids[1], false)] {
        let now = options(&mut app, id);
        assert_eq!((&now[WARN], &now["preserve"]["appearance"]), (&json!(false), &json!(true)));
        assert_eq!((&now[UPDATE_ON_SAVE], &now["preserve"]["others"]), (&json!(first), &json!(first)), "untouched");
    }
}

/// Without a document the dialog sets what new links start with, and existing links keep theirs.
#[test]
fn new_links_start_with_the_options_set_for_them() {
    let (mut app, ids, _) = over_two();
    let before = options(&mut app, ids[1]);
    open(&mut app, &json!({"newLinks": true})).unwrap();
    let mut d = app.ui.dialog.take().unwrap();
    d.fields.insert("preserve.sizeShape".into(), json!(true));
    confirm(&mut app, d).unwrap();
    assert_eq!(options(&mut app, ids[1]), before);
    let new = app.run("content.placeAndLink", json!({"ids": [ids[1]], "x": 300, "y": 10})).unwrap()["ids"][0].as_u64().unwrap();
    assert_eq!(options(&mut app, new)["preserve"]["sizeShape"], true);
    while app.session.active().is_some() {
        app.session.execute("file.close", &json!({"force": true})).unwrap();
    }
    open(&mut app, &json!({})).unwrap();
    assert_eq!(app.ui.dialog.as_ref().map(|d| d.b("preserve.sizeShape")), Some(true));
}
