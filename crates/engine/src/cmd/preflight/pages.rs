//! Which issues a page range lists, and how many of each kind a row limit leaves.

use std::collections::{BTreeMap, HashMap, HashSet};

use designcraft_doc::page_range::{PageNumbering, resolve_page_range};
use designcraft_doc::{Document, ItemId, SpreadRef};
use serde::Serialize;

use super::{Issue, Scope, info};

/// The pages `text` names (0-based) in `d`, as the Print dialog reads a range. `None` is every
/// page: empty text or `all`. The error is a sentence.
pub fn read_range(d: &Document, text: &str, numbering: PageNumbering) -> Result<Option<Vec<usize>>, String> {
    let text = text.trim();
    if text.is_empty() || text.eq_ignore_ascii_case("all") {
        return Ok(None);
    }
    match resolve_page_range(Some(d), text, d.page_count(), numbering) {
        Ok(pages) if pages.is_empty() => Err(format!("`{text}` names no page")),
        Ok(pages) => Ok(Some(pages)),
        Err(e) => Err(e.to_string()),
    }
}

/// The document pages an object on a parent page belongs to.
#[derive(Default)]
struct OnParent {
    /// Those that show it.
    shown: Vec<usize>,
    /// Those based on its parent page that hide parent objects.
    hidden: Vec<usize>,
}

/// The pages of each item of `issues` that is on a parent page.
fn on_parents(d: &Document, issues: &[Issue]) -> HashMap<ItemId, OnParent> {
    let wanted: HashSet<ItemId> = issues.iter().filter_map(|i| i.item.map(ItemId)).collect();
    let mut out: HashMap<ItemId, OnParent> = HashMap::new();
    if wanted.is_empty() {
        return out;
    }
    // By parent page, for the pages that hide its objects.
    let mut by_parent: BTreeMap<(usize, usize), Vec<ItemId>> = BTreeMap::new();
    for (pi, sp) in d.parents.iter().enumerate() {
        for it in &sp.items {
            let page = sp.page_at_x(it.bounds().center().x).unwrap_or(0);
            it.walk(&mut |it| {
                if wanted.contains(&it.id) {
                    out.insert(it.id, OnParent::default());
                    by_parent.entry((pi, page)).or_default().push(it.id);
                }
            });
        }
    }
    if out.is_empty() {
        return out;
    }
    let mut at = 0;
    for (si, sp) in d.spreads.iter().enumerate() {
        for (pi, page) in sp.pages.iter().enumerate() {
            if page.show_parent_items {
                for shown in d.shown_parent_items(SpreadRef::Doc(si), pi) {
                    shown.item.walk(&mut |it| {
                        if let Some(on) = out.get_mut(&it.id) {
                            on.shown.push(at);
                        }
                    });
                }
            } else {
                for id in d.shown_parent_pages(SpreadRef::Doc(si), pi).iter().filter_map(|p| by_parent.get(p)).flatten() {
                    if let Some(on) = out.get_mut(id) {
                        on.hidden.push(at);
                    }
                }
            }
            at += 1;
        }
    }
    out
}

/// Drops the issues of parent page objects no page shows. With nonprinting objects in `scope`,
/// one that is only hidden (Hide Parent Items) stays.
pub(super) fn retain_shown_parent_items(d: &Document, scope: Scope, issues: &mut Vec<Issue>) {
    let parents = on_parents(d, issues);
    issues.retain(|i| {
        let on = i.item.and_then(|id| parents.get(&ItemId(id)));
        on.is_none_or(|on| !on.shown.is_empty() || (scope.non_printing && !on.hidden.is_empty()))
    });
}

/// Whether a list limited to `pages` (0-based) has each of `issues`: those of one of the pages,
/// those of parent page objects one of them shows, and those that belong to no page.
pub fn listed(d: &Document, issues: &[Issue], pages: &[usize]) -> Vec<bool> {
    let mut wanted = vec![false; d.page_count()];
    for page in pages {
        if let Some(w) = wanted.get_mut(*page) {
            *w = true;
        }
    }
    let on = |page: &usize| wanted.get(*page).copied().unwrap_or(false);
    let parents = on_parents(d, issues);
    issues
        .iter()
        .map(|i| match i.item.and_then(|id| parents.get(&ItemId(id))) {
            Some(p) if p.shown.is_empty() => p.hidden.iter().any(on),
            Some(p) => p.shown.iter().any(on),
            None => i.page.as_ref().is_none_or(on),
        })
        .collect()
}

/// A kind of which a row limit leaves some out.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Capped {
    pub kind: &'static str,
    pub total: usize,
    pub shown: usize,
}

/// `issues` with at most `limit` of each kind, the first ones as the panel orders them, and the
/// kinds that lost some.
pub fn limited(issues: Vec<Issue>, limit: usize) -> (Vec<Issue>, Vec<Capped>) {
    let mut left_out = HashSet::new();
    let mut capped = Vec::new();
    for k in info::grouped(&issues).into_iter().flat_map(|c| c.kinds) {
        let rest = k.rows.get(limit..).unwrap_or_default();
        if !rest.is_empty() {
            left_out.extend(rest.iter().copied());
            capped.push(Capped { kind: k.kind, total: k.rows.len(), shown: limit });
        }
    }
    let kept = issues.into_iter().enumerate().filter(|(i, _)| !left_out.contains(i)).map(|(_, issue)| issue).collect();
    (kept, capped)
}
