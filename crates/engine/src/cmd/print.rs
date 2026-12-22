//! File › Print: the pages go to a printer through the system print spooler (craft-print), as PDF.

use super::{CommandSpec, cmd, has_doc};

pub(crate) mod bitmap;
#[cfg(not(target_arch = "wasm32"))]
pub(crate) mod book;
pub(crate) mod color;
mod driver;
#[cfg(test)]
#[cfg(not(target_arch = "wasm32"))]
mod driver_tests;
mod failure;
pub(crate) mod graphics;
#[cfg(not(target_arch = "wasm32"))]
mod grayscale;
pub(crate) mod groups;
mod image_quality;
mod job;
pub(crate) mod layout;
#[cfg(test)]
#[cfg(not(target_arch = "wasm32"))]
mod layout_tests;
mod order;
#[cfg(test)]
#[cfg(not(target_arch = "wasm32"))]
mod output_tests;
mod pass_through;
mod pdf_file;
#[cfg(not(target_arch = "wasm32"))]
mod places;
mod printers;
mod run;
pub(crate) mod scope;
pub(crate) mod selection;
#[cfg(test)]
#[cfg(not(target_arch = "wasm32"))]
mod selection_tests;
#[cfg(test)]
#[cfg(not(target_arch = "wasm32"))]
mod send_data_tests;
pub(crate) mod separation;
mod summary;
#[cfg(test)]
#[cfg(not(target_arch = "wasm32"))]
mod tests;

pub use driver::{PrinterAbout, PrinterDriverKind, option_groups, own_options, read_own_options};
pub use failure::PrintFailure;
#[cfg(not(target_arch = "wasm32"))]
pub use failure::{PrintStage, describe_failure};
#[cfg(not(target_arch = "wasm32"))]
pub(crate) use grayscale::convert as gray_pages;
pub use image_quality::check_print_compression;
pub(super) use job::bool_opt;
pub(crate) use job::build_job;
#[cfg(not(target_arch = "wasm32"))]
pub use job::job_options;
pub(crate) use order::PageOrder;
pub use order::is_sequence_refusal;
pub use pass_through::print_app_page_keys;
pub use pdf_file::PRINTER_KEYS;
pub use printers::printer_accepts_pdf;

/// The queries of a print work on the active document, or with `documents` on the open book.
fn has_doc_or_book(s: &crate::Session) -> std::result::Result<(), String> {
    if s.book.is_some() { Ok(()) } else { has_doc(s) }
}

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
            query "file.printInks",
            "Print Inks",
            [],
            None,
            "{allSpotsToProcess?: bool (default the document's)} → {inks: [{name, kind: process|spot|other, print, frequency: lpi|null (the printer screens the plate), angle, defaultAngle, plate: ink|null (null: prints as process)}], allSpotsToProcess}: the inks file.print makes separations of, in the order their plates print, with the document's settings. An ink whose `plate` is another ink or null has no plate of its own",
            has_doc,
            separation::print_inks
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
            query "file.printerInfo",
            "Printer Information",
            [],
            None,
            "{printer: name} → {printer, description, default, system: cups|windows|none, driver: ppd|driverless|xps|gdi|unknown, model, options, groups, papers}: what the system says about a printer. `options` counts the driver's options that file.print takes in driverOptions and `groups` the driver's groups they stand in (null when they can't be read), `papers` the paper sizes; `driver` is unknown and `model` empty when the system doesn't say. Asks the printer, which may take a while",
            super::always,
            driver::printer_info
        ),
        cmd!(
            query "file.printerCapabilities",
            "Printer Capabilities",
            [],
            None,
            "{printer: name} → {pdf: true|false|null, reason?: text}: whether the printer takes a PDF as it is, so that file.print's `passThrough` leaves the colours to it; null when that isn't known, with the reason",
            super::always,
            printers::printer_capabilities
        ),
        cmd!(
            noundo "file.print",
            "Print…",
            ["File"],
            Some("Cmd+P"),
            "{printer?, path?: a file name (the PDF is written to it, over a file already there, and nothing is sent to a printer: copies, collate, duplex, scaling, media, driverOptions, passThrough and pagesPerJob have no use then, which a warning says; one job only), passThrough?: false (the printer gets the PDF as file.exportPdf makes it and does the colour work: settings that convert colours or make the pages pictures are refused; file.printerCapabilities says whether the printer takes PDF), copies?: 1, collate?: true, duplex?: \"default\"|\"off\"|\"longEdge\"|\"shortEdge\", scaling?: \"shrinkToFit\"|\"exact\", colorMode?: \"unchanged\"|\"gray\"|\"rgb\"|\"cmyk\"|\"separations\" (gray: pages converted to Rec.709 gray, monochrome requested; rgb: every colour written as sRGB; cmyk: every colour written as CMYK in the printer profile; separations: a grey page for each ink that prints, or a proof of them), grayscale?: false (the older form of colorMode gray), textAsBlack?: false (text prints in black, except text in [None], [Paper] or white), colorManagement?: {handling?: \"app\" (default)|\"printer\" (the printer converts the colours, so no profile or preserve choice), profile?: a name from file.printProfiles for colorMode rgb or cmyk (default sRGB, or the document's CMYK), preserveRgb?: false (colorMode rgb: RGB colours keep their numbers), preserveCmyk?: false (colorMode cmyk: CMYK colours keep their numbers)}, media?: a paper key from file.printerMedia for the selected CUPS queue, sequence?: \"all\"|\"odd\"|\"even\" (1-based page positions; cannot be combined with `spreads`), reverseOrder?: false, sendData?: \"all\"|\"optimized\"|\"proxy\"|\"none\" (placed images as `compression` leaves them; reduced to half `outputResolution`, at most 300 ppi, and 1-bit images to all of it, at most 1200; at 72 ppi; crossed frames instead of every graphic. Placed PDFs and SVGs stay vectors, except with none), outputResolution?: 72–4800 dpi, default 600 (used with sendData optimized), fonts?: \"subset\"|\"complete\" (the glyphs used, or every glyph of the fonts that allow it; the others are named in fonts.subsetFallbacks), asBitmap?: false (send each page as one RGB picture, or a grey one with colorMode gray; refused with cmyk), bitmapResolution?: 72–1200 dpi, default 300 (lowered for a page over 120 megapixels or 16384 pixels a side), inks?: [{ink: name, print?: bool, frequency?: 10–400 lpi, angle?: degrees}] (separations: what this job sets for an ink instead of the document's settings; a frequency prints the plate as halftone dots at plateResolution, which must be at least twice the frequency, and without one the printer screens it; file.printInks lists the inks), allSpotsToProcess?: bool (default the Ink Manager's), plateResolution?: 150–2400 dpi, default 600 (separations and simulateOverprint; lowered for a page over 256 megapixels or 8192 pixels across), separationsOutput?: \"plates\"|\"proof\" (proof: one RGB picture of each page as the printing plates print it), flip?: \"none\"|\"horizontal\"|\"vertical\"|\"both\" and negative?: false (gray and separations, not a proof), simulateOverprint?: false (gray, rgb and cmyk: each page a picture in which overprinting inks mix; not with asBitmap), pagesPerJob?: 1–999 (jobs of at most that many document pages, titled with them; refused with several collated copies), driverOptions?: {ppdKey: value} (the CUPS options of the printer's driver; one that file.print has a key for, such as Duplex or sides, is refused, and so are all without CUPS; one that rearranges pages, such as number-up, gives a warning), pages?: \"1-3,5\", pageNumbering?: absolute|section (as file.exportPdf; the Print dialog sends section unless absolute page numbers are on), layouts?: [layout names] (their pages; instead of `pages`), separateJobs?: bool (a print job per layout, titled after it), separateSizes?: false (a print job per page size, titled with it; with separateJobs per layout, then per size), parentPages?: false|true|[names as the Pages panel shows them, such as \"A-Parent\"] (the document's parent pages, or those named, instead of its pages; not with `pages` or `layouts`), printBlankPages?: true (false leaves out pages that print nothing, with spreads those whose whole spread prints nothing; ignored with separations), layers?, nonPrinting?, guides? (as file.exportPdf; guides are ignored with separations), dryRun?: bool (export and preview submission without printing or grayscale conversion; pages made from plates and asBitmap pages are drawn), preset?: name (a built-in PDF preset, as file.exportPdf), useDocumentSettings?: bool (the print settings stored with the document, see document.outputSettings, under the keys given here; not with preset), …the PDF settings of file.exportPdf (the PDF it writes is what prints)} → {destination: printer|file, path (with a file), printer, copies, passThrough, pages, skippedHidden (pages left out because their spread is hidden), skippedBlank: [1-based pages left out by printBlankPages: false; with parentPages counted among them], sizes (how many page sizes print), command (null with a file), bytes, warnings, graphics: {sendData, replaced}, fonts: {mode, subsetFallbacks: [names]}, bitmap: null|{dpi, pages: [{page, dpi}]}, separations: null|{dpi, pages: [{page, dpi, plates: [{ink, screened, frequency?, angle?}], skippedBlank, blank: [inks without ink on the page]}], flip, negative, output}, proof: bool, jobs: [titles], submissions: [{title, receipt}], colour: {mode, handling, destination, conversion, textAsBlack}}. All pages of a print made as pictures (separations, simulateOverprint, asBitmap, gray) hold at most 1 GiB of compressed data together, over every job; a print that would pass it is refused with the page it reached, and nothing is sent",
            has_doc,
            run::print
        ),
        cmd!(
            query "file.printSummary",
            "Print Summary",
            [],
            None,
            "{documents?: [indices] (of the open book: describes book.print of them, not a print of the active document), …the parameters of file.print} → {groups: [{id, label, lines: [{key, label, value}]}], warnings: [text]}: the settings file.print would run with, in English and in the document's ruler unit, grouped as the Print dialog's sections (id: printer, general, setup, marksAndBleed, output, advanced). Reads the parameters as file.print does and refuses what it refuses, except a paper the queue doesn't offer; exports and sends nothing. With documents, lengths are in the ruler unit of the first document that prints, and warnings starts with what book.print says of the files",
            has_doc_or_book,
            summary::print_summary
        ),
        cmd!(
            query "file.pageSizes",
            "Page Sizes",
            [],
            None,
            "{pages?: \"1-3,5\" | [1,3] (default all), pageNumbering?: absolute|section (as file.exportPdf), spreads?: false (count each page by its spread: the size its pages share, or the spread's outline when they differ)} → {sizes: [{width, height (pt), pages: [1-based positions, ascending; with spreads the first page of each spread]}]}, in the order each size first comes. The sizes of the document's pages; file.printerMedia has a printer's papers",
            has_doc,
            selection::sizes
        ),
        cmd!(
            query "file.printLayout",
            "Print Layout",
            [],
            None,
            "{documents?: [indices] (of the open book: lays out book.print of them, not a print of the active document), …the parameters of file.print, previewSheet?: 1 (the sheet to lay out, 1-based; past either end the nearest one), paperSize?: [width, height] (pt; the paper, without asking the printer; default the paper `media` of the printer, else its default paper), imageable?: [left, top, right, bottom] (pt; the edges the printer can't print on; default what the printer reports)} → {outputMode: composite|gray|rgb|cmyk|separations, flip: {horizontal, vertical} (the pages are turned over, and their rects with them), paper: {width, height, source: printer|document (document: no paper is known, so it is the sheet's own size), label}, imageable: null|{left, top, right, bottom}, sheets: [{number, pages: [names], positions: [1-based; of parent pages, among those printed], pageBoxes: [rect of each page], trim, bleed, marks: null|rect, slug: null|rect, content (the PDF's page box), scale, tiles: null, thumbnails: null, overflow: [rects of what falls outside the paper or the printable area]}] (only the sheet asked for), sheetCount (of pages or spreads: each prints once per plate with separations), pageCount, skippedHidden, skippedBlank, sizes, document: null|{index, name} (with documents, the first one that prints: the sheets are its own), warnings: [text], custom: null}: where file.print's sheets land on the paper, each rect [x, y, width, height] in points from the paper's top left corner. Refuses the parameters file.print refuses, but finds nothing that only the export would; exports and sends nothing. Naming a printer without paperSize asks it for its papers, which may take a while",
            has_doc_or_book,
            layout::print_layout
        ),
    ]
}
