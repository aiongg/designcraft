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
| `document.inspect` | — | Pages, spreads, items, stories (overset), styles, swatches, selection |
| `doc.setCompositionRevision` (through `engine.execute`) | `{revision: 1\|2, allowDowngrade?}` | Which composition rules lay out the document's text: 1 is what the current release draws, and what a file that stores no revision has; 2 is what new documents and opened IDML files have. One undo step; the same revision changes nothing. Going back to 1 needs `allowDowngrade: true`; a document stored above 2 refuses 2. Returns `{revision, previous}`. `layout.documentSetup` with `{}` reports it as `compositionRevision`, and takes `compositionRevision: 2` with the rest of the setup in one undo step |
| `document.hit` (through `engine.execute`) | `{at: [x, y], spread?, tolerance?, printing?}` | The object and slot a colour dropped at a spread point lands on: `{target, id, slot: "fill"\|"stroke", anchored}`, `{target: null}` over no object, or `{target: null, refused: "locked", id}`. An object anchored in text comes before the frame around it; its `target` is `{story, index, id}`, with `table, row, col` in a table cell or `note` in a footnote |
| `object.applyPaint` (through `engine.execute`) | `{to, slot, paint: {swatch?, from?\|color?\|gradient?, angle?, tint?}}` | What that drop does: `to` is an object id or the `target` of `document.hit`. A `swatch` of another open document is named with `from` (its index or `[uid, epoch]`) and is brought in with the paint, as a gradient stop's is in `object.gradient`, `swatch.create` and `swatch.options`. One undo step (none when nothing changes); the selection stays; a locked object is refused. `object.fill`, `object.stroke` and `object.color` name one anchored object as `anchored`, and colour the image inside a frame with `content: true` (greyscale and bitmap images, fill only); give `ids` or `anchored`, not both. When images beside other objects take nothing, the result's `refusal` says why |
| `object.levels` (through `engine.execute`) | `{ids?, content?}` | Transparency per level of the named or selected objects (with the Type tool and no `ids`: the frames showing the text): `{count, available, levels}`. `available` lists the levels every target has, in Effects panel order (`object`, `stroke`, `fill`, `text`; `graphic` alone for a Direct Selection of a placed graphic). `levels` has one entry per level any target has: `{level, opacity, blend, effects, mixed: {opacity, blend, effects}}`, where `effects` names the effects turned on (`dropShadow`, `innerGlow`, …) and a value the targets differ in is `null` with its `mixed` flag true. `content` stands for the Direct Selection of the graphic (default: the selection's). `object.opacity`, `object.effects`, the single-effect commands and `object.clearEffects` take `level` to edit one |
| `ui.inspect` | — | Tool, UI state, view (zoom/origin), canvas rect, panel layout (`docking`), perf, Separations Preview (`separations`, null while it shows no plates: the panel's `view`, plate, hidden and shown plates, `inkLimit`, `richBlack`, `traps`, `singlePlatesInBlack`, each separated spread's plates), interface theme (`appearance`: the `window.appearance` report), list panel selections (`listSelections`: `paragraphStyles`, `characterStyles`, `objectStyles`, `trapPresets`, `swatches` as names and `layers` as layer ids, each the active document's selected rows in the order they were picked; empty arrays when none), the Swatches panel's view (`swatchesView`: `size` `name`, `smallName`, `smallSwatch` or `largeSwatch` and `filter` `all`, `color`, `gradient` or `groups`; `swatches.view` changes them) and the rows it lists under that filter for the active document, whether or not the panel is open (`swatchRows`: `key` the swatch's or colour group's name, `group` the group a swatch stands in, `kind` `none`, `registration`, `paper`, `black`, `process`, `spot`, `tint`, `linearGradient`, `radialGradient` or `group`, `mode` `cmyk`, `lab`, `rgb`, `gray` or null, `selected`; a group's row also has `open` and `memberCount`, and a folded group lists its own row only), the Control panel's mode (`controlBar.mode`: `page`, `text`, `table` or `object`) |
| `ui.docking` | — | The panel layout in use, the focused panel and the docking hit rects (see Shared panel docking) |
| `ui.menu.list` / `ui.tool.list` | — | Menu tree / Tools panel groups |
| `ui.tool.select` | `{tool}` | Select a tool (`selection`, `type`, `rectangleFrame`, …) |
| `ui.pointer` | `{events:[{kind: down\|drag\|up\|move\|doubleclick, x, y, space?: "screen"\|"canvas", clicks?, mods?}], mods?}` | Drive the active tool through the same code path as the mouse; `clicks` on a `down` is the press count (3 = triple click); `mods` is `{shift?, alt?, cmd?, ctrl?, space?}`, and an event's own `mods` replace the request's for that event, so one request can change modifiers between events; an unknown key or non-boolean value is an error and runs no event; returns the selection, the tool and its cursor at the last event (e.g. `LoadedText`, `ThreadLink`, `Unthread`) |
| `ui.key` / `ui.text` | `{key, shift?, alt?, cmd?}` / `{text}` | Synthetic keyboard input (typing into a text frame) |
| `ui.ime` | `{preedit?, active?: [start, end], commit?}` | Input method events as the system IME sends them: marked text (shown in place, `active` is the clause being converted, in characters) and the committed text (typed as one `text.insert`) |
| `ui.paste` | `{text}` or `{image}` | What Ctrl/Cmd+V delivers from the system clipboard: text into the text being edited, SVG markup (vector art copied in Illustrator, VectorCraft or Figma) as editable paths in the middle of the view, or an image (`image`: an image file as base64) as an embedded image in the selected empty frame or in the middle of the view (`edit.pasteImage`) |
| `ui.clipboard.set` / `ui.clipboard.get` | `{text}` / — | The clipboard control requests use in place of the system clipboard, which they never read or write. `set` is another application's copy: Edit › Paste and the other Paste commands run afterwards by control read it, until a Copy or Cut under control replaces it. `get` returns `{text}`, the text of that last Copy or Cut or of `set`; `null` when it holds none. Until the first `set`, Paste under control takes the session's own copy as before |
| `ui.move` / `ui.click` / `ui.drag` | screen points, `button?: left\|right\|middle`, `count?: 1–255` (click/drag, default 1), `steps?: positive integer` (drag, default 8), `mods?: {shift?, alt?, cmd?, ctrl?}` (click/drag), `modsAt?: [{step, mods}]` (drag) | Real egui pointer input — reaches every widget, menu and panel. `mods` are held from the press; `modsAt` changes them from drag step `step` on (0 is the press, `steps` the last move before the release; steps must increase). Each change reaches egui as a modifier change ahead of that step's pointer event, and the modifiers are released after the gesture. An unknown key, a step past `steps` or steps that do not increase are errors and queue nothing |
| `ui.set` | `{brightness?, theme?, appearanceMode?, contrast?, motion?, scope?, panel?, status?, rulers?, guides?, frameEdges?, baselineGrid?, documentGrid?, textThreads?, linkBadge?, screenMode?, zoom?, page?, fit?, controlBar?, controlBarDock?, closePanel?, dockExpanded?}` | UI state. Every key given applies; the reply carries the error of each one that fails, in order |
| `ui.dialog.open` | `{id, fields?}` | Open a dialog by id (e.g. `paragraphStyleOptions` or `characterStyleOptions` with `{name, section}`, or `{new: true}` for a new style; `cellOptions` with `{tab: "rowsColumns"}` opens Cell Options on the target cells at that tab, with Diagonal Lines values under `diagonal`, and `diagonalLines` opens it at Diagonal Lines with those values at the top level; in `ui.dialog.set` on Cell Options, inset fields are `insetTop`…`insetRight` and `graphicInsetTop`…`graphicInsetRight`, and Diagonal Lines fields are `lines`, `inFront` and `diagonal.<key>`) |
| `ui.dialog.set` / `ui.dialog.confirm` / `ui.dialog.cancel` | `{field, value}` | Fill and confirm the open dialog |
| `ui.resize`, `ui.focus` | | Window control |
| `ui.screenshot` | `{path?, inline?}` | PNG of the whole window, written to `path`; with `inline: true` and no `path`, in the reply as `pngBase64` |
| `agent.folders` | — | The folders this channel's requests may open and save files in: `read_folder`, `write_folder` (on `--control`: `unrestricted: true`) |
| `ui.render` | `{path?, page?, scale?, bleed?}` | Render a document page headlessly (PNG; base64 if no path); without a canvas, document mode defaults to page 0; parent editing mode requires an explicit 0-based `page` |
| `app.open` / `app.save` / `app.export` | | Files |
| `app.quit` | `force?` | Quit without asking about unsaved changes (the `app.quit` command, like ⌘Q, asks). While background exports run it answers `{"ok": false, "exportsRunning": true}`; `force: true` cancels them |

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
`links.unlink`, `links.embed`, `links.unembed` and `links.goTo` ([linked-artwork.md](linked-artwork.md)). The window's
prompts over them are UI commands: `links.findMissingDialog` opens Find Missing Links (desktop, when a graphic is
missing), `links.relinkExtensionDialog {asset?}` opens Relink File Extension (desktop), and
`links.searchChosenFolder {on?}` sets Search for Missing Links in the Chosen Folder (toggles without `on`) and returns
`{on}`. The warnings on open and before output are dialogs (`linkWarning`, `linkCheckOutput`); `ui.dialog.cancel`
closes them.

Booklets: `file.printBooklet` writes or prints imposed pages: `type` (`saddleStitch`, `perfectBound`,
`twoUpConsecutive`, `threeUpConsecutive`, `fourUpConsecutive`), `pages` (several impositions separated by `;`),
`pageNumbering`, `signatureSize`, `spaceBetween`, `bleedBetween`, `creep`, `binding`, `printBlankPages`,
`printBlankSpreads`, `autoMargins`, `margins`, `paper`, `orientation`, `scaleToFit`, `marks`, `bleed`, `output`,
`sequence`, `reverseOrder`, and the job options of `file.print` with `print: true`. `file.bookletPlan` takes the same
parameters except `path` and writes nothing: it returns the printer spreads (`cells` are page numbers, `rects` where
they lie on the sheet and `visible` what is drawn of each: cut at the fold and at margins too small for it, in points),
each part's sheet, and `conflicts`; one of level `error` is why `file.printBooklet` would refuse, and
its result has the others as `warnings` and, for level `info`, as `notes`.

`app.printBooklet` without `path` and `print` opens the Print Booklet dialog (`ui.dialog.open {id: "printBooklet"}` does too).
Its fields for `ui.dialog.set`: `type`, `pages` (as typed), `spaceBetween`, `bleedBetween`, `creep`, `signatureSize`,
`autoMargins`, `marginTop`, `marginBottom`, `marginLeft`, `marginRight`, `printBlankSpreads`, `scaleToFit`, `paper` (a listed
size, `custom` with `paperWidth` and `paperHeight`, or empty for the printer spread's size), `orientation` (empty: the printer
spread's), `printer`, `copies`, `duplex`, `pane` (`preview` or `summary`) and `spread` (the printer spread shown, from 1). A
bare number in a measure is in the document's ruler unit. `settingsFrom` says where the print settings come from: `document`,
`preset` (named by `preset`) or `custom` (the object `staged`, with `file.print`'s keys). `ui.dialog.confirm` prints when a
printer is chosen and exports otherwise; `action` set to `print` or `export` first decides it. The dialog's Print Settings
(`printBookletSettings`) goes back to Print Booklet on confirm and on cancel.

Soft proof: `view.proofSetup {target?, intent?, simulatePaper?, simulateBlack?, preserveCmyk?, preserveRgb?}` sets the
condition the window proofs with. `target` is `workingCmyk` (the document's CMYK), `srgb`, `monitorRgb`, `legacyMacRgb`,
`protanopia`, `deuteranopia`, `tritanopia`, `cmyk:<profile>` or `rgb:<profile>` (`color.proofDevices` lists the names);
`intent` is `perceptual`, `relative`, `saturation` or `absolute`; `simulatePaper` also takes `"toggle"`. A target turns
the proof on and turns off the options its device doesn't have; members that aren't given stay. An unknown target,
intent or profile, an option the device doesn't have, and `simulateBlack` with `simulatePaper` are errors, and nothing
changes. The result is the whole condition with `on`, and `view.proofSetup {}` reads it. `view.proofColors {on?}` turns
the proof on or off (toggles without `on`). With colour management off, a target and turning the proof on are errors,
and a proof that is on goes off. `app.proofSetupDialog` opens the condition as a dialog (`proofCondition`).

Headless window screenshots (locked screen, hidden window): `cargo run -p designcraft-ui-egui --example ui_shot -- script.jsonl`, where each line is one of the requests above, `{"shot": "/abs/out.png"}` or `{"steps": n}` (renders the whole UI offscreen with wgpu).

The MCP server (`designcraft-cli mcp`) wraps the same methods for Claude and other agents.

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

## Eyedropper

The Eyedropper's clicks are engine commands (`engine.execute`), so it works without the window. What it holds belongs to
the session: it stays from command to command and when `file.activate` changes the document, and is never saved.

| Command | Does |
|---|---|
| `tool.eyedropperSettings {set?, reset?}` | Which attributes are copied; returns them all as `{<attribute>: bool}` |
| `eyedropper.pickUp {from?, …}` | Loads the attributes of an object, a text or a placed graphic, in any open document (`doc`), and applies them to the selection when it was empty (`apply` says otherwise) |
| `eyedropper.apply {to?, …}` | Gives them to objects, a paragraph, the text between two points, or the selection; `applied` counts what changed |
| `eyedropper.state` | `{loaded, source: {doc, kind}, object, text, colour}`: what it holds, by attribute name |
| `eyedropper.clear` | Empties it |

`shift` limits a call to the colour of `target` (`fill` or `stroke`), or for type to paragraph attributes, as the Shift
key does on the canvas. The options dialog, the cursors and the drag over text need the window; `to: {frame, point, end}`
formats what a drag would.

## Color themes

The Color Theme tool and panel run engine commands too. The theme belongs to the session, not to a document.

| Command | Effect |
| --- | --- |
| `colorTheme.sample {rect \| at \| ids, spread?, commit?}` | Makes a theme from what the page shows; `commit: false` only returns the colours |
| `colorTheme.fromRule {base \| at, rule?, commit?}` | Makes one from a base colour and a harmony rule |
| `colorTheme.variation {name}`, `colorTheme.select {index}`, `colorTheme.clear` | Varies it, chooses its active colour, forgets it |
| `colorTheme.state {all?}` | The theme; with `all` its variations and rule themes |
| `colorTheme.apply {ids?, target?, index?, convert?}` | Gives a colour to objects or text; one undo step |
| `colorTheme.addToSwatches {index?, name?, convert?}` | Adds the theme as a colour group, or one colour; one undo step |
| `colorTheme.options {convert?, rule?}` | How colours are converted, and the rule for a base colour picked without one |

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

`app.newColorSwatchDialog {kind?, type?, base?, name?}` opens New Color Swatch (`type` `process` or `spot`), or
with `kind` `tint` New Tint Swatch (`base`: the colour swatch it is a tint of), with `kind` `gradient` New
Gradient Swatch, or with `kind` `mixed` New Mixed Ink Swatch. Its Add and OK run one `swatch.create` each. That command makes a tint swatch from `{base, tint}` (0 to 1) and a swatch named by its
values with `nameWithValue`. `swatch.new` and `swatch.addToSwatches` make a tint swatch of a colour that the
selection has at a tint below 1, and apply it, so the page looks the same.

`app.importSwatchesDialog {path?}` opens Import Swatches on a swatch exchange (`.ase`) file, another document or a PDF
file, and without a `path` asks for the file. With a `path` and no document open it is for the default swatches. When the
file can't be read, the dialog says why and the result is `{error}`.
`ui.dialog.open {id: "importSwatches", fields: {path, checked?}}` opens it too. `ui.dialog.set {field: "checked", value: [names]}`
checks the swatches with those names in the file and no others; the dialog takes the field in its next pass or at its
Add, whichever comes first. `ui.dialog.confirm` is Add: one `swatch.load` of the checked swatches, whose result it
returns. The dialog stays open with nothing checked until `ui.dialog.cancel` (Done), which brings back a New Color
Swatch dialog it was opened from with *Other Library…*. `swatch.read` lists what a file holds without the dialog.

`app.gradientStop {index?, midpoint?, done?}` selects a marker on the Gradient panel's ramp. A stop is then armed: the
next swatch clicked in the Swatches panel colours it. That ends with `done`, a midpoint selected, a stop removed, another
selection, the other of Fill and Stroke in front, and any change of the gradient made elsewhere than in the Gradient panel,
the Color panel or by a swatch the stop takes (undo and `object.gradient` included). `app.gradientStopSwatch {swatch}`
gives the selected stop a swatch, as Alt-click does. `app.gradientPanelOptions {show?}` shows or hides the panel's fields.
`swatch.gradient {name}` reads a gradient swatch's type and stops, and `swatch.options {name, gradient: {kind?, stops?}}`
edits them for every use; `object.gradient` edits the gradient of the selected objects, or of the selected text, only.

`object.gradient {from, to, spread?}` and `object.gradientFeather {from, to, spread?}` lay one gradient across several objects,
as a drag of the Gradient Swatch and Gradient Feather tools does. The points are in spread coordinates. Locked objects, and with
`spread` the objects on another one, are left as they are and counted in the result (`locked`, `otherSpread`); `weightless`
counts the objects or text whose stroke took a gradient but has no weight to show it. `type.gradient {from, to}` places the
gradient of the selected characters, `{fit: "selection"}` lays it from the first to the last of them and `{fit: "frame"}`
across their frame. The character attributes `fillGradient` and `strokeGradient` (in `type.selectionAttrs`) hold the result,
`[x0, y0, x1, y1]` in the text space of the frame that shows the character, or null. `document.inspect` gives an object's own
as `gradientVectors: {fill?, stroke?, feather?}` in the object's space.

A mixed ink is a swatch that prints as percentages of a spot ink with process inks or other spots.
`swatch.create {mixedInk: {parts: [{ink: "Gold", percent: 50}, {process: "cyan", percent: 20}]}}` makes one, and
`swatch.createMixedInkGroup {name, inks: [{ink | process, initial, repeat, increment}]}` a group with a swatch for every
combination of its inks' percentages (`plan: true` lists them and changes nothing). `swatch.mixedInkGroup` replaces the
group's inks or turns them off and on, `swatch.options {name, mixedInk}` edits one swatch, `swatch.convertMixedInk` makes
process colours of mixed inks, and `swatch.delete {groups}` deletes groups with their swatches. `swatch.inkMix {name}` reads
the ink percentages a swatch prints with under the Ink Manager's settings, and `swatch.mixedInkGroups` lists the groups.
`app.mixedInkDialog {group?}`, `app.mixedInkGroupDialog` and `app.mixedInkGroupOptions {name}` open the dialogs, the last two
also `ui.dialog.open` with the ids `newMixedInkGroup {name?, inks?}` and `mixedInkGroupOptions {name}`. When a percentage of
a new group passes 100, `ui.dialog.confirm` returns `{asks}` and opens the question; a second confirm limits them to 100.

`app.colorEntryMode {mode?}` sets the Color panel's colour model (`cmyk`, `rgb`, `hsb`, `lab`, or
`next` for the next of CMYK, RGB and Lab, also the default) and returns `{mode}`.
`app.colorSlidersTandem {on?}` makes its CMYK, RGB and Lab sliders move together without Shift
(toggled without `on`) and returns `{on}`. Both are kept in the preferences. Wherever a command takes
a colour, `{"model":"lab","l":60,"a":40,"b":-30}` (L 0 to 100, a and b -128 to 127) stores a Lab
colour and `{"model":"hsb","h":200,"s":0.8,"b":0.7}` (h 0 to 360, s and b 0 to 1) an RGB one; a value
out of range is an error that names it. `color.gamut {color}` returns `{outOfGamut, error, nearest}`:
whether the document's CMYK can print the colour, how far off its best print is (ΔE2000), and the
closest printable CMYK colour or null.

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
