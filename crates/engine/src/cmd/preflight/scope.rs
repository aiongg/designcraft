//! Which objects a preflight looks at: the layers, and whether nonprinting objects and objects on
//! the pasteboard count.

use std::collections::{BTreeSet, HashMap, HashSet};

use designcraft_compose::Cache;
use designcraft_doc::{Document, Item, ItemId, Spread, SpreadRef};
use designcraft_geom::{Affine, Rect};
use designcraft_pdf::{drawn_children, item_exported};
use serde::{Deserialize, Serialize};

use super::Issue;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Layers {
    All,
    Visible,
    #[default]
    VisiblePrintable,
}

/// The default is what prints: visible and printable layers, no nonprinting objects, no
/// pasteboard.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Scope {
    pub layers: Layers,
    /// Objects that are nonprinting or hidden, states of a multi-state object that don't show, and
    /// parent page objects on pages that all hide them.
    pub non_printing: bool,
    /// Objects that touch no page of their spread.
    pub pasteboard: bool,
}

impl Scope {
    /// Every object.
    pub const ALL: Scope = Scope { layers: Layers::All, non_printing: true, pasteboard: true };

    fn skips_layer(self, d: &Document, it: &Item) -> bool {
        let Some(layer) = d.layer(it.layer) else { return false };
        match self.layers {
            Layers::All => false,
            Layers::Visible => !layer.visible,
            Layers::VisiblePrintable => !(layer.visible && layer.printable),
        }
    }
}

/// Drops the issues of objects outside `scope`. Issues that name no object stay.
pub(super) fn retain(d: &Document, cache: &Cache, scope: Scope, issues: &mut Vec<Issue>) {
    if scope == Scope::ALL || issues.iter().all(|i| i.item.is_none()) {
        return;
    }
    let inside = objects(d, scope);
    let mut hosts = None;
    issues.retain(|i| {
        let Some(id) = i.item.map(ItemId) else { return true };
        inside.get(&id).copied().unwrap_or_else(|| {
            // Anchored in text: its frame is in scope, and it prints there. One no frame shows (its
            // text is overset) stays in.
            let host = hosts.get_or_insert_with(|| Hosts::new(d, cache)).of(id);
            host.is_none_or(|h| (scope.non_printing || h.prints) && inside.get(&h.frame).copied().unwrap_or(true))
        })
    });
}

/// Every object on the spreads and parent spreads, and whether it is in `scope`. An object inside
/// a group or frame that is outside is outside too.
fn objects(d: &Document, scope: Scope) -> HashMap<ItemId, bool> {
    let mut out = HashMap::new();
    for sp in &d.spreads {
        for it in &sp.items {
            walk(scope, sp, it, Affine::IDENTITY, !scope.skips_layer(d, it), &mut out);
        }
    }
    let hidden = if scope.non_printing { BTreeSet::new() } else { hidden_parent_pages(d) };
    for (pi, sp) in d.parents.iter().enumerate() {
        for it in &sp.items {
            let page = sp.page_at_x(it.bounds().center().x).unwrap_or(0);
            walk(scope, sp, it, Affine::IDENTITY, !scope.skips_layer(d, it) && !hidden.contains(&(pi, page)), &mut out);
        }
    }
    out
}

/// Objects that don't print are the nonprinting ones, those that are hidden, and the states of a
/// multi-state object that don't show.
fn walk(scope: Scope, sp: &Spread, it: &Item, parent: Affine, inside: bool, out: &mut HashMap<ItemId, bool>) {
    let inside = inside && (scope.non_printing || item_exported(it)) && (scope.pasteboard || touches_page(sp, it, parent));
    out.insert(it.id, inside);
    each_child(it, &mut |child, drawn| walk(scope, sp, child, parent * it.xf, inside && (scope.non_printing || drawn), out));
}

/// The objects in `it`, each with whether the PDF export draws it there.
fn each_child(it: &Item, f: &mut dyn FnMut(&Item, bool)) {
    let drawn: HashSet<ItemId> = drawn_children(it).map(|c| c.id).collect();
    for child in it.children() {
        f(child, drawn.contains(&child.id));
    }
}

/// The frame that shows an object anchored in text.
#[derive(Clone, Copy, Debug)]
pub(super) struct Host {
    /// On a spread or a parent spread.
    pub frame: ItemId,
    /// Neither the object nor anything it is in, up to the frame, is left out of the export.
    pub prints: bool,
}

/// Where the objects anchored in text are shown, found in one pass over the composed stories that
/// have any.
pub(super) struct Hosts(HashMap<ItemId, Host>);

impl Hosts {
    pub(super) fn new(d: &Document, cache: &Cache) -> Self {
        fn add(it: &Item, frame: ItemId, prints: bool, out: &mut HashMap<ItemId, Host>) {
            let prints = prints && item_exported(it);
            out.entry(it.id).or_insert(Host { frame, prints });
            each_child(it, &mut |child, drawn| add(child, frame, prints && drawn, out));
        }
        let owners: BTreeSet<_> = d.anchored_items().into_iter().map(|(owner, _)| owner).collect();
        let mut out = HashMap::new();
        for owner in owners {
            for top in &cache.get(d, owner, None).frames {
                // Objects in its footnotes and cells are in the same frame.
                let mut pending = vec![top];
                while let Some(frame) = pending.pop() {
                    for o in &frame.objects {
                        add(&o.object.item, top.frame, true, &mut out);
                    }
                    pending.extend(frame.notes.iter().flat_map(|n| &n.text.frames));
                    pending.extend(frame.tables.iter().flat_map(|t| &t.cells).flat_map(|c| &c.text.frames));
                }
            }
        }
        Hosts(out)
    }

    /// The host of anchored object `id`, outside every frame that is anchored itself; `None` when
    /// no frame shows it.
    pub(super) fn of(&self, id: ItemId) -> Option<Host> {
        let mut host = *self.0.get(&id)?;
        // A file can anchor a frame in its own text.
        for _ in 0..self.0.len() {
            let Some(outer) = self.0.get(&host.frame) else { return Some(host) };
            host = Host { frame: outer.frame, prints: host.prints && outer.prints };
        }
        None
    }
}

fn touches_page(sp: &Spread, it: &Item, parent: Affine) -> bool {
    let bounds = parent.transform_rect_bbox(it.bounds());
    sp.pages.iter().any(|page| overlap(bounds, page.bounds()))
}

/// Whether an object with `bounds` on `sp` reaches a page or its bleed: the export draws no more.
pub(super) fn reaches_output(d: &Document, sp: &Spread, bounds: Rect) -> bool {
    let bleed = sp.bleed_rect(d.settings.bleed);
    sp.pages.iter().map(designcraft_doc::Page::bounds).chain(bleed).any(|area| overlap(bounds, area))
}

/// Whether `a` reaches into `page`. A line, whose bounds have no height or no width, does too.
pub(super) fn overlap(a: Rect, page: Rect) -> bool {
    a.x1 > page.x0 && a.x0 < page.x1 && a.y1 > page.y0 && a.y0 < page.y1
}

/// The parent pages (parent spread, page of it) whose objects no page shows because every page
/// based on them hides parent items. A parent page no page is based on is not among them.
fn hidden_parent_pages(d: &Document) -> BTreeSet<(usize, usize)> {
    let (mut shown, mut hidden) = (BTreeSet::new(), BTreeSet::new());
    for (si, sp) in d.spreads.iter().enumerate() {
        for (pi, page) in sp.pages.iter().enumerate() {
            let on = if page.show_parent_items { &mut shown } else { &mut hidden };
            on.extend(d.shown_parent_pages(SpreadRef::Doc(si), pi));
        }
    }
    hidden.difference(&shown).copied().collect()
}
