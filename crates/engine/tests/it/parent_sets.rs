//! Parents made from spreads and copied, deleted together, and hidden on whole spreads, through
//! the commands.
use designcraft_doc::{Document, ItemId, SpreadId, SpreadRef};
use designcraft_engine::Session;
use serde_json::{Value, json};

/// Facing Letter pages: 1, 2-3, 4-5… The one parent, A, is a pair.
fn session(pages: usize) -> Session {
    let mut s = Session::new();
    s.execute("file.new", &json!({"pages": pages, "facingPages": true, "width": 612, "height": 792})).unwrap();
    s
}

fn doc(s: &Session) -> &Document {
    &s.doc().unwrap().doc
}

fn run(s: &mut Session, id: &str, params: Value) -> Value {
    s.execute(id, &params).unwrap_or_else(|e| panic!("{id} {params}: {e}"))
}

fn parent(index: usize) -> Value {
    json!({"kind": "parent", "index": index})
}

fn rect(s: &mut Session, spread: &Value, rect: [i32; 4]) -> ItemId {
    let r = run(s, "frame.create", json!({"spread": spread, "rect": rect, "content": "unassigned"}));
    ItemId(r["id"].as_u64().unwrap())
}

fn text(s: &mut Session, spread: &Value, rect: [i32; 4], text: &str) -> ItemId {
    let r = run(s, "frame.create", json!({"spread": spread, "rect": rect, "content": "text", "text": text, "caret": false}));
    ItemId(r["id"].as_u64().unwrap())
}

/// The parent items drawn behind a page.
fn shown(d: &Document, spread: SpreadRef, page: usize) -> Vec<ItemId> {
    d.shown_parent_items(spread, page).iter().map(|s| s.item.id).collect()
}

/// The parent items that the items of parent `pi` override, those in groups included.
fn overrides(d: &Document, pi: usize) -> Vec<ItemId> {
    let mut out = Vec::new();
    for it in &d.parents[pi].items {
        it.walk(&mut |i| out.extend(i.overrides));
    }
    out
}

/// Page 3 of `s` with a logo of A overridden inside a group, and a folio of A overridden and then
/// deleted. Returns the logo, the folio and a rule of A that page 3 shows as it is.
fn overridden_page(s: &mut Session) -> [ItemId; 3] {
    let logo = rect(s, &parent(0), [700, 60, 800, 120]);
    let folio = text(s, &parent(0), [700, 700, 900, 740], "Folio");
    let rule = rect(s, &parent(0), [700, 650, 1100, 660]);
    let copies = run(s, "layout.overrideParentItems", json!({"page": 2, "ids": [logo.0, folio.0]}));
    let badge = rect(s, &json!(1), [850, 60, 900, 120]);
    run(s, "object.group", json!({"ids": [copies["ids"][0], badge.0]}));
    run(s, "edit.clear", json!({"ids": [copies["ids"][1]]}));
    assert_eq!(doc(s).page(2).unwrap().overridden, [logo, folio]);
    [logo, folio, rule]
}

/// A copy of a parent shows what the original shows: neither the items of its base that the
/// original overrides, in a group too, nor those whose override was deleted (#1469).
#[test]
fn a_duplicated_parent_keeps_its_overrides_of_its_base() {
    let mut s = session(3);
    let [logo, _, rule] = overridden_page(&mut s);
    let b = run(&mut s, "layout.parents.fromSpread", json!({"pages": [2]}))["parents"][0]["id"].clone();
    let c = run(&mut s, "layout.parents.duplicate", json!({"parent": b}))["id"].clone();
    let d = doc(&s);
    for id in [b, c] {
        let pi = d.parent_index(SpreadId(id.as_u64().unwrap())).unwrap();
        assert_eq!(shown(d, SpreadRef::Parent(pi), 1), [rule], "parent {pi}");
        assert_eq!(overrides(d, pi), [logo], "parent {pi}");
    }
    d.check().unwrap();
}
