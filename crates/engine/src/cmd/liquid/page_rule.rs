//! The page rule of document pages and parent pages: set it and list it.

use std::collections::HashSet;

use designcraft_doc::{Document, LiquidRule, Page, SpreadRef};
use serde_json::{Value, json};

use super::effective_rule;
use crate::cmd::layout::parent_page_target;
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
            ["Layout", "Liquid Layout"],
            None,
            "{rule: off|scale|reCenter|guideBased|objectBased|controlledByParent (the parent page's rule), pages?: [1-based page numbers] | parent?: spread id, page?: 0-based page index in that parent (neither `pages` nor `parent`: every document page)} → {pages: how many, rule} — how objects follow when the pages change size; nothing moves now",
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

/// The pages a call names: document pages by number, one parent page, or every document page.
fn target_pages(d: &Document, p: &Value) -> Result<Vec<(SpreadRef, usize)>> {
    let given = |key: &str| p.get(key).filter(|v| !v.is_null());
    let numbers = match (given("pages"), given("parent")) {
        (Some(_), Some(_)) => return Err(bad(ID, "give `pages` or `parent`, not both")),
        (None, Some(_)) => {
            let (si, pi) = parent_page_target(d, p, ID)?;
            return Ok(vec![(SpreadRef::Parent(si), pi)]);
        }
        _ if given("page").is_some() => return Err(bad(ID, "`page` goes with `parent`; document pages are `pages`")),
        (None, None) => return Ok(every_document_page(d)),
        (Some(numbers), None) => numbers,
    };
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
    let mut seen = HashSet::new();
    pages.retain(|at| seen.insert(*at));
    Ok(pages)
}

fn every_document_page(d: &Document) -> Vec<(SpreadRef, usize)> {
    d.spreads.iter().enumerate().flat_map(|(si, sp)| (0..sp.pages.len()).map(move |pi| (SpreadRef::Doc(si), pi))).collect()
}

/// The stored and the effective rule of every document page and parent page.
fn page_rules(d: &Document) -> Vec<Value> {
    let row = |page: Value, sr: SpreadRef, pi: usize, pg: &Page| json!({"page": page, "rule": pg.liquid, "effective": effective_rule(d, sr, pi)});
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
