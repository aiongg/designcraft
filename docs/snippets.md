# Snippets

A snippet is a file of page objects. It keeps the objects' positions relative to each other, their layers' names, and the styles, swatches, fonts and pictures they use.

## Saving one

Select the objects and choose **File > Export > Export Selection as Snippet**. The file is an `.idms`, named after the first object unless you type another name. Saving changes nothing in the document.

- Pictures are written into the file, those of linked files too, with the link they had.
- A text frame brings its whole story, also when only one frame of a thread is selected.
- What a snippet can't keep, such as notes, endnotes, buttons and form fields, is listed in the status line. It is what an IDML export doesn't keep either.

Dragging objects out of the window makes the same file on systems where the app can start a file drag. No current build has one: the status line then points to the menu command.

## Placing one

**File > Place** takes `.idms` files, alone or with pictures. Each waits in the place cursor, which shows a dashed outline of its objects where they will land.

| Position | What a click does |
|---|---|
| Cursor Location (default) | Puts the top left of the objects at the pointer |
| Original Location | Puts them where they were on their own spread; the click only chooses the spread |

Set it in **Preferences > File Handling > Snippet Import > Position at**. Hold Alt (Option on macOS) while clicking to use the other one once. Enter places the snippet too, with the top left of the visible area as the point; Alt+Enter uses the other position. Escape skips it.

What comes with the objects:

- A style, swatch or stroke style whose name the document has stays as the document defines it, and the objects take that definition. The status line says how many differ.
- An object goes to the layer with its layer's name. Without one, a new layer is added in front. If that layer is locked, the object goes to the active layer.
- Fonts that aren't installed are named.

The older `.inds` form isn't read: save it again as `.idms` in the application it comes from. A file over 256 MiB, with more than 100,000 objects, with a picture over 128 MiB or nested deeper than 64 levels is refused.

## Automation

```json
{"command":"snippet.export","params":{"path":"/work/part.idms"}}
{"command":"snippet.place","params":{"path":"/work/part.idms","x":72,"y":72}}
{"command":"snippet.place","params":{"path":"/work/part.idms","position":"original"}}
{"command":"prefs.set","params":{"snippetImportOriginalLocation":true}}
{"command":"place.load","params":{"files":[{"path":"/work/part.idms"},{"path":"/work/photo.png"}]}}
{"command":"place.drop","params":{"x":72,"y":72,"position":"cursor"}}
```

`snippet.place` with `x` and `y` uses them; without them it follows the preference, and says in `note` when that asks for a pointer there isn't. Its result lists `conflicts`, `missingFonts`, `layersCreated` and `lockedLayers` when there are any.

`snippet.export {format: "designcraft"}`, or a path ending in `.designcraft`, writes a DesignCraft document that loses nothing. `snippet.place` reads both forms. Object libraries and the conveyor keep the DesignCraft form.
