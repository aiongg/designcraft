//! What the system's print queues offer: `file.printers`, `file.printerMedia` and `file.printerOptions`.

use serde_json::{Value, json};

use super::driver::queue_layout_warnings;
use crate::cmd::{bad, str_param};
use crate::{Result, Session};

pub(super) fn printers() -> Value {
    let printers = craft_print::printer_queues();
    let default = printers.iter().find(|p| p.default).map(|p| p.name.clone());
    let names: Vec<_> = printers.into_iter().map(|p| p.name).collect();
    json!({"printers": names, "default": default})
}

/// The paper sizes the queue `printer` offers, by their CUPS key, with their sides in points.
#[cfg(unix)]
pub(super) fn printer_media(_s: &mut Session, p: &Value) -> Result<Value> {
    let printer = str_param(p, "printer").ok_or_else(|| bad("file.printerMedia", "choose a printer"))?;
    let catalog = craft_print::cups::media_catalog(printer);
    Ok(
        json!({"sizes": catalog.sizes.iter().map(|size| json!({"key": size.key, "label": size.label, "width": size.width, "height": size.height})).collect::<Vec<_>>(), "default": catalog.default}),
    )
}

/// Whether the queue `printer` takes a PDF as it is; `None` when that isn't known.
///
/// Stands in for `craft_print::printer_accepts_pdf` (craft-libs#10683) until the pinned craft-libs has it, and asks no
/// printer. The real one may wait for a printer on the network.
fn printer_accepts_pdf(_printer: &str) -> Option<bool> {
    None
}

/// `file.printerCapabilities`.
pub(super) fn printer_capabilities(_s: &mut Session, p: &Value) -> Result<Value> {
    const ID: &str = "file.printerCapabilities";
    let printer = str_param(p, "printer")
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .ok_or_else(|| bad(ID, "`printer` must be a non-empty printer name"))?;
    // The web build lists no printers.
    if !cfg!(target_arch = "wasm32") && !craft_print::printer_queues().iter().any(|queue| queue.name == printer) {
        return Err(bad(ID, format!("unknown printer `{printer}`")));
    }
    Ok(capabilities(printer_accepts_pdf(printer)))
}

/// The capabilities of a printer that `takes_pdf`, as far as that is known.
pub(super) fn capabilities(takes_pdf: Option<bool>) -> Value {
    match takes_pdf {
        Some(pdf) => json!({"pdf": pdf}),
        None if cfg!(unix) => json!({"pdf": null, "reason": "It is not known whether the printer takes PDF"}),
        None => json!({"pdf": null, "reason": "This system does not report whether the printer takes PDF"}),
    }
}

pub(super) fn printer_options(_s: &mut Session, p: &Value) -> Result<Value> {
    let printer = str_param(p, "printer")
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| bad("file.printerOptions", "`printer` must be a non-empty printer name"))?;
    let options = craft_print::printer_options(printer);
    let warnings = queue_layout_warnings(printer, &options, None);
    let options: Vec<Value> = options
        .into_iter()
        .map(|opt| {
            let choices: Vec<Value> = opt.choices.into_iter().map(|(value, label)| json!({"value": value, "label": label})).collect();
            json!({
                "key": opt.key,
                "label": opt.label,
                "group": opt.group,
                "default": opt.default,
                "choices": choices,
            })
        })
        .collect();
    Ok(json!({"printer": printer, "options": options, "warnings": warnings}))
}
