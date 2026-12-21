# Scenarios

Scripted end-to-end runs of DesignCraft features: one TOML file per acceptance id of a spec. The
runner drives the app, checks each expectation and writes a report with screenshots.

```sh
cargo run --release -p designcraft-ui-egui --example scenario -- scenarios/tables --out /tmp/report --only TBL-P05
cargo run --release -p designcraft-ui-egui --example scenario -- scenarios/tables scenarios/foundations scenarios/harness --out /tmp/report --jobs auto
```

- Without `--live`, each scenario runs in a fresh app hosted in the runner's process (offscreen
  wgpu, no display, same app code and control handlers as the window).
- `--live PORT` drives a running `designcraft --control PORT` instead. Scenarios then share that
  window, and steps that read the accessibility tree, announcements, cursor or clipboard report
  "not scriptable (live)" until the control protocol has methods for them.
- `--only` takes an id or a prefix and may repeat.
- `--jobs N` runs the scenarios in N worker processes, each a fresh app per scenario as without it;
  the longest start first. `--jobs auto` takes the cores but two, at most as many as the free
  memory above 20 GB holds at 1.5 GB a worker. Results and report are the same; only the order of
  the lines printed while it runs changes. Not with `--live`.
- `--check` only loads the files: it lists each scenario with its problems (an unknown setup, a
  step without exactly one known action) and runs nothing.
- Output: `index.md`, `index.html`, `contact.html` (a thumbnail per scenario, failures first),
  `shots/`, `dumps/` (a failed query's whole result) and a folder per scenario, `<id>/`, with what
  it wrote to `$out`. The exit code is 1 when a scenario failed.

## Writing a scenario from a spec

Take the spec's *Acceptance scenarios* section (or the hand-test checklist). Each numbered step
becomes `scenarios/<area>/<PKG>-S<nn>.toml`, `nn` being the step number:

```toml
id = "TBL-P05-S06"
title = "Shift+arrows grow and shrink a cell selection around the starting cell"
features = ["TBL-143"]            # feature ids, may be empty
observed_by = ["document"]        # document, ui, render, export, a11y, person
setup = "table-5x3"               # a named setup from the folder's _setups*.toml files

[[step]]
caret = { row = 1, col = 0, at = "end" }
[[step]]
key = "Shift+ArrowRight"
[[step]]
expect = { query = "selection", path = "/cells/range", equals = { r0 = 1, c0 = 0, r1 = 1, c1 = 1 } }
```

Optional fields:
- `not_scriptable = "reason"`: the scenario isn't run; the report lists it with the reason. Use
  it when the app lacks an observer the step needs, and name that observer.
- `differs_later = "reason"`: the scenario is written for today's behaviour and the app is
  expected to change it (a library adding a feature). The report marks its line and lists it in
  "Expected to change later".
- `differs_live = "reason"`: the result could differ between the in-process host and a live
  window (real clipboard, real key or IME path, OS windows, a screen reader). The report lists
  these.
- `roots = { read = ["$out/in"], write = ["$out/out"] }`: the scenario's requests run as an
  agent's, confined to these automation roots as `designcraft-cli mcp --automation-read-root …
  --automation-write-root …` confines them, so a path outside them is refused ("automation path
  rejected"). A list not given is `["$out"]`; `roots = {}` confines both to `$out`. Folders under
  `$out` are made first. Without `roots` the requests are the person's own and unconfined. A live
  window's agent folders are its own settings: there the scenario is not scriptable.

Order of preference for what a step observes: the document (engine queries), then the
accessibility tree, then a screenshot for a person. Prefer relational checks (`changed`, `same`,
`greater`) over exact values the app chooses (AGENTS.md rule 28).

## Setups

`_setups.toml` and every `_setups.<name>.toml` of a folder hold its named setups (one file per
package keeps parallel work apart: `_setups.P06.toml`). The runner merges them; a setup name
defined in two files is an error that names both. No `_setups*` file is read as a scenario. Each
setup is an array of step tables:

```toml
[[table-5x3]]
cmd = "file.new"
[[table-5x3]]
cmd = "frame.create"
params = { rect = [72, 72, 432, 400], content = "text" }
save = "frame"
```

A scenario starts from a fresh app with no document, so a setup starts with `file.new`. Place the
caret explicitly (`text.select` on the new frame's story): a new frame does not take it. A step
`use = "other-setup"` runs another setup.

## Steps

Each `[[step]]` has exactly one action. Every action is a control request
(`docs/control-protocol.md`) or one of the runner's observers, so a scenario never depends on
the host.

Actions:
- `request = { method = "ui.set", params = { … } }`: any control request.
- `cmd = "frame.create"`, `params = { … }`: an engine command (`engine.execute`).
- `menu = "Table › Select › Select Cell"`: the menu item at that path (`>` works too; a trailing
  `…` is optional), as choosing it does. Fails when the item doesn't exist.
- `key = "Shift+ArrowRight"`: a key with modifiers `Shift`, `Alt`, `Cmd` (Ctrl off macOS),
  `Ctrl`. Key names are egui's (`ArrowLeft`, `Home`, `PageUp`, `Tab`, `Backspace`, `Delete`,
  `Slash`, `A`). `repeat = n` presses it n times.
- `text = "Intro"`: typed text (`ui.text`: it goes to a focused text field, dialog or palette,
  else into the story).
- `type_text = "ro"`: letters typed into whatever has keyboard focus, as a person's typing reaches
  it (egui text events): a list's type-ahead after `focus_label` on one of its rows, or a field
  no `text` step reaches (in-process only).
- `tool = "type"`: select a tool.
- `click = [x, y]` (screen points; add `shift`, `alt`, `cmd`, `ctrl`, `button`, `count` to the
  step, or `mods = ["cmd", "shift"]`: the modifier flags are held from the press, as `mods`), `drag = { x, y, toX, toY }`
  (`mods` and `modsAt = [{ step, mods }]` inside change them during the drag), `pointer = {
  events = [ … ] }`: pointer input. `click = { x, y,
  space = "canvas" }` and `drag = { …, space = "canvas" }` take canvas coordinates (the document
  points `ui.pointer` and `table.goToRow` use) and turn them into screen points through the view,
  so real pointer input lands on the same spot of the page whatever the window layout.
- `focus_label = "name"` or `{ role, name }`: give keyboard focus to the first accessibility node
  that matches, as a screen reader's Focus action does (in-process only; a live window reports
  not scriptable). Use it where a click would also select or act.
- `click_label`, `focus_label` and `hover_label` first scroll a node that lies outside the visible
  part of its list or panel into view (a screen reader's ScrollIntoView), as a person scrolls to a
  row below the fold, then use its new place. When the point still isn't visible after that, the
  step fails ("outside the visible part of its panel") instead of clicking whatever is drawn there.
- `hover_label = "name"` or `{ role, name }`: move the real pointer to the middle of the first
  accessibility node that matches and wait out the tooltip delay; the `cursor` observer then
  reads the tooltip. `hover = [x, y]` (screen points) or `{ x, y, space = "canvas" }` hovers a point.
- `paste = "text"`: what Cmd/Ctrl+V delivers. `paste = { text = "…", html = "<table>…</table>" }` is
  another application's copy with its HTML flavour beside its text (`ui.paste`); `html` always goes
  with `text`. The paste reads the HTML only with the Type tool selected, a caret in a text frame
  outside table cells, clipboard handling not "Text Only", and a `text` that holds a TAB and a line break.
- `clipboard_set = "text"` or `{ text, html }`: another application's copy (`ui.clipboard.set`). Edit › Paste and the
  other Paste commands run afterwards read it, until a Copy or Cut replaces it. What a Copy or Cut
  under control wrote is read with `expect = { query = "ui.clipboard.get", path = "/text", … }`.
- `dialog_open = "id"`, `dialog_set = { field, value }`, `dialog_confirm = true`,
  `dialog_cancel = true`.
- `caret = { row, col, at = "start" | "end" }`: the caret in a table cell (`story` and `table`
  optional; default: the table the selection is in).
- `caret_paragraph = { story, index, at = "start" | "end" }`: the caret at the start or end of a
  story paragraph, by index (`story.get`'s text split at "\n"; offsets are UTF-8 bytes, and a table
  anchor counts 3). Read `index` from a query (`table.get`'s `/caption/paragraphs/0/index`) instead
  of writing an offset.
- `select = { rows = [a, b], cols = [a, b] }`: a cell selection (`table.select`).
- `click_label = "OK"` or `{ role = "Button", name = "OK" }`: click the middle of the first
  accessibility node that matches. `fx`, `fy` (default 0.5) click at that fraction of the node's
  bounds instead, for nodes that share their middle with another node (the Stroke panel's proxy
  lines); `hover_label` takes them too.
- `click_in = { rect = [x0, y0, x1, y1], fx = 0.5, fy = 0.5 }`: press and release at that
  fraction of the rect, in document coordinates through the active tool (`ui.pointer`), or on
  screen with `space = "screen"`. The rect usually comes from a saved result
  (`rect = "$row/rowBounds"` after `table.goToRow`).
- `click_cell = { story?, table?, row, col, fx = 0.5, fy = 0.5, dx = 0, dy = 0 }`: press and release at
  a point of a table cell's drawn rect, read from `table.layout` (so merged, unequal or threaded
  cells are exact). `fx`, `fy` are fractions of the rect and `dx`, `dy` points on top of them
  (`fy = 1` is the bottom edge, `fx = 0` the left edge). `story` and `table` default to the table the
  selection is in. `repeated = true` picks the repeated copy of a header or footer cell, `frame`
  (an id) and `nth` choose among the fragments of one cell. `x_of = { …cell… }` takes the x from
  another cell's point (a click over a neighbour's cell at an inner table's row height). The click
  goes through the active tool in canvas space; `real = true` sends real pointer input (`ui.click`),
  so the canvas's own press handling runs. Page and spread offsets are handled: the rect is turned
  into the spread's canvas coordinates.
- `hover_cell = { …cell… }`: moves the real pointer to that point and waits out the tooltip delay
  (as `hover`), so `cursor` reads the icon and tooltip there.
- `drag_cell = { from = { …cell… }, to = { …cell… } | by = [dx, dy], mods?, modsAt? }`: a real drag
  (`ui.drag`) from a cell point to another cell's point or by an offset.
- A `pointer` event may name `cell = { …cell… }` instead of `x`, `y`.
- `fs = "<op>"` with `params`: a file action inside the scenario's output folder (`$out`), for files the
  app must find changed, missing or hostile. Paths are absolute (`"$out/…"`) or relative to `$out`;
  `..` is resolved by name and the folders on the way are followed through their links, and a
  result outside `$out` is refused ("outside the output folder"), as is `$out` itself. Each returns
  `{path}` (for `save`).
  - `remove {path}`: a file, link, FIFO or folder with everything in it. A link is removed, not
    its target.
  - `move {from, to}`, `copy {from, to}`: a file or a folder (copied whole; links inside it stay
    links). Missing folders of `to` are made.
  - `mkdir {path}`: with its parents.
  - `write {path, text}` or `write {path, base64}`: a text file, or any bytes (standard or URL-safe
    base64): the fixture writer for binary inputs. Overwrites; makes missing folders.
  - `symlink {path, to}`: a link whose text is `to` (relative to the link's folder or absolute). It
    may lead nowhere or to another link, but only to a place inside `$out`.
  - `mkfifo {path}`, `chmod {path, mode = "000"}` (octal): for hostile inputs.
  - `symlink`, `mkfifo` and `chmod` work on unix only; elsewhere the scenario is not scriptable.
- `native_answer = "Don't Save"`: answers the native dialog waiting (see *Native dialogs*): a
  message box by a button's label (any letter case), a file dialog with `{ path = "…" }` (`{ paths
  = [ … ] }` for one that takes several files) or `"Cancel"`. Fails when none waits, or with the
  labels on offer when the box has no such button. Returns the dialog it answered.
- `fixture = "prices.xlsx"` with `save = "x"`: write a generated input file into
  `$out/fixtures/` and save `{path}` (`path = "$x/path"`). See *Fixtures*.
- `fixture = "prices-v2.xlsx"` with `as = "prices.xlsx"`: the fixture is written under that file
  name in `$out/fixtures/`, overwriting an earlier file of that name. Placing `prices.xlsx`, then
  writing `prices-v2.xlsx` as `prices.xlsx`, changes a linked file on disk for Update Link.
- `screenshot = "caption"`: a screenshot in the report.
- `person = "what to look at"`: a screenshot the owner should judge; the scenario's status is
  `person` when everything scripted passed.
- `snapshot = { name, query, params? }`: keep a query's result for later `changed` / `same` /
  `greater` / `less` checks.
- `expect = { query, params?, find?, path?, <checks> }`: see below.
- `wait_until = { query, params?, find?, path?, <checks>, frames = 120 }`: an `expect` tried again
  after each frame until it holds, at most `frames` tries (each try runs the query, which itself
  takes a few frames). `seconds = 5` instead keeps trying for that much real time, for work that
  runs on another thread (the links worker). It fails with the last value seen.

Any action step may also carry:
- `save = "name"`: keep its result. Later steps use it as `"$name"` or `"$name/json/pointer"`
  anywhere in their values (`story = "$frame/story"`). `"$out"` and `"$out/…"` are the scenario's
  own output folder, `<--out>/<id>`: export there (`params = { path = "$out/book.epub" }`). A saved null stays null.
- `"$null"` is JSON null (TOML has none), in params and in checks (`equals = "$null"` holds for a
  key that is present and null; `exists = false` also holds for a missing one).
- A segment `{$name/pointer}` of a JSON pointer is taken from a saved value (a string or a
  number): `path = "/states/{$item/id}"` in an expectation, or `"$doc/pages/{$sel/page}/bounds"`.
- `mods = ["cmd", "shift", "alt", "ctrl"]`: modifier keys held for the action (`cmd` is the
  platform's command key, Ctrl off macOS). It is a list of its own because `cmd = …` is the
  engine-command action. `click`, `click_label`, `click_in`, `click_cell`, `drag` and `drag_cell`
  send them with their pointer input (on top of the `shift`, `alt`, `ctrl` flags); `focus_label`
  and `hover_label` hold them on every frame of the action (in-process only).
- `expect_error = "text"`: the action must fail with an error containing that text.
- `note = "…"`: ignored by the runner.

## Expectations

`query` names what to read:
- `cell_rect` with `params = { story?, table?, row, col, repeated?, frame?, nth? }`: the cell's
  drawn rect on the spread as `{x0, y0, x1, y1}` (canvas coordinates), from `table.layout`. Take a
  `snapshot` of one cell and compare another with `greater` / `less` on `/x1` and so on for
  "inside", "past" and "wider than" relations.
- `selection`: `document.inspect`'s `selection` (`text`: `{story, anchor, focus, frame, cell}`;
  `cells`: `{story, table, range: {r0, c0, r1, c1}}`).
- `document`: all of `document.inspect`.
- A control method (`ui.inspect`, `document.inspect`, any `ui.*`, `engine.*`, `app.*`).
- Any other name is an engine query run with `params` (`table.get`, `story.get`, `links.list`).
  A name that is a command, not a registered query (`table.goToRow`, used for `rowBounds`), works
  the same way: the runner runs it through `engine.execute`, so it has its effect (a `snapshot`
  runs it too). A `document.*` name the control protocol doesn't know (`document.history`) is
  run as an engine command in the same way.
- `save = "name"` inside an `expect` keeps its whole query result for later `$name/pointer`
  references (the way a step's `save` does).
- `saved = "name"` instead of `query`: checks the result kept earlier by a step's `save`
  (`path` and the checks as usual), without running anything: `expect = { saved = "r", path =
  "/warnings", contains = "…" }` after `save = "r"` on a `file.place`.
- Observers: `a11y` (the accessibility tree: `role`, `name`, `value`, `description`, `enabled`,
  `checked`, `selected`, `current`, `focused`, `bounds`, `expanded`, `read_only`, `parent`, `index`;
  `find = { role, name, name_contains, … }` picks the first matching node, or null),
  `tab_walk` (see below), `announcements` (live-region messages since the last read;
  reading clears them, and the setup's are cleared before the steps), `cursor` (`{icon,
  tooltip}`), `clipboard` (the texts the app copied, oldest first), `native_dialogs` (see *Native
  dialogs*), `window` (`{closeRequests, closed}`, see *Quitting and closing the window*).
- `file` with `params = { path }`: what is at a path inside `$out` (the same confinement as `fs`;
  a link is described, not followed): `exists`, `kind` (`file`, `dir`, `symlink`, `fifo`, `other`),
  `size` and `sha256` (files), `text` (a UTF-8 file up to 16 MiB, else null), `entries` (a folder's
  names, sorted), `target` and `dangling` (a link), `mode` (unix permissions, octal). A missing
  path gives `{exists: false}`. "Unchanged on disk" is a `snapshot` of it and `path = "/sha256",
  same = "before"`.
- The `a11y` node fields beyond the visible state:
  - `expanded`: true or false on a node that opens and closes (tree rows, collapsible sections
    and their disclosure buttons, combo boxes, menus), null elsewhere.
  - `current`: the node's current-item mark as AccessKit names it (`"Page"`, `"Step"`, `"True"`,
    …), null when unset. A list's current row (the style in use) is `"Page"`.
  - `read_only`: true or false on a role that can be read-only (text fields, combo boxes,
    checkboxes, lists), null elsewhere.
  - `parent`: the parent's position in the dump (the array index of the whole `a11y` result),
    null at the top. `index`: the node's position among its parent's children, from 0. Rows of
    one list share `parent`, and a lower `index` comes first.
  - A closed menu or combo box has no nodes: open it, then read its items.
- `tab_walk` with `params = { key?, max? }` presses Tab (or `key`, such as `"Shift+Tab"`) and
  records the focused node after each press as `{role, name}` (null when nothing has focus),
  until focus comes back to the first node it reached or after `max` presses (default 60). It
  moves focus, and on the canvas with the Type tool a Tab types a tab: start from the place
  the walk should begin. The app's focus runtime, not egui, decides the order, so the walk is
  the only reliable source for it. A walk of one node means Tab doesn't leave that node.
- Export readers, run by the runner on a file: `zip_entry` with `params = { path, entry? }` (an
  entry's text; `entry` may be the end of the name, `"chapter-1.xhtml"`; without it, the list of
  entry names) and `pdf_text` with `params = { path, page? }` (the text by `pdftotext -layout`,
  of one 1-based page if given; without poppler's pdftotext the scenario is not scriptable).

`path` is a JSON pointer into the result (`/cells/3/text`); empty means the whole result. Checks
(several may be given; all must hold):
- `equals`, `not_equals`: numbers compare by value, equal within 0.00001 (the engine stores many
  values as f32: a tint of 0.2 reads back as 0.20000000298).
- `contains`, `not_contains`: a substring of a string; for an array, an element that matches
  (objects match when they have the given keys with those values); for an object, those keys.
- A check that compares or searches a value (`equals`, `not_equals`, `contains`, `not_contains`,
  `same`, `greater`, `less`) fails with "nothing at that path" when the path resolves to nothing, so
  a misspelt path can't pass. To assert absence, use `exists = false`.
- `exists = true | false`: the path holds a non-null value.
- `length = n`: of an array, string or object.
- `changed = "snap"`, `same = "snap"`: against the same path in a snapshot. Wherever a check takes
  a snapshot name, `"snap/pointer"` takes that place in the snapshot instead of the same path.
- `greater`, `less`: a number, or a snapshot name; by more than that same 0.00001.
- `inside`, `overlaps`, `outside`: rect relations, against a snapshot name or a literal rect (or a
  `"$saved"` one). A rect is an array `[x, y, w, h]` (as `table.layout`, `file.inspectPdf` and the
  probe give them) or an object `{x0, y0, x1, y1}` (as `cell_rect`), `{x, y, w, h}` or `{x, y,
  width, height}`; `corners = true` reads arrays as `[x0, y0, x1, y1]` (accessibility `bounds`).
  `inside` lets edges touch; `overlaps` needs shared area, or a rule (zero width or height) running
  through the other's inside; `outside` is not `overlaps`, so rects that only touch are outside.
- `order = [a, b, …]`: each element is in the array, in this order (others may come between);
  `in_a_row = [a, b, …]`: in this order with nothing between (in an `a11y` dump, what lies inside a
  matching node and unnamed `GenericContainer` nodes don't count as between, so a list's rows, each
  wrapped in a container and with child nodes of its own, are in a row). Elements match as in `contains`
  (strings exactly, objects by the keys given): panel row order, a copy right after its original.
- `error = "text"`: the query itself must fail with that text.

## Native dialogs

File dialogs (Open, Save, choose a folder) and message boxes (Replace File?, a Save / Don't Save /
Cancel question) are OS windows in the app, not egui dialogs, so `ui.inspect`'s `dialog` and the
accessibility tree never hold them. In-process none is shown and nothing blocks: what the app asks
waits until a step answers it.

- `expect = { query = "native_dialogs", … }` reads the waiting ones, oldest first: `{kind =
  "message", level, title, description, buttons = [labels]}` or `{kind = "open" | "openMany" |
  "folder" | "save", title, directory, fileName, filters = [{name, extensions}]}`. The first is the
  one a window would show; usually it is the only one.
- `native_answer` answers it; what the answer continues (the save, the open, the close) runs before
  the next step.
- A dialog left unanswered at the end of a scenario is named in the report's notes.
- Only one waiting dialog can be answered at a time: with two waiting, `native_answer` fails.
- A person's paths go through these dialogs: `menu = "File › Open"` then `native_answer = { path =
  … }` opens a file as File › Open does, with the questions that open asks (missing profiles,
  profile mismatch). The control method `app.open` is the scripted open: it never asks.
- A live window shows them as OS windows: there `native_dialogs` and `native_answer` are not
  scriptable.

## Quitting and closing the window

In-process, a close the app asks for (`menu = "File › Quit DesignCraft"`, the control method
`app.quit`) reaches it on the next frame as the window's close button would, so its unsaved-changes
question shows (`ui.inspect`'s `dialog`). The window counts as closed when the app lets a close go
through (it answers no CancelClose); the runner's process and the app go on, so later steps can still
read it. `expect = { query = "window", … }` reads `{closeRequests, closed}`: how often the app asked
to close its window, and whether a close went through.

## Between scenarios

In-process, each scenario gets a new app: its session, preferences (the window's prefs.json is
neither read nor written), panels and clipboard start fresh. The engine's colour settings
(`color.settings`) are process-wide, so the runner reads them before the first scenario and puts
them back before each later one. Against a live window the same colour settings are put back; the
rest of the window's state carries over.

Each scenario's `$out` is a folder of its own, emptied before it starts: a file another scenario
wrote is never there, whatever ran before it or beside it.

## Fixtures

Input files are generated, never checked in (AGENTS.md rule 24): `fixtures.rs` in the runner
writes them from its own data as raw OOXML and ODF XML (provenance: `ASSETS.md`). Its module
comment shows each file's cells.

- `prices.xlsx`: sheets `Sheet1` (three rows of text) and `Prices` (a merged title A1:B1, a header
  row, then dates, € prices, long decimals, an ID column formatted as Text with `00123` as text
  and 42 as a number, a bold cell with a yellow fill, a hidden row, the defined name `Table1`
  over A2:D4, and a small PNG anchored at the empty cell G3).
- `prices-v2.xlsx`: the same with one price changed and a row added (for Update Link).
- `prices.ods`: the same data as an OpenDocument spreadsheet (no picture, no hidden row).
- `table2x2.docx`: a paragraph and a 2 × 2 table.

## Statuses

- **met**: every step ran and every expectation held.
- **failed**: an action failed or an expectation didn't hold. The report shows the step, what
  was expected and what was found, and the final screenshot. The scenario stops there.
- **not scriptable**: marked so in the file, or a step needs an observer this driver lacks.
- **person**: all scripted checks passed and a `person` step waits for the owner.
