//! Adding, changing, copying and deleting the items of libraries. None of it is an edit of a document.

use std::sync::Arc;

use designcraft_doc::{Document, ItemId, SpreadRef};
use designcraft_geom::{Affine, Vec2};
use serde_json::{Value, json};

use super::super::content::copies::without_link;
use super::super::edit::{clip_doc, clip_items};
use super::super::file::read_source;
use super::super::snippet_source::{SnippetSource, refused_for};
use super::super::{bad, bool_or, str_param};
use super::content::{Described, NewContent, describe};
use super::store::{ItemKind, LibraryItem, MAX_DESCRIPTION, MAX_NAME, change, chosen, now, picked, picked_one};
use crate::{Result, Session};

/// Why Update Library Item has nothing to do.
const UPDATE_WHAT: &str = "Select one library item and the objects that replace it";

/// `text` as the name of an item: one line, without space around it. `None` when nothing is left.
fn one_line(text: &str) -> Option<String> {
    let line: String = text.trim().chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    Some(line).filter(|line| !line.is_empty())
}

/// The name an item of the objects of `clip` gets unless the user gives one.
fn default_name(clip: &Document) -> String {
    let items = clip.spreads.first().map(|spread| &spread.items);
    let count = items.map_or(0, |items| items.len());
    let Some(first) = items.and_then(|items| items.iter().next()).filter(|_| count == 1) else { return format!("{count} objects") };
    let label = one_line(&first.label).unwrap_or_else(|| first.default_label().trim_matches(['<', '>']).to_string());
    label.chars().take(MAX_NAME).collect()
}

/// The text in parameter `key`, when the call has it.
fn given<'a>(p: &'a Value, key: &str, command: &str) -> Result<Option<&'a str>> {
    match p.get(key).filter(|v| !v.is_null()) {
        None => Ok(None),
        Some(value) => value.as_str().map(Some).ok_or_else(|| bad(command, format!("`{key}` must be text"))),
    }
}

/// Gives `item` the `name`, `description` and `type` of the call, those it has. Answers whether one is new.
fn set_info(item: &mut LibraryItem, p: &Value, command: &str) -> Result<bool> {
    let mut changed = false;
    if let Some(name) = given(p, "name", command)? {
        let name = one_line(name).ok_or_else(|| bad(command, "Enter a name"))?;
        if name.chars().count() > MAX_NAME {
            return Err(bad(command, format!("A name has at most {MAX_NAME} characters")));
        }
        changed |= name != item.name;
        item.name = name;
    }
    if let Some(description) = given(p, "description", command)? {
        if description.chars().count() > MAX_DESCRIPTION {
            return Err(bad(command, format!("A description has at most {MAX_DESCRIPTION} characters")));
        }
        changed |= description != item.description;
        item.description = description.to_string();
    }
    if let Some(kind) = given(p, "type", command)? {
        let kind = ItemKind::from_key(kind).ok_or_else(|| bad(command, "`type` must be geometry, image, text, grouped, page or mixed"))?;
        if kind != item.kind {
            // Back to what the objects are, it follows them again at an update.
            item.kind_set = !describe(&item.snippet).is_ok_and(|found| found.kind == kind);
            item.kind = kind;
            changed = true;
        }
    }
    Ok(changed)
}

/// Refuses `clip` when it lacks some of the `asked` objects: those anchored in text aren't objects of a spread.
fn check_whole(clip: &Document, asked: usize, command: &str) -> Result<()> {
    if clip.spreads.first().is_some_and(|spread| spread.items.len() == asked) {
        return Ok(());
    }
    Err(bad(command, "An object anchored in text can't be stored by itself. Select the frame that has the text"))
}

/// Appends `items` to library `handle`, all or none, and answers the id of each.
fn append(s: &mut Session, handle: u32, items: Vec<LibraryItem>, command: &str) -> Result<Vec<String>> {
    change(s, handle, command, |library| {
        library.check_room(items.len(), command)?;
        let mut ids = Vec::with_capacity(items.len());
        for mut item in items {
            item.id = library.new_item_id();
            ids.push(item.id.clone());
            library.items.push(item);
        }
        Ok((!ids.is_empty(), ids))
    })
}

/// The library a call that adds items names, refused at once when it takes none.
fn target(s: &Session, p: &Value, command: &str) -> Result<u32> {
    let library = chosen(s, p, "library", command)?;
    library.check_writable(command)?;
    library.check_room(1, command)?;
    Ok(library.handle)
}

/// Appends `item` and answers where it is.
fn append_one(s: &mut Session, handle: u32, item: LibraryItem, command: &str) -> Result<Value> {
    let id = append(s, handle, vec![item], command)?.pop();
    let index = s.libraries.get(handle).map(|library| library.items.len().saturating_sub(1));
    Ok(json!({"library": handle, "index": index, "id": id}))
}

/// `r` with `warnings`: the `unlinked` objects that lost their link, then `more`.
fn told(mut r: Value, unlinked: usize, more: &[String]) -> Value {
    let warnings: Vec<String> = without_link(unlinked).into_iter().chain(more.iter().cloned()).collect();
    if !warnings.is_empty() {
        r["warnings"] = json!(warnings);
    }
    r
}

/// `library.add`: the selected objects as one item.
pub(super) fn add(s: &mut Session, p: &Value) -> Result<Value> {
    const ID: &str = "library.add";
    let handle = target(s, p, ID)?;
    let clip = clip_doc(s)?;
    check_whole(&clip, s.doc()?.selection.items.len(), ID)?;
    let name = default_name(&clip);
    let content = NewContent::of(clip, ID)?;
    let unlinked = content.unlinked;
    let mut item = content.into_item(name, now());
    set_info(&mut item, p, ID)?;
    append_one(s, handle, item, ID).map(|r| told(r, unlinked, &[]))
}

/// `library.defaults`: the name and type [`add`] gives the selected objects unless the call has others.
pub(super) fn defaults(s: &mut Session, _: &Value) -> Result<Value> {
    const ID: &str = "library.defaults";
    let clip = clip_doc(s)?;
    check_whole(&clip, s.doc()?.selection.items.len(), ID)?;
    let found = Described::of(&clip).ok_or_else(|| bad(ID, "nothing to store in the library"))?;
    Ok(json!({"name": default_name(&clip), "type": found.kind.key(), "objects": found.objects}))
}

/// The page (0-based) `page` names: a page name, or its number from 0. Without it the selected page, else the page of
/// the selected object, else the first.
fn page_param(s: &Session, p: &Value, command: &str) -> Result<usize> {
    let st = s.doc()?;
    let d = &st.doc;
    let page = match p.get("page").filter(|v| !v.is_null()) {
        None => st.selection.page.or_else(|| d.page_of_item(*st.selection.items.first()?)).or(Some(0)),
        Some(Value::String(name)) => (0..d.page_count()).find(|page| d.page_name(*page) == *name),
        Some(value) => value.as_u64().and_then(|page| usize::try_from(page).ok()),
    };
    let missing = || bad(command, format!("no page {}", p.get("page").map(Value::to_string).unwrap_or_default()));
    page.filter(|page| *page < d.page_count()).ok_or_else(missing)
}

/// The objects of page `page` that show, back to front: those whose centre is on it. Objects of its parent page aren't
/// its own.
fn page_objects(d: &Document, page: usize) -> Vec<ItemId> {
    let Some((spread, on)) = d.page_loc(page) else { return Vec::new() };
    let Some(spread) = d.spreads.get(spread) else { return Vec::new() };
    let Some(area) = spread.pages.get(on).map(|page| page.bounds()) else { return Vec::new() };
    let shows = |layer| d.layer(layer).is_none_or(|layer| layer.visible);
    let items = spread.items.iter().filter(|it| !it.hidden && shows(it.layer) && area.contains(it.bounds().center()));
    items.map(|it| it.id).collect()
}

/// `library.addPage`: the objects of a page as one item, or as one each.
pub(super) fn add_page(s: &mut Session, p: &Value) -> Result<Value> {
    const ID: &str = "library.addPage";
    let handle = target(s, p, ID)?;
    let page = page_param(s, p, ID)?;
    let doc = Arc::clone(&s.doc()?.doc);
    let name = format!("Page {}", doc.page_name(page));
    let objects = page_objects(&doc, page);
    if objects.is_empty() {
        return Ok(json!({"library": handle, "ids": [], "count": 0, "note": format!("{name} has no objects")}));
    }
    let mut items = Vec::new();
    let mut unlinked = 0;
    if bool_or(p, "separate", false) {
        if let Some(library) = s.libraries.get(handle) {
            library.check_room(objects.len(), ID)?;
        }
        for id in &objects {
            let clip = clip_items(&doc, std::slice::from_ref(id), false);
            check_whole(&clip, 1, ID)?;
            let label = default_name(&clip);
            let content = NewContent::of(clip, ID)?;
            unlinked += content.unlinked;
            items.push(content.into_item(label, now()));
        }
    } else {
        let clip = clip_items(&doc, &objects, false);
        check_whole(&clip, objects.len(), ID)?;
        let content = NewContent::of(clip, ID)?;
        unlinked = content.unlinked;
        let mut item = content.into_item(name.chars().take(MAX_NAME).collect(), now());
        item.kind = ItemKind::Page;
        items.push(item);
    }
    let ids = append(s, handle, items, ID)?;
    Ok(told(json!({"library": handle, "count": ids.len(), "ids": ids}), unlinked, &[]))
}

/// `library.addFile`: the objects of a snippet file as one item, named as the file.
pub(super) fn add_file(s: &mut Session, p: &Value) -> Result<Value> {
    const ID: &str = "library.addFile";
    let handle = target(s, p, ID)?;
    let file = read_source(p)?;
    let path = str_param(p, "path").filter(|_| str_param(p, "base64").is_none());
    let snippet = SnippetSource::read(&file.name, &file.bytes, path)
        .map_err(|e| bad(ID, format!("{} is not a snippet: {}", file.name, refused_for(&e).trim_end_matches('.'))))?;
    let mut clip = clip_items(snippet.document(), &snippet.objects(), false);
    // A file of another application can measure from the middle of the spread it goes to. An item is measured from the
    // top left, so it takes the first spread of the open document for that.
    let spread = SpreadRef::Doc(0);
    let from = s.active().map_or_else(|| Arc::clone(snippet.document()), |st| Arc::clone(&st.doc));
    let off = snippet.offset(&from, spread, None).unwrap_or(Vec2::ZERO);
    if off != Vec2::ZERO
        && let Some(spread) = clip.spreads.first_mut()
    {
        for it in &mut Arc::make_mut(spread).items {
            let it = Arc::make_mut(it);
            it.xf = Affine::translate(off) * it.xf;
        }
    }
    let stem = std::path::Path::new(&file.name).file_stem().map(|stem| stem.to_string_lossy().into_owned());
    let name = stem.as_deref().and_then(one_line).map_or_else(|| default_name(&clip), |name| name.chars().take(MAX_NAME).collect());
    let content = NewContent::of(clip, ID)?;
    let unlinked = content.unlinked;
    append_one(s, handle, content.into_item(name, now()), ID).map(|r| told(r, unlinked, snippet.warnings()))
}

/// `library.setInfo`: the name, description and type of an item.
pub(super) fn change_info(s: &mut Session, p: &Value) -> Result<Value> {
    const ID: &str = "library.setInfo";
    let library = chosen(s, p, "library", ID)?;
    let (handle, at) = (library.handle, picked_one(library, p, ID)?);
    let changed = change(s, handle, ID, |library| {
        let Some(item) = library.items.get_mut(at) else { return Ok((false, false)) };
        let changed = set_info(item, p, ID)?;
        if changed {
            item.modified = Some(now());
        }
        Ok((changed, changed))
    })?;
    Ok(json!({"changed": changed}))
}

/// `library.update`: the selected objects in place of those of an item.
pub(super) fn update(s: &mut Session, p: &Value) -> Result<Value> {
    const ID: &str = "library.update";
    let library = chosen(s, p, "library", ID)?;
    library.check_writable(ID)?;
    let selected = s.active().map_or(0, |st| st.selection.items.len());
    if selected == 0 || ["item", "index"].iter().all(|key| p.get(*key).is_none_or(Value::is_null)) {
        return Err(bad(ID, UPDATE_WHAT));
    }
    let (handle, at) = (library.handle, picked_one(library, p, ID)?);
    let clip = clip_doc(s)?;
    check_whole(&clip, selected, ID)?;
    let content = NewContent::of(clip, ID)?;
    let unlinked = content.unlinked;
    let id = change(s, handle, ID, |library| {
        let Some(item) = library.items.get_mut(at) else { return Ok((false, None)) };
        content.replace(item, now());
        Ok((true, Some(item.id.clone())))
    })?;
    Ok(told(json!({"library": handle, "index": at, "id": id}), unlinked, &[]))
}

/// Takes the items at `places` out of `items`.
fn take_out(items: &mut Vec<LibraryItem>, places: &[usize]) {
    let places: std::collections::HashSet<usize> = places.iter().copied().collect();
    let mut at = 0usize;
    items.retain(|_| {
        let keep = !places.contains(&at);
        at += 1;
        keep
    });
}

/// `library.remove`: the named items, all or none.
pub(super) fn remove(s: &mut Session, p: &Value) -> Result<Value> {
    const ID: &str = "library.remove";
    let library = chosen(s, p, "library", ID)?;
    let (handle, places) = (library.handle, picked(library, p, ID)?);
    change(s, handle, ID, |library| {
        take_out(&mut library.items, &places);
        Ok((true, ()))
    })?;
    Ok(json!({"removed": places.len()}))
}

/// `library.copy`: items into another open library, and with `move` out of this one once the other has them.
pub(super) fn copy(s: &mut Session, p: &Value) -> Result<Value> {
    const ID: &str = "library.copy";
    let moves = bool_or(p, "move", false);
    if p.get("to").is_none_or(Value::is_null) {
        return Err(bad(ID, "`to` required: the library that gets the items"));
    }
    let to = chosen(s, p, "to", ID)?;
    let (to, to_name) = (to.handle, to.name());
    let from = chosen(s, p, "from", ID)?;
    if from.handle == to {
        return Err(bad(ID, format!("The items are in {to_name} already")));
    }
    if moves {
        from.check_writable(ID)?;
    }
    let places = picked(from, p, ID)?;
    let (from, from_name) = (from.handle, from.name());
    let source = s.libraries.get(from).map(|library| library.items.as_slice()).unwrap_or_default();
    // In the order they have there, whatever the order of the call.
    let mut sorted = places;
    sorted.sort_unstable();
    let items: Vec<LibraryItem> = sorted.iter().filter_map(|at| source.get(*at).cloned()).collect();
    let copied = append(s, to, items, ID)?;
    if moves {
        change(s, from, ID, |library| {
            take_out(&mut library.items, &sorted);
            Ok((true, ()))
        })
        .map_err(|e| bad(ID, format!("the items were copied but could not be removed from {from_name}: {e}")))?;
    }
    Ok(json!({"library": to, "copied": copied, "moved": moves}))
}
