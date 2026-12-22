//! Islands, standalone pages, the document's shuffle setting and hidden spreads, through the
//! commands. What each page change does to spreads is tested against a model in designcraft-doc.
use designcraft_engine::Session;
use serde_json::{Value, json};

fn session(pages: usize) -> Session {
    let mut s = Session::new();
    s.execute("file.new", &json!({"pages": pages})).unwrap();
    s
}

/// (pages, shuffles, hidden) of each spread, as `document.inspect` reports them.
fn spreads(s: &mut Session) -> Vec<(usize, bool, bool)> {
    let d = s.execute("document.inspect", &json!({})).unwrap();
    let flag = |sp: &Value, key: &str| sp[key].as_bool().unwrap();
    d["spreads"].as_array().unwrap().iter().map(|sp| (sp["pages"].as_array().unwrap().len(), flag(sp, "shuffle"), flag(sp, "hidden"))).collect()
}

/// The command fails with `why` and leaves the document and its undo steps alone.
fn refused(s: &mut Session, id: &str, params: Value, why: &str) {
    let (doc, steps) = (s.doc().unwrap().doc.clone(), s.doc().unwrap().history.undo.len());
    let e = s.execute(id, &params).unwrap_err().to_string();
    assert!(e.contains(why), "{id} {params}: {e}");
    assert!(*doc == *s.doc().unwrap().doc, "{id} {params} changed the document");
    assert_eq!(s.doc().unwrap().history.undo.len(), steps, "{id} {params}: undo step");
}

#[test]
fn inserted_pages_join_an_island_up_to_ten_pages() {
    let mut s = session(6);
    s.execute("layout.spreadShuffle", &json!({"pages": [2], "allow": false})).unwrap();
    s.execute("layout.pages.insert", &json!({"after": 1, "count": 2})).unwrap();
    assert_eq!(spreads(&mut s)[..2], [(1, true, false), (4, false, false)]);
    // Next to its last page too, but not with `join` off.
    s.execute("layout.pages.insert", &json!({"after": 4})).unwrap();
    assert_eq!(spreads(&mut s)[1].0, 5);
    s.execute("layout.pages.insert", &json!({"after": 2, "join": false})).unwrap();
    assert_eq!(spreads(&mut s)[1].0, 5);
    assert_eq!(s.doc().unwrap().doc.page_count(), 10);
    s.execute("layout.pages.insert", &json!({"before": 1, "count": 5})).unwrap();
    assert_eq!(spreads(&mut s)[1], (10, false, false));
    refused(&mut s, "layout.pages.insert", json!({"after": 1}), "a spread holds at most 10 pages: this one has 10, 1 more would make 11");
}

#[test]
fn pages_added_while_the_document_does_not_shuffle_stand_alone() {
    let mut s = session(5);
    s.execute("layout.pages.toSpread", &json!({"page": 4, "spread": 1})).unwrap();
    let before = spreads(&mut s);
    s.execute("layout.documentShuffle", &json!({"allow": false})).unwrap();
    assert_eq!(spreads(&mut s).iter().map(|sp| sp.0).collect::<Vec<_>>(), before.iter().map(|sp| sp.0).collect::<Vec<_>>(), "nothing moves");
    s.execute("layout.pages.insert", &json!({})).unwrap();
    s.execute("layout.documentSetup", &json!({"pages": 8})).unwrap();
    let now = spreads(&mut s);
    assert!(now.iter().all(|sp| !sp.1), "{now:?}");
    assert_eq!(now[before.len()..], [(1, false, false); 3]);
    // A copied spread stays one spread.
    s.execute("layout.pages.duplicateSpread", &json!({"spread": 1, "atEnd": true})).unwrap();
    assert_eq!(spreads(&mut s).last(), Some(&(3, false, false)));
    // Facing pages off and on regroup the lone pages; none of them starts to shuffle.
    for facing in [false, true] {
        s.execute("layout.documentSetup", &json!({"facingPages": facing})).unwrap();
        assert!(spreads(&mut s).iter().all(|sp| !sp.1), "facing {facing}");
    }
    let r = s.execute("layout.documentShuffle", &json!({"allow": true})).unwrap();
    assert!(r["regrouped"].as_u64().unwrap() > 0);
    let now = spreads(&mut s);
    assert!(now.iter().all(|sp| sp.1 && sp.0 <= 2), "{now:?}");
}

#[test]
fn hiding_keeps_one_spread_visible_and_counts_what_changed() {
    let mut s = session(3);
    let r = s.execute("layout.spreadVisibility", &json!({"pages": [2, 3], "hidden": true})).unwrap();
    assert_eq!((&r["changed"], &r["visible"], &r["hidden"]), (&json!(1), &json!(1), &json!([1])));
    let steps = s.doc().unwrap().history.undo.len();
    let r = s.execute("layout.spreadVisibility", &json!({"spreads": [1], "hidden": true})).unwrap();
    assert_eq!(r["changed"], 0);
    assert_eq!(s.doc().unwrap().history.undo.len(), steps, "no step without a change");
    let last = "at least one spread must stay visible";
    refused(&mut s, "layout.spreadVisibility", json!({"spreads": [0, 1], "hidden": true}), last);
    refused(&mut s, "layout.pages.delete", json!({"pages": [0]}), last);
    s.execute("edit.undo", &json!({})).unwrap();
    assert!(spreads(&mut s).iter().all(|sp| !sp.2));
}

#[test]
fn malformed_page_and_spread_lists_are_refused() {
    let mut s = session(6);
    s.execute("layout.spreadShuffle", &json!({"spread": 1, "allow": false})).unwrap();
    for list in [json!([0]), json!([7]), json!([-1]), json!([1.5]), json!(["2"]), json!([]), json!(2), json!([u64::MAX])] {
        refused(&mut s, "layout.spreadVisibility", json!({"pages": list, "hidden": true}), "layout.spreadVisibility");
        refused(&mut s, "layout.spreadShuffle", json!({"pages": list, "allow": false}), "layout.spreadShuffle");
        refused(&mut s, "layout.pages.toSpread", json!({"pages": list, "spread": 1}), "layout.pages.toSpread");
    }
    refused(&mut s, "layout.pages.toSpread", json!({"pages": [1], "spread": 1, "at": 3}), "no place 3");
    refused(&mut s, "layout.pages.toSpread", json!({"pages": [1], "spread": 2}), "shuffles");
    refused(&mut s, "layout.pages.move", json!({"pages": [0], "before": 2}), "Can't insert inside a spread that does not shuffle");
    refused(&mut s, "layout.pages.splitPage", json!({"page": 1}), "page 1 is not in a spread with other pages");
    // A page named twice is one page, and the target's own pages can be among them.
    s.execute("layout.pages.toSpread", &json!({"pages": [6, 1, 6, 2], "spread": 1, "at": 2})).unwrap();
    assert!(spreads(&mut s).contains(&(4, false, false)));
}
