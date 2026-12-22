//! What to look at before printing with traps, and the memory that takes.

use serde_json::{Value, json};

use crate::cmd::{CommandSpec, bad, cmd, has_doc};
use crate::trapping::checklist::{DEFAULT_RESOLUTION, RESOLUTIONS, checklist, most_needed};
use crate::{Result, Session};

const CHECK: &str = "trap.check";
const ESTIMATE: &str = "trap.estimate";

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(query "trap.check", "Trapping Checklist", [], None,
        "{plateResolution?: dpi, 150–2400 = 600} → {items: [{id: engine|preflight|preset|assignments|resolution|inks|memory|printerDescription, label, state: ready|check|notReady|info, text}]}: what to look at before the document is printed with traps on plates of that resolution. An `id` can come more than once, as `preset` does for every preset in use. Nothing is stored",
        has_doc, |s, p| {
            let dpi = resolution(CHECK, p)?;
            let errors = crate::cmd::preflight::check(s, 150.0).iter().filter(|issue| issue.severity == "error").count();
            Ok(json!({"items": checklist(&s.doc()?.doc, dpi, errors)}))
        }),
        cmd!(query "trap.estimate", "Trapping Memory Estimate", [], None,
        "{plateResolution?: dpi, 150–2400 = 600} → {page: 1-based position | null (no page is trapped), dpi, memoryBytes, bands, bandRows}: the memory it takes to trap the page of the document that needs most, each page printed on its own, and the resolution its plates are made at. A page that needs more than trapping may take is an error that says what to change",
        has_doc, |s, p| {
            let dpi = resolution(ESTIMATE, p)?;
            let need = most_needed(&s.doc()?.doc, dpi).map_err(|e| bad(ESTIMATE, e))?;
            let Some(need) = need else { return Ok(json!({"page": null, "dpi": dpi, "memoryBytes": 0, "bands": 0, "bandRows": 0})) };
            let mut result = need.estimate.to_json();
            result["page"] = json!(need.page);
            result["dpi"] = json!((need.dpi * 10.0).round() / 10.0);
            Ok(result)
        }),
    ]
}

fn resolution(cmd: &str, p: &Value) -> Result<f64> {
    match p.get("plateResolution") {
        None | Some(Value::Null) => Ok(DEFAULT_RESOLUTION),
        Some(v) => v
            .as_f64()
            .filter(|dpi| RESOLUTIONS.contains(dpi))
            .ok_or_else(|| bad(cmd, format!("`plateResolution`: {} to {} dpi", RESOLUTIONS.start(), RESOLUTIONS.end()))),
    }
}
