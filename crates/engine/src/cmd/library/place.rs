//! Items out of a library: into the document, or into a snippet file.

use std::collections::HashMap;
use std::sync::Arc;

use designcraft_doc::{Document, ItemId, SpreadRef, XmlContent};
use designcraft_geom::{Point, Rect};
use serde_json::{Value, json};

use super::super::file::{Copies, Form, Placement, delivered, place_sources, snippet_of};
use super::super::snippet_source::SnippetSource;
use super::super::xml::{CopiedElement, adopt_elements};
use super::super::{bad, spread_param, str_param};
use super::content::source;
use super::store::{chosen, picked, picked_one};
use crate::{Result, Session};

/// The union of what each of `sources` covers.
pub(super) fn union(boxes: impl Iterator<Item = Rect>) -> Option<Rect> {
    boxes.reduce(|a, b| a.union(b))
}

/// The point `x` and `y` name together.
fn point(p: &Value, command: &str) -> Result<Option<Point>> {
    let given = |key: &str| p.get(key).filter(|v| !v.is_null());
    match (given("x"), given("y")) {
        (None, None) => Ok(None),
        (x, y) => match (x.and_then(Value::as_f64), y.and_then(Value::as_f64)) {
            (Some(x), Some(y)) => Ok(Some(Point::new(x, y))),
            _ => Err(bad(command, "`x` and `y` must be numbers and come together")),
        },
    }
}

/// `library.place`: the objects of the named items, as one edit. With `parent` those that stand for structure elements
/// become its children.
pub(super) fn place(s: &mut Session, p: &Value) -> Result<Value> {
    const ID: &str = "library.place";
    let library = chosen(s, p, "library", ID)?;
    let items: Vec<_> = picked(library, p, ID)?.into_iter().filter_map(|at| library.items.get(at)).collect();
    let spread = spread_param(p, ID)?;
    let at = point(p, ID)?;
    let whole = |key: &str| match p.get(key).filter(|v| !v.is_null()) {
        None => Ok(None),
        Some(v) => v.as_u64().map(Some).ok_or_else(|| bad(ID, format!("`{key}` must be a non-negative integer"))),
    };
    let parent = whole("parent")?;
    let child = whole("childIndex")?.map_or(usize::MAX, |index| usize::try_from(index).unwrap_or(usize::MAX));
    if parent.is_some()
        && let Some(plain) = items.iter().find(|item| !item.xml)
    {
        return Err(bad(ID, format!("{} has no XML element to put into the structure", plain.name)));
    }
    if parent.is_some() && matches!(spread, SpreadRef::Parent(_)) {
        return Err(bad(ID, "objects on a parent page have no place in the structure"));
    }
    let sources = items.into_iter().map(|item| source(item, ID)).collect::<Result<Vec<SnippetSource>>>()?;
    let st = s.doc()?;
    // Where each goes by itself, and how far all of them move together.
    let own = sources.iter().map(|source| source.landing(&st.doc, spread, None));
    let own: Vec<Rect> = own.collect::<Option<_>>().ok_or_else(|| bad(ID, "no page to place on"))?;
    let by = at.zip(union(own.iter().copied())).map(|(at, all)| at - all.origin());
    let places: Vec<(&SnippetSource, Placement)> = sources
        .iter()
        .zip(&own)
        .map(|(source, own)| (source, Placement { spread, at: by.map(|by| own.origin() + by), named_layers: false }))
        .collect();
    let mut r = place_sources(s, &places, ID, |d, copies| {
        let Some(parent) = parent else { return Ok(()) };
        let placed = elements(d, &sources, copies);
        adopt_elements(d, placed, parent, child, ID)
    })?;
    let outside = on_pasteboard(&s.doc()?.doc, spread, &s.doc()?.selection.items);
    if outside > 0 {
        r["pasteboard"] = json!(outside);
    }
    Ok(r)
}

/// How many of `ids`, objects on `spread`, touch none of its pages.
fn on_pasteboard(d: &Document, spread: SpreadRef, ids: &[ItemId]) -> usize {
    let pages: Vec<Rect> = d.spread(spread).map(|spread| spread.pages.iter().map(|page| page.bounds()).collect()).unwrap_or_default();
    let touch = |a: &Rect, b: &Rect| a.x0 < b.x1 && b.x0 < a.x1 && a.y0 < b.y1 && b.y0 < a.y1;
    // A line has no area of its own, so a page is looked for a little around it.
    let boxes = ids.iter().filter_map(|id| d.item(*id)).map(|it| it.bounds().inflate(0.01, 0.01));
    boxes.filter(|item| !pages.iter().any(|page| touch(page, item))).count()
}

/// The structure elements of the objects of `sources`, in the order the structure of each has them, for their `copies`
/// in `d`. The elements that hold them there aren't among them.
fn elements(d: &Document, sources: &[SnippetSource], copies: &[Copies]) -> Vec<CopiedElement> {
    let mut out = Vec::new();
    for (source, copy) in sources.iter().zip(copies) {
        let src: &Arc<Document> = source.document();
        let items = copied_items(src, d, &source.objects(), &copy.ids);
        let mut nodes = src.structure();
        nodes.reverse();
        while let Some(mut node) = nodes.pop() {
            nodes.extend(node.children.drain(..).filter(|child| !child.derived).rev());
            let content = match node.content {
                XmlContent::Story { story } => copy.stories.get(&story).map(|story| XmlContent::Story { story: *story }),
                XmlContent::Item { item } => items.get(&item).map(|item| XmlContent::Item { item: *item }),
                XmlContent::None | XmlContent::Unknown => None,
            };
            if let Some(content) = content {
                out.push(CopiedElement { content, tag: node.tag, attrs: node.attrs });
            }
        }
    }
    out
}

/// Each of the objects `from` of `src`, and what is in them, with its copy: a copy has the same objects in the same
/// order as its original.
fn copied_items(src: &Document, d: &Document, from: &[ItemId], to: &[ItemId]) -> HashMap<ItemId, ItemId> {
    let ids = |d: &Document, id: ItemId| {
        let mut ids = Vec::new();
        if let Some(it) = d.item(id) {
            it.walk(&mut |it| ids.push(it.id));
        }
        ids
    };
    from.iter().zip(to).flat_map(|(from, to)| ids(src, *from).into_iter().zip(ids(d, *to))).collect()
}

/// `library.exportItem`: an item as a snippet file.
pub(super) fn export(s: &mut Session, p: &Value) -> Result<Value> {
    const ID: &str = "library.exportItem";
    let library = chosen(s, p, "library", ID)?;
    let at = picked_one(library, p, ID)?;
    let path = str_param(p, "path");
    let form = Form::param(p, path, ID)?;
    let item = library.items.get(at).ok_or_else(|| bad(ID, format!("no item {at}")))?;
    let document = Arc::unwrap_or_clone(Arc::clone(source(item, ID)?.document()));
    delivered(snippet_of(document, form, path)?, path)
}
