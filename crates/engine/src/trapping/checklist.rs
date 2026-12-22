//! What to look at before a document is printed with traps, and the memory its pages take.

use std::collections::HashSet;

use designcraft_doc::{Document, Page};
use designcraft_geom::{Point, Rect};
use serde::Serialize;

use super::plates::{Estimate, Sheet, width_warnings};
use super::{AVAILABLE, Effective, SheetArea, UNAVAILABLE, effective, warnings};
use crate::presets::PresetKind as _;

/// The plate resolutions a job can ask for, in dpi.
pub const RESOLUTIONS: std::ops::RangeInclusive<f64> = 150.0..=2400.0;
/// The plate resolution of a job that asks for none.
pub const DEFAULT_RESOLUTION: f64 = 600.0;

/// The widest plate and the most pixels of one, which craft-prepress lowers the resolution to.
const MAX_PLATE_WIDTH: f64 = 8192.0;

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

/// The size in pixels of plates of a `width` by `height` pt page asked for at `dpi`, and the dpi they are made at.
pub fn plate_size(width: f64, height: f64, dpi: f64) -> ((u32, u32), f64) {
    let (width, height) = (width.max(1.0), height.max(1.0));
    let most = f64::from(craft_prepress::MAX_BANDED_PIXELS);
    let scale = (dpi / 72.0).min(MAX_PLATE_WIDTH / width).min((most / (width * height)).sqrt());
    let pixels = |side: f64| (side * scale).floor().max(1.0) as u32;
    ((pixels(width), pixels(height)), scale * 72.0)
}

/// What trapping one page takes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Need {
    /// The page's 1-based position.
    pub page: usize,
    /// The resolution its plates are made at.
    pub dpi: f64,
    pub estimate: Estimate,
}

/// `page` on a sheet of its own, with the document's bleed or slug on every side.
fn single(doc: &Document, position: usize, page: &Page, effective: Effective) -> Sheet {
    let outset = doc.settings.bleed.iter().chain(&doc.settings.slug).copied().filter(|v| v.is_finite()).fold(0.0, f64::max);
    let trim = page.bounds();
    let rect = Rect::new(0.0, 0.0, trim.width() + 2.0 * outset, trim.height() + 2.0 * outset);
    Sheet { areas: vec![SheetArea { page: position, rect, effective }], origin: Point::ZERO }
}

/// The page of `doc` that takes most to trap on plates of `dpi`, each page printed on its own; `None` when none is
/// trapped. An error for a page that takes too much.
pub fn most_needed(doc: &Document, dpi: f64) -> Result<Option<Need>, String> {
    let inks = designcraft_pdf::inks::ink_list(doc).iter().filter(|ink| ink.own_plate()).count();
    let mut seen = HashSet::new();
    let mut most: Option<Need> = None;
    for (abs, _, page) in doc.pages() {
        let effective = effective(doc, page);
        let size = page.bounds().size();
        // Pages of one size and preset take the same.
        if !effective.trapped() || !seen.insert((size.width.to_bits(), size.height.to_bits(), effective.preset.clone())) {
            continue;
        }
        let sheet = single(doc, abs + 1, page, effective);
        let Some(area) = sheet.areas.first() else { continue };
        let (pixels, dpi) = plate_size(area.rect.width(), area.rect.height(), dpi);
        let estimate = Estimate::new(&sheet, dpi, pixels, inks).map_err(|e| format!("page {}: {e}", abs + 1))?;
        if most.is_none_or(|most| estimate.memory > most.estimate.memory) {
            most = Some(Need { page: abs + 1, dpi, estimate });
        }
    }
    Ok(most)
}

/// The checklist for `doc` on plates of `dpi`, in which preflight found `errors` errors.
pub fn checklist(doc: &Document, dpi: f64, errors: usize) -> Vec<Item> {
    let item = |id, label: &str, state, text: String| Item { id, label: label.to_owned(), state, text };
    let mut out = Vec::new();
    if !AVAILABLE {
        out.push(item("engine", "Trapping", State::NotReady, UNAVAILABLE.to_owned()));
    }
    out.push(match errors {
        0 => item("preflight", "Document", State::Ready, "preflight finds no errors".into()),
        1 => item("preflight", "Document", State::Check, "preflight finds 1 error".into()),
        n => item("preflight", "Document", State::Check, format!("preflight finds {n} errors")),
    });
    presets(doc, dpi, &mut out);
    out.push(inks(doc));
    out.push(match most_needed(doc, dpi) {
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
fn presets(doc: &Document, dpi: f64, out: &mut Vec<Item>) {
    let mut used: Vec<Effective> = Vec::new();
    let mut lowest = dpi;
    for (_, _, page) in doc.pages() {
        let effective = effective(doc, page);
        if effective.trapped() {
            let size = page.bounds().size();
            lowest = lowest.min(plate_size(size.width, size.height, dpi).1);
        }
        if !used.iter().any(|u| u.preset == effective.preset) {
            used.push(effective);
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
    if used.iter().any(Effective::trapped) {
        let (state, text) = if under_a_pixel.is_empty() {
            (State::Ready, format!("{lowest:.0} dpi is enough for the trap widths"))
        } else {
            (State::Check, under_a_pixel.join("; "))
        };
        out.push(Item { id: "resolution", label: "Plate resolution".into(), state, text });
    }
}

/// Spot inks whose density or type nobody has chosen.
fn inks(doc: &Document) -> Item {
    let untouched = |name: &str| doc.inks.settings(name).is_none_or(|s| s.neutral_density.is_none() || s.ink_type.is_none());
    let spots = designcraft_pdf::inks::ink_list(doc)
        .into_iter()
        .filter(|ink| !matches!(ink.kind, designcraft_pdf::inks::InkKind::Process(_)) && ink.own_plate() && ink.print && untouched(&ink.name));
    let names: Vec<String> = spots.map(|ink| ink.name).collect();
    let (state, text) = if names.is_empty() {
        (State::Ready, "every spot ink has its density and type set".into())
    } else {
        (State::Check, format!("review the neutral density and type of {} in the Ink Manager", names.join(", ")))
    };
    Item { id: "inks", label: "Ink settings".into(), state, text }
}
