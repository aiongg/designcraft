//! File › Print: the pages go to a printer through the system print spooler (craft-print), as PDF.

use super::{CommandSpec, cmd, has_doc};

pub(crate) mod color;
#[cfg(not(target_arch = "wasm32"))]
mod grayscale;
mod job;
mod order;
mod printers;
mod run;
mod summary;
#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests;

#[cfg(not(target_arch = "wasm32"))]
pub(crate) use grayscale::convert as gray_pages;
pub(super) use job::bool_opt;
pub(crate) use job::build_job;
#[cfg(not(target_arch = "wasm32"))]
pub use job::job_options;
pub(crate) use order::PageOrder;

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(query "file.printers", "Printers", [], None, "{} → {printers: [names], default}", super::always, |_, _| Ok(printers::printers())),
        #[cfg(unix)]
        cmd!(query "file.printerMedia", "Printer Paper Sizes", [], None, "{printer} → {sizes: [{key, label}], default}", super::always, printers::printer_media),
        cmd!(
            query "file.printProfiles",
            "Printer Profiles",
            [],
            None,
            "{} → {rgb: [names], cmyk: [names]} (the profiles file.print takes as colorManagement.profile with colorMode rgb and cmyk)",
            super::always,
            |_, _| Ok(color::profiles())
        ),
        cmd!(
            query "file.printerOptions",
            "Printer Options",
            [],
            None,
            "{printer: name} → {printer, options: [{key, label, group, default, choices: [{value, label}]}]} (CUPS PPD job options; empty on other platforms)",
            super::always,
            printers::printer_options
        ),
        cmd!(
            noundo "file.print",
            "Print…",
            ["File"],
            Some("Cmd+P"),
            "{printer?, copies?: 1, collate?: true, duplex?: \"default\"|\"off\"|\"longEdge\"|\"shortEdge\", scaling?: \"shrinkToFit\"|\"exact\", colorMode?: \"unchanged\"|\"gray\"|\"rgb\"|\"cmyk\" (gray: pages converted to Rec.709 gray, monochrome requested; rgb: every colour written as sRGB; cmyk: every colour written as CMYK in the printer profile), grayscale?: false (the older form of colorMode gray), textAsBlack?: false (text prints in black, except text in [None], [Paper] or white), colorManagement?: {handling?: \"app\" (default)|\"printer\" (the printer converts the colours, so no profile or preserve choice), profile?: a name from file.printProfiles for colorMode rgb or cmyk (default sRGB, or the document's CMYK), preserveRgb?: false (colorMode rgb: RGB colours keep their numbers), preserveCmyk?: false (colorMode cmyk: CMYK colours keep their numbers)}, media?: a paper key from file.printerMedia for the selected CUPS queue, sequence?: \"all\"|\"odd\"|\"even\" (1-based page positions; cannot be combined with `spreads`), reverseOrder?: false, driverOptions?: {ppdKey: value} (CUPS PPD options; refused on non-CUPS backends), pages?: \"1-3,5\", pageNumbering?: absolute|section (as file.exportPdf; the Print dialog sends section unless absolute page numbers are on), layouts?: [layout names] (their pages; instead of `pages`), separateJobs?: bool (a print job per layout, titled after it), dryRun?: bool (export and preview submission without printing or grayscale conversion), preset?: name (a built-in PDF preset, as file.exportPdf), useDocumentSettings?: bool (the print settings stored with the document, see document.outputSettings, under the keys given here; not with preset), …the PDF settings of file.exportPdf (the PDF it writes is what prints)} → {printer, copies, pages, command, bytes, warnings, jobs, submissions: [{title, receipt}], colour: {mode, handling, destination, conversion, textAsBlack}}",
            has_doc,
            run::print
        ),
        cmd!(
            query "file.printSummary",
            "Print Summary",
            [],
            None,
            "{…the parameters of file.print} → {groups: [{id, label, lines: [{key, label, value}]}], warnings: [text]}: the settings file.print would run with, in English and in the document's ruler unit, grouped as the Print dialog's sections (id: printer, general, setup, marksAndBleed, output, advanced). Reads the parameters as file.print does and refuses what it refuses, except a paper the queue doesn't offer; exports and sends nothing",
            has_doc,
            summary::print_summary
        ),
    ]
}
