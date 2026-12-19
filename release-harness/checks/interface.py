"""Interface: panels, workspaces, menus, dialogs and shortcuts.

Most checks here drive the window through the control channel (window=True): ui.menu.list,
ui.menu.invoke, ui.docking, ui.inspect, ui.click/ui.key/ui.text and the window.* UI commands.
Under --control dialogs stay inside the main window, so checks about OS dialog windows are manual.
Theme commands always carry scope "app" and put DesignCraft's own choice back afterwards.
"""

import json
import time

from harness.runner import check, manual, find_key
from .common import iter_items

SEC = "interface"
LOREM = "Lorem ipsum dolor sit amet, consectetur adipiscing elit, sed do eiusmod tempor. " * 6


# -- helpers ------------------------------------------------------------------------

def doc1(c, **kw):
    p = {"facingPages": False}
    p.update(kw)
    return c.new_doc(**p)


def settle(s=0.8):
    """Control input is queued across native frames; give the window a few frames."""
    time.sleep(s)


def menu_entries(c):
    """Every menu entry as (path, kind, id, label, params). `path` is the tuple of menu
    titles above the entry. Labels missing from the menu table come from engine.commands."""
    tree = c.ui("ui.menu.list")
    out = []
    for top in tree or []:
        name, entries = (top[0], top[1]) if isinstance(top, list) else (top.get("menu"), top.get("entries"))
        stack = [name]
        for e in entries or []:
            if e.startswith(">"):
                stack.append(e[1:])
            elif e == "<":
                stack.pop()
            elif e.startswith(("cmd:", "ui:")):
                kind, rest = e.split(":", 1)
                parts = rest.split("|", 2)
                cid = parts[0]
                label = parts[1] if len(parts) > 1 else (c.run.commands.get(cid) or {}).get("label")
                params = json.loads(parts[2]) if len(parts) > 2 else None
                out.append((tuple(stack), kind, cid, label, params))
    return out


def find_entry(entries, path, label):
    """The entry whose menu path starts with `path` and whose label is `label` (… ignored)."""
    want = label.rstrip("…").strip().lower()
    for e in entries:
        if e[0][:len(path)] == tuple(path) and str(e[3] or "").rstrip("…").strip().lower() == want:
            return e
    return None


def invoke(c, entry):
    _, _, cid, _, params = entry
    req = {"command": cid}
    if params is not None:
        req["params"] = params
    return c.ui("ui.menu.invoke", req)


def docking(c):
    return c.ui("ui.docking")


def _walk(v):
    if isinstance(v, dict):
        yield v
        for x in v.values():
            yield from _walk(x)
    elif isinstance(v, list):
        for x in v:
            yield from _walk(x)


def columns(dock):
    """Dock columns of the layout: dicts with `groups`."""
    return [d for d in _walk(dock.get("layout")) if isinstance(d.get("groups"), list)]


def shown_panels(dock):
    """Panels in any group of the layout or a floating window, minus the hidden ones."""
    hidden = set(dock.get("hidden") or [])
    seen = set()
    for d in _walk(dock.get("layout")):
        if isinstance(d.get("panels"), list):
            seen.update(p for p in d["panels"] if isinstance(p, str))
    return seen - hidden


def ui_state(c):
    return c.ui("ui.inspect")


def ui_field(ins, *names):
    u = ins.get("ui") or {}
    for n in names:
        v = find_key(u, n)
        if v is not None:
            return v
    return None


class OwnTheme:
    """Saves DesignCraft's own theme choice (scope app) and puts it back."""

    def __init__(self, c):
        self.c = c
        self.before = c.x("window.appearance")

    def restore(self):
        c, app = self.c, (self.before or {}).get("app")
        c.try_x("window.theme", {"theme": None, "scope": "app"})
        if not app:
            return
        for slot in ("light", "dark"):
            t = app.get("theme" + slot.capitalize())
            if t:
                c.try_x("window.theme", {"theme": t, "slot": slot, "scope": "app"})
        if app.get("mode"):
            c.try_x("window.appearanceMode", {"mode": app["mode"], "scope": "app"})
        if app.get("contrast"):
            c.try_x("window.contrast", {"contrast": app["contrast"], "scope": "app"})
        if app.get("motion"):
            c.try_x("window.motion", {"motion": app["motion"], "scope": "app"})


# -- workspaces ---------------------------------------------------------------------

@check("U01", SEC, "A workspace keeps its own panel layout until reset", window=True,
       notes="Each keeps its own panel layout until reset")
def u01(c):
    start = ui_field(ui_state(c), "workspace")
    c.x("window.workspace", {"name": "Typography"})
    c.x("window.workspace.reset", {})
    settle()
    c.expect("pages" in shown_panels(docking(c)), "Pages shows in Typography after reset")
    c.x("window.panel.close", {"panel": "pages"})
    settle()
    d1 = docking(c)
    c.expect("pages" not in shown_panels(d1), "Pages closed")
    c.expect(d1.get("customized") is True, "layout marked customized", d1.get("customized"))
    c.x("window.workspace", {"name": "Advanced"})
    settle()
    c.expect("pages" in shown_panels(docking(c)), "Advanced keeps its own layout (Pages shows there)")
    c.x("window.workspace", {"name": "Typography"})
    settle()
    d2 = docking(c)
    c.expect("pages" not in shown_panels(d2), "back in Typography, Pages is still closed")
    c.expect(d2.get("layout") == d1.get("layout"), "Typography's layout is the one it was left with")
    c.x("window.workspace.reset", {})
    settle()
    d3 = docking(c)
    c.expect("pages" in shown_panels(d3), "Reset brings Pages back")
    c.expect(d3.get("customized") is False, "after reset the layout is the default", d3.get("customized"))
    if start:
        c.try_x("window.workspace", {"name": start})


@check("U02", SEC, "Properties, Pages and Layers open in one column in each built-in workspace", window=True,
       notes="Properties, Pages and Layers open in one column")
def u02(c):
    start = ui_field(ui_state(c), "workspace")
    try:
        for ws in ("Essentials", "Typography", "Advanced", "Book"):
            c.x("window.workspace", {"name": ws})
            c.x("window.workspace.reset", {})
            settle()
            d = docking(c)
            hit = []
            for col in columns(d):
                ps = set()
                for g in col["groups"]:
                    ps.update(g.get("panels") or [])
                if {"properties", "pages", "layers"} <= ps and not col.get("iconic"):
                    hit.append([g.get("panels") for g in col["groups"]])
            c.expect(bool(hit), f"{ws}: an open column holds Properties, Pages and Layers", hit or [
                [g.get("panels") for g in col["groups"]] for col in columns(d)])
    finally:
        if start:
            c.try_x("window.workspace", {"name": start})


@check("U03", SEC, "Properties group above a separate, shorter Layers group", window=True,
       notes="Properties panel is half as tall",
       part="look at the screenshot: the Properties group takes about half the column, Layers the rest")
def u03(c):
    c.x("window.workspace", {"name": "Essentials"})
    c.x("window.workspace.reset", {})
    settle()
    d = docking(c)
    for col in columns(d):
        gs = [g.get("panels") or [] for g in col["groups"]]
        if any("properties" in g for g in gs):
            c.ev("column groups", col["groups"])
            pi = next(i for i, g in enumerate(gs) if "properties" in g)
            li = next((i for i, g in enumerate(gs) if "layers" in g), None)
            c.expect(li is not None and li > pi, "Layers is a group of its own below Properties", gs)
            break
    else:
        c.fail("no column holds Properties")
    c.shot("properties-column")


@check("U04", SEC, "History lists every undo state", notes="History panel lists every undo state",
       part="Window › History shows the same list")
def u04(c):
    doc1(c)
    c.frame("one", rect=(36, 36, 200, 100))
    f = c.frame("two", rect=(36, 136, 200, 200))
    c.select([f["id"]])
    c.x("object.textFrameOptions", {"inset": 6})
    h = c.x("document.history")
    st = c.x("document.history.states")
    states = st.get("states") or []
    undo = h.get("undo") or []
    c.ev("undo", undo)
    c.ev("states", [s.get("label") for s in states])
    c.expect(len(undo) >= 3, "three actions are on the undo list", len(undo))
    c.eq([s.get("label") for s in states if s.get("kind") != "new"], undo, "one state per undo step, in order")
    c.x("edit.undo", {})
    st2 = c.x("document.history.states")
    s2 = st2.get("states") or []
    c.expect(len(s2) == len(states), "undo keeps the state in the list", len(s2))
    c.expect(bool(s2) and s2[-1].get("future") is True, "the undone state is marked as a redo state", s2[-1:] or None)


manual("U05", SEC, "Dialogs in their own OS windows", notes="Dialogs open in their own windows, movable to a second display",
       reason="under --control dialogs stay inside the main window; open Type › Paragraph Styles › New… and drag the dialog to a second display")


# -- Control bar ------------------------------------------------------------------------

@check("U06", SEC, "Text frame gutter, inset and auto-size change the frame",
       notes="Sets gutter, inset spacing and auto-sizing", items=[27, 28, 29])
def u06(c):
    doc1(c)
    r = (36, 36, 336, 236)
    f = c.frame(LOREM, rect=r)
    c.select([f["id"]])
    c.x("object.textFrameOptions", {"columns": 2, "gutter": 12})
    g12 = c.render("gutter12")
    c.x("object.textFrameOptions", {"gutter": 60})
    g60 = c.render("gutter60")
    c.expect(not c.same_image(g12, g60), "a wider gutter changes the columns")
    c.x("object.textFrameOptions", {"columns": 1, "gutter": 12, "inset": 0})
    a = c.ink("inset0", r)
    c.x("object.textFrameOptions", {"inset": 30})
    b = c.ink("inset30", r)
    c.ev("ink box inset 0 / 30", [a, b])
    c.expect(a and b and b[0] - a[0] >= 20, "inset 30 moves the text right by about 30 pt")
    c.x("object.textFrameOptions", {"inset": 0, "autoSize": "heightOnly"})
    h0 = c.item(f["id"])["bounds"]
    n = c.story(f["story"])["length"]
    c.select_text(f["story"], n)
    c.x("text.insert", {"text": " " + LOREM * 2})
    h1 = c.item(f["id"])["bounds"]
    c.ev("bounds before/after more text", [h0, h1])
    c.expect(h1[3] - h1[1] > h0[3] - h0[1], "Height Only grows the frame with the text")
    c.eq(round(h1[2] - h1[0], 2), round(h0[2] - h0[0], 2), "width stays")


@check("U07", SEC, "Control bar shows text frame and vertical justification controls", window=True, items=[26],
       notes=["Sets gutter, inset spacing and auto-sizing", "Shows Top, Center, Bottom and Justify buttons"],
       part="look at the screenshot: Columns over Gutter, Inset Spacing over Auto-Sizing, and the Top, Center, Bottom and Justify buttons")
def u07(c):
    doc1(c)
    f = c.frame(LOREM, rect=(36, 36, 336, 236))
    c.ui("ui.tool.select", {"tool": "selection"})
    c.select([f["id"]])
    c.ui("ui.set", {"controlBar": True})
    settle()
    ins = ui_state(c)
    c.expect(ui_field(ins, "controlBar", "control_bar") is not False, "Control bar on", ui_field(ins, "controlBar", "control_bar"))
    c.shot("control-bar")


@check("U08", SEC, "Vertical justification Top, Center, Bottom, Justify", items=[],
       notes="Shows Top, Center, Bottom and Justify buttons")
def u08(c):
    doc1(c)
    r = (36, 36, 336, 536)
    f = c.frame("Alpha\nOmega", rect=r)
    c.select([f["id"]])
    boxes = {}
    for vj in ("top", "center", "bottom", "justify"):
        c.x("object.textFrameOptions", {"verticalJustification": vj})
        boxes[vj] = c.ink("vj-" + vj, r)
    c.ev("ink boxes", boxes)
    if not all(boxes.values()):
        c.fail("a render had no text ink")
    c.expect(boxes["top"][1] < boxes["center"][1] < boxes["bottom"][1], "top < center < bottom")
    hj = boxes["justify"][3] - boxes["justify"][1]
    ht = boxes["top"][3] - boxes["top"][1]
    c.expect(hj > ht * 2, "Justify spreads the paragraphs over the frame", [ht, hj])


# -- Special Characters panel ---------------------------------------------------------

@check("U09", SEC, "Window › Type & Tables › Special Characters opens the panel", window=True, items=[12],
       notes="Window > Type & Tables > Special Characters panel")
def u09(c):
    e = find_entry(menu_entries(c), ("Window", "Type & Tables"), "Special Characters")
    c.expect(e is not None, "menu entry Window › Type & Tables › Special Characters", e)
    if not e:
        return
    invoke(c, e)
    settle()
    d = docking(c)
    c.expect("specialCharacters" in shown_panels(d) or d.get("flyout") == "specialCharacters",
             "Special Characters panel shows", sorted(shown_panels(d)))


@check("U10", SEC, "Special Characters list shows names and code points", window=True, items=[12],
       notes="Lists characters with names and code points",
       part="look at the screenshot: three sections, each row with a name and a U+ code point")
def u10(c):
    c.x("window.specialCharactersView", {"view": "list"})
    c.x("window.panel.activate", {"panel": "specialCharacters"})
    settle()
    c.expect("specialCharacters" in shown_panels(docking(c)) or docking(c).get("flyout") == "specialCharacters",
             "panel shows")
    c.shot("special-characters-list")


@check("U11", SEC, "Special Characters list or grid view", window=True, items=[12],
       notes="List or grid view")
def u11(c):
    c.x("window.specialCharactersView", {"view": "grid"})
    g = ui_field(ui_state(c), "specialCharactersGrid", "special_characters_grid")
    c.x("window.specialCharactersView", {"view": "list"})
    l = ui_field(ui_state(c), "specialCharactersGrid", "special_characters_grid")
    c.ev("grid flag after grid / list", [g, l])
    if g is None:
        c.blocked("ui.inspect ui has no special characters view flag")
    c.expect(g is True and l is False, "the view follows the command")
    c.x_err("window.specialCharactersView", {"view": "tiles"})


manual("U12", SEC, "Special Characters panel inserts the character", notes="Inserts the character", items=[13],
       reason="panel rows have no hit rects in ui.inspect; caret in text, double-click Em Space in the panel (checklist 13)")


# -- Shared Craft look ------------------------------------------------------------------

manual("U13", SEC, "Interface colours come from the suite themes",
       notes="Colours come from Craft suite themes", reason="covered by the owner's Preferences › Appearance hand check (owner decision: no theme changes from the harness)")


def u13(c):  # not registered: needs --allow-theme, which the owner ruled out
    own = OwnTheme(c)
    try:
        a = own.before
        themes = a.get("themes") or []
        ids = [t.get("id") for t in themes]
        c.ev("themes", ids)
        c.expect(len(ids) >= 2, "the suite offers several themes")
        c.expect((a.get("shown") or {}).get("theme") in ids, "the theme shown is a suite theme", a.get("shown"))
        other = next((t for t in themes if t.get("id") != (a.get("shown") or {}).get("theme")
                      and "dark" in (t.get("variants") or [])), None)
        if not other:
            c.blocked("no second theme with a dark variant to pick")
        c.x("window.theme", {"theme": other["id"], "slot": "dark", "mode": "dark", "scope": "app"})
        settle()
        b = c.x("window.appearance")
        c.eq((b.get("shown") or {}).get("theme"), other["id"], "picked theme shows")
        c.eq(b.get("suite"), a.get("suite"), "the suite's choice is untouched")
        c.shot("theme-picked")
    finally:
        own.restore()


manual("U14", SEC, "Whole UI on the Craft UI framework", notes="Everything uses the Craft UI framework",
       reason="a code-structure change; look over the panels and dialogs for any that look out of place")


manual("U15", SEC, "Preferences › Appearance: DesignCraft's own choice over the suite's",
       notes=["Preferences › Appearance, shared with every Craft app", "Apply to DesignCraft or All Apps"], reason="covered by the owner's Preferences › Appearance hand check (owner decision: no theme changes from the harness)")


def u15(c):  # not registered: needs --allow-theme, which the owner ruled out
    own = OwnTheme(c)
    try:
        a = own.before
        for k in ("suite", "app", "applies", "shown", "themes"):
            c.expect(k in a, f"window.appearance reports {k}")
        mode = (a.get("shown") or {}).get("mode")
        flip = "light" if mode == "dark" else "dark"
        c.x("window.appearanceMode", {"mode": flip, "scope": "app"})
        b = c.x("window.appearance")
        c.eq(b.get("applies"), "app", "DesignCraft's own choice applies")
        c.eq((b.get("shown") or {}).get("mode"), flip, "mode shown")
        c.eq(b.get("suite"), a.get("suite"), "the suite's choice is untouched")
        c.x("window.theme", {"theme": None, "scope": "app"})
        d = c.x("window.appearance")
        c.eq(d.get("applies"), "suite", "clearing the own choice follows the suite again")
    finally:
        own.restore()


@check("U16", SEC, "Theme list", window=True, notes="Theme list with Import Theme",
       part="Preferences › Interface › Appearance shows the theme list and an Import Theme button")
def u16(c):
    themes = c.x("window.appearance").get("themes") or []
    c.ev("themes", [(t.get("id"), t.get("source")) for t in themes])
    c.expect(len(themes) >= 2 and all(t.get("id") and t.get("name") for t in themes),
             "every theme has an id and a name")


manual("U17", SEC, "Size and UI Font Size in dialogs and panels", notes="Size and UI Font Size apply to dialogs and panels",
       reason="Size is a suite setting the test instance shares with the owner's apps; change it by hand and look at a dialog and a panel")


manual("U18", SEC, "An Appearance menu pick changes DesignCraft only",
       notes="Appearance menu picks change DesignCraft only", reason="covered by the owner's Preferences › Appearance hand check (owner decision: no theme changes from the harness)")


def u18(c):  # not registered: needs --allow-theme, which the owner ruled out
    own = OwnTheme(c)
    try:
        a = own.before
        cur = (a.get("shown") or {}).get("theme")
        t = next((t for t in a.get("themes") or [] if t.get("id") != cur and "light" in (t.get("variants") or [])), None)
        if not t:
            c.blocked("no other theme with a light variant")
        c.x("window.theme", {"theme": t["id"], "slot": "light", "mode": "light", "scope": "app"})
        b = c.x("window.appearance")
        c.eq(b.get("applies"), "app", "the pick is DesignCraft's own")
        c.eq(b.get("suite"), a.get("suite"), "the suite's choice is untouched")
    finally:
        own.restore()


# -- Quick Apply ------------------------------------------------------------------------

@check("U19", SEC, "Quick Apply applies a style; recent first, icons, table and cell styles", window=True,
       notes=["Quick Apply", "Recent picks at the top", "An icon for each item type", "Lists table and cell styles"],
       part="look at the screenshots: RH Para at the top of the empty list, an icon on each row, RH Table and RH Cell listed for 'RH'")
def u19(c):
    doc1(c)
    for kind, name in (("paragraph", "RH Para"), ("table", "RH Table"), ("cell", "RH Cell")):
        c.try_x(f"style.{kind}.create", {"name": name})
    styles = c.x("style.list")
    c.ev("styles", {k: styles.get(k) for k in ("paragraph", "table", "cell")})
    c.x("window.quickApplyTypes", {"types": ["paragraphStyles", "characterStyles", "objectStyles",
                                             "tableStyles", "cellStyles", "commands"]})
    f = c.frame("quick apply", rect=(36, 36, 300, 120))
    c.select_text(f["story"], 0, 5)
    c.ui("ui.menu.invoke", {"command": "app.palette"})
    settle()
    c.ui("ui.text", {"text": "RH Para"})
    settle()
    c.ui("ui.key", {"key": "Enter"})
    settle()
    c.select_text(f["story"], 0, 5)
    c.eq(c.attrs().get("paragraphStyle"), "RH Para", "Quick Apply applied the paragraph style")
    c.ui("ui.menu.invoke", {"command": "app.palette"})
    settle()
    c.shot("quick-apply-recent")
    c.ui("ui.text", {"text": "RH"})
    settle()
    c.shot("quick-apply-rh")
    c.ui("ui.key", {"key": "Escape"})


@check("U20", SEC, "Edit › Quick Apply Options chooses the listed kinds", window=True,
       notes="Choose which item types to list (Edit › Quick Apply Options)")
def u20(c):
    es = menu_entries(c)
    opts = [e for e in es if e[0][:2] == ("Edit", "Quick Apply Options")]
    c.ev("menu entries", [(e[3], e[4]) for e in opts])
    c.expect(len(opts) == 6, "six kinds in Edit › Quick Apply Options")
    try:
        r = c.x("window.quickApplyTypes", {"types": ["tableStyles", "cellStyles"]})
        c.eq(sorted(r.get("types") or []), ["cellStyles", "tableStyles"], "only the chosen kinds listed")
        r = c.x("window.quickApplyTypes", {"type": "commands", "on": True})
        c.expect("commands" in (r.get("types") or []), "a kind toggles on", r)
        c.x_err("window.quickApplyTypes", {"types": []})
    finally:
        c.try_x("window.quickApplyTypes", {"types": ["paragraphStyles", "characterStyles", "objectStyles",
                                                     "tableStyles", "cellStyles", "commands"]})


manual("U21", SEC, "Preferences › Quick Apply page",
       notes="The list choices move to their own Preferences › Quick Apply page",
       reason="Preferences layout; open Preferences and find the Quick Apply page after UI Scaling")


manual("U22", SEC, "Copy and paste between Craft apps", notes=["Copy and paste between Craft apps", "Objects, gradients, images, text and tables"],
       reason="needs a second Craft app and the system clipboard, which the test instance shares with the owner; copy each kind from VectorCraft and paste here, and back")


manual("U23", SEC, "SVG icons sharp at every scale", notes="One set of SVG icons, sharp at every scale",
       reason="visual; look at the Tools panel and panel icons at UI Size 100% and 200%")
manual("U24", SEC, "Pathfinder, Object Styles, Gradient icons", notes="Own icons for Pathfinder, Object Styles and Gradient",
       reason="visual; iconic dock column of the Advanced workspace")
manual("U25", SEC, "Links icon", notes="Links icon redrawn", reason="visual; two linked chain links in the Links panel tab")
manual("U26", SEC, "Window state remembered", notes="Window size, position and full-screen state are remembered", items=[173],
       reason="needs quitting and relaunching the app at OS window level (checklist 173)")
manual("U27", SEC, "Status bar zoom field", notes="Status bar zoom is an editable field with presets",
       reason="the status bar field has no hit rect in ui.inspect; type 150 and pick a preset by hand")
manual("U28", SEC, "Double-click Zoom and Hand tools", notes="Double-click Zoom tool for actual size, Hand tool to fit spread",
       reason="Tools panel buttons have no hit rects in ui.inspect; double-click each by hand")


@check("U29", SEC, "An object leaves its group (what a Layers drop runs)",
       notes="Layers: drag an object out of a group",
       part="drag a group member above its group in the Layers panel")
def u29(c):
    doc1(c)
    a = c.x("frame.create", {"rect": [36, 36, 100, 100], "content": "unassigned"})["id"]
    b = c.x("frame.create", {"rect": [136, 36, 200, 100], "content": "unassigned"})["id"]
    g = c.x("object.group", {"ids": [a, b]})["id"]
    z = c.x("frame.create", {"rect": [36, 300, 100, 360], "content": "unassigned"})["id"]  # frontmost
    before = c.item(b)["bounds"]
    c.x("object.reorder", {"ids": [b], "above": g, "extract": True})
    d = c.inspect()
    top = [i["id"] for sp in d.get("spreads", []) for i in sp.get("items", [])]
    c.ev("top-level ids", top)
    c.expect(b in top, "the member is on the spread, outside the group")
    kids = [k["id"] for k in (c.item(g, d).get("children") or [])]
    c.eq(kids, [a], "the group keeps the other member")
    c.eq(c.item(b, d)["bounds"], before, "the member doesn't move on the page")
    # z, made last, is frontmost: it shows which end of the list is the front.
    c.expect((top.index(b) > top.index(g)) == (top.index(z) > top.index(g)), "it sits above the group", top)
    c.x("edit.undo", {})
    kids = [k["id"] for k in (c.item(g).get("children") or [])]
    c.expect(b in kids, "one undo puts it back in the group", kids)


manual("U30", SEC, "Text frame context menu Fit Frame to Content", notes="Text frame context menu offers Fit Frame to Content options",
       reason="context menus are not in ui.menu.list; right-click a text frame and look for Fitting › Fit Frame to Content")


@check("U31", SEC, "Transform W field takes full-width digits and units", window=True,
       notes="Accept full-width digits, letters and operators, and CJK unit words",
       part="try a CJK unit word (ミリ) and a full-width operator (＋) by hand")
def u31(c):
    doc1(c)
    f = c.frame("w", rect=(36, 36, 136, 136))
    c.ui("ui.tool.select", {"tool": "selection"})
    c.select([f["id"]])
    settle()
    rects = (ui_state(c).get("frameworkTransform") or {})
    c.ev("transform field rects", rects)
    w = rects.get("width")
    if not w:
        c.blocked("no Transform W field rect (Properties not showing Transform)")
    c.ui("ui.click", {"x": w[0] + w[2] / 2, "y": w[1] + w[3] / 2})
    settle(0.4)
    # ui.text goes to the document unless egui reports a focused text edit; ui.key's text goes
    # through the keyboard route to whatever widget the click focused.
    c.ui("ui.key", {"key": "A", "cmd": True, "text": "１００ｍｍ"})
    c.ui("ui.key", {"key": "Enter"})
    settle()
    b = c.item(f["id"])["bounds"]
    c.near(round(b[2] - b[0], 2), 283.46, 0.6, "width after typing １００ｍｍ (pt)")


manual("U32", SEC, "Points fields read other units", notes="Points fields accept mm, cm or inches", items=[30, 31],
       reason="Size and stroke Weight fields have no hit rects in ui.inspect; type 5mm in Size and 0.25in in Weight (checklist 30, 31)")


@check("U33", SEC, "File › Print with Cmd/Ctrl+P", notes="File > Print, with Ctrl+P")
def u33(c):
    cmd = c.run.commands.get("file.print")
    if not cmd:
        c.fail("no file.print command")
    c.ev("file.print", {k: cmd.get(k) for k in ("label", "menu", "shortcut")})
    c.eq(cmd.get("menu"), ["File"], "menu")
    c.expect(str(cmd.get("label", "")).startswith("Print"), "label Print…", cmd.get("label"))
    c.expect(cmd.get("shortcut") in ("Cmd+P", "Ctrl+P"), "shortcut Cmd/Ctrl+P", cmd.get("shortcut"))
    others = [k for k, v in c.run.commands.items() if v.get("shortcut") in ("Cmd+P", "Ctrl+P") and k != "file.print"]
    c.eq(others, [], "no other command on the same key")


@check("U34", SEC, "Type › Story opens the Story panel", window=True, items=[18],
       notes="Type > Story opens the Story panel")
def u34(c):
    e = find_entry(menu_entries(c), ("Type",), "Story")
    c.expect(e is not None and e[0] == ("Type",), "Story is a Type menu entry", e)
    if not e:
        return
    c.try_x("window.panel.close", {"panel": "story"})
    invoke(c, e)
    settle()
    d = docking(c)
    c.expect("story" in shown_panels(d) or d.get("flyout") == "story", "Story panel shows", d.get("flyout"))


manual("U35", SEC, "Pages thumbnails off the interface thread", notes="Pages thumbnails render in the background",
       reason="timing; open a 100-page document and scroll the Pages panel: the interface keeps responding")


@check("U36", SEC, "About: version and credits", window=True,
       notes=["Version number can be copied", "Credits readable, dialog resizable"],
       part="in the About window select the version line and copy it; the Contributors tab reads well and the window resizes")
def u36(c):
    r = c.x("help.about", {"open": True, "tab": "about"})
    c.expect(r is True, "About opens", r)
    settle()
    c.shot("about")
    c.x("help.about", {"open": True, "tab": "contributors"})
    settle()
    c.shot("about-contributors")
    c.x_err("help.about", {"tab": "nope"})
    c.x("help.about", {"open": False})


@check("U37", SEC, "App bar: icon before Home, no Discord button", window=True, items=[174],
       notes=["Shows the app icon before Home", "Discord button removed; link stays in Help"],
       part="look at the screenshot: the app icon sits left of Home and there is no Discord button")
def u37(c):
    es = menu_entries(c)
    d = [e for e in es if e[2] == "help.discord"]
    c.expect(bool(d) and d[0][0][0] == "Help", "Help has Join the ArtCraft Discord…", d)
    c.shot("app-bar")


manual("U38", SEC, "Undo/Redo end a dialog preview in its own document",
       notes="Undo and Redo end the preview in the right document",
       reason="no control method reports a dialog's preview state; two documents, open Paragraph Style Options with Preview in one, switch and press Cmd+Z")
manual("U39", SEC, "Canvas drags keep the preview", notes="Canvas drags keep the open preview",
       reason="needs a real pointer drag on the canvas with a previewing dialog open; no read-back of the preview")
manual("U40", SEC, "Thumbnails after a failed tool preview", notes="Thumbnails refresh after a failed tool preview",
       reason="visual; Pages panel thumbnails after a tool preview that fails")


@check("U41", SEC, "Text frame options apply to the frame whose text is being edited",
       notes="Text frame options apply to the text being edited",
       part="with the caret in text, Object › Text Frame Options (Cmd+B) opens for that frame")
def u41(c):
    doc1(c)
    ra, rb = (36, 36, 336, 136), (36, 236, 336, 336)
    fa = c.frame("Frame A text here", rect=ra)
    fb = c.frame("Frame B text here", rect=rb)
    a0, b0 = c.ink("a0", ra), c.ink("b0", rb)
    c.select_text(fb["story"], 3)
    r = c.x("object.textFrameOptions", {"inset": 30})
    c.ev("result", r)
    a1, b1 = c.ink("a1", ra), c.ink("b1", rb)
    c.ev("A before/after, B before/after", [a0, a1, b0, b1])
    c.expect(b0 and b1 and b1[0] - b0[0] >= 20, "the edited frame's text moved in")
    c.eq(a1, a0, "the other frame is unchanged")


manual("U42", SEC, "Layers lists the edited parent's objects", notes="Layers shows the edited parent page's objects",
       reason="Layers panel rows are not reported over the control channel; edit A-Parent and look at the Layers panel")
manual("U43", SEC, "Links row of the selected graphic", notes="Links highlights the selected graphic's row",
       reason="Links panel rows are not reported over the control channel; select a placed image and look at the Links panel")
manual("U44", SEC, "Text Frame and Footnote Options size", notes="Text Frame and Footnote Options keep one size across tabs",
       reason="visual; switch tabs in both dialogs and watch the size")
manual("U45", SEC, "Font picker anchored", notes="Font picker stays anchored to its field",
       reason="visual; open the font picker from the Character panel and the Control bar")


@check("U46", SEC, "Presentation mode covers the window", window=True,
       notes="Presentation mode fills the screen",
       part="on the Mac, Shift+W covers the whole screen, menu bar and Dock included")
def u46(c):
    doc1(c)
    try:
        c.ui("ui.set", {"screenMode": "presentation"})
        settle(1.5)
        ins = ui_state(c)
        cr, w = ins.get("canvasRect"), ins.get("window")
        c.ev("canvasRect, window", [cr, w])
        if not cr or not w:
            c.blocked("ui.inspect gives no canvasRect or window size")
        c.expect(cr[2] >= w[0] * 0.98 and cr[3] >= w[1] * 0.98, "the canvas covers the window")
        c.shot("presentation")
    finally:
        c.try_x("view.screenMode", {"mode": "normal"})


manual("U47", SEC, "Home shows the start screen", notes="Home shows the start screen; tab click returns",
       reason="the app bar's Home button has no command or hit rect; click Home with a document open, then its tab")
manual("U48", SEC, "New Window on screen", notes="New Window opens on screen", reason="OS window placement; Window › Arrange › New Window")
manual("U49", SEC, "Restore Down above the taskbar", notes="Restore Down fits above the taskbar", items=[160], reason="Windows only (checklist 160)")
manual("U50", SEC, "Wayland floating panels", notes="Wayland: floating panels open inside the main window", reason="Linux Wayland only")
manual("U51", SEC, "Windows title bar buttons", notes="Windows title bar shows window buttons", reason="Windows only")
manual("U52", SEC, "No size flicker at UI Size", notes="No size flicker at UI Size other than 100%",
       reason="Size is a suite setting shared with the owner's apps; set 125% by hand and watch for flicker")
manual("U53", SEC, "No descender trails", notes="Moved groups leave no descender trails",
       reason="screen repaint during a drag; page renders don't show it. Drag a group with descending text")
manual("U54", SEC, "Shortcuts on non-US layouts", notes="Ctrl/Cmd+Shift+. and , work on non-US layouts",
       reason="needs an OS keyboard layout change (German or French); ui.key bypasses the layout")


@check("U55", SEC, "A Show Set file with Mac (CR) line endings imports", window=True,
       notes="Mac shortcut set files import")
def u55(c):
    path = c.out("mac-cr-set.txt")
    text = "Shortcut Set : RH Mac CR\r\rProduct area : Edit Menu\r\tSpelling: Check Spelling... --- Default: Ctrl+Alt+K\r"
    with open(path, "w", newline="") as fh:
        fh.write(text)
    before = c.x("window.shortcutSets", {})
    try:
        r = c.x("window.importShortcuts", {"path": path})
        c.ev("import report", r)
        c.expect((r.get("imported") or 0) >= 1, "one item imported", r.get("imported"))
        c.expect(any(ch.get("id") == "spelling.check" for ch in r.get("changed") or []),
                 "Check Spelling got the set's key")
        sets = c.x("window.shortcutSets", {})
        c.eq(sets.get("active"), r.get("shortcutSet"), "the imported set is active")
    finally:
        if before.get("active"):
            c.try_x("window.shortcutSets", {"select": before["active"]})
