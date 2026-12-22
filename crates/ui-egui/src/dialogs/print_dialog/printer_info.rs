//! Print › Advanced › Printer: what the system says about the chosen printer's driver, and whose settings count. The driver is
//! the queue's own; choosing another one is up to the system.

use craft_ui::patterns::form_dialogs::Param;

use crate::dialogs::Dialog;

#[cfg(any(unix, windows))]
use super::{destination, host::no_printers};
#[cfg(any(unix, windows))]
use crate::dialogs::print_controls::{PrinterFacts, printer_facts};
#[cfg(any(unix, windows))]
use crate::i18n::tr;
#[cfg(any(unix, windows))]
use designcraft_engine::cmd::PrinterDriverKind;

/// A driver whose own dialog has the options, on Windows.
#[cfg(any(unix, windows))]
const OWN_DIALOG: bool = craft_print::HAS_DRIVER_SETTINGS_DIALOG;

/// The Printer group.
#[cfg(any(unix, windows))]
pub(super) fn rows(lang: &str, d: &Dialog) -> Vec<Param> {
    let text = |s: &str| tr(lang, s).to_owned();
    if destination::to_file(d) {
        return Vec::new();
    }
    let mut rows = vec![Param::section(text("Printer"))];
    if no_printers(d) {
        let none = "No printers found. Install the printer in the operating system's printer settings, then choose Refresh.";
        rows.push(Param::content_line("printerInfo.none", text(none)));
        return rows;
    }
    let facts = printer_facts(d);
    let name = Some(d.s("printer")).filter(|name| !name.is_empty()).unwrap_or_else(|| text("System default"));
    let description = facts.about.map(|about| about.description.trim()).filter(|description| !description.is_empty() && *description != name);
    let name = description.map_or_else(|| name.clone(), |description| format!("{name} ({description})"));
    rows.push(Param::read_only_text("printerInfo.name", text("Printer"), name));
    if facts.waiting {
        rows.push(Param::content_line("printerInfo.loading", text("Reading printer information...")));
        return rows;
    }
    let kind = facts.about.map(|about| about.driver).unwrap_or_default();
    rows.push(Param::read_only_text("printerInfo.driver", text("Driver"), driver(lang, &facts)));
    if kind == PrinterDriverKind::Gdi && !d.s("flatten").is_empty() {
        let note = "Pages with transparency can come out wrong on this driver; the job flattens them.";
        rows.push(Param::content_line("printerInfo.gdi", text(note)));
    }
    rows.push(Param::read_only_text("printerInfo.options", text("Options"), options(lang, facts.options)));
    let papers = match facts.papers {
        0 => text("Printer default"),
        1 => text("1 paper size"),
        papers => text("{papers} paper sizes").replace("{papers}", &papers.to_string()),
    };
    rows.push(Param::read_only_text("printerInfo.papers", text("Papers"), papers));
    rows.push(Param::content_line("printerInfo.change", text("To change the driver, use the system's printer settings.")));
    rows
}

#[cfg(any(unix, windows))]
fn driver(lang: &str, facts: &PrinterFacts<'_>) -> String {
    let (kind, model) = facts.about.map(|about| (about.driver, about.model.trim())).unwrap_or_default();
    let named = match kind {
        PrinterDriverKind::Ppd if model.is_empty() => "System driver, PPD description",
        PrinterDriverKind::Ppd => "System driver, PPD description {model}",
        PrinterDriverKind::Driverless => "Driverless (the printer describes itself)",
        PrinterDriverKind::Xps => "XPS driver",
        PrinterDriverKind::Gdi => "GDI driver",
        PrinterDriverKind::Unknown => "Not known",
    };
    tr(lang, named).replace("{model}", model)
}

/// How many options the driver has, in how many groups; `None` when they couldn't be read.
#[cfg(any(unix, windows))]
fn options(lang: &str, options: Option<(usize, usize)>) -> String {
    if OWN_DIALOG {
        return tr(lang, "Set in the printer's own dialog (Setup...)").to_owned();
    }
    let Some((options, groups)) = options else { return tr(lang, "Not known").to_owned() };
    let text = match (options, groups) {
        (0, _) => "None",
        (1, 0) => "1 option",
        (_, 0) => "{n} options",
        (1, _) => "1 option in 1 group",
        (_, 1) => "{n} options in 1 group",
        _ => "{n} options in {g} groups",
    };
    tr(lang, text).replace("{n}", &options.to_string()).replace("{g}", &groups.to_string())
}

/// Whose settings count, under the printer's options.
#[cfg(any(unix, windows))]
pub(super) fn note(lang: &str, d: &Dialog) -> Vec<Param> {
    if destination::to_file(d) || no_printers(d) {
        return Vec::new();
    }
    // craft-print takes the page layout features out of the settings of a Windows driver's dialog; an option of a CUPS queue
    // goes with the job as it is chosen.
    let note = if OWN_DIALOG {
        "Settings in this dialog replace the printer's own settings for the same item. The printer's page layout features (several pages per sheet, booklet, poster) are not used."
    } else {
        "Settings in this dialog replace the printer's own settings for the same item. Leave the printer's page layout features (several pages per sheet, booklet, poster) off: DesignCraft arranges the pages itself."
    };
    vec![Param::section_end("printerNote.end"), Param::content_line("printerNote", tr(lang, note).to_owned())]
}

/// The web build has no printers to describe.
#[cfg(not(any(unix, windows)))]
pub(super) fn rows(_: &str, _: &Dialog) -> Vec<Param> {
    Vec::new()
}

#[cfg(not(any(unix, windows)))]
pub(super) fn note(_: &str, _: &Dialog) -> Vec<Param> {
    Vec::new()
}
