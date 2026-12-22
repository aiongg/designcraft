//! Local overrides of parent items through the commands: which items may be overridden, threads, what a copy goes on
//! taking from its parent item, and how an override ends.
use std::sync::Arc;

use designcraft_doc::{Document, FollowGroup, Item, ItemId, SpreadRef};
use designcraft_engine::Session;
use serde_json::{Value, json};

const ALLOW: &str = "layout.parents.allowItemOverrides";
const OVERRIDE: &str = "layout.overrideParentItems";
const REMOVE: &str = "layout.removeOverrides";
const DETACH: &str = "layout.detachAll";

/// Letter pages with one parent, A.
fn session(pages: usize, facing: bool) -> Session {
    let mut s = Session::new();
    s.execute("file.new", &json!({"pages": pages, "facingPages": facing, "width": 612, "height": 792})).unwrap();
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

fn on_parent() -> Value {
    json!({"kind": "parent", "index": 0})
}

fn rect(s: &mut Session, spread: &Value, rect: [i32; 4]) -> ItemId {
    let r = run(s, "frame.create", json!({"spread": spread, "rect": rect, "content": "unassigned"}));
    ItemId(r["id"].as_u64().unwrap())
}

fn text(s: &mut Session, spread: &Value, rect: [i32; 4], text: &str) -> ItemId {
    let r = run(s, "frame.create", json!({"spread": spread, "rect": rect, "content": "text", "text": text, "caret": false}));
    ItemId(r["id"].as_u64().unwrap())
}

fn ids(r: &Value) -> Vec<ItemId> {
    r["ids"].as_array().unwrap().iter().map(|v| ItemId(v.as_u64().unwrap())).collect()
}

fn item(s: &Session, id: ItemId) -> &Item {
    doc(s).item(id).unwrap()
}

/// The groups `copy` follows, as document.inspect lists them.
fn follows(s: &Session, copy: ItemId) -> Vec<&'static str> {
    item(s, copy).follows.as_ref().map(|f| f.groups().iter().map(|g| g.name()).collect()).unwrap_or_default()
}

fn all_but(left: &[&str]) -> Vec<&'static str> {
    FollowGroup::ALL.iter().map(|g| g.name()).filter(|g| !left.contains(g)).collect()
}

/// The parent items drawn behind page `page`.
fn shown(s: &Session, page: usize) -> Vec<ItemId> {
    let (si, pi) = doc(s).page_loc(page).unwrap();
    doc(s).shown_parent_items(SpreadRef::Doc(si), pi).iter().map(|s| s.item.id).collect()
}

fn text_of(s: &Session, frame: ItemId) -> &str {
    &doc(s).story(item(s, frame).text_frame().unwrap().story).unwrap().text
}

#[test]
fn an_item_that_refuses_overrides_stays_a_parent_item() {
    let mut s = session(2, false);
    let items = [[36, 36, 100, 60], [36, 100, 100, 160], [36, 200, 100, 260]].map(|r| rect(&mut s, &on_parent(), r));
    let own = rect(&mut s, &json!(0), [300, 300, 400, 400]);
    assert_eq!(run(&mut s, ALLOW, json!({"ids": [items[1].0], "allow": false})), json!({"changed": 1}));
    let undo = steps(&s);
    assert_eq!(run(&mut s, ALLOW, json!({"ids": [items[1].0], "allow": false})), json!({"changed": 0}));
    assert_eq!(steps(&s), undo, "nothing to undo");
    for (id, params, why) in [
        (OVERRIDE, json!({"page": 0, "ids": [items[1].0]}), "doesn't allow overrides"),
        (OVERRIDE, json!({"page": 0, "ids": [items[0].0, items[1].0]}), "doesn't allow overrides"),
        (OVERRIDE, json!({"page": 0, "ids": "all"}), "`ids`"),
        (OVERRIDE, json!({"pages": []}), "`pages`"),
        (OVERRIDE, json!({"pages": [0, 2]}), "no page 2"),
        (OVERRIDE, json!({"page": 0, "pages": [1]}), "not both"),
        (ALLOW, json!({"ids": [items[0].0, own.0], "allow": false}), "is not a parent item"),
        (ALLOW, json!({"ids": [items[0].0]}), "`allow`"),
        (REMOVE, json!({"ids": [own.0]}), "doesn't override"),
        (DETACH, json!({"ids": [items[0].0]}), "doesn't override"),
    ] {
        refused(&mut s, id, params, why);
    }
    let r = run(&mut s, OVERRIDE, json!({"page": 0}));
    assert_eq!((ids(&r).len(), &r["skipped"]), (2, &json!(1)));
    assert_eq!(shown(&s, 0), [items[1]]);

    // An override made while it was allowed stays one.
    run(&mut s, ALLOW, json!({"ids": [items[1].0], "allow": true}));
    let copy = ids(&run(&mut s, OVERRIDE, json!({"page": 0, "ids": [items[1].0]})))[0];
    run(&mut s, ALLOW, json!({"ids": [items[1].0], "allow": false}));
    assert_eq!(item(&s, copy).overrides, Some(items[1]));
    let read = designcraft_idml::import_idml(&designcraft_idml::export_idml(doc(&s))).unwrap();
    let flags = |d: &Document| d.parents[0].items.iter().map(|it| it.allow_override).collect::<Vec<_>>();
    assert_eq!(flags(&read), [true, false, true]);
}

#[test]
fn an_override_takes_from_its_parent_item_what_the_page_has_not_changed() {
    let mut s = session(2, false);
    let bar = rect(&mut s, &on_parent(), [100, 100, 200, 160]);
    run(&mut s, "object.fill", json!({"ids": [bar.0], "swatch": "[Paper]"}));
    run(&mut s, "object.stroke", json!({"ids": [bar.0], "weight": 2}));
    let copy = ids(&run(&mut s, OVERRIDE, json!({"page": 0})))[0];
    assert_eq!(follows(&s, copy), all_but(&[]));
    // The object style's name goes with the fill: the opacity is another group.
    run(&mut s, "object.effects", json!({"ids": [copy.0], "opacity": 0.5}));
    assert_eq!(follows(&s, copy), all_but(&[]), "found out when the parent changes");

    let before = doc(&s).clone();
    run(&mut s, "transform.move", json!({"ids": [bar.0], "dx": 40, "dy": 0}));
    let [parent, local] = [bar, copy].map(|id| item(&s, id).clone());
    assert_eq!(local.bounds(), parent.bounds());
    assert_eq!(follows(&s, copy), all_but(&["transparency"]));
    run(&mut s, "edit.undo", json!({}));
    assert!(before == *doc(&s), "one undo step takes back the parent and the copy");
    run(&mut s, "edit.redo", json!({}));

    for (id, params) in [
        ("object.fill", json!({"swatch": "[Black]"})),
        ("object.stroke", json!({"weight": 4})),
        ("object.cornerOptions", json!({"shape": "rounded", "size": 12})),
        ("object.effects", json!({"opacity": 0.2, "effects": {"feather": 6}})),
        ("object.lock", json!({})),
    ] {
        let mut params = params;
        params["ids"] = json!([bar.0]);
        run(&mut s, id, params);
    }
    let [parent, local] = [bar, copy].map(|id| item(&s, id).clone());
    assert_eq!((&local.fill, &local.stroke, &local.corners), (&parent.fill, &parent.stroke, &parent.corners));
    assert_eq!((&local.effects, local.locked), (&parent.effects, true));
    assert_eq!(local.opacity, 0.5, "the page's own");
    doc(&s).check().unwrap();

    // Reopened, it goes on where it was.
    let saved = serde_json::to_vec(doc(&s)).unwrap();
    s.doc_mut().unwrap().doc = Arc::new(serde_json::from_slice(&saved).unwrap());
    run(&mut s, "object.setFlags", json!({"ids": [bar.0], "locked": false}));
    run(&mut s, "object.fill", json!({"ids": [bar.0], "swatch": "[Registration]"}));
    assert_eq!(item(&s, copy).fill.swatch, "[Registration]");
    assert_eq!(item(&s, copy).opacity, 0.5);
}

/// A swatch's new name changes the parent item and its copies alike; to the user no copy was edited.
#[test]
fn a_change_to_the_parent_item_and_its_copies_alike_leaves_them_following() {
    let mut s = session(1, false);
    let bar = rect(&mut s, &on_parent(), [100, 100, 200, 160]);
    run(&mut s, "swatch.create", json!({"name": "Brand", "color": {"c": 60, "m": 0, "y": 20, "k": 0}}));
    run(&mut s, "object.fill", json!({"ids": [bar.0], "swatch": "Brand"}));
    let copy = ids(&run(&mut s, OVERRIDE, json!({"page": 0})))[0];
    run(&mut s, "swatch.options", json!({"name": "Brand", "to": "House"}));
    assert_eq!(item(&s, copy).fill.swatch, "House");
    run(&mut s, "object.fill", json!({"ids": [bar.0], "swatch": "[Black]"}));
    assert_eq!(item(&s, copy).fill.swatch, "[Black]");
}

#[test]
fn an_overridden_text_frame_keeps_its_own_text_or_takes_the_new_one() {
    let mut s = session(2, false);
    let folio = text(&mut s, &on_parent(), [100, 100, 300, 160], "Chapter");
    let [own, same] = [0, 1].map(|page| ids(&run(&mut s, OVERRIDE, json!({"page": page})))[0]);
    let story = |s: &Session, id: ItemId| item(s, id).text_frame().unwrap().story;
    let (own_story, parent_story) = (story(&s, own), story(&s, folio));
    run(&mut s, "text.select", json!({"story": own_story.0, "anchor": 7, "focus": 7}));
    run(&mut s, "text.insert", json!({"text": " one"}));
    assert_eq!(text_of(&s, folio), "Chapter");

    run(&mut s, "object.textFrameOptions", json!({"ids": [folio.0], "columns": 2}));
    run(&mut s, "story.setText", json!({"story": parent_story.0, "text": "Part"}));
    assert_eq!((text_of(&s, own), text_of(&s, same)), ("Chapter one", "Part"));
    for copy in [own, same] {
        assert_eq!(item(&s, copy).text_frame().unwrap().options.columns, 2);
    }
    assert_eq!(follows(&s, own), all_but(&["content"]));
    assert_ne!(story(&s, same), parent_story, "a story of its own");
    doc(&s).check().unwrap();

    // Linked into another story, a copy keeps the text it shows and follows in the rest.
    let other = text(&mut s, &json!(1), [100, 400, 300, 500], "Other");
    run(&mut s, "text.thread", json!({"from": other.0, "to": same.0}));
    let threaded = text_of(&s, same).to_owned();
    run(&mut s, "story.setText", json!({"story": parent_story.0, "text": "Volume"}));
    run(&mut s, "transform.move", json!({"ids": [folio.0], "dx": 0, "dy": 30}));
    assert_eq!(text_of(&s, same), threaded);
    assert_eq!(follows(&s, same), all_but(&["content"]));
    assert_eq!(item(&s, same).bounds(), item(&s, folio).bounds());
}

/// A with two columns on each page: four frames of one story, in reading order. The third is made before the second.
fn columns(s: &mut Session) -> [ItemId; 4] {
    let [a, c, b, d] = [[36, 72, 280, 300], [648, 72, 892, 300], [320, 72, 576, 300], [932, 72, 1180, 300]].map(|r| text(s, &on_parent(), r, ""));
    for (from, to) in [(a, b), (b, c), (c, d)] {
        run(s, "text.thread", json!({"from": from.0, "to": to.0}));
    }
    [a, b, c, d]
}

#[test]
fn overriding_one_frame_of_a_thread_brings_the_visible_ones_of_the_spread() {
    let mut s = session(5, true);
    let frames = columns(&mut s);
    let r = run(&mut s, OVERRIDE, json!({"page": 1, "ids": [frames[1].0]}));
    let copies = ids(&r);
    let of: Vec<_> = copies.iter().map(|id| item(&s, *id).overrides).collect();
    assert_eq!(of, frames.map(Some), "in thread order");
    assert_eq!(s.doc().unwrap().selection.items, [copies[1]], "the frame asked for is selected");
    let story = item(&s, copies[0]).text_frame().unwrap().story;
    assert_eq!(doc(&s).story(story).unwrap().frames, copies);
    assert_eq!(copies.iter().map(|id| doc(&s).page_of_item(*id)).collect::<Vec<_>>(), [Some(1), Some(1), Some(2), Some(2)]);
    assert_eq!((shown(&s, 1).len(), shown(&s, 2).len(), shown(&s, 3).len(), shown(&s, 4).len()), (0, 0, 2, 2));
    doc(&s).check().unwrap();

    // The parent's text reaches the thread once, and removing one frame leaves the others threaded.
    let parent_story = item(&s, frames[0]).text_frame().unwrap().story;
    run(&mut s, "story.setText", json!({"story": parent_story.0, "text": "New"}));
    assert_eq!(text_of(&s, copies[3]), "New");
    assert!(copies.iter().all(|id| follows(&s, *id) == all_but(&[])), "{:?}", copies.iter().map(|id| follows(&s, *id)).collect::<Vec<_>>());
    run(&mut s, REMOVE, json!({"ids": [copies[1].0]}));
    assert_eq!(doc(&s).story(story).unwrap().frames, [copies[0], copies[2], copies[3]]);
    assert_eq!(shown(&s, 1), [frames[1]]);
}

#[test]
fn overriding_all_leaves_hidden_frames_and_those_that_refuse() {
    let mut s = session(5, true);
    let frames = columns(&mut s);
    let hidden = text(&mut s, &on_parent(), [36, 400, 280, 500], "");
    run(&mut s, "text.thread", json!({"from": frames[3].0, "to": hidden.0}));
    run(&mut s, "object.hide", json!({"ids": [hidden.0]}));
    let locked_out = text(&mut s, &on_parent(), [36, 600, 280, 700], "Folio");
    run(&mut s, ALLOW, json!({"ids": [locked_out.0], "allow": false}));
    let r = run(&mut s, OVERRIDE, json!({"page": 1}));
    assert_eq!((ids(&r).len(), &r["skipped"]), (4, &json!(1)));
    assert_eq!(shown(&s, 1), [hidden, locked_out]);
    let story = item(&s, ids(&r)[0]).text_frame().unwrap().story;
    assert_eq!(doc(&s).story(story).unwrap().frames, ids(&r));

    // A single-page parent shows its thread on each page for itself.
    let mut s = session(3, false);
    let [a, b] = [[36, 72, 280, 300], [320, 72, 576, 300]].map(|r| text(&mut s, &on_parent(), r, ""));
    run(&mut s, "text.thread", json!({"from": a.0, "to": b.0}));
    run(&mut s, "layout.pages.toSpread", json!({"page": 2, "spread": 0}));
    assert_eq!(doc(&s).spreads[0].pages.len(), 2);
    let copies = ids(&run(&mut s, OVERRIDE, json!({"pages": [0]})));
    let stories: Vec<_> = copies.iter().map(|id| item(&s, *id).text_frame().unwrap().story).collect();
    assert_eq!(copies.len(), 4);
    assert!(stories[0] == stories[1] && stories[2] == stories[3] && stories[0] != stories[2], "{stories:?}");
    doc(&s).check().unwrap();
}

#[test]
fn overrides_end_one_by_one_and_on_whole_spreads() {
    let mut s = session(3, true);
    let left = [[36, 36, 100, 60], [36, 100, 100, 160], [36, 200, 100, 260]].map(|r| rect(&mut s, &on_parent(), r));
    let right = [[700, 36, 800, 60], [700, 100, 800, 160]].map(|r| rect(&mut s, &on_parent(), r));
    let copies = ids(&run(&mut s, OVERRIDE, json!({"pages": [2]})));
    assert_eq!(copies.len(), 5, "both pages of the spread");
    assert_eq!(run(&mut s, REMOVE, json!({"ids": [copies[0].0]})), json!({"removed": 1}));
    assert_eq!(shown(&s, 1), [left[0]]);

    assert_eq!(run(&mut s, DETACH, json!({"ids": [copies[1].0]})), json!({"detached": 1}));
    assert_eq!(shown(&s, 1), [left[0], left[1]], "it shows again under the copy");
    let place = item(&s, copies[1]).bounds();
    run(&mut s, "transform.move", json!({"ids": [left[1].0, right[0].0], "dx": 0, "dy": 20}));
    assert_eq!(item(&s, copies[1]).bounds(), place);
    assert_eq!(item(&s, copies[3]).bounds(), item(&s, right[0]).bounds());

    // A deleted override comes back as the parent item too.
    run(&mut s, "edit.clear", json!({"ids": [copies[2].0]}));
    assert_eq!(run(&mut s, REMOVE, json!({"pages": [1]})), json!({"removed": 3}));
    assert_eq!((shown(&s, 1), shown(&s, 2)), (left.to_vec(), right.to_vec()));
    let undo = steps(&s);
    assert_eq!(run(&mut s, REMOVE, json!({"pages": [1]})), json!({"removed": 0}));
    assert_eq!(run(&mut s, DETACH, json!({"page": 1})), json!({"detached": 0}));
    assert_eq!(steps(&s), undo);
    doc(&s).check().unwrap();
}

#[test]
fn deleting_the_parent_item_or_applying_another_parent_ends_the_following() {
    let mut s = session(2, false);
    let bar = rect(&mut s, &on_parent(), [100, 100, 200, 160]);
    let copies = [0, 1].map(|page| ids(&run(&mut s, OVERRIDE, json!({"page": page})))[0]);
    run(&mut s, "layout.parents.new", json!({"prefix": "B"}));
    run(&mut s, "layout.pages.applyParent", json!({"pages": [1], "parent": "B"}));
    assert_eq!((item(&s, copies[1]).overrides, follows(&s, copies[1]).len()), (Some(bar), 0));
    let place = item(&s, copies[1]).bounds();
    run(&mut s, "transform.move", json!({"ids": [bar.0], "dx": 10, "dy": 0}));
    assert_eq!((item(&s, copies[1]).bounds(), item(&s, copies[0]).bounds()), (place, item(&s, bar).bounds()));

    let before = doc(&s).clone();
    run(&mut s, "edit.clear", json!({"ids": [bar.0]}));
    let gone = item(&s, copies[0]);
    assert!(gone.overrides.is_none() && gone.follows.is_none());
    assert!(doc(&s).page(0).unwrap().overridden.is_empty());
    run(&mut s, "edit.undo", json!({}));
    assert!(before == *doc(&s));
}

/// A parent item moved to the other side of a facing parent takes its override to the other page, which hides it from then
/// on. Not an override that has a place of its own.
#[test]
fn a_parent_item_that_changes_sides_takes_its_override_along() {
    for by in [612, 640] {
        let mut s = session(5, true);
        let bar = rect(&mut s, &on_parent(), [100, 100, 200, 160]);
        let copies = [1, 3].map(|page| ids(&run(&mut s, OVERRIDE, json!({"page": page})))[0]);
        run(&mut s, "transform.move", json!({"ids": [copies[1].0], "dx": 0, "dy": 50}));
        run(&mut s, "transform.move", json!({"ids": [bar.0], "dx": by, "dy": 0}));
        assert_eq!(item(&s, copies[0]).bounds(), item(&s, bar).bounds(), "moved by {by}");
        assert_eq!((doc(&s).page(1).unwrap().overridden.len(), doc(&s).page(2).unwrap().overridden.as_slice()), (0, [bar].as_slice()));
        assert_eq!(item(&s, copies[1]).bounds().x0, 100.0);
        assert_eq!(follows(&s, copies[1]), all_but(&["transform"]));
        doc(&s).check().unwrap();
    }
}

/// Duplicating an override makes an ordinary object; a duplicated page keeps an override that follows.
#[test]
fn copies_of_an_override_are_ordinary_objects_except_on_a_copied_page() {
    let mut s = session(1, false);
    let folio = text(&mut s, &on_parent(), [100, 100, 300, 160], "Chapter");
    let copy = ids(&run(&mut s, OVERRIDE, json!({"page": 0})))[0];
    run(&mut s, "selection.set", json!({"ids": [copy.0]}));
    run(&mut s, "edit.duplicate", json!({}));
    let twin = s.doc().unwrap().selection.items[0];
    assert!(item(&s, twin).overrides.is_none() && item(&s, twin).follows.is_none());
    run(&mut s, "layout.pages.duplicateSpread", json!({"spread": 0}));
    let story = item(&s, folio).text_frame().unwrap().story;
    run(&mut s, "story.setText", json!({"story": story.0, "text": "Part"}));
    let on = |si: usize| doc(&s).override_copies(SpreadRef::Doc(si)).iter().map(|c| text_of(&s, c.id).to_owned()).collect::<Vec<_>>();
    assert_eq!((on(0), on(1)), (vec!["Part".to_owned()], vec!["Part".to_owned()]));
}

#[test]
fn idml_brings_back_what_an_override_has_in_common_with_its_parent_item() {
    let mut s = session(2, false);
    let bar = rect(&mut s, &on_parent(), [100, 100, 200, 160]);
    text(&mut s, &on_parent(), [100, 200, 300, 260], "Chapter");
    let changed = ids(&run(&mut s, OVERRIDE, json!({"page": 0, "ids": [bar.0]})))[0];
    run(&mut s, OVERRIDE, json!({"page": 1}));
    run(&mut s, "object.fill", json!({"ids": [changed.0], "swatch": "[Black]"}));
    let read = designcraft_idml::import_idml(&designcraft_idml::export_idml(doc(&s))).unwrap();
    let groups = |si: usize| {
        let copies = read.override_copies(SpreadRef::Doc(si));
        copies.iter().map(|c| read.item(c.id).unwrap().follows.as_ref().map(|f| f.groups().len()).unwrap_or_default()).collect::<Vec<_>>()
    };
    assert_eq!((groups(0), groups(1)), (vec![7], vec![8, 8]));
}

/// The attributes the generated edits change, one of each group they are in.
const FIELDS: [(&str, &str); 6] =
    [("fillStroke", "fill"), ("transform", "x"), ("transparency", "opacity"), ("effects", "feather"), ("textFrame", "columns"), ("content", "text")];
const SWATCHES: [&str; 4] = ["[None]", "[Black]", "[Paper]", "[Registration]"];

/// Gives `field` of `id` the value `to` (it has `from`), each a small number.
fn edit(s: &mut Session, id: ItemId, field: &str, from: i64, to: i64) {
    let ids = json!([id.0]);
    match field {
        "fill" => run(s, "object.fill", json!({"ids": ids, "swatch": SWATCHES[to as usize]})),
        "x" => run(s, "transform.move", json!({"ids": ids, "dx": (to - from) * 10, "dy": 0})),
        "opacity" => run(s, "object.effects", json!({"ids": ids, "opacity": 1.0 - to as f64 / 8.0})),
        "feather" => run(s, "object.effects", json!({"ids": ids, "effects": {"feather": to + 1}})),
        "columns" => run(s, "object.textFrameOptions", json!({"ids": ids, "columns": to + 1})),
        _ => {
            let story = item(s, id).text_frame().unwrap().story;
            run(s, "story.setText", json!({"story": story.0, "text": format!("Text {to}")}))
        }
    };
}

/// What [`edit`] sets, read from the item.
fn values(s: &Session, id: ItemId) -> [String; 6] {
    let it = item(s, id);
    [
        it.fill.swatch.clone(),
        format!("{:.3}", it.bounds().x0),
        format!("{:.3}", it.opacity),
        it.effects.feather.to_string(),
        it.text_frame().unwrap().options.columns.to_string(),
        text_of(s, id).to_owned(),
    ]
}

/// The model of an override: its values, what it last took from the parent item, and whether it follows in each field.
#[derive(Clone, Debug)]
struct Local {
    id: ItemId,
    now: [i64; 6],
    took: [i64; 6],
    follows: [bool; 6],
}

struct Random(u64);

impl Random {
    fn below(&mut self, n: usize) -> usize {
        self.0 = self.0.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        ((self.0 >> 33) % n as u64) as usize
    }
}

/// Edits of a parent item and of its overrides on two facing pages of two spreads, in any order, and of the pages' parent
/// offsets, against a model that knows small numbers only: when the parent item changes, each field an override follows
/// either still has the value it last took and takes the new one, or has another and is the page's own from then on. When
/// a page's offset changes the same goes for the place alone.
#[test]
fn generated_edits_leave_each_override_with_what_it_follows() {
    let (mut took, mut kept, mut moved) = (0, 0, 0);
    for case in 0..60 {
        let mut r = Random(case + 1);
        let mut s = session(5, true);
        // On the parent's left page: pages 2 and 4 show it.
        let of = text(&mut s, &on_parent(), [100, 100, 300, 160], "Text 0");
        for (_, field) in FIELDS {
            edit(&mut s, of, field, 0, 0);
        }
        let mut parent = [0_i64; 6];
        let mut copies: [Option<Local>; 2] = [None, None];
        let mut offsets = [0_i64; 2];
        let mut log = Vec::new();
        for _ in 0..16 {
            let (page, field) = (r.below(2), r.below(6));
            let value = r.below(4) as i64;
            let name = FIELDS[field].1;
            match (r.below(10), copies[page].clone()) {
                (0, Some(copy)) => {
                    log.push(format!("remove on {page}"));
                    run(&mut s, REMOVE, json!({"ids": [copy.id.0]}));
                    copies[page] = None;
                }
                (1, _) => {
                    log.push("save and open".to_owned());
                    let saved = serde_json::to_vec(doc(&s)).unwrap();
                    s.doc_mut().unwrap().doc = Arc::new(serde_json::from_slice(&saved).unwrap());
                }
                (2..=5, Some(copy)) => {
                    log.push(format!("{name} {value} on {page}"));
                    edit(&mut s, copy.id, name, copy.now[field], value);
                    copies[page].as_mut().unwrap().now[field] = value;
                }
                (2..=5, None) => {
                    log.push(format!("override on {page}"));
                    let on = [1, 3][page];
                    let id = ids(&run(&mut s, OVERRIDE, json!({"page": on})))[0];
                    let mut now = parent;
                    now[1] += offsets[page];
                    copies[page] = Some(Local { id, now, took: now, follows: [true; 6] });
                }
                (6, _) if value != offsets[page] => {
                    log.push(format!("offset {value} on {page}"));
                    let before = doc(&s).clone();
                    let on = [2, 4][page];
                    run(&mut s, "layout.parentOffset", json!({"pages": [on], "x": value * 10}));
                    run(&mut s, "edit.undo", json!({}));
                    assert!(before == *doc(&s), "case {case}: one undo step\n{log:#?}");
                    run(&mut s, "edit.redo", json!({}));
                    let by = value - std::mem::replace(&mut offsets[page], value);
                    if let Some(copy) = copies[page].as_mut().filter(|copy| copy.follows[1]) {
                        copy.follows[1] = copy.now[1] == copy.took[1];
                        if copy.follows[1] {
                            (copy.now[1], copy.took[1]) = (copy.now[1] + by, copy.took[1] + by);
                            moved += 1;
                        }
                    }
                }
                _ if value != parent[field] => {
                    log.push(format!("{name} {value} on the parent"));
                    let before = doc(&s).clone();
                    edit(&mut s, of, name, parent[field], value);
                    run(&mut s, "edit.undo", json!({}));
                    assert!(before == *doc(&s), "case {case}: one undo step\n{log:#?}");
                    run(&mut s, "edit.redo", json!({}));
                    parent[field] = value;
                    for (copy, offset) in copies.iter_mut().zip(offsets).filter_map(|(copy, offset)| Some((copy.as_mut()?, offset))) {
                        for f in (0..6).filter(|f| copy.follows[*f]).collect::<Vec<_>>() {
                            copy.follows[f] = copy.now[f] == copy.took[f];
                            if copy.follows[f] {
                                let new = parent[f] + if f == 1 { offset } else { 0 };
                                (copy.now[f], copy.took[f]) = (new, new);
                                took += 1;
                            } else {
                                kept += 1;
                            }
                        }
                    }
                }
                _ => {}
            }
            for copy in copies.iter().flatten() {
                let expected: Vec<&str> = FIELDS.iter().zip(copy.follows).filter(|(_, on)| *on).map(|((group, _), _)| *group).collect();
                let mut listed = follows(&s, copy.id);
                listed.retain(|g| FIELDS.iter().any(|(group, _)| group == g));
                listed.sort_by_key(|g| FIELDS.iter().position(|(group, _)| group == g));
                assert_eq!(listed, expected, "case {case}: {copy:?}\n{log:#?}");
                let x = copy.now[1] as f64 * 10.0 + 100.0;
                let want = [
                    SWATCHES[copy.now[0] as usize].to_owned(),
                    format!("{x:.3}"),
                    format!("{:.3}", 1.0 - copy.now[2] as f64 / 8.0),
                    (copy.now[3] + 1).to_string(),
                    (copy.now[4] + 1).to_string(),
                    format!("Text {}", copy.now[5]),
                ];
                assert_eq!(values(&s, copy.id), want, "case {case}: {copy:?}\n{log:#?}");
            }
            doc(&s).check().unwrap();
        }
    }
    assert!(took > 400 && kept > 30 && moved > 15, "the cases reach all: {took} taken, {kept} kept, {moved} moved");
}
