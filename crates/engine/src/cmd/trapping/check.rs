//! What to look at before printing with traps, and the memory that takes.

use designcraft_doc::OutputKind;
use serde_json::{Value, json};

use crate::cmd::export::effective_params;
use crate::cmd::print::bool_opt;
use crate::cmd::print::color::ColorMode;
use crate::cmd::print::separation::plate_resolution;
use crate::cmd::{CommandSpec, bad, cmd, has_doc};
use crate::trapping::checklist::{Job, checklist, most_needed, printed_sheets};
use crate::{Result, Session};

const CHECK: &str = "trap.check";
const ESTIMATE: &str = "trap.estimate";

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(query "trap.check", "Trapping Checklist", [], None,
        "{colorMode?, plateResolution?, spreads? (as file.print; default the print settings stored with the document, else its defaults)} → {items: [{id: engine|colorMode|preflight|preset|assignments|resolution|inks|memory|printerDescription, label, state: ready|check|notReady|info, text}]}: what to look at before the document is printed with traps. An `id` can come more than once, as `preset` does for every preset in use. Nothing is stored",
        has_doc, |s, p| {
            let p = &settings(s, CHECK, p)?;
            let separations = ColorMode::resolve(CHECK, p)? == ColorMode::Separations;
            let (dpi, spreads) = (plate_resolution(CHECK, p)?, bool_opt(CHECK, p, "spreads", false)?);
            let errors = crate::cmd::preflight::check_active(s)?.iter().filter(|issue| issue.severity == "error").count();
            Ok(json!({"items": checklist(&s.doc()?.doc, Job { separations, spreads, dpi, errors })}))
        }),
        cmd!(query "trap.estimate", "Trapping Memory Estimate", [], None,
        "{plateResolution?, spreads? (as file.print; default the print settings stored with the document, else its defaults)} → {page: 1-based position (of a spread's first page) | null (no page is trapped), dpi, memoryBytes, bands, bandRows}: the memory it takes to trap the page or spread of the document that needs most, and the resolution its plates are made at. One that needs more than trapping may take is an error that says what to change",
        has_doc, |s, p| {
            let p = &settings(s, ESTIMATE, p)?;
            let dpi = plate_resolution(ESTIMATE, p)?;
            let doc = &s.doc()?.doc;
            let sheets = printed_sheets(doc, bool_opt(ESTIMATE, p, "spreads", false)?);
            let need = most_needed(doc, &sheets, dpi).map_err(|e| bad(ESTIMATE, e))?;
            let Some(need) = need else { return Ok(json!({"page": null, "dpi": dpi, "memoryBytes": 0, "bands": 0, "bandRows": 0})) };
            let mut result = need.estimate.to_json();
            result["page"] = json!(need.page);
            result["dpi"] = json!((need.dpi * 10.0).round() / 10.0);
            Ok(result)
        }),
    ]
}

/// `p` over the print settings the document keeps.
fn settings(s: &Session, id: &str, p: &Value) -> Result<Value> {
    let mut p = p.as_object().cloned().unwrap_or_default();
    p.insert("useDocumentSettings".into(), json!(true));
    effective_params(s, id, OutputKind::Print, &Value::Object(p))
}
