//! Spread Flattening (Pages panel): whether a spread follows the output's flattener preset, is output
//! without its transparency, or is flattened with settings of its own.

use designcraft_doc::{Document, FlattenerSettings, SpreadFlatten};
use serde_json::{Value, json};

use super::{CommandSpec, bad, cmd, has_doc};
use crate::{Result, Session, flattener};

const SET: &str = "layout.spreadFlattening";
const GET: &str = "layout.getSpreadFlattening";

pub(super) fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            "layout.spreadFlattening",
            "Spread Flattening",
            ["Layout", "Pages"],
            None,
            "{spreads: [0-based document spreads] (in a window, default: the spreads of the pages selected in the Pages panel), mode: default|none|custom, settings?: {rasterVectorBalance, lineArtPpi, gradientPpi, outlineText, outlineStrokes, clipComplexRegions} (custom; a setting left out takes its default), preset?: flattener preset to copy the settings from (custom, without `settings`)} — how PDF export, printing and Flattener Preview flatten these spreads: as the output's preset says (default), without the transparency of their objects (none; placed files keep theirs), or with settings of their own (custom), also where the other spreads keep their transparency live. A page edit that puts pages with different settings on one spread sets it to default; its result says so in `flatteningLost` ([1-based pages]) and `warnings` → {spreads: [{spread, override}]}",
            has_doc,
            set
        ),
        cmd!(
            query "layout.getSpreadFlattening",
            "Spread Flattening",
            [],
            None,
            "{spread?: 0-based document spread (default: every spread)} → {spreads: [{spread, override: default|none|custom, settings? (custom)}]}",
            has_doc,
            get
        ),
    ]
}

/// The document spread `v` names, as command `id` takes one.
fn spread_index(id: &str, d: &Document, v: &Value) -> Result<usize> {
    if v.get("kind").and_then(Value::as_str) == Some("parent") {
        return Err(bad(id, "parent spreads are not exported; they have no flattening override"));
    }
    let n = v.as_u64().ok_or_else(|| bad(id, format!("a spread is a whole number, not {v}")))?;
    usize::try_from(n).ok().filter(|si| *si < d.spreads.len()).ok_or_else(|| bad(id, format!("no such spread: {n}")))
}

/// The document spreads that `spreads` in `p`, the parameters of command `id`, lists: in order, each once.
pub fn flattening_spreads(id: &str, d: &Document, p: &Value) -> Result<Vec<usize>> {
    let list = p.get("spreads").and_then(Value::as_array).filter(|l| !l.is_empty()).ok_or_else(|| bad(id, "`spreads`: a list of spreads"))?;
    let mut spreads = list.iter().map(|v| spread_index(id, d, v)).collect::<Result<Vec<usize>>>()?;
    spreads.sort_unstable();
    spreads.dedup();
    Ok(spreads)
}

/// The override `p` asks for; `None` is Default.
fn wanted(s: &Session, p: &Value) -> Result<Option<SpreadFlatten>> {
    let given = |k: &str| p.get(k).filter(|v| !v.is_null());
    match given("mode").and_then(Value::as_str) {
        Some("default") => Ok(None),
        Some("none") => Ok(Some(SpreadFlatten::None)),
        Some("custom") => {
            let settings: FlattenerSettings = match (given("settings"), given("preset")) {
                (Some(v), _) => flattener::settings_object(SET, "settings", v)?,
                (None, Some(name @ Value::String(_))) => {
                    flattener::resolve_preset(s, SET, Some(name))?.ok_or_else(|| bad(SET, "`preset`: the name of a flattener preset"))?.settings
                }
                (None, Some(_)) => return Err(bad(SET, "`preset`: the name of a flattener preset")),
                (None, None) => return Err(bad(SET, "`settings` needed for mode custom")),
            };
            Ok(Some(SpreadFlatten::Custom { settings }))
        }
        _ => Err(bad(SET, "`mode`: default, none or custom")),
    }
}

fn set(s: &mut Session, p: &Value) -> Result<Value> {
    let d = &s.doc()?.doc;
    let spreads = flattening_spreads(SET, d, p)?;
    let flatten = wanted(s, p)?;
    let changes = spreads.iter().any(|si| d.spreads.get(*si).is_some_and(|sp| sp.flatten != flatten));
    // Without a change there is no undo step.
    if changes {
        s.edit(|d, _| {
            for si in &spreads {
                if let Some(sp) = d.spreads.get_mut(*si).filter(|sp| sp.flatten != flatten) {
                    std::sync::Arc::make_mut(sp).flatten = flatten;
                }
            }
            Ok(())
        })?;
    }
    let id = flattener::override_id(flatten);
    Ok(json!({"spreads": spreads.iter().map(|si| json!({"spread": si, "override": id})).collect::<Vec<_>>()}))
}

fn get(s: &mut Session, p: &Value) -> Result<Value> {
    let d = &s.doc()?.doc;
    let spreads: Vec<usize> = match p.get("spread") {
        None | Some(Value::Null) => (0..d.spreads.len()).collect(),
        Some(v) => vec![spread_index(GET, d, v)?],
    };
    let entries: Vec<Value> = spreads
        .into_iter()
        .filter_map(|si| Some((si, d.spreads.get(si)?.flatten)))
        .map(|(si, flatten)| {
            let mut entry = json!({"spread": si, "override": flattener::override_id(flatten)});
            if let Some(SpreadFlatten::Custom { settings }) = flatten {
                entry["settings"] = json!(settings);
            }
            entry
        })
        .collect();
    Ok(json!({"spreads": entries}))
}
