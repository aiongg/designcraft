# Control protocol

Start the app with `--control <port>` (or `DESIGNCRAFT_CONTROL_PORT`). The server listens on
`127.0.0.1` only and speaks JSON lines: one request object per line, one reply per line.

For an isolated native test profile, set `DESIGNCRAFT_CONFIG_DIR` to a dedicated directory before
launch. UI/engine preferences and the `Recovery` directory then live under that root. An unset
override preserves the usual platform paths (or `DesignCraftData` next to the executable when a
`portable.txt` sits there); an explicitly empty override disables those paths.
`DESIGNCRAFT_NO_PREFS` still disables preference reads/writes independently of recovery.

Control pointer and key input is queued across native frames. After a drag, wait for both the
expected document state and `document.inspect.canUndo` before testing undo; an object can appear
in the preview before its undo entry is committed. On macOS, default shortcuts owned by the native
menu (including Command-Z) are skipped by the egui shortcut handler. `ui.key` does not send a Cocoa
menu event; use `ui.menu.invoke` for a menu-command test and test physical accelerators separately.

**Only requests are read.** Every line must be a JSON object with a string `method` (`id` and `params`
are optional; blank lines are skipped). Anything else gets one error reply
(`{"ok": false, "error": "… closing the connection"}`) and the server **closes the connection**, so
nothing sent after it on that connection runs. That covers text that isn't JSON, a JSON array or number,
an object without `method`, invalid UTF-8, and a line longer than 4 MiB. An HTTP request (for example a
web page's cross-origin `fetch` to `127.0.0.1:<port>`) therefore can't smuggle a command in its body:
its request line is rejected first. At most 16 connections are served at once; further ones get an error
line and are closed. Clients that get an error reply should reconnect. The port has no authentication,
so only enable it while you use it. Transport: `apps/designcraft/src/control_server.rs`.

**The agents channel.** While agents may use DesignCraft (*Preferences › AI Agents › Let AI agents use this window*;
with the suite's AI-MCP flag, the ArtCraft Launcher's switch instead), the window also serves the same methods on a
second loopback port, for agents (plain `designcraft-cli mcp`, [mcp.md](mcp.md#in-the-open-designcraft-window)).
That port is the shared Craft server (`craft_automation::agents::AgentLink`): each connection must sign in first
with the challenge handshake (`auth.challenge {clientNonce}` answered with `{serverNonce, serverProof}`, then
`auth {proof}`) against the token in `agent-control.token` in the settings folder; `agent-connection.json` beside it
names the port and the app's process id. A request line there is at most 1 MiB and a reply at most 8 MiB. Every
request on it runs inside the agent folders (by default `Documents/ArtCraft/Agents/DesignCraft`): a file it reads or
writes elsewhere is refused (fixed paths that are not agent input, such as the installed fonts `file.package` copies,
are not checked; the package it writes is), as is input it queues that would, and it can't change the agent settings
(`app.agentSettings`, Preferences). A window started with `--control` doesn't open the agents channel.

```json
{"id": 1, "method": "engine.execute", "params": {"command": "frame.create", "params": {"rect": [36, 36, 300, 200], "content": "text"}}}
{"id": 1, "ok": true, "result": {"id": 10, "story": 11}}
```

| Method | Params | What it does |
|---|---|---|
| `engine.execute` / `ui.menu.invoke` | `{command, params}` | Run any engine or UI command (see `engine.commands`). `ui.menu.invoke` without `params` acts like choosing the menu item: a command labelled "…" that takes parameters opens its dialog. A key the command's params description doesn't name is an error (`unknown parameter …`), not ignored |
| `engine.commands` | — | Every command: id, label, menu path, shortcut, params doc, enabled |
| `document.inspect` | — | Pages, spreads, items (a graphic frame with its fitting options and display setting under `graphic`), stories (overset), styles, swatches, selection |
| `object.levels` (through `engine.execute`) | `{ids?, content?}` | Transparency per level of the named or selected objects (with the Type tool and no `ids`: the frames showing the text): `{count, available, levels}`. `available` lists the levels every target has, in Effects panel order (`object`, `stroke`, `fill`, `text`; `graphic` alone for a Direct Selection of a placed graphic). `levels` has one entry per level any target has: `{level, opacity, blend, effects, mixed: {opacity, blend, effects}}`, where `effects` names the effects turned on (`dropShadow`, `innerGlow`, …) and a value the targets differ in is `null` with its `mixed` flag true. `content` stands for the Direct Selection of the graphic (default: the selection's). `object.opacity`, `object.effects`, the single-effect commands and `object.clearEffects` take `level` to edit one |
| `ui.inspect` | — | Tool, UI state, view (zoom/origin), canvas rect, panel layout (`docking`), perf, Separations Preview (`separations`: plate, hidden and shown plates, ink limit, each separated spread's plates), interface theme (`appearance`: the `window.appearance` report), list panel selections (`listSelections`: `paragraphStyles`, `characterStyles`, `objectStyles`, `cellStyles`, `tableStyles`, `swatches` as names, `layers` as layer ids and `links` as the selectors the `links.*` commands take, each the active document's selected rows in the order they were picked; empty arrays when none), the Links panel's list (`linksPanel`, see [Links panel](#links-panel)), the Library panel (`libraryPanel`, see [Library panel](#library-panel)), the Control panel's mode (`controlBar.mode`: `page`, `text`, `table` or `object`) |
| `ui.docking` | — | The panel layout in use, the focused panel and the docking hit rects (see Shared panel docking) |
| `ui.menu.list` / `ui.tool.list` | — | Menu tree / Tools panel groups |
| `ui.tool.select` | `{tool}` | Select a tool (`selection`, `type`, `rectangleFrame`, …) |
| `ui.pointer` | `{events:[{kind: down\|drag\|up\|move\|doubleclick, x, y, space?: "screen"\|"canvas", clicks?, mods?}], mods?}` | Drive the active tool through the same code path as the mouse; `clicks` on a `down` is the press count (3 = triple click); `mods` is `{shift?, alt?, cmd?, ctrl?, space?}`, and an event's own `mods` replace the request's for that event, so one request can change modifiers between events; an unknown key or non-boolean value is an error and runs no event; returns the selection, the tool and its cursor at the last event (e.g. `LoadedText`, `ThreadLink`, `Unthread`) |
| `ui.key` / `ui.text` | `{key, shift?, alt?, cmd?}` / `{text}` | Synthetic keyboard input (typing into a text frame) |
| `ui.ime` | `{preedit?, active?: [start, end], commit?}` | Input method events as the system IME sends them: marked text (shown in place, `active` is the clause being converted, in characters) and the committed text (typed as one `text.insert`) |
| `ui.paste` | `{text}` or `{image}` | What Ctrl/Cmd+V delivers from the system clipboard: text into the text being edited, SVG markup (vector art copied in Illustrator, VectorCraft or Figma) as editable paths in the middle of the view, or an image (`image`: an image file as base64) as an embedded image in the selected empty frame or in the middle of the view (`edit.pasteImage`) |
| `ui.clipboard.set` / `ui.clipboard.get` | `{text?, pdf?, image?, files?}` (at least one; `pdf` and `image` as base64, `files` the paths a file manager copies) / — | The clipboard control requests use in place of the system clipboard, which they never read or write. `set` is another application's copy: Edit › Paste and the other Paste commands run afterwards by control read it, until a Copy or Cut under control replaces it. `get` returns `{text}`, the text of that last Copy or Cut or of `set`; `null` when it holds none. `edit.pasteImage {prefer}` with no picture of its own takes the PDF or the image `set` gave. Until the first `set`, Paste under control takes the session's own copy as before |
| `ui.move` / `ui.click` / `ui.drag` | screen points, `button?: left\|right\|middle`, `count?: 1–255` (click/drag, default 1), `steps?: positive integer` (drag, default 8), `mods?: {shift?, alt?, cmd?, ctrl?}` (click/drag), `modsAt?: [{step, mods}]` (drag) | Real egui pointer input — reaches every widget, menu and panel. `mods` are held from the press; `modsAt` changes them from drag step `step` on (0 is the press, `steps` the last move before the release; steps must increase). Each change reaches egui as a modifier change ahead of that step's pointer event, and the modifiers are released after the gesture. An unknown key, a step past `steps` or steps that do not increase are errors and queue nothing |
| `ui.set` | `{brightness?, theme?, appearanceMode?, contrast?, motion?, scope?, panel?, status?, rulers?, guides?, frameEdges?, baselineGrid?, documentGrid?, textThreads?, linkBadge?, screenMode?, zoom?, page?, fit?, controlBar?, controlBarDock?, closePanel?, dockExpanded?}` | UI state. Every key given applies; the reply carries the error of each one that fails, in order |
| `ui.dialog.open` | `{id, fields?}` | Open a dialog by id (e.g. `paragraphStyleOptions` or `characterStyleOptions` with `{name, section}`, or `{new: true}` for a new style; `cellOptions` with `{tab: "rowsColumns"}` opens Cell Options on the target cells at that tab, with Diagonal Lines values under `diagonal`, and `diagonalLines` opens it at Diagonal Lines with those values at the top level; in `ui.dialog.set` on Cell Options, inset fields are `insetTop`…`insetRight` and `graphicInsetTop`…`graphicInsetRight`, and Diagonal Lines fields are `lines`, `inFront` and `diagonal.<key>`; `graphicImport`, below) |
| `ui.dialog.set` / `ui.dialog.confirm` / `ui.dialog.cancel` | `{field, value}` | Fill and confirm the open dialog |
| `ui.resize`, `ui.focus` | | Window control |
| `ui.screenshot` | `{path?, inline?}` | PNG of the whole window, written to `path`; with `inline: true` and no `path`, in the reply as `pngBase64` |
| `agent.folders` | — | The folders this channel's requests may open and save files in: `read_folder`, `write_folder` (on `--control`: `unrestricted: true`) |
| `ui.render` | `{path?, page?, scale?, bleed?}` | Render a document page headlessly (PNG; base64 if no path); without a canvas, document mode defaults to page 0; parent editing mode requires an explicit 0-based `page`. It doesn't wait for the layers chosen for a placed PSD to be drawn: `warnings`, when there are any, name each PSD that doesn't show them, with the reason ([placed-psd-layers.md](placed-psd-layers.md)) |
| `app.open` / `app.save` / `app.export` | | Files |
| `app.quit` | | Quit without asking about unsaved changes (the `app.quit` command, like ⌘Q, asks) |

`graphicImport` is the import options dialog of a graphic (`pdfImport` opens it too). `{path, page?, pageChoice?, range?, crop?, transparent?, target?, append?, frame?}` places the file at `path`, as `import.inspect` describes it under `info`:

- `page`: the page in the preview, as text, from 1. `pageChoice`: `previewed` (that page), `all` or `range`, the pages `range` lists (`"3, 1-2"`).
- `crop`: a `pdfCrop` name. `transparent`: false puts the page of a PDF or .ai file on white.
- `clip`: true applies the path a PSD, TIFF or JPEG marks as its clipping path (the default when it marks one). `alpha`: `none`, `transparency` or the index of an alpha channel to clip to, used without `clip`.
- `pngTransparency` (default true), `pngBackground` (`none`, `white` or `file`), `pngGammaOn` and `pngGamma` (0.01 to 3.0): how a PNG is read. The gamma defaults to the file's.
- `layers`: `[{name | key, visible}]`, the layers of a PDF, .ai file or PSD to show and hide; the ones left out show as in the file. A name is for every layer called so, a `key` for one layer of a PSD. Read back, each row has both, its `depth` and `original`, what the file shows. The Layer Comp list follows from these rows: a comp is chosen by hiding what `info.comps` says it hides. `updateLayers`: `keep` or `file`, what Update Link does with the choice.
- `tab`: `general`, `image` or `layers`, the tab shown.
- `relink`: `{asset}` or `{item}`, with `findOthers?`, as `links.relink` takes them. OK then relinks that graphic to the file at `path` instead of placing it. The fields not given are the graphic's own, for a file of the same type. Of `layers`, only the rows that differ from what the dialog opened with are applied; each placement keeps its choice of the others.
- `target`: the document's uid. `append`: queue after what the place cursor holds. `frame`: the frame to place into.

`ui.dialog.confirm` with pages the file doesn't have, or a gamma out of range, returns the reason and keeps the dialog open. So does a file that changed since the dialog opened: the fields then describe the file as it is, and a second confirm goes on. `{replace: true, ids, page, crop, pages}` shows another page in placed PDFs (Object > Placed PDF Page). With **Show Import Options** on, each placed file opens this dialog in turn: `ui.dialog.confirm` places it and `ui.dialog.cancel` skips it, and either goes on to the next file. `ui.dialog.open` ends the files that wait.

`clippingPath` is Object › Clipping Path. `app.clippingPath` opens it over the selected graphics, with `ids`, `target` and `graphics` naming them:

- `type`: `none`, `savedPath`, `alpha` or `edges`; `edited` while the path was edited by hand, and empty while the graphics differ. `path` and `alpha`: which one, as the first entry of a row of `_paths` or `_alphas`.
- `threshold`, `tolerance`, `inset` (a length as text), `invert`, `includeInsideEdges`, `restrictToFrame`, `useHighResolution`: the options of `object.clippingPath`. `null`, or an empty `inset`, leaves each graphic its own.
- `preview`: whether the page shows the path meanwhile.
- `replaceEdits`: true agrees to replace a path edited by hand. Without it the first `ui.dialog.confirm` returns the question and a second one replaces it.

`layerOptions` is Object Layer Options. `app.layerOptions` opens it over the selected graphics, with `ids`, `target` and `graphics` naming them, `layers` as `[{name, key, depth, visible, original, shown}]`, and `comps`, `problem`, `warnings`, `approximate` and `approximated` as `object.graphicLayers` answers them: OK sends the rows whose `visible` differs from `shown`, or a reset to the files' layers with `useDefaults: true`. Opened without `ids`, over `{layers: [{name | key, visible}], useDefaults?}`, its OK gives the selection the whole list.

A window started with `--control`, or one that lets agents in, keeps its dialogs inside the main window, so `ui.click`,
`ui.key` and `ui.screenshot` reach them. Otherwise dialogs open in OS windows of their own on the desktop.

For `story.setDirection`, `story.get`, `type.fillWithPlaceholder` and `file.exportText`, a `story` or `frame`
target must be an unsigned integer ID the document has: one it doesn't have is an error naming which, never a
quiet fall back to the selection. Both are checked when both are given, and `story` wins. A frame that holds no
text is refused, except by Fill with Placeholder Text, which converts it; a null or absent target uses the
selection.

Data merge runs through `engine.execute` like any command: `data.source.select`, `data.fields`, `data.placeholder.add` /
`.remove`, `data.options`, `data.preview` / `data.preview.stop`, `data.merge`. `data.merge` creates and activates a new
merged document; the template stays as it was ([agents.md](agents.md#data-merge)).

Story markers are read with `story.marks {story?, table?, row?, col?, from?, to?}`, which changes nothing and adds no
undo step. It lists the point markers of a story, or of one of its table cells when `table`, `row` and `col` are all
given: footnotes, endnotes, editorial notes, text anchors, cross-references, index markers and anchored objects, each
as `{kind, pos, index, id?, target?, caption?}` (`pos` a byte offset in that text, `index` its place in that kind's list, `id`
for kinds with ids, `target` the anchor a cross-reference points to, `caption` the item id of an anchored object's caption). `spans: [{start, end, conditions, change}]` are
the stretches of text with conditions or a tracked change. `from` and `to` limit both lists to the characters that
start inside them; `story` defaults to the story of the text selection.

Document structure runs through `engine.execute` too: `xml.tags`, `xml.tag`, `xml.addUntagged`, `xml.newElement`,
`xml.moveElement`, `xml.deleteElement`, `xml.setAttribute`, and `xml.structure` to read the tree back
([agents.md](agents.md#structure-and-tags)).

Linked files work the same way: `links.list`, `links.summary` (what is missing, modified or still being checked),
`links.relink` (`asset`, `item` or `story`; `findOthers`), `links.relinkFolder`, `links.findMissing`, `links.update`,
`links.unlink`, `links.embed`, `links.unembed` and `links.goTo`, and to read about one link `links.info`,
`links.pathText` and `links.metadata` ([linked-artwork.md](linked-artwork.md)). The row of an EPS says how it is drawn:
`epsMode`, `epsWarnings`, `substitutedFonts`, `epsReason` and, while the window still converts it, `epsPending`. The window's
prompts over them are UI commands: `links.findMissingDialog` opens Find Missing Links (desktop, when a graphic is
missing), `links.relinkExtensionDialog {asset?}` opens Relink File Extension (desktop), and
`links.searchChosenFolder {on?}` sets Search for Missing Links in the Chosen Folder (toggles without `on`) and returns
`{on}`. The warnings on open and before output are dialogs (`linkWarning`, `linkCheckOutput`); `ui.dialog.cancel`
closes them. When an update chosen in `linkCheckOutput` gives warnings, `ui.dialog.confirm` returns them as its error:
the links are updated and the output dialog is open again. Confirm that one to output.

### Links panel

These UI commands act on the window's Links panel ([linked-artwork.md](linked-artwork.md#links-panel)). None is an undo
step.

| Command | Params | What it does |
|---|---|---|
| `links.copyInfo` | `{form: full\|platform\|folder}` | Copies the paths of the selected rows to the clipboard, one per line in the list's order, as `links.pathText` writes them |
| `links.fileInfo` | `{asset?: id}` | Opens File Information, read-only, for that graphic, or without `asset` for the row last selected |
| `links.showInfo` | `{on?: bool}` | Shows or hides Link Info under the list (toggles without `on`) |
| `links.panelOptions` | `{rowSize?: small\|regular\|large, thumbName?: bool, thumbInfo?: bool, columns?: [ids]}` | Without parameters, opens Links Panel Options. With any, sets them without the dialog and returns `{rowSize, thumbName, thumbInfo, columns}`. `columns` lists the columns to show, in order: `name` (required), `status`, `page`, `layer`, `type`, `colorSpace`, `actualPpi`, `effectivePpi`, `size`, `modified`; the others are hidden. A wrong value or an unknown key is an error that names the key, and nothing changes. Needs no document |

`ui.inspect` reports the panel as `linksPanel`, also while it is hidden:

```json
{"rows": [{"key": {"asset": 12}, "name": "photo.png", "status": "modified", "depth": 0, "open": true},
          {"key": {"item": 31}, "name": "Portrait", "status": null, "depth": 1},
          {"key": {"item": 34}, "name": "photo.png", "status": null, "depth": 1}],
 "selected": [{"item": 31}],
 "columns": ["name", "status", "page"],
 "sort": {"column": "status", "descending": false},
 "rowSize": "regular", "infoShown": true}
```

`rows` are the rows of the list from top to bottom; a closed group's placements are left out. `key` is the selector for
`links.*` commands and `selected` holds the same keys as `listSelections.links`. `status` is that of `links.list`, null
for a placement in a group, whose group has it. Only groups have `open`. `sort` is null in the document's order. The
report asks no disk or network share: a status is the one last found, `checking` until there is one. Without a document,
`rows` and `selected` are empty.

A key of linked content also has `contentLink: true` and is the selector of the `content.*` commands: `{"story": 40,
"contentLink": true}`. The group of a placed page has `placedPage: true` beside its `item`, and a link listed inside it
has `inPage`, that item, beside its `asset` or `story`.

### Content Conveyor

`app.contentConveyor` brings the panel into view, `app.collectSelection` collects what is selected, and `app.loadConveyor`,
`app.linkOptions {ids?}` and `app.customStyleMapping {source?}` open dialogs (`app.linkOptions` without a document: the
options new links start with). The `conveyor.*`, `content.*` and
`style.mapping.*` commands do all of it without the window, and never ask before an update replaces local edits.

`ui.inspect` reports the conveyor as `conveyor`, also while the panel is hidden: what `conveyor.state` returns, and `tool`,
which is `contentCollector`, `contentPlacer` or null:

```json
{"entries": [{"id": 3, "name": "Rectangle", "set": false, "link": false, "objects": 1}], "current": 0,
 "options": {"createLink": false, "mapStyles": true, "collectThreaded": false, "place": "remove"}, "tool": "contentPlacer"}
```

Headless window screenshots (locked screen, hidden window): `cargo run -p designcraft-ui-egui --example ui_shot -- script.jsonl`, where each line is one of the requests above, `{"shot": "/abs/out.png"}` or `{"steps": n}` (renders the whole UI offscreen with wgpu).

The MCP server (`designcraft-cli mcp`) wraps the same methods for Claude and other agents.

### Library panel

`ui.inspect` reports the Library panel as `libraryPanel`, also while it is hidden:

```json
{"libraries": [{"library": 1, "name": "brand", "view": "thumbnail", "sort": "name", "subset": {"shown": 3, "total": 12}, "selected": ["9f2c41d07be35a86"]}], "front": 1}
```

- `library` is the number the `library.*` commands take, `front` that of the tab in front (null without a library).
- `view` is `thumbnail`, `large` or `list`, `sort` an order of `library.list`. `library.setView` and `library.setSort` set them; they are kept for each library file.
- `subset` is null while every item shows. `library.showSubset {filter}` shows a subset, with `filter: null` everything.
- `selected` has the ids of the selected items in the order they were picked.
- `library.show {library}` brings a library to the front and shows the panel. `library.showInfo`, `library.confirmDelete` and `library.showSubset` without a filter open the dialogs. The items themselves are changed by the engine's commands ([object-libraries.md](object-libraries.md)).

### Click and drag limits

`ui.click` and `ui.drag` validate the whole gesture before queuing any input. They permit at
most 10,003 pending synthetic events, including control input already waiting for native frames. A
click uses `1 + 2 * count` events; a drag uses `1 + steps + 2 * count`. The count includes the
initial click or drag; further clicks occur at its endpoint. An empty queue therefore accepts
a single drag with up to 10,000 steps. Modifier changes count as events too: with `mods` or `modsAt`, one event sets the modifiers before the press (even when none are held), one more is added for each step where they change, and one releases them after the gesture if any are still held. `count` is a JSON integer from 1 through 255 and `steps` a
positive JSON integer when supplied; invalid or over-budget requests return `ok: false` and leave pending
input unchanged. Oversized gestures are rejected rather than truncated. Wait for queued input
to finish before retrying a request that would exceed the pending-event limit.

## Interface theme

DesignCraft's interface colours come from the Craft suite's shared themes, so a theme picked here shows in every
Craft app that follows the suite. These UI commands run through `engine.execute`; the Appearance menu (in Window
on Windows and Linux, in the DesignCraft menu on macOS) and `ui.set` call them too. Each takes effect at once and is saved, as an OK in Preferences is; none
has a draft or a Cancel.

| Command | Params | What it does |
|---|---|---|
| `window.theme` | `{theme, slot?: light\|dark\|both, mode?: light\|dark\|system, scope?: suite\|app}` | Picks theme `theme` (an id from `window.appearance`'s `themes`). Without `slot`, a theme with both variants goes in both slots and a single-variant theme in its own, and the mode (in the same scope) switches to that variant when the other one shows, so the pick shows. `mode` sets the mode in the same pick: an Appearance menu row is `{theme, slot: "dark", mode: "dark"}` (or light). A slot the theme has no variant for, an unknown id or a library theme that can't be loaded is an error that names it, and nothing changes |
| `window.appearanceMode` | `{mode: light\|dark\|system\|next, scope?}` | The mode. `next` is the other of light and dark from the mode shown (Appearance › Next Mode) |
| `window.contrast` | `{contrast: standard\|high\|system\|toggle, scope?}` | The contrast (scope as below). `toggle` sets high, or standard while high is chosen |
| `window.motion` | `{motion: full\|reduced\|system, scope?}` | Motion (scope as below) |
| `window.appearance` | — | `{suite, app, applies, shown, notices, conflict, themes}`: the suite's choice with defaults filled in (`themeLight`, `themeDark`, `mode`, `contrast`, `motion`); DesignCraft's own choice (`themeLight`, `themeDark`, `mode`, `contrast`, `motion`, each null when not set) or null; `applies` (`app` while DesignCraft has its own choice); what shows (`theme`, `name`, `mode`, `contrast`, `motion`); `notices` (`unknownTheme`, `onlyVariant`, `systemSilent`: why the theme or mode shown differs from the choice); `conflict` (another Craft app's choice blocked the last change); `favorites` (the suite's favourite theme ids, shared by every Craft app); `themes` (`id`, `name`, `variants`, `source: builtin\|library`) |
| `window.appearanceApplyMine` | — | Sends the change another app's choice blocked again, as Preferences' Apply Mine does; an error when nothing was blocked |
| `window.brightness` | `{brightness: dark\|mediumDark\|mediumLight\|light\|highContrast, scope?}` | The earlier interface levels: each picks its theme, mode and contrast. An unknown level is an error |

`scope: "suite"` changes every Craft app that follows the suite, and clears the fields it sets from every app's own
choice. `scope: "app"` changes DesignCraft alone: its own choice is its entry in the suite's selection, its fields lie
over the suite's, and a field it doesn't set follows the suite. Without `scope`, `window.theme`,
`window.appearanceMode` and `window.brightness` change DesignCraft's own choice while it has one (`window.appearance`
reports `applies: "app"`), so a pick always shows; else the suite's. `window.contrast` and `window.motion` change
DesignCraft's own field while it sets one, else the suite's. `ui.set` follows the same rule. The Appearance menu's rows always change DesignCraft's own choice
(`scope: "app"`); Preferences' Appearance group chooses with its Apply to row.
`window.theme {theme: null, scope: "app"}` clears DesignCraft's own choice, so it follows the suite in every field.

## Control panel

`ui.inspect` reports the controls the Control panel shows as `controlBar.mode`: `page` with the Page tool, `table`
while cells are selected (or the table controls were chosen inside the table), `text` for text and the insertion
point, `object` otherwise. `window.controlBarMode {mode}` picks among them:

| `mode` | Result |
|---|---|
| `character`, `paragraph` | The text controls with A or ¶ (`"character"` or `"paragraph"`). Inside a table the text controls stay chosen while the selection stays in that table |
| `table` | The Table Formatting Controls while the insertion point or a cell selection is in a table: `{mode: "table"}`, held while the selection stays in that table. Outside a table it is an error and nothing changes |
| none | Toggles A and ¶ |

## Shared panel docking

Panel arrangements support tab grouping and reordering, horizontal and vertical splits,
and movable, resizable floating windows. A floating window holds tab groups split side by side
or one above another, like the dock area. Drag a panel tab, or use its context menu. On the
desktop each floating window is a window of its own; on the web floating windows stay within
the application viewport.

The window is one panel layout: the protected `canvas` panel (the document area) beside a
dock at the logical end edge, the right in left-to-right languages and the left in
right-to-left ones. Each built-in workspace has a default layout: an open outer column with the
Properties · Pages · Links group (Links where the workspace's panel list names it) above a shorter
Layers group. Every built-in workspace but Essentials also has an iconic column of named groups
holding the rest of its panels. Every iconic column is wide enough to show each panel's name in
the interface language. A panel on neither opens from the Window menu as a group of its own at
the bottom of the iconic column, or beside the open column's panels when there is none.
The `canvas` panel never moves, floats, closes or takes tabs; a panel or tab group dropped
over it floats there. Workspace saves retain its groups, active tabs, split sizes, floating
geometry, and the positions of hidden panels. Panel and bar changes are saved to the workspace
they are made in: choosing it again, even after a restart, brings them back. Resetting a workspace
forgets them and restores its default layout (a custom workspace: what it captured). Preferences
saved by an earlier version of the built-in workspaces (no `workspacesVersion`, or a lower one) open
the window's built-in workspace as Reset shows it and forget the arrangements of the other
built-in workspaces; custom workspaces keep theirs. The Control bar's dock (top or bottom), the task bar's settings and the toolbox's columns are the same in every built-in workspace: switching workspaces or Reset keeps them as they are, and only a custom workspace brings back the values it captured. Preferences saved before the canvas joined the layout load with nothing lost:
the classic dock becomes the workspace's default layout, and a customized dock-only layout
becomes the dock's expanded columns (iconic if the dock was collapsed), with the remaining
panels (or the workspace's named groups) in the iconic column and its floating windows and
hidden-panel positions kept. A `ui.json` the app cannot read in full is copied to
`ui.unreadable.json` before it is saved again.

The `window.panel.*`, `window.workspace.*` and `ui.dock` commands are craft-ui's shared
docking commands (`DockCommand`), with the same ids and params in every craft app. `panel`,
`anchor`, `target` and `before` take a panel ID or its English name in any case; `onto` is
read as `anchor`.

- `window.panel.move {panel, anchor, zone?, before?, group?, placement?}` moves a panel into
  the target group. `zone` is `tab` (default), `center`, `left`, `right`, `top`, `bottom`,
  `above` or `below`; `before` reorders tabs by panel ID (`null` appends). Beside a panel in a
  dock column, `top` and `bottom` add a group above or below its group and `left` and `right`
  add a column on that side; in a floating window, `top` and `bottom` add a group and `left`
  and `right` are errors (craft-ui's `Placement::for_zone`). `group: true` moves the panel's
  whole tab group; `placement` is a serialized craft-ui `Placement` and takes precedence over
  `zone` and `before`.
- `window.panel.float {panel, x?, y?, width?, height?, group?, column?}` (and
  `window.floatPanel`) detaches a panel, its tab group (`group`) or its dock column
  (`column`). Without a position it floats 24 points inside the dock area's top-left corner,
  clear of the menu bar; a panel floats at its own size and a tab group or column at the size
  a drag would float it at. Given values replace these. A panel already alone in a floating
  window moves or resizes, and a tab group that is already a whole floating window keeps its
  rect unless the params change it.
- `window.panel.dock {panel, anchor?, zone?, before?, group?, column?, side?}` (and
  `window.dockPanel`) docks beside `anchor`, or in a new column of the dock at `side`
  (`Start` or `End`; a new dock when there is none). A panel that already leads that dock's
  last column stays where it is. `zone` places the panel beside `anchor`, so a `zone` without
  `anchor` or `side` is an error. Without `anchor` and `side`, a panel that floated from
  the dock goes back to that place, and another floating panel joins the first dock group. For
  the float-only Tabs panel (`tabs`), which has its own window outside the layout, float opens
  that window and dock closes it.
- `window.panel.activate {panel}` (and `window.panel {panel}`) reveals and selects a panel,
  restoring its saved position when possible; a panel in an iconic column opens as a flyout
  beside its icon. `window.panel.close {panel}` hides it.
- `window.panel.closeGroup {panel}` hides the panel and the panels tabbed with it, and
  `window.panel.closeOthers {panel}` hides the panels tabbed with it; the result lists them in
  `closed`.
- `window.panel.minimize {panel, minimized?}` minimizes the panel's group to its tab strip and
  `window.panel.iconic {panel, iconic?}` collapses its dock column to icons; without the flag
  they toggle.
- `window.workspace.new {name}`, `window.workspace.delete {name}` and `window.workspace.reset`
  (also `ui.dock.reset`) are `window.newWorkspace`, `window.deleteWorkspace` and
  `window.resetWorkspace`. `window.workspace {name}` switches workspaces as before.
- `ui.dock {action}` or `ui.dock {operation, …}` is the shape LightCraft, PDFCraft, CADCraft
  and SoundCraft use: `open`, `close`, `activate`, `float {rect}`, `moveFloating {rect}`,
  `move {target, zone?, before?}`, `setStackOpen {open}`, `resizeStack {height}` and
  `resizeSplit {path, size}`, with `rect` as `[x, y, width, height]`.
- `window.panel.window` (a panel into or out of its own window) and `window.workspace.lock` are
  not available in DesignCraft and return an error.
- `window.collapseToIcons` collapses every dock column to icons.

Panel IDs are stable across themes. Invalid IDs, non-finite or invalid geometry, and
invalid destinations return an error without changing the arrangement.

`window.panel.layout {action}` also accepts the shared, externally tagged action schema.
For example, `{"action":{"MoveFloating":{"panel":"properties","rect":[44,66,360,450]}}}`
updates a floating window's position and size; `{"action":{"ResizeSplit":{"path":[],"size":{"Ratio":0.35}}}}`
resizes the root divider (`false`/`true` path entries select first/second children), and
`{"action":{"ResizeWindowSplit":{"panel":"swatches","path":[],"size":{"Ratio":0.6}}}}` resizes
a divider in the floating window that holds `panel`, by its path from the window's root.
Floating windows saved as a stack of groups (`{"groups": […], "rect": […]}`) load as groups
one above another, sized by their saved heights.
`Move` with `placement: {"Tab":{"before":"swatches"}}` reorders tabs, and
`SetStackOpen {panel,open}` / `ResizeStack {panel,height}` control accordion entries.
The UI dispatches these same commands. Unknown panel IDs, invalid geometry, and stale
split paths return an error without changing the workspace.

`app.tablePanel` (including Shift+F9) toggles the Table panel. `ui.set` with `closePanel`
closes the last explicitly opened panel; `dockExpanded:false` collapses every dock column
to icons and `dockExpanded:true` expands the outer column. Activating a floating panel also
raises its group. These operations change only UI layout.

Clicking an icon in an iconic column opens its group as a flyout beside the column, on the
canvas side; clicking the icon again, or another icon, closes it. With Auto-Collapse Iconic
Panels on (off by default; a column bar's menu toggles it), Escape or a click outside the flyout
closes it too.

`ui.docking` returns the panel layout in use; `ui.inspect` includes the same object as
`docking`:

```json
{"layout": {"root": {"Split": {"axis": "Horizontal", "size": {"FixedSecond": 297.0},
   "first": {"Tabs": {"panels": ["canvas"], "active": 0}},
   "second": {"Dock": {"side": "End", "columns": [
     {"groups": [{"panels": ["properties", "pages", "layers"], "active": 0}], "width": 260.0,
      "iconic": false, "iconic_width": 37.0},
     {"groups": [{"panels": ["stroke"], "active": 0}, …], "width": 260.0, "iconic": true,
      "iconic_width": 37.0}]}}}},
  "floating": []},
 "customized": false, "focused": "canvas", "flyout": null, "autoCollapse": false,
 "rightToLeft": false, "hidden": [],
 "hitRects": [{"hit": {"Tab": "properties"}, "rect": [983.0, 0.0, 74.0, 27.0]},
              {"hit": {"DragBar": "properties"}, "rect": [1190.0, 0.0, 56.0, 27.0]},
              {"hit": {"Icon": "stroke"}, "rect": [1243.0, 14.0, 37.0, 30.0]}, …]}
```

`layout` is craft-ui's serialized `Layout`; `customized` is false while the workspace's
default layout is in use; `focused` is the panel (or `canvas`) last clicked or selected, or
null; `flyout` is the panel whose iconic-column flyout is open (as drawn in the last frame,
or as a command that opens one sets it); `autoCollapse` is the
Auto-Collapse Iconic Panels setting; `hidden` lists closed panels that remember their place.
`hitRects` lists where each docking gesture starts in the last frame, from craft-ui's
`DockArea::hit_rects`: `hit` is a serialized craft-ui `Hit` (`Tab`, `DragBar`, `Border`,
`Overflow`, `ColumnBar`, `Collapse`, `StackToggle`, `Title`, `Close`, `Icon`, `IconGrip`,
`Resize` with its edge, or `Divider`), naming groups, columns and windows by their first panel;
`rect` is `[x, y, width, height]` in points. Drag from a rect's centre with `ui.drag`, or click
it with `ui.click`, to script a gesture.
