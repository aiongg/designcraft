# Multiple images and contact sheets

Choose **File > Place** (Cmd+D on macOS) and select several images, or drop a selection of images from your file manager onto the document. Multiple images load into a placement cursor in the order supplied by the file picker (or the drop). The cursor shows the next image's thumbnail and, beside it, how many are loaded ("(6)").

- Turn the picture on the cursor off with **Show Thumbnails on Place** in Preferences > Interface; the badge and the count stay.
- Click to place the next image at its natural size.
- Drag to draw its frame: it keeps the image's proportions, and shows the scale beside the pointer.
- Click an existing graphic frame to replace its contents.
- While drawing, Right/Left add/remove columns and Up/Down add/remove rows; hold Cmd (macOS) or Ctrl (Windows/Linux) with Right/Left or Up/Down to adjust the column or row gap (add Shift for 10× steps). Release to place a grid in row order with 6-point default gutters. Extra images remain in the cursor; unused grid cells create no empty frames. A drag too small for the grid's cells shows and places one frame instead, as an ordinary drag does.
- Hold Shift+Cmd (macOS) or Shift+Ctrl (Windows/Linux) while drawing to give every loaded image a cell: the columns and rows are chosen to suit the area, and the drawing shows them. With one image loaded the keys do nothing.
- Press Escape to drop the current image and load the next one; Escape on the last image ends placing. Selecting another tool cancels the remaining placement.
- When no drag is in progress, Right/Down and Left/Up cycle the loaded images: the next or previous one becomes the current one.
- Switching to or opening a document, or closing the active one, also cancels it, and goes back to the Selection tool.

For larger selections, choose **File > Place Contact Sheet…** after loading the images. Set columns, rows, gutter and page margin. All remaining images are fitted proportionally and centered in equal frames across as many new pages as needed. The default is 3 columns by 4 rows. New pages use the last document page's size and have no parent-page artwork. The entire contact sheet is one undo step.

A single file fills the one frame you have selected, empty or with a picture. A picture it replaces is gone from the document when nothing else shows it; the frame keeps its size, fitting options, crop and swatch, and Edit shows **Undo Replace**. Otherwise the picture loads the place cursor; when something is selected that can't take it (several objects, a text frame, a locked frame), the status line says so. While files wait in the cursor, another File > Place adds to them and leaves the selection alone. Video, sound, text and spreadsheets follow the same rule for the frame they go into, and text never goes into a frame that holds a picture. Several files go to the place cursor whatever is selected, even with a PDF first. The place cursor holds up to 1000 images, counting those already in it when a batch adds to them. Rows and columns each range from 1 to 100. A file that can't be placed is left out and named with the reason, and the others load; when none can be, the queue and the document stay as they were. An invalid grid or contact-sheet area also leaves the document and queue unchanged.

With a picture selected, **Replace Image** in the Properties panel puts another file in its frame. An empty graphic frame has **Import Image** in the Contextual Task Bar, and an empty page shows **Start with Image** below it until it holds an object or you close it.

## Place Options

**File > Place Options** keeps the choices for the next Place, between sessions. They belong to the application, not to the document.

- **Show Import Options** (off by default): each file that has import options asks for them before it is placed ([below](#import-options)).
- **Replace Selected Item** (on by default): off, the selected frame is left alone and the picture loads the place cursor. A file dropped on a frame, or placed with a frame's own Replace Image or Import Image button, goes into that frame either way.
- **Create Static Captions** (off by default): after each picture you place, the next click or drag places its caption (Enter places it at the pointer; Escape skips it, and so does choosing another tool or another Place). A click makes a frame as wide as the picture. The caption holds the file name as ordinary text. A grid or a contact sheet gets its captions at once, below the pictures, in the same undo step; the status line says when they overlap the next pictures. A picture placed into a table cell gets none. The choice is taken when the files are loaded: switching it off or on later doesn't change the files already waiting.

`place.options {replaceSelected?, createStaticCaptions?, showImportOptions?}` sets and reads them in the running app. Engine commands don't read them: `file.place` takes `replace` and `caption`.

## Import options

With **Show Import Options** on, a dialog opens for each PDF, .ai, PSD, TIFF, JPEG, PNG, DesignCraft, IDML or INDD file placed with File > Place or dropped. **File > Place with Import Options…** does the same for the files you choose this once. Word, RTF and spreadsheet files open their own options. Any other file is placed at once, and the status line says that its format has no import options. A pasted file is not asked about. Links › Relink… asks for the options of the new file ([linked-artwork.md](linked-artwork.md#import-options)).

- **Previewed Page**, **All** or **Range** chooses the pages; typing a range such as `3, 1-2` chooses Range. Up and Down in the page number, or the arrows beside it, turn the preview. Several pages load the place cursor in the order given, at most 1000 at a time; with a frame to place into, the first page fills it and the others go to the cursor, after the files that wait there. OK is off while a page doesn't exist, and the dialog says why.
- **Crop to** is the box of the page to show, for a PDF or .ai file. The pages of a document keep their own sizes.
- **Transparent Background**, off, puts white behind the page of a PDF or .ai file.
- **Apply Saved Clipping Path** and **Alpha Channel** clip a PSD, TIFF or JPEG (which has no channels) as it is placed. When the choice gives no clipping path, as with an empty channel, the dialog says why, and OK places the picture unclipped.
- **Show Preview** shows the page with the crop outlined.

The dialog opens on the page number, or on OK when the file has no pages to choose, so Enter places the file as it is.

Several files ask one at a time, in their order. A screen reader is told the file's name as its dialog opens, and which of the files it is ("photo.psd, 2 of 5"). OK places the file and Cancel skips it; either goes on to the next file. A file that can't be placed is left out too, and named with the reason at the end. A file you place or drop while a dialog is open waits its turn after the others. Closing the document ends them all.

With the option off nothing asks: a PDF or .ai file of several pages gives its first page, with the crop you last chose for that format, and the status line says how to choose another.

## Dropping files

- When the drop position is known, one image dropped on an empty or graphic frame fills it or replaces its image. A drop elsewhere on the canvas places the image there at its natural size, but at most 60 % as wide as the page, unless images are already queued.
- When the position isn't known (as can happen with Explorer on Windows, and in a browser), or it is off the canvas, a picture, PDF, video or sound goes where **File > Place** puts it: into the one frame selected, as **Replace Selected Item** says, otherwise a picture or PDF loads the place cursor. Several such files dropped together leave the selected frame alone.
- Several images dropped together load into the place cursor in the order they came, wherever they are dropped.
- Images that load the place cursor queue after any images it already holds.
- DesignCraft, IDML and InDesign documents open; text files (.txt, .docx, .rtf, .md) and spreadsheets go into a new frame on the page they are dropped on, or on the page in view, never into the selected frame or the text being edited; a PDF is placed where it is dropped (or fills the frame under it); swatch exchange (.ase) files load their swatches.

- A snippet (`.idms`) lands where it is dropped, over any frame there, or loads the place cursor (see [snippets.md](snippets.md)).

Each placed image links to its file (see [linked-artwork.md](linked-artwork.md)). Images supplied as `base64` bytes are embedded, as on the web.

Images here are SVG, PSD and EPS files and every raster format DesignCraft decodes: PNG, JPEG, TIFF, WebP, GIF and BMP, and also TGA, ICO, Netpbm, PCX, XPM, DDS, QOI, OpenEXR, Radiance HDR, FITS, DPX, Cineon, DICOM, Amiga IFF, JPEG 2000 and JPEG-LS. HEIC/HEIF pictures are not opened: convert them to JPEG first. In a folder chosen for Relink to Folder they are named with the reason.

## Automation

All placement behavior is available through the engine, CLI, control channel and MCP:

```json
{"command":"place.load","params":{"files":[{"path":"/images/one.png"},{"path":"/images/two.jpg"}]}}
{"command":"place.load","params":{"files":[{"path":"/images/three.png"}],"append":true}}
{"command":"place.grid","params":{"rect":[36,36,576,756],"columns":3,"rows":4,"gutter":6}}
{"command":"place.grid","params":{"rect":[36,36,576,756],"columns":3,"rows":4,"columnGutter":12,"rowGutter":4}}
{"command":"place.grid","params":{"rect":[36,36,576,756],"fitAll":true,"caption":true}}
{"command":"place.contactSheet","params":{"columns":3,"rows":4,"gutter":6,"margin":36}}
{"command":"place.drop","params":{"x":36,"y":36,"allPages":true}}
{"command":"place.skip","params":{}}
{"command":"place.cycle","params":{"dir":1}}
{"command":"place.cancel","params":{}}
```

`place.cancel` clears every loaded image at once.

A PDF of several pages (or an .ai file of several artboards) loaded with `place.load` waits as one item and shows "p 1/12" beside its first page, which `place.drop` or a click places. `place.drop {allPages: true}`, or a click with Option (macOS) or Alt held, places every page at that point, one over the other, each in a frame of its own size with the first page at the back. File > Place asks for one page and loads that page alone.

`caption: true` (or `{text, position, offset, height, style}`, as `object.caption` takes them) in `file.place`, `place.drop`, `place.grid` and `place.contactSheet` makes the captions with the pictures and answers their `captionIds`. `caption: "click"`, or `caption: true` in `place.load`, leaves each one for `place.caption {x, y}` (or `rect`); `place.cancelCaption` skips it.

Each source can instead supply `base64` and `name`, including on the web. `append` queues the images after those already loaded instead of replacing them. `place.grid` consumes only the images that fit; `place.contactSheet` consumes the entire queue. Undo removes placed frames/pages together, while the cursor remains at its current position in the queue: Undo does not put a placed image back on the cursor. The UI command `app.placeDialog` takes `paths` for a File > Place of several files without the dialog. An agent's files wait behind files the person using the window has chosen and that aren't placed yet: the result then names them in `waitingFiles`, with the reason in `waitingNote`.

### Import options

`import.inspect {path}` (or `{base64, name}`) says what a file offers without placing it: its pages and their sizes, layers, alpha channels, saved paths and PNG settings, and for an EPS its `boundingBox`, whether it `hasPreview`, and how it is drawn (`vector: {mode, warnings, substitutedFonts, reason?}`, [EPS artwork](linked-artwork.md#eps-artwork)). `import` in `file.place` and `place.load` chooses among them; in `place.load {files}` each file can have its own, which stands in for the one given for all.

```json
{"command":"import.inspect","params":{"path":"/files/brochure.pdf"}}
{"command":"file.place","params":{"path":"/files/brochure.pdf","import":{"pages":"3, 1-2","crop":"trim"}}}
{"command":"file.place","params":{"path":"/files/map.pdf","import":{"layers":[{"name":"Roads","visible":false}],"transparentBackground":false}}}
{"command":"file.place","params":{"path":"/files/cut-out.tif","clip":{"savedPath":0}}}
{"command":"file.place","params":{"path":"/files/chart.png","import":{"png":{"background":"white","gamma":1.8}}}}
```

- **Pages** are numbers and ranges separated by commas (`3, 1-2`), or `all`. They are placed in the order listed, and may repeat. One page places as any picture does. Several load the place cursor, one entry each; with a `frame`, the first page fills it and the others wait. At most 1000 pages are taken at a time.
- **Crop** takes the names of `pdfCrop`. A PDF shows its crop box by default, and an `.ai` file what is drawn on the artboard. A page without the trim, bleed or art box chosen shows its crop box, and `warnings` says so.
- **Layers** are shown and hidden by name, or by `key` for one of several with the same name in a PSD; the ones not named show as the file saves them. `layerComp` names a layer comp of a PSD, and `layers` then changes what that comp shows. Every picture made from the loaded file gets the choice, apart from one in a table cell, which shows the file's own layers. `object.graphicLayers` lists the layers of a placed graphic and `object.layerOptions {layers}` changes them.
- **A clipping path** comes from the file: `clip` is `"auto"` (the default: the path a PSD, TIFF or JPEG marks as its clipping path, else none), `"none"`, `{savedPath: n}` or `{alphaChannel: n | "transparency"}`, by the positions `import.inspect` gives. `file.place`, `place.load` and `place.drop` take it, and it wins over the `clip` of `import`. Pictures placed in table cells and by data merge follow `"auto"`. A text wrap whose contour is Same As Clipping, the default, follows the clipping path instead of the frame. One that can't be made (an empty channel, a damaged path) leaves the picture without one, with the reason in `warnings`.
- An option that a file's format doesn't have is refused, and nothing is placed. A DesignCraft, IDML or INDD document takes only `pages`.

### Pages of other documents

A page of a DesignCraft, IDML or INDD document is placed as the group of the objects on it, at the page's own size. A page with one object places that object.

```json
{"command":"file.place","params":{"path":"/files/brochure.indd","loadCursor":true,"import":{"pages":"1, 3-4"}}}
{"command":"place.load","params":{"files":[{"path":"/files/brochure.idml","import":{"pages":"all"}},{"path":"/images/one.png"}]}}
{"command":"file.place","params":{"path":"/files/flyer.designcraft","layoutPage":2,"x":36,"y":36}}
```

- With `loadCursor`, the first page or each page listed waits in the place cursor, which shows the document's name and a sheet of the page's proportions. Loading changes nothing in the document. The pages stay as they were read, also when the file changes. Without `loadCursor`, one page is placed at once.
- A click puts the page's top left at that point. A drag scales the group to fit, with its strokes and text. Each placement is one undo step.
- A page goes over a frame, not into it. Table cells, grids and contact sheets refuse it, and it gets no caption.
- An object belongs to the page its centre is over. Objects of the parent page, hidden objects, objects on hidden layers and objects wholly on the pasteboard are not placed. The rest goes on the active layer. Objects that were locked on the page are unlocked.
- Text threaded through other pages brings the part that the page shows. A table that continues from an earlier page comes whole.
- Swatches, styles and conditions the document lacks come along. Where a name is taken, the document's own definition applies. Pictures link to the source's files.
- Button actions on objects that were not placed are left out and counted in `droppedActions`.
- A page without objects is refused alone and skipped among others, with its number in `skipped`. A document can't be placed into itself.
