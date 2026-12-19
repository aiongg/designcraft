# DesignCraft v0.23 release harness

Scripted checks of the v0.23 release notes. A check sets up its own document and reads state
(`document.inspect`, `type.selectionAttrs`, `story.get`, list commands, exported files, page
renders) to decide pass or fail. It never trusts a command's success on its own.

Python 3 standard library only. Branch `release-harness-0.23` on the aiongg fork; not a PR.

## Run

```
# Engine checks headless with the RC CLI, then one app instance for the window checks:
python3 release-harness/run.py --cli PATH/designcraft-cli \
    --app PATH/DesignCraft.app/Contents/MacOS/DesignCraft --port 7980 --out ~/dc-harness/run1

--only text,styles      sections (keys below)
--check T01,S05         single checks
--list                  list the selected checks and exit
--cli only              headless dry run; window checks are blocked
--app only              everything in the app instance
neither                 attach to an instance already started with --control --port
```

The app instance gets its own settings folder (`OUT/cfg`, through `DESIGNCRAFT_CONFIG_DIR`) and
its own control port. The harness quits it at the end and never touches another DesignCraft
process. Output: `OUT/report.md` (and `report.json`), `OUT/files/<check>/` (renders, exports,
screenshots), `OUT/fx/` (fixtures), `OUT/commands.json`, `OUT/app.log`.

Coverage map: `python3 release-harness/run.py --coverage --notes PATH/release-notes-v0.23.0.md`
writes `coverage.md` and lists the release-notes lines that have no check yet.

## Results

- **pass**: every pass condition held. A `part` check passes its scripted part; the report says
  what a person still has to look at ("By hand").
- **fail**: the app behaved differently from the pass condition, or the app stopped answering.
- **blocked**: the harness couldn't decide: a command or parameter it uses doesn't exist, a
  fixture is missing, the check needs the window in a headless run, or the harness itself
  raised. Never counted as pass.
- **manual**: a person has to check it; the reason says why.

## Writing a check

One module per section in `checks/`, registered in `checks/__init__.py`. Section keys:
`text styles tables objects images pages colour output files interface automation languages platform`.
Check ids: one letter per section plus a number (T text, S styles, B tables, O objects,
I images, P pages, C colour, X output, F files, U interface, A automation, L languages, Z platform).

```python
from harness.runner import check, manual

@check("B01", "tables", "Cell styles rename, duplicate and delete",
       notes="<the release-notes line, without its PR links>",   # or a list of lines
       items=[33, 34],              # hand-checklist item numbers it matches
       part="what a person still checks",   # only for part checks
       window=False)                # True: needs ui.* (runs in the app phase)
def b01(c):
    c.new_doc(facingPages=False)    # fresh document, closed after the check
    f = c.frame("text", rect=(36, 36, 300, 200))  # {id, story}
    r = c.x("table.insert", {"rows": 2, "cols": 2})   # engine command; error -> fail
    c.x_err("style.cell.delete", {"name": "[None]"})  # must be refused
    c.expect(cond, "what must hold", value)           # records evidence; all failures reported
    c.eq(got, want, "what"); c.ev("label", value)     # evidence only

manual("B02", "tables", "title", notes="<line>", reason="why only a person can check it")
```

`notes` must equal the release-notes bullet text (PR links stripped; case and punctuation are
ignored) so the coverage map finds it. Group headings without a PR link are not features and
need no check.

Context helpers (`harness/runner.py`, class `Ctx`): `x`, `x_err`, `try_x`, `call` (any control
method), `ui` (window methods; blocked headless), `inspect`, `story`, `attrs`
(`type.selectionAttrs`), `select`, `select_text` (UTF-8 byte offsets), `item`, `frame`,
`new_doc`, `sample` (the sample magazine), `fx(name)` (fixture, built on first use; makers in
`harness/fixtures.py`), `out(name)` (a file under the check's output folder), `render`
(page PNG; scale 1 = 1 px per pt), `ink(name, region_pt)` (dark-pixel box of a render, in page
points), `shot` (window screenshot, app only), `has_cmd`, `need_cmd`, `need_window`, `blocked`,
`fail`. `checks/common.py` has shared readers.

Rules:

- Read the result back; a command that succeeds proves nothing alone.
- Assert relations ("inside", "taller than", "changed", "same as before"), not values we chose.
- A check that fails because of the app is a finding. Don't loosen a pass condition to make it pass.
- An error that names an unknown or invalid parameter or command is blocked (a harness bug), not fail.
- Window checks (`window=True`) use the control channel only: `ui.menu.invoke`, `ui.key`,
  `ui.pointer`, `ui.inspect`, `ui.dialog.*`, `ui.screenshot`. No OS mouse. Give `ui.pointer` events in spread points (optional `spread` per event); the context maps them to the canvas. Queued input (keys, text, clicks, menu invocations) is settled by the app session before the call returns.
- Theme changes: the test instance shares the suite theme store with the owner's own window, and
  DesignCraft's own choice (`scope: "app"`) lives there too. The session refuses every theme
  command and `ui.set` theme key unless the run passes `--allow-theme`, and refuses any without
  `scope: "app"` always. A theme check without `--allow-theme` is blocked.
- Facts about output shapes: `document.inspect` has `paragraphStyles`, `characterStyles`,
  `swatches` (names), `spreads[].items[]` (`id`, `kind`, `bounds`, `fill`, `stroke`, `story`),
  `stories[]` (`id`, `frames`, `length`, `lines` count, `overset`), `selection`, `settings`.
  Object, cell and table style names come from `style.list`. `story.get` gives `text`, `length`,
  `lines` (a count), `overset`; there is no per-line geometry, so layout is read from renders.
