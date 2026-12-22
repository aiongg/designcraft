//! Parents made from spreads and copied, deleted together, and hidden on whole spreads, through
//! the commands.
use std::sync::Arc;

use designcraft_doc::{Document, ItemId, ParentInfo, SpreadId, SpreadRef};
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

fn steps(s: &Session) -> usize {
    s.doc().unwrap().history.undo.len()
}

/// The command fails with `why` and leaves the document and its undo steps alone.
fn refused(s: &mut Session, id: &str, params: Value, why: &str) {
    let (before, undo) = (doc(s).clone(), steps(s));
    let e = s.execute(id, &params).unwrap_err().to_string();
    assert!(e.contains(why), "{id} {params}: {e}");
    assert!(before == *doc(s), "{id} {params} changed the document");
    assert_eq!(steps(s), undo, "{id} {params}: undo step");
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

#[test]
fn save_as_parent_copies_the_spread_with_its_threads_guides_and_base() {
    let mut s = session(5);
    let a = doc(&s).parents[0].id;
    let folio = text(&mut s, &parent(0), [40, 740, 200, 770], "Folio");
    rect(&mut s, &json!(1), [40, 40, 200, 100]);
    rect(&mut s, &json!(1), [-200, 40, -100, 100]);
    // A thread over pages 2 and 3 that goes on to page 4, on the next spread.
    let first = text(&mut s, &json!(1), [40, 200, 300, 300], "Story");
    let second = text(&mut s, &json!(1), [700, 200, 900, 300], "");
    let third = text(&mut s, &json!(2), [40, 200, 300, 300], "");
    run(&mut s, "text.thread", json!({"from": first.0, "to": second.0}));
    run(&mut s, "text.thread", json!({"from": second.0, "to": third.0}));
    run(&mut s, "guide.add", json!({"spread": 1, "page": 0, "orientation": "vertical", "position": 100}));
    run(&mut s, "layout.spreadVisibility", json!({"spreads": [1], "hidden": true}));
    let (before, undo) = (doc(&s).clone(), steps(&s));

    // Both pages name the one spread.
    let r = run(&mut s, "layout.parents.fromSpread", json!({"pages": [2, 1]}));
    let d = doc(&s);
    assert_eq!(d.parents.len(), 2);
    let (b, src) = (&d.parents[1], &d.spreads[1]);
    assert_eq!(r, json!({"parents": [{"id": b.id.0, "prefix": "B", "label": "B-Parent"}], "mixed": false}));
    assert_eq!(b.parent.as_ref().unwrap().based_on, Some(a));
    assert!(!b.hidden, "a parent is never hidden");
    assert_eq!((b.pages.len(), b.pages[0].guides.len()), (2, 1));
    for (p, q) in b.pages.iter().zip(&src.pages) {
        assert_eq!((p.x, p.width, p.height, p.side), (q.x, q.width, q.height, q.side));
        assert_eq!((&p.margins, &p.columns, &p.guides), (&q.margins, &q.columns, &q.guides));
        assert_eq!((p.parent, p.local_margins), (None, false));
    }
    let places = |sp: &designcraft_doc::Spread| sp.items.iter().map(|it| it.bounds()).collect::<Vec<_>>();
    assert_eq!(places(b), places(src));
    let frames: Vec<ItemId> = b.items.iter().filter(|it| it.text_frame().is_some()).map(|it| it.id).collect();
    let story = |id: ItemId| d.story(d.item(id).unwrap().text_frame().unwrap().story).unwrap();
    assert_eq!(story(frames[0]).frames, frames, "threaded to each other, and no further");
    assert_eq!(story(frames[0]).text, "Story");
    assert_eq!(story(first).frames, [first, second, third]);
    assert_eq!(shown(d, SpreadRef::Parent(1), 0), [folio]);
    assert_eq!(d.spreads, before.spreads, "the document's pages stay as they are");
    d.check().unwrap();

    assert_eq!(steps(&s), undo + 1);
    run(&mut s, "edit.undo", json!({}));
    assert!(*doc(&s) == before, "one Undo takes the parent and its story away");
}

#[test]
fn save_as_parent_keeps_the_overrides_of_its_base_chain_only() {
    let mut s = session(3);
    let [logo, folio, rule] = overridden_page(&mut s);
    // Based on C, which is based on A: A's items stay overridden.
    let c = run(&mut s, "layout.parents.new", json!({"prefix": "C", "basedOn": "A"}))["id"].as_u64().unwrap();
    run(&mut s, "layout.pages.applyParent", json!({"pages": [1, 2], "parent": "C"}));
    let r = run(&mut s, "layout.parents.fromSpread", json!({"pages": [2]}));
    assert_eq!((&r["mixed"], &r["parents"][0]["label"]), (&json!(false), &json!("B-Parent")));
    let d = doc(&s);
    let b = &d.parents[2];
    assert_eq!(b.parent.as_ref().unwrap().based_on, Some(SpreadId(c)));
    assert_eq!(b.pages[1].overridden, [logo, folio]);
    assert_eq!(overrides(d, 2), [logo]);
    assert_eq!(shown(d, SpreadRef::Parent(2), 1), [rule]);

    // The first page has [None]: the copies are ordinary items.
    run(&mut s, "layout.pages.applyParent", json!({"pages": [1], "parent": null}));
    let r = run(&mut s, "layout.parents.fromSpread", json!({"pages": "3"}));
    assert_eq!(r["mixed"], true);
    let d = doc(&s);
    let e = &d.parents[3];
    assert_eq!(e.parent.as_ref().unwrap().based_on, None);
    assert_eq!(e.items.len(), d.spreads[1].items.len());
    assert!(e.pages.iter().all(|p| p.overridden.is_empty()) && overrides(d, 3).is_empty());
    d.check().unwrap();
}

/// A page rule taken from the parent page is resolved: on a parent page, "controlled by parent" means Off.
#[test]
fn save_as_parent_keeps_the_page_rule_in_effect() {
    use designcraft_doc::LiquidRule::{ControlledByParent, Off, ReCenter, Scale};
    // What the spread's pages say, what their parent pages say, and what the new parent's pages get.
    for (own, of_parent, then) in [
        ([ControlledByParent; 2], [Scale, ReCenter], [Scale, ReCenter]),
        ([ReCenter, ControlledByParent], [Scale, Off], [ReCenter, Off]),
        ([Off, ControlledByParent], [Scale, ControlledByParent], [Off, Off]),
    ] {
        let mut s = session(3);
        let d = Arc::make_mut(&mut s.doc_mut().unwrap().doc);
        for (sp, rules) in [(&mut d.parents[0], of_parent), (&mut d.spreads[1], own)] {
            for (page, rule) in Arc::make_mut(sp).pages.iter_mut().zip(rules) {
                page.liquid = rule;
            }
        }
        run(&mut s, "layout.parents.fromSpread", json!({"pages": [1]}));
        assert_eq!(doc(&s).parents[1].pages.iter().map(|page| page.liquid).collect::<Vec<_>>(), then, "{own:?} on {of_parent:?}");
    }
}

/// The new parent's pages are where the spread's are, and stay there when it is laid out again.
#[test]
fn save_as_parent_keeps_the_page_order_of_either_binding() {
    for binding in ["leftToRight", "rightToLeft"] {
        let mut s = Session::new();
        run(&mut s, "file.new", json!({"pages": 7, "facingPages": true, "width": 612, "height": 792, "binding": binding}));
        // 1, an island of 2-3-4, 5 alone, and 6-7.
        run(&mut s, "layout.spreadShuffle", json!({"spread": 1, "allow": false}));
        run(&mut s, "layout.pages.toSpread", json!({"pages": [4], "spread": 1}));
        let places: Vec<Vec<i32>> = doc(&s).spreads.iter().map(|sp| sp.pages.iter().map(|p| p.x as i32).collect()).collect();
        assert!(places.iter().any(|sp| sp.len() == 1) && places.iter().any(|sp| sp.len() == 2) && places.iter().any(|sp| sp.len() == 3));
        for (si, pages) in places.iter().enumerate() {
            for x in pages {
                rect(&mut s, &json!(si), [x + 50, 50, x + 100, 100]);
            }
        }
        let made = run(&mut s, "layout.parents.fromSpread", json!({"pages": "all"}));
        assert_eq!(made["parents"].as_array().unwrap().len(), places.len());
        let d = doc(&s);
        for (src, copy) in d.spreads.iter().zip(&d.parents[1..]) {
            let pages = |sp: &designcraft_doc::Spread| sp.pages.iter().map(|p| (p.x, p.side)).collect::<Vec<_>>();
            assert_eq!(pages(copy), pages(src), "{binding}");
            assert_eq!(copy.allow_shuffle, src.allow_shuffle);
            for (it, x) in copy.items.iter().zip(&src.pages) {
                assert_eq!(it.bounds().x0, x.x + 50.0, "{binding}");
            }
            let mut again = (**copy).clone();
            again.relayout();
            assert_eq!(pages(&again), pages(copy), "{binding}");
        }
        d.check().unwrap();
    }
}

#[test]
fn a_page_that_does_not_exist_is_refused() {
    let mut s = session(4);
    // The pages count from 0, so 4 is past the last one (#2446).
    refused(&mut s, "layout.pages.applyParent", json!({"pages": [4], "parent": null}), "no page 4");
    refused(&mut s, "layout.pages.delete", json!({"pages": [0, 4]}), "no page 4");
    refused(&mut s, "layout.pages.parentItems", json!({"pages": [0, 4], "show": false}), "no page 4");
    const FROM: &str = "layout.parents.fromSpread";
    for params in [json!({"pages": [0, 4]}), json!({"pages": [u64::MAX]}), json!({"pages": []}), json!({"pages": null}), json!({})] {
        refused(&mut s, FROM, params, "no such page");
    }
    for pages in [json!("5"), json!("0"), json!(""), json!([-1]), json!([1.5]), json!(["1"]), json!(1)] {
        refused(&mut s, FROM, json!({"pages": pages}), FROM);
    }
    // A spread longer than a parent can be, as a file can bring.
    let d = Arc::make_mut(&mut s.doc_mut().unwrap().doc);
    let page = d.spreads[0].pages[0].clone();
    Arc::make_mut(&mut d.spreads[0]).pages.resize(11, page);
    refused(&mut s, FROM, json!({"pages": [0]}), "at most 10 pages");
}

#[test]
fn several_parents_are_duplicated_in_one_step() {
    let mut s = session(1);
    let a = doc(&s).parents[0].id;
    let folio = text(&mut s, &parent(0), [40, 740, 200, 770], "Folio");
    run(&mut s, "layout.parents.new", json!({"prefix": "B", "basedOn": "A"}));
    for (params, why) in [
        (json!({"parents": []}), "names no parent"),
        (json!({"parents": "A"}), "list"),
        (json!({"parents": ["A", "Q"]}), "no parent named `Q`"),
        (json!({"parents": ["A", null]}), "names a parent"),
        (json!({"parent": "A", "parents": ["B"]}), "not both"),
        (json!({}), "names the parent"),
    ] {
        refused(&mut s, "layout.parents.duplicate", params, why);
    }
    let (before, undo) = (doc(&s).clone(), steps(&s));
    let r = run(&mut s, "layout.parents.duplicate", json!({"parents": ["B", a.0, "B-Parent"]}));
    let d = doc(&s);
    let (c, last) = (&d.parents[2], &d.parents[3]);
    assert_eq!(d.parents.len(), 4);
    assert_eq!(
        r,
        json!({"id": last.id.0, "prefix": "D", "parents": [{"id": c.id.0, "prefix": "C"}, {"id": last.id.0, "prefix": "D"}]})
    );
    // B's copy is based on A, not on the copy of A made with it.
    assert_eq!((c.parent.as_ref().unwrap().based_on, last.parent.as_ref().unwrap().based_on), (Some(a), None));
    let story = |id: ItemId| d.item(id).unwrap().text_frame().unwrap().story;
    assert!(c.items.is_empty());
    assert_ne!(story(last.items[0].id), story(folio), "the copy has its own story");
    d.check().unwrap();
    assert_eq!(steps(&s), undo + 1);
    run(&mut s, "edit.undo", json!({}));
    assert!(*doc(&s) == before);
}

#[test]
fn unused_parents_are_found_and_deleted_together() {
    const DELETE: &str = "layout.parents.delete";
    let mut s = session(3);
    let a = doc(&s).parents[0].id.0;
    // Page 2 uses D, which is based on C. Nothing uses B and E.
    let [b, c, d, e] = [("B", None), ("C", None), ("D", Some("C")), ("E", None)]
        .map(|(prefix, base)| run(&mut s, "layout.parents.new", json!({"prefix": prefix, "basedOn": base}))["id"].as_u64().unwrap());
    run(&mut s, "layout.pages.applyParent", json!({"pages": [1], "parent": "D"}));
    let (before, undo) = (doc(&s).clone(), steps(&s));
    assert_eq!(run(&mut s, "layout.parents.selectUnused", json!({})), json!({"ids": [b, e]}));
    assert!(*doc(&s) == before);
    assert_eq!(steps(&s), undo, "finding them is not an edit");

    for (params, why) in [
        (json!({"ids": [a, 9999]}), "no parent 9999"),
        (json!({"id": 9999}), "no parent 9999"),
        (json!({"ids": []}), "names no parent"),
        (json!({"ids": [a, "B"]}), "whole number"),
        (json!({"ids": a}), "list"),
        (json!({"id": a, "ids": [b]}), "not both"),
        (json!({}), "give `id` or `ids`"),
    ] {
        refused(&mut s, DELETE, params, why);
    }

    assert_eq!(run(&mut s, DELETE, json!({"ids": [e, b, e]})), json!({"deleted": 2, "unapplied": 0}));
    assert_eq!(doc(&s).parents.iter().map(|sp| sp.id.0).collect::<Vec<_>>(), [a, c, d]);
    assert_eq!(doc(&s).spreads, before.spreads);
    assert_eq!(run(&mut s, "layout.parents.selectUnused", json!({})), json!({"ids": []}));
    assert_eq!(steps(&s), undo + 1);
    run(&mut s, "edit.undo", json!({}));
    assert!(*doc(&s) == before);
    assert_eq!(run(&mut s, DELETE, json!({"id": d})), json!({"deleted": 1, "unapplied": 1}));
    assert_eq!(doc(&s).page(1).unwrap().parent, None);
}

#[test]
fn parent_items_are_hidden_on_whole_spreads() {
    const ID: &str = "layout.pages.parentItems";
    let mut s = session(4);
    let a = doc(&s).parents[0].id;
    let left = rect(&mut s, &parent(0), [40, 740, 200, 770]);
    let right = rect(&mut s, &parent(0), [700, 740, 900, 770]);
    run(&mut s, "layout.overrideParentItems", json!({"page": 2}));
    let on_pages = |d: &Document| [(0, 0), (1, 0), (1, 1), (2, 0)].map(|(si, pi)| shown(d, SpreadRef::Doc(si), pi));
    assert_eq!(on_pages(doc(&s)), [vec![right], vec![left], vec![], vec![left]]);

    assert_eq!(run(&mut s, ID, json!({"pages": [1], "show": false})), json!({"changed": 1}));
    let saved = designcraft_engine::cmd::to_bytes(doc(&s)).unwrap();
    for d in [doc(&s), &designcraft_engine::cmd::from_bytes(&saved).unwrap()] {
        assert_eq!(on_pages(d), [vec![right], vec![], vec![], vec![left]]);
        assert_eq!(d.spreads[1].pages.iter().map(|p| (p.show_parent_items, p.parent)).collect::<Vec<_>>(), [(false, Some(a)); 2]);
        assert_eq!(d.spreads[1].items[0].overrides, Some(right), "the override stays");
    }

    let undo = steps(&s);
    assert_eq!(run(&mut s, ID, json!({"pages": [1, 2], "show": false})), json!({"changed": 0}));
    assert_eq!(steps(&s), undo, "no step without a change");
    assert_eq!(run(&mut s, ID, json!({"pages": "1-2", "show": false})), json!({"changed": 1}), "one of the two was hidden");
    assert_eq!(run(&mut s, ID, json!({"pages": "all", "show": true})), json!({"changed": 2}));
    assert_eq!(on_pages(doc(&s)), [vec![right], vec![left], vec![], vec![left]]);

    // On a parent: the items of the one it is based on.
    run(&mut s, "layout.parents.new", json!({"prefix": "B", "basedOn": "A"}));
    assert_eq!(shown(doc(&s), SpreadRef::Parent(1), 0), [left]);
    assert_eq!(run(&mut s, ID, json!({"parent": "B", "show": false})), json!({"changed": 1}));
    assert!((0..2).all(|pi| shown(doc(&s), SpreadRef::Parent(1), pi).is_empty()));

    // Several parents: C is hidden already, so two change, in one step.
    run(&mut s, ID, json!({"parent": "B", "show": true}));
    for prefix in ["C", "D"] {
        run(&mut s, "layout.parents.new", json!({"prefix": prefix, "basedOn": "A"}));
    }
    run(&mut s, ID, json!({"parent": "C", "show": false}));
    let hidden = |s: &Session| doc(s).parents.iter().map(|sp| sp.pages.iter().all(|p| !p.show_parent_items)).collect::<Vec<_>>();
    assert_eq!(run(&mut s, ID, json!({"parents": ["B", "C", "D-Parent"], "show": false})), json!({"changed": 2}));
    assert_eq!(hidden(&s), [false, true, true, true]);
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(hidden(&s), [false, false, true, false]);

    // With no parent items behind any of them there is nothing to hide.
    run(&mut s, "layout.pages.applyParent", json!({"pages": [0], "parent": null}));
    for (params, why) in [
        (json!({"pages": [0], "show": false}), "none of these pages has a parent"),
        (json!({"parent": "A", "show": false}), "none of these parents is based on another one"),
        (json!({"pages": [0], "parent": "B", "show": true}), "not both"),
        (json!({"pages": [0], "parents": ["B"], "show": true}), "not both"),
        (json!({"parent": "B", "parents": ["C"], "show": true}), "not both"),
        (json!({"parents": ["C", 9999], "show": true}), "no parent with id 9999"),
        (json!({"parents": [], "show": true}), "names no parent"),
        (json!({"show": true}), "give `pages` or `parent`"),
        (json!({"pages": [], "show": true}), "names no page"),
        (json!({"parent": "[None]", "show": true}), "names a parent"),
        (json!({"parent": "B"}), "`show` must be"),
        (json!({"parent": "B", "show": "yes"}), "`show` must be"),
    ] {
        refused(&mut s, ID, params, why);
    }
}

/// IDML has one Show Parent Items value for a spread, for parents too, and lists what a page of a
/// parent overrides of its base.
#[test]
fn hidden_parent_items_and_a_saved_parent_survive_an_idml_round_trip() {
    /// A page: its parent's label, whether it shows parent items and how many it shows.
    type Page = (String, bool, usize);
    /// Each spread's own label and its base's, both empty for a document spread, and its pages.
    fn picture(d: &Document) -> Vec<(String, String, Vec<Page>)> {
        let label = |id: Option<SpreadId>| {
            let info = id.and_then(|id| d.parent_index(id)).and_then(|i| d.parents[i].parent.as_ref());
            info.map_or_else(String::new, ParentInfo::label)
        };
        let spreads = (0..d.parents.len()).map(SpreadRef::Parent).chain((0..d.spreads.len()).map(SpreadRef::Doc));
        spreads
            .map(|r| {
                let sp = d.spread(r).unwrap();
                let own = sp.parent.as_ref().map_or_else(String::new, ParentInfo::label);
                let base = label(sp.parent.as_ref().and_then(|info| info.based_on));
                let pages = sp.pages.iter().enumerate().map(|(i, pg)| (label(pg.parent), pg.show_parent_items, shown(d, r, i).len()));
                (own, base, pages.collect())
            })
            .collect()
    }
    let mut s = session(3);
    overridden_page(&mut s);
    run(&mut s, "layout.parents.fromSpread", json!({"pages": [2]}));
    run(&mut s, "layout.parents.new", json!({"prefix": "C", "basedOn": "A"}));
    run(&mut s, "layout.pages.parentItems", json!({"parent": "C", "show": false}));
    run(&mut s, "layout.pages.parentItems", json!({"pages": [1], "show": false}));
    let before = picture(doc(&s));
    let page = |parent: &str, show: bool, items: usize| (parent.to_owned(), show, items);
    let spread = |own: &str, base: &str, pages: Vec<Page>| (own.to_owned(), base.to_owned(), pages);
    assert_eq!(
        before,
        [
            spread("A-Parent", "", vec![page("", true, 0), page("", true, 0)]),
            // The logo is overridden and the folio's override deleted: only the rule shows.
            spread("B-Parent", "A-Parent", vec![page("", true, 0), page("", true, 1)]),
            spread("C-Parent", "A-Parent", vec![page("", false, 0), page("", false, 0)]),
            spread("", "", vec![page("A-Parent", true, 3)]),
            spread("", "", vec![page("A-Parent", false, 0), page("A-Parent", false, 0)]),
        ]
    );
    let read = designcraft_idml::import_idml(&designcraft_idml::export_idml(doc(&s))).unwrap();
    assert_eq!(picture(&read), before);
}

/// A small repeatable random source: the same seed gives the same case.
struct Random(u64);

impl Random {
    fn below(&mut self, n: usize) -> usize {
        self.0 = self.0.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        ((self.0 >> 33) % n as u64) as usize
    }

    fn one_in(&mut self, n: usize) -> bool {
        self.below(n) == 0
    }
}

/// Parents by position. A link to position `base.len()` names a parent the document doesn't have.
#[derive(Debug)]
struct Links {
    base: Vec<Option<usize>>,
    /// The parent applied to the parent's own page, as a file can have it.
    inner: Vec<Option<usize>>,
    /// The parent of each document page.
    pages: Vec<Option<usize>>,
}

impl Links {
    fn random(r: &mut Random, kind: usize) -> Links {
        // Longer than the 64 parents a drawn chain is cut at.
        let n = if kind == 0 { 70 + r.below(16) } else { 1 + r.below(12) };
        let base = (0..n)
            .map(|i| match kind {
                // One long chain, one ring, any links at all (rings with tails among them), and
                // trees with links to a missing parent.
                0 => (i + 1 < n).then_some(i + 1),
                1 => Some((i + 1) % n),
                2 => (!r.one_in(3)).then(|| r.below(n)),
                _ if r.one_in(6) => Some(n),
                _ => (i > 0 && !r.one_in(4)).then(|| r.below(i)),
            })
            .collect();
        let inner = (0..n).map(|_| r.one_in(12).then(|| r.below(n + 1))).collect();
        // Few pages, and often one parent for all of them, so that many parents are used only
        // through another one; for the long chain, one near its start.
        let all = if kind == 0 { Some(r.below(4)) } else { r.one_in(2).then(|| r.below(n)) };
        let pages = (0..1 + r.below(5)).map(|_| if r.one_in(3) { None } else { all.or_else(|| Some(r.below(n))) }).collect();
        Links { base, inner, pages }
    }

    /// A session with these parents and pages, and the parents' ids.
    fn session(&self) -> (Session, Vec<SpreadId>) {
        let n = self.base.len();
        let mut s = Session::new();
        run(&mut s, "file.new", json!({"pages": self.pages.len(), "facingPages": false}));
        let d = Arc::make_mut(&mut s.doc_mut().unwrap().doc);
        while d.parents.len() < n {
            let prefix = d.next_parent_prefix();
            d.add_parent(&prefix, "Parent", 1, 12.0, designcraft_doc::Margins::uniform(36.0));
        }
        let ids: Vec<SpreadId> = d.parents.iter().map(|sp| sp.id).collect();
        let id = |link: Option<usize>| link.map(|i| ids.get(i).copied().unwrap_or(MISSING));
        for (i, sp) in d.parents.iter_mut().enumerate() {
            let sp = Arc::make_mut(sp);
            sp.parent.as_mut().unwrap().based_on = id(self.base[i]);
            sp.pages[0].parent = id(self.inner[i]);
        }
        for (abs, link) in self.pages.iter().enumerate() {
            let (si, pi) = d.page_loc(abs).unwrap();
            Arc::make_mut(&mut d.spreads[si]).pages[pi].parent = id(*link);
        }
        (s, ids)
    }

    /// Whether each parent is needed: applied to a page, or named by a needed parent. Worked out
    /// by going over all the links until nothing more is needed.
    fn needed(&self) -> Vec<bool> {
        let n = self.base.len();
        let mut needed: Vec<bool> = (0..n).map(|i| self.pages.contains(&Some(i))).collect();
        loop {
            let named: Vec<usize> =
                (0..n).filter(|i| needed[*i]).flat_map(|i| [self.base[i], self.inner[i]]).flatten().filter(|i| *i < n && !needed[*i]).collect();
            if named.is_empty() {
                return needed;
            }
            for i in named {
                needed[i] = true;
            }
        }
    }
}

const MISSING: SpreadId = SpreadId(9_000_000);

/// Against the links alone: which parents no page needs, and what is left after some are deleted.
#[test]
fn generated_parents_are_found_unused_and_deleted_as_their_links_say() {
    for case in 0..160_u64 {
        let mut r = Random(case.wrapping_mul(0x9E37_79B9_7F4A_7C15));
        let links = Links::random(&mut r, case as usize % 4);
        let (mut s, ids) = links.session();
        let before = doc(&s).clone();

        let unused: Vec<usize> = links.needed().iter().enumerate().filter(|(_, needed)| !**needed).map(|(i, _)| i).collect();
        let found = run(&mut s, "layout.parents.selectUnused", json!({}));
        assert_eq!(found, json!({"ids": unused.iter().map(|i| ids[*i].0).collect::<Vec<_>>()}), "case {case}: {links:?}");

        // The unused ones, or any.
        let any_set = r.one_in(2);
        let gone: Vec<usize> = if any_set { (0..ids.len()).filter(|_| r.one_in(3)).collect() } else { unused };
        if gone.is_empty() {
            continue;
        }
        // In no particular order, and one of them twice.
        let mut asked: Vec<u64> = gone.iter().map(|i| ids[*i].0).collect();
        let (by, twice) = (r.below(asked.len()), asked[r.below(asked.len())]);
        asked.rotate_left(by);
        asked.push(twice);
        let undo = steps(&s);
        let result = run(&mut s, "layout.parents.delete", json!({"ids": asked}));

        let left = |link: Option<usize>| link.filter(|i| !gone.contains(i)).map(|i| ids.get(i).copied().unwrap_or(MISSING));
        let unapplied = links.pages.iter().flatten().filter(|i| gone.contains(i)).count();
        assert_eq!(result, json!({"deleted": gone.len(), "unapplied": unapplied}), "case {case}: {links:?}, without {gone:?}");
        assert!(any_set || unapplied == 0, "case {case}: an unused parent was on a page");
        let d = doc(&s);
        let parents: Vec<_> = d.parents.iter().map(|sp| (sp.id, sp.parent.as_ref().unwrap().based_on, sp.pages[0].parent)).collect();
        let expected: Vec<_> =
            (0..ids.len()).filter(|i| !gone.contains(i)).map(|i| (ids[i], left(links.base[i]), left(links.inner[i]))).collect();
        assert_eq!(parents, expected, "case {case}: {links:?}, without {gone:?}");
        let pages: Vec<_> = d.pages().map(|(_, _, pg)| pg.parent).collect();
        assert_eq!(pages, links.pages.iter().map(|link| left(*link)).collect::<Vec<_>>(), "case {case}: {links:?}, without {gone:?}");

        assert_eq!(steps(&s), undo + 1);
        run(&mut s, "edit.undo", json!({}));
        assert!(*doc(&s) == before, "case {case}: undo");
    }
}

/// A target without parent items is left alone beside one that has them, and is not counted.
#[test]
fn hiding_parent_items_leaves_targets_without_any_alone() {
    let mut s = session(1);
    run(&mut s, "layout.parents.new", json!({"prefix": "B", "basedOn": "A"}));
    let r = run(&mut s, "layout.pages.parentItems", json!({"parents": ["A", "B"], "show": false}));
    let shows: Vec<bool> = doc(&s).parents.iter().map(|sp| sp.pages.iter().all(|p| p.show_parent_items)).collect();
    assert_eq!((r, shows), (json!({"changed": 1}), vec![true, false]));
}
