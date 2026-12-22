//! Liquid page rules: setting and listing them.

use designcraft_engine::Session;
use serde_json::{Value, json};

fn open(params: Value) -> Session {
    let mut s = Session::new();
    s.execute("file.new", &params).unwrap();
    s
}

fn parent(s: &Session, index: usize) -> u64 {
    s.doc().unwrap().doc.parents[index].id.0
}

fn undo_steps(s: &Session) -> usize {
    s.doc().unwrap().history.undo.len()
}

/// The stored and the effective rule of each page, document pages first.
fn rules(s: &mut Session) -> Vec<(String, String)> {
    let rows = s.execute("liquid.pageRules", &json!({})).unwrap();
    let text = |v: &Value| v.as_str().unwrap().to_owned();
    rows.as_array().unwrap().iter().map(|r| (text(&r["rule"]), text(&r["effective"]))).collect()
}

#[test]
fn a_rule_goes_to_the_pages_named_in_one_step_and_moves_nothing() {
    let mut s = open(json!({"pages": 3, "facingPages": false}));
    s.execute("frame.create", &json!({"rect": [40, 40, 140, 140]})).unwrap();
    let (items, steps) = (s.doc().unwrap().doc.spreads[0].items.clone(), undo_steps(&s));
    let done = s.execute("liquid.pageRule", &json!({"rule": "scale", "pages": [1, 3, 1]})).unwrap();
    assert_eq!(done, json!({"pages": 2, "rule": "scale"}));
    assert_eq!(undo_steps(&s), steps + 1);
    let stored: Vec<String> = rules(&mut s).into_iter().map(|(rule, _)| rule).collect();
    assert_eq!(stored, ["scale", "off", "scale", "off"]);
    assert!(s.doc().unwrap().doc.spreads[0].items == items, "setting a rule moves nothing");
    // The rule the pages have already: no step to undo.
    let again = s.execute("liquid.pageRule", &json!({"rule": "scale", "pages": [3]})).unwrap();
    assert_eq!((again, undo_steps(&s)), (json!({"pages": 1, "rule": "scale"}), steps + 1));
    s.execute("edit.undo", &json!({})).unwrap();
    assert!(rules(&mut s).iter().all(|(rule, _)| rule == "off"));
}

#[test]
fn a_page_follows_its_parent_page_one_level_deep() {
    let mut s = open(json!({"pages": 3, "facingPages": false}));
    s.execute("layout.parents.new", &json!({"prefix": "B", "name": "Second"})).unwrap();
    let (a, b) = (parent(&s, 0), parent(&s, 1));
    s.execute("layout.pages.applyParent", &json!({"pages": [1], "parent": b})).unwrap();
    s.execute("layout.pages.applyParent", &json!({"pages": [2], "parent": null})).unwrap();
    s.execute("liquid.pageRule", &json!({"rule": "controlledByParent"})).unwrap();
    s.execute("liquid.pageRule", &json!({"rule": "scale", "parent": a, "page": 0})).unwrap();
    s.execute("liquid.pageRule", &json!({"rule": "controlledByParent", "parent": b, "page": 0})).unwrap();
    let rows = s.execute("liquid.pageRules", &json!({})).unwrap();
    let row = |page: Value, rule: &str, effective: &str| json!({"page": page, "rule": rule, "effective": effective});
    let follows = "controlledByParent";
    assert_eq!(
        rows,
        json!([
            row(json!(1), follows, "scale"),
            row(json!(2), follows, "off"),
            row(json!(3), follows, "off"),
            row(json!({"parent": a, "page": 0}), "scale", "scale"),
            row(json!({"parent": b, "page": 0}), follows, "off"),
        ])
    );
}

#[test]
fn parents_named_together_take_the_rule_on_all_their_pages_in_one_step() {
    let mut s = open(json!({"pages": 1, "facingPages": true}));
    s.execute("layout.parents.new", &json!({"prefix": "B", "name": "Second"})).unwrap();
    let (ids, steps) = ([parent(&s, 0), parent(&s, 1)], undo_steps(&s));
    let pages: usize = s.doc().unwrap().doc.parents.iter().map(|sp| sp.pages.len()).sum();
    assert_eq!(s.execute("liquid.pageRule", &json!({"rule": "reCenter", "parents": ids})).unwrap()["pages"], pages);
    assert_eq!(undo_steps(&s), steps + 1);
    let d = &s.doc().unwrap().doc;
    assert!(d.parents.iter().flat_map(|sp| &sp.pages).all(|pg| pg.liquid == designcraft_doc::LiquidRule::ReCenter));
    assert_eq!(d.spreads[0].pages[0].liquid, designcraft_doc::LiquidRule::Off);
}

#[test]
fn a_call_that_names_no_page_or_no_rule_is_refused_and_changes_nothing() {
    let mut s = open(json!({"pages": 2, "facingPages": false}));
    let id = parent(&s, 0);
    s.execute("liquid.pageRule", &json!({"rule": "reCenter"})).unwrap();
    let (before, steps) = (s.doc().unwrap().doc.clone(), undo_steps(&s));
    for (params, why) in [
        (json!({"pages": [1]}), "`rule`"),
        (json!({"rule": "stretch"}), "`rule`"),
        (json!({"rule": 1}), "`rule`"),
        (json!({"rule": "scale", "pages": [3]}), "no page 3"),
        (json!({"rule": "scale", "pages": [1, 0]}), "no page 0"),
        (json!({"rule": "scale", "pages": [-1]}), "no page -1"),
        (json!({"rule": "scale", "pages": [u64::MAX]}), "no page"),
        (json!({"rule": "scale", "pages": [1, "a"]}), "page numbers"),
        (json!({"rule": "scale", "pages": [1e300]}), "page numbers"),
        (json!({"rule": "scale", "pages": []}), "page numbers"),
        (json!({"rule": "scale", "pages": 1}), "page numbers"),
        (json!({"rule": "scale", "page": 0}), "`parent`"),
        (json!({"rule": "scale", "pages": [1], "parent": id, "page": 0}), "only one of"),
        (json!({"rule": "scale", "parents": [id], "pages": [1]}), "only one of"),
        (json!({"rule": "scale", "parents": []}), "names no parent"),
        (json!({"rule": "scale", "parents": [id, 999_999]}), "999999"),
        (json!({"rule": "scale", "parent": 999_999, "page": 0}), "no such parent"),
        (json!({"rule": "scale", "parent": id, "page": 9}), "no such parent page"),
        (json!({"rule": "scale", "parent": id}), "no such parent page"),
    ] {
        let e = s.execute("liquid.pageRule", &params).unwrap_err().to_string();
        assert!(e.contains(why), "{params}: {e}");
        assert!(s.doc().unwrap().doc == before && undo_steps(&s) == steps, "{params} changed the document");
    }
}
