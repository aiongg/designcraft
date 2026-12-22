//! Parents that come in from another document: with the pages that use them, by Load Parent Pages and by Move Parent.
//! [`match_parents`] says which parent here is the same parent, a [`Plan`] what happens to each, [`bring`] does it.
//! [`Incoming::copy_into`] is the whole of it for the commands that bring parents without pages.

use std::collections::{BTreeSet, HashMap, HashSet, VecDeque};
use std::sync::Arc;

use designcraft_doc::{ButtonAction, Document, Item, ItemId, PageId, ParentInfo, ParentOrigin, Spread, SpreadId, SpreadRef, StoryId};
use designcraft_geom::Vec2;

use super::other_document::{adopt_layers, adopt_styles, walk_mut};
use super::{Result, Session, Value, bad, json};
use crate::cmd::object::{CopiedFieldNames, CopySource};

/// What happens to an incoming parent that the document already has.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Clash {
    /// The document's own is used as it is; the bases only the incoming one needs stay out.
    Use,
    /// The incoming one comes in beside it, under the next free prefix.
    Rename,
    /// The incoming one takes its place.
    Replace,
}

/// Which parents of another document come in, and what each one meets here.
pub(super) struct Plan {
    /// The parents that come in, in the other document's order, each with the parent here that is the same parent.
    pub(super) coming: Vec<(SpreadId, Option<SpreadId>)>,
    /// The needed parents that stay out because this document has them ([`Clash::Use`]).
    used: Vec<(SpreadId, SpreadId)>,
    matched: HashMap<SpreadId, SpreadId>,
    /// The other document, as [`ParentOrigin::source`] names it.
    source: Option<String>,
    clash: Clash,
}

/// What [`bring`] made of a [`Plan`].
#[derive(Default)]
pub(super) struct Brought {
    /// The parent here of each parent of the other document that came in or is used as it is.
    pub(super) parents: HashMap<SpreadId, SpreadId>,
    /// What stands here for each object of those parents.
    pub(super) items: HashMap<ItemId, ItemId>,
    pub(super) stories: HashMap<StoryId, StoryId>,
    /// The parents that came in, in order.
    pub(super) came: Vec<Came>,
    /// The local overrides that became ordinary objects: the replaced parent's object has no counterpart.
    pub(super) detached: usize,
}

pub(super) struct Came {
    /// Its label in the other document.
    pub(super) from: String,
    pub(super) id: SpreadId,
    pub(super) replaced: bool,
}

impl Brought {
    /// The objects of the parents that came in.
    pub(super) fn objects(&self, d: &Document) -> Vec<ItemId> {
        let came: HashSet<SpreadId> = self.came.iter().map(|came| came.id).collect();
        d.parents.iter().filter(|sp| came.contains(&sp.id)).flat_map(|sp| sp.items.iter().map(|it| it.id)).collect()
    }
}

pub(super) fn parent_of(d: &Document, id: SpreadId) -> Option<(&Arc<Spread>, &ParentInfo)> {
    d.parents.iter().find(|sp| sp.id == id).and_then(|sp| Some((sp, sp.parent.as_ref()?)))
}

/// The label of parent `id` of `d`, empty when `d` has no such parent.
pub(super) fn label_of(d: &Document, id: SpreadId) -> String {
    parent_of(d, id).map(|(_, info)| info.label()).unwrap_or_default()
}

/// The parent of `d` that is the same parent as each parent of `src`, the document named `source`: first the copies
/// `d` has of `src`'s parents, by their recorded origin, then, among the parents that are no copy from `src`, the one
/// of the same label. No two parents of `src` get the same one. Every parent of `src` takes part, also when few come
/// in, and a copy of a parent `src` has renamed or deleted matches none, so the copy of one parent is never taken for
/// another whose label it happens to have.
pub(super) fn match_parents(d: &Document, src: &Document, source: Option<&str>) -> HashMap<SpreadId, SpreadId> {
    let from_here = |i: &ParentInfo| i.origin.as_ref().filter(|o| source == Some(o.source.as_str())).map(|o| o.label.clone());
    let by_label = |i: &ParentInfo| from_here(i).is_none().then(|| i.label());
    let mut left: Vec<(SpreadId, String)> = src.parents.iter().filter_map(|sp| Some((sp.id, sp.parent.as_ref()?.label()))).collect();
    let mut found = HashMap::new();
    for name in [&from_here as &dyn Fn(&ParentInfo) -> Option<String>, &by_label] {
        let mut here: HashMap<String, VecDeque<SpreadId>> = HashMap::new();
        for sp in &d.parents {
            if let Some(name) = sp.parent.as_ref().and_then(name) {
                here.entry(name).or_default().push_back(sp.id);
            }
        }
        left.retain(|(id, label)| {
            let Some(to) = here.get_mut(label).and_then(VecDeque::pop_front) else { return true };
            found.insert(*id, to);
            false
        });
    }
    found
}

/// The parents `sp` is based on and the ones its pages use.
fn bases_of(sp: &Spread) -> impl Iterator<Item = SpreadId> + '_ {
    sp.parent.as_ref().and_then(|info| info.based_on).into_iter().chain(sp.pages.iter().filter_map(|pg| pg.parent))
}

impl Plan {
    /// Bring the parents `roots` of `src` into `d` with the parents they are based on. `src` has no based-on cycle
    /// ([`Document::fix_parent_bases`]).
    pub(super) fn new(d: &Document, src: &Document, source: Option<&str>, roots: impl IntoIterator<Item = SpreadId>, clash: Clash) -> Plan {
        let matched = match_parents(d, src, source);
        let mut todo: Vec<SpreadId> = roots.into_iter().collect();
        let mut needed: BTreeSet<SpreadId> = BTreeSet::new();
        while let Some(id) = todo.pop() {
            if !needed.insert(id) || (clash == Clash::Use && matched.contains_key(&id)) {
                continue;
            }
            todo.extend(parent_of(src, id).into_iter().flat_map(|(sp, _)| bases_of(sp)));
        }
        let (mut coming, mut used) = (Vec::new(), Vec::new());
        for sp in src.parents.iter().filter(|sp| sp.parent.is_some() && needed.remove(&sp.id)) {
            match matched.get(&sp.id).copied() {
                Some(here) if clash == Clash::Use => used.push((sp.id, here)),
                here => coming.push((sp.id, here)),
            }
        }
        Plan { coming, used, matched, source: source.map(str::to_string), clash }
    }

    pub(super) fn ids(&self) -> Vec<SpreadId> {
        self.coming.iter().map(|(id, _)| *id).collect()
    }

    /// Why the plan needs a choice between rename and replace: the parents of `d` that incoming ones meet.
    pub(super) fn refusal(&self, d: &Document) -> Option<String> {
        let mut labels: Vec<String> = self.coming.iter().filter_map(|(_, here)| here.map(|id| label_of(d, id))).collect();
        let last = labels.pop()?;
        Some(if labels.is_empty() {
            format!("a parent named {last} exists; give conflicts rename or replace")
        } else {
            format!("parents named {} and {last} exist; give conflicts rename or replace", labels.join(", "))
        })
    }
}

/// The first prefix (A to Z, then P with a number) that is not `taken` and no other incoming parent `wanted`.
fn free_prefix(taken: &HashSet<String>, wanted: impl Fn(&str) -> bool) -> String {
    ('A'..='Z')
        .map(String::from)
        .chain((taken.len().saturating_add(1)..).map(|n| format!("P{n}")))
        .find(|p| !taken.contains(p) && !wanted(p))
        .unwrap_or_default()
}

/// Match the objects of parent `sp` to the ones of the same kind in the same place on `same`, which stands for it, so
/// local overrides keep hiding theirs.
fn map_parent_items(sp: &Spread, same: &Spread, items: &mut HashMap<ItemId, ItemId>) {
    let mut free: Vec<&Arc<Item>> = same.items.iter().collect();
    for it in &sp.items {
        let (b, kind) = (it.bounds(), std::mem::discriminant(&it.content));
        let near = |m: &&Arc<Item>| {
            let c = m.bounds();
            std::mem::discriminant(&m.content) == kind
                && [(c.x0, b.x0), (c.y0, b.y0), (c.x1, b.x1), (c.y1, b.y1)].iter().all(|(p, q)| (p - q).abs() < 0.5)
        };
        if let Some(k) = free.iter().position(near) {
            items.insert(it.id, free.remove(k).id);
        }
    }
}

/// Bring the parents of `plan` into `d` with their pages and objects, each recording where it came from. The objects'
/// layers and text variables are `d`'s already; their styles are the caller's to bring.
pub(super) fn bring(d: &mut Document, src: &Document, plan: &Plan, op: &mut CopiedFieldNames) -> Result<Brought> {
    let mut out = Brought { parents: plan.used.iter().copied().collect(), ..Brought::default() };
    let mut taken: HashSet<String> = d.parents.iter().filter_map(|sp| sp.parent.as_ref().map(|i| i.prefix.clone())).collect();
    let mut wants: HashMap<&str, usize> = HashMap::new();
    for (_, info) in plan.coming.iter().filter_map(|(id, _)| parent_of(src, *id)) {
        *wants.entry(info.prefix.as_str()).or_default() += 1;
    }

    // The parents, without their objects.
    let mut placed: Vec<(&Arc<Spread>, usize)> = Vec::new();
    let mut replaced: Vec<(Arc<Spread>, usize)> = Vec::new();
    for (id, here) in &plan.coming {
        let Some((sp, info)) = parent_of(src, *id) else { continue };
        let old = here
            .filter(|_| plan.clash == Clash::Replace)
            .and_then(|id| d.parent_index(id))
            .and_then(|at| Some((d.parents.get(at)?.clone(), at)));
        let mut copy = Spread { items: Default::default(), hidden: false, ..Spread::clone(sp) };
        for pg in &mut copy.pages {
            pg.id = PageId(d.alloc());
        }
        let origin = plan.source.as_ref().map(|s| ParentOrigin { source: s.clone(), label: info.label() });
        let mut new = ParentInfo { origin, ..info.clone() };
        let at = if let Some((old, at)) = old {
            for it in &old.items {
                d.remove_item(it.id)?;
            }
            copy.id = old.id;
            if let Some(had) = &old.parent {
                (new.prefix, new.name) = (had.prefix.clone(), had.name.clone());
                new.color_label = new.color_label.or_else(|| had.color_label.clone());
            }
            copy.parent = Some(new);
            if let Some(slot) = d.parents.get_mut(at) {
                *slot = Arc::new(copy);
            }
            out.parents.insert(*id, old.id);
            out.came.push(Came { from: info.label(), id: old.id, replaced: true });
            replaced.push((old, at));
            at
        } else {
            if here.is_some() || new.prefix.is_empty() || taken.contains(&new.prefix) {
                let own = info.prefix.as_str();
                new.prefix = free_prefix(&taken, |p| wants.get(p).copied().unwrap_or(0) > usize::from(p == own));
            }
            taken.insert(new.prefix.clone());
            copy.id = SpreadId(d.alloc());
            copy.parent = Some(new);
            out.parents.insert(*id, copy.id);
            out.came.push(Came { from: info.label(), id: copy.id, replaced: false });
            d.parents.push(Arc::new(copy));
            d.parents.len().saturating_sub(1)
        };
        placed.push((sp, at));
    }

    // Their objects, in one operation: a button on one parent can name an object on another.
    let entries: Vec<_> = placed.iter().flat_map(|(sp, at)| sp.items.iter().map(|it| (it.id, SpreadRef::Parent(*at), Vec2::ZERO))).collect();
    let (_, stories) = crate::cmd::object::duplicate_from_other_with_story_map(d, src, &entries, op)?;
    out.stories = stories;
    for (sp, at) in &placed {
        let Some(to) = d.parents.get(*at) else { continue };
        for (old, new) in sp.items.iter().zip(&to.items) {
            let (mut from, mut to) = (Vec::new(), Vec::new());
            old.walk(&mut |it| from.push(it.id));
            new.walk(&mut |it| to.push(it.id));
            out.items.extend(from.into_iter().zip(to));
        }
    }
    // The parents used as they are, and the bases of those that this document has, show in place of the other
    // document's: an override of an object there hides its namesake here.
    let mut seen = HashSet::new();
    let mut todo: Vec<SpreadId> = plan.used.iter().map(|(id, _)| *id).collect();
    while let Some(id) = todo.pop() {
        let (Some((sp, _)), Some(here)) = (parent_of(src, id), plan.matched.get(&id)) else { continue };
        if !seen.insert(id) {
            continue;
        }
        if let Some((same, _)) = parent_of(d, *here) {
            map_parent_items(sp, same, &mut out.items);
        }
        todo.extend(bases_of(sp));
    }

    // Bases and overrides follow; an override of a base that didn't come in is dropped.
    for (_, at) in &placed {
        let Some(sp) = d.parents.get_mut(*at).map(Arc::make_mut) else { continue };
        if let Some(info) = sp.parent.as_mut() {
            info.based_on = info.based_on.and_then(|b| out.parents.get(&b).copied());
        }
        for pg in &mut sp.pages {
            pg.parent = pg.parent.and_then(|b| out.parents.get(&b).copied());
            pg.overridden = pg.overridden.iter().filter_map(|i| out.items.get(i).copied()).collect();
        }
        for it in &mut sp.items {
            walk_mut(Arc::make_mut(it), &mut |i| i.retarget_override(i.overrides.and_then(|o| out.items.get(&o).copied())), 0);
        }
    }
    if !replaced.is_empty() {
        out.detached = follow_replaced(d, &replaced);
        // Pages that take their parent's margins take the new ones.
        d.sync_parent_margins();
    }
    d.order_parent_pages();
    Ok(out)
}

/// Point the overrides of the objects of the `replaced` parents (each as it was, with its index) at their
/// counterparts on what took their place, which they follow in what both have in common; the others become ordinary
/// objects. Returns how many did. What else names such an object follows too ([`follow_named`]).
fn follow_replaced(d: &mut Document, replaced: &[(Arc<Spread>, usize)]) -> usize {
    let (mut gone, mut kept) = (HashSet::new(), HashMap::new());
    for (old, at) in replaced {
        for it in &old.items {
            it.walk(&mut |i| {
                gone.insert(i.id);
            });
        }
        if let Some(new) = d.parents.get(*at) {
            map_parent_items(old, new, &mut kept);
        }
    }
    for sp in d.spreads.iter_mut().chain(d.parents.iter_mut()) {
        if !sp.pages.iter().any(|pg| pg.overridden.iter().any(|i| gone.contains(i))) {
            continue;
        }
        for pg in &mut Arc::make_mut(sp).pages {
            pg.overridden = pg.overridden.iter().filter_map(|i| if gone.contains(i) { kept.get(i).copied() } else { Some(*i) }).collect();
        }
    }
    let mut detached = 0;
    let mut moved = HashSet::new();
    d.update_placed_items(
        |it| it.overrides.is_some_and(|o| gone.contains(&o)),
        |it| {
            it.retarget_override(it.overrides.and_then(|o| kept.get(&o).copied()));
            if it.overrides.is_some() {
                moved.insert(it.id);
            } else {
                detached += 1;
            }
        },
    );
    follow_named(d, &kept);
    if !moved.is_empty() {
        d.follow_where_equal(|copy| moved.contains(&copy.id));
    }
    detached
}

/// Buttons, live captions and articles that stay and name an object `kept` maps name its counterpart. One without a
/// counterpart stays named, as after a deletion.
fn follow_named(d: &mut Document, kept: &HashMap<ItemId, ItemId>) {
    let follow = |id: &mut ItemId| *id = kept.get(id).copied().unwrap_or(*id);
    let acts_on = |action: &ButtonAction| match action {
        ButtonAction::ShowHide { targets } => targets.iter().any(|t| kept.contains_key(&t.id)),
        ButtonAction::GoToState { object, .. } | ButtonAction::GoToNextState { object, .. } | ButtonAction::GoToPreviousState { object, .. } => {
            kept.contains_key(object)
        }
        _ => false,
    };
    d.update_placed_items(
        |it| {
            it.live_caption.as_ref().is_some_and(|caption| kept.contains_key(&caption.source))
                || it.button.iter().flat_map(|b| &b.events).flat_map(|e| &e.actions).any(|entry| acts_on(&entry.action))
        },
        |it| {
            if let Some(caption) = &mut it.live_caption {
                follow(&mut caption.source);
            }
            for entry in it.button.iter_mut().flat_map(|b| &mut b.events).flat_map(|e| &mut e.actions) {
                match &mut entry.action {
                    ButtonAction::ShowHide { targets } => targets.iter_mut().for_each(|t| follow(&mut t.id)),
                    ButtonAction::GoToState { object, .. }
                    | ButtonAction::GoToNextState { object, .. }
                    | ButtonAction::GoToPreviousState { object, .. } => follow(object),
                    _ => {}
                }
            }
        },
    );
    d.articles.iter_mut().flat_map(|article| &mut article.items).for_each(follow);
}

/// The `conflicts` parameter: what happens to a parent the document already has. `None`: the command refuses it.
pub(super) fn conflicts_param(id: &str, p: &Value) -> Result<Option<Clash>> {
    match p.get("conflicts") {
        None | Some(Value::Null) => Ok(None),
        Some(v) => match v.as_str() {
            Some("rename") => Ok(Some(Clash::Rename)),
            Some("replace") => Ok(Some(Clash::Replace)),
            _ => Err(bad(id, format!("`conflicts` is rename or replace, not {v}"))),
        },
    }
}

/// Parents of another document on their way into the active one.
pub(super) struct Incoming {
    src: Document,
    /// The other document's name ([`ParentOrigin::source`]).
    source: Option<String>,
    roots: Vec<SpreadId>,
}

impl Incoming {
    /// The parents `roots` of `src`, with the ones they are based on.
    pub(super) fn new(mut src: Document, source: Option<String>, roots: Vec<SpreadId>) -> Self {
        src.fix_parent_bases();
        Incoming { src, source, roots }
    }

    fn plan(&self, d: &Document, clash: Clash) -> Plan {
        Plan::new(d, &self.src, self.source.as_deref(), self.roots.iter().copied(), clash)
    }

    /// Refuses a clash that `conflicts` doesn't settle.
    pub(super) fn check(&self, id: &str, d: &Document, conflicts: Option<Clash>) -> Result<()> {
        match self.plan(d, Clash::Rename).refusal(d).filter(|_| conflicts.is_none()) {
            Some(why) => Err(bad(id, why)),
            None => Ok(()),
        }
    }

    /// The parents that would come into `d`: label, pages, size and base, whether one of `d` is the same parent and which.
    pub(super) fn list(&self, d: &Document) -> Vec<Value> {
        let row = |(id, here): &(SpreadId, Option<SpreadId>)| {
            let (sp, info) = parent_of(&self.src, *id)?;
            let size = sp.pages.first().map(|pg| (pg.width, pg.height));
            let mut row = json!({
                "label": info.label(),
                "pages": sp.pages.len(),
                "width": size.map(|(w, _)| w),
                "height": size.map(|(_, h)| h),
                "basedOn": info.based_on.map(|base| label_of(&self.src, base)),
                "clashes": here.is_some(),
            });
            if let Some(here) = here {
                row["clashesWith"] = json!(label_of(d, *here));
            }
            Some(row)
        };
        self.plan(d, Clash::Rename).coming.iter().filter_map(row).collect()
    }

    /// Whether a page of the parents that would come into `d` has another size than `d`'s pages.
    pub(super) fn sizes_differ(&self, d: &Document) -> bool {
        let (w, h) = (d.settings.page_width, d.settings.page_height);
        let coming = self.plan(d, Clash::Rename).ids();
        let mut pages = coming.iter().filter_map(|id| parent_of(&self.src, *id)).flat_map(|(sp, _)| &sp.pages);
        pages.any(|pg| (pg.width - w).abs() > 0.01 || (pg.height - h).abs() > 0.01)
    }

    /// Brings the parents into the active document, with their objects and what those use that it lacks, in one undo step.
    /// `path` is the other document's file, `warnings` what is known about each of its stories.
    pub(super) fn copy_into(
        mut self,
        s: &mut Session,
        id: &str,
        conflicts: Option<Clash>,
        path: Option<&str>,
        warnings: &HashMap<StoryId, Vec<String>>,
    ) -> Result<Value> {
        let st = s.doc()?;
        self.check(id, &st.doc, conflicts)?;
        let plan = self.plan(&st.doc, conflicts.unwrap_or(Clash::Rename));
        let mut op = CopiedFieldNames::from_source(CopySource::other(&self.src, path, st.path.as_deref()));
        s.edit(|d, sel| {
            let before = d.styles.clone();
            let stories = adopt_layers(d, &mut self.src, &[], &plan.ids());
            let variables = crate::cmd::variables::adopt(d, &mut self.src, &stories, id)?;
            let brought = bring(d, &self.src, &plan, &mut op)?;
            let mut said = adopt_styles(d, &self.src, &before, (&brought.objects(d), &variables), id)?;
            let mut copied: Vec<StoryId> = brought.stories.keys().copied().collect();
            copied.sort_by_key(|story| story.0);
            said.extend(copied.iter().filter_map(|story| warnings.get(story)).flatten().cloned());

            let rows: Vec<(&Came, String)> = brought.came.iter().map(|came| (came, label_of(d, came.id))).collect();
            let renamed = rows.iter().filter(|(came, to)| !came.replaced && came.from != *to);
            let mut out = json!({
                "parents": rows.iter().map(|(came, to)| json!({"from": came.from, "to": to, "id": came.id.0})).collect::<Vec<_>>(),
                "replaced": rows.iter().filter(|(came, _)| came.replaced).map(|(_, to)| to).collect::<Vec<_>>(),
                "renamed": renamed.map(|(came, to)| json!({"from": came.from, "to": to})).collect::<Vec<_>>(),
                "detachedOverrides": brought.detached,
            });
            if !said.is_empty() {
                out["warnings"] = json!(said);
            }
            if brought.came.iter().any(|came| came.replaced) {
                // The replaced parents' objects are gone.
                *sel = Default::default();
            }
            Ok(crate::cmd::object::with_dropped_actions(out, &op))
        })
    }
}
