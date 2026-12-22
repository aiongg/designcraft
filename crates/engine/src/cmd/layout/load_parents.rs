//! Load Parent Pages: the parent spreads of another document (`.designcraft` or IDML) come into this one with their
//! pages, objects and guides, and with what their objects use.

use std::path::Path;

use super::incoming_parents::{Incoming, conflicts_param};
use super::parents::parents_param;
use super::{CommandSpec, Result, Session, Value, bad, cmd, has_doc, json, str_param};
use crate::cmd::interchange::StoryWarnings;
use crate::cmd::native_links;

const LOAD: &str = "layout.parents.load";
const LIST: &str = "layout.parents.load.list";

pub(super) fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            "layout.parents.load",
            "Load Parent Pages…",
            ["Layout", "Pages"],
            None,
            "{path | base64, name?: the file's name with `base64` (`.idml` reads IDML), parents?: [\"A-Parent\"|\"A\"] (default: every parent of the file), conflicts?: rename|replace} → {loaded: [{from: label in the file, to: label here, id}], replaced: [label], renamed: [{from, to}], sizesDiffer, detachedOverrides, droppedActions?, warnings?} — the parents of another document (.designcraft or .idml), with the ones they are based on, their pages, objects and guides, and what their objects and those objects' styles use that this document lacks (this document's own of the same names stay). Each one remembers the file's name and its label there, and a later load from a file of that name finds it by them. A parent this document has, by that or else by its label, needs `conflicts`: `rename` brings the file's in beside it, under the next free prefix; `replace` puts it in its place, where a local override of an old object follows the new object of the same kind in the same place, and one without becomes an ordinary object (`detachedOverrides`). A prefix alone that is taken gets the next free one. `sizesDiffer`: a loaded page has another size than this document's pages, which keep theirs",
            has_doc,
            load
        ),
        cmd!(
            query "layout.parents.load.list",
            "List Parents in File",
            [],
            None,
            "{path | base64, name?, parents?: as `layout.parents.load`} → {parents: [{label, pages, width, height, basedOn, clashes, clashesWith?: label here}], sizesDiffer} — the parents `layout.parents.load` would bring; `clashes`: this document has that parent, so `conflicts` is needed",
            has_doc,
            list
        ),
    ]
}

/// A file with parents to load.
struct File {
    incoming: Incoming,
    path: Option<String>,
    warnings: StoryWarnings,
}

/// The file `p` names, as a source of the parents `p` names or of all. Its linked graphics are looked for beside it, and
/// their links go from `into`, the file of the document they come into.
fn file(id: &str, p: &Value, into: Option<&Path>) -> Result<File> {
    let given = |key: &str| p.get(key).filter(|v| !v.is_null());
    let (bytes, name, path) = match (given("path"), given("base64")) {
        (Some(Value::String(path)), None) => (crate::io::read_file(path).map_err(|e| bad(id, e))?, Some(path.as_str()), Some(path.clone())),
        (None, Some(Value::String(b))) => (crate::cmd::file::base64_decode(b), str_param(p, "name"), None),
        (Some(_), Some(_)) => return Err(bad(id, "give `path` or `base64`, not both")),
        (None, None) => return Err(bad(id, "give `path` or `base64`")),
        _ => return Err(bad(id, "`path` and `base64` must be text")),
    };
    let from = path.as_deref().map(Path::new);
    let (mut src, warnings) = if craft_file_formats::detect(name.unwrap_or(""), &bytes) == Some(craft_file_formats::Format::Idml) {
        crate::cmd::interchange::import_idml_linking(&bytes, from).map_err(|e| bad(id, e.to_string()))?
    } else {
        let mut src = crate::cmd::file::from_bytes(&bytes).map_err(|e| bad(id, e.to_string()))?;
        if let Some(from) = from {
            native_links::find_files(&mut src, from);
        }
        (src, StoryWarnings::default())
    };
    if src.parents.is_empty() {
        return Err(bad(id, "the file has no parent pages"));
    }
    native_links::link_from(&mut src, into);
    let roots = match parents_param(id, &src, p)? {
        Some(roots) => roots,
        None => src.parents.iter().map(|sp| sp.id).collect(),
    };
    let source = name.and_then(|name| Path::new(name).file_name()).map(|name| name.to_string_lossy().into_owned());
    Ok(File { incoming: Incoming::new(src, source, roots), path, warnings })
}

fn load(s: &mut Session, p: &Value) -> Result<Value> {
    let conflicts = conflicts_param(LOAD, p)?;
    let st = s.doc()?;
    let File { incoming, path, warnings } = file(LOAD, p, st.path.as_deref().map(Path::new))?;
    let sizes_differ = incoming.sizes_differ(&st.doc);
    let mut out = incoming.copy_into(s, LOAD, conflicts, path.as_deref(), &warnings)?;
    if let Some(fields) = out.as_object_mut()
        && let Some(loaded) = fields.remove("parents")
    {
        fields.insert("loaded".into(), loaded);
        fields.insert("sizesDiffer".into(), json!(sizes_differ));
    }
    Ok(out)
}

fn list(s: &mut Session, p: &Value) -> Result<Value> {
    let st = s.doc()?;
    let File { incoming, .. } = file(LIST, p, st.path.as_deref().map(Path::new))?;
    Ok(json!({"parents": incoming.list(&st.doc), "sizesDiffer": incoming.sizes_differ(&st.doc)}))
}

#[cfg(test)]
mod tests {
    use designcraft_color::{Color, Swatch};
    use designcraft_doc::{CharAttrs, Content, Document, ItemId, ParaAttrs, ParagraphStyle, SpreadId, vars};
    use serde_json::{Value, json};

    use crate::Session;

    fn file_of(s: &Session) -> String {
        crate::cmd::file::base64_encode(&crate::cmd::file::to_bytes(&s.doc().unwrap().doc).unwrap())
    }

    fn doc(s: &Session) -> &Document {
        &s.doc().unwrap().doc
    }

    fn labels(s: &Session) -> Vec<String> {
        doc(s).parents.iter().map(|p| p.parent.as_ref().unwrap().label()).collect()
    }

    /// Each loaded parent's label in the file and here.
    fn came(r: &Value) -> Vec<String> {
        let rows = r["loaded"].as_array().unwrap();
        rows.iter().map(|p| format!("{} > {}", p["from"].as_str().unwrap(), p["to"].as_str().unwrap())).collect()
    }

    fn style(name: &str, based_on: &str, chars: CharAttrs) -> ParagraphStyle {
        ParagraphStyle {
            name: name.into(),
            based_on: Some(based_on.into()),
            next_style: None,
            para: ParaAttrs::default(),
            chars,
            shortcut: String::new(),
        }
    }

    /// A template: on A-Parent a brand-coloured bar and a folio in its own paragraph style ending
    /// in an Edition variable, both on a Furniture layer; B-Section is based on A-Parent.
    fn template() -> Session {
        let mut s = Session::new();
        s.execute("file.new", &json!({"facingPages": false})).unwrap();
        s.edit(|d, _| {
            d.swatches.push(Swatch::color("Brand Teal", Color::cmyk(0.9, 0.0, 0.4, 0.2)));
            let st = d.styles_mut();
            st.paragraph.push(style("Folio Base", "[Basic Paragraph]", CharAttrs { size: Some(8.0), ..Default::default() }));
            st.paragraph.push(style("Folio", "Folio Base", CharAttrs { fill: Some("Brand Teal".into()), ..Default::default() }));
            Ok(())
        })
        .unwrap();
        s.execute("variables.define", &json!({"name": "Edition", "type": "custom", "text": "Spring"})).unwrap();
        let layer = s.execute("layer.new", &json!({"name": "Furniture"})).unwrap()["id"].clone();
        s.execute("layer.activate", &json!({"id": layer})).unwrap();
        let parent = json!({"kind": "parent", "index": 0});
        let bar = s.execute("frame.create", &json!({"rect": [0, 0, 612, 24], "spread": parent})).unwrap()["id"].clone();
        s.execute("object.fill", &json!({"ids": [bar], "swatch": "Brand Teal"})).unwrap();
        s.execute("frame.create", &json!({"rect": [36, 740, 300, 760], "content": "text", "text": "Folio ", "spread": parent})).unwrap();
        s.execute("variables.insert", &json!({"name": "Edition"})).unwrap();
        s.execute("style.paragraph.apply", &json!({"name": "Folio"})).unwrap();
        s.execute("layout.parents.new", &json!({"prefix": "B", "name": "Section"})).unwrap();
        s.execute("layout.parents.options", &json!({"parent": "B", "basedOn": "A"})).unwrap();
        s
    }

    fn new_doc(params: Value) -> Session {
        let mut s = Session::new();
        s.execute("file.new", &params).unwrap();
        s
    }

    fn parent_id(s: &Session, label: &str) -> SpreadId {
        doc(s).parents.iter().find(|p| p.parent.as_ref().unwrap().label() == label).unwrap().id
    }

    /// The course's chapter 36: Load Parent Pages brings a template's parents with their
    /// objects, and the styles, swatch, variable and layer those use, in one undo step. The
    /// parent of a name this document has comes in under the next free prefix.
    #[test]
    fn loaded_parents_bring_their_objects_and_what_those_use() {
        let mut s = new_doc(json!({"facingPages": false}));
        // A variable of this document's own, so the template's Edition gets another index here.
        s.execute("variables.define", &json!({"name": "Volume", "type": "custom", "text": "IV"})).unwrap();
        let before = doc(&s).clone();
        let r = s
            .execute("layout.parents.load", &json!({"base64": file_of(&template()), "name": "Template.designcraft", "conflicts": "rename"}))
            .unwrap();
        assert_eq!(came(&r), ["A-Parent > C-Parent", "B-Section > B-Section"]);
        assert_eq!(r["renamed"], json!([{"from": "A-Parent", "to": "C-Parent"}]));
        assert_eq!(r["replaced"], json!([]));
        assert_eq!(r["sizesDiffer"], false);
        assert_eq!(labels(&s), ["A-Parent", "C-Parent", "B-Section"]);
        let d = doc(&s);
        let (c, b) = (&d.parents[1], &d.parents[2]);
        assert_eq!(b.parent.as_ref().unwrap().based_on, Some(c.id), "B-Section stays based on the loaded A-Parent");
        assert!(d.parents[0].items.is_empty(), "this document's own A-Parent is untouched");

        // The objects, on the Furniture layer, with their colour, style and variable.
        assert_eq!(c.items.len(), 2);
        let furniture = d.layers.iter().find(|l| l.name == "Furniture").expect("the layer comes along").id;
        assert!(c.items.iter().all(|it| it.layer == furniture));
        assert_eq!(c.items[0].fill.swatch, "Brand Teal");
        assert!(d.swatch("Brand Teal").is_some());
        let Content::Text(tf) = &c.items[1].content else { panic!("the folio is a text frame") };
        let story = d.story(tf.story).unwrap();
        assert_eq!(story.frames, [c.items[1].id]);
        let edition = d.variable("Edition").expect("the variable comes along");
        assert_ne!(edition, d.variable("Volume").unwrap());
        assert_eq!(story.text.trim_end_matches('\n'), format!("Folio {}", vars::var_char(edition).unwrap()));
        assert_eq!(story.paras[0].style, "Folio");
        let folio = d.styles.para("Folio").unwrap();
        assert_eq!(folio.chars.fill.as_deref(), Some("Brand Teal"));
        assert!(d.styles.para("Folio Base").is_some(), "the style Folio is based on comes along");

        // One undo step takes it all back.
        s.execute("edit.undo", &json!({})).unwrap();
        assert_eq!(*doc(&s), before);
    }

    /// Replace Parent Pages: the loaded A-Parent takes the place of this document's. Its pages
    /// show the loaded one and their override of the old parent's object becomes an ordinary
    /// object. A parent whose prefix alone is taken (B) comes in under the next free one.
    #[test]
    fn replace_puts_the_loaded_parent_in_the_place_of_the_one_of_the_same_name() {
        let mut s = new_doc(json!({"facingPages": false, "pages": 2}));
        s.execute("frame.create", &json!({"rect": [36, 36, 200, 100], "spread": {"kind": "parent", "index": 0}})).unwrap();
        s.execute("layout.pages.applyParent", &json!({"pages": [0, 1], "parent": "A"})).unwrap();
        let local = s.execute("layout.overrideParentItems", &json!({"page": 0})).unwrap()["ids"][0].as_u64().map(ItemId).unwrap();
        s.execute("layout.parents.new", &json!({"prefix": "B", "name": "Other"})).unwrap();
        let other = parent_id(&s, "B-Other");
        s.execute("layout.parents.options", &json!({"parent": "B", "basedOn": "A"})).unwrap();

        let r = s
            .execute("layout.parents.load", &json!({"base64": file_of(&template()), "name": "Template.designcraft", "conflicts": "replace"}))
            .unwrap();
        assert_eq!(r["replaced"], json!(["A-Parent"]));
        assert_eq!(r["renamed"], json!([{"from": "B-Section", "to": "C-Section"}]));
        assert_eq!(r["detachedOverrides"], 1);
        assert_eq!(labels(&s), ["A-Parent", "B-Other", "C-Section"], "in the old A-Parent's place");
        let d = doc(&s);
        let a = &d.parents[0];
        assert_eq!(a.items.len(), 2, "the template's objects");
        assert_eq!(d.parents[1].id, other);
        for p in [&d.parents[1], &d.parents[2]] {
            assert_eq!(p.parent.as_ref().unwrap().based_on, Some(a.id));
        }
        for i in 0..2 {
            assert_eq!(d.page(i).unwrap().parent, Some(a.id), "page {}", i + 1);
        }
        assert!(d.page(0).unwrap().overridden.is_empty());
        assert_eq!(d.item(local).expect("the override stays").overrides, None, "and is an ordinary object now");
    }

    /// Before loading, the file's parents and what loading them would meet: a parent of the same
    /// name, and another page size.
    #[test]
    fn the_list_shows_conflicts_and_another_page_size() {
        let mut s = new_doc(json!({"preset": "A4", "facingPages": false}));
        let r = s.execute("layout.parents.load.list", &json!({"base64": file_of(&template()), "name": "Template.designcraft"})).unwrap();
        let rows: Vec<_> = r["parents"].as_array().unwrap().iter().map(|p| [&p["label"], &p["basedOn"], &p["clashes"]]).collect();
        assert_eq!(rows, [[&json!("A-Parent"), &json!(null), &json!(true)], [&json!("B-Section"), &json!("A-Parent"), &json!(false)]]);
        assert_eq!((&r["parents"][0]["width"], &r["parents"][0]["pages"]), (&json!(612.0), &json!(1)));
        assert_eq!(r["sizesDiffer"], true);
        let mut empty = template();
        let ids: Vec<u64> = doc(&empty).parents.iter().map(|p| p.id.0).collect();
        for id in ids {
            empty.execute("layout.parents.delete", &json!({"id": id})).unwrap();
        }
        let err = s.execute("layout.parents.load", &json!({"base64": file_of(&empty), "name": "Empty.designcraft"})).unwrap_err();
        assert!(err.to_string().contains("no parent pages"), "{err}");
        assert!(s.execute("layout.parents.load", &json!({"base64": file_of(&template()), "conflicts": "merge"})).is_err());
    }

    /// A document whose variable table is full can't take the template's Edition variable: the
    /// load is refused and changes nothing, rather than its folio naming another variable.
    #[test]
    fn a_full_variable_table_refuses_the_load() {
        let mut s = new_doc(json!({"facingPages": false}));
        for i in doc(&s).text_variables.len()..vars::VAR_MAX {
            s.execute("variables.define", &json!({"name": format!("Variable {i}"), "type": "custom", "text": "x"})).unwrap();
        }
        let before = doc(&s).clone();
        let load = json!({"base64": file_of(&template()), "name": "Template.designcraft", "conflicts": "rename"});
        let err = s.execute("layout.parents.load", &load).unwrap_err();
        assert!(err.to_string().contains("Edition"), "{err}");
        assert_eq!(*doc(&s), before);
    }
}
