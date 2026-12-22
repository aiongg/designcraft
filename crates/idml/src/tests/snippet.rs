use super::*;
use crate::snippet::{SnippetItems, items_from_snippet, snippet_from_items};
use designcraft_doc::{Content, Item, ItemId, StoryId};
use designcraft_geom::{Affine, Point};

fn read(bytes: &[u8]) -> std::result::Result<SnippetItems, String> {
    items_from_snippet(bytes, &|_| None, &|_, _, _| None, &|_, _| {})
}

/// Two facing pages with a rectangle on a layer of its own, a group and a text frame in a style of the document.
fn spread() -> (Document, StoryId) {
    let mut d = Document::new(&NewDocument { pages: 3, facing_pages: true, width: 300.0, height: 400.0, ..Default::default() });
    d.swatches.push(Swatch::color("Brand", Color::rgb(1.0, 0.0, 0.0)));
    let text = d.default_layer();
    let mut art = d.layer(text).unwrap().clone();
    art.id = designcraft_doc::LayerId(d.alloc());
    art.name = "Art".into();
    d.layers.insert(0, art.clone());
    let rectangle = |d: &mut Document, name: &str, r: Rect| {
        let mut it = Item::new(ItemId(d.alloc()), art.id, Shape::Rectangle, shapes::rectangle(r));
        it.name = name.into();
        it.fill = Fill::swatch("Brand");
        it
    };
    let one = rectangle(&mut d, "one", Rect::new(20.0, 30.0, 80.0, 90.0));
    let mut group = Item::new(ItemId(d.alloc()), text, Shape::Group, Default::default());
    group.name = "group".into();
    group.xf = Affine::rotate_about(0.3, Point::new(350.0, 340.0));
    let members = [Rect::new(310.0, 300.0, 330.0, 310.0), Rect::new(400.0, 350.0, 420.0, 390.0)];
    group.content = Content::Group { items: members.iter().map(|r| std::sync::Arc::new(rectangle(&mut d, "member", *r))).collect() };
    d.insert_item(SpreadRef::Doc(1), one, None).unwrap();
    d.insert_item(SpreadRef::Doc(1), group, None).unwrap();
    let mut style = d.styles.paragraph[0].clone();
    style.name = "Heading".into();
    d.styles_mut().paragraph.push(style);
    let heading = ParaFormat { style: "Heading".into(), ..Default::default() };
    let (_, story) = d.add_text_frame(SpreadRef::Doc(1), Rect::new(40.0, 100.0, 200.0, 200.0), text, "Title", heading).unwrap();
    d.spreads.swap(0, 1);
    (d, story)
}

fn positions(d: &Document, moved: (f64, f64)) -> Vec<Rect> {
    d.spreads[0].items.iter().map(|it| it.bounds() + designcraft_geom::Vec2::new(moved.0, moved.1)).collect()
}

fn assert_near(a: &[Rect], b: &[Rect]) {
    assert_eq!(a.len(), b.len());
    for (a, b) in a.iter().zip(b) {
        let off = [a.x0 - b.x0, a.y0 - b.y0, a.x1 - b.x1, a.y1 - b.y1];
        assert!(off.iter().all(|v| v.abs() < 0.01), "{a:?} and {b:?}");
    }
}

#[test]
fn a_snippet_keeps_the_objects_where_they_were_with_what_they_use() {
    let (d, story) = spread();
    let (file, warnings) = snippet_from_items(&d, &ExportOptions::default()).unwrap();
    assert_eq!(warnings, Vec::<String>::new());
    let back = read(&file).unwrap();
    let r = &back.imported.document;
    assert!(back.layered && !back.from_origin);
    assert_near(&positions(r, (0.0, 0.0)), &positions(&d, (0.0, 0.0)));
    let names = |d: &Document| -> Vec<(String, String)> {
        d.spreads[0].items.iter().map(|it| (it.name.clone(), d.layer(it.layer).unwrap().name.clone())).collect()
    };
    assert_eq!(names(r), names(&d));
    assert_eq!(r.spreads[0].items.iter().map(|it| it.children().len()).max(), Some(2));
    let text = r.stories.values().next().unwrap();
    assert_eq!((&text.text, &text.paras[0].style), (&d.story(story).unwrap().text, &"Heading".to_string()));
    assert_eq!(r.swatch("Brand").map(|s| &s.value), d.swatch("Brand").map(|s| &s.value));

    // Without the label, as other apps write it, the objects are measured from the origin of the spread.
    let plain = String::from_utf8(file).unwrap().replace("designcraft.snippetOrigin", "other");
    let plain = read(plain.as_bytes()).unwrap();
    assert!(plain.from_origin);
    assert_near(&positions(&plain.imported.document, spread_origin(&d.spreads[0], true)), &positions(&d, (0.0, 0.0)));
}

#[test]
fn a_snippet_without_spread_layers_or_a_usable_origin_is_read() {
    let file = |body: &str| format!("<?aid SnippetType=\"PageItem\"?><Document>{body}</Document>").into_bytes();
    let label = |value: &str| format!(r#"<Properties><Label><KeyValuePair Key="designcraft.snippetOrigin" Value="{value}"/></Label></Properties>"#);
    let empty = read(&file("")).unwrap();
    assert!(empty.imported.document.spreads[0].items.is_empty() && !empty.layered);
    let oval = r#"<Spread Self="s"><Oval Self="o" ItemTransform="1 0 0 1 5 5"/></Spread>"#;
    for value in ["", "1", "NaN 1", "1 inf", "1e300 0", "1 2 3"] {
        assert!(read(&file(&format!("{}{oval}", label(value)))).unwrap().from_origin, "{value:?}");
    }
    let two = read(&file(&format!("{}{oval}{oval}", label("10 20")))).unwrap();
    assert!(!two.from_origin);
    let at: Vec<Point> = two.imported.document.spreads[0].items.iter().map(|it| it.xf * Point::ZERO).collect();
    assert_eq!(at, [Point::new(15.0, 25.0); 2], "the objects of every spread, moved once");
}
