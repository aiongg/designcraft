"""Check registry, the per-check context, and the run loop."""

import json
import os
import re
import time
import traceback

from .session import Lost, NeedsWindow, Refused, RemoteError

SECTIONS = [
    ("text", "Text and typography"),
    ("styles", "Styles"),
    ("tables", "Tables"),
    ("objects", "Frames, shapes and drawing"),
    ("images", "Images, links and placed files"),
    ("pages", "Pages, guides, layout and books"),
    ("colour", "Colour, swatches, transparency and effects"),
    ("output", "PDF export, printing and preflight"),
    ("files", "Opening, saving, import, export and data merge"),
    ("interface", "Interface: panels, workspaces, menus, dialogs and shortcuts"),
    ("automation", "Automation, scripting and the command line"),
    ("languages", "Languages, right-to-left text and accessibility"),
    ("platform", "Installing, updates and platforms"),
]
SECTION_KEYS = [k for k, _ in SECTIONS]

REGISTRY = []      # Check objects, in registration order
_IDS = set()


class Check:
    def __init__(self, cid, section, title, notes, items, kind, window, reason, fn):
        self.id, self.section, self.title = cid, section, title
        self.notes = notes if isinstance(notes, list) else [notes] if notes else []
        self.items = items or []
        self.kind = kind          # "auto" | "part" | "manual"
        self.window = window      # needs the app window (ui.* methods)
        self.reason = reason      # part/manual: what a person still has to do
        self.fn = fn


def _register(c):
    if c.id in _IDS:
        raise ValueError(f"duplicate check id {c.id}")
    if c.section not in SECTION_KEYS:
        raise ValueError(f"{c.id}: unknown section {c.section}")
    _IDS.add(c.id)
    REGISTRY.append(c)


def check(cid, section, title, notes=None, items=None, part=None, window=False):
    """Register a scripted check.

    notes:  the release-notes line(s) it covers (text without the PR links)
    items:  hand-checklist item numbers it matches
    part:   if only part of the line is scripted, what a person still has to check
    window: True if it needs the app window (ui.* methods); headless runs mark it blocked
    """
    def deco(fn):
        _register(Check(cid, section, title, notes, items, "part" if part else "auto",
                        window, part, fn))
        return fn
    return deco


def manual(cid, section, title, notes=None, items=None, reason=""):
    """Register a release-notes line that only a person can check."""
    _register(Check(cid, section, title, notes, items, "manual", False, reason, None))


# -- outcomes ---------------------------------------------------------------

class Fail(Exception):
    pass


class Blocked(Exception):
    pass


def _short(v, n=400):
    s = v if isinstance(v, str) else json.dumps(v, ensure_ascii=False, sort_keys=True)
    return s if len(s) <= n else s[:n] + f"… ({len(s)} chars)"


class Ctx:
    """What a check function gets. Every helper raises Blocked for harness-side
    problems (missing command, unknown parameter, no window) and Fail for app
    behaviour that differs from the pass condition."""

    def __init__(self, run, chk):
        self.run, self.chk = run, chk
        self.s = run.session
        self.evidence = []
        self.failures = []
        self.files = []

    # -- environment --------------------------------------------------------
    @property
    def headless(self):
        return self.s.mode == "headless"

    def need_window(self):
        if self.headless and not self.run.window_headless:
            raise Blocked("needs the app window (headless dry run)")

    def fx(self, name):
        """Path of a fixture file, built on first use (see fixtures.py)."""
        from . import fixtures
        try:
            p = fixtures.ensure(self.run, name)
        except (RemoteError, Lost, NeedsWindow) as e:
            raise Blocked(f"fixture {name} could not be made: {e}")
        if not p:
            raise Blocked(f"fixture {name} is missing")
        return p

    def out(self, name):
        d = os.path.join(self.run.out_dir, "files", self.chk.id)
        os.makedirs(d, exist_ok=True)
        p = os.path.join(d, name)
        self.files.append(p)
        return p

    def has_cmd(self, cid):
        return cid in self.run.commands

    def need_cmd(self, *ids):
        for cid in ids:
            if cid not in self.run.commands:
                raise Blocked(f"command {cid} is not in engine.commands")

    # -- calls --------------------------------------------------------------
    def canvas_xf(self, spread=0):
        """Spread -> canvas offset (dx, dy) as the canvas lays spreads out: stacked top to
        bottom 72 pt apart, spines at x = 0 (crates/tools/src/layout.rs). Unrotated views only."""
        spreads = self.inspect().get("spreads") or []
        y = 0.0
        for i, sp in enumerate(spreads):
            pages = sp.get("pages") or []
            bs = [p["bounds"] for p in pages]
            x0, y0 = min(b[0] for b in bs), min(b[1] for b in bs)
            x1, y1 = max(b[2] for b in bs), max(b[3] for b in bs)
            right = [p["bounds"][0] for p in pages if p.get("side") == "right"]
            if right:
                spine = right[0]
            elif pages and all(p.get("side") == "left" for p in pages):
                spine = x1
            else:
                spine = (x0 + x1) / 2
            if i == spread:
                return -spine, y - y0
            y += (y1 - y0) + 72.0
        raise Blocked(f"spread {spread} not in document.inspect")

    def _to_canvas(self, params):
        """ui.pointer takes canvas points; checks give spread points (optional `spread` per event)."""
        p = dict(params or {})
        cache = {}
        evs = []
        for e in p.get("events") or []:
            e = dict(e)
            sp = e.pop("spread", 0)
            if e.get("space") not in ("screen", "canvas"):
                if sp not in cache:
                    cache[sp] = self.canvas_xf(sp)
                dx, dy = cache[sp]
                e["x"], e["y"] = e["x"] + dx, e["y"] + dy
            if e.get("space") == "canvas":
                e.pop("space")
            evs.append(e)
        p["events"] = evs
        return p

    def call(self, method, params=None, timeout=120):
        if method == "ui.pointer":
            params = self._to_canvas(params)
        try:
            return self.s.call(method, params, timeout=timeout)
        except NeedsWindow as e:
            raise Blocked(str(e))
        except Refused as e:
            raise Blocked(f"harness refused: {e}")
        except RemoteError as e:
            msg = str(e)
            if _harness_error(msg):
                raise Blocked(f"{method}: {msg}")
            raise Fail(f"{method} failed: {msg}")

    def x(self, command, params=None, timeout=120):
        """Run an engine or UI command; a failure is a check failure."""
        if self.run.commands and command not in self.run.commands:
            raise Blocked(f"command {command} is not in engine.commands")
        try:
            return self.s.call("engine.execute", {"command": command, "params": params or {}},
                               timeout=timeout)
        except NeedsWindow as e:
            raise Blocked(str(e))
        except Refused as e:
            raise Blocked(f"harness refused: {e}")
        except RemoteError as e:
            msg = str(e)
            if _harness_error(msg):
                raise Blocked(f"{command}: {msg}")
            raise Fail(f"{command} {_short(params or {}, 200)} failed: {msg}")

    def x_err(self, command, params=None):
        """Run a command that must be refused; returns the error message."""
        if self.run.commands and command not in self.run.commands:
            raise Blocked(f"command {command} is not in engine.commands")
        try:
            r = self.s.call("engine.execute", {"command": command, "params": params or {}})
        except NeedsWindow as e:
            raise Blocked(str(e))
        except RemoteError as e:
            msg = str(e)
            if "unknown parameter" in msg:
                raise Blocked(f"{command}: {msg}")
            self.ev(f"{command} refused", msg)
            return msg
        raise Fail(f"{command} {_short(params or {}, 200)} succeeded but should be refused: {_short(r)}")

    def try_x(self, command, params=None):
        """Run a command; returns (result, None) or (None, error message)."""
        try:
            return self.x(command, params), None
        except Fail as e:
            return None, str(e)

    def ui(self, method, params=None, timeout=120):
        if method != "ui.pointer":
            self.need_window()
        return self.call(method, params, timeout)

    # -- document helpers ---------------------------------------------------
    def new_doc(self, **params):
        """A fresh document (file.new params in points). Closed after the check."""
        r = self.x("file.new", params)
        self.run.opened += 1
        return r

    def sample(self):
        """A fresh copy of the sample document."""
        r = self.x("file.newSample", {})
        self.run.opened += 1
        return r

    def inspect(self):
        return self.call("document.inspect")

    def frame(self, text="", rect=(36, 36, 300, 200), **extra):
        p = {"rect": list(rect), "content": "text"}
        if text:
            p["text"] = text
        p.update(extra)
        return self.x("frame.create", p)

    def select_text(self, story, anchor=0, focus=None):
        p = {"story": story, "anchor": anchor}
        if focus is not None:
            p["focus"] = focus
        return self.x("text.select", p)

    def select_all_text(self, story):
        st = self.story(story)
        n = st.get("length", len(st.get("text", "").encode()))
        return self.select_text(story, 0, n)

    def select(self, ids):
        return self.x("selection.set", {"ids": list(ids)})

    def attrs(self):
        return self.x("type.selectionAttrs", {})

    def story(self, story):
        return self.x("story.get", {"story": story})

    def item(self, iid, doc=None):
        doc = doc or self.inspect()
        for it in iter_items(doc):
            if it.get("id") == iid:
                return it
        raise Fail(f"item {iid} not in document.inspect")

    def shot(self, name):
        """Window screenshot as evidence (app only; headless renders the first page)."""
        path = self.out(name if name.endswith(".png") else name + ".png")
        try:
            if self.headless:
                self.s.call("ui.render", {"page": 0, "path": path})
            else:
                self.s.call("ui.screenshot", {"path": path}, timeout=60)
            self.ev("screenshot", path)
        except Exception as e:  # evidence only; never decides a result
            self.ev("screenshot failed", str(e))
        return path

    def render(self, name, page=0, scale=None):
        path = self.out(name if name.endswith(".png") else name + ".png")
        p = {"page": page, "path": path}
        if scale:
            p["scale"] = scale
        self.call("ui.render", p)
        if not os.path.exists(path):
            raise Fail(f"ui.render wrote no file at {path}")
        return path

    def ink(self, name, region_pt=None, page=0, scale=2, threshold=128):
        """Render a page; the dark-pixel box (in page points) inside region_pt, or None."""
        from .fixtures import ink_bbox
        path = self.render(name, page=page, scale=scale)
        reg = None if region_pt is None else tuple(v * scale for v in region_pt)
        bb = ink_bbox(path, threshold, reg)
        return None if bb is None else tuple(round(v / scale, 2) for v in bb)

    def same_image(self, a, b):
        with open(a, "rb") as fa, open(b, "rb") as fb:
            return fa.read() == fb.read()

    # -- results ------------------------------------------------------------
    def ev(self, label, value=None):
        self.evidence.append(f"{label}: {_short(value)}" if value is not None else label)

    def expect(self, cond, what, value=None):
        """Record a pass condition. All failed conditions are reported, not just the first."""
        if value is not None:
            self.ev(what, value)
        if not cond:
            self.failures.append(what if value is None else f"{what} (got {_short(value, 200)})")
        return bool(cond)

    def eq(self, got, want, what):
        return self.expect(got == want, f"{what} == {_short(want, 80)}", got)

    def near(self, got, want, tol, what):
        ok = isinstance(got, (int, float)) and abs(got - want) <= tol
        return self.expect(ok, f"{what} ≈ {want} ±{tol}", got)

    def blocked(self, reason):
        raise Blocked(reason)

    def fail(self, reason):
        raise Fail(reason)


def _harness_error(msg):
    m = msg.lower()
    return ("unknown parameter" in m or "unknown command" in m or "unknown argument" in m
            or "missing parameter" in m or "invalid type" in m or "missing field" in m
            or "invalid parameters" in m or "unknown argument" in m)


def iter_items(doc):
    """Every item in document.inspect, parents included, children flattened."""
    def walk(items):
        for it in items or []:
            yield it
            yield from walk(it.get("children") or it.get("items"))
    for sp in doc.get("spreads", []) or []:
        yield from walk(sp.get("items"))
    for sp in doc.get("parents", []) or []:
        yield from walk(sp.get("items"))
    yield from walk(doc.get("items"))


def find_key(obj, key):
    """First value of `key` anywhere in a nested JSON value (for shape-tolerant reads)."""
    if isinstance(obj, dict):
        if key in obj:
            return obj[key]
        for v in obj.values():
            r = find_key(v, key)
            if r is not None:
                return r
    elif isinstance(obj, list):
        for v in obj:
            r = find_key(v, key)
            if r is not None:
                return r
    return None


# -- run loop ---------------------------------------------------------------

class Run:
    def __init__(self, session, out_dir, fx_dir, restart=None):
        self.session = session
        self.out_dir, self.fx_dir = out_dir, fx_dir
        self.restart = restart          # callable returning a new session, or None
        self.commands = {}
        self.opened = 0
        self.results = []
        self.window_headless = False   # debugging: try window checks headless (ui.pointer/key map to MCP tools)

    def load_commands(self):
        try:
            cmds = self.session.call("engine.commands")
        except Exception as e:
            print(f"warning: engine.commands failed: {e}")
            return
        if isinstance(cmds, dict):
            cmds = cmds.get("commands", cmds)
        self.commands = {c["id"]: c for c in cmds if isinstance(c, dict) and "id" in c}
        with open(os.path.join(self.out_dir, "commands.json"), "w") as f:
            json.dump(cmds, f, indent=1, ensure_ascii=False)

    def close_docs(self):
        """Close what the last check opened so documents don't pile up."""
        n, self.opened = self.opened, 0
        if not n or "file.close" not in self.commands:
            return
        for _ in range(n):
            try:
                self.session.call("engine.execute", {"command": "file.close", "params": {}}, timeout=30)
            except Exception:
                break

    def run_check(self, chk):
        if chk.kind == "manual":
            return self._record(chk, "manual", chk.reason, [], [], 0)
        if chk.window and self.session is not None and self.session.mode == "headless" and not self.window_headless:
            return self._record(chk, "blocked", "needs the app window (headless dry run)", [], [], 0)
        c = Ctx(self, chk)
        t0 = time.time()
        status, detail = "pass", ""
        try:
            chk.fn(c)
            if c.failures:
                status, detail = "fail", "; ".join(c.failures)
        except Fail as e:
            status = "fail"
            detail = "; ".join(c.failures + [str(e)])
        except Blocked as e:
            # A recorded failure outranks a later block: the behaviour already differed.
            if c.failures:
                status, detail = "fail", "; ".join(c.failures) + f" (then blocked: {e})"
            else:
                status, detail = "blocked", str(e)
        except Lost as e:
            status, detail = "fail", f"app stopped answering during the check: {e}"
            self._recover()
        except Exception as e:
            status = "blocked"
            detail = f"harness error: {type(e).__name__}: {e}"
            c.ev("traceback", traceback.format_exc(limit=3))
        if status == "pass" and not c.evidence:
            status, detail = "blocked", "harness error: check recorded no evidence"
        self.close_docs()
        return self._record(chk, status, detail, c.evidence, c.files, time.time() - t0)

    def _recover(self):
        if not self.restart:
            return
        print("  app lost; restarting it")
        try:
            self.session = self.restart()
            self.opened = 0
        except Exception as e:
            print(f"  restart failed: {e}")

    def _record(self, chk, status, detail, evidence, files, secs):
        if status in ("pass", "fail") and self.session is not None:
            evidence = [f"ran: {self.session.mode}"] + list(evidence)
        r = {"id": chk.id, "section": chk.section, "title": chk.title, "kind": chk.kind,
             "status": status, "detail": detail, "evidence": evidence,
             "files": [f for f in files if os.path.exists(f)], "seconds": round(secs, 2),
             "notes": chk.notes, "items": chk.items, "manualPart": chk.reason if chk.kind == "part" else ""}
        self.results.append(r)
        mark = {"pass": "PASS", "fail": "FAIL", "blocked": "BLOCKED", "manual": "manual"}[status]
        print(f"{chk.id:8} {mark:7} {chk.title}" + (f" — {detail[:160]}" if detail and status != "pass" else ""))
        return r


def write_report(run, path_md, meta):
    res = run.results
    count = {s: sum(1 for r in res if r["status"] == s) for s in ("pass", "fail", "blocked", "manual")}
    lines = [f"# DesignCraft v0.23 release harness report", ""]
    for k, v in meta.items():
        lines.append(f"- {k}: {v}")
    lines += ["", f"**{count['pass']} pass, {count['fail']} fail, {count['blocked']} blocked, "
              f"{count['manual']} manual** ({len(res)} checks)", ""]
    fails = [r for r in res if r["status"] == "fail"]
    if fails:
        lines += ["## Failures", ""]
        for r in fails:
            lines.append(f"- **{r['id']}** {r['title']}: {r['detail']}")
        lines.append("")
    blocked = [r for r in res if r["status"] == "blocked"]
    if blocked:
        lines += ["## Blocked", ""]
        for r in blocked:
            lines.append(f"- **{r['id']}** {r['title']}: {r['detail']}")
        lines.append("")
    names = dict(SECTIONS)
    for key in SECTION_KEYS:
        sec = [r for r in res if r["section"] == key]
        if not sec:
            continue
        lines += [f"## {names[key]}", ""]
        for r in sec:
            items = f" (items {', '.join(map(str, r['items']))})" if r["items"] else ""
            lines.append(f"### {r['id']} {r['status'].upper()}: {r['title']}{items}")
            if r["detail"]:
                lines.append(f"- {r['detail']}")
            if r["manualPart"]:
                lines.append(f"- By hand: {r['manualPart']}")
            for e in r["evidence"]:
                lines.append(f"- {e}")
            for f in r["files"]:
                lines.append(f"- file: {os.path.relpath(f, os.path.dirname(path_md))}")
            lines.append("")
    with open(path_md, "w") as f:
        f.write("\n".join(lines))
    write_review(res, os.path.join(os.path.dirname(path_md), "review"))
    with open(os.path.splitext(path_md)[0] + ".json", "w") as f:
        json.dump({"meta": meta, "counts": count, "results": res}, f, indent=1, ensure_ascii=False)
    return count


def write_review(res, folder):
    """Copy each part check's images into one folder, named <check id>-<file>, with an
    index.md saying what a person should look for."""
    import shutil
    rows = []
    for r in res:
        if r["kind"] != "part" or r["status"] not in ("pass", "fail"):
            continue
        imgs = [f for f in r["files"] if f.lower().endswith((".png", ".jpg", ".jpeg", ".pdf"))]
        names = []
        for f in imgs:
            os.makedirs(folder, exist_ok=True)
            name = f"{r['id']}-{os.path.basename(f)}"
            shutil.copyfile(f, os.path.join(folder, name))
            names.append(name)
        rows.append((r, names))
    if not rows:
        return
    os.makedirs(folder, exist_ok=True)
    lines = ["# Images to look at", "",
             "One entry per scripted check that leaves something for a person. Files are in this folder.", ""]
    for r, names in rows:
        lines.append(f"## {r['id']} ({r['status']}): {r['title']}")
        if r["notes"]:
            lines.append(f"- Release notes: {' | '.join(r['notes'])}")
        lines.append(f"- Look for: {r['manualPart']}")
        lines.append(f"- Files: {', '.join(names) if names else 'none (check by hand in the app)'}")
        lines.append("")
    with open(os.path.join(folder, "index.md"), "w") as f:
        f.write("\n".join(lines))


# -- coverage ---------------------------------------------------------------

_LINK = re.compile(r"\s*\((?:\[#\d+\]\([^)]*\)(?:,\s*)?)+\)")


def notes_bullets(path):
    """(section key, bullet text, line number) for every release-notes bullet."""
    raw, key = [], None
    titles = {t: k for k, t in SECTIONS}
    with open(path) as f:
        for n, line in enumerate(f, 1):
            if line.startswith("## "):
                key = titles.get(line[3:].strip())
                continue
            m = re.match(r"(\s*)- (.*)", line)
            if key and m:
                raw.append((key, len(m.group(1)), "](" in m.group(2),
                            _LINK.sub("", m.group(2)).strip(), n))
    out = []
    for i, (key, indent, linked, text, n) in enumerate(raw):
        nxt = raw[i + 1] if i + 1 < len(raw) else None
        # A bullet with no PR link whose children follow is a group heading, not a feature.
        if not linked and nxt and nxt[0] == key and nxt[1] > indent:
            continue
        out.append((key, text, n))
    return out


def _norm(s):
    return re.sub(r"[^a-z0-9]+", " ", s.lower()).strip()


def write_coverage(path_md, notes_path=None):
    names = dict(SECTIONS)
    by_note = {}
    for c in REGISTRY:
        for n in c.notes:
            by_note.setdefault(_norm(n), []).append(c)
    bullets = notes_bullets(notes_path) if notes_path else []
    kinds = {"auto": 0, "part": 0, "manual": 0}
    for c in REGISTRY:
        kinds[c.kind] += 1
    lines = ["# v0.23 release harness: coverage", "",
             "Each release-notes line, the check that covers it, and how: auto (scripted pass/fail), "
             "part (scripted, with a part left for a person), manual (a person only, with the reason).",
             "Generated by `python3 release-harness/run.py --coverage`.", "",
             f"Checks: {len(REGISTRY)} ({kinds['auto']} auto, {kinds['part']} part, {kinds['manual']} manual).", ""]
    unmapped = []
    matched_checks = set()
    if bullets:
        covered = sum(1 for _, b, _ in bullets if _norm(b) in by_note)
        lines.append(f"Release-notes lines: {len(bullets)}, {covered} with a check or a manual entry.")
        lines.append("")
    for key in SECTION_KEYS:
        sec_b = [(b, n) for k, b, n in bullets if k == key]
        sec_c = [c for c in REGISTRY if c.section == key]
        if not sec_b and not sec_c:
            continue
        lines += [f"## {names[key]}", ""]
        for b, n in sec_b:
            cs = by_note.get(_norm(b), [])
            if not cs:
                lines.append(f"- {b} — **no check yet**")
                unmapped.append((key, b, n))
                continue
            for c in cs:
                matched_checks.add(c.id)
            desc = "; ".join(_cov_desc(c) for c in cs)
            lines.append(f"- {b} — {desc}")
        extra = [c for c in sec_c if c.id not in matched_checks]
        if extra:
            lines += ["", "Checks whose notes line is not in the release notes (line changed or removed):", ""]
            for c in extra:
                lines.append(f"- {_cov_desc(c)}: {c.title} (notes: {' | '.join(c.notes) or '-'})")
        lines.append("")
    with open(path_md, "w") as f:
        f.write("\n".join(lines))
    return unmapped


def _cov_desc(c):
    s = f"{c.id} {c.kind}"
    if c.items:
        s += f" (items {', '.join(map(str, c.items))})"
    if c.kind != "auto" and c.reason:
        s += f": {c.reason}"
    if c.window:
        s += " [window]"
    return s
