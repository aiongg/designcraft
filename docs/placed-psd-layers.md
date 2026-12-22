# Layers of a placed PSD

A placed PSD shows the merged picture saved in the file until you choose which of its layers show: on the Layers tab of Import Options as you place it ([linked-artwork.md](linked-artwork.md#import-options)), or later with Object › Object Layer Options. DesignCraft then draws the layers itself, in the file's own colour mode, for the canvas and for exports. The choice belongs to the placement. The file and its link stay as they are, and the drawn picture is not saved in the document.

## Choosing layers

- The list is in the file's order, top layer first, with each group before what it holds. A hidden group hides its layers and leaves their own check boxes alone.
- Every layer is a choice of its own, also when two have the same name. (In a PDF, layers of one name change together.)
- **Layer Comp** is there when the file has comps. Last Document State shows the layers as the file was saved. A comp shows the layers it recorded; its positions and effects are not applied. Custom stands for a choice that matches none of them. When the file's list of comps is damaged or too large to list, the dialog says so and the layers can still be chosen one by one.
- Alt-click (Option-click on macOS) on a check box, or Shift+Space while it has the focus, shows that layer alone; a second time brings back the layers the file shows.
- With several graphics selected, a change goes to every one that has the layer at the same place in its groups.
- When the choice equals what the file shows, you see the saved picture, exactly.
- Update Link and Relink keep the choice. A layer that the new file hides, and that you had not chosen to show, stays hidden, and a warning names it.

## What isn't drawn

- **Layer effects, adjustment layers and smart filters.** The dialog says how many layers this concerns: "Preview approximates this file: 2 effect or adjustment layers are not applied." Object Layer Options repeats it in the status line after OK.
- **Damaged layers** are left out. The Layers tab says how many.
- **Clips, text wrap and colours taken from the picture's pixels** go by the picture saved in the file, not by the layers chosen.

## When the saved picture shows instead

The reason stands in the dialog, over the list when no layers can be chosen and under it when a drawing didn't work out. The status line gives it when the canvas can't draw a choice, once for each file and choice.

- The file's colour mode or depth is one whose layers can't be drawn. The layers are listed and can't be changed.
- The file is damaged, or too large to draw.
- Drawing takes too long: over 20 seconds for the canvas and the dialog, 5 seconds in the browser, 5 minutes for an export. An export tries again what the canvas gave up; what took an export too long isn't tried again for the same version of the file.
- The linked file is missing, or has changed since it was placed or updated: the canvas shows the preview stored in the document. The chosen layers show once the file is back or the link is updated.
- In the browser, the layers of a PSD of more than 2,000,000 pixels (about 1,600 × 1,250) can't be chosen, because drawing them would freeze the page.

## While the layers are being drawn

The canvas draws the layers in the background, for the pages it shows, one picture at a time. Until a picture is done, it shows a light box, or a coarser picture of the same choice if there is one. Nothing else waits for that or starts it: the first-page picture stored in a saved document and a page rendered with `ui.render` show what is there by then. `ui.render` names each PSD that doesn't show its chosen layers in `warnings`. Exports draw the layers they need themselves before they render.

## In exports

- An export of some pages draws the layers only of the PSDs those pages show: their own, those of their parent pages, and those anchored in the text of their frames. It says nothing about the others. HTML and reflowable EPUB follow the content, whatever page it is on.
- A warning names each picture that an export doesn't show as chosen, and says why: a reason above, layers that are only approximated or are damaged, a linked file that is missing or has no layers any more. When two graphics have the same name, it adds the link, or the number of an embedded one. An export of several files puts the file's path before it.
- One export holds up to 4 GB of drawn pictures (512 MB in the browser). Past that, the saved picture is used, with a warning.
- IDML holds the PSD itself and names the chosen layers beside it. When the file is missing or its layers can't be read, a warning says that the choice is not written.
- A trial run of a print, a booklet or a batch export (`dryRun`) draws no layers. The preview of a page of another document, in Import Options, draws them, except in the browser.

## Automation

`import.inspect` and `object.graphicLayers` list the layers and comps; the `import` parameter of `file.place`, `place.load` and `links.relink`, and `object.layerOptions`, choose them ([control-protocol.md](control-protocol.md)).

`hidden` of `object.layerOptions` is the older form: one list for every selected graphic. It changes a PSD only when an entry is one of its layers; `useDefaults: true` resets every one. Choosing or resetting the layers of a PSD that came from IDML drops the layer options the IDML gave it.
