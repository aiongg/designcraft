use super::formats::{epub_split_param, export_epub, export_html, export_pptx, export_text, has_story_target, print_booklet};
use super::images::{export_jpeg, export_png, export_tiff, image_preview};
use super::pdf::export_pdf;
use super::settings::{Unknown, from_params};
use super::{CommandSpec, Result, Session, Value, bad, cmd, has_doc, json, str_param};
use crate::cmd::always;
use designcraft_doc::{OutputKind, OutputParams};

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(noundo "file.exportPdf", "Export PDF…", ["File"], None,
        "{path?, background?: bool (see file.export), pages?: \"1-3,5\" | [1,3] (1-based positions: \"1\" is the first page, which ui.render and app.export take as page 0; default all), pageNumbering?: absolute|section (how a string `pages` names pages: absolute, the default, by position; section, as the page box names them: page names such as ii, Prefix:N for page N of the section with that prefix, a prefix alone for its whole section, +n for the n-th page whatever its name; names match without case and Prefix:N- ends with that section), flatten?: a flattener preset name (`[High Resolution]`, `[Medium Resolution]`, `[Low Resolution]` or their ids high|medium|low, or a saved preset), ppi 36 to 1200, true (300 ppi), or an object {rasterVectorBalance?: 0-100, lineArtPpi?, gradientPpi?: 36-2400, outlineText?, outlineStrokes?, clipComplexRegions?: bool} (Transparency Flattener, see flattener.resolve; default: transparency stays live, except in PDF 1.3, x1a and x3, which have none and are flattened with [High Resolution]. Exports that blend in CMYK are cut into opaque vector pieces, and pictures in the document's inks where a gradient, image or soft effect is; exports that blend in RGB get RGB pictures of their transparent areas at gradientPpi. Pages without transparency are not changed), ignoreSpreadOverrides?: bool (default false; true: `flatten` applies to every spread, also those with a flattening of their own, see layout.spreadFlattening), spreads?: bool, fullScreen?: bool, bookmarksPanel?: bool, pageLayout?: single|continuous|twoUp|twoUpCover|twoUpContinuous, view?: fitPage|fitWidth|actual, advanceSeconds?: number (interactive PDF), bleed?: bool (document bleed), marks?: bool | {crop?, bleed?, pageInfo?, weight?, offset?}, standard?: \"none\"|\"x4\"|\"x1a\"|\"x3\"|\"a2b\" (x3: PDF/X-3:2003, made as x1a and named PDF/X-3, so its RGB colours are converted to the output intent's CMYK too, which a warning says; x1a: PDF/X-1a:2003, the PDF/X-4 file flattened in its inks by craft-prepress: no transparency, only CMYK, gray and spot color), compatibility?: \"1.3\"|\"1.4\"|\"1.5\"|\"1.6\"|\"1.7\" (the PDF version; default 1.7, with x4 1.6, with x1a and x3 1.4; x4 takes 1.4 to 1.6, x1a and x3 1.3 or 1.4, a2b 1.4 to 1.7; 1.3 has no transparency, so it is flattened; a placed PDF newer than the version is refused by name, except a PDF 1.7 in a 1.6 or x1a file; below 1.5 an interactive PDF leaves out button actions, video and sound), compressImages?: bool (legacy: colour and grey classes whose compression is auto are JPEG, at their quality when they name one, else 90; never a CMYK raster), compression?: {color?, gray?: {downsample?: none|bicubic|average|subsample, ppi?: 9–2400 (target), abovePpi?: 9–2400 (images above it are downsampled; default 1.5× ppi), compression?: auto|zip|jpeg (auto: a JPEG stays JPEG, other images lossless), quality?: maximum|high|medium|low|minimum (JPEG 95|80|60|40|20)}, mono?: {downsample?, ppi?, abovePpi?, compression?: zip|ccittG4|runLength (monochrome images are always written lossless, including a black-and-white JPEG the class downsamples)}, compressText?: bool (default true), cropToFrames?: bool (leave out the pixels of placed images that no frame shows; images in table cells stay whole)} (Compression, craft-pdf's settings model; default no downsampling, auto; jpeg2000, none and ccittG3 are refused; the effective resolution is pixels over the widest width the image is drawn at; a JPEG is re-encoded only when downsampled or converted into the Output destination; a CMYK raster (a placed CMYK TIFF, Photoshop file or JPEG, or an image converted into the destination) is written as CMYK JPEG when it is opaque and the colour class's compression is jpeg, or auto with a JPEG source, else lossless, and a CMYK JPEG neither downsampled nor converted into another profile is passed through; transparent and monochrome images stay lossless), output?: {conversion?: none|destination|preserveNumbers (destination: RGB becomes the destination CMYK, and working-space CMYK is converted when the destination is another profile, and a CMYK JPEG with its own CMYK profile is converted from it unless it is the destination; preserveNumbers keeps CMYK numbers; rendering intent and black point compensation from color.settings), destination?: a CMYK profile name from color.settings (default, or \"Document CMYK\": the working CMYK; load a file with color.loadProfile first), or \"sRGB IEC61966-2.1\" (either conversion: colours, spot colours, CMYK images, gradients and blending in sRGB, with no CMYK and no CMYK profile in the file, except what placed PDF and SVG content brings, which keeps its own colours; left out with a warning in PDF/X)} (Output, craft-pdf's settings model; a converting export blends in the destination and, in PDF/X, names it as the output intent; PDF/A stays RGB; profiles?: none|all|rgbAndTaggedCmyk|taggedSource (without a conversion), none|destination (with one): which ICC profiles the file carries, unset: images keep theirs and CMYK carries the document's; outputIntent?: a CMYK profile name, outputCondition?, outputConditionId?, registry?: text up to 100 characters: the PDF/X output intent, left out with a warning in other files; trapped is refused), tagged?: bool (structure tree: stories as paragraphs, figures with alt text), media?: bool (interactive: embed placed video and sound), title?, author?, created?: int (creation date in Unix seconds; default now, for reproducible files), preset?: name (a PDF export preset, built in or saved, see preset.list with kind pdfExport, matched without case: its settings, under the keys given here), useDocumentSettings?: bool (the PDF export settings stored with the document, see document.outputSettings, under the keys given here; none stored: none; not with preset), separateFiles?: bool (one PDF per page, or per spread with spreads, named after `path`; needs `path`), fileSuffix?: \"pageNumber\"|text (what a separate file's name has after that of `path`: pageNumber, the default, is Name_03; text, up to 40 characters, goes before the page number instead of the _), overwrite?: bool (replace separate files that exist; without it they are refused), onStandardFailure?: warn|cancel|ask (a file that misses its standard: warn, the default, writes it with warnings; cancel writes nothing and fails with the problems; ask writes nothing and returns needsDecision), oversized?: refuse|crop (a page over 200 x 200 in with its bleed and marks: refused, the default, or cut from its top left corner), dryRun?: bool (make the file, write nothing), thumbnails?: bool (a small picture of each page), fastWebView?: bool (a linearized file), createLayers?: bool (document layers as PDF layers; PDF 1.5 or later, not PDF/X-1a or PDF/X-3), exportLayers?: all|visible|visibleAndPrintable (default visibleAndPrintable; all includes hidden layers, which start hidden with createLayers), bookmarks?: bool (default true), hyperlinks?: bool (default true), guides?: bool | {guides?, baselineGrid?, documentGrid?} (the layout's guides and grids as hairlines; true: margins, columns and ruler guides), includeNonPrinting?: bool (non-printing objects and layers; hidden ones stay out), includeHiddenSpreads?: bool (pages on hidden spreads too), fontSubsetPercent?: 0–100 (a font is embedded with all its glyphs when at least this share of them is used, else with the used ones; default 100; all glyphs, not the complete font file: its character map and layout tables, which PDF readers don't use, stay out; x1a and x3 files, and pages whose transparency is flattened, hold the used glyphs only), security?: {openPassword?, permissionsPassword?, printing?: none|low|high, changes?: none|pages|forms|comments|any, copy?: bool, screenReader?: bool, plaintextMetadata?: bool} (AES; standard none and PDF 1.6 or later; the limits need a permissions password; never stored), permissions?: {screenReader?, copyContent?} (the same as security's screenReader and copy)} → {path, files?: [path] (separateFiles), bytes, pages, standard, compatibility, pdfVersion, encrypted, standardIssues?, skippedHidden?, warnings, missingLinks: [{name, path, page (its name; `parent A-Parent` for an image on a parent page), used: skipped|preview, ppi? (of the preview at the placed size)}] (each placed image whose linked file wasn't found, once per page, and a warning too), flattening: {reason: compatibility|standard|preset|none, exact: true, note: what settings had no effect|null, preset?: {name, source}, spreads: [as file.flattenerPreview], totals: {regionsVector, regionsRaster, outlinedText, outlinedStrokes, lowestPpi, pixels}}, preset: {name, source: user|builtIn, ignored: [options of the preset this version doesn't have]} (with `preset`)} (no path: {base64, …}; dryRun: neither; needsDecision: {needsDecision, standard, standardIssues, warnings, missingLinks}; background: {job}); file.pdfOptions lists the values and what rules them out",
        has_doc, export_pdf),
        cmd!(query "file.export", "Export", [], None,
            "{format: an id of file.export.formats, path?, options?: object (the params of the format's command), background?: bool} → what the format's command returns. With `background` (which needs a `path`; the export commands take it too) the export runs as a job on a snapshot of the document: {job} comes back at once, the document can be edited meanwhile, and `path` is written only when the export has succeeded; ask file.export.job for its state. On the web the job has ended when the command returns",
            has_doc, super::command::export_cmd),
        cmd!(query "file.export.formats", "Export Formats", [], None,
            "{} → {formats: [{id, label, extension (null: a folder), command, enabled, reason?}]}",
            always, super::command::formats_cmd),
        cmd!(query "file.export.jobs", "Export Jobs", [], None,
            "{} → {jobs: [as file.export.job]} — the background exports of this session, oldest first; finished ones stay until dismissed, at most 50",
            always, super::jobs::list_cmd),
        cmd!(query "file.export.job", "Export Job", [], None,
            "{id} → {id, command, format, title, documentUid, state: queued|running|saving|done|failed|cancelled, cancelling, progress: {done, total, label}, path, bytes, warnings, error, failedPage (its place in the export), failedPageName, failedItem, hints, startedAt, finishedAt (Unix seconds), needsDecision?, result?: what the command returned}. The job has ended when `state` is done, failed or cancelled",
            always, super::jobs::job_cmd),
        cmd!(query "file.export.cancel", "Cancel Export", [], None,
            "{id} → {cancelled: true}: the job writes nothing. A queued job ends at once, a running one at its next page or stage. Refused when it is already saving or finished",
            always, super::jobs::cancel_cmd),
        cmd!(query "file.export.dismiss", "Dismiss Exports", [], None,
            "{id? | ids?} → {dismissed: count} — forgets finished jobs; refused, for all of them, when one is not finished",
            always, super::jobs::dismiss_cmd),
        cmd!(
            on_document_change(output_settings_unchanged) "document.outputSettings",
            "Document Output Settings",
            [],
            None,
            "{kind: pdfExport|print, settings?: object (the keys a document keeps of file.exportPdf (pdfExport) or file.print (print): spreads, bleed, marks, standard, compatibility, compressImages, compression, output, flatten, ignoreSpreadOverrides, tagged; pdfExport also media, fullScreen, bookmarksPanel, pageLayout, view, thumbnails, fastWebView, createLayers, exportLayers, bookmarks, hyperlinks, guides, includeNonPrinting, includeHiddenSpreads, fontSubsetPercent; print also copies, collate, duplex, scaling, grayscale, sequence, reverseOrder; each value one the command accepts), clear?: bool (remove them)} — output settings stored with the document, which file.exportPdf and file.print use with useDocumentSettings; without settings or clear, a query → {kind, settings: object|null}",
            has_doc,
            output_settings
        ),
        cmd!(query "file.pdfOptions", "PDF Export Options", [], None,
        "{standard?: none|x1a|x3|x4|a2b, compatibility?: 1.3–1.7 (default the standard's), conversion?: none|destination|preserveNumbers, tagged?: bool} → {standards: [{id, name, compatibility: [version], default}], options: {key: values}, unavailable: [{key, value: str|null, reason, refused: bool}]} — the values file.exportPdf's options take, and what the combination given rules out: a whole option (value null) or one value; refused false means the command takes it and it has no effect",
        crate::cmd::always, |_, p| super::pdf_rules::options_value(p)),
        cmd!(query "file.pdfSummary", "Export PDF Summary", [], None,
        "{path? (write the text there), …the options of file.exportPdf} → {categories: [{name, lines: [{label, value, changed: bool, warning: str|null}]}], warnings: n, text} — the settings an export would use, in words; changed: not the command's default; a combination the export refuses is a warning; a password is only \"set\" or \"none\"",
        has_doc, super::pdf_summary::summary),
        cmd!(query "file.pdfPresets", "PDF Presets", [], None,
        "{} → {presets: [{name, settings}]} — the main built-in PDF presets; file.exportPdf, file.print, book.exportPdf and file.package's pdf take a name as `preset`. preset.list with kind pdfExport lists every one, with the saved ones, which the exports take too",
        crate::cmd::always, |_, _| Ok(super::presets::presets_value())),
        cmd!(noundo "file.exportEpub", "Export EPUB (Reflowable)…", ["File"], None,
        "{path?, background?: bool (see file.export), title?, author?, language?: \"en\", identifier?: str (dc:identifier; a stable urn:uuid by default), coverImage?: path (a PNG or JPEG as the cover), tocTitle?: str (the table of contents' title; from the language by default), cover?: bool (the first page as the cover image), embedFonts?: bool (package the stylesheet's fonts whose licence allows it, whole files), split?: \"off\"|\"exportTags\"|{style: name} (Split Document for this export, not stored; the document's `document.epubSplit` by default), fixedLayout?: bool (pre-paginated: each page as an image with its text)} → {path, bytes, warnings} (no path: {base64, bytes, warnings}); warnings name images without alt text, exported as decorative, and fonts that could not be embedded",
        has_doc, export_epub),
        cmd!(
            "document.epubSplit",
            "EPUB Split Document",
            [],
            None,
            "{split?: \"off\"|\"exportTags\"|{style: name}} — EPUB Export Options › Split Document, stored with the document: one content file (off, the default), a file before each paragraph whose style has Export Tagging › Split Document on (exportTags), or before each paragraph of one style → {split}",
            has_doc,
            |s, p| {
                const ID: &str = "document.epubSplit";
                let cur = s.doc()?.doc.settings.epub_split.clone();
                let Some(v) = p.get("split") else { return Ok(json!({"split": cur})) };
                let split = epub_split_param(ID, &s.doc()?.doc, v)?;
                if split != cur {
                    let stored = split.clone();
                    s.edit(move |d, _| {
                        d.settings.epub_split = stored;
                        Ok(Value::Null)
                    })?;
                }
                Ok(json!({"split": split}))
            }
        ),
        cmd!(noundo "file.exportFixedEpub", "Export EPUB (Fixed Layout)…", ["File"], None,
        "{path?, background?: bool (see file.export), title?, author?, language?} — pre-paginated EPUB → {path, bytes, pages, warnings} (no path: {base64, bytes, pages, warnings}); warnings name the button actions it doesn't carry",
        has_doc, |s, p| {
            export_epub(s, &crate::cmd::with_param(p, "fixedLayout", serde_json::json!(true)))
        }),
        cmd!(noundo "file.printBooklet", "Print Booklet…", ["File"], None,
        "{path?, type?: saddleStitch|twoUpConsecutive, spaceBetween? (pt), paper?: preset name (layout.pageSize presets) or [w, h] (pt), orientation?: portrait|landscape, print?: bool (send it to a printer instead of returning or writing it; not with `path`), printer?, copies?, collate?, duplex?: \"auto\"|\"default\"|\"off\"|\"longEdge\"|\"shortEdge\" (auto, the default: two-sided, flipping on the short edge of a landscape sheet and the long edge of a portrait one), scaling?, grayscale?, driverOptions? (as file.print), dryRun?: bool (build and preview the print job, submit nothing)} — printer spreads as PDF (pages imposed in booklet order); with `paper`, each sheet is that size (orientation default: the spread's), spreads scaled down to fit and centred → {path, bytes, sheets} (no path: {base64, …}); with `print`: {printer, copies, sheets, bytes, command, warnings}",
        has_doc, print_booklet),
        cmd!(noundo "file.exportHtml", "Export HTML…", ["File"], None,
        "{path?, background?: bool (see file.export), title?, language?} — one self-contained page (styles inline, images embedded), stories and graphics in reading order → {path, bytes, warnings} (no path: {text, bytes, warnings})",
        has_doc, export_html),
        cmd!(noundo "file.exportPptx", "Export PowerPoint…", ["File"], None,
        "{path?, background?: bool (see file.export), pages?: \"1-3,5\" | [1,3] (1-based positions; default all), pageNumbering?: absolute|section (how a string `pages` names pages: absolute, the default, by position; section, as the page box names them: page names such as ii, Prefix:N for page N of the section with that prefix, a prefix alone for its whole section, +n for the n-th page whatever its name; names match without case and Prefix:N- ends with that section), lineBreaks?: keep|reflow (keep: DesignCraft's lines, spacing and leading; reflow: one box per frame, PowerPoint sets the lines), rasterize?: bool (default true: objects PowerPoint can't show — placed PDF/EPS, type on a path, some effects — go in as 300 ppi images), embedFonts?: bool (default false, as PowerPoint's own save does; true embeds the TrueType fonts whose licences allow it), title?, author?} — every page as a slide of editable shapes, pictures, text boxes and tables → {path, bytes, slides, warnings} (no path: {base64, …})",
        has_doc, export_pptx),
        cmd!(noundo "file.exportPng", "Export PNG…", ["File"], None,
            "{path?: \"page.png\" (several images become page-1.png, page-2.png, …; a spread, page-2-3.png), background?: bool (see file.export), suffix?: text (default \"-^P\"; what several files are named by: ^P the page, as `pageNumbering` names it, or a spread's first and last page, ^# the file's number, ^S the size exported, such as 210x297mm; without a token -^# is added, equal names get -2, -3; at most 80 characters), pages?: \"1-3,5\" | [1,3] (1-based positions; default all), pageNumbering?: absolute|section (how a string `pages` names pages: absolute, the default, by position; section, as the page box names them: page names such as ii, Prefix:N for page N of the section with that prefix, a prefix alone for its whole section, +n for the n-th page whatever its name; names match without case and Prefix:N- ends with that section; file.exportPng, file.exportJpeg and file.exportTiff alike), spreads?: bool (one image per spread the pages are on, rather than one per page), selection?: bool (export only the selected objects, one image per spread they are on, cropped to their visual bounds; not with pages, spreads or bleed), items?: [id] (export these objects instead of the session's selection), area?: [x0, y0, x1, y1] (export a custom rectangle in points; spread coordinates, or page coordinates with a single `pages`), spread?: int | {kind: doc|parent, index} (spread for `area`; default 0), ppi?: number (72..=1200; default 300) | \"images\" (the highest resolution of the placed raster images exported, 72 to 1200; 300 without any); sizes the image when neither `width` nor `height` is given, width?: int (custom output width in pixels; proportional height when `height` is omitted), height?: int (custom output height in pixels; proportional width when `width` is omitted), colorSpace?: rgb|gray (default rgb), transparent?: bool (no canvas or paper fill, so the PNG's alpha is the artwork's; default false, for objects true), bleed?: bool (include the document bleed), antiAlias?: bool (default true; false: the edges of text and shapes are not smoothed), includeHiddenSpreads?: bool (default false: pages on hidden spreads are left out and counted in skippedHidden), simulateOverprint?: bool (true is refused: not available yet)} → {files: [{path, page, pages, label, bytes, width, height, ppi, ppiVertical, colorSpace, items and rect (points) for objects}], pages, skippedHidden, warnings} (no path: {images: [{page, pages, label, base64, …}], pages, skippedHidden, warnings}); the file records the resulting resolution as its print resolution",
            has_doc, export_png),
        cmd!(noundo "file.exportJpeg", "Export JPEG…", ["File"], None,
            "{path?: \"page.jpg\" (several images become page-1.jpg, page-2.jpg, …; a spread, page-2-3.jpg), background?: bool (see file.export), suffix?: text (default \"-^P\"; what several files are named by: ^P the page, as `pageNumbering` names it, or a spread's first and last page, ^# the file's number, ^S the size exported, such as 210x297mm; without a token -^# is added, equal names get -2, -3; at most 80 characters), pages?: \"1-3,5\" | [1,3] (1-based positions; default all), pageNumbering?: absolute|section (how a string `pages` names pages: absolute, the default, by position; section, as the page box names them: page names such as ii, Prefix:N for page N of the section with that prefix, a prefix alone for its whole section, +n for the n-th page whatever its name; names match without case and Prefix:N- ends with that section; file.exportPng, file.exportJpeg and file.exportTiff alike), spreads?: bool (one image per spread the pages are on, rather than one per page), selection?: bool (export only the selected objects, one image per spread they are on, cropped to their visual bounds; not with pages, spreads or bleed), items?: [id] (export these objects instead of the session's selection), area?: [x0, y0, x1, y1] (export a custom rectangle in points; spread coordinates, or page coordinates with a single `pages`), spread?: int | {kind: doc|parent, index} (spread for `area`; default 0), ppi?: number (72..=1200; default 300) | \"images\" (the highest resolution of the placed raster images exported, 72 to 1200; 300 without any); sizes the image when neither `width` nor `height` is given, width?: int (custom output width in pixels; proportional height when `height` is omitted), height?: int (custom output height in pixels; proportional width when `width` is omitted), quality?: int (1..=100; default 85) | \"maximum\" (100) | \"high\" (85) | \"medium\" (70) | \"low\" (50), jpegFormat?: baseline|progressive (default baseline), colorSpace?: rgb|cmyk|gray (default rgb; cmyk converts to the working CMYK space of the colour settings; converted from the RGB rendering, so a 100% K black comes out as a rich black), embedProfile?: bool (default true: embed the color profile the pixels are in, sRGB or the working CMYK; gray has none), bleed?: bool (include the document bleed), antiAlias?: bool (default true; false: the edges of text and shapes are not smoothed), includeHiddenSpreads?: bool (default false: pages on hidden spreads are left out and counted in skippedHidden), simulateOverprint?: bool (true is refused: not available yet)} → {files: [{path, page, pages, label, bytes, width, height, ppi, ppiVertical, colorSpace, items and rect (points) for objects}], pages, skippedHidden, warnings} (no path: {images: [{page, pages, label, base64, …}], pages, skippedHidden, warnings}); the file records the resulting resolution as its print resolution",
            has_doc, export_jpeg),
        cmd!(noundo "file.exportTiff", "Export TIFF…", ["File"], None,
            "{path?: \"page.tif\" (several images become page-1.tif, page-2.tif, …; a spread, page-2-3.tif), background?: bool (see file.export), suffix?: text (default \"-^P\"; what several files are named by: ^P the page, as `pageNumbering` names it, or a spread's first and last page, ^# the file's number, ^S the size exported, such as 210x297mm; without a token -^# is added, equal names get -2, -3; at most 80 characters), pages?: \"1-3,5\" | [1,3] (1-based positions; default all), pageNumbering?: absolute|section (how a string `pages` names pages: absolute, the default, by position; section, as the page box names them: page names such as ii, Prefix:N for page N of the section with that prefix, a prefix alone for its whole section, +n for the n-th page whatever its name; names match without case and Prefix:N- ends with that section; file.exportPng, file.exportJpeg and file.exportTiff alike), spreads?: bool (one image per spread the pages are on, rather than one per page), selection?: bool (export only the selected objects, one image per spread they are on, cropped to their visual bounds; not with pages, spreads or bleed), items?: [id] (export these objects instead of the session's selection), area?: [x0, y0, x1, y1] (export a custom rectangle in points; spread coordinates, or page coordinates with a single `pages`), spread?: int | {kind: doc|parent, index} (spread for `area`; default 0), ppi?: number (72..=1200; default 300) | \"images\" (the highest resolution of the placed raster images exported, 72 to 1200; 300 without any); sizes the image when neither `width` nor `height` is given, width?: int (custom output width in pixels; proportional height when `height` is omitted), height?: int (custom output height in pixels; proportional width when `width` is omitted), compression?: none|lzw|zip|packbits (default none; all without loss), colorSpace?: rgb|cmyk|gray (default rgb; cmyk converts to the working CMYK space of the colour settings; converted from the RGB rendering, so a 100% K black comes out as a rich black, and has no transparency), transparent?: bool (no canvas or paper fill, so the TIFF's alpha is the artwork's; default false, for objects true), embedProfile?: bool (default true: embed the color profile the pixels are in, sRGB or the working CMYK; gray has none), bleed?: bool (include the document bleed), antiAlias?: bool (default true; false: the edges of text and shapes are not smoothed), includeHiddenSpreads?: bool (default false: pages on hidden spreads are left out and counted in skippedHidden), simulateOverprint?: bool (true is refused: not available yet)} → {files: [{path, page, pages, label, bytes, width, height, ppi, ppiVertical, colorSpace, items and rect (points) for objects}], pages, skippedHidden, warnings} (no path: {images: [{page, pages, label, base64, …}], pages, skippedHidden, warnings}); the file records the resulting resolution as its print resolution",
            has_doc, export_tiff),
        cmd!(query "file.imagePreview", "Image Export Size", [], None,
            "{format: png|jpeg|tiff, pages?: \"1-3,5\" | [1,3] (1-based positions; default all), pageNumbering?: absolute|section (as file.exportPng), spreads?: bool (one image per spread the pages are on, rather than one per page), selection?: bool (export only the selected objects, one image per spread they are on, cropped to their visual bounds; not with pages, spreads or bleed), items?: [id] (export these objects instead of the session's selection), area?: [x0, y0, x1, y1] (export a custom rectangle in points; spread coordinates, or page coordinates with a single `pages`), spread?: int | {kind: doc|parent, index} (spread for `area`; default 0), ppi?: number (72..=1200; default 300) | \"images\" (the highest resolution of the placed raster images exported, 72 to 1200; 300 without any); sizes the image when neither `width` nor `height` is given, width?: int (custom output width in pixels; proportional height when `height` is omitted), height?: int (custom output height in pixels; proportional width when `width` is omitted), bleed?: bool (include the document bleed), includeHiddenSpreads?: bool (default false: pages on hidden spreads are left out and counted in skippedHidden)} → {width, height (pixels), widthPt, heightPt, ppi, ppiVertical, images} — the size of the first file an image export would write and how many there are, without rendering",
            has_doc, image_preview),
        cmd!(noundo "file.exportText", "Export Text…", ["File"], None,
        "{path?, background?: bool (see file.export), format?: \"txt\"|\"rtf\"|\"tagged\" (Tagged Text)|\"docx\" (word processor; default from the path, else txt), range?: all|selection (the selected text; the default when text is selected and no story or frame is named), encoding?: utf8|utf16|windows1252 (txt and tagged; default utf8), story?, frame?} — the story being edited or of the selected frame, or the table cell or note being edited → {path, bytes, format, range, warnings} (no path: {text, …}, or {base64, …} for docx and the other encodings); warnings count what the format or encoding can't hold",
        has_story_target, export_text),
    ]
}

/// What `document.outputSettings` asks for.
struct OutputSettingsPlan {
    kind: OutputKind,
    /// The settings stored now.
    current: Option<OutputParams>,
    /// The settings to store: `None` for a query, `Some(None)` to remove them. Settings with no members remove them, as
    /// nothing is left to store.
    new: Option<Option<OutputParams>>,
}

fn output_settings_plan(s: &Session, p: &Value) -> Result<OutputSettingsPlan> {
    const ID: &str = "document.outputSettings";
    let kind = str_param(p, "kind").and_then(OutputKind::parse).ok_or_else(|| bad(ID, "`kind`: pdfExport or print"))?;
    let settings = p.get("settings").filter(|v| !v.is_null());
    let clear = match p.get("clear") {
        None | Some(Value::Null) => false,
        Some(Value::Bool(b)) => *b,
        Some(_) => return Err(bad(ID, "`clear` must be a boolean")),
    };
    let current = s.doc()?.doc.settings.output.get(kind).cloned();
    let new = match (settings, clear) {
        (Some(_), true) => return Err(bad(ID, "choose `settings` or `clear`")),
        (Some(v), false) => Some(Some(from_params(s, kind, ID, v, Unknown::Refuse)?).filter(|o| !o.is_empty())),
        (None, true) => Some(None),
        (None, false) => None,
    };
    Ok(OutputSettingsPlan { kind, current, new })
}

fn output_settings_result(kind: OutputKind, settings: Option<OutputParams>) -> Value {
    json!({"kind": kind.id(), "settings": settings.map(|o| Value::Object(o.0))})
}

/// A query, or settings equal to those stored: answered before the edit lifecycle, so it neither ends a data
/// merge preview nor records an undo step.
fn output_settings_unchanged(s: &Session, p: &Value) -> Option<Value> {
    let OutputSettingsPlan { kind, current, new } = output_settings_plan(s, p).ok()?;
    match new {
        Some(new) if new != current => None,
        _ => Some(output_settings_result(kind, current)),
    }
}

/// `document.outputSettings`: the stored settings of `kind`, set, cleared or queried; a change is
/// one undo step.
fn output_settings(s: &mut Session, p: &Value) -> Result<Value> {
    let OutputSettingsPlan { kind, current, new } = output_settings_plan(s, p)?;
    let Some(new) = new else { return Ok(output_settings_result(kind, current)) };
    if new != current {
        let stored = new.clone();
        s.edit(move |d, _| {
            d.settings.output.set(kind, stored);
            Ok(Value::Null)
        })?;
    }
    Ok(output_settings_result(kind, new))
}
