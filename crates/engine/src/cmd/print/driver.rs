//! What the system says about a printer's driver (`file.printerInfo`), and which of its options a job may set.
//!
//! What a job prints with, the strongest first: the settings `file.print` and the Print dialog have a key or a control for;
//! `driverOptions`, or on Windows the settings chosen in the driver's own dialog; the user's defaults for the queue; the
//! driver's defaults. `driverOptions` can't name an option of the first kind.

use craft_print::PrinterOption;
use serde_json::{Value, json};

use crate::cmd::{bad, str_param};
use crate::{Result, Session};

/// The names CUPS has, besides [`craft_print::HANDLED_OPTIONS`], for what a job sets itself: `lp` takes the last value it is
/// given, so one of them in `driverOptions` would win over the job's. The colour mode isn't one: a job that sets it leaves
/// `print-color-mode` out of its options, and one that doesn't leaves it to them.
const JOB_OPTIONS: [&str; 10] = [
    "media",
    "sides",
    "copies",
    "multiple-document-handling",
    "orientation-requested",
    "landscape",
    "page-ranges",
    "scaling",
    "natural-scaling",
    "fitplot",
];

/// The driver options that put pages on the sheets, or order them, in their own way.
const LAYOUT_DRIVER_OPTIONS: [&str; 11] = [
    "number-up",
    "NumberUp",
    "OutputOrder",
    "page-set",
    "PageSet",
    "Mirror",
    "MirrorPrint",
    "Booklet",
    "BookletPrint",
    "Poster",
    "PosterPrint",
];

/// The choices of [`LAYOUT_DRIVER_OPTIONS`] that leave the pages as they are, besides one page on a sheet.
const NO_LAYOUT: [&str; 5] = ["all", "Normal", "None", "Off", "False"];
const PAGES_PER_SHEET: [&str; 2] = ["number-up", "NumberUp"];

fn among(names: &[&str], name: &str) -> bool {
    names.iter().any(|known| known.eq_ignore_ascii_case(name))
}

/// Whether the driver option `key` is one the job sets through a key of its own, so `driverOptions` can't.
pub(super) fn job_sets(key: &str) -> bool {
    among(craft_print::HANDLED_OPTIONS, key) || among(&JOB_OPTIONS, key)
}

/// The driver `options` a job can choose: those with choices that it doesn't set itself.
pub fn own_options(options: Vec<PrinterOption>) -> Vec<PrinterOption> {
    options.into_iter().filter(|option| !option.choices.is_empty() && !job_sets(&option.key)).collect()
}

/// A warning for each of a job's driver `options` that rearranges the pages.
pub(super) fn layout_warnings(options: &[(String, String)], separations: bool) -> Vec<String> {
    let rearranges = |(key, value): &&(String, String)| {
        among(&LAYOUT_DRIVER_OPTIONS, key) && !among(&NO_LAYOUT, value) && !(value == "1" && among(&PAGES_PER_SHEET, key))
    };
    let more = if separations { " Separations should not be combined with this option." } else { "" };
    let text = |(key, _): &(String, String)| {
        format!(
            "The printer option {key} rearranges pages. DesignCraft already sends the pages arranged as chosen; the result can be wrong, especially with marks, separations or tiling.{more}"
        )
    };
    options.iter().filter(rearranges).map(text).collect()
}

/// How a queue drives its printer.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PrinterDriverKind {
    /// CUPS, through a PPD.
    Ppd,
    /// CUPS, from the printer's own description.
    Driverless,
    /// Windows, a driver that takes XPS.
    Xps,
    /// Windows, a GDI driver.
    Gdi,
    #[default]
    Unknown,
}

impl PrinterDriverKind {
    fn id(self) -> &'static str {
        match self {
            Self::Ppd => "ppd",
            Self::Driverless => "driverless",
            Self::Xps => "xps",
            Self::Gdi => "gdi",
            Self::Unknown => "unknown",
        }
    }
}

/// What the system says about a queue.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PrinterAbout {
    /// The queue's description; empty when it has none.
    pub description: String,
    pub driver: PrinterDriverKind,
    /// The printer's model as the driver names it; empty when it isn't known.
    pub model: String,
}

impl PrinterAbout {
    /// Asks the system about the queue `printer`. That may wait for a printer on the network, so it belongs on a worker thread.
    pub fn of(printer: &str) -> Self {
        let queue = craft_print::printer_queues().into_iter().find(|queue| queue.name == printer);
        let (driver, model) = printer_driver(printer);
        Self { description: queue.map(|queue| queue.description).unwrap_or_default(), driver, model }
    }
}

#[cfg(windows)]
fn printer_driver(printer: &str) -> (PrinterDriverKind, String) {
    let kind = match craft_print::xps_driver(printer) {
        Some(true) => PrinterDriverKind::Xps,
        Some(false) => PrinterDriverKind::Gdi,
        None => PrinterDriverKind::Unknown,
    };
    (kind, String::new())
}

/// Stands in for `craft_print::printer_driver` (craft-libs#10683), which tells a queue with a PPD from a driverless one and
/// reads the model, until the pinned craft-libs has it.
#[cfg(not(windows))]
fn printer_driver(_printer: &str) -> (PrinterDriverKind, String) {
    (PrinterDriverKind::Unknown, String::new())
}

/// The options of the queue `printer` that a job can choose, or why they can't be read. It may wait for the queue.
///
/// `craft_print::read_printer_options` (craft-libs#10683) replaces `printer_options`, which lists nothing in place of an
/// error, once the pinned craft-libs has it.
pub fn read_own_options(printer: &str) -> std::result::Result<Vec<PrinterOption>, craft_print::Error> {
    Ok(own_options(craft_print::printer_options(printer)))
}

/// How many groups `options` stand in; one outside a group is in none.
pub fn option_groups(options: &[PrinterOption]) -> usize {
    options.iter().map(|option| option.group.as_str()).filter(|group| !group.is_empty()).collect::<std::collections::BTreeSet<_>>().len()
}

#[cfg(unix)]
fn paper_count(printer: &str) -> usize {
    craft_print::cups::media_catalog(printer).sizes.len()
}

#[cfg(not(unix))]
fn paper_count(printer: &str) -> usize {
    craft_print::printer_papers(printer).len()
}

/// `file.printerInfo`.
pub(super) fn printer_info(_s: &mut Session, p: &Value) -> Result<Value> {
    const ID: &str = "file.printerInfo";
    let printer =
        str_param(p, "printer").filter(|name| !name.trim().is_empty()).ok_or_else(|| bad(ID, "`printer` must be a non-empty printer name"))?;
    let system = match craft_print::backend() {
        Some(craft_print::Backend::Cups) => "cups",
        Some(craft_print::Backend::WindowsPdf) => "windows",
        // The web build lists no printers.
        None => {
            return Ok(json!({
                "printer": printer, "description": "", "default": false, "system": "none", "driver": "unknown", "model": "", "options": 0, "groups": 0, "papers": 0
            }));
        }
    };
    let queue = craft_print::printer_queues().into_iter().find(|queue| queue.name == printer);
    let queue = queue.ok_or_else(|| bad(ID, format!("unknown printer `{printer}`")))?;
    let (driver, model) = printer_driver(printer);
    let options = read_own_options(printer).ok();
    Ok(json!({
        "printer": printer,
        "description": queue.description,
        "default": queue.default,
        "system": system,
        "driver": driver.id(),
        "model": model,
        "options": options.as_ref().map(Vec::len),
        "groups": options.as_deref().map(option_groups),
        "papers": paper_count(printer),
    }))
}
