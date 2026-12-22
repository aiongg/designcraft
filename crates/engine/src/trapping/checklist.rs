//! What to look at before a document is printed with traps, and the memory its pages take.

use std::collections::HashSet;

use designcraft_doc::Document;
use designcraft_doc::inks::InkType;
use designcraft_pdf::inks::{DocInk, InkKind, ink_list};
use designcraft_pdf::{PdfOptions, page_sheets};
use serde::Serialize;

use super::plates::{Estimate, Sheet, plate_size, width_warnings};
use super::{AVAILABLE, Effective, UNAVAILABLE, warnings};
use crate::presets::PresetKind as _;

/// How far something is ready for trapping.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum State {
    Ready,
    /// Works, but someone should look at it.
    Check,
    NotReady,
    /// Nothing to be ready.
    Info,
}

/// A line of the checklist.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Item {
    /// What the line is about, the same in every version.
    pub id: &'static str,
    pub label: String,
    pub state: State,
    pub text: String,
}

/// What trapping one page takes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Need {
    /// The 1-based position of the page, or of the first page of the spread.
    pub page: usize,
    /// The resolution its plates are made at.
    pub dpi: f64,
    pub estimate: Estimate,
}

/// The sheets of a print of `doc` with its bleed, a page or, with `spreads`, a spread each.
pub fn printed_sheets(doc: &Document, spreads: bool) -> Vec<Sheet> {
    let opts = PdfOptions { spreads, bleed: true, ..PdfOptions::default() };
    // Only a page too large for a PDF has none: the print refuses it too.
    page_sheets(doc, &opts).unwrap_or_default().iter().map(|page| Sheet::of(doc, page)).collect()
}

/// Of `sheets` of `doc`, the one that takes most to trap on plates asked for at `dpi`; `None` when none is trapped. An
/// error for a sheet that takes too much.
pub fn most_needed(doc: &Document, sheets: &[Sheet], dpi: f64) -> Result<Option<Need>, String> {
    let inks = ink_list(doc).iter().filter(|ink| ink.own_plate()).count();
    let mut seen = HashSet::new();
    let mut most: Option<Need> = None;
    for sheet in sheets.iter().filter(|sheet| sheet.traps(dpi)) {
        let Some(page) = sheet.areas.first().map(|area| area.page) else { continue };
        // Sheets of one size and the same presets take the same.
        let presets: Vec<String> = sheet.areas.iter().map(|area| area.effective.preset.clone()).collect();
        if !seen.insert((sheet.size.0.to_bits(), sheet.size.1.to_bits(), presets)) {
            continue;
        }
        let estimate = Estimate::new(sheet, dpi, inks).map_err(|e| format!("page {page}: {e}"))?;
        if most.is_none_or(|most| estimate.memory > most.estimate.memory) {
            most = Some(Need { page, dpi: plate_size(sheet.size, dpi).1, estimate });
        }
    }
    Ok(most)
}

/// What the checklist is made for.
#[derive(Clone, Copy, Debug)]
pub struct Job {
    /// Whether it prints separations, the only output that is trapped.
    pub separations: bool,
    pub spreads: bool,
    /// The plate resolution asked for.
    pub dpi: f64,
    /// The errors preflight found.
    pub errors: usize,
}

/// The checklist for printing `doc` as `job`.
pub fn checklist(doc: &Document, job: Job) -> Vec<Item> {
    let Job { separations, spreads, dpi, errors } = job;
    let item = |id, label: &str, state, text: String| Item { id, label: label.to_owned(), state, text };
    let mut out = Vec::new();
    if !AVAILABLE {
        out.push(item("engine", "Trapping", State::NotReady, UNAVAILABLE.to_owned()));
    }
    out.push(if separations {
        item("colorMode", "Color", State::Ready, "separations".into())
    } else {
        item("colorMode", "Color", State::NotReady, "choose Separations: composite output is never trapped".into())
    });
    out.push(match errors {
        0 => item("preflight", "Document", State::Ready, "preflight finds no errors".into()),
        1 => item("preflight", "Document", State::Check, "preflight finds 1 error".into()),
        n => item("preflight", "Document", State::Check, format!("preflight finds {n} errors")),
    });
    let sheets = printed_sheets(doc, spreads);
    presets(doc, &sheets, dpi, &mut out);
    out.push(inks(doc));
    out.push(match most_needed(doc, &sheets, dpi) {
        Ok(Some(need)) => {
            let megabytes = need.estimate.memory.div_ceil(1 << 20);
            item("memory", "Memory", State::Ready, format!("needs about {megabytes} MB, most for page {}", need.page))
        }
        Ok(None) => item("memory", "Memory", State::Info, "no page is trapped".into()),
        Err(e) => item("memory", "Memory", State::NotReady, e),
    });
    out.push(item(
        "printerDescription",
        "Printer description file",
        State::Info,
        "not needed: plates are made by DesignCraft, not the printer driver".into(),
    ));
    out
}

/// A line for each preset a page uses, one for the pages whose preset can't be used, and one for the widths.
fn presets(doc: &Document, sheets: &[Sheet], dpi: f64, out: &mut Vec<Item>) {
    let mut used: Vec<&Effective> = Vec::new();
    let mut lowest = dpi;
    for sheet in sheets {
        for area in &sheet.areas {
            if area.effective.trapped() {
                lowest = lowest.min(plate_size(sheet.size, dpi).1);
            }
            if !used.iter().any(|used| used.preset == area.effective.preset) {
                used.push(&area.effective);
            }
        }
    }
    let mut under_a_pixel = Vec::new();
    for effective in &used {
        let text = match &effective.settings {
            Some(settings) => {
                under_a_pixel.extend(width_warnings(settings, lowest).into_iter().map(|w| format!("{}: {w}", effective.preset)));
                let summary: Vec<String> = settings.summary().into_iter().map(|(label, value)| format!("{label}: {value}")).collect();
                format!("{}. Confirm these settings with your print provider", summary.join("; "))
            }
            None => "pages with it are not trapped".into(),
        };
        out.push(Item { id: "preset", label: format!("Trap preset {}", effective.preset), state: State::Info, text });
    }
    let faults = warnings(doc);
    if !faults.is_empty() {
        out.push(Item { id: "assignments", label: "Page assignments".into(), state: State::Check, text: faults.join("; ") });
    }
    if used.iter().any(|used| used.trapped()) {
        let (state, text) = if under_a_pixel.is_empty() {
            (State::Ready, format!("{lowest:.0} dpi is enough for the trap widths"))
        } else {
            (State::Check, under_a_pixel.join("; "))
        };
        out.push(Item { id: "resolution", label: "Plate resolution".into(), state, text });
    }
}

/// The spot inks whose density nobody has typed. Transparent ones, varnishes among them, trap by no density. Nothing tells
/// whether someone looked at a type left at its default, so a typed density is enough.
fn inks(doc: &Document) -> Item {
    let to_review = |ink: &DocInk| {
        let is_spot = !matches!(ink.kind, InkKind::Process(_));
        let typed = doc.inks.settings(&ink.name).is_some_and(|s| s.neutral_density.is_some());
        is_spot && ink.own_plate() && ink.print && ink.ink_type != InkType::Transparent && !typed
    };
    let names: Vec<String> = ink_list(doc).into_iter().filter(to_review).map(|ink| ink.name).collect();
    let (state, text) = if names.is_empty() {
        (State::Ready, "no spot ink has a density to review".into())
    } else {
        (State::Check, format!("review the neutral density and type of {} in the Ink Manager", names.join(", ")))
    };
    Item { id: "inks", label: "Ink settings".into(), state, text }
}
