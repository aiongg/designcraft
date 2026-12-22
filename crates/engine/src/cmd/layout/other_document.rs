//! Pages to and from another open document: the pages (size, margins, columns, guides) with their
//! objects and what those need there: stories, graphics, swatches, styles, layers and parents.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::Path;
use std::sync::Arc;

use designcraft_doc::{
    AssetId, CharAttrs, Content, Document, FollowGroup, Item, ItemId, LayerId, Page, PageId, ParaAttrs, SpreadId, SpreadRef, Story, StoryId, StyleKind,
    Styles,
};
use designcraft_doc::vars::{TextVariable, VarKind};
use designcraft_geom::Vec2;

use super::incoming_parents::{Clash, Plan, bring};
use super::registry::{distinct_pages, named_pages};
use super::{CommandSpec, Result, Session, Value, bad, cmd, json};
use crate::cmd::load_styles::{
    adopt_cjk, carry_export_tag, cell_stroke_styles, named_stroke, para_char_styles, para_refs, para_stroke_styles, table_stroke_styles,
};
use crate::cmd::object::CopiedFieldNames;

const MOVE: &str = "layout.pages.moveToDocument";
const COPY: &str = "layout.pages.copyFromDocument";

pub(super) fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            noundo "layout.pages.moveToDocument",
            "Move Pages to Document…",
            ["Layout", "Pages"],
            None,
            "{pages: [0-based page indices] | 1-based range string (\"1-3, 5\", \"all\"), pageNumbering?: absolute|section (how a string `pages` names pages: absolute, the default, by position; section, by the names the page box shows), document: index of the open document they go to (not this one), before?: 0-based page index of that document (0: at the start), after?: 0-based page index of that document (neither: at the end), deleteAfterMoving?: bool (default true; false copies them)} → {document, page: the first of them there (0-based), pages: how many, links: {missing: [{asset, name}], modified: [{asset, name}]} (of the graphics that came along, as `links.summary` has them), droppedActions?: button actions the copies lost because what they act on stayed in this document, warnings?: [the shortcuts of incoming cell and table styles that were not kept]} — with their objects, and the styles, swatches, text variables, lists, stroke styles, conditions, composite fonts, mojikumi tables, graphics, layers and parents those and their styles use that the other document lacks (one of the same name there is used as it is, and so is a copy that was made there of the same parent before, whatever it is called now; an incoming cell or table style loses a shortcut that is not a valid chord, or that a style there or an earlier incoming style holds); an undo step in each document",
            has_other_document,
            move_to_document
        ),
        cmd!(
            "layout.pages.copyFromDocument",
            "Copy Pages from Document",
            [],
            None,
            "{document: index of the open document they come from (not this one), pages: [0-based page indices of that document] | 1-based range string, pageNumbering?: absolute|section (as `layout.pages.moveToDocument`), before?: 0-based page index (0: at the start), after?: 0-based page index (neither: at the end)} → {page: the first copy (0-based), pages: how many, links, droppedActions?: as `layout.pages.moveToDocument`, warnings?: [the shortcuts of incoming cell and table styles that were not kept]} — as `layout.pages.moveToDocument` brings them",
            has_other_document,
            copy_from_document
        ),
    ]
}

pub(super) fn has_other_document(s: &Session) -> std::result::Result<(), String> {
    match s.documents().len() {
        0 => Err("no document".into()),
        1 => Err("open another document".into()),
        _ => Ok(()),
    }
}

/// The `document` parameter: another open document than the active one. `here` is the command that does the same within
/// one document.
pub(super) fn other_document(id: &str, s: &Session, p: &Value, here: &str) -> Result<usize> {
    let i = p.get("document").and_then(Value::as_u64).ok_or_else(|| bad(id, "`document` is the index of an open document"))?;
    let i = usize::try_from(i).unwrap_or(usize::MAX);
    if i >= s.documents().len() {
        return Err(bad(id, format!("no open document {i} (there are {})", s.documents().len())));
    }
    if Some(i) == s.active_index() {
        return Err(bad(id, format!("`document` names this document: use {here}")));
    }
    Ok(i)
}

/// Where in a document of `count` pages the pages go: the gap before `before`, after `after`, or
/// at the end.
fn insert_at(id: &str, count: usize, p: &Value) -> Result<usize> {
    let index = |key: &str, max: usize| -> Result<Option<usize>> {
        let Some(v) = p.get(key).filter(|v| !v.is_null()) else { return Ok(None) };
        v.as_u64()
            .and_then(|u| usize::try_from(u).ok())
            .filter(|&i| i <= max)
            .map(Some)
            .ok_or_else(|| bad(id, format!("`{key}` must be a page index 0..={max} of the document the pages go to, not {v}")))
    };
    match (index("before", count)?, index("after", count.saturating_sub(1))?) {
        (Some(_), Some(_)) => Err(bad(id, "give `before` or `after`, not both")),
        (Some(b), None) => Ok(b),
        (None, Some(a)) => Ok(a.saturating_add(1)),
        (None, None) => Ok(count),
    }
}

fn move_to_document(s: &mut Session, p: &Value) -> Result<Value> {
    let from = s.active_index().ok_or_else(|| bad(MOVE, "no document"))?;
    let to = other_document(MOVE, s, p, "layout.pages.move")?;
    let count = s.doc()?.doc.page_count();
    let pages = named_pages(MOVE, &s.doc()?.doc, p)?;
    if pages.is_empty() {
        return Err(bad(MOVE, "`pages` names no page"));
    }
    let delete = delete_param(MOVE, p)?.unwrap_or(true);
    if delete && distinct_pages(&pages) >= count {
        return Err(bad(MOVE, "a document keeps at least one page: leave one here, or copy the pages (deleteAfterMoving: false)"));
    }
    // Refused here, or the other document would keep the copies.
    if delete {
        s.doc()?.doc.check_delete_pages(&pages).map_err(|e| bad(MOVE, e.to_string()))?;
    }
    no_change_in_progress(MOVE, s, to)?;
    let dest_count = s.documents().get(to).map_or(0, |st| st.doc.page_count());
    let at = insert_at(MOVE, dest_count, p)?;
    let copy = json!({"document": from, "pages": pages, "before": at});
    let delete = delete.then(|| ("layout.pages.delete", json!({"pages": pages})));
    let copied = copy_across(s, MOVE, "pages", to, (COPY, copy), delete)?;
    let mut out = json!({"document": to, "page": copied["page"], "pages": copied["pages"]});
    if let Some(n) = copied.get("droppedActions") {
        out["droppedActions"] = n.clone();
    }
    if let Some(w) = copied.get("warnings") {
        out["warnings"] = w.clone();
    }
    out["links"] = copied["links"].clone();
    Ok(out)
}

/// The `deleteAfterMoving` parameter.
pub(super) fn delete_param(id: &str, p: &Value) -> Result<Option<bool>> {
    match p.get("deleteAfterMoving") {
        None | Some(Value::Null) => Ok(None),
        Some(v) => v.as_bool().map(Some).ok_or_else(|| bad(id, format!("`deleteAfterMoving` is true or false, not {v}"))),
    }
}

/// Refuses while this document or the open document `other` shows a preview: a copy of a previewed state would outlive the
/// preview, and a cancelled preview would take the copy or the deletion back with it.
pub(super) fn no_change_in_progress(id: &str, s: &Session, other: usize) -> Result<()> {
    if s.doc()?.interaction.is_some() {
        return Err(bad(id, "this document has a change in progress: finish or cancel it first"));
    }
    if s.documents().get(other).is_some_and(|st| st.interaction.is_some()) {
        return Err(bad(id, "the other document has a change in progress: finish or cancel it first"));
    }
    Ok(())
}

/// Runs `copy`, a command and its parameters, in the open document `to`, which copies `what` from this one, and then `delete`
/// here: an undo step in each document. Returns what `copy` did.
pub(super) fn copy_across(
    s: &mut Session,
    id: &str,
    what: &str,
    to: usize,
    copy: (&str, Value),
    delete: Option<(&str, Value)>,
) -> Result<Value> {
    let from = s.active_index().ok_or_else(|| bad(id, "no document"))?;
    // Only the command that asked stays in the journal, so a replay of it copies once.
    let journal = s.journal.len();
    // Switching documents empties the place cursor and the find scope of this one: they come back.
    let (loaded, queue, find) = (s.loaded.take(), std::mem::take(&mut s.loaded_queue), s.find_context.take());
    let placing = s.tool_id() == "placeGun";
    s.set_active(to);
    let copied = s.execute(copy.0, &copy.1);
    s.set_active(from);
    (s.loaded, s.loaded_queue, s.find_context) = (loaded, queue, find);
    if placing {
        s.set_tool("placeGun");
    }
    let done = copied.and_then(|copied| {
        if let Some((command, params)) = &delete
            && let Err(e) = s.execute(command, params)
        {
            return Err(bad(id, format!("the {what} were copied to the other document but not deleted here: {e}")));
        }
        Ok(copied)
    });
    s.journal.truncate(journal);
    done
}

fn copy_from_document(s: &mut Session, p: &Value) -> Result<Value> {
    let from = other_document(COPY, s, p, "layout.pages.duplicateSpread")?;
    let src = s.documents().get(from).map(|st| st.doc.clone()).ok_or_else(|| bad(COPY, "no such document"))?;
    let pages = named_pages(COPY, &src, p)?;
    if pages.is_empty() {
        return Err(bad(COPY, "`pages` names no page"));
    }
    let at = insert_at(COPY, s.doc()?.doc.page_count(), p)?;
    no_change_in_progress(COPY, s, from)?;
    let title = s.documents().get(from).map(crate::DocState::title);
    let (there, here) = (s.documents().get(from).and_then(|st| st.path.clone()), s.doc()?.path.clone());
    let source = crate::cmd::object::CopySource::other(&src, there.as_deref(), here.as_deref());
    let mut src = Arc::unwrap_or_clone(src);
    crate::cmd::native_links::rebase(&mut src, there.as_deref().map(Path::new), here.as_deref().map(Path::new));
    let had: BTreeSet<AssetId> = s.doc()?.doc.assets.keys().copied().collect();
    let mut done = s.edit(|d, _| {
        let mut op = CopiedFieldNames::from_source(source);
        let (page, warnings) = copy_pages(d, (src, title.as_deref()), &pages, at, &mut op)?;
        let mut out = crate::cmd::object::with_dropped_actions(json!({"page": page, "pages": distinct_pages(&pages)}), &op);
        // Only when a shortcut was not kept.
        if !warnings.is_empty() {
            out["warnings"] = json!(warnings);
        }
        Ok(out)
    })?;
    let came: BTreeSet<AssetId> = s.doc()?.doc.assets.keys().copied().filter(|id| !had.contains(id)).collect();
    done["links"] = crate::cmd::links::summary_of(s, &came)?;
    Ok(done)
}

/// Copy pages `pages` of `src` (in their order) into `d` before its page `at`, with the objects on
/// them and what those need; returns the index of the first copy and a sentence for each shortcut
/// of an incoming style that was not kept. `source` is `src`'s name for the parents that come along
/// ([`Plan::new`]). `op` names `src` for the copies' button actions and
/// counts the ones they lost.
fn copy_pages(
    d: &mut Document,
    (mut src, source): (Document, Option<&str>),
    pages: &[usize],
    at: usize,
    op: &mut CopiedFieldNames,
) -> Result<(usize, Vec<String>)> {
    let mut pages = pages.to_vec();
    pages.sort_unstable();
    pages.dedup();
    if let Some(&gone) = pages.iter().find(|&&p| p >= src.page_count()) {
        return Err(bad(COPY, format!("no page {gone} in that document")));
    }
    src.fix_parent_bases();
    let before = d.styles.clone();
    let of_pages: Vec<SpreadId> = pages.iter().filter_map(|&abs| src.page(abs)?.parent).collect();
    let plan = Plan::new(d, &src, source, of_pages, Clash::Use);
    let used = adopt_layers(d, &mut src, &pages, &plan.ids());
    let variables = crate::cmd::variables::adopt(d, &mut src, &used, COPY)?;
    let src = &src;
    // One operation for the parents and the pages, so a button on one can name an object on the other.
    let mut brought = bring(d, src, &plan, op)?;
    let (parents, parent_items) = (&brought.parents, &brought.items);

    // The pages, in their order and together, with the size, margins and columns they had.
    let owners = d.page_owners();
    let copies: Vec<(usize, PageId)> = pages.iter().copied().zip(d.insert_pages_owned(&owners, at.checked_sub(1), pages.len(), None)?).collect();
    if copies.len() != pages.len() {
        return Err(bad(COPY, "inserting a page failed"));
    }
    d.group_copies(&owners, &src.copy_groups(&copies));
    // A hidden spread that goes with all its pages stays hidden; single pages of one are shown.
    let whole = |abs: usize| {
        let Some((si, pi)) = src.page_loc(abs) else { return false };
        let first = abs.saturating_sub(pi);
        src.spreads.get(si).is_some_and(|sp| sp.hidden && (first..first.saturating_add(sp.pages.len())).all(|p| pages.binary_search(&p).is_ok()))
    };
    let hidden: std::collections::HashSet<PageId> = copies.iter().filter(|(abs, _)| whole(*abs)).map(|(_, id)| *id).collect();
    d.hide_pages(&owners, &d.pages().filter(|(_, _, pg)| hidden.contains(&pg.id)).map(|(abs, _, _)| abs).collect::<Vec<_>>());
    for &(abs, id) in &copies {
        let Some(from) = src.page(abs) else { continue };
        // The other pages of its spread keep their objects and guides when its width changes.
        if let Some((si, pi)) = page_loc_by_id(d, id) {
            // A new page has no rule yet, and no objects: it takes both below.
            let mut follow = super::pages::Follow { before: None, rules: &mut crate::cmd::liquid::Adaptation::new(false) };
            super::pages::resize_spread_page(d, SpreadRef::Doc(si), pi, (Some(from.width), Some(from.height)), 0, &owners, &mut follow);
        }
        let Some((si, pi)) = page_loc_by_id(d, id) else { continue };
        let pg = &mut Arc::make_mut(&mut d.spreads[si]).pages[pi];
        *pg = Page {
            id: pg.id,
            x: pg.x,
            side: pg.side,
            columns: pg.columns_from(from),
            parent: from.parent.and_then(|id| parents.get(&id).copied()),
            overridden: from.overridden.iter().filter_map(|i| parent_items.get(i).copied()).collect(),
            guides: Vec::new(),
            ..from.clone()
        };
    }
    // A page that follows its parent's margins and columns takes the ones of the parent it has here.
    d.sync_parent_margins();
    // Guides and objects once every copy has its final place on its spread.
    let (mut placed, mut follows) = (Vec::new(), Vec::new());
    for &(abs, id) in &copies {
        let (Some((ssi, spi)), Some((si, pi))) = (src.page_loc(abs), page_loc_by_id(d, id)) else { continue };
        let (Some(from_sp), Some(from)) = (src.spreads.get(ssi), src.page(abs)) else { continue };
        let sp = Arc::make_mut(&mut d.spreads[si]);
        let pg = &mut sp.pages[pi];
        let dx = pg.x - from.x;
        pg.guides = from.guides.clone();
        for g in pg.guides.iter_mut().filter(|g| g.orientation == designcraft_doc::Orientation::Vertical) {
            g.position += dx;
        }
        for it in from_sp.items.iter().filter(|it| from_sp.page_at_x(it.bounds().center().x) == Some(spi)) {
            placed.push((it.id, SpreadRef::Doc(si), Vec2::new(dx, 0.0)));
            follows.push(it.follows.is_some());
        }
    }
    let (new, page_stories) = crate::cmd::object::duplicate_from_other_with_story_map(d, src, &placed, op)?;
    // Cross-references between the pages' text and the parents' follow the copies.
    let stories = std::mem::take(&mut brought.stories).into_iter().chain(page_stories).collect();
    crate::cmd::object::retarget_copied_xrefs(d, src, &stories);
    // A local copy of a parent object follows the copied parent's object, or none.
    for id in &new {
        if let Some(it) = d.item_mut(*id) {
            walk_mut(it, &mut |i| i.retarget_override(i.overrides.and_then(|o| parent_items.get(&o).copied())), 0);
        }
    }
    // A copy on the other side of the spine shows the other page of its parent.
    d.relink_primary_frames();
    // The copies of overrides that follow their parent items, by the originals' ids.
    let following: Vec<(ItemId, ItemId)> = if new.len() == placed.len() {
        placed.iter().zip(&new).zip(&follows).filter(|(_, on)| **on).map(|((from, copy), _)| (from.0, *copy)).collect()
    } else {
        Vec::new()
    };
    let mut roots = new;
    roots.extend(brought.objects(d));
    let dropped = adopt_styles(d, src, &before, (&roots, &variables), COPY)?;
    // Placed files have other ids here, so the hashes are taken again.
    for (from, copy) in following {
        let (Some(was), Some(copy)) = (src.override_copy(from), d.override_copy(copy)) else { continue };
        d.follow(&copy, FollowGroup::ALL.into_iter().filter(|group| src.follows(&was, *group)));
    }
    let first = copies
        .first()
        .and_then(|(_, id)| d.pages().find(|(_, _, pg)| pg.id == *id).map(|(abs, _, _)| abs))
        .ok_or_else(|| bad(COPY, "inserting a page failed"))?;
    Ok((first, dropped))
}

/// Change `it` and its members, down to [`MAX_DEPTH`] groups.
pub(super) fn walk_mut(it: &mut Item, f: &mut impl FnMut(&mut Item), depth: usize) {
    f(it);
    if depth >= MAX_DEPTH {
        return;
    }
    for c in it.children_mut().into_iter().flatten() {
        walk_mut(Arc::make_mut(c), f, depth + 1);
    }
}

/// The spread and the place in it of page `id` of `d`.
pub(super) fn page_loc_by_id(d: &Document, id: PageId) -> Option<(usize, usize)> {
    d.spreads.iter().enumerate().find_map(|(si, sp)| sp.pages.iter().position(|pg| pg.id == id).map(|pi| (si, pi)))
}

/// Point the objects of `src` that are copied into `d` (on the spreads of `pages`, on the parents
/// `parents`, and anchored in their text) at the layer of their layer's name in `d`, adding the
/// layers they use that `d` has none of that name for (above its own, in `src`'s order). Returns
/// the stories of those objects.
pub(super) fn adopt_layers(d: &mut Document, src: &mut Document, pages: &[usize], parents: &[SpreadId]) -> HashSet<StoryId> {
    let theirs = src.layers.clone();
    let mut map: HashMap<LayerId, LayerId> = HashMap::new();
    let mut added: Vec<(usize, designcraft_doc::Layer)> = Vec::new();
    let fallback = d.default_layer();
    let mut layer_of = |l: LayerId, d: &mut Document| -> LayerId {
        if let Some(m) = map.get(&l) {
            return *m;
        }
        let Some((k, layer)) = theirs.iter().enumerate().find(|(_, x)| x.id == l) else { return fallback };
        let m = match d.layers.iter().find(|m| m.name == layer.name) {
            Some(m) => m.id,
            None => {
                let id = LayerId(d.alloc());
                added.push((k, designcraft_doc::Layer { id, ..layer.clone() }));
                id
            }
        };
        map.insert(l, m);
        m
    };
    let mut on_pages: HashMap<usize, BTreeSet<usize>> = HashMap::new();
    for loc in pages.iter().filter_map(|&p| src.page_loc(p)) {
        on_pages.entry(loc.0).or_default().insert(loc.1);
    }
    let parents: Vec<usize> = parents.iter().filter_map(|id| src.parent_index(*id)).collect();
    // The guides of those pages and of the parents' pages follow their layers too; a guide on no
    // layer of `src` stays on none.
    let mut guides = |gs: &mut [designcraft_doc::Guide], d: &mut Document| {
        for g in gs {
            g.layer = g.layer.filter(|l| theirs.iter().any(|x| x.id == *l)).map(|l| layer_of(l, d));
        }
    };
    for (si, pis) in &on_pages {
        let Some(sp) = src.spreads.get_mut(*si) else { continue };
        for pg in Arc::make_mut(sp).pages.iter_mut().enumerate().filter(|(pi, _)| pis.contains(pi)).map(|(_, pg)| pg) {
            guides(&mut pg.guides, d);
        }
    }
    for &k in &parents {
        let Some(sp) = src.parents.get_mut(k) else { continue };
        for pg in &mut Arc::make_mut(sp).pages {
            guides(&mut pg.guides, d);
        }
    }
    let mut stories: Vec<StoryId> = Vec::new();
    let mut remap = |it: &mut Item, d: &mut Document, stories: &mut Vec<StoryId>| {
        walk_mut(
            it,
            &mut |i| {
                i.layer = layer_of(i.layer, d);
                if let Content::Text(tf) = &i.content {
                    stories.push(tf.story);
                }
            },
            0,
        );
    };
    // The objects on those pages (each on the page its centre is over), and all of the parents'.
    for (si, pis) in &on_pages {
        let Some(sp) = src.spreads.get_mut(*si) else { continue };
        let sp = Arc::make_mut(sp);
        let copied: Vec<bool> = sp.items.iter().map(|it| sp.page_at_x(it.bounds().center().x).is_some_and(|pi| pis.contains(&pi))).collect();
        for (it, copied) in sp.items.iter_mut().zip(copied) {
            if copied {
                remap(Arc::make_mut(it), d, &mut stories);
            }
        }
    }
    for k in parents {
        let Some(sp) = src.parents.get_mut(k) else { continue };
        for it in &mut Arc::make_mut(sp).items {
            remap(Arc::make_mut(it), d, &mut stories);
        }
    }
    let mut seen: HashSet<StoryId> = HashSet::new();
    while let Some(sid) = stories.pop() {
        if !seen.insert(sid) {
            continue;
        }
        let Some(st) = src.story_mut(sid) else { continue };
        let mut found = Vec::new();
        story_items_mut(st, &mut |it| remap(it, d, &mut found), 0);
        stories.extend(found);
    }
    added.sort_by_key(|(k, _)| *k);
    d.layers.splice(0..0, added.into_iter().map(|(_, l)| l));
    seen
}

/// Change the objects anchored in `st`, in its tables and in its notes, down to [`MAX_DEPTH`] levels.
fn story_items_mut(st: &mut Story, f: &mut impl FnMut(&mut Item), depth: usize) {
    for o in &mut st.objects {
        f(&mut Arc::make_mut(o).item);
    }
    if depth >= MAX_DEPTH {
        return;
    }
    for t in st.tables.values_mut() {
        for c in &mut Arc::make_mut(t).cells {
            story_items_mut(&mut c.text, f, depth + 1);
        }
    }
    for n in st.notes.iter_mut().chain(st.endnotes.iter_mut()) {
        story_items_mut(&mut Arc::make_mut(n).text, f, depth + 1);
    }
}

/// The styles the objects `roots` of `d` (copied from `src`) use, with their text, tables and
/// anchored objects: the ones `d` has no style of that name for come from `src`. So do the ones the
/// text variables `variables`, which came with the text, look for. `before` is `d`'s styles before
/// the first object was copied: copying objects brings their paragraph and character styles, but
/// little of what those name. Every style that is new since `before` brings what it names (other
/// styles, swatches, numbered lists, stroke styles, conditions, composite fonts and mojikumi tables)
/// and its export tag. The text and the objects bring what they name themselves. `command` is the
/// one to name in a refusal. Returns a sentence for each shortcut of an incoming cell or table style
/// that was not kept.
pub(super) fn adopt_styles(
    d: &mut Document,
    src: &Document,
    before: &Styles,
    (roots, variables): (&[ItemId], &[TextVariable]),
    command: &str,
) -> Result<Vec<String>> {
    let mut used = UsedStyles::default();
    for v in variables {
        if let VarKind::RunningHeader { style, character, .. } = &v.kind {
            (if *character { &mut used.character } else { &mut used.paragraph }).insert(style.clone());
        }
    }
    let mut stories: Vec<StoryId> = Vec::new();
    for id in roots {
        if let Some(it) = d.item(*id) {
            used.item(it, &mut stories);
        }
    }
    let mut seen: HashSet<StoryId> = HashSet::new();
    while let Some(sid) = stories.pop() {
        if !seen.insert(sid) {
            continue;
        }
        if let Some(st) = d.story(sid) {
            used.story(st, &mut stories, 0);
        }
    }
    let theirs = &src.styles;
    let mut styles = (*d.styles).clone();
    // Object styles, then table and cell styles, with their bases; the paragraph styles they name
    // join the text's.
    let mut todo: Vec<String> = used.object.drain().collect();
    let mut done = HashSet::new();
    while let Some(name) = todo.pop() {
        if !done.insert(name.clone()) || styles.object_style(&name).is_some() {
            continue;
        }
        let Some(o) = theirs.object_style(&name) else { continue };
        todo.extend(o.based_on.iter().cloned());
        used.paragraph.extend(o.paragraph_style.iter().cloned());
        styles.object.push(o.clone());
    }
    // The table and cell styles that come in, which keep their shortcuts only where no style here holds the chord.
    let mut claiming = Vec::new();
    let mut todo: Vec<String> = used.table.drain().collect();
    while let Some(name) = todo.pop() {
        if styles.table.iter().any(|t| t.name == name) {
            continue;
        }
        let Some(t) = theirs.table.iter().find(|t| t.name == name) else { continue };
        todo.extend(t.based_on.iter().cloned());
        used.cell.extend([&t.header, &t.body, &t.footer, &t.left_column, &t.right_column].into_iter().flatten().cloned());
        claiming.push((StyleKind::Table, t.name.clone()));
        styles.table.push(t.clone());
    }
    let mut todo: Vec<String> = used.cell.drain().collect();
    while let Some(name) = todo.pop() {
        if styles.cell.iter().any(|c| c.name == name) {
            continue;
        }
        let Some(c) = theirs.cell.iter().find(|c| c.name == name) else { continue };
        todo.extend(c.based_on.iter().cloned());
        used.paragraph.extend(c.paragraph_style.iter().cloned());
        claiming.push((StyleKind::Cell, c.name.clone()));
        styles.cell.push(c.clone());
    }
    let dropped = crate::cmd::style::drop_taken_shortcuts(&mut styles, &claiming);
    if styles != *d.styles {
        *d.styles_mut() = styles;
    }
    // The styles the new ones name come in too, so what is new is read again for the rest.
    used.new_styles(&d.styles, before);
    let paragraph: Vec<String> = used.paragraph.iter().cloned().collect();
    let character: Vec<String> = used.character.iter().cloned().collect();
    crate::cmd::load_styles::adopt_used(d, src, &paragraph, &character, &[], &[], command)?;
    used.new_styles(&d.styles, before);

    let mut styles = (*d.styles).clone();
    adopt_cjk(&mut styles, theirs, &used.fonts, &used.mojikumi);
    for kind in [StyleKind::Paragraph, StyleKind::Character, StyleKind::Object, StyleKind::Cell, StyleKind::Table] {
        for name in d.styles.names(kind).into_iter().filter(|n| !before.has(kind, n)) {
            carry_export_tag(theirs, &mut styles, kind, name, name);
        }
    }
    if styles != *d.styles {
        *d.styles_mut() = styles;
    }
    d.adopt_style_swatches(src, before);
    for s in src.stroke_styles.iter().filter(|s| used.strokes.contains(&s.name)) {
        if !d.stroke_styles.iter().any(|x| x.name == s.name) {
            d.stroke_styles.push(s.clone());
        }
    }
    for l in src.settings.lists.iter().filter(|l| used.lists.contains(&l.name)) {
        if !d.settings.lists.iter().any(|x| x.name == l.name) {
            d.settings.lists.push(l.clone());
        }
    }
    adopt_conditions(d, src, &used.conditions);
    Ok(dropped)
}

/// The conditions `names` that `src` defines and `d` does not, with their visibility: text under
/// them stays hidden where it is hidden in `src`.
fn adopt_conditions(d: &mut Document, src: &Document, names: &BTreeSet<String>) {
    for c in &src.conditions {
        if names.contains(&c.name) && !d.conditions.iter().any(|x| x.name == c.name) {
            d.conditions.push(c.clone());
        }
    }
}

/// Names of the styles copied objects use, and of what the objects, their text and the styles new with them name.
#[derive(Default)]
struct UsedStyles {
    paragraph: BTreeSet<String>,
    character: BTreeSet<String>,
    object: HashSet<String>,
    table: HashSet<String>,
    cell: HashSet<String>,
    conditions: BTreeSet<String>,
    lists: HashSet<String>,
    strokes: HashSet<String>,
    /// Font families, some of them composite fonts.
    fonts: BTreeSet<String>,
    mojikumi: BTreeSet<String>,
}

/// How deep into tables in cells and notes [`UsedStyles::story`] goes.
const MAX_DEPTH: usize = 64;

impl UsedStyles {
    /// What the styles of `styles` name that `before` has no style of that kind and name for.
    fn new_styles(&mut self, styles: &Styles, before: &Styles) {
        for s in styles.paragraph.iter().filter(|s| before.para(&s.name).is_none()) {
            for (kind, name) in para_refs(s) {
                (if kind == StyleKind::Paragraph { &mut self.paragraph } else { &mut self.character }).insert(name);
            }
            self.para(&s.para);
            self.chars(&s.chars);
        }
        for s in styles.character.iter().filter(|s| before.char_style(&s.name).is_none()) {
            self.character.extend(s.based_on.iter().cloned());
            self.chars(&s.chars);
        }
        for s in styles.object.iter().filter(|s| before.object_style(&s.name).is_none()) {
            self.paragraph.extend(s.paragraph_style.iter().cloned());
            self.strokes.extend(s.stroke.iter().filter_map(|s| named_stroke(&s.kind)).cloned());
        }
        for s in styles.cell.iter().filter(|s| !before.has(StyleKind::Cell, &s.name)) {
            self.paragraph.extend(s.paragraph_style.iter().cloned());
            self.strokes.extend(cell_stroke_styles(s).into_iter().cloned());
        }
        for s in styles.table.iter().filter(|s| !before.has(StyleKind::Table, &s.name)) {
            self.strokes.extend(table_stroke_styles(s).into_iter().cloned());
        }
    }

    /// What paragraph attributes name, of a paragraph or of a style.
    fn para(&mut self, p: &ParaAttrs) {
        self.character.extend(para_char_styles(p).cloned());
        self.lists.extend(p.list_name.iter().cloned());
        self.strokes.extend(para_stroke_styles(p).cloned());
        self.fonts.extend(p.bullet_font.iter().cloned());
        self.mojikumi.extend(p.mojikumi.iter().cloned());
    }

    /// What character attributes name, of a run of text, a paragraph or a style.
    fn chars(&mut self, c: &CharAttrs) {
        self.conditions.extend(c.conditions.iter().flatten().cloned());
        self.fonts.extend(c.font_family.iter().chain(&c.ruby_font).chain(&c.kenten_font).cloned());
    }

    /// `it` and its members; the stories of its text frames go to `stories`.
    fn item(&mut self, it: &Item, stories: &mut Vec<StoryId>) {
        it.walk(&mut |i| {
            if !i.object_style.is_empty() {
                self.object.insert(i.object_style.clone());
            }
            self.strokes.extend(named_stroke(&i.stroke.kind).cloned());
            if let Content::Text(tf) = &i.content {
                stories.push(tf.story);
            }
        });
    }

    /// The text of `st`, its tables and notes, and its anchored objects.
    fn story(&mut self, st: &Story, stories: &mut Vec<StoryId>, depth: usize) {
        for p in &st.paras {
            self.paragraph.insert(p.style.clone());
            self.para(&p.para);
            self.chars(&p.chars);
        }
        for c in &st.chars {
            self.character.insert(c.format.style.clone());
            self.chars(&c.format.over);
        }
        for o in &st.objects {
            self.item(&o.item, stories);
        }
        if depth >= MAX_DEPTH {
            return;
        }
        for t in st.tables.values() {
            if !t.style.is_empty() {
                self.table.insert(t.style.clone());
            }
            let o = &t.options;
            let alternating = o.row_strokes.iter().chain(&o.column_strokes).flat_map(|s| [&s.first_stroke, &s.next_stroke]);
            let edges = std::iter::once(&o.border).chain(o.borders.iter().flatten()).chain(alternating);
            self.strokes.extend(edges.filter_map(|s| named_stroke(&s.kind)).cloned());
            for c in &t.cells {
                if !c.style.is_empty() {
                    self.cell.insert(c.style.clone());
                }
                self.strokes.extend(c.strokes.iter().chain([&c.diagonal.stroke]).filter_map(|s| named_stroke(&s.kind)).cloned());
                self.story(&c.text, stories, depth + 1);
            }
        }
        for n in st.notes.iter().chain(&st.endnotes) {
            self.story(&n.text, stories, depth + 1);
        }
    }
}

#[cfg(test)]
#[path = "other_document_tests.rs"]
mod tests;
