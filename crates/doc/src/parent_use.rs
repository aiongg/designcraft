//! Which parents the document's pages depend on, and parents made from its spreads.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use crate::build::MAX_SPREAD_PAGES;
use crate::ids::{ItemId, PageId, SpreadId};
use crate::{DocError, Document, Item, ItemList, LiquidRule, Page, ParentInfo, Result, Spread, SpreadRef};

impl Document {
    /// The parents no page needs, in document order: applied to no document page, and not what a
    /// needed parent is based on, directly or through others, or has applied to one of its pages.
    /// Deleting them changes no page.
    pub fn unused_parents(&self) -> Vec<SpreadId> {
        // Like `parent_index`, the first of parents that share an id.
        let mut by_id = HashMap::new();
        for sp in &self.parents {
            by_id.entry(sp.id).or_insert(sp);
        }
        // Not `parent_chain`: its depth cap would report the far end of a long chain as unused.
        let mut used = HashSet::new();
        let mut open: Vec<SpreadId> = self.spreads.iter().flat_map(|sp| sp.pages.iter()).filter_map(|p| p.parent).collect();
        while let Some(id) = open.pop() {
            if !used.insert(id) {
                continue;
            }
            let Some(sp) = by_id.get(&id) else { continue };
            open.extend(sp.parent.as_ref().and_then(|info| info.based_on));
            open.extend(sp.pages.iter().filter_map(|p| p.parent));
        }
        self.parents.iter().map(|sp| sp.id).filter(|id| !used.contains(id)).collect()
    }

    /// The parent a parent made from document spread `si` is based on: the one its first page
    /// has. And whether another page of the spread has a different one.
    pub fn base_for_spread(&self, si: usize) -> (Option<SpreadId>, bool) {
        let applied = |p: &Page| p.parent.filter(|id| self.parent_index(*id).is_some());
        let Some(sp) = self.spreads.get(si) else { return (None, false) };
        let base = sp.pages.first().and_then(applied);
        (base, sp.pages.iter().any(|p| applied(p) != base))
    }

    /// Whether spread `r` has parent items to hide or show: a page of it has a parent, or, for a
    /// parent, it is based on one.
    pub fn takes_parent_items(&self, r: SpreadRef) -> bool {
        let exists = |id: SpreadId| self.parent_index(id).is_some();
        self.spread(r).is_some_and(|sp| match r {
            SpreadRef::Doc(_) => sp.pages.iter().any(|p| p.parent.is_some_and(exists)),
            SpreadRef::Parent(_) => sp.parent.as_ref().and_then(|info| info.based_on).is_some_and(exists),
        })
    }

    /// The liquid rule `page` of a document spread follows: its own, or its parent page's when it
    /// is controlled by the parent (Off without one, and when the parent page says the same).
    pub fn page_rule(&self, page: &Page) -> LiquidRule {
        if page.liquid != LiquidRule::ControlledByParent {
            return page.liquid;
        }
        self.parent_page(page).map(|p| p.liquid).filter(|rule| *rule != LiquidRule::ControlledByParent).unwrap_or(LiquidRule::Off)
    }

    /// The liquid rule that moves the objects of page `pi` of spread `r` when it changes size:
    /// [`Self::page_rule`] for a document page. A parent page has no parent page, so there
    /// "controlled by parent" is Off.
    pub fn effective_page_rule(&self, r: SpreadRef, pi: usize) -> LiquidRule {
        let Some(page) = self.spread(r).and_then(|sp| sp.pages.get(pi)) else { return LiquidRule::Off };
        match r {
            SpreadRef::Doc(_) => self.page_rule(page),
            SpreadRef::Parent(_) if page.liquid == LiquidRule::ControlledByParent => LiquidRule::Off,
            SpreadRef::Parent(_) => page.liquid,
        }
    }

    /// Add a parent `prefix`-`name` with the pages of document spread `si` (size, place, side,
    /// margins, columns, guides, the liquid rule they follow, overridden parent items), based on
    /// [`Self::base_for_spread`]. Returns its id and index. The caller copies the items and then
    /// calls [`Self::keep_base_overrides`].
    ///
    /// The pages stay where they are in the spread, so items copied to the same coordinates are on
    /// the same pages.
    pub fn add_parent_from_spread(&mut self, si: usize, prefix: &str, name: &str) -> Result<(SpreadId, usize)> {
        let src = self.spreads.get(si).cloned().ok_or_else(|| DocError::Invalid(format!("no spread {si}")))?;
        let count = src.pages.len();
        if count > MAX_SPREAD_PAGES {
            return Err(DocError::Invalid(format!("a parent spread holds at most {MAX_SPREAD_PAGES} pages: this spread has {count}")));
        }
        let (based_on, _) = self.base_for_spread(si);
        let id = SpreadId(self.alloc());
        let mut pages = Vec::with_capacity(count);
        for p in &src.pages {
            pages.push(Page {
                id: PageId(self.alloc()),
                local_margins: false,
                // On a parent page, "controlled by parent" would mean Off.
                liquid: self.page_rule(p),
                parent: None,
                show_parent_overlay: false,
                transition: None,
                view_rotation: 0,
                color_label: None,
                ..p.clone()
            });
        }
        self.parents.push(Arc::new(Spread {
            id,
            pages,
            items: ItemList::new(),
            parent: Some(ParentInfo { prefix: prefix.into(), name: name.into(), based_on, color_label: None, origin: None }),
            allow_shuffle: src.allow_shuffle,
            hidden: false,
        }));
        Ok((id, self.parents.len().saturating_sub(1)))
    }

    /// Keep only the overrides of parent `pi` that name an item of the parents it is based on.
    /// Its other override copies become ordinary items.
    pub fn keep_base_overrides(&mut self, pi: usize) {
        let mut base = HashSet::new();
        let mut seen = HashSet::new();
        let based_on = |sp: &Spread| sp.parent.as_ref().and_then(|info| info.based_on);
        let mut next = self.parents.get(pi).and_then(|sp| based_on(sp));
        while let Some(id) = next.filter(|id| seen.insert(*id)) {
            let Some(sp) = self.parent_index(id).and_then(|i| self.parents.get(i)) else { break };
            for item in &sp.items {
                item.walk(&mut |it| {
                    base.insert(it.id);
                });
            }
            next = based_on(sp);
        }
        let Some(sp) = self.parents.get_mut(pi).map(Arc::make_mut) else { return };
        for page in &mut sp.pages {
            page.overridden.retain(|id| base.contains(id));
        }
        for item in &mut sp.items {
            keep_overrides_of(Arc::make_mut(item), &base);
        }
    }
}

/// Clear `overrides` on `item`, and on the items grouped in it, where it names none of `of`.
fn keep_overrides_of(item: &mut Item, of: &HashSet<ItemId>) {
    if item.overrides.is_some_and(|id| !of.contains(&id)) {
        item.overrides = None;
    }
    for child in item.children_mut().into_iter().flatten() {
        keep_overrides_of(Arc::make_mut(child), of);
    }
}
