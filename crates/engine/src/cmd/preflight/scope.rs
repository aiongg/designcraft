//! Which objects a preflight looks at: the layers, and whether nonprinting objects and objects on
//! the pasteboard count.

use std::collections::{BTreeSet, HashMap};

use designcraft_compose::Cache;
use designcraft_doc::{Document, Item, ItemId, Spread, SpreadRef};
use designcraft_geom::{Affine, Rect};
use serde::{Deserialize, Serialize};

use super::{Issue, overset_location};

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
    /// Objects set to nonprinting, and parent page objects on pages that all hide them.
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
    let mut inside = objects(d, scope);
    issues.retain(|i| {
        let Some(id) = i.item.map(ItemId) else { return true };
        if let Some(known) = inside.get(&id) {
            return *known;
        }
        let found = anchored(d, cache, scope, &inside, id);
        inside.insert(id, found);
        found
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

fn walk(scope: Scope, sp: &Spread, it: &Item, parent: Affine, inside: bool, out: &mut HashMap<ItemId, bool>) {
    let inside = inside && (scope.non_printing || !it.nonprinting) && (scope.pasteboard || touches_page(sp, it, parent));
    out.insert(it.id, inside);
    for child in it.children() {
        walk(scope, sp, child, parent * it.xf, inside, out);
    }
}

fn touches_page(sp: &Spread, it: &Item, parent: Affine) -> bool {
    let bounds = parent.transform_rect_bbox(it.bounds());
    sp.pages.iter().any(|page| overlap(bounds, page.bounds()))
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

/// Whether an object anchored in text is in `scope`: its frame is, and neither it nor a group
/// around it is nonprinting. One no frame shows (its text is overset) stays in.
fn anchored(d: &Document, cache: &Cache, scope: Scope, inside: &HashMap<ItemId, bool>, id: ItemId) -> bool {
    if !scope.non_printing {
        let mut nonprinting = false;
        for (_, it) in d.anchored_items().into_iter().filter(|(_, it)| it.nonprinting) {
            it.walk(&mut |inner| nonprinting |= inner.id == id);
        }
        if nonprinting {
            return false;
        }
    }
    let host = overset_location(d, cache, id).map(|(host, _, _)| host);
    host.and_then(|host| inside.get(&host).copied()).unwrap_or(true)
}
