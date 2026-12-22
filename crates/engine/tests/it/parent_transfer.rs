//! Parents that go from one document to another: Move Parent, Load Parent Pages and the rule that finds a copy again.

use std::sync::Arc;

use designcraft_doc::cjk::{CompositeFont, CompositeFontEntry, MojikumiTable};
use designcraft_doc::{
    ActionEntry, AltStrokes, Article, Button, ButtonAction, ButtonEvent, CellStroke, CharAttrs, CharacterStyle, Condition, Document, ExportTag,
    ItemId, LiveCaption, NumberedList, ParaAttrs, ParagraphStyle, ParentInfo, Rule, Spread, SpreadId, Storage, StoryId, StrokeStyleDef, StrokeType,
    VisibilityTarget,
};
use designcraft_engine::Session;
use serde_json::{Value, json};

const MOVE: &str = "layout.parents.moveToDocument";
const LOAD: &str = "layout.parents.load";

fn run(s: &mut Session, id: &str, params: Value) -> Value {
    s.execute(id, &params).unwrap_or_else(|e| panic!("{id} {params}: {e}"))
}

/// Document `i` of the session.
fn doc(s: &Session, i: usize) -> &Document {
    &s.documents()[i].doc
}

/// Two open documents of single Letter pages, `X` (0, active) and `Y` (1), each with an A-Parent.
fn two() -> Session {
    let mut s = Session::new();
    for pages in [3, 2] {
        run(&mut s, "file.new", json!({"pages": pages, "facingPages": false, "width": 612, "height": 792}));
    }
    s.set_active(0);
    s
}

/// The command fails with `why`, and no document and no undo history changes.
fn refused(s: &mut Session, id: &str, params: Value, why: &str) {
    let state = |s: &Session| s.documents().iter().map(|st| (st.doc.clone(), st.history.undo.len())).collect::<Vec<_>>();
    let (before, journal) = (state(s), s.journal.len());
    let e = s.execute(id, &params).unwrap_err().to_string();
    assert!(e.contains(why), "{id} {params}: {e}");
    assert!(state(s) == before, "{id} {params} changed something");
    assert_eq!(s.journal.len(), journal, "{id} {params}");
}

fn info(sp: &Spread) -> &ParentInfo {
    sp.parent.as_ref().unwrap()
}

fn labels(d: &Document) -> Vec<String> {
    d.parents.iter().map(|sp| info(sp).label()).collect()
}

fn parent<'a>(d: &'a Document, label: &str) -> &'a Spread {
    d.parents.iter().find(|sp| info(sp).label() == label).unwrap_or_else(|| panic!("no {label} among {:?}", labels(d)))
}

/// A rectangle on parent `index` of the active document.
fn rect(s: &mut Session, index: usize, rect: [i32; 4]) -> ItemId {
    let spread = json!({"kind": "parent", "index": index});
    ItemId(run(s, "frame.create", json!({"spread": spread, "rect": rect, "content": "unassigned"}))["id"].as_u64().unwrap())
}

/// Left and top edge of each object of `sp`.
fn corners(sp: &Spread) -> Vec<(i64, i64)> {
    sp.items.iter().map(|it| it.bounds()).map(|b| (b.x0.round() as i64, b.y0.round() as i64)).collect()
}

/// A moved parent brings its objects and what they use, as a copy or taking it from here; each document undoes its own
/// step, and only the move is in the journal.
#[test]
fn a_moved_parent_brings_what_it_uses() {
    let mut s = two();
    run(&mut s, "layout.parents.new", json!({"prefix": "B", "name": "Chapter", "basedOn": "A"}));
    run(&mut s, "layout.parents.options", json!({"parent": "A", "name": "Base"}));
    rect(&mut s, 0, [36, 36, 100, 60]);
    run(&mut s, "swatch.create", json!({"name": "Teal", "color": {"c": 80, "m": 0, "y": 40, "k": 0}}));
    run(&mut s, "style.paragraph.create", json!({"name": "Head", "chars": {"fill": "Teal", "size": 20}}));
    let frame = json!({"spread": {"kind": "parent", "index": 1}, "rect": [36, 700, 300, 740], "content": "text", "text": "Chapter"});
    let frame = run(&mut s, "frame.create", frame)["id"].clone();
    run(&mut s, "style.paragraph.apply", json!({"name": "Head"}));
    s.edit(|d, _| {
        d.stroke_styles.push(StrokeStyleDef { name: "Rails".into(), kind: StrokeType::Dotted });
        let it = d.item_mut(ItemId(frame.as_u64().unwrap())).unwrap();
        it.stroke.kind = StrokeType::Style { name: "Rails".into() };
        let story = it.text_frame().unwrap().story;
        d.settings.lists.push(NumberedList { name: "Figures".into(), continue_across_stories: true });
        d.story_mut(story).unwrap().paras[0].para.list_name = Some("Figures".into());
        Ok(())
    })
    .unwrap();
    run(&mut s, "layout.pages.applyParent", json!({"pages": [0, 1], "parent": "B"}));
    let (here, there) = (doc(&s, 0).clone(), doc(&s, 1).clone());

    let start = s.journal.len();
    let r = run(&mut s, MOVE, json!({"parents": ["B-Chapter"], "document": 1}));
    assert_eq!(s.journal[start..].iter().map(|(id, _)| id.as_str()).collect::<Vec<_>>(), [MOVE]);
    assert_eq!(s.active_index(), Some(0));
    assert_eq!(*doc(&s, 0), here, "a copy leaves this document as it is");
    let d = doc(&s, 1);
    d.check().unwrap();
    // A-Base has no parent of its label there; its prefix is taken by A-Parent.
    assert_eq!(labels(d), ["A-Parent", "C-Base", "B-Chapter"]);
    assert_eq!(r["renamed"], json!([{"from": "A-Base", "to": "C-Base"}]));
    assert_eq!((&r["document"], &r["replaced"]), (&json!(1), &json!([])));
    let (base, chapter) = (parent(d, "C-Base"), parent(d, "B-Chapter"));
    assert_eq!(info(chapter).based_on, Some(base.id));
    assert_eq!((corners(base), corners(chapter)), (vec![(36, 36)], vec![(36, 700)]));
    assert_eq!(info(chapter).origin.as_ref().map(|o| o.label.as_str()), Some("B-Chapter"));
    assert!(d.styles.para("Head").is_some() && d.swatch("Teal").is_some());
    assert!(d.stroke_styles.iter().any(|x| x.name == "Rails"));
    assert!(d.settings.lists.iter().any(|x| x.name == "Figures" && x.continue_across_stories));
    assert!(d.pages().all(|(_, _, pg)| pg.parent == Some(d.parents[0].id)), "its pages keep their parent");

    // Moving it away: the pages here have no parent any more.
    s.set_active(1);
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(*doc(&s, 1), there);
    s.set_active(0);
    run(&mut s, MOVE, json!({"parents": ["B"], "document": 1, "deleteAfterMoving": true}));
    assert_eq!(labels(doc(&s, 0)), ["A-Base"], "only the parent named leaves, not its base");
    assert_eq!(doc(&s, 0).page(0).unwrap().parent, None);
    assert_eq!(labels(doc(&s, 1)).len(), 3);
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(*doc(&s, 0), here);
    assert_eq!(labels(doc(&s, 1)).len(), 3, "each document undoes its own step");
}

/// A parent moved again is found by where its copy came from, whatever its prefix there (#4500); the parent there that
/// happens to have its label is left alone.
#[test]
fn a_parent_moved_twice_meets_its_first_copy() {
    let mut s = two();
    rect(&mut s, 0, [36, 36, 100, 60]);
    s.set_active(1);
    rect(&mut s, 0, [400, 400, 500, 500]);
    let own = doc(&s, 1).parents[0].clone();
    s.set_active(0);

    refused(&mut s, MOVE, json!({"parents": ["A-Parent"], "document": 1}), "a parent named A-Parent exists; give conflicts rename or replace");
    let r = run(&mut s, MOVE, json!({"parents": ["A-Parent"], "document": 1, "conflicts": "rename"}));
    assert_eq!(r["renamed"], json!([{"from": "A-Parent", "to": "B-Parent"}]));
    let copy = r["parents"][0]["id"].clone();

    rect(&mut s, 0, [36, 200, 100, 260]);
    let listed = run(&mut s, "layout.parents.moveToDocument.list", json!({"parents": ["A"], "document": 1}));
    assert_eq!((&listed["parents"][0]["clashes"], &listed["parents"][0]["clashesWith"]), (&json!(true), &json!("B-Parent")));
    let r = run(&mut s, MOVE, json!({"parents": ["A-Parent"], "document": 1, "conflicts": "replace"}));
    assert_eq!((&r["replaced"], &r["parents"]), (&json!(["B-Parent"]), &json!([{"from": "A-Parent", "to": "B-Parent", "id": copy}])));
    let d = doc(&s, 1);
    d.check().unwrap();
    assert_eq!(labels(d), ["A-Parent", "B-Parent"]);
    assert_eq!(corners(&d.parents[1]), [(36, 36), (36, 200)]);
    assert!(d.parents[0] == own, "the other document's own A-Parent");
    refused(&mut s, MOVE, json!({"parents": ["A-Parent"], "document": 1}), "a parent named B-Parent exists");

    // Pages that move bring no second copy either.
    run(&mut s, "layout.pages.moveToDocument", json!({"pages": [0], "document": 1}));
    let d = doc(&s, 1);
    assert_eq!(labels(d), ["A-Parent", "B-Parent"]);
    assert_eq!(d.page(2).unwrap().parent, Some(d.parents[1].id));
}

#[test]
fn a_move_refuses_what_it_cannot_do() {
    let mut s = two();
    for (params, why) in [
        (json!({"parents": ["A"]}), "`document`"),
        (json!({"parents": ["A"], "document": 0}), "names this document"),
        (json!({"parents": ["A"], "document": 2}), "no open document 2"),
        (json!({"parents": [], "document": 1}), "names no parent"),
        (json!({"document": 1}), "names the parents to move"),
        (json!({"parents": ["Z-Missing"], "document": 1}), "Z-Missing"),
        (json!({"parents": ["A"], "document": 1, "conflicts": "merge"}), "rename or replace"),
        (json!({"parents": ["A"], "document": 1, "conflicts": "rename", "deleteAfterMoving": "yes"}), "deleteAfterMoving"),
    ] {
        refused(&mut s, MOVE, params, why);
    }
    // Several clashes are all named.
    run(&mut s, "layout.parents.new", json!({"prefix": "B"}));
    s.set_active(1);
    run(&mut s, "layout.parents.new", json!({"prefix": "B"}));
    s.set_active(0);
    refused(&mut s, MOVE, json!({"parents": ["B", "A"], "document": 1}), "parents named A-Parent and B-Parent exist");
    run(&mut s, "file.close", json!({}));
    refused(&mut s, MOVE, json!({"parents": ["A"], "document": 1}), "open another document");
}

/// A template file: A-Parent with a bar, and B-Section based on it.
struct Template {
    dir: tempfile::TempDir,
    s: Session,
    bar: ItemId,
}

impl Template {
    fn new() -> Self {
        let mut s = Session::new();
        run(&mut s, "file.new", json!({"facingPages": false, "width": 612, "height": 792}));
        let bar = rect(&mut s, 0, [0, 0, 612, 24]);
        run(&mut s, "layout.parents.new", json!({"prefix": "B", "name": "Section", "basedOn": "A"}));
        let t = Template { dir: tempfile::Builder::new().prefix("dc-parents-").tempdir().unwrap(), s, bar };
        t.write()
    }

    fn path(&self) -> String {
        self.dir.path().join("template.designcraft").to_string_lossy().into_owned()
    }

    fn write(mut self) -> Self {
        let path = self.path();
        run(&mut self.s, "file.saveACopy", json!({"path": path}));
        self
    }
}

/// Replace keeps a local override on the loaded parent's object of the same kind in the same place; one without such an
/// object becomes an ordinary object, and the result counts it.
#[test]
fn a_replaced_parent_keeps_the_overrides_that_match() {
    let mut t = Template::new();
    let mut s = two();
    let bar = rect(&mut s, 0, [0, 0, 612, 24]);
    let local = run(&mut s, "layout.overrideParentItems", json!({"page": 0, "ids": [bar.0]}))["ids"][0].clone();
    run(&mut s, "transform.move", json!({"ids": [local], "dx": 0, "dy": 10}));
    let local = ItemId(local.as_u64().unwrap());
    let state = |s: &Session| {
        let d = doc(s, 0);
        let page = d.page(0).unwrap();
        (d.item(local).unwrap().overrides, page.overridden.clone(), page.parent, d.item(local).unwrap().bounds().y0.round() as i64)
    };
    let a = doc(&s, 0).parents[0].id;

    rect(&mut t.s, 0, [36, 740, 300, 760]);
    let t = t.write();
    let r = run(&mut s, LOAD, json!({"path": t.path(), "parents": ["A-Parent"], "conflicts": "replace"}));
    assert_eq!((&r["replaced"], &r["detachedOverrides"], &r["sizesDiffer"]), (&json!(["A-Parent"]), &json!(0), &json!(false)));
    let d = doc(&s, 0);
    d.check().unwrap();
    assert_eq!(corners(&d.parents[0]), [(0, 0), (36, 740)]);
    let bar = d.parents[0].items[0].id;
    assert_eq!(state(&s), (Some(bar), vec![bar], Some(a), 10), "it hides the loaded bar and stays where it was put");
    let follows = d.item(local).unwrap().follows.as_ref().map(|f| f.groups()).unwrap_or_default();
    assert_eq!(follows.len(), 7, "it follows the loaded bar where both are the same: {follows:?}");
    assert!(!follows.contains(&designcraft_doc::FollowGroup::Transform));

    let mut t = t;
    run(&mut t.s, "edit.clear", json!({"ids": [t.bar.0]}));
    let t = t.write();
    let r = run(&mut s, LOAD, json!({"path": t.path(), "parents": ["A-Parent"], "conflicts": "replace"}));
    assert_eq!(r["detachedOverrides"], 1);
    assert_eq!(corners(&doc(&s, 0).parents[0]), [(36, 740)]);
    assert_eq!(state(&s), (None, vec![], Some(a), 10));
}

/// Loading refuses bad input and changes nothing; listing never does.
#[test]
fn a_load_refuses_bad_input() {
    let t = Template::new();
    let mut s = two();
    let (template, dir) = (t.path(), t.dir.path());
    let mut none = Session::new();
    run(&mut none, "file.new", json!({"facingPages": false}));
    let id = doc(&none, 0).parents[0].id.0;
    run(&mut none, "layout.parents.delete", json!({"id": id}));
    let empty = dir.join("none.designcraft").to_string_lossy().into_owned();
    run(&mut none, "file.saveACopy", json!({"path": empty}));
    // An IDML package cut short.
    let whole = designcraft_idml::export_idml(doc(&t.s, 0));
    let cut = dir.join("cut.idml").to_string_lossy().into_owned();
    std::fs::write(&cut, &whole[..whole.len() / 2]).unwrap();

    for (params, why) in [
        (json!({"path": empty}), "no parent pages"),
        (json!({"path": cut}), LOAD),
        (json!({"path": dir.join("gone.designcraft")}), "gone.designcraft"),
        (json!({"base64": "bm90IGEgZG9jdW1lbnQ="}), LOAD),
        (json!({}), "give `path` or `base64`"),
        (json!({"path": template, "conflicts": "merge"}), "rename or replace"),
        (json!({"path": template, "parents": ["Z-Missing"], "conflicts": "rename"}), "Z-Missing"),
        (json!({"path": template, "parents": [], "conflicts": "rename"}), "names no parent"),
        (json!({"path": template}), "a parent named A-Parent exists; give conflicts rename or replace"),
        // B-Section doesn't clash, but A-Parent, which it is based on, does.
        (json!({"path": template, "parents": ["B-Section"]}), "a parent named A-Parent exists"),
    ] {
        refused(&mut s, LOAD, params, why);
    }
    let before = doc(&s, 0).clone();
    let r = run(&mut s, "layout.parents.load.list", json!({"path": template}));
    let rows: Vec<_> = r["parents"].as_array().unwrap().iter().map(|p| (p["label"].clone(), p["clashes"].clone())).collect();
    assert_eq!(rows, [(json!("A-Parent"), json!(true)), (json!("B-Section"), json!(false))]);
    assert_eq!(*doc(&s, 0), before);
}

/// The link of a loaded parent to its file is saved with the document, so an edited template takes the place of what was
/// loaded from it before, under whatever prefix that is, and not of the document's own parent of the same label.
#[test]
fn an_edited_template_replaces_what_it_brought_before() {
    let mut t = Template::new();
    let mut s = two();
    rect(&mut s, 0, [400, 400, 500, 500]);
    let own = doc(&s, 0).parents[0].clone();
    let undo = s.documents()[0].history.undo.len();
    let r = run(&mut s, LOAD, json!({"path": t.path(), "conflicts": "rename"}));
    assert_eq!(s.documents()[0].history.undo.len(), undo + 1);
    assert_eq!(labels(doc(&s, 0)), ["A-Parent", "C-Parent", "B-Section"]);
    assert_eq!(r["loaded"].as_array().unwrap().len(), 2);

    let saved = t.dir.path().join("mine.designcraft").to_string_lossy().into_owned();
    run(&mut s, "file.saveAs", json!({"path": saved}));
    let mut s = Session::new();
    run(&mut s, "file.open", json!({"path": saved}));
    let origin = |label: &str| info(parent(doc(&s, 0), label)).origin.clone().map(|o| (o.source, o.label));
    let template = "template.designcraft".to_owned();
    assert_eq!(origin("C-Parent"), Some((template.clone(), "A-Parent".into())));
    assert_eq!(origin("B-Section"), Some((template, "B-Section".into())));
    assert_eq!(origin("A-Parent"), None);

    rect(&mut t.s, 0, [36, 740, 300, 760]);
    let t = t.write();
    let r = run(&mut s, LOAD, json!({"path": t.path(), "conflicts": "replace"}));
    assert_eq!(r["replaced"], json!(["C-Parent", "B-Section"]));
    let d = doc(&s, 0);
    d.check().unwrap();
    assert_eq!(labels(d), ["A-Parent", "C-Parent", "B-Section"]);
    assert_eq!(corners(&d.parents[1]), [(0, 0), (36, 740)]);
    assert_eq!(info(&d.parents[2]).based_on, Some(d.parents[1].id));
    assert!(corners(&d.parents[0]) == corners(&own), "the document's own A-Parent");
}

/// A graphic a template links to is found beside the template, also after the two were moved together: a linked one, and a
/// small bitmap, which the document keeps a copy of. The link is then relative to the document it came into.
#[test]
fn a_linked_graphic_is_found_beside_the_template() {
    let t = tempfile::Builder::new().prefix("dc-parents-link-").tempdir().unwrap();
    let (was, now) = (t.path().join("was"), t.path().join("now"));
    std::fs::create_dir(&was).unwrap();
    let png = designcraft_engine::cmd::base64_decode(
        "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==",
    );
    std::fs::write(was.join("logo.png"), &png).unwrap();
    let svg = r#"<svg xmlns="http://www.w3.org/2000/svg" width="40" height="20"><rect width="40" height="20"/></svg>"#;
    std::fs::write(was.join("art.svg"), svg).unwrap();
    // A time old enough to tell the file by, so nothing waits for its hash.
    let hour_ago = std::time::SystemTime::now() - std::time::Duration::from_secs(3600);
    std::fs::OpenOptions::new().write(true).open(was.join("art.svg")).unwrap().set_modified(hour_ago).unwrap();
    let mut template = Session::new();
    run(&mut template, "file.new", json!({"facingPages": false}));
    run(&mut template, "file.saveAs", json!({"path": was.join("t.designcraft")}));
    for (name, y) in [("logo.png", 36), ("art.svg", 136)] {
        run(&mut template, "file.place", json!({"path": was.join(name), "spread": {"kind": "parent", "index": 0}, "x": 36, "y": y}));
    }
    run(&mut template, "file.save", json!({}));
    std::fs::rename(&was, &now).unwrap();

    let mut s = two();
    let mine = t.path().join("mine");
    std::fs::create_dir(&mine).unwrap();
    run(&mut s, "file.saveAs", json!({"path": mine.join("d.designcraft")}));
    run(&mut s, LOAD, json!({"path": now.join("t.designcraft"), "conflicts": "replace"}));
    let named = |name: &str| doc(&s, 0).assets.values().find(|a| a.name == name).unwrap_or_else(|| panic!("no {name}"));
    let (logo, art) = (named("logo.png"), named("art.svg"));
    assert_eq!((logo.storage, art.storage), (Storage::Embedded, Storage::Linked), "the test needs one of each");
    for a in [logo, art] {
        assert_eq!(a.link.as_deref(), Some(&*now.join(&a.name).to_string_lossy()));
        assert_eq!(a.link_relative, Some(format!("../now/{}", a.name)));
    }
    assert_eq!((*logo.data.load().unwrap()).as_slice(), png, "the copy stays in the document");
    assert_eq!((*art.data.load().unwrap()).as_slice(), svg.as_bytes(), "read from where the file is now");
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

/// What the model knows of a parent: its label, the mark on it (the height of its one object), the parent it is based on, and
/// for a copy the label it was copied under.
#[derive(Clone, Debug, PartialEq)]
struct Row {
    id: SpreadId,
    label: String,
    mark: i64,
    base: Option<SpreadId>,
    copy_of: Option<String>,
}

fn rows(d: &Document) -> Vec<Row> {
    let row = |sp: &Arc<Spread>| Row {
        id: sp.id,
        label: info(sp).label(),
        mark: sp.items.iter().map(|it| it.bounds().height().round() as i64).sum(),
        base: info(sp).based_on,
        copy_of: info(sp).origin.as_ref().map(|o| o.label.clone()),
    };
    d.parents.iter().map(row).collect()
}

/// The parent there that each parent here is, one for one: first its copy, then, among the parents that are no copies, the
/// one of its label.
fn partners(here: &[Row], there: &[Row]) -> Vec<Option<usize>> {
    let mut out = vec![None; here.len()];
    for copies in [true, false] {
        for (i, mine) in here.iter().enumerate() {
            let fits = |r: &Row| if copies { r.copy_of.as_ref() == Some(&mine.label) } else { r.copy_of.is_none() && r.label == mine.label };
            if out[i].is_none() {
                out[i] = (0..there.len()).find(|k| fits(&there[*k]) && !out.contains(&Some(*k)));
            }
        }
    }
    out
}

/// Against a model that keeps a list per document: parents are moved again and again, with rename and replace, while those
/// here are renamed, edited, based on others, made and deleted, and those there renamed and deleted.
#[test]
fn generated_moves_find_the_copies_the_rule_names() {
    let mut met = [0_usize; 4];
    for case in 0..60_u64 {
        let mut r = Random(case.wrapping_mul(0x9E37_79B9_7F4A_7C15));
        let mut s = two();
        for d in 0..2 {
            s.set_active(d);
            rect(&mut s, 0, [0, 0, 50, 10 + d as i32]);
        }
        s.set_active(0);
        let mut next = 12;
        for step in 0..14 {
            let at = format!("case {case}, step {step}");
            let (here, there) = (rows(doc(&s, 0)), rows(doc(&s, 1)));
            // Any change to a parent of the active document.
            let mut change = |s: &mut Session, r: &mut Random, d: usize| {
                s.set_active(d);
                let now = rows(doc(s, d));
                let Some(row) = (!now.is_empty()).then(|| now[r.below(now.len())].clone()) else {
                    run(s, "layout.parents.new", json!({}));
                    return;
                };
                match r.below(5) {
                    0 => {
                        run(s, "layout.parents.new", json!({}));
                        next += 1;
                        let index = now.len();
                        rect(s, index, [0, 0, 50, next]);
                    }
                    // To a prefix that may be another's, or that a parent had before; refused when the label is taken.
                    1 | 2 => {
                        let prefix = ["A", "B", "C", "D"][r.below(4)];
                        let _ = s.execute("layout.parents.options", &json!({"parent": row.id.0, "prefix": prefix}));
                    }
                    3 => {
                        run(s, "layout.parents.delete", json!({"id": row.id.0}));
                    }
                    // Refused when it closes a ring.
                    _ => {
                        let base = now[r.below(now.len())].id.0;
                        let _ = s.execute("layout.parents.options", &json!({"parent": row.id.0, "basedOn": base}));
                    }
                }
            };
            if r.one_in(2) || here.is_empty() {
                change(&mut s, &mut r, 0);
                s.set_active(0);
                continue;
            }
            if r.one_in(5) {
                change(&mut s, &mut r, 1);
                s.set_active(0);
                continue;
            }

            // One or two of them, with all they are based on.
            let mut going: Vec<usize> = vec![r.below(here.len()), r.below(here.len())];
            going.truncate(1 + r.below(2));
            let named: Vec<u64> = going.iter().map(|i| here[*i].id.0).collect();
            loop {
                let bases: Vec<usize> =
                    going.iter().filter_map(|i| here[*i].base).filter_map(|b| here.iter().position(|row| row.id == b)).collect();
                let more: Vec<usize> = bases.into_iter().filter(|b| !going.contains(b)).collect();
                if more.is_empty() {
                    break;
                }
                going.push(more[0]);
            }
            going.sort_unstable();
            going.dedup();
            let partner = partners(&here, &there);
            let clash = going.iter().any(|i| partner[*i].is_some());
            let conflicts = [None, Some("rename"), Some("replace"), Some("replace")][r.below(4)];
            let params = json!({"parents": named, "document": 1, "conflicts": conflicts});
            if clash && conflicts.is_none() {
                met[0] += 1;
                refused(&mut s, MOVE, params, "give conflicts rename or replace");
                continue;
            }
            let result = run(&mut s, MOVE, params);
            assert_eq!(rows(doc(&s, 0)), here, "{at}: this document");
            let after = rows(doc(&s, 1));
            doc(&s, 1).check().unwrap();

            let made: Vec<SpreadId> = result["parents"].as_array().unwrap().iter().map(|p| SpreadId(p["id"].as_u64().unwrap())).collect();
            assert_eq!(made.len(), going.len(), "{at}");
            let base = |i: usize| here[i].base.and_then(|b| going.iter().position(|k| here[*k].id == b)).map(|k| made[k]);
            let mut expected = there.clone();
            for (k, i) in going.iter().enumerate() {
                let source = &here[*i];
                let copy_of = Some(source.label.clone());
                match partner[*i].filter(|_| conflicts == Some("replace")) {
                    Some(old) => {
                        met[1] += 1;
                        met[2] += usize::from(there[old].label != source.label);
                        assert_eq!(made[k], there[old].id, "{at}: {source:?} takes the place of its partner");
                        expected[old] = Row { mark: source.mark, base: base(*i), copy_of, ..there[old].clone() };
                    }
                    None => {
                        met[3] += usize::from(partner[*i].is_some());
                        assert!(there.iter().all(|row| row.id != made[k]), "{at}: {source:?} is new there");
                        let label = after.iter().find(|row| row.id == made[k]).unwrap().label.clone();
                        let (prefix, name) = label.split_once('-').unwrap();
                        assert_eq!(name, "Parent", "{at}");
                        assert!(there.iter().all(|row| !row.label.starts_with(&format!("{prefix}-"))), "{at}: {label} was free");
                        expected.push(Row { id: made[k], label, mark: source.mark, base: base(*i), copy_of });
                    }
                }
            }
            let mut names: Vec<&str> = after.iter().map(|row| row.label.as_str()).collect();
            names.sort_unstable();
            names.dedup();
            assert_eq!(names.len(), after.len(), "{at}: a label names one parent");
            assert_eq!(after, expected, "{at}: {going:?} of {here:?} with {conflicts:?} into {there:?}");
        }
    }
    assert!(met.iter().all(|n| *n > 10), "every kind of case came up: {met:?}");
}

/// A text frame on the A-Parent of the active document whose paragraph style, Folio, names one thing of every kind.
fn styled_folio(s: &mut Session) {
    let frame = json!({"spread": {"kind": "parent", "index": 0}, "rect": [36, 700, 300, 740], "content": "text", "text": "Folio"});
    let frame = ItemId(run(s, "frame.create", frame)["id"].as_u64().unwrap());
    s.edit(|d, _| {
        d.stroke_styles.push(StrokeStyleDef { name: "Rails".into(), kind: StrokeType::Dotted });
        d.settings.lists.push(NumberedList { name: "Figures".into(), continue_across_stories: true });
        d.conditions.push(Condition { name: "Draft".into(), color: [200, 0, 0], visible: false });
        let styles = d.styles_mut();
        let entry = CompositeFontEntry { family: "Source Serif 4".into(), ..Default::default() };
        styles.composite_fonts.push(CompositeFont { name: "Mixed".into(), entries: vec![entry] });
        styles.mojikumi_tables.push(MojikumiTable { name: "Tight".into(), based_on: "Loose".into(), ..Default::default() });
        styles.mojikumi_tables.push(MojikumiTable { name: "Loose".into(), ..Default::default() });
        styles.export_tags.insert("p:Folio".into(), ExportTag { tag: "h6".into(), ..Default::default() });
        styles.character.push(CharacterStyle { name: "Dot".into(), based_on: None, chars: CharAttrs::default(), shortcut: String::new() });
        let rule = Rule { on: true, kind: StrokeType::Style { name: "Rails".into() }, ..Default::default() };
        let folio = ParaAttrs {
            list_name: Some("Figures".into()),
            rule_below: Some(rule),
            mojikumi: Some("Tight".into()),
            bullet_char_style: Some("Dot".into()),
            ..Default::default()
        };
        let chars = CharAttrs { conditions: Some(vec!["Draft".into()]), font_family: Some("Mixed".into()), ..Default::default() };
        for (name, next, para, chars) in
            [("Folio", Some("After".to_owned()), folio, chars), ("After", None, ParaAttrs::default(), CharAttrs::default())]
        {
            styles.paragraph.push(ParagraphStyle { name: name.into(), based_on: None, next_style: next, para, chars, shortcut: String::new() });
        }
        let story = d.item(frame).unwrap().text_frame().unwrap().story;
        d.story_mut(story).unwrap().paras[0].style = "Folio".into();
        Ok(())
    })
    .unwrap();
}

/// What a paragraph style names comes along with it, by every way that brings parents or pages.
#[test]
fn what_a_style_names_comes_with_it() {
    let missing = |d: &Document| {
        assert!(d.styles.para("Folio").is_some(), "the style itself comes");
        let st = &d.styles;
        let has = [
            ("list", d.settings.lists.iter().any(|x| x.name == "Figures" && x.continue_across_stories)),
            ("stroke style", d.stroke_styles.iter().any(|x| x.name == "Rails")),
            ("condition", d.conditions.iter().any(|x| x.name == "Draft" && !x.visible)),
            ("composite font", st.composite_font("Mixed").is_some()),
            ("mojikumi table", st.mojikumi_tables.iter().any(|x| x.name == "Tight")),
            ("base of the mojikumi table", st.mojikumi_tables.iter().any(|x| x.name == "Loose")),
            ("next style", st.para("After").is_some()),
            ("bullet's character style", st.char_style("Dot").is_some()),
            ("export tag", st.export_tag("Folio", false).is_some_and(|t| t.tag == "h6")),
        ];
        has.into_iter().filter(|(_, there)| !there).map(|(what, _)| what).collect::<Vec<_>>()
    };

    let mut s = two();
    styled_folio(&mut s);
    run(&mut s, MOVE, json!({"parents": ["A"], "document": 1, "conflicts": "rename"}));
    assert_eq!(missing(doc(&s, 1)), Vec::<&str>::new(), "Move Parent");

    let mut t = Template::new();
    styled_folio(&mut t.s);
    let t = t.write();
    let mut s = two();
    run(&mut s, LOAD, json!({"path": t.path(), "conflicts": "rename"}));
    assert_eq!(missing(doc(&s, 0)), Vec::<&str>::new(), "Load Parent Pages");

    // With a moved page, whose parent that document lacks.
    let mut s = two();
    styled_folio(&mut s);
    s.set_active(1);
    let id = doc(&s, 1).parents[0].id.0;
    run(&mut s, "layout.parents.delete", json!({"id": id}));
    s.set_active(0);
    run(&mut s, "layout.pages.moveToDocument", json!({"pages": [0], "document": 1}));
    assert_eq!(missing(doc(&s, 1)), Vec::<&str>::new(), "Move Pages");
}

/// A style the document has keeps its definition, and nothing comes in for the other document's one of that name.
#[test]
fn a_style_that_is_there_brings_nothing() {
    let mut s = two();
    styled_folio(&mut s);
    s.set_active(1);
    run(&mut s, "style.paragraph.create", json!({"name": "Folio", "chars": {"size": 7}}));
    s.set_active(0);
    let had = doc(&s, 1).clone();
    run(&mut s, MOVE, json!({"parents": ["A"], "document": 1, "conflicts": "rename"}));
    let d = doc(&s, 1);
    assert_eq!((&d.styles, &d.settings.lists), (&had.styles, &had.settings.lists));
    assert_eq!((&d.stroke_styles, &d.conditions), (&had.stroke_styles, &had.conditions));
}

/// A table brings the stroke styles of its border, its alternating strokes and its cells' diagonals.
#[test]
fn the_strokes_of_a_table_come_with_it() {
    let mut s = two();
    let frame = json!({"spread": {"kind": "parent", "index": 0}, "rect": [36, 100, 300, 300], "content": "text", "text": ""});
    let story = run(&mut s, "frame.create", frame)["story"].as_u64().unwrap();
    run(&mut s, "text.select", json!({"story": story, "anchor": 0, "focus": 0}));
    let table = run(&mut s, "table.insert", json!({"rows": 2, "cols": 2}))["table"].as_u64().unwrap();
    let names = ["Border", "Rows", "Diagonal"];
    s.edit(|d, _| {
        d.stroke_styles.extend(names.map(|name| StrokeStyleDef { name: name.into(), kind: StrokeType::Dotted }));
        let [border, rows, diagonal] = names.map(|name| StrokeType::Style { name: name.into() });
        let t = Arc::make_mut(d.story_mut(StoryId(story)).unwrap().tables.get_mut(&table).unwrap());
        t.options.border.kind = border;
        t.options.row_strokes = Some(AltStrokes { next_stroke: CellStroke { kind: rows, ..Default::default() }, ..Default::default() });
        t.cells[3].diagonal.stroke.kind = diagonal;
        Ok(())
    })
    .unwrap();
    run(&mut s, MOVE, json!({"parents": ["A"], "document": 1, "conflicts": "rename"}));
    assert_eq!(doc(&s, 1).stroke_styles.iter().map(|x| x.name.as_str()).collect::<Vec<_>>(), names);
}

/// Replace gives the object that matches a new id: a button, a live caption and an article that stay name it from then on.
#[test]
fn what_stays_names_the_object_that_took_the_place() {
    let t = Template::new();
    let mut s = two();
    let (bar, other) = (rect(&mut s, 0, [0, 0, 612, 24]), rect(&mut s, 0, [36, 300, 90, 340]));
    run(&mut s, "layout.parents.new", json!({"prefix": "Z", "name": "Own"}));
    let button = rect(&mut s, 1, [36, 100, 80, 120]);
    s.edit(|d, _| {
        let show = |id| VisibilityTarget { id, show: false };
        let mut b = Button::default();
        let actions = [
            ButtonAction::ShowHide { targets: vec![show(bar), show(other), show(button)] },
            ButtonAction::GoToState { object: bar, state: 0 },
            ButtonAction::GoToNextState { object: bar, wrap: false },
            ButtonAction::GoToPreviousState { object: bar, wrap: false },
        ];
        b.set_actions(ButtonEvent::Release, actions.map(ActionEntry::new).into());
        let it = d.item_mut(button).unwrap();
        (it.button, it.live_caption) = (Some(b), Some(LiveCaption { source: bar, template: "<Name>".into() }));
        d.articles.push(Article { name: "Reading".into(), items: vec![button, bar], export: true });
        Ok(())
    })
    .unwrap();
    run(&mut s, LOAD, json!({"path": t.path(), "parents": ["A-Parent"], "conflicts": "replace"}));
    let d = doc(&s, 0);
    let new = d.parents[0].items[0].id;
    assert_ne!(new, bar);
    let it = d.item(button).unwrap();
    let mut objects = Vec::new();
    for entry in &it.button.as_ref().unwrap().events[0].actions {
        match &entry.action {
            ButtonAction::ShowHide { targets } => objects.extend(targets.iter().map(|t| t.id)),
            ButtonAction::GoToState { object, .. } | ButtonAction::GoToNextState { object, .. } | ButtonAction::GoToPreviousState { object, .. } => {
                objects.push(*object);
            }
            other => panic!("{other:?}"),
        }
    }
    // The object without a counterpart stays named, as after a deletion.
    assert_eq!(objects, [new, other, button, new, new, new]);
    assert_eq!(it.live_caption.as_ref().unwrap().source, new);
    assert_eq!(d.articles[0].items, [button, new]);
}
