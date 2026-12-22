//! The page rule of document pages and parent pages: set it and list it.

use std::collections::HashSet;

use designcraft_doc::{Document, LiquidRule, Page, SpreadRef};
use serde_json::{Value, json};

use crate::cmd::layout::{parent_page_target, parents_param};
use crate::cmd::{CommandSpec, bad, cmd, has_doc};
use crate::{Result, Session};

const ID: &str = "liquid.pageRule";

/// The `rule` parameter of command `id`.
pub(super) fn rule_param(p: &Value, id: &str) -> Result<LiquidRule> {
    serde_json::from_value(p.get("rule").cloned().unwrap_or_default())
        .map_err(|_| bad(id, "`rule`: off|scale|reCenter|guideBased|objectBased|controlledByParent"))
}

pub(super) fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            "liquid.pageRule",
            "Liquid Page Rule",
            [],
            None,
            "{rule: off|scale|reCenter|guideBased|objectBased|controlledByParent (the parent page's rule), pages?: [1-based page numbers] | parents?: [id|\"A-Parent\"|\"A\"] (each of their pages) | parent?: spread id, page?: 0-based page index in that parent (none of these: every document page)} → {pages: how many, rule} — how objects follow when the pages change size; nothing moves now",
            has_doc,
            set_rule
        ),
        cmd!(
            query "liquid.pageRules",
            "Liquid Page Rules",
            [],
            None,
            "{} → [{page: 1-based | {parent: spread id, page: 0-based}, rule, effective: the rule it follows (the parent page's for controlledByParent, off without one)}] — of every document page, then every parent page",
            has_doc,
            |s, _| Ok(Value::Array(page_rules(&s.doc()?.doc)))
        ),
    ]
}

fn set_rule(s: &mut Session, p: &Value) -> Result<Value> {
    let rule = rule_param(p, ID)?;
    let d = &s.doc()?.doc;
    let pages = target_pages(d, p)?;
    let done = json!({"pages": pages.len(), "rule": rule});
    let stored = |&(sr, pi): &(SpreadRef, usize)| d.spread(sr).and_then(|sp| sp.pages.get(pi)).map(|pg| pg.liquid);
    if pages.iter().all(|at| stored(at) == Some(rule)) {
        return Ok(done);
    }
    s.edit(|d, _| {
        for (sr, pi) in pages {
            if let Some(pg) = d.spread_mut(sr).and_then(|sp| sp.pages.get_mut(pi)) {
                pg.liquid = rule;
            }
        }
        Ok(done)
    })
}

/// The pages a call names, each once: document pages by number, the pages of parents, one parent page, or every document
/// page.
fn target_pages(d: &Document, p: &Value) -> Result<Vec<(SpreadRef, usize)>> {
    let given = |key: &str| p.get(key).filter(|v| !v.is_null());
    let (pages, parents, parent) = (given("pages"), given("parents"), given("parent"));
    if [pages, parents, parent].iter().flatten().count() > 1 {
        return Err(bad(ID, "give only one of `pages`, `parent` and `parents`"));
    }
    if parent.is_some() {
        let (si, pi) = parent_page_target(d, p, ID)?;
        return Ok(vec![(SpreadRef::Parent(si), pi)]);
    }
    if given("page").is_some() {
        return Err(bad(ID, "`page` goes with `parent`; document pages are `pages`"));
    }
    let mut found = match (pages, parents) {
        (Some(numbers), _) => numbered_pages(d, numbers)?,
        (None, Some(_)) => pages_of_parents(d, p)?,
        (None, None) => every_document_page(d),
    };
    let mut seen = HashSet::new();
    found.retain(|at| seen.insert(*at));
    Ok(found)
}

fn numbered_pages(d: &Document, numbers: &Value) -> Result<Vec<(SpreadRef, usize)>> {
    let numbers = numbers.as_array().filter(|a| !a.is_empty()).ok_or_else(|| bad(ID, "`pages` are page numbers"))?;
    let mut pages = Vec::with_capacity(numbers.len());
    for n in numbers {
        if !n.is_i64() && !n.is_u64() {
            return Err(bad(ID, "`pages` are page numbers"));
        }
        let index = n.as_u64().and_then(|n| usize::try_from(n).ok()).and_then(|n| n.checked_sub(1));
        let (si, pi) = index.and_then(|i| d.page_loc(i)).ok_or_else(|| bad(ID, format!("no page {n}")))?;
        pages.push((SpreadRef::Doc(si), pi));
    }
    Ok(pages)
}

fn pages_of_parents(d: &Document, p: &Value) -> Result<Vec<(SpreadRef, usize)>> {
    let ids = parents_param(ID, d, p)?.unwrap_or_default();
    let found = ids.iter().filter_map(|id| d.parent_index(*id)).filter_map(|si| Some((si, d.parents.get(si)?.pages.len())));
    Ok(found.flat_map(|(si, count)| (0..count).map(move |pi| (SpreadRef::Parent(si), pi))).collect())
}

fn every_document_page(d: &Document) -> Vec<(SpreadRef, usize)> {
    d.spreads.iter().enumerate().flat_map(|(si, sp)| (0..sp.pages.len()).map(move |pi| (SpreadRef::Doc(si), pi))).collect()
}

/// The stored and the effective rule of every document page and parent page.
fn page_rules(d: &Document) -> Vec<Value> {
    let row = |page: Value, sr: SpreadRef, pi: usize, pg: &Page| json!({"page": page, "rule": pg.liquid, "effective": d.effective_page_rule(sr, pi)});
    let mut rows = Vec::new();
    for (si, sp) in d.spreads.iter().enumerate() {
        for (pi, pg) in sp.pages.iter().enumerate() {
            rows.push(row(json!(rows.len() + 1), SpreadRef::Doc(si), pi, pg));
        }
    }
    for (si, sp) in d.parents.iter().enumerate() {
        rows.extend(sp.pages.iter().enumerate().map(|(pi, pg)| row(json!({"parent": sp.id.0, "page": pi}), SpreadRef::Parent(si), pi, pg)));
    }
    rows
}
