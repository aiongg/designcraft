//! The copy of a document in which some spreads have no transparency, for spreads set to None
//! (Ignore Transparency). The document itself never changes.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::Arc;

use designcraft_compose::{Cache, FrameText};
use designcraft_doc::{Document, Item, ItemId, SpreadId, SpreadRef, StoryId};
use designcraft_geom::Vec2;

use crate::Result;

/// How deep notes and table cells are followed into each other.
const NESTING: usize = 64;

/// A document some of whose spreads are opaque.
pub(super) struct Opaque {
    pub doc: Document,
    /// The parent item each item of a copied parent stands for.
    pub originals: HashMap<ItemId, ItemId>,
    /// Objects that show on an opaque spread but are transparent still, since they show on another
    /// spread too: those in a table's repeated header or footer.
    pub kept: BTreeSet<ItemId>,
}

/// `doc` with every object that document spreads `spreads` show made opaque: their own, those of
/// their parents and those anchored in their text. `None` when nothing there is transparent.
/// Other spreads look as before: spreads share parents, so opaque spreads get parents of their
/// own, and of a story that runs through several spreads only the objects placed on opaque ones
/// change ([`Opaque::kept`] lists the exceptions).
pub(super) fn without_transparency(doc: &Document, cache: &Cache, spreads: &BTreeSet<usize>) -> Result<Option<Opaque>> {
    let anchored = transparent_stories(doc);
    let shows = |it: &Item| shows_transparency(doc, &anchored, it);
    let mut chains: BTreeSet<usize> = BTreeSet::new();
    let mut own = false;
    for sp in spreads.iter().filter_map(|si| doc.spreads.get(*si)) {
        own |= sp.items.iter().any(|it| shows(it));
        for pg in sp.pages.iter().filter(|pg| pg.show_parent_items) {
            let chain = pg.parent.and_then(|id| doc.parent_index(id)).map(|pi| doc.parent_chain(pi)).unwrap_or_default();
            if chain.iter().filter_map(|pi| doc.parents.get(*pi)).any(|p| p.items.iter().any(|it| shows(it))) {
                chains.extend(chain);
            }
        }
    }
    if !own && chains.is_empty() {
        return Ok(None);
    }
    let mut out = doc.clone();
    let first_copy = out.parents.len();
    let originals = opaque_parents(&mut out, doc, spreads, &chains)?;
    // Before the objects change: where composition places the anchored ones.
    let opaque = |r: SpreadRef| match r {
        SpreadRef::Doc(si) => spreads.contains(&si),
        SpreadRef::Parent(pi) => pi >= first_copy,
    };
    let transparent: HashSet<ItemId> = out.anchored_items().into_iter().filter(|(_, it)| it.involves_transparency()).map(|(_, it)| it.id).collect();
    let placed: Vec<(StoryId, Placed)> = transparent_stories(&out).into_iter().map(|sid| (sid, placed_on(&out, cache, sid, &opaque))).collect();
    let mut kept = BTreeSet::new();
    for (sid, Placed { opaque: ids, both }) in placed {
        kept.extend(both.into_iter().filter(|id| transparent.contains(id)));
        if !ids.is_empty()
            && let Some(st) = out.story_mut(sid)
        {
            // A new revision, so no composition made with the transparent objects is taken for it.
            st.rev = st.rev.wrapping_add(1);
            st.for_each_anchored_item_mut(&mut |it| {
                if ids.contains(&it.id) {
                    it.clear_transparency();
                }
            });
        }
    }
    let copies = out.parents.iter_mut().skip(first_copy);
    let own = out.spreads.iter_mut().enumerate().filter(|(si, _)| spreads.contains(si)).map(|(_, sp)| sp);
    for sp in own.chain(copies) {
        for it in &mut Arc::make_mut(sp).items {
            if it.involves_transparency() || it.isolate {
                Arc::make_mut(it).clear_transparency();
            }
        }
    }
    Ok(Some(Opaque { doc: out, originals, kept }))
}

/// The stories with a transparent object anchored in their text, notes or cells.
fn transparent_stories(doc: &Document) -> BTreeSet<StoryId> {
    doc.anchored_items().into_iter().filter(|(_, it)| it.involves_transparency()).map(|(sid, _)| sid).collect()
}

/// Whether `it` or anything in it is transparent, objects anchored in its text included.
/// `anchored` is [`transparent_stories`] of `doc`.
pub(super) fn shows_transparency(doc: &Document, anchored: &BTreeSet<StoryId>, it: &Item) -> bool {
    if it.involves_transparency() {
        return true;
    }
    if anchored.is_empty() {
        return false;
    }
    let mut found = false;
    it.walk(&mut |i| {
        let Some(sid) = i.text_frame().map(|t| t.story).filter(|_| !found) else { return };
        // Frames anchored in the story show stories of their own.
        found = anchored.contains(&sid) || doc.story(sid).is_some_and(|st| doc.anchored_stories(st).keys().any(|sid| anchored.contains(sid)));
    });
    found
}

/// Adds a copy of each parent in `chains` (indices in `src.parents`, each with the parents it is
/// based on) to `out` and puts the pages of `spreads` on the copies. Returns the item each copied
/// one stands for.
fn opaque_parents(out: &mut Document, src: &Document, spreads: &BTreeSet<usize>, chains: &BTreeSet<usize>) -> Result<HashMap<ItemId, ItemId>> {
    let mut parents: HashMap<SpreadId, SpreadId> = HashMap::new();
    let mut items: HashMap<ItemId, ItemId> = HashMap::new();
    for parent in chains.iter().filter_map(|pi| src.parents.get(*pi)) {
        let prefix = parent.parent.as_ref().map(|info| info.prefix.clone()).unwrap_or_default();
        let (id, at) = out.duplicate_parent_shell(parent.id, &prefix)?;
        let ids: Vec<ItemId> = parent.items.iter().map(|it| it.id).collect();
        let (copies, stories) = crate::cmd::duplicate_from_with_story_map(out, src, &ids, SpreadRef::Parent(at), Vec2::ZERO)?;
        out.numbered_as.extend(stories.into_iter().map(|(original, copy)| (copy, original)));
        for (copy, original) in copies.iter().zip(&parent.items) {
            if let Some(copy) = out.item_mut(*copy) {
                same_field_names(copy, original);
            }
        }
        parents.insert(parent.id, id);
        items.extend(ids.into_iter().zip(copies));
    }
    // A page hides the parent items it overrides, and now their copies. The other ids stay: a copy
    // can stand on a parent page that hides items of a parent further back.
    let hide_copies = |hidden: &mut Vec<ItemId>| {
        let copies: Vec<ItemId> = hidden.iter().filter_map(|id| items.get(id).copied()).collect();
        hidden.extend(copies);
    };
    for (old, new) in &parents {
        let (Some(from), Some(at)) = (src.parent_index(*old).and_then(|pi| src.parents.get(pi)), out.parent_index(*new)) else { continue };
        let Some(copy) = out.parents.get_mut(at).map(Arc::make_mut) else { continue };
        if let Some(info) = copy.parent.as_mut() {
            info.based_on = info.based_on.map(|base| parents.get(&base).copied().unwrap_or(base));
        }
        for (pg, from) in copy.pages.iter_mut().zip(&from.pages) {
            pg.overridden = from.overridden.clone();
            hide_copies(&mut pg.overridden);
        }
    }
    for si in spreads {
        let Some(sp) = out.spreads.get_mut(*si) else { continue };
        if !sp.pages.iter().any(|pg| pg.parent.is_some_and(|id| parents.contains_key(&id))) {
            continue;
        }
        for pg in &mut Arc::make_mut(sp).pages {
            if let Some(copy) = pg.parent.and_then(|id| parents.get(&id)) {
                pg.parent = Some(*copy);
                hide_copies(&mut pg.overridden);
            }
        }
    }
    Ok(items.into_iter().map(|(original, copy)| (copy, original)).collect())
}

/// Gives the form fields in `copy` the names they have in `original`: fields of one name are one
/// field with one value on every page that shows them, which a copy's new names would end.
fn same_field_names(copy: &mut Item, original: &Item) {
    if let (Some(field), Some(named)) = (copy.form_field.as_mut(), &original.form_field) {
        field.name.clone_from(&named.name);
    }
    for (copy, original) in copy.children_mut().into_iter().flatten().zip(original.children()) {
        let mut fields = false;
        original.walk(&mut |it| fields |= it.form_field.is_some());
        if fields {
            same_field_names(Arc::make_mut(copy), original);
        }
    }
}

/// Where the objects anchored in a story show.
struct Placed {
    /// On opaque spreads only.
    opaque: HashSet<ItemId>,
    /// On an opaque spread and on another one.
    both: HashSet<ItemId>,
}

/// Where the objects anchored in story `sid` show; `opaque` tells the opaque spreads.
fn placed_on(doc: &Document, cache: &Cache, sid: StoryId, opaque: &dyn Fn(SpreadRef) -> bool) -> Placed {
    let (mut on, mut elsewhere) = (HashSet::new(), HashSet::new());
    for ft in &cache.get(doc, sid, None).frames {
        let spread = match doc.find(ft.frame) {
            Some(loc) => loc.spread,
            // The frame is anchored in another story.
            None => match cache.placement(doc, sid, ft.frame) {
                Some(placement) => placement.spread,
                None => continue,
            },
        };
        anchored_in(ft, if opaque(spread) { &mut on } else { &mut elsewhere }, 0);
    }
    let (both, opaque) = on.into_iter().partition(|id| elsewhere.contains(id));
    Placed { opaque, both }
}

/// Adds the objects anchored in the text frame `ft` shows, its footnotes and table cells.
fn anchored_in(ft: &FrameText, out: &mut HashSet<ItemId>, depth: usize) {
    for o in &ft.objects {
        o.object.item.walk(&mut |it| {
            out.insert(it.id);
        });
    }
    if depth >= NESTING {
        return;
    }
    let notes = ft.notes.iter().flat_map(|n| &n.text.frames);
    let cells = ft.tables.iter().flat_map(|t| &t.cells).flat_map(|c| &c.text.frames);
    for inner in notes.chain(cells) {
        anchored_in(inner, out, depth.saturating_add(1));
    }
}
