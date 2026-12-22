//! Relink, Update and Unlink of graphics with import options and chosen layers.

use std::path::PathBuf;
use std::sync::Arc;

use designcraft_doc::{Asset, AssetId, Item, ItemId, SpreadRef, StoryId};
use serde_json::{Value, json};

use super::tests::TempDir;
use crate::Session;
use crate::cmd::pdflayers::tests::two_layer_pdf;

/// The two-layer PDF (Blue, Red) with the layer Red called `name`, of as many letters.
fn layered(name: &str) -> Vec<u8> {
    assert_eq!(name.len(), 3, "the offsets of the file stay");
    String::from_utf8(two_layer_pdf()).unwrap().replace("(Red)", &format!("({name})")).into_bytes()
}

fn png(width: u32, height: u32) -> Vec<u8> {
    designcraft_render::Rendered { width, height, pixels: [30, 90, 180, 255].repeat((width * height) as usize) }.to_png()
}

fn write(dir: &TempDir, name: &str, bytes: &[u8]) -> PathBuf {
    let path = dir.0.join(name);
    std::fs::write(&path, bytes).unwrap();
    path
}

fn session() -> Session {
    let mut s = Session::new();
    s.execute("file.new", &json!({"width": 600, "height": 600, "pages": 1})).unwrap();
    s
}

/// Places the file at `path` with its top left corner at (`x`, 0), linked.
fn place(s: &mut Session, path: &std::path::Path, x: u32, import: Value) -> (ItemId, AssetId) {
    let r = s.execute("file.place", &json!({"path": path.to_string_lossy(), "x": x, "y": 0, "import": import})).unwrap();
    crate::cmd::native_links::wait(s);
    let id = ItemId(r["id"].as_u64().unwrap());
    (id, item(s, id).graphic().unwrap().asset)
}

fn item(s: &Session, id: ItemId) -> &Item {
    s.doc().unwrap().doc.item(id).unwrap()
}

/// The graphic the item `id` shows.
fn shown(s: &Session, id: ItemId) -> &Asset {
    let d = &s.doc().unwrap().doc;
    &d.assets[&d.item(id).unwrap().graphic().unwrap().asset]
}

fn steps(s: &Session) -> usize {
    s.doc().unwrap().history.undo.len()
}

/// Another item on the page that shows the graphic of `id`, as `id` does.
fn copy(s: &mut Session, id: ItemId) -> ItemId {
    s.edit(|d, _| {
        let mut item = d.item(id).unwrap().clone();
        item.id = ItemId(d.alloc());
        let copy = item.id;
        d.insert_item(SpreadRef::Doc(0), item, None)?;
        Ok(copy)
    })
    .unwrap()
}

/// Copies the graphic of the item `id` into the text of a table cell.
fn anchor_in_a_cell(s: &mut Session, id: ItemId) {
    let r = s.execute("frame.create", &json!({"rect": [36, 300, 400, 560], "content": "text", "text": ""})).unwrap();
    let sid = StoryId(r["story"].as_u64().unwrap());
    s.execute("text.select", &json!({"story": sid.0, "anchor": 0, "focus": 0})).unwrap();
    s.execute("table.insert", &json!({"rows": 1, "cols": 1})).unwrap();
    s.edit(|d, _| {
        let mut item = d.item(id).unwrap().clone();
        item.id = ItemId(d.alloc());
        let table = d.story_mut(sid).unwrap().tables.values_mut().next().unwrap();
        let cell = &mut Arc::make_mut(table).cells[0];
        cell.text.insert_object(0, designcraft_doc::AnchoredObject { item, position: Default::default(), caption_id: None });
        Ok(())
    })
    .unwrap();
}

/// Whether each placement of a graphic hides layers of its own choice.
fn hiding(s: &Session) -> Vec<bool> {
    let items = s.doc().unwrap().doc.placed_items();
    items.into_iter().filter(|it| it.graphic().is_some()).map(Item::has_pdf_layer_override).collect()
}

/// A placement goes on hiding a layer when its graphic is relinked to another PDF with that layer. A PDF without it and
/// another kind of file end the choice, whichever way the graphic gets the file and wherever it is placed.
#[test]
fn a_relink_keeps_the_layers_chosen_only_where_the_file_has_them() {
    let dir = TempDir::new("relink-choice");
    let a = write(&dir, "a.pdf", &two_layer_pdf());
    write(&dir, "a.png", &png(20, 10));
    let mut s = session();
    let (first, asset) = place(&mut s, &a, 0, json!({"layers": [{"name": "Red", "visible": false}]}));
    let second = copy(&mut s, first);
    anchor_in_a_cell(&mut s, first);
    assert_eq!(hiding(&s), [true; 3]);

    let same = [two_layer_pdf(), b"\n".to_vec()].concat();
    let files = [("same.pdf", same, true), ("other.pdf", layered("Map"), false), ("flat.png", png(20, 10), false)];
    for (name, bytes, keeps) in files {
        let path = write(&dir, name, &bytes);
        let base64 = super::super::file::base64_encode(&bytes);
        let every = [
            ("links.relink", json!({"asset": asset.0, "path": path.to_string_lossy()})),
            ("links.relinkFiles", json!({"asset": asset.0, "files": [{"name": name, "base64": base64}]})),
        ];
        for (command, params) in every {
            s.execute(command, &params).unwrap();
            assert_eq!(hiding(&s), [keeps; 3], "{command} {name}");
            s.execute("edit.undo", &json!({})).unwrap();
            assert_eq!(hiding(&s), [true; 3], "{command} {name}: undone");
        }
        s.execute("links.relink", &json!({"item": second.0, "path": path.to_string_lossy()})).unwrap();
        assert_eq!((item(&s, second).has_pdf_layer_override(), item(&s, first).has_pdf_layer_override()), (keeps, true), "one item: {name}");
        s.execute("edit.undo", &json!({})).unwrap();
    }
    let r = s.execute("links.relinkFolder", &json!({"extension": "png", "missingOnly": false})).unwrap();
    assert_eq!((r["relinked"].clone(), hiding(&s)), (json!(1), vec![false; 3]), "Relink File Extension: {r}");
}
