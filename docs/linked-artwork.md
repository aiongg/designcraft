# Linked artwork

A graphic placed from a file is linked to it. The document stores the link, a small preview (proxy) and the file's content hash, not the file's bytes. A large catalogue opens fast and its file stays small.

## What links and what embeds

| Placed from | Stored as |
|---|---|
| A file on disk (`file.place {path}`): rasters, PDF, EPS, SVG, PSD, and the other file types Place accepts | Linked |
| A PNG, JPEG, GIF, WebP, BMP or TIFF file of at most 48 KiB, by the type read from its bytes | Auto-embedded: the bytes are saved in the document and the link still follows the file |
| `file.place {path, embed: true}` | Embedded |
| Image files copied in a file manager and pasted | As `file.place {path}` stores them |
| Bytes with no file: a pasted bitmap, PDF or EPS, drag of bytes, base64 placements | Embedded |
| Any placement on the web build | Embedded |
| IDML and INDD imports | Linked, using the graphics the file references; the stored preview is the proxy when it shows the whole image, else the proxy is made from the file (a partial preview stands in only when that fails) |

Video and audio link as well, but have no image proxy (the poster frame is used when there is one). An SVG that references other files resolves them relative to the SVG's own path.

Placing reads each file once and links the graphic to it at once. The bytes just read stay in memory for drawing. When the file has a usable size and modification time, Place leaves both hashing and proxy generation to the background. If the time is missing or too recent to identify the bytes (within 2 seconds), Place records a hash from the bytes it already read so an immediate Save can still find the unchanged original. The background job makes any deferred hashes and proxies in placement order. Opening an IDML or INDD file does the same: its graphics link to their files at once, and the job makes their proxies after the document shows, except those whose package preview shows only part of the image, whose proxies are made during the open. A save before that job finishes makes any missing proxies; links with a usable fingerprint may still be saved without a hash. When reopened, those links are checked by size and time and hashed in the background.

Linked bytes are read when a render, export or check needs them. They are held in a shared cache of 512 MiB; a file larger than the cache is read for one use and not kept. A linked file larger than 1 GiB is not loaded.

## Copy and paste

- **Between DesignCraft documents and windows** a graphic keeps everything it carries: its link and status, fitting options, crop, clipping path, layer options, wrap and swatch. The pasted link leads to the places the source document knows for the file (see [Save format](#save-format)), so it finds the file the source finds, also in a document that was never saved. A link the source misses pastes as missing.
- **Into another app**, a Craft app included, the copy is a picture only, without the link and these attributes. Place the file there to bring in the full file.
- **From another app**, a PDF or EPS on the clipboard pastes ahead of a bitmap of the same copy. `edit.pasteImage {prefer: "bitmap"}` in an application window takes the bitmap instead. Either is embedded.
- **Files copied in a file manager**: each image file is placed at its actual size, all in one undo step, each a little right and down of the one before. Files that aren't images, over 256 MB or over 64 million pixels are named on the status line and left out. The image files paste ahead of text that only names them.

## Proxies

A proxy is a copy of the image no larger than 1024 px on its long side: JPEG at quality 80 when the image is opaque, PNG when it has alpha, at most 512 KiB (the quality drops to fit). CMYK sources are converted through the colour management system. A placed PDF's proxy is a raster of the placed page.

The proxy is drawn while the original loads, and in place of the original when the link is Missing or Modified. The Links panel uses it for thumbnails. It is not a level of the image's display mip chain.

## Link status

| Status | Meaning |
|---|---|
| OK | A file at the link's path holds the recorded bytes. |
| Checking | Just after the document opens: the file is being looked for in the background, and hashed when it has the recorded size and another time. |
| Modified | A file exists, but its bytes differ from the recorded ones. |
| Missing | No file at either path, or a path that is not followed (a path on another computer, a device). |
| Embedded | The bytes are in the document and no file is followed. |

An auto-embedded graphic (`autoEmbedded: true` in `links.list`, storage `embedded`) shows its file's status: OK, Modified after the file changes, Missing after it is removed. A missing one still draws from the bytes in the document, so exports don't warn about it, Preflight doesn't report it and `links.summary` leaves it out. Update reads the file again: at most 48 KiB it stays auto-embedded, larger it becomes linked. Embed makes it plainly embedded, no longer following the file.

Status comes from the content hash. A file with the recorded size and modification time is OK without a read. A file with the recorded size and another time is hashed on a background thread: a matching hash is OK and the new time is remembered, a different hash is Modified. Modification time alone is never trusted to decide Modified, because it is unreliable on network shares. A file whose file system reports no modification time is always told by its hash.

A Modified file's bytes are never adopted silently. The proxy stays on screen until you update or relink.

## EPS artwork

A placed EPS is drawn from its artwork: DesignCraft runs the file's PostScript and draws and exports the result as it does a placed PDF, as vectors with their CMYK and spot colours. The frame has the size of the bounding box whatever the file holds, and the document and an IDML export keep the EPS itself.

| Drawn | When | `epsMode` |
|---|---|---|
| As vector artwork | The artwork could be read. | `vector` |
| As vector artwork, with warnings | Something in it is replaced or missing: a font the file names but doesn't hold is replaced by the default document font, and artwork that stops at an error or a limit shows up to there. | `vectorWarnings` |
| From its preview | The artwork can't be read, it paints nothing, or it is less than 1 pt wide or high. The TIFF preview in the file shows. | `preview` |
| As a placeholder | The same, and the file has no preview. | `placeholder` |

A file may use 50 million PostScript operations and 512 MiB of memory (20 million and 256 MiB on the web). Files are converted one at a time, in the background in a window: until then an EPS shows its preview, or the grey box of a picture that is still being read, and nothing in the document changes when the artwork appears. A command run without a window waits for it.

The Links panel says after the name how an EPS is drawn, with a warning icon unless all of its artwork is. Link Info adds the reason, the replaced fonts and the other warnings. The status line says it after placing. An export that uses the preview warns: "x.eps: EPS drawn from its preview."

PDF/A, HTML, EPUB and PowerPoint take the artwork as an image. An Output conversion or a PDF/X export treats it as a placed PDF.

Not drawn: binary tokens of PostScript Level 2, CID fonts with Type 1 or Type 3 glyphs, OPI images and the plates of a separated (DCS) file.

## Linked content

An object or a story can be a copy of another one, in the same document or in another, that takes its content again when that changes. Edit › Place and Link and the Content Placer with Create Link make such copies (`content.placeAndLink`, `conveyor.place {link: true}`). The copy (the child) holds the link; the original (the parent) knows nothing of it.

- **What a link names.** Every new document has a random link id, which its file keeps. A document from before that gets one when the first link to or from it is made, and then has something to save. A link names the parent by that id, the parent's own id in it, and the file it was in. Save As and Save a Copy to another file give the new file an id of its own, so links keep following the first one.
- **Finding the parent.** An open document with the id counts, as it is in its window, saved or not. Otherwise the file is read: at its recorded path, then at its path relative to the child's document. A file with another id is a different document, and the parent is missing. `content.relinkParent` points a link at the parent document's new place.
- **Status.** Links compare content, not dates: undoing an edit of the parent makes its children up to date again. Where the parent is, its name, layer, lock and visibility don't count. A change to the definition of a style it uses doesn't count either.
- **Local edits.** `content.links` lists which parts of a child were edited here: appearance, size and shape, interactivity, frame content, others, or the text of a linked story. An update (`content.update`) replaces every part the link's options don't preserve and keeps the child's position, layer, name, script label and lock.
- **Copies.** A copy of a child follows the copy of its parent when both are copied together, else the same parent. In another document it names the parent's document. Snippets and library items can't name one: what is placed from them has no link, and the result says so.
- **Styles.** With Map Styles, a style that exists here by name stays as it is here, and the content takes its look; formatting of its own stays. Without it, one that is defined differently comes in under another name. A document's own rules (Custom Style Mapping, `style.mapping.set`) come before both; they cover paragraph, character, table and cell styles, and object styles go by name only.
- **In the window.** The Content Conveyor panel (Window › Content Conveyor; it also opens with either of its tools, key B) shows what was collected in one row, the current item in an outline and a set with the number of its objects. The toolbar below has the two tools, Create Link, Map Styles and the custom style mapping, what happens to an item once it is placed, the buttons that browse the items, Collect All Threaded Frames (for the Content Collector) and Load Conveyor…; the app remembers the options. The panel's menu, and a right click on an item, have Collect Selection, Place Current Item, Remove Item and Clear Conveyor. The Links panel lists each child as a Linked Object or Linked Story, and Link Info says what its parent is, when it was updated and what was edited here. Its badge on the page is the same chain, triangle or stop sign as a linked file's. A closed parent's file is read in the background; the row says Checking… until then, and the badge has three dots.
- **Options.** Link Options… in the Links panel's menu sets how the selected links update; with no document open it sets what new ones start with. Before an update replaces edits its options don't keep, the window asks, unless the link's warning is off. The commands never ask.
- **Placed pages.** A page of a layout document placed with File › Place has a row too, a group of the links that came with it. Those graphics are also listed on their own, as links of this document.
- **Older builds** show linked content as plain copies, and lose the links when they save. Linked stories within one document keep the older record too, which those builds follow. IDML has no such links; an export says how many it left out.

## Links panel

Window › Links lists the document's linked and embedded graphics, then its linked text files, one row each.

- **Groups.** A graphic placed more than once is a group with a row per placement. The group shows the file name, the status, the page of the first placement with the number of further ones, and the lowest effective resolution; a screen reader also hears the number of placements. A placement's row shows its object name (set in the Layers panel; the file name without one), page, layer and resolution. A group opens with its triangle or the Right arrow, and by itself when one of its placements is selected on the canvas.
- **Names.** Two rows with the same name add the folders that tell them apart. A row's tooltip has the file name and the path.
- **Graphics in text** are listed like the others. Their Layer cell says which story they are anchored in, and their page reads "Overset" when the text has no room for them. A graphic on the pasteboard has "PB" for its page, one on a parent page the parent's name.
- **Selection.** Shift and Cmd/Ctrl select several rows. The panel follows the canvas selection.
- **Go To Link** runs with Enter on a row or a click on its page number.
- **Double click.** On a row it shows or hides Link Info. On the Modified icon it updates that link, and asks first where Update Link does.
- When the number of links, or of modified or missing ones, changes, a screen reader hears the new counts.

### Columns

Name, Status and Page show by default. Layer, Type, Color Space, Actual PPI, Effective PPI, Size and Last Modified can be shown from the header's context menu or in Panel Options. Name always shows.

The list is in the document's order until a header is clicked. A click on a header sorts up, the next one down. Rows with no value for the column come last, and the placements of a group stay in page order. Drag a header to move its column and a header's edge to resize it, or press Cmd/Ctrl+Left or Right on a focused header to move it. Reset Columns in the header menu restores the default columns, order and widths. The columns are kept with the preferences, for every document; the sort is kept per document until it is closed.

Actual PPI is the resolution the file records; Effective PPI is the image's pixels over its placed size, flagged below 150. Both are empty for vector graphics. Color Space and Actual PPI come from the graphic's bytes: a linked file is not read for them, so they stay empty until the graphic has been drawn or loaded.

### Status icons

| Status | Icon |
|---|---|
| Up to date | None |
| Modified | Warning triangle |
| Missing, or a path that is refused | Stop sign with a question mark; the tooltip of a refused path says why |
| Embedded | Embedded page |
| Auto-embedded and up to date | Embedded page, with the tooltip "Small image kept in the document; still linked to its file" |
| Checking | Spinner |
| Text Modified, Edited Locally (linked content edited here, its parent unchanged) | Pencil on a chain |
| Missing Parent | Stop sign with a question mark; the tooltip says why |
| Too large to check | Warning triangle with a clock |

The words are in the icon's tooltip and in the row's accessible name.

### Footer and menus

The footer has an arrow that hides and shows Link Info, the number of selected rows, and at its end buttons for Relink… (Relink to Folder… with several graphics selected), Go To Link and Update Link.

The panel menu, in the header of the panel's group, has:

- Relink…, Relink to Folder…, Relink File Extension…, Find Missing Links…
- Update Link, Update All Links, Go To Link
- Embed Link or Unembed Link, Unlink
- Copy Info: Copy Full Path, Copy Platform-Style Path, Copy Folder Path. Several selected rows give one path per line. An embedded graphic has no path to copy.
- Utilities › File Information…
- Search for Missing Links in the Chosen Folder, Link Information, Panel Options…

The context menu of a row has the same actions, without the last group, and Select by Name. In a group, Relink… and Unlink act on the selected placement; Update, Embed and Unembed act on the graphic everywhere it is placed.

### Link Info and File Information

Link Info, under the list, shows the details of the selected row: name (and the file's when the object has a name of its own), status, path, type, size and dates, then pixel size, color space, profile, actual and effective resolution and scale, and the page and crop of a placed PDF. A value the file doesn't have shows "—"; a missing file shows the values the document recorded. Link Information in the panel menu, or the arrow at the start of the bar under the list, hides and shows the section. The two arrows beside its heading select the previous and the next link in the order the list shows and scroll the list to it; the canvas stays where it is.

File Information shows the camera data, IPTC fields and XMP properties stored in the graphic's file. It is read-only.

### Panel Options

Panel Options… sets the row size (Small, Regular or Large), whether thumbnails show in the Name column and in Link Info, and which columns show. Reset puts the default options into the dialog; nothing changes until OK. OK keeps the order and widths of the columns. The options are kept with the preferences, for every document, and are not undo steps.

### Badges on the canvas

With link badges shown (View › Extras), a click on a frame's badge acts on its graphic: a modified link is updated, a missing one asks for the file to relink to, and an up-to-date one shows its row in the Links panel. Update Link and Relink… in the panel do the same from the keyboard.

### Not supported

- DesignCraft never writes metadata into a linked file.
- The picture of a graphic cell has no row of its own: its page shows on the graphic's row, and Go To Link selects the frame showing the table. A graphic anchored in a cell's text or in a footnote is listed like any other anchored graphic.
- A linked file's own links are not listed.

## Links panel commands

| Command | Does |
|---|---|
| `links.update {asset? \| story? \| assets?, stories?}` | Reloads modified links from their files (every link when none is named). `assets` and `stories` are lists of ids, given alone or together: those of them that are modified are reloaded in one undo step. An id that names no graphic or no linked story, or a file that can't be read, fails and changes nothing. A new hash and proxy are recorded; the placement keeps its size and transform, and the graphic its page, crop and other import options. The layers a placement hides stay hidden (a name the new version lacks has no effect), and so do layers that the new version of a PSD hides and nobody chose to show, which a warning names, unless the graphic was imported with `updateLayers: "file"`: then the layers show as the new version saves them. A new version without layers that can be chosen drops the choice, with a warning. A PDF whose new version lacks the page shown keeps what it shows, with the warning "page n no longer exists", and the others update. Undoable; with nothing updated there is no undo step. |
| `links.relink {asset \| item \| story, path, import?, findOthers?, preserveDimensions?}` | `asset` points every placement of a graphic at another file; `item` points only that placed graphic at it, and the graphic's other placements keep the old file. From one PDF (or `.ai`) to another a graphic keeps its page, crop and paper, and from one PNG to another its PNG options; a file of another type is read as when it is placed. `import` takes the options of `file.place` for the new file, with one page; its layers and clip go to every placement relinked, each keeping the choice made for it of the layers not named (a choice that only an imported IDML holds goes), and an option the file doesn't have refuses the relink. The layers a placement hides stay hidden only when the new file is of the same type and has one of them; other layers that a new PSD hides then stay hidden too, and a warning names them. Each relinked placement takes the new file's size: a frame with auto-fit fits it again; otherwise, with Relink Preserves Image Dimensions on (Preferences › File Handling, or `preserveDimensions`), the new graphic fits the old graphic's box, centred and undistorted, and with it off it keeps the old scale, rotation and top-left corner and the frame crops it. Relinking to a flat raster (JPEG, PNG, GIF, WebP, BMP) clears the placements' layer options; a TIFF keeps them. With `findOthers`, when the relinked graphic was missing, the other missing graphics are relinked in the same undo step to files that hold their bytes where the relink's folder change moves them, or beside the new file; `others` counts those relinked and names those still missing. Fails if the file is missing, or if a placement of the graphic nests too deeply in the document to be reached. |
| `links.relinkFolder {dir?, extension?, assets?, missingOnly?}` | Looks for missing links in a folder (all links with `missingOnly: false`), or for the same name with another extension (Relink File Extension). A link that already names the file found is left alone (Update reads it when it changed). Returns `relinked`, `notFound` (the graphics named in `assets`, or missing, that have no such file; with `extension`, every graphic looked at that has no renamed file; otherwise, with `missingOnly: false`, only the graphics known to be missing without a look at their stored path, which may lie outside the folder: never read, or found missing when the document was opened) and `failed` (found files that could not be loaded; the other graphics still relink). Sizes, layer options, chosen layers, kept import options and failures are as for `links.relink`. |
| `links.unlink {asset \| item \| story}` | The graphic stops following its file: the bytes the document has become embedded with no link record (a modified file's newer bytes are not read), read with the same import options. A missing graphic keeps its preview (at most 1024 px) instead, with those options baked in and a warning; with no preview it fails. `item` unlinks only that placement. A story stops following its text file, as Embed does. Undoable. |
| `links.findMissing {dirs?, found?}` | Looks for each missing graphic by its file name in folder trees (20 000 files each): by default the document's folder, then the folders of its OK links, at most 8; an unsaved document has none. A file counts when it has the recorded size and bytes (a graphic that recorded neither is found by name). Every hit is relinked in one undo step, "Find Missing Links", with the size and layer-option rules of `links.relink`. Returns `relinked`, `notFound`, `failed` and `truncated`; with nothing found the document is untouched. A folder outside the automation read roots is refused. `found` hands over a search already made (the app's search on open); each graphic must still be missing and each file readable. Not on the web. |
| `links.summary` | Lists the missing graphics, the modified graphics and text files, and how many links are still being checked, by the statuses of `links.list`. A missing auto-embedded graphic is left out. |
| `links.embed {asset \| story \| assets}` | Copies the linked file into the document. With `assets`, every listed one in one undo step, or none. Fails when the file is missing or modified: update or relink first. The link record is kept so Unembed can restore it, and so are the import options. |
| `links.unembed {asset \| assets, dir?}` | Links an embedded graphic to its original file when that file holds the same bytes. Otherwise it writes the bytes into `dir` (reusing a file there with the same bytes) and links that. With `assets`, every listed one in one undo step, or none: when one can't be written, the files written for the others are removed again. Not available on the web. |
| `links.goTo {asset \| item \| story}` | Selects the frames that show the graphic, the one placed graphic, or the linked text. A graphic in text (one named by `item`, or an `asset` that is only in text) is selected as an anchored object and `frame` names the frame showing it; where it can't be selected (locked, in a footnote, in a frame that is itself anchored, the picture of a graphic cell), the frame on the page is. In overset text, and in an endnote, a frame of its story is selected and the result has `overset: true`. |
| `links.info {asset \| item \| story}` | One link's row of `links.list` with its details. For `item`, `uses` holds that placement alone. |
| `links.pathText {asset \| item \| story, form}` | The stored path as one line of text: `full` is absolute with `/` between folders on every system, `platform` is written as the system writes it, `folder` is the folder holding the file. The file needn't be there. A relative path is resolved against the document's folder, and stays relative while the document is unsaved. A path relative to the current folder of a drive (`C:q.png`) is resolved against the document's folder when the document is on that drive. Otherwise it is given as stored, with its own separators in every form, and so are a URL other than a file URL, a file URL of another computer and a volume path (`\\?\Volume{…}\q.png`). Fails for an embedded graphic, also one that keeps its link record. |
| `links.metadata {asset \| item}` | The EXIF, IPTC and XMP metadata in a graphic's file, as titled groups of rows. The EXIF tags of a TIFF whose tag values take more than 16 MiB (one with that much in layers) are left out. Read only: DesignCraft doesn't write into linked files. |

In all of these commands a null `asset`, `item`, `story`, `assets` or `stories` counts as not given.

`links.list` reports each asset's `storage` (`linked` or `embedded`), `status` (`ok`, `checking`, `modified`, `missing`, `embedded`) and, for an auto-embedded graphic, `autoEmbedded: true`. Each of its `uses` has the placed graphic's `id`, which the `item` selector takes; `links.relink` and `links.unlink` don't take a graphic anchored in text: give its `asset` instead. A use also has the object's `name`, its `layer`, whether it is `anchored` (in a story's text, a table cell, a footnote or an endnote; the text of endnotes shows without its graphics, so one there has no page) and the first words of the story it is `anchoredIn`, its `scale` across and down (1 is 100 %) and its effective resolution, `ppi`, with `ppiY` when the one down the image differs. These are measured along the image, whatever its rotation. A PDF, an SVG and an EPS drawn from its artwork have no `ppi` (null). The picture of a graphic cell is a use without an `id` (null), with its `cell`: `{story, table, row, col}`. A use whose placement overrides the file's layer visibility also has `layers`, a list of `{name, visible}`.

The row of an EPS has `epsMode` ([EPS artwork](#eps-artwork)), `epsWarnings` and `substitutedFonts`, `epsReason` when it isn't drawn from its artwork, and `epsPending: true` while a window still converts it (`epsMode` is `preview` meanwhile). They are left out when the file can't be read.

Each row also has the file's `type`, its size in `bytes` and the time it was last `modifiedAt`, as the document recorded them. With `details: true` it adds `createdAt` and, from the graphic's bytes, `colorSpace`, `profile` and `actualPpi` (the resolution the file records), null where the file has none. A linked file isn't read for these: until its bytes are in memory, because the graphic was drawn or loaded, they are left out.

## Finding missing links

In the Links panel's menu, Find Missing Links… lists one row per missing graphic, with the page of its first placement. For the selected row:

- **Search** looks for the graphic's file by name in the folder tree typed under "Search in:". A file found holds the graphic's bytes when the graphic recorded them, and becomes the candidate.
- **Link** relinks the graphic to the candidate; **Locate…** relinks it to a file you pick, the picker starting where Default Relink Folder says. With Relink others on (the same setting as Search for Missing Links in the Chosen Folder), the other missing graphics found from that file relink with it. Each relink is one undo step, and every graphic it relinked leaves the list.
- **Leave Offline** and **Leave All Offline** close rows without changing anything.

The dialog closes when no row is left. It is desktop only, and its menu row is disabled when nothing is missing.

## Save format

A document with any linked asset is written as format version 5; otherwise the version stays 2, 3 or 4 as the content needs. Older readers reject version 5 as too new.

- A linked asset is saved as its record (absolute path, path relative to the document's folder, size, modification time, SHA-256 hash) plus `proxies/<id>.jpg` or `.png`. The original is never written into the file.
- The relative path is for the folder of the saved file, so a document and its Links folder can move together. After such a move the two paths name different places. The document keeps both, and every later save, copy, undo step and recovery snapshot keeps them too; the relative path is written anew for each file. When the check after opening finds a linked graphic at the second place, that place becomes its link and the first is forgotten.
- Automatic recovery snapshots use the same layout. A save or snapshot makes the proxy of a linked graphic that has none yet; recovery snapshots make it on their background thread.
- **Save a Copy** with `embedLinks: true` copies every linked file in, making a portable document. A linked file that cannot be read stops that save with an error.

## Opening

Opening reads no original and asks nothing of the file system: a background check looks for each link at its absolute path, then at the place its relative path names from the document's folder. A match on size and time is OK without a read; other candidates of the recorded size are hashed. When both paths exist, the file whose hash matches wins.

When that check finds missing graphics, Preferences › File Handling › Find Missing Links When Opening decides what happens, once per opened document:

- **Find and Relink Automatically** (the default) searches the document's folder and the folders of its OK links on a background thread, as `links.findMissing` does, and relinks what it finds in one undo step, "Find Missing Links", which marks the document modified. The status line reports "Found {count} missing links near the document". The window shows at once; the search never holds it up.
- **Ask First** searches only when "Search Near Document" is chosen in the warning.
- **Don't Search** searches nothing.

Then, with Check Links When Opening Documents on (the default), a document with missing or modified links opens the "Missing or Modified Links" warning once. It counts and names the problems and offers Update Modified Links, Find Missing Links…, Relink to Folder… and Close.

## Old files with embedded images

A document saved before version 5 embeds every placed file. When such a document is opened from a path, each embedded asset that has a link whose file exists at the same size is compared byte for byte with that file in the background. Confirmed assets get a hash and proxy, and the next save writes them as links. After that save their bytes are released from memory. Assets whose file is missing or different stay embedded.

The status line reports once: "N images will be saved as links to their files (Links ▸ Embed keeps a copy)". `links.embed` undoes the migration for one image.

## Packages, export and preflight

- **Package** and **Copy Link(s) To** copy the original files disk to disk into `Links/` and relink to the copies, hash-checked. A linked asset stays linked, now to its copy. A missing or unreadable file is left as a missing link; no empty file is written in its place.
- **Before PDF export, EPUB export and Print**, a document with missing or modified graphics asks first ("Links Need Attention"): Update and Continue, Continue Anyway, or Cancel back to the export settings. When the update has a warning, or leaves a link as it was, Update and Continue goes back to the export settings too and the status bar says why. While links are still being checked the output goes ahead. Batch export, book export and commands run headless never ask; `links.summary` gives the same facts.
- **Export** (PDF, flattened output, EPS and the other formats, alpha wraps) uses the file on disk. When the link is Modified, the export uses the current file and warns. When the file is Missing, the export uses the proxy (a preview of at most 1024 px) and warns by name; with no proxy the image is skipped and the export warns ("image `x` was skipped: …"). A placed PDF whose layers are hidden or overridden is left out instead of drawn from the proxy, which shows every layer. HTML, EPUB, PowerPoint and IDML read linked files the same way; Package and Copy Link(s) To warn when they copy a Modified file.
- **Preflight** reports `missingLink` (error) for Missing links, with the reason when the path is refused, and `modifiedLink` for Modified ones ("exports use the file as it is now").

## Web builds

The web build cannot read files, so it embeds everything it places (none of it auto-embedded), cannot unembed and cannot search folders for missing links (`links.findMissing` fails with "the web version can't search folders; use Relink to Folder…"). Links › Relink… and Relink to Folder… take files from the browser's file and folder pickers instead (`links.relinkFiles`): a missing graphic takes the file whose path ends most like its link, and the bytes become the document's copy. A document with linked assets opens with their proxies. Saving it on the web keeps the link records as version 5 and warns: "N linked files are saved as links only: the web version can't read them to embed them".

## Clipping paths of relinked graphics

A graphic relinked to a file of another size keeps its clipping path, scaled with it, so the path cuts out the same part of the picture. An `import` with `clip` makes the path anew from the new file.

## Import options

With **Show Import Options** on, a placed file first opens a dialog with what its format offers. The same choices are the `import` parameter of `file.place` and `place.load` ([multi-image-placement.md](multi-image-placement.md)).

The Image tab of a PSD, TIFF or JPEG:

- **Apply Saved Clipping Path** clips the picture to the path the file marks as its clipping path. It is on when the file marks one, so OK clips without another click.
- **Alpha Channel** (PSD and TIFF) clips to the outline of a channel, or of the picture's own transparency. With a clipping path applied too, the path clips and the dialog says so.

The Image tab of a PNG:

- **Use Transparency Information** off makes every pixel opaque. With it on, the transparent pixels stay so or lie on white or on the background colour the file names.
- **Apply Gamma Correction** corrects the colours by **Gamma Value**, 0.01 to 3.0; 2.2 changes nothing. It is on when the file names a gamma in that range and has no colour profile, with the file's gamma as the value.

The Layers tab of a PDF, `.ai` file or PSD with layers chooses the ones the placement shows. **Update Link Options** says what Update Link does with that choice: keep it, or show the layers as the updated file does. **Bounding Box (Visible Layers Only)** measures the layers the file shows, not the ones chosen here.

A PSD with layer comps has a **Layer Comp** list above its layers: Last Document State, the comps by name, and Custom when the layers match none of them. A comp sets which layers show and nothing else, neither positions nor effects. How the layers of a PSD are drawn, and what is left out, is in [placed-psd-layers.md](placed-psd-layers.md).

Links › Relink… opens the same dialog for the new file while Show Import Options is on, the browser's Relink… too; the `import` parameter of `links.relink` takes the same choices. For a file of the old one's type it opens on what the graphic has: its page (page 1 when the new file lacks it), crop, paper, layers and PNG settings. OK relinks in one undo step and Cancel leaves the graphic as it was. Layers left alone stay as each placement has them. A clip made from the path or channel of the same name is made again from the new file; one the dialog doesn't show, such as a path edited by hand, stays unless you choose another. Relink to Folder, Relink File Extension and Find Missing Links don't ask.
