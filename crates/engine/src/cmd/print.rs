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
pub(crate) mod ink_notes;
mod job;
pub(crate) mod layout;
#[cfg(test)]
#[cfg(not(target_arch = "wasm32"))]
mod layout_tests;
mod order;
#[cfg(test)]
#[cfg(not(target_arch = "wasm32"))]
mod output_tests;
pub(crate) mod paper;
mod pass_through;
mod pdf_file;
#[cfg(not(target_arch = "wasm32"))]
mod places;
pub(crate) mod presets;
#[cfg(test)]
#[cfg(not(target_arch = "wasm32"))]
mod presets_tests;
mod printers;
#[cfg(not(target_arch = "wasm32"))]
mod proof_pages;
mod run;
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
pub use pdf_file::{PRINTER_KEYS, file_params};
pub use printers::printer_accepts_pdf;

/// The queries of a print work on the active document, or with `documents` on the open book.
fn has_doc_or_book(s: &crate::Session) -> std::result::Result<(), String> {
    if s.book.is_some() { Ok(()) } else { has_doc(s) }
}

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(query "file.printers", "Printers", [], None, "{} → {printers: [names], default}", super::always, |_, _| Ok(printers::printers())),
        #[cfg(unix)]
        cmd!(query "file.printerMedia", "Printer Paper Sizes", [], None, "{printer} → {sizes: [{key, label, width, height (pt)}], default}", super::always, printers::printer_media),
        cmd!(
            query "file.paperSizes",
            "Paper Sizes",
            [],
            None,
            "{} → {sizes: [{id, name, width, height (pt)}]}: the named papers file.print takes as paper.size, each upright. file.printerMedia lists the papers of one printer",
            super::always,
            |_, _| Ok(paper::paper_sizes())
        ),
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
            "{allSpotsToProcess?: bool (default the document's), placedInks?: read (default)|known (the spot inks of placed PDFs: read looks into every file; known lists those of files looked at before, and reads none)} → {inks: [{name, kind: process|spot|other, print, frequency: lpi|null (the printer screens the plate), angle, defaultAngle, plate: ink|null (null: prints as process)}], allSpotsToProcess}: the inks file.print makes separations of, in the order their plates print, with the document's settings. An ink whose `plate` is another ink or null has no plate of its own",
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
            "{preflight?: off (default)|warn|block (check the document first with its preflight profile: warn adds a warning that counts the errors and warnings, block writes nothing when there are errors), printer?, path?: a file name (the PDF is written to it, over a file already there, and nothing is sent to a printer: copies, collate, duplex, media, driverOptions, passThrough and pagesPerJob have no use then, nor has scaling unless paper, orientation, position, scale, tile or thumbnails puts the pages on sheets, which a warning says; one job only), passThrough?: false (the printer gets the pages as file.exportPdf makes them, on sheets where paper or a key like it asks for them, and does the colour work: settings that convert colours or make the pages pictures are refused; file.printerCapabilities says whether the printer takes PDF), copies?: 1, collate?: true, duplex?: \"default\"|\"off\"|\"longEdge\"|\"shortEdge\", scaling?: \"shrinkToFit\"|\"exact\", colorMode?: \"unchanged\"|\"gray\"|\"rgb\"|\"cmyk\"|\"separations\" (gray: pages converted to Rec.709 gray, monochrome requested; rgb: every colour written as sRGB; cmyk: every colour written as CMYK in the printer profile; separations: a grey page for each ink that prints, or a proof of them; rgb and cmyk not with output.conversion or output.destination; a blank output.destination is the same as none given and keeps the stored or the preset's), grayscale?: false (the older form of colorMode gray), textAsBlack?: false (text prints in black, except text in [None], [Paper] or white; in the K ink for separations and with simulateOverprint, which therefore shows it as the press prints K alone), colorManagement?: {handling?: \"app\" (default)|\"printer\" (the printer converts the colours, so no profile or preserve choice), profile?: a name from file.printProfiles for colorMode rgb or cmyk (default sRGB, or the document's CMYK); a proof takes sRGB, preserveRgb?: false (colorMode rgb: RGB colours keep their numbers), preserveCmyk?: false (colorMode cmyk: CMYK colours keep their numbers), source?: \"document\" (default)|\"proof\" (each page as an sRGB picture of how the device in `proof` shows it, for the printer to convert; with colorMode unchanged or rgb, without a PDF standard, asBitmap or simulateOverprint), proof?: the condition a proof prints with, required with source proof and replacing a stored one whole: {target?: a device of color.proofDevices (default workingCmyk, the document's CMYK), intent?: perceptual|relative|saturation|absolute, simulatePaper?: false (the device's paper and black, converting absolute colorimetric), simulateBlack?: false (a press's black ink as the grey it prints; not with simulatePaper), preserveCmyk?: false (the document's inks go to the press as they are), preserveRgb?: false (RGB numbers go to an RGB device as they are)}}, proofResolution?: 72–1200 dpi (default 300; used with source proof; lowered for a page over 120 megapixels or 16384 pixels a side, with preserveCmyk 256 megapixels or 8192 pixels across), media?: a paper key from file.printerMedia for the selected CUPS queue, paper?: {size: \"default\" (the printer's)|an id from file.paperSizes|\"custom\", and for custom width?, height?: 7.2–14400 pt or \"auto\" (default; what holds the largest page, and the edges the printer reports it can't print on when it has paper that large), offset?: 0 pt (a strip left blank at the left; the page stands right of it), gap?: 0 pt (paper fed after each page), transverse?: false (the sheet turned a quarter clockwise)} (the sheets sent have this size; a CUPS queue is asked for it, and refused when it doesn't have it; not with a `media` of another size; when the printer doesn't report the edges it can't print on, it shrinks pages scaled to fit, and other pages keep their size with a warning), orientation?: \"auto\"|\"portrait\"|\"landscape\"|\"reversePortrait\"|\"reverseLandscape\" (how the sheet stands; the page is never turned a quarter; auto: as the job's first page), position?: \"center\"|\"topLeft\"|\"centerHorizontally\"|\"centerVertically\" (no effect with shrinkToFit, tile and thumbnails), scale?: {width?: 100, height?: 100} (1–1000 percent; instead of scaling shrinkToFit), tile?: {mode: \"off\"|\"auto\"|\"autoJustified\"|\"manual\", overlap?: 0 pt} (pages larger than the paper over several sheets, at most 1024 each; needs scaling exact or scale, and a known paper; a warning with a two-sided duplex; manual: the one sheet that starts at tileZeroPoint), tileZeroPoint?: [x, y] (pt from the page's corner; default the rulers' zero point), thumbnails?: {perSheet: 2|4|6|9|12|16|20|25} (small pages in rows, without marks, bleed and slug; not with scale, tile or plates), paperSize?|imageable?: as file.printLayout (the printer's default paper and the edges it can't print on, instead of asking it), sequence?: \"all\"|\"odd\"|\"even\" (by a page's place among the document's pages, without those on hidden spreads, whatever `pages` asks for; parent pages count among themselves; cannot be combined with `spreads`), reverseOrder?: false, sendData?: \"all\"|\"optimized\"|\"proxy\"|\"none\" (placed images as `compression` leaves them; reduced to half `outputResolution`, at most 300 ppi, and 1-bit images to all of it, at most 1200; at 72 ppi; crossed frames instead of every graphic. Placed PDFs and SVGs stay vectors, except with none. An object with soft effects prints as a picture: at 300 ppi, or at the resolution for images when it shows placed images and no text, PDF or SVG), outputResolution?: 72–4800 dpi (default 600; used with sendData optimized), fonts?: \"subset\"|\"complete\" (the glyphs used, or every glyph of the fonts that allow it; the others are named in fonts.subsetFallbacks), asBitmap?: false (send each page as one RGB picture, or a grey one with colorMode gray; refused with cmyk), bitmapResolution?: 72–1200 dpi (default 300; lowered for a page over 120 megapixels or 16384 pixels a side), inks?: [{ink: name, print?: bool, frequency?: 10–400 lpi, angle?: degrees, dotShape?: as below}] (separations: what this job sets for an ink instead of the document's settings; a frequency prints the plate as halftone dots at plateResolution, which must be at least twice the frequency, and without one the printer screens it; file.printInks lists the inks), allSpotsToProcess?: bool (default the Ink Manager's), dotShape?: \"round\" (default)|\"ellipse\"|\"line\"|\"square\"|\"diamond\" (the halftone dots of every ink with a frequency, unless its entry in `inks` names others), plateResolution?: 150–2400 dpi (default 600; separations and simulateOverprint; lowered for a page over 256 megapixels or 8192 pixels across), separationsOutput?: \"plates\"|\"proof\" (proof: one RGB picture of each page as the printing plates print it, a varnish clear unless its plate is the only one), trapping?: \"off\"|\"builtIn\" (separations and their proof; builtIn: where two colours meet that share little ink, the lighter one runs a little into the other on the plates, with the trap preset of each page; composite output is never trapped, so builtIn is refused with it), flip?: \"none\"|\"horizontal\"|\"vertical\"|\"both\" (gray and separations, not a proof), negative?: false (as flip), simulateOverprint?: false (gray, rgb and cmyk: each page a picture in which overprinting inks mix; not with asBitmap; the first warning names the spot inks, which print as process colours, and the varnishes, which don't show), pagesPerJob?: 1–999 (jobs of at most that many document pages, titled with them; refused with several collated copies), driverOptions?: {ppdKey: value} (the CUPS options of the printer's driver; one that file.print has a key for, such as Duplex or sides, is refused, and so are all without CUPS; one that rearranges pages, such as number-up, gives a warning), pages?: \"1-3,5\", pageNumbering?: absolute|section (as file.exportPdf; the Print dialog sends section unless absolute page numbers are on), layouts?: [layout names] (their pages; instead of `pages`), separateJobs?: bool (a print job per layout, titled after it), separateSizes?: false (a print job per page size, titled with it; with separateJobs per layout, then per size), parentPages?: false|true|[names as the Pages panel shows them, such as \"A-Parent\"] (the document's parent pages, or those named, instead of its pages; not with `pages` or `layouts`), printBlankPages?: true (false leaves out pages that print nothing, with spreads those whose whole spread prints nothing; ignored with separations), layers?: visibleAndPrintable|visible|all (whose objects are drawn: the layers shown and set to print, the default; those shown; every layer, hidden ones too. A hidden object is never drawn), includeNonPrinting?: false (draw objects set as nonprinting too), guides?: false | true | {rulers?, baselineGrid?} (drawn over the pages as on screen. rulers: ruler guides, margins and columns, all that true draws; the document grid can't be printed yet; guides on a hidden layer stay hidden; ignored with separations), dryRun?: bool (export and preview submission without printing or grayscale conversion; pages made from plates and asBitmap pages are drawn), preset?: name (a built-in PDF preset, as file.exportPdf, else a print preset: see preset.list with the kind print; its settings under the keys given here; an option this version doesn't know is left out with a warning), useDocumentSettings?: bool (the print settings stored with the document, see document.outputSettings, under the keys given here; not with preset), …the PDF settings of file.exportPdf (flatten, ignoreSpreadOverrides and spotOverlapsToProcess included; the PDF it writes is what prints; security, permissions, separateFiles, fileSuffix, overwrite, onStandardFailure and fastWebView are refused)} → {destination: printer|file, path (with a file), printer, copies, passThrough, pages, sheets (of paper; `pages` when the printer fits the pages itself), paper: null|{name, width, height, orientation} (the first sheet), skippedHidden (pages left out because their spread is hidden), skippedBlank: [1-based pages left out by printBlankPages: false; with parentPages counted among them], sizes (how many page sizes print), command (null with a file), bytes, warnings, graphics: {sendData, replaced}, fonts: {mode, subsetFallbacks: [names]}, bitmap: null|{dpi, pages: [{page, dpi}]}, separations: null|{dpi, pages: [{page, dpi, plates: [{ink, screened, frequency?, angle?, dotShape? (unless round)}], skippedBlank, blank: [inks without ink on the page]}], flip, negative, output}, trapping: {mode: off|builtIn, reason? (why nothing is trapped), pages: [{page, preset, trapped, widthPx?: {default, black}, edges?, traps?, thinSkipped?, imageEdgesSkipped?, reason? (why it isn't trapped though its preset says so)}] (an entry for each page of a spread), estimate: null|{memoryBytes, bands, bandRows}}, proof: bool, jobs: [titles], submissions: [{title, receipt}], colour: {source, mode, handling, writtenAs: document|srgb|cmyk|grayPictures|rgbPictures|cmykPictures|plates (what the sent file's colours are written as), destination: the profile they are in or null, conversion: none|destination|preserveNumbers (how they got there, whatever asked for it: a colour mode, output, the PDF standard, asBitmap, simulateOverprint or a proof; none when destination is null), textAsBlack, for a proof also target, effectiveIntent, resolution}, preset? (with a print preset): {name, source: user|builtIn, ignored: [keys left out]}}. All pages of a print made as pictures (separations, simulateOverprint, asBitmap, gray) hold at most 1 GiB of compressed data together, over every job; a print that would pass it is refused with the page it reached, and nothing is sent. A page that takes more memory to trap than trapping may take refuses the print before any page is made",
            has_doc,
            run::print
        ),
        cmd!(
            query "file.printSummary",
            "Print Summary",
            [],
            None,
            "{documents?: [indices] (of the open book: describes book.print of them, not a print of the active document), …the parameters of file.print, placedInks?: as file.printInks} → {groups: [{id, label, lines: [{key, label, value, name?: true for a value that is a name, such as a printer's}]}], warnings: [text], preset? (as file.print's)}: the settings file.print would run with, in English and in the document's ruler unit, grouped as the Print dialog's sections (id: printer, general, setup, marksAndBleed, output, graphics, colorManagement, advanced; one without settings is left out). Reads the parameters as file.print does and refuses what it refuses, except a paper the queue doesn't offer. Asks no printer: paperSize and imageable say what the caller knows of the paper, and without imageable the number of sheets a job is tiled over is left out, with a warning; exports and sends nothing. With documents, lengths are in the ruler unit of the first document that prints, and warnings starts with what book.print says of the files",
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
            "{documents?: [indices] (of the open book: lays out book.print of them, not a print of the active document), …the parameters of file.print, previewSheet?: 1 (the sheet to lay out, 1-based; past either end the nearest one), paperSize?: [width, height] (pt; the paper, without asking the printer; default the paper `media` of the printer, else its default paper), imageable?: [left, top, right, bottom] (pt; the edges the printer can't print on, for a custom size those of the sheet as it is sent; default what the printer reports), placedInks?: as file.printInks} → {outputMode: composite|gray|rgb|cmyk|separations, flip: {horizontal, vertical} (the pages are turned over, and their rects with them), paper: {width, height, source: printer|paper|document (paper: what `paper` names; document: no paper is known, so it is the sheet's own size), label} (as the sheet stands), imageable: null|{left, top, right, bottom}, sheets: [{number, pages: [names], positions: [1-based; of parent pages, among those printed], pageBoxes: [rect of each page], trim, bleed, marks: null|rect, slug: null|rect, content (the PDF's page box), scale and scaleHeight (along the page's width and height), position, orientation: portrait|landscape, turned: 0|90|180|270 (degrees clockwise the page is turned on the sheet), tile: null|{column, row, columns, rows} (from 1; which part of the page this sheet shows), tiles: null|[rect of what each sheet of the page shows, around this one], thumbnails: null|[rect of each small page], overflow: [rects of what falls outside the paper or the printable area]}] (only the sheet asked for), sheetCount (of paper: a tile is one, and with separations each prints once per plate), pageCount, fitPercent: null|[least, most] (of pages shrunk to fit), skippedHidden, skippedBlank, sizes, document: null|{index, name} (with documents, the first one that prints: the sheets are its own), warnings: [text], custom: null|{maxWidth, maxHeight, offset, gap, transverse}}: where file.print's sheets land on the paper, each rect [x, y, width, height] in points from the paper's top left corner. Refuses the parameters file.print refuses, but finds nothing that only the export would; exports and sends nothing. Naming a printer without paperSize asks it for its papers, which may take a while",
            has_doc_or_book,
            layout::print_layout
        ),
    ]
}
