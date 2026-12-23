//! Custom Style Mapping: a document's own rules for the styles of content linked from a document.

use std::collections::BTreeSet;

use designcraft_doc::{Document, StyleKind, StyleMapping, StyleRule};
use serde_json::{Value, json};

use crate::cmd::{CommandSpec, bad, cmd, has_doc, str_param};
use crate::{Result, Session};

/// The most rules for one source and kind.
const MAX_RULES: usize = 200;

const SET: &str = "style.mapping.set";

fn rules_param(p: &Value) -> Result<Vec<StyleRule>> {
    let list = p.get("rules").and_then(Value::as_array).ok_or_else(|| bad(SET, "`rules` must be a list"))?;
    if list.len() > MAX_RULES {
        return Err(bad(SET, format!("at most {MAX_RULES} rules for one kind of style")));
    }
    list.iter()
        .map(|rule| {
            let text = |key: &str| rule.get(key).and_then(Value::as_str).filter(|n| !n.is_empty()).map(str::to_string);
            match (text("from"), text("to")) {
                (Some(from), Some(to)) => Ok(StyleRule { from, to, group: rule.get("group").and_then(Value::as_bool).unwrap_or(false) }),
                _ => Err(bad(SET, "a rule needs `from` and `to`")),
            }
        })
        .collect()
}

/// Can `rules` map styles of `kind` into `d`?
fn check_rules(d: &Document, kind: StyleKind, rules: &[StyleRule]) -> Result<()> {
    let mut seen = BTreeSet::new();
    for rule in rules {
        let what = if rule.group { "group" } else { "style" };
        if rule.from == rule.to {
            return Err(bad(SET, format!("{what} {} is mapped to itself", rule.from)));
        }
        if !seen.insert((rule.group, rule.from.as_str())) {
            return Err(bad(SET, format!("{what} {} is mapped twice", rule.from)));
        }
        let there = if rule.group { d.styles.groups_of(kind).contains(&rule.to) } else { d.styles.has(kind, &rule.to) };
        if !there {
            return Err(bad(SET, format!("{what} {} doesn't exist in this document", rule.to)));
        }
    }
    Ok(())
}

/// The rules `p` sets for one source and kind, checked against the active document.
fn mapping_param(s: &Session, p: &Value) -> Result<StyleMapping> {
    let kind = match str_param(p, "kind").and_then(StyleKind::parse) {
        Some(StyleKind::Object) => return Err(bad(SET, "object styles are matched by name only")),
        Some(kind) => kind,
        None => return Err(bad(SET, "`kind` must be paragraph, character, cell or table")),
    };
    let source = match p.get("source") {
        None | Some(Value::Null) => String::new(),
        Some(v) => v.as_str().map(str::to_string).ok_or_else(|| bad(SET, "`source` must be a document's link id, or empty"))?,
    };
    let rules = rules_param(p)?;
    let d = &s.doc()?.doc;
    check_rules(d, kind, &rules)?;
    // Content of this document has the empty source, whichever way it is named.
    let source = if source == d.link_id { String::new() } else { source };
    let named = str_param(p, "sourceName").map(str::to_string);
    let open = || s.docs.iter().find(|st| !source.is_empty() && st.doc.link_id == source).map(crate::DocState::title);
    let before = || d.style_mappings.iter().find(|m| m.source == source && m.kind == kind).map(|m| m.source_name.clone());
    let source_name = named.or_else(open).or_else(before).unwrap_or_default();
    Ok(StyleMapping { source, source_name, kind, rules })
}

fn set(s: &mut Session, p: &Value) -> Result<Value> {
    let given = match p.get("mappings").filter(|v| !v.is_null()) {
        None => vec![mapping_param(s, p)?],
        Some(list) => {
            let list = list.as_array().ok_or_else(|| bad(SET, "`mappings` must be a list"))?;
            list.iter().map(|p| mapping_param(s, p)).collect::<Result<Vec<_>>>()?
        }
    };
    let count: usize = given.iter().map(|m| m.rules.len()).sum();
    let before = &s.doc()?.doc.style_mappings;
    let mut all = before.clone();
    for new in given {
        let at = all.iter().position(|m| m.source == new.source && m.kind == new.kind);
        match (at, new.rules.is_empty()) {
            (Some(at), true) => drop(all.remove(at)),
            (Some(at), false) => {
                if let Some(old) = all.get_mut(at) {
                    *old = new;
                }
            }
            (None, true) => {}
            (None, false) => all.push(new),
        }
    }
    if all != *before {
        s.edit(|d, _| {
            d.style_mappings = all;
            Ok(())
        })?;
    }
    Ok(json!({"rules": count}))
}

/// `style.mapping.list`: the rules, and the documents that can be a source: this one, the open ones
/// and those that have rules.
fn list(s: &mut Session, _: &Value) -> Result<Value> {
    let d = &s.doc()?.doc;
    let mut sources = vec![json!({"source": "", "name": "", "open": true})];
    let mut seen: BTreeSet<&str> = [d.link_id.as_str(), ""].into();
    for st in s.docs.iter().filter(|st| !st.doc.link_id.is_empty()) {
        if seen.insert(&st.doc.link_id) {
            sources.push(json!({"source": st.doc.link_id, "name": st.title(), "open": true}));
        }
    }
    for m in &d.style_mappings {
        if seen.insert(&m.source) {
            sources.push(json!({"source": m.source, "name": m.source_name, "open": false}));
        }
    }
    Ok(json!({"mappings": d.style_mappings, "sources": sources}))
}

pub(super) fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            "style.mapping.set",
            "Custom Style Mapping",
            [],
            None,
            "{source?: the link id of the document the content comes from (content.links' parent.documentId, or style.mapping.list); empty or left out: this document, sourceName?, kind: paragraph|character|cell|table (object styles are matched by name only), rules: [{from, to, group?: bool (both are style groups: each style of `from` takes the one of its name in `to`)}] (at most 200; an empty list removes them)} or {mappings: [several of these, all of them set or none]} — the styles that content linked or placed from there takes here, instead of the ones of its names; replaces that source's rules for the kind. A rule needs a style or group of this document to map to → {rules}",
            has_doc,
            set
        ),
        cmd!(query "style.mapping.list", "Custom Style Mappings", [], None,
            "{} → {mappings: [{source, sourceName, kind, rules: [{from, to, group?}]}], sources: [{source, name, open}]} — the first source, with no name, is this document", has_doc, list),
    ]
}
