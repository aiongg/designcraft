//! Which link names which source, whatever is copied, pasted, linked, edited, updated, unlinked,
//! deleted, undone, saved and opened again: random sequences over two documents, checked after
//! every step against a model that knows the objects only by the text in them.

use std::collections::{BTreeMap, HashMap};

use designcraft_engine::Session;
use serde_json::{Value, json};

/// What a child is linked to: an object or its story. The model tells objects apart by a number of
/// its own, as an id could come back for another object.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Link {
    story: bool,
    doc: usize,
    parent: u32,
    /// The parent's id: the object's or the story's.
    id: u64,
    /// The text the child took from it last.
    taken: u32,
}

/// A text frame.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Object {
    number: u32,
    story: u64,
    text: u32,
    link: Option<Link>,
}

type Objects = BTreeMap<u64, Object>;

/// One document: its objects now, and those of every state undo and redo bring back.
#[derive(Default)]
struct Doc {
    now: Objects,
    undo: Vec<Objects>,
    redo: Vec<Objects>,
}

impl Doc {
    fn change(&mut self, f: impl FnOnce(&mut Objects)) {
        self.undo.push(self.now.clone());
        self.redo.clear();
        f(&mut self.now);
    }
}

struct Rng(u64);

impl Rng {
    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % n as u64) as usize
    }
}

struct World {
    s: Session,
    docs: [Doc; 2],
    paths: [String; 2],
    /// The position of each document in the session: reopening moves it to the end.
    at: [usize; 2],
    counted: u32,
    log: Vec<String>,
}

fn word(text: u32) -> String {
    format!("text {text}")
}

impl World {
    fn new(dir: &std::path::Path) -> Self {
        let mut s = Session::new();
        let paths = ["a", "b"].map(|n| dir.join(format!("{n}.designcraft")).to_string_lossy().into_owned());
        for path in &paths {
            s.execute("file.new", &json!({})).unwrap();
            s.execute("file.saveAs", &json!({"path": path})).unwrap();
        }
        World { s, docs: Default::default(), paths, at: [0, 1], counted: 0, log: Vec::new() }
    }

    fn run(&mut self, id: &str, p: Value) -> Value {
        self.log.push(format!("{id} {p}"));
        self.s.execute(id, &p).unwrap_or_else(|e| panic!("{e}\n{}", self.log.join("\n")))
    }

    fn show(&mut self, doc: usize) {
        let index = self.at[doc];
        self.run("file.activate", json!({"index": index}));
    }

    fn fresh(&mut self) -> u32 {
        self.counted += 1;
        self.counted
    }

    fn pick(&self, rng: &mut Rng, doc: usize) -> Option<u64> {
        let ids: Vec<u64> = self.docs[doc].now.keys().copied().collect();
        (!ids.is_empty()).then(|| ids[rng.below(ids.len())])
    }

    fn story_of(&self, id: u64) -> u64 {
        self.s.doc().unwrap().doc.item(designcraft_doc::ItemId(id)).unwrap().text_frame().unwrap().story.0
    }

    /// The parent of `link`, if it is there now, with its id.
    fn parent(&self, link: Link) -> Option<(u64, Object)> {
        self.docs[link.doc].now.iter().find(|(_, o)| o.number == link.parent).map(|(id, o)| (*id, *o))
    }

    fn create(&mut self, doc: usize) {
        self.show(doc);
        let (text, number) = (self.fresh(), self.fresh());
        let r = self.run("frame.create", json!({"rect": [36, 36, 136, 86], "content": "text", "text": word(text), "caret": false}));
        let object = Object { number, story: r["story"].as_u64().unwrap(), text, link: None };
        self.docs[doc].change(|now| {
            now.insert(r["id"].as_u64().unwrap(), object);
        });
    }

    fn edit(&mut self, doc: usize, id: u64) {
        self.show(doc);
        let (text, story) = (self.fresh(), self.docs[doc].now[&id].story);
        self.run("story.setText", json!({"story": story, "text": word(text)}));
        self.docs[doc].change(|now| now.get_mut(&id).unwrap().text = text);
    }

    /// Copies `ids` of `from` into `to`: the link of a copy follows the parent's copy, else the parent.
    fn paste(&mut self, from: usize, ids: &[u64], to: usize) {
        self.show(from);
        self.run("selection.set", json!({"ids": ids}));
        self.run("edit.copy", json!({}));
        self.show(to);
        let new: Vec<u64> = self.run("edit.paste", json!({}))["ids"].as_array().unwrap().iter().map(|v| v.as_u64().unwrap()).collect();
        let mut copies: HashMap<u32, (u64, Object)> = HashMap::new();
        for (old, new) in ids.iter().zip(&new) {
            let original = self.docs[from].now[old];
            let copy = Object { number: self.fresh(), story: self.story_of(*new), ..original };
            copies.insert(original.number, (*new, copy));
        }
        self.docs[to].change(|now| {
            for (id, copy) in copies.values() {
                let link = copy.link.map(|link| match copies.get(&link.parent) {
                    Some((id, parent)) => Link { doc: to, parent: parent.number, id: if link.story { parent.story } else { *id }, ..link },
                    None => link,
                });
                now.insert(*id, Object { link, ..*copy });
            }
        });
    }

    /// Links a copy of object `id` of `from`, or of its text alone, into `to`.
    fn link(&mut self, from: usize, id: u64, story: bool, to: usize) {
        self.show(from);
        let parent = self.docs[from].now[&id];
        self.run("conveyor.collect", if story { json!({"story": parent.story}) } else { json!({"ids": [id]}) });
        self.show(to);
        let new = self.run("conveyor.place", json!({"x": 200, "y": 200, "link": true}))["ids"][0].as_u64().unwrap();
        let link = Link { story, doc: from, parent: parent.number, id: if story { parent.story } else { id }, taken: parent.text };
        let object = Object { number: self.fresh(), story: self.story_of(new), text: parent.text, link: Some(link) };
        self.docs[to].change(|now| {
            now.insert(new, object);
        });
    }

    fn update(&mut self, doc: usize, id: u64) {
        let Some(link) = self.docs[doc].now[&id].link else { return };
        self.show(doc);
        let child = if link.story { json!({"story": self.docs[doc].now[&id].story}) } else { json!({"item": id}) };
        let Some((_, Object { text, .. })) = self.parent(link) else {
            self.log.push(format!("content.update {child}, which fails"));
            assert!(self.s.execute("content.update", &child).is_err(), "{}", self.log.join("\n"));
            return;
        };
        self.run("content.update", child);
        self.docs[doc].change(|now| {
            let object = now.get_mut(&id).unwrap();
            object.text = text;
            object.link = Some(Link { taken: text, ..link });
        });
    }

    fn unlink(&mut self, doc: usize, id: u64) {
        let object = self.docs[doc].now[&id];
        let Some(link) = object.link else { return };
        self.show(doc);
        self.run("content.unlink", if link.story { json!({"story": object.story}) } else { json!({"item": id}) });
        self.docs[doc].change(|now| now.get_mut(&id).unwrap().link = None);
    }

    fn step_back(&mut self, doc: usize, redo: bool) {
        let d = &mut self.docs[doc];
        let (from, to) = if redo { (&mut d.redo, &mut d.undo) } else { (&mut d.undo, &mut d.redo) };
        let Some(state) = from.pop() else { return };
        to.push(std::mem::replace(&mut d.now, state));
        self.show(doc);
        self.run(if redo { "edit.redo" } else { "edit.undo" }, json!({}));
    }

    /// Saves and closes `doc`, checks the other one with its parents closed, and opens it again.
    fn reopen(&mut self, doc: usize) {
        self.show(doc);
        self.run("file.save", json!({}));
        self.run("file.close", json!({}));
        self.at = if doc == 0 { [1, 0] } else { [0, 1] };
        self.check(1 - doc);
        let path = self.paths[doc].clone();
        self.run("file.open", json!({"path": path}));
        self.docs[doc].undo.clear();
        self.docs[doc].redo.clear();
    }

    /// The document holds what the model says, and every link says what the model knows.
    fn check(&mut self, doc: usize) {
        self.show(doc);
        let rows = self.run("content.links", json!({}));
        self.log.pop();
        let context = self.log.join("\n");
        let d = self.s.doc().unwrap().doc.clone();
        d.check().unwrap_or_else(|e| panic!("{e}\n{context}"));
        assert_eq!(d.placed_items().len(), self.docs[doc].now.len(), "objects of document {doc}\n{context}");
        let mut linked = 0;
        for (id, object) in &self.docs[doc].now {
            let text = d.story(designcraft_doc::StoryId(object.story)).map(|st| st.text.clone());
            assert_eq!(text, Some(word(object.text)), "object {id} of document {doc}\n{context}");
            let Some(link) = object.link else { continue };
            linked += 1;
            let (key, child) = if link.story { ("story", object.story) } else { ("item", *id) };
            let row = rows.as_array().unwrap().iter().find(|r| r[key] == child).unwrap_or_else(|| panic!("no link of {key} {child}\n{context}"));
            let parent = self.parent(link);
            let status = match parent {
                None => "missing",
                Some((_, p)) if p.text == link.taken => "ok",
                Some(_) => "modified",
            };
            assert_eq!(row["status"], status, "{key} {child} of document {doc}: {row}\n{context}");
            assert_eq!(row["localEdits"].as_array().unwrap().is_empty(), object.text == link.taken, "{row}\n{context}");
            let elsewhere = row["parent"]["path"].as_str();
            assert_eq!(elsewhere, (link.doc != doc).then_some(self.paths[link.doc].as_str()), "{row}\n{context}");
            assert_eq!(row["parent"]["object"][if link.story { "story" } else { "item" }], link.id, "{row}\n{context}");
        }
        assert_eq!(rows.as_array().unwrap().len(), linked, "links of document {doc}\n{context}");
    }
}

#[test]
fn links_name_their_sources_through_every_sequence() {
    for seed in 1..=40u64 {
        let dir = tempfile::tempdir().unwrap();
        // The paths a link records are absolute and as the system spells them.
        let root = std::path::absolute(dir.path()).unwrap();
        let mut rng = Rng(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15));
        let mut w = World::new(&root);
        // Both start alike, so that an id of one names an object of the other too.
        for doc in [0, 1, 0, 1] {
            w.create(doc);
        }
        for _ in 0..25 {
            let (doc, other) = (rng.below(2), rng.below(2));
            let picked = w.pick(&mut rng, doc);
            match (rng.below(12), picked) {
                (0, _) | (_, None) => w.create(doc),
                (1 | 2, Some(id)) => w.edit(doc, id),
                (3, Some(id)) => w.paste(doc, &[id], other),
                (4, Some(id)) => {
                    // A child with its parent, when that is beside it.
                    let parent = w.docs[doc].now[&id].link.filter(|l| l.doc == doc).and_then(|l| w.parent(l)).map(|(parent, _)| parent);
                    let ids: Vec<u64> = std::iter::once(id).chain(parent.filter(|parent| *parent != id)).collect();
                    w.paste(doc, &ids, other);
                }
                (5 | 6, Some(id)) => {
                    let story = rng.below(2) == 0;
                    w.link(doc, id, story, other);
                }
                (7, Some(id)) => w.update(doc, id),
                (8, Some(id)) => {
                    if rng.below(2) == 0 {
                        w.unlink(doc, id);
                    } else {
                        w.show(doc);
                        w.run("edit.clear", json!({"ids": [id]}));
                        w.docs[doc].change(|now| {
                            now.remove(&id);
                        });
                    }
                }
                (9, _) => w.step_back(doc, false),
                (10, _) => w.step_back(doc, true),
                (_, Some(_)) => w.reopen(doc),
            }
            w.check(0);
            w.check(1);
        }
    }
}
