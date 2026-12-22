//! Puts flattened pages back into the exported file.
//!
//! craft-prepress writes flattened pages as a new file, without the export's links, bookmarks,
//! named destinations, form fields, layers and structure tree. Only the contents and resources
//! of its pages are taken from it: they replace those of the same pages in the exported file, and
//! everything else stays. The result is written in full, so the replaced contents are gone from
//! it, with a classic cross-reference table and no object streams (which the passes after this one
//! read, and versions below PDF 1.5 need).

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use craft_pdf::cos::{Dict, Document, ObjRef, Object, SaveOptions, Stream, write_full};

/// Pages of a flattened file and the pages of the exported file they replace.
pub(super) struct Source {
    pub file: Vec<u8>,
    /// (page of the exported file, page of `file`), both from 0.
    pub pages: Vec<(usize, usize)>,
}

/// The file with its pages replaced, and what those pages lost.
#[derive(Default)]
pub(super) struct Replaced {
    pub bytes: Vec<u8>,
    /// Pages (from 0) whose contents were tagged: they are no longer in the structure tree.
    pub untagged: Vec<usize>,
    /// Pages (from 0) that showed layers: what they show no longer switches with them.
    pub layered: Vec<usize>,
}

/// Nested direct arrays and dictionaries, and page tree levels, followed in one object.
const MAX_DEPTH: usize = 64;

pub(super) fn replace_pages(pdf: Vec<u8>, sources: Vec<Source>) -> Result<Replaced, String> {
    let mut out = open(pdf)?;
    let targets = pages(&out)?;
    let mut done = Replaced::default();
    let mut replaced = HashSet::new();
    for source in sources {
        let from = open(source.file)?;
        let from_pages = pages(&from)?;
        let mut copy = Copier { from: &from, to: HashMap::new(), todo: Vec::new() };
        for (target, page) in source.pages {
            let (Some(&target_ref), Some(&page_ref)) = (targets.get(target), from_pages.get(page)) else {
                return Err(format!("page {} is missing", target.saturating_add(1)));
            };
            let flat = from.dict(&Object::Ref(page_ref)).ok_or("a flattened page couldn't be read")?;
            let mut dict = out.dict(&Object::Ref(target_ref)).ok_or("an exported page couldn't be read")?;
            if shows_layers(&out, &dict) {
                done.layered.push(target);
            }
            if dict.remove(b"StructParents").is_some() {
                done.untagged.push(target);
            }
            dict.remove(b"Group");
            for key in [b"Contents".as_slice(), b"Resources"] {
                match flat.get(key) {
                    Some(value) => {
                        let value = copy.object(value, &mut out, 0)?;
                        dict.set(key, value);
                    }
                    None => {
                        dict.remove(key);
                    }
                }
            }
            out.set(target_ref, dict);
            replaced.insert(target_ref);
        }
        copy.finish(&mut out)?;
    }
    if !done.untagged.is_empty() {
        untag(&mut out, &replaced);
    }
    done.bytes = save(&out)?;
    Ok(done)
}

pub(super) fn open(pdf: Vec<u8>) -> Result<Document, String> {
    Document::open(Arc::new(pdf)).map_err(|e| e.to_string())
}

/// `doc` written in full: only what is still used, with a classic cross-reference table.
pub(super) fn save(doc: &Document) -> Result<Vec<u8>, String> {
    write_full(doc, &SaveOptions { object_streams: false, ..SaveOptions::default() }).map_err(|e| e.to_string())
}

/// The page objects of `doc`, in order.
fn pages(doc: &Document) -> Result<Vec<ObjRef>, String> {
    fn walk(doc: &Document, node: ObjRef, depth: usize, seen: &mut HashSet<ObjRef>, out: &mut Vec<ObjRef>) {
        if depth > MAX_DEPTH || !seen.insert(node) {
            return;
        }
        let Some(dict) = doc.dict(&Object::Ref(node)) else { return };
        match dict.get(b"Kids").map(|k| doc.resolve(k)) {
            Some(kids) => {
                for kid in kids.as_array().into_iter().flatten().filter_map(Object::as_ref) {
                    walk(doc, kid, depth.saturating_add(1), seen, out);
                }
            }
            None => out.push(node),
        }
    }
    let catalog = doc.root().and_then(|r| doc.dict(&Object::Ref(r))).ok_or("the file has no catalog")?;
    let root = catalog.reference(b"Pages").ok_or("the file has no page tree")?;
    let mut out = Vec::new();
    walk(doc, root, 0, &mut HashSet::new(), &mut out);
    Ok(out)
}

/// Copies objects of `from` into another file under new numbers. Each is copied once, so that
/// pages share fonts and color spaces as they do in `from`.
struct Copier<'a> {
    from: &'a Document,
    to: HashMap<ObjRef, ObjRef>,
    /// Numbered, not yet copied.
    todo: Vec<(ObjRef, ObjRef)>,
}

impl Copier<'_> {
    /// `o` with its references leading into `out`.
    fn object(&mut self, o: &Object, out: &mut Document, depth: usize) -> Result<Object, String> {
        if depth > MAX_DEPTH {
            return Err("a flattened page is nested too deeply".into());
        }
        let deeper = depth.saturating_add(1);
        Ok(match o {
            Object::Ref(r) => {
                let to = match self.to.get(r) {
                    Some(to) => *to,
                    None => {
                        let to = out.add(Object::Null);
                        self.to.insert(*r, to);
                        self.todo.push((*r, to));
                        to
                    }
                };
                Object::Ref(to)
            }
            Object::Array(a) => Object::Array(a.iter().map(|x| self.object(x, out, deeper)).collect::<Result<_, _>>()?),
            Object::Dict(d) => Object::Dict(self.dict(d, out, deeper)?),
            Object::Stream(s) => Object::Stream(Stream { dict: self.dict(&s.dict, out, deeper)?, raw: s.raw.clone() }),
            other => other.clone(),
        })
    }

    fn dict(&mut self, d: &Dict, out: &mut Document, depth: usize) -> Result<Dict, String> {
        d.iter().map(|(k, v)| Ok((k.clone(), self.object(v, out, depth)?))).collect()
    }

    /// Copies everything the copied objects refer to.
    fn finish(mut self, out: &mut Document) -> Result<(), String> {
        while let Some((from, to)) = self.todo.pop() {
            let object = self.from.get(from);
            let copied = self.object(&object, out, 0)?;
            out.set(to, copied);
        }
        Ok(())
    }
}

/// Calls `f` for every dictionary `start` leads to, streams' included, until it returns true.
fn any_dict(doc: &Document, start: &Object, f: &mut dyn FnMut(&Dict) -> bool) -> bool {
    any_object(doc, start, &mut |o| match o {
        Object::Dict(d) => f(d),
        Object::Stream(s) => f(&s.dict),
        _ => false,
    })
}

/// Whether `f` holds for an array, dictionary or stream that `start` is or leads to.
fn any_object(doc: &Document, start: &Object, f: &mut dyn FnMut(&Object) -> bool) -> bool {
    let mut seen = HashSet::new();
    let mut todo = vec![start.clone()];
    while let Some(o) = todo.pop() {
        let dict = match &o {
            Object::Ref(r) => {
                if seen.insert(*r) {
                    todo.push((*doc.get(*r)).clone());
                }
                continue;
            }
            Object::Array(a) => {
                if f(&o) {
                    return true;
                }
                todo.extend(a.iter().filter(|x| holds_objects(x)).cloned());
                continue;
            }
            Object::Dict(d) => d,
            Object::Stream(s) => &s.dict,
            _ => continue,
        };
        if f(&o) {
            return true;
        }
        // Back up to the page or the structure tree is not down into the resources.
        todo.extend(dict.iter().filter(|(k, v)| !matches!(k.as_slice(), b"Parent" | b"P" | b"Pg") && holds_objects(v)).map(|(_, v)| v.clone()));
    }
    false
}

fn holds_objects(o: &Object) -> bool {
    matches!(o, Object::Ref(_) | Object::Array(_) | Object::Dict(_) | Object::Stream(_))
}

/// Whether the contents of `page` use optional content.
fn shows_layers(doc: &Document, page: &Dict) -> bool {
    page.get(b"Resources").is_some_and(|r| any_dict(doc, r, &mut |d| matches!(d.name(b"Type"), Some(b"OCG" | b"OCMD"))))
}

/// The names of the layers the contents of page `page` (from 0) use.
pub(super) fn layer_names(doc: &Document, page: usize) -> Result<Vec<String>, String> {
    let page = *pages(doc)?.get(page).ok_or("the page is missing")?;
    let page = doc.dict(&Object::Ref(page)).ok_or("the page couldn't be read")?;
    let mut names = Vec::new();
    if let Some(resources) = page.get(b"Resources") {
        any_dict(doc, resources, &mut |d| {
            if d.name(b"Type") == Some(b"OCG") {
                names.extend(d.get(b"Name").and_then(|n| match &*doc.resolve(n) {
                    Object::String(name) => Some(name.to_text()),
                    _ => None,
                }));
            }
            false
        });
    }
    Ok(names)
}

/// Removes what the structure tree says about the contents of `pages`, which are gone: marked
/// content references and the pages' entries in the parent tree. References to annotations stay,
/// and so do the elements, with their alternate text.
fn untag(doc: &mut Document, pages: &HashSet<ObjRef>) {
    let on_page = |d: &Dict| d.reference(b"Pg").is_some_and(|p| pages.contains(&p));
    let mut elements = Vec::new();
    for (r, object) in doc.scan_objects() {
        let Some(dict) = object.as_dict() else { continue };
        if dict.contains(b"S") && dict.contains(b"K") && dict.contains(b"P") {
            elements.push((r, dict.clone()));
        }
    }
    for (r, mut element) in elements {
        let own_page = on_page(&element);
        let gone = |k: &Object| match k {
            Object::Int(_) => own_page,
            Object::Dict(d) if d.name(b"Type") == Some(b"MCR") => {
                if d.contains(b"Pg") {
                    on_page(d)
                } else {
                    own_page
                }
            }
            _ => false,
        };
        let kids = element.get(b"K").map(|k| (*doc.resolve(k)).clone());
        let new = match &kids {
            Some(Object::Array(a)) if a.iter().any(&gone) => {
                let kept: Vec<Object> = a.iter().filter(|k| !gone(k)).cloned().collect();
                (!kept.is_empty()).then_some(Object::Array(kept))
            }
            Some(k) if gone(k) => None,
            _ => continue,
        };
        match new {
            Some(kept) => element.set(b"K".to_vec(), kept),
            None => {
                element.remove(b"K");
            }
        }
        doc.set(r, element);
    }
    prune_parent_tree(doc);
}

/// Drops the parent tree entries no page or annotation asks for any more. krilla writes the tree
/// as one node.
fn prune_parent_tree(doc: &mut Document) {
    let mut asked = HashSet::new();
    let mut root = None;
    for (r, object) in doc.scan_objects() {
        let Some(dict) = object.as_dict() else { continue };
        asked.extend(dict.int(b"StructParents").into_iter().chain(dict.int(b"StructParent")));
        if dict.contains(b"ParentTree") {
            root = Some((r, dict.clone()));
        }
    }
    let prune = |doc: &Document, node: &Dict| -> Option<Dict> {
        let nums = doc.resolve(node.get(b"Nums")?);
        let nums = nums.as_array()?;
        let kept: Vec<Object> =
            nums.as_chunks::<2>().0.iter().filter(|[key, _]| key.as_int().is_some_and(|k| asked.contains(&k))).flatten().cloned().collect();
        let mut node = node.clone();
        node.set(b"Nums".to_vec(), Object::Array(kept));
        Some(node)
    };
    let Some(root) = root else { return };
    let tree = root.1.get(b"ParentTree").cloned().unwrap_or(Object::Null);
    match &tree {
        Object::Ref(r) => {
            if let Some(node) = doc.dict(&tree).and_then(|d| prune(doc, &d)) {
                doc.set(*r, node);
            }
        }
        Object::Dict(d) => {
            if let Some(node) = prune(doc, d) {
                let (r, mut root) = root;
                root.set(b"ParentTree".to_vec(), node);
                doc.set(r, root);
            }
        }
        _ => {}
    }
}

/// What [`transparency`] calls a transparency group.
pub(super) const GROUP: &str = "a transparency group";

/// What in `doc` is still transparent, in words, each once.
pub(super) fn transparency(doc: &Document) -> Vec<&'static str> {
    let mut found = Vec::new();
    let mut add = |what| {
        if !found.contains(&what) {
            found.push(what);
        }
    };
    for (_, object) in doc.scan_objects() {
        let mut todo = vec![(*object).clone()];
        while let Some(o) = todo.pop() {
            let dict = match &o {
                Object::Array(a) => {
                    todo.extend(a.iter().filter(|x| matches!(x, Object::Array(_) | Object::Dict(_))).cloned());
                    continue;
                }
                Object::Dict(d) => d,
                Object::Stream(s) => &s.dict,
                _ => continue,
            };
            settings(doc, dict).into_iter().for_each(&mut add);
            if is_transparency_group(doc, dict) {
                add(GROUP);
            }
            todo.extend(dict.iter().map(|(_, v)| v).filter(|v| matches!(v, Object::Array(_) | Object::Dict(_))).cloned());
        }
    }
    found
}

/// Whether anything in `doc` sets overprint.
pub(super) fn overprints(doc: &Document) -> bool {
    let on = |dict: &Dict| [b"OP", b"op"].iter().filter_map(|k| dict.get(*k)).any(|v| matches!(*doc.resolve(v), Object::Bool(true)));
    any_dict(doc, &all_objects(doc), &mut |dict| on(dict))
}

fn all_objects(doc: &Document) -> Object {
    Object::Array(doc.scan_objects().into_iter().map(|(r, _)| Object::Ref(r)).collect())
}

/// Whether the color spaces in `doc`, used or not, name more than `most` spot inks.
pub(super) fn more_spots_than(doc: &Document, most: usize) -> bool {
    let mut names = HashSet::new();
    any_object(doc, &all_objects(doc), &mut |o| {
        let Object::Array(space) = o else { return false };
        let (Some(kind), Some(named)) = (space.first(), space.get(1)) else { return false };
        let named = match (doc.resolve(kind).as_name(), &*doc.resolve(named)) {
            (Some(b"Separation"), name) => vec![name.clone()],
            (Some(b"DeviceN"), Object::Array(all)) => all.to_vec(),
            _ => return false,
        };
        let process: [&[u8]; 6] = [b"Cyan", b"Magenta", b"Yellow", b"Black", b"All", b"None"];
        names.extend(named.iter().filter_map(|n| doc.resolve(n).as_name().filter(|n| !process.contains(n)).map(<[u8]>::to_vec)));
        names.len() > most
    })
}

/// The transparency settings `dict` itself makes, in words.
fn settings(doc: &Document, dict: &Dict) -> Vec<&'static str> {
    let set = |key: &[u8]| dict.get(key).map(|v| doc.resolve(v));
    let mut found = Vec::new();
    if set(b"SMask").is_some_and(|m| matches!(*m, Object::Dict(_) | Object::Stream(_))) || set(b"SMaskInData").is_some_and(|m| m.as_int() != Some(0))
    {
        found.push("a soft mask");
    }
    // `/CA` is also a widget's caption, a string.
    if [b"ca", b"CA"].iter().filter_map(|k| set(*k)).filter_map(|v| v.as_f64()).any(|a| a < 1.0) {
        found.push("an opacity below 100 %");
    }
    if set(b"BM").is_some_and(|m| !is_normal(&m)) {
        found.push("a blend mode");
    }
    found
}

fn is_normal(mode: &Object) -> bool {
    let normal = |n: Option<&[u8]>| matches!(n, Some(b"Normal" | b"Compatible"));
    match mode {
        Object::Null => true,
        Object::Array(a) => normal(a.first().and_then(Object::as_name)),
        other => normal(other.as_name()),
    }
}

fn is_transparency_group(doc: &Document, dict: &Dict) -> bool {
    dict.get(b"Group").and_then(|g| doc.dict(g)).is_some_and(|g| g.name(b"S") == Some(b"Transparency"))
}

/// Makes the transparency groups of pages and forms plain. For a file whose pages have nothing
/// transparent left: a group of opaque, Normal artwork paints the same without being one.
pub(super) fn remove_groups(doc: &mut Document) {
    let grouped: Vec<_> = doc
        .scan_objects()
        .filter(|(_, o)| match &**o {
            Object::Dict(d) => is_transparency_group(doc, d),
            Object::Stream(s) => is_transparency_group(doc, &s.dict),
            _ => false,
        })
        .collect();
    for (r, object) in grouped {
        match (*object).clone() {
            Object::Dict(mut d) => {
                d.remove(b"Group");
                doc.set(r, d);
            }
            Object::Stream(mut s) => {
                s.dict.remove(b"Group");
                doc.set(r, s);
            }
            _ => {}
        }
    }
}

/// Makes plain the forms of placed PDF pages that have nothing transparent in them, and says whether
/// there was one. The writer puts every placed page in an isolated group, in which its overprint
/// can't reach what is under it, and which a flattener has to cut because of that overprint.
pub(super) fn plain_placed_pages(doc: &mut Document) -> Result<bool, String> {
    let mut todo: Vec<Object> = Vec::new();
    for page in pages(doc)? {
        todo.extend(doc.dict(&Object::Ref(page)).and_then(|d| d.get(b"Resources").cloned()));
    }
    let mut seen = HashSet::new();
    let mut plain = Vec::new();
    while let Some(o) = todo.pop() {
        let object = match &o {
            Object::Ref(r) if !seen.insert(*r) => continue,
            Object::Ref(r) => (*doc.get(*r)).clone(),
            _ => o.clone(),
        };
        // Of the forms the pages' own contents use, only a placed page has a matrix. What is in it
        // is the placed file's.
        if let (Object::Ref(r), Object::Stream(s)) = (&o, &object)
            && s.dict.name(b"Subtype") == Some(b"Form")
            && s.dict.contains(b"Matrix")
        {
            let transparent = s.dict.get(b"Resources").is_some_and(|x| any_dict(doc, x, &mut |d| !settings(doc, d).is_empty()));
            if !transparent && is_transparency_group(doc, &s.dict) {
                let mut form = s.clone();
                form.dict.remove(b"Group");
                plain.push((*r, form));
            }
            continue;
        }
        match object {
            Object::Array(a) => todo.extend(a.into_iter().filter(holds_objects)),
            Object::Ref(_) => todo.push(object),
            _ => {
                let dict = object.as_dict().into_iter().flat_map(Dict::iter);
                todo.extend(dict.filter(|(k, v)| !matches!(k.as_slice(), b"Parent" | b"P" | b"Pg") && holds_objects(v)).map(|(_, v)| v.clone()));
            }
        }
    }
    let found = !plain.is_empty();
    for (r, form) in plain {
        doc.set(r, form);
    }
    Ok(found)
}

/// Takes the transparency settings off everything the pages marked in `opaque` use.
pub(super) fn remove_leftovers(doc: &mut Document, opaque: &[bool]) -> Result<(), String> {
    let mut used = HashSet::new();
    for (page, _) in pages(doc)?.into_iter().zip(opaque).filter(|(_, opaque)| **opaque) {
        let mut todo = vec![Object::Ref(page)];
        while let Some(o) = todo.pop() {
            match o {
                Object::Ref(r) => {
                    if used.insert(r) {
                        todo.push((*doc.get(r)).clone());
                    }
                }
                Object::Array(a) => todo.extend(a.into_iter().filter(holds_objects)),
                Object::Dict(_) | Object::Stream(_) => {
                    // Not up to the page tree, nor to annotations, which the page doesn't paint.
                    let up = |k: &[u8]| matches!(k, b"Parent" | b"P" | b"Pg" | b"Annots" | b"StructParent" | b"StructParents");
                    let dict = o.as_dict().into_iter().flat_map(Dict::iter);
                    todo.extend(dict.filter(|(k, v)| !up(k) && holds_objects(v)).map(|(_, v)| v.clone()));
                }
                _ => {}
            }
        }
    }
    for r in used {
        let mut object = (*doc.get(r)).clone();
        if make_opaque(doc, &mut object, 0) {
            doc.set(r, object);
        }
    }
    Ok(())
}

/// Takes the transparency settings off `o` and the arrays and dictionaries in it; whether it had any.
fn make_opaque(doc: &Document, o: &mut Object, depth: usize) -> bool {
    if depth > MAX_DEPTH {
        return false;
    }
    let deeper = depth.saturating_add(1);
    if let Object::Array(a) = o {
        return a.iter_mut().fold(false, |changed, x| make_opaque(doc, x, deeper) | changed);
    }
    let Some(dict) = o.as_dict_mut() else { return false };
    let mut changed = false;
    for key in [b"SMask".as_slice(), b"SMaskInData", b"BM", b"ca", b"CA"] {
        let set = match dict.get(key).map(|v| doc.resolve(v)).as_deref() {
            None => false,
            Some(Object::Dict(_) | Object::Stream(_)) => key == b"SMask",
            Some(v) if key == b"BM" => !is_normal(v),
            Some(v) if key == b"SMaskInData" => v.as_int() != Some(0),
            Some(v) => key != b"SMask" && v.as_f64().is_some_and(|a| a < 1.0),
        };
        if set {
            dict.remove(key);
            changed = true;
        }
    }
    let nested: Vec<Vec<u8>> = dict.iter().filter(|(_, v)| matches!(v, Object::Array(_) | Object::Dict(_))).map(|(k, _)| k.clone()).collect();
    for key in nested {
        changed |= dict.get_mut(&key).is_some_and(|v| make_opaque(doc, v, deeper));
    }
    changed
}
