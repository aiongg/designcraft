use super::bytes::{base64_encode, to_bytes};
use super::new::{file_new, file_sample, save_preset};
use super::open::{file_open, file_open_bytes, file_open_recent, has_recent, recent_entry};
use super::place::{file_place, place_contact_sheet, place_cycle, place_drop, place_grid, place_load, place_skip, read_source};
use super::place_captions::{cancel_caption, pending as caption_waits, place_caption};
use super::save::{FolderAccess, can_revert, file_revert, file_save, file_save_a_copy, recovery_dir};
use super::snippets::{has_objects, place_snippet_file, snippet_export};
use super::{CommandSpec, NewDocument, PRESETS, Value, always, bad, cmd, has_doc, json, ok, str_param};

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(noundo "file.new", "Document…", ["File", "New"], Some("Cmd+N"),
            "{preset?: \"Letter\"|\"A4\"|… or a saved preset (file.savePreset; also `preset.*` with kind `document`; without it, the default document preset when preset.setDefault set one), intent?: print|web|mobile, units?: points|picas|inches|inchesDecimal|millimeters|centimeters|ciceros|agates|pixels|q|ha (ruler units only; anything else is refused), width? (pt), height? (pt), pages?, startPage?, facingPages?, binding?: leftToRight|rightToLeft (anything else is refused), columns?, gutter? (pt), margins?: number|{top,bottom,inside,outside} (pt), bleed?, slug?: n | [top, bottom, inside, outside] (pt), title?, primaryTextFrame?: bool} — all size parameters (width, height, gutter, margins, bleed, slug) are in points (72 pt = 1 in, 72/25.4 pt = 1 mm); `units` sets the document's ruler units only",
            always, file_new),
        cmd!(noundo "file.newSample", "Sample Document", ["Help"], None, "{} — a multi-page magazine sample", always, file_sample),
        cmd!(query "file.presets", "Document Presets", [], None, "{} → the built-in presets [{name, intent, width, height, units}] (width and height in pt; units is the ruler unit), then the saved ones (with `saved: true` and their `binding`: leftToRight|rightToLeft) (also `preset.*` with kind `document`)", always, |s, _| {
            let mut presets: Vec<Value> = PRESETS.iter().map(|p| serde_json::to_value(p).unwrap_or_default()).collect();
            presets.extend(crate::presets::saved::<NewDocument>(s).into_iter().map(|(name, p)| {
                let binding = if p.right_to_left_binding { "rightToLeft" } else { "leftToRight" };
                json!({"name": name, "intent": p.intent, "width": p.width, "height": p.height, "units": p.units, "binding": binding, "saved": true})
            }));
            Ok(Value::Array(presets))
        }),
        cmd!(noundo "file.savePreset", "Save Document Preset", [], None,
            "{name, …the settings as file.new} — sizes in points, `units` sets ruler units; kept with the user's presets; `file.new {preset: name}` uses it. A saved preset of that name is replaced; built-in names are refused. Characters a file name can't hold become `-` and square brackets around the name go (numbered when another preset has that spelling); `{name}` is the name kept, and the old name still finds it (also `preset.*` with kind `document`)",
            always, save_preset),
        cmd!(noundo "file.deletePreset", "Delete Document Preset", [], None, "{name} → {warning?} — a saved document preset; `warning` says when a default or old name naming it could not be cleared, after it is deleted (also `preset.*` with kind `document`)", always, |s, p| {
            let name = str_param(p, "name").unwrap_or_default().to_string();
            let warning = crate::presets::delete_legacy::<NewDocument>(s, "file.deletePreset", &name)?;
            Ok(crate::cmd::presets::with_warning(json!({}), warning))
        }),
        cmd!(noundo "file.open", "Open…", ["File"], Some("Cmd+O"),
            "{path, askProfiles?: bool (apply no colour-management policy to a model whose case has its Ask toggle on, and list it under profileQuestions), profiles?: {rgb?, cmyk?: keep|convert|discard} (overrides the policies and Ask)} — a DesignCraft or IDML file (recognised by its content, so the extension may be missing), or an InDesign .indd/.indt (recognised by its signature or extension, converted to IDML; its conversion warnings join `warnings`); the fonts in a `Document Fonts` folder beside it load first → {index, documentFonts: faces loaded, warnings: font files skipped, GREP styles whose pattern can't compile, Based on Parent links cleared and, for IDML and InDesign files, package parts missing; warningItems (IDML and InDesign files): per warning, the id of the frame it is about, or null; colorProfiles: {rgb, cmyk: {document, working, action: none|kept|dropped|converted|missing}}, profileQuestions?: [{model: rgb|cmyk, kind: mismatch|missing, document, working}], wordListConflicts: words the document's hyphenation exceptions and the user dictionaries' (for a language its text uses, or All Languages) break differently, counted while Compose Using is `both`}",
            always, file_open),
        cmd!(noundo "file.openBytes", "Open Bytes", [], None, "{name, base64, askProfiles?, profiles? (as file.open)} — DesignCraft JSON, an IDML package or an InDesign .indd/.indt → {index, warnings, colorProfiles, profileQuestions? (as file.open)}", always, file_open_bytes),
        cmd!(noundo "file.openPackage", "Open Package", [], None,
            "{files: [{path, base64}], askProfiles?, profiles? (as file.open)} — a package folder handed over as files (the web build can't look beside a file): opens its document (DesignCraft, IDML or InDesign; the one nearest the top) with the fonts of the `Document Fonts` folder beside it, for that document alone (as file.open loads them beside a file). A zip of a package given to file.openBytes opens the same way → {index, document: its path, documentFonts: faces loaded, warnings, colorProfiles, profileQuestions? (as file.open)}",
            always, super::package::file_open_package),
        cmd!(noundo "font.loadDocumentFonts", "Load Document Fonts", [], None,
            "{files: [{path, base64}], index?} — the font files (.ttf, .otf, .ttc, .otc) of a folder handed over become the own fonts of document `index` (default: the active one; it stays active), in place of any it had: those in a `Document Fonts` folder among the files, else all of them. For a document opened by itself in a browser, which can't look beside it. Not an edit. When no font among them loads, an error naming why each was skipped, and the document keeps the fonts it had → {documentFonts: faces loaded, warnings: files skipped}",
            has_doc, super::package::load_document_fonts),
        cmd!(noundo "file.openRecent", "Open Recent File", [], None,
            "{index, askProfiles?, profiles? (as file.open)} — reopen entry `index` of File › Open Recent (as file.open); a file that is gone is an error and stays listed",
            has_recent, file_open_recent),
        cmd!(query "file.recentFiles", "Recent Files", [], None, "{} → [{path, name, exists}] File › Open Recent, most recent first", always, |s, _| {
            Ok(Value::Array(s.prefs.recent_files.iter().map(|p| recent_entry(p)).collect()))
        }),
        cmd!(noundo "file.clearRecent", "Clear Recent Files", ["File", "Open Recent"], None, "{} — empty File › Open Recent", has_recent, |s, _| {
            s.prefs.recent_files.clear();
            ok()
        }),
        cmd!(noundo "file.save", "Save", ["File"], Some("Cmd+S"), "{path?, allowLoss?} — a `.idml` path is written as IDML (images embedded; refused when IDML can't keep some of the document, see file.idmlLosses, unless allowLoss); any other `path` without the .designcraft extension gets it → {path: the file written, bytes, warnings}; own-file writes refuse with onDiskChanged if disk contents changed, or diskVersionUnavailable when verification is unavailable. Save As to a different path keeps the edits", has_doc, file_save),
        cmd!(noundo "file.saveAs", "Save As…", ["File"], Some("Cmd+Shift+S"), "{path, allowLoss?} — a `.idml` path is written as IDML (images embedded; refused when IDML can't keep some of the document, see file.idmlLosses, unless allowLoss); any other path without the .designcraft extension gets it → {path: the file written, bytes, warnings}; own-file writes refuse with onDiskChanged if disk contents changed, or diskVersionUnavailable when verification is unavailable. Save As to a different path keeps the edits", has_doc, file_save),
        cmd!(noundo "file.saveACopy", "Save a Copy…", ["File"], None, "{path, embedLinks?: copy every linked file in (fails when one is missing or changed), allowLoss?} — writes the document without changing which file it is or its unsaved state; a `.idml` path is written as IDML (refused when IDML can't keep some of the document, unless allowLoss), any other without the .designcraft extension gets it → {path: the file written, bytes, warnings}; own-file writes refuse with onDiskChanged if disk contents changed, or diskVersionUnavailable when verification is unavailable. Save As to a different path keeps the edits", has_doc, file_save_a_copy),
        cmd!(query "file.idmlLosses", "IDML Losses", [], None,
        "{} → {editorialNotes, endnotes, hyphenationExceptions, colorProfiles: bool, outputSettings, inkSettings, removedWords, composeUsing: bool}: what saving the document as IDML would lose (editorial notes, hyphenation exceptions, the document's colour profiles and intents, the print and density settings of inks without a spot swatch, and the document's removed words aren't written; endnotes become plain text in the endnote frame; output settings stored with the document aren't written, outputSettings counting the kinds stored; `composeUsing` is true when Compose Using isn't both lists, which IDML doesn't keep). A `.idml` save refuses while any count is non-zero or a flag is true, unless allowLoss",
        has_doc, |s, _| {
            let lost = designcraft_idml::unwritten(&s.doc()?.doc);
            Ok(json!({
                "editorialNotes": lost.editorial_notes,
                "endnotes": lost.endnotes,
                "hyphenationExceptions": lost.hyphenation_exceptions,
                "colorProfiles": lost.color_profiles,
                "outputSettings": lost.output_settings,
                "inkSettings": lost.ink_settings,
                "removedWords": lost.removed_words,
                "composeUsing": lost.compose_using,
            }))
        }),
        cmd!(noundo "file.revert", "Revert", ["File"], None, "{} — back to the last saved version (not undoable)", can_revert, file_revert),
        cmd!(query "file.recovery.list", "Recovery Data", [], None, "{dir?} → [{uid, path, title, saved}] unsaved documents left by a crash (default: the session's recovery folder)", always, |s, p| {
            let dir = recovery_dir(s, p, FolderAccess::Read)?;
            Ok(Value::Array(crate::recovery::list(&dir).into_iter().map(|(uid, mut m)| { m["uid"] = json!(uid); m }).collect()))
        }),
        cmd!(noundo "file.recovery.save", "Save Recovery Data", [], None,
            "{dir?, background?} — write the unsaved documents that changed since their last checkpoint to the recovery folder (the app does this on a timer; `background` queues the writes and returns at once) → {saved} or {queued}; each counts the documents written or queued by this call, so it is 0 when every unsaved document's checkpoint is already current",
            always, |s, p| {
            let background = match p.get("background") {
                None | Some(Value::Null) => false,
                Some(v) => v.as_bool().ok_or_else(|| bad("file.recovery.save", "`background` must be true or false"))?,
            };
            let dir = recovery_dir(s, p, FolderAccess::Write)?;
            if background {
                return Ok(json!({"queued": crate::recovery::start_tracked(s, &dir)?}));
            }
            Ok(json!({"saved": crate::recovery::save_tracked(s, &dir)?}))
        }),
        cmd!(query "file.recovery.progress", "Recovery Progress", [], None,
            "{} → {written, busy, errors} recovery data queued in the background has been written", always, |s, _| {
            let done = crate::recovery::finished(s);
            Ok(json!({"written": done.written, "busy": done.busy, "errors": done.errors}))
        }),
        cmd!(noundo "file.recovery.open", "Recover Documents", [], None, "{dir?} — reopen documents left in the recovery folder (unsaved)", always, |s, p| {
            // Reopening removes the entries it read.
            let dir = recovery_dir(s, p, FolderAccess::ReadWrite)?;
            Ok(json!({"opened": crate::recovery::open(s, &dir)?}))
        }),
        cmd!(query "file.serialize", "Serialize", [], None, "{} → {base64, bytes, warnings} the .designcraft file (on the web, linked files stay links, with a warning)", has_doc, |s, _| {
            let st = s.doc()?;
            // Preview fill is session state. Serialize the unfilled template.
            let doc = st.preview_stash.as_deref().unwrap_or(st.doc.as_ref());
            let proxied = crate::cmd::native_links::with_proxies(doc, || false);
            let doc = proxied.as_ref().unwrap_or(doc);
            let stored = st.path.as_deref().and_then(|path| crate::cmd::native_links::stored_links(doc, std::path::Path::new(path)));
            let bytes = to_bytes(&super::as_saved(stored.as_ref().unwrap_or(doc), &s.prefs))?;
            let warnings = crate::cmd::native_links::web_save_warnings(doc);
            Ok(json!({"base64": base64_encode(&bytes), "bytes": bytes.len(), "warnings": warnings}))
        }),
        cmd!(noundo "file.close", "Close", ["File"], Some("Cmd+W"), "{index?}", has_doc, |s, p| {
            let i = p.get("index").and_then(Value::as_u64).map(|v| v as usize).or(s.active_index()).unwrap_or(0);
            s.close_document(i);
            ok()
        }),
        cmd!(noundo "file.activate", "Activate Document", [], None, "{index}", has_doc, |s, p| {
            s.set_active(p.get("index").and_then(Value::as_u64).unwrap_or(0) as usize);
            ok()
        }),
        cmd!(query "snippet.export", "Export Selection as Snippet", ["File", "Export"], None,
            "{path?, format?: idms|designcraft (default: idms, or designcraft for a path that ends in .designcraft)} — the selected objects with their stories, images, and the styles, swatches and layers they use as a snippet: the file other layout applications exchange (.idms), or a DesignCraft document that loses nothing; the document doesn't change → {path | base64, bytes, items, warnings: [what the snippet doesn't keep]}", has_objects, snippet_export),
        cmd!(query "place.styles", "Import Options: Styles", [], None,
        "{path | base64, name} → {paragraph: [name], character: [name], conflicts: [name]} — the styles a Word/RTF file brings (for styleMap / styleConflicts)",
        has_doc, |s, p| {
            let source = read_source(p)?;
            let imp = designcraft_textimport::import(&source.name, &source.bytes).map_err(|e| bad("place.styles", e.to_string()))?;
            let st = &s.doc()?.doc.styles;
            let conflicts: Vec<&str> = imp
                .para_styles
                .iter()
                .filter(|x| st.para(&x.name).is_some())
                .chain(imp.char_styles.iter().filter(|x| st.char_style(&x.name).is_some()))
                .map(|x| x.name.as_str())
                .collect();
            Ok(json!({"paragraph": imp.para_styles.iter().map(|x| &x.name).collect::<Vec<_>>(), "character": imp.char_styles.iter().map(|x| &x.name).collect::<Vec<_>>(), "conflicts": conflicts}))
        }),
        cmd!(query "place.sheets", "Spreadsheet Import Options: Sheets", [], None,
        "{path | base64, name} → {format: xlsx|xls|ods, sheets: [{name, hidden, usedRange: \"A1:G15\" | null}], names: [{name, sheet: the sheet it is scoped to | null (workbook-wide), range: \"Sheet1!A1:G15\"}], formatting, pictures, hiddenCells} — the worksheets (chart and dialog sheets left out) and the range names that are one rectangular range (hidden names left out) of a workbook, for file.place's `sheet`; formatting, pictures and hiddenCells say what the format gives (false for .ods)",
        has_doc, |_, p| {
            let source = read_source(p)?;
            if !designcraft_textimport::is_spreadsheet(&source.name, &source.bytes) {
                return Err(bad("place.sheets", "not a spreadsheet"));
            }
            let info = designcraft_textimport::sheets(&source.name, &source.bytes).map_err(|e| bad("place.sheets", e.to_string()))?;
            let sheets: Vec<Value> = info.sheets.iter().map(|x| json!({"name": x.name, "hidden": x.hidden, "usedRange": x.used_range})).collect();
            let names: Vec<Value> = info.names.iter().map(|x| json!({"name": x.name, "sheet": x.sheet, "range": x.range})).collect();
            Ok(json!({"format": info.format, "sheets": sheets, "names": names, "formatting": info.formatting, "pictures": info.pictures, "hiddenCells": info.hidden_cells}))
        }),
        cmd!(
            "snippet.place",
            "Place Snippet",
            [],
            None,
            "{path | base64, name?, spread?, x?, y?, position?: original|cursor} — the objects of a snippet (.idms or .designcraft), selected: with their top left at x/y (cursor), or where they were on their own spread (original); without `position`, x and y given mean cursor, else the preference snippetImportOriginalLocation decides, and with no point the original location is used → {ids, items, position, note?, conflicts?: [styles and swatches this document defines in another way, which the objects take], missingFonts?: [family], layersCreated?: [name], lockedLayers?: [layers locked here, whose objects went to the active layer], droppedActions?: button actions the copies lost because what they act on is not in the snippet, warnings?: [what could not be read]}",
            has_doc,
            place_snippet_file
        ),
        cmd!(query "import.inspect", "Import Options: What a File Offers", [], None,
            "{path | base64, name?} → {format: pdf|ai|psd|tiff|jpeg|png|eps|designcraft|idml|indd|other, options: whether Import Options apply to it (file.place {import}), pages, artboards: its pages are artboards, pageSizes: [[w, h]] (pt), layers: [{name, key?, depth, visible}] (a PDF's, or a PSD's, top first; `key` names one layer exactly and is left out when it is the name), layerProblem?: why the layers can't be read or chosen, comps: [{name, hidden: [key]}] (a PSD's layer comps and the layers each hides), transparency (a picture's own), alphaChannels: [{index, name}], savedPaths: [{index, name, clipping}], clipProblem?: why the saved paths or channels can't be read, png?: {transparency, background?: [r, g, b], gamma?: the file's decoding gamma, colourManaged}, boundingBox?: [x0, y0, x1, y1], hasPreview? and vector?: {mode, warnings, substitutedFonts, reason?, pending?} (an EPS: how it is drawn, as the eps… keys of links.list say), warnings: [text]} — what the import options of a file can choose, read without placing it or decoding its pixels (an EPS's artwork is converted); a document (designcraft, idml, indd) gives its pages and their sizes, and a file without import options its format",
            always, crate::cmd::import_inspect::inspect),
        cmd!(
            "place.load",
            "Load Place Cursor",
            [],
            None,
            "{path | base64, name?, files?: [{path | base64, name?, embed?, import?, clip?}], import?: Import Options as file.place takes them (for every file that has none of its own), clip?: as file.place takes it (the same; `files` entries take it too), append? (keep the images already loaded and queue these after them), embed? (keep every image's bytes in the document; default: images read from a path link to their files), caption?: bool (a caption waits for a click after each one is placed)} — load up to 1000 images into the place cursor, in order (then click/drag with the placeGun tool); a PDF is one of them, showing its first page, or with `import.pages` each page listed in turn, and so is a document (.designcraft, .idml, .indd), whose pages are placed as groups of their objects (file.place), and a snippet (.idms), whose objects are placed as they are → {remaining, loaded, refused?: [why each file that can't be placed was left out, starting with its name; the call fails when none can be loaded], warnings?: [text]}; for one file without `files`, {asset, name, width, height, pages, loaded, warnings?}, {assets, pages, loaded, remaining, warnings?} for several pages of it, {pages, loaded, remaining, name, skipped?, warnings?} for a document, or {name, items, width, height, loaded, remaining, warnings?} for a snippet",
            has_doc,
            place_load
        ),
        cmd!(
            "place.drop",
            "Place Loaded Graphic",
            [],
            None,
            "{spread?, x, y, rect?: [x0,y0,x1,y1], frame?: id, clip?: as file.place takes it (default: as loaded), allPages?: bool (each page of the loaded PDF in a frame of its own size, all with the top left at x/y whatever is there, the first page at the back → {ids, pages}; refused for a file of one page), caption?: false|true|{text?, position?, offset?, height?, style?}|\"click\" (true or options as object.caption's: beside the picture at once → captionIds; click: place.caption places it next; default: as loaded; none in a table cell), story?, table?, row?, col? (all four or none: a table cell; an empty or graphic cell becomes a graphic cell, which keeps no layer choice, as the note then says; a cell with text gets an inline anchored graphic), pos?: cell text byte for an inline graphic (default: the end of the cell's text), position?: original|cursor (a snippet: its top left at x/y, or where its objects were on their own spread, with only the spread given; default: the preference snippetImportOriginalLocation without x and y, else cursor)} — a page of a document lands as one group with its top left at x/y, scaled with its strokes and text to fit `rect`; it goes into no frame or cell and gets no caption → {id, items, droppedActions?, warnings?, note?}; a snippet lands as snippet.place's does, at its own size, and answers the same",
            has_doc,
            place_drop
        ),
        cmd!(
            "place.grid",
            "Place Image Grid",
            [],
            None,
            "{spread?, rect: [x0,y0,x1,y1], columns?: 1, rows?: 1, fitAll?: bool (columns and rows not given are chosen so that every loaded image gets a cell shaped like the rect, up to 100 of each), gutter?: 6, columnGutter?, rowGutter?, caption?: bool|{…} as place.drop's} → {ids, remaining, captionIds?, note? (captions lie over other pictures)} — place queued images in row order",
            has_doc,
            place_grid
        ),
        cmd!(
            "place.contactSheet",
            "Place Contact Sheet",
            ["File"],
            None,
            "{columns?: 3, rows?: 4, gutter?: 6, columnGutter?, rowGutter?, margin?: 36, caption?: bool|{…} as place.grid's} — place all loaded images on new pages",
            has_doc,
            place_contact_sheet
        ),
        cmd!(noundo "place.skip", "Skip Loaded Image", [], None, "{} — drops the current loaded image without placing it and loads the next; the last one ends placing", has_doc, place_skip),
        cmd!(noundo "place.cycle", "Cycle Loaded Images", [], None, "{dir: 1|-1} — makes the next (1) or previous (-1) loaded image the current one", has_doc, place_cycle),
        cmd!(noundo "place.cancel", "Cancel Image Placement", [], None, "{} — clears every loaded image, and a caption waiting to be placed", has_doc, |s, _| {
            s.unload_place_cursor();
            s.set_tool("selection");
            ok()
        }),
        cmd!(
            "place.caption",
            "Place Caption",
            [],
            None,
            "{spread?, x?, y?, rect?: [x0,y0,x1,y1]} → {id} — places the caption waiting for the picture placed last: in rect, or as wide as the picture with its top left at x/y, or beside the picture",
            caption_waits,
            place_caption
        ),
        cmd!(noundo "place.cancelCaption", "Skip Caption", [], None, "{} — the picture placed last gets no caption, and the next image loads", caption_waits, cancel_caption),
        cmd!(
            "file.place",
            "Place…",
            ["File"],
            Some("Cmd+D"),
            "{path?|base64?, name?, embed? (keep the file's bytes in the document; default: a graphic placed from a path links to its file, base64 bytes and the web always embed), frame?: id (place into), replace?: bool (default true: with no `frame` and none of spread, page, x, y, width, height and rect, the picture goes into the one selected frame, in place of its own; false ignores the selection; the same for video, sound, text and spreadsheets), graphic?: bool (take only a picture: any other file is refused with the formats a frame takes), caption?: true|{text?, position?, offset?, height?, style?}|\"click\" (pictures: beside the picture in the same step → captionIds, or placed next by place.caption; a picture that loads the cursor asks for it once placed), spread?, x?, y?, position?: original|cursor (a snippet, as snippet.place takes it), width?: finite number > 0 (null: absent; a new frame then has the size of what the graphic shows, up to 60 % of the page's width), height? (video/audio), pdfPage?: n (1-based, Image Import Options), pdfCrop?: crop|art|trim|bleed|media|contentVisible|contentAll (the box the graphic shows; default crop, for an .ai contentVisible; `width` is the whole page's), import?: {pages?: n | \"2\" | \"all\" | \"1, 3-7\" (any order, repeats allowed, at most 1000), crop?: as pdfCrop, transparentBackground?: bool (false: the page is drawn on white; default true), layers?: [{name | key, visible}] (PDF and PSD: a name is for every layer called so, a key of import.inspect for one; the others show as the file saves them), layerComp?: name (PSD: the layers its layer comp shows, which `layers` then changes), updateLayers?: keep|file (PDF and PSD: whether an update of the file keeps that choice), clip?: as the command's own `clip` (PSD, TIFF, JPEG, PNG), png?: {transparency?: bool, background?: none|white|file, gamma?: 0.01 to 3|null}} (Import Options; import.inspect lists what a file offers; an option the file's format doesn't have is refused, and of a document only `pages` applies), clip?: \"auto\"|\"none\"|{savedPath: n}|{alphaChannel: n|\"transparency\"} (the picture's clipping path, from a path or channel of its file by the positions import.inspect gives; default auto: the path a PSD, TIFF or JPEG marks as its clipping path, else none; wins over the one in `import`; one that can't be read gives a warning and none), loadCursor? (with no frame to fill and no x/y, an image loads into the place cursor, as File › Place; so does a snippet (.idms), which without it lands as snippet.place's does), append? (with loadCursor: queue the image after those already loaded instead of replacing them), layoutPage?: n (a page of a DesignCraft, IDML or INDD document, as `import.pages` with one number; default 1), page?, rect?: [x0,y0,x1,y1] (text: a new frame there), newFrame?: bool (text: always a new frame, whatever is selected and wherever the insertion point is; default false), autoflow? (threads one frame per page column from the first frame on, adding pages until the text fits), removeStyles?, styleMap?: {imported name: document style}, styleConflicts?: useExisting|redefine|autoRename, link? (keep the file linked in the Links panel; default: the linkTextFiles preference), sheet?: {sheet? (a worksheet by its exact name; default: the first), range? (\"A1:G15\", \"B3\" or a range name; default: the used range), hidden? (include hidden rows and columns; default true), table?: formatted|unformatted|tabbedText|formattedOnce (default unformatted; formattedOnce: Update Link changes only the cell texts), tableStyle? (with unformatted; default [Basic Table]), align?: current|left|center|right (default current), pictures? (pictures in or over cells become graphic cells; default false), decimals?: 0-15 (fraction digits numbers keep; default: as the spreadsheet's General form shows them), quotes? (typographer's quotes in text cells; default false)} (Spreadsheet Import Options; other files ignore it; place.sheets lists a workbook's sheets and range names), colorProfile?: default|embedded|profile name, renderingIntent?: document|perceptual|relative|saturation|absolute (raster images only, not with loadCursor; without them the Color Settings policy for the image's colour model applies)} — places an image into `frame` when given; otherwise any explicit x/y/spread/width creates a new frame; otherwise uses the selected empty or graphic frame when it is the only object selected and isn't locked (the frame keeps its size, fitting options and swatch, and a picture nothing else shows leaves the document), or creates a new frame; a graphic's result has replaced: whether a frame took it, and note: why the selection didn't; several `import.pages` load the place cursor, one entry each, save the first when `frame` is given, which it fills (x, y, spread and width are refused) → {assets, pages, loaded, remaining, id?, replaced?}; warnings: what the file lacked (a page box, a clipping path), and for an EPS what isn't drawn as the file describes it (in a window its artwork is converted after placing: links.list says then); a page of a document (.designcraft, .idml, .indd) is placed as the group of the objects on it, at its own size with its top left at x/y (default 0, 0): hidden objects, those on hidden layers and those of its parent page stay behind, the rest goes on the active layer, unlocked, and threaded text brings the part the page shows → {id, items, droppedActions?: button actions lost because what they act on was not placed, warnings?}; with loadCursor its first page, or each of `import.pages`, waits in the place cursor, which changes nothing in the document → {pages, loaded, remaining, name, documentPages: how many the document has, skipped?: [pages without objects, 1-based], warnings?}; several pages need loadCursor, a `frame` is not filled (the page waits in the cursor, and note says so), and the document itself is refused; text files (.txt, .docx, .rtf, .md) and spreadsheets (.xlsx, .xls, .ods) go into the insertion point, the selected text or empty frame (as `replace` says) or a new frame on `page`/`rect`, never into a frame that holds a picture, as a picture never goes into a text frame with text; with the insertion point or a text selection in a table cell, into that cell, where every table (a spreadsheet's too) becomes tabbed text: one paragraph per row, cells joined by tabs. Text placed at an insertion point or in a cell is not linked (a warning says so) → for text, {story, pagesAdded, overset, warnings, cell?: {table, row, col} when it went into a cell}",
            has_doc,
            file_place
        ),
    ]
}
