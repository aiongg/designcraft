"""Automation, scripting and the command line.

CLI checks run the designcraft-cli binary itself, so they need its path: the headless session's
command line has it (c.s.proc.args[0]). In an app-only run they are blocked. The scripting docs
are read from this repository's docs/, next to release-harness/.
"""

import json
import os
import re
import subprocess

from harness.runner import check, manual

SEC = "automation"
REPO = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))


def cli(c):
    if not c.headless:
        c.blocked("runs designcraft-cli directly; its path is known in headless runs only")
    return c.s.proc.args[0]


def run_cli(c, args, cwd=None, timeout=300, label=None):
    p = subprocess.run([cli(c)] + args, cwd=cwd or c.out(""), capture_output=True, text=True,
                       timeout=timeout, stdin=subprocess.DEVNULL)
    c.ev(label or " ".join(args)[:120], {"exit": p.returncode, "stdout": p.stdout[:200], "stderr": p.stderr[:200]})
    return p


# -- agents and MCP -----------------------------------------------------------------

manual("A01", SEC, "Agents in the open window through designcraft-cli mcp, signed in with a token",
       notes=["AI agents work in the open window through `designcraft-cli mcp`",
              "Turn on *Let AI agents use this window* in *Preferences › AI Agents*",
              "Agents sign in with a token"],
       reason="needs an MCP client and the window's agents channel, which a window started with --control (as the harness starts it) doesn't open. "
              "Turn on Preferences › AI Agents › Let AI agents use this window, register `designcraft-cli mcp --automation-read-root DIR --automation-write-root DIR` "
              "in an MCP client: its commands act in the open window; agent-control.token is in the settings folder; switching the setting off ends the session")


@check("A02", SEC, "Agents stay inside their agent folders",
       notes="Agents stay inside their agent folders")
def a02(c):
    if not c.headless:
        c.blocked("the app instance runs with --control, which keeps agents to no folders; the headless MCP session is the one with roots")
    outside = os.path.dirname(os.path.abspath(c.run.out_dir))
    c.new_doc()
    c.frame("Confined")
    bad = os.path.join(outside, "rh-outside-root.designcraft")
    if os.path.exists(bad):
        os.remove(bad)
    msg = c.x_err("file.saveAs", {"path": bad})
    c.expect("root" in msg.lower() or "outside" in msg.lower(), "Save As outside the write root is refused, naming the root", msg)
    c.expect(not os.path.exists(bad), "no file is written outside the root")
    inside = c.out("inside.designcraft")
    c.x("file.saveAs", {"path": inside})
    c.expect(os.path.exists(inside), "Save As inside the root works")
    msg2 = c.x_err("file.place", {"path": os.path.join(outside, "rh-nothing.png")})
    c.expect("root" in msg2.lower() or "outside" in msg2.lower(), "a file outside the read root is refused", msg2)


@check("A03", SEC, "mcp refuses to start without both automation roots",
       notes="`mcp` refuses to start without both automation roots")
def a03(c):
    d = c.out("roots")
    os.makedirs(d, exist_ok=True)
    for args, what in ((["mcp"], "no roots"),
                       (["mcp", "--headless"], "headless, no roots"),
                       (["mcp", "--headless", "--automation-read-root", d], "read root only"),
                       (["mcp", "--headless", "--automation-write-root", d], "write root only")):
        p = run_cli(c, args, timeout=30, label=f"mcp, {what}")
        c.expect(p.returncode != 0, f"{what}: mcp exits with an error")
        c.expect("root" in p.stderr.lower(), f"{what}: the error names the automation roots")


@check("A04", SEC, "MCP place_image lists PDF, AI and EPS",
       notes="MCP `place_image` lists PDF, AI and EPS as placeable")
def a04(c):
    if not c.headless:
        c.blocked("reads the MCP tool list; the headless MCP session serves it")
    tools = c.s._rpc("tools/list", {}).get("tools") or []
    pi = next((t for t in tools if t.get("name") == "place_image"), None)
    if pi is None:
        c.fail("no place_image tool")
    desc = pi.get("description", "")
    c.ev("place_image description", desc)
    for fmt in ("PDF", "AI", "EPS"):
        c.expect(re.search(rf"\b{fmt}\b", desc) is not None, f"the description lists {fmt}")


# -- docs -----------------------------------------------------------------------------

@check("A05", SEC, "Scripting guide Automate DesignCraft with scripts",
       notes="Scripting guide *Automate DesignCraft with scripts*",
       part="the guide is published on the website and its examples run as written")
def a05(c):
    p = os.path.join(REPO, "docs", "user", "guides", "scripting.md")
    if not os.path.exists(p):
        c.blocked(f"no {os.path.relpath(p, REPO)} beside release-harness/ (extract the RC commit's docs/ there)")
    with open(p, encoding="utf-8") as fh:
        t = fh.read()
    c.ev("headings", re.findall(r"^#+ .*", t, re.M)[:10])
    c.expect("Automate DesignCraft with scripts" in t, "the guide has its title")
    for topic in ("--control", "script", "--in"):
        c.expect(topic in t, f"the guide covers {topic}")


@check("A06", SEC, "The command reference lists every engine command",
       notes="Includes a reference of every command and its parameters")
def a06(c):
    p = os.path.join(REPO, "docs", "user", "reference", "commands.md")
    if not os.path.exists(p):
        c.blocked("no docs/user/reference/commands.md beside release-harness/ (extract the RC commit's docs/ there)")
    with open(p, encoding="utf-8") as fh:
        t = fh.read()
    heads = set(re.findall(r"^#+\s+`?([A-Za-z0-9_.]+)`?\s*$", t, re.M))
    engine = [cid for cid in c.run.commands if not cid.startswith("app.") and not cid.startswith("ui.")]
    missing = sorted(cid for cid in engine if cid not in heads)
    c.ev("engine commands, reference headings", [len(engine), len(heads)])
    c.expect(not missing, "every engine command has a reference entry", missing[:20])


# -- the command line ---------------------------------------------------------------

@check("A07", SEC, "designcraft-cli --help and subcommand help",
       notes="`designcraft-cli` usage errors, `--help`, shell completions and man pages",
       part="install the Linux or FreeBSD package: man designcraft-cli works and Tab completes subcommands in bash, zsh and fish")
def a07(c):
    p = run_cli(c, ["--help"])
    c.expect(p.returncode == 0 and "Usage" in p.stdout, "--help prints usage and exits 0")
    for sub in ("run", "script", "describe", "mcp", "validate-pdf"):
        q = run_cli(c, [sub, "--help"])
        c.expect(q.returncode == 0 and "Usage" in q.stdout, f"{sub} --help prints usage and exits 0")
    q = run_cli(c, ["no-such-subcommand"])
    c.eq(q.returncode, 2, "an unknown subcommand is a usage error (exit 2)")


@check("A08", SEC, "Inapplicable flags, misplaced values and repeated flags are usage errors",
       notes="Inapplicable flags, misplaced values and repeated flags are errors")
def a08(c):
    pdf = c.out("v.pdf")
    c.new_doc()
    c.x("file.exportPdf", {"path": pdf})
    cases = [
        (["commands", "--sample"], "a flag commands doesn't take"),
        (["run", "--sample", "--export", "--scale"], "a flag where --export's value belongs"),
        (["run", "--sample", "--scale", "2"], "--scale with no export after it"),
        (["validate-pdf", pdf, "--standard", "x4", "--standard", "x1a"], "a repeated single-value flag"),
    ]
    for args, what in cases:
        p = run_cli(c, args, label=what)
        c.eq(p.returncode, 2, f"{what}: exit 2")
        c.expect(p.stderr.strip() != "", f"{what}: the error is on stderr")
    c.expect(not os.path.exists(c.out("--scale")), "no file named --scale is written")


@check("A09", SEC, "commands --json is a usage error, not []",
       notes="`commands --json` is a usage error, not `[]`")
def a09(c):
    p = run_cli(c, ["commands", "--json"])
    c.eq(p.returncode, 2, "exit status")
    c.expect(p.stdout.strip() != "[]", "it doesn't print []")
    q = run_cli(c, ["commands", "file.new"])
    c.expect(q.returncode == 0 and "file.new" in q.stdout, "commands FILTER still works")


@check("A10", SEC, "designcraft-cli writes a JSON line on stdout for every file it writes",
       notes="`designcraft-cli` writes a JSON line on stdout for every exported file")
def a10(c):
    work = c.out("cli")
    os.makedirs(work, exist_ok=True)
    p = run_cli(c, ["run", "--sample", "--all-pages", "pages", "--export", "s.pdf"], cwd=work)
    c.eq(p.returncode, 0, "exit status")
    lines = [ln for ln in p.stdout.splitlines() if ln.strip()]
    recs = []
    for ln in lines:
        try:
            recs.append(json.loads(ln))
        except json.JSONDecodeError:
            c.expect(False, "every stdout line is JSON", ln)
    wrote = [r.get("wrote") for r in recs if isinstance(r, dict)]
    pngs = sorted(os.listdir(os.path.join(work, "pages"))) if os.path.isdir(os.path.join(work, "pages")) else []
    c.ev("files on disk", pngs + ["s.pdf"])
    c.expect(len(wrote) == len(pngs) + 1 and all(w for w in wrote), "one line per file written", wrote)
    c.expect(any(str(w).endswith("s.pdf") for w in wrote), "the PDF export has its line")
    c.expect("wrote" in p.stderr, "the human lines stay on stderr")


@check("A11", SEC, "validate-pdf checks a PDF against the standard it declares",
       notes="Checks a PDF against the standard it declares")
def a11(c):
    c.new_doc()
    c.frame("PDF/X text")
    x4 = c.out("x4.pdf")
    c.x("file.exportPdf", {"path": x4, "standard": "x4"})
    p = run_cli(c, ["validate-pdf", x4])
    try:
        rep = json.loads(p.stdout)
    except json.JSONDecodeError:
        c.fail(f"validate-pdf printed no JSON report: {p.stdout[:200]}")
    c.ev("report", rep)
    c.expect("x-4" in str(rep.get("standard", "")).lower() or "x4" in str(rep.get("standard", "")).lower(),
             "the declared PDF/X-4 is the standard checked", rep.get("standard"))
    c.expect(rep.get("valid") is True and p.returncode == 0, "our own PDF/X-4 export passes", [rep.get("valid"), p.returncode])


@check("A12", SEC, "validate-pdf: no declared standard or an unreadable file is reported, exit 1",
       notes="Reports an undeclared standard or unreadable file and exits 1")
def a12(c):
    c.new_doc()
    c.frame("Plain PDF")
    plain = c.out("plain.pdf")
    c.x("file.exportPdf", {"path": plain})
    with open(plain, "rb") as fh:
        head = fh.read(400)
    bad = c.out("truncated.pdf")
    with open(bad, "wb") as fh:
        fh.write(head)
    for path, what in ((plain, "plain PDF"), (bad, "truncated PDF")):
        p = run_cli(c, ["validate-pdf", path], label=what)
        c.eq(p.returncode, 1, f"{what}: exit 1")
        try:
            rep = json.loads(p.stdout)
        except json.JSONDecodeError:
            c.fail(f"{what}: no JSON report on stdout")
        c.expect(rep.get("standard") is None and rep.get("valid") is False and rep.get("issues"),
                 f"{what}: standard null, valid false, with an issue", rep)
        c.expect(p.stderr.strip() != "", f"{what}: the reason is on stderr too")


# -- command help and results -------------------------------------------------------

@check("A13", SEC, "footnote.list reports each footnote's page and position",
       notes="`footnote.list` reports each footnote's page and position")
def a13(c):
    c.new_doc(facingPages=False, pages=2)
    f = c.x("frame.create", {"spread": 1, "rect": [72, 72, 400, 500], "content": "text", "text": "Body text with a note."})
    c.select_text(f["story"], 4)
    c.x("footnote.insert", {"text": "The footnote"})
    notes = c.x("footnote.list", {})
    c.ev("footnote.list", notes)
    if not notes:
        c.fail("no footnote listed")
    n = notes[0]
    c.eq(n.get("page"), 1, "the footnote is on the second page (0-based 1)")
    b = n.get("bounds")
    c.expect(isinstance(b, list) and len(b) == 4 and 72 <= b[0] < b[2] <= 400 and 72 <= b[1] < b[3] <= 500,
             "its bounds are inside its frame", b)
    c2 = c.frame("Overset " * 500 + "end", rect=(72, 600, 200, 620))
    st = c.story(c2["story"])
    c.select_text(c2["story"], len(st.get("text", "").encode()))
    c.x("footnote.insert", {"text": "Hidden"})
    notes = c.x("footnote.list", {"story": c2["story"]})
    c.ev("overset footnote", notes)
    c.expect(notes and notes[0].get("page") is None and notes[0].get("bounds") is None,
             "a footnote in overset text has no page or bounds")


@check("A14", SEC, "Rotate, Shear and Flip help says where one object turns",
       notes="`transform.rotate`, `transform.shear`, `transform.flip`: default pivot for one object")
def a14(c):
    for cid in ("transform.rotate", "transform.shear", "transform.flip"):
        c.need_cmd(cid)
        p = str(c.run.commands[cid].get("params", ""))
        c.expect("own centre" in p or "own center" in p, f"{cid} params say one object turns about its own centre", p[:200])


@check("A15", SEC, "app.placeWithOptions help: a multi-page PDF opens the page dialog",
       notes="`app.placeWithOptions`: multi-page PDF opens the page dialog", window=True)
def a15(c):
    c.need_cmd("app.placeWithOptions")
    p = str(c.run.commands["app.placeWithOptions"].get("params", ""))
    c.ev("params", p)
    c.expect("multi-page PDF" in p and "dialog" in p, "the help says a multi-page PDF opens the page dialog")


@check("A16", SEC, "app.open opens a book file in the Book panel",
       notes="`app.open` opens a book file in the Book panel")
def a16(c):
    d = c.out("book")
    os.makedirs(d, exist_ok=True)
    c.new_doc(facingPages=False)
    c.frame("Chapter")
    ch = os.path.join(d, "ch1.designcraft")
    c.x("file.saveAs", {"path": ch})
    bp = os.path.join(d, "a16.dcbook")
    c.x("book.new", {"path": bp})
    c.x("book.add", {"path": ch})
    c.x("book.close", {})
    if c.headless:
        r = c.s._tool("open_document", {"path": bp})   # MCP open_document runs app.open
    else:
        r = c.call("app.open", {"path": bp})
    c.ev("open", r)
    bl = c.x("book.list", {})
    c.ev("book.list", bl)
    c.expect(os.path.basename(str(bl.get("path", ""))) == "a16.dcbook", "the book is open as a book", bl.get("path"))
    c.expect(len(bl.get("documents") or []) == 1, "it lists its chapter")
    c.x("book.close", {})


@check("A17", SEC, "file.new and file.savePreset refuse unknown ruler units",
       notes="`file.new` and `file.savePreset` refuse unknown ruler units")
def a17(c):
    for u in ("mm", "Millimeters", "furlongs"):
        msg = c.x_err("file.new", {"units": u})
        c.expect("unit" in msg.lower(), f"file.new units {u!r} is refused, naming units", msg)
    msg = c.x_err("file.savePreset", {"name": "Release harness preset", "units": "mm"})
    c.expect("unit" in msg.lower(), "file.savePreset with units 'mm' is refused", msg)
    presets = c.x("file.presets", {})
    c.expect(not any(isinstance(p, dict) and p.get("name") == "Release harness preset" for p in presets or []),
             "the refused preset is not saved")
    c.new_doc(units="millimeters")
    units = json.dumps(c.inspect().get("settings"))
    c.ev("settings with millimeters", units)
