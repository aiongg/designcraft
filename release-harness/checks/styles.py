"""Styles section."""

from harness.runner import check, manual, find_key
from .common import styles_of, shortcuts

SEC = "styles"


@check("S01", SEC, "Paragraph and character styles keep a shortcut", notes="Shortcut field on the General page of Style Options")
def s01(c):
    c.new_doc()
    c.x("style.paragraph.create", {"name": "Head", "shortcut": "Cmd+Alt+1"})
    c.x("style.character.create", {"name": "Em", "shortcut": "Cmd+Alt+2"})
    c.expect(bool(shortcuts(c, "paragraph").get("Head")), "paragraph style Head has a shortcut", shortcuts(c, "paragraph"))
    c.expect(bool(shortcuts(c, "character").get("Em")), "character style Em has a shortcut", shortcuts(c, "character"))
    # A chord another style holds is refused.
    c.x_err("style.character.create", {"name": "Dup", "shortcut": "Cmd+Alt+1"})
    # A chord that edits text is refused.
    c.x_err("style.paragraph.create", {"name": "Bad", "shortcut": "Cmd+Left"})


@check("S02", SEC, "Style Options dialog has a Shortcut field on General", notes="Shortcut field on the General page of Style Options",
       window=True, part="look at the screenshot: the Shortcut field sits on the General page")
def s02(c):
    c.new_doc()
    c.x("style.paragraph.create", {"name": "Head"})
    c.ui("ui.dialog.open", {"id": "paragraphStyleOptions", "fields": {"name": "Head", "section": "general"}})
    try:
        ui = c.ui("ui.inspect")
        dlg = ui.get("dialog")
        c.ev("dialog", dlg)
        c.expect(dlg is not None, "a dialog is open")
        c.expect("shortcut" in str(dlg).lower(), "the dialog lists a Shortcut field")
        c.shot("style-options-general")
    finally:
        c.call("ui.dialog.cancel")


@check("S03", SEC, "A style shortcut typed while editing text applies the style",
       notes="Pressing it while editing text applies the style", window=True)
def s03(c):
    c.new_doc()
    c.x("style.paragraph.create", {"name": "Head", "chars": {"size": 30}, "shortcut": "Cmd+Alt+1"})
    f = c.frame("Plain text here")
    c.ui("ui.tool.select", {"tool": "type"})
    c.select_text(f["story"], 3, 3)
    c.ui("ui.key", {"key": "1", "cmd": True, "alt": True})
    a = c.attrs()
    c.eq(find_key(a, "paragraphStyle") or find_key(a, "paraStyle"), "Head", "paragraph style at the caret")


@check("S04", SEC, "Object styles can be applied from Properties and the Object menu",
       notes="Apply from a Properties section and the Object menu", window=True,
       part="open Properties with a frame selected and look for the Object Style section")
def s04(c):
    menu = c.ui("ui.menu.list")
    text = str(menu)
    c.expect("Object Style" in text, "the menu tree has an Object Style entry")
    obj = _menu_paths(menu, "Object")
    hits = [p for p in obj if "Object Style" in p]
    c.ev("Object menu entries with 'Object Style'", hits)
    c.expect(bool(hits), "an Object Style entry sits under Object")


def _menu_paths(menu, top):
    out = []

    def walk(node, path):
        if isinstance(node, list):
            for n in node:
                walk(n, path)
            return
        if not isinstance(node, dict):
            return
        label = node.get("label") or node.get("name") or ""
        p = path + [label] if label else path
        if p and p[0] == top:
            out.append(" › ".join(p))
        for k in ("items", "children", "submenu", "menus"):
            if k in node:
                walk(node[k], p)
    walk(menu, [])
    return out


@check("S05", SEC, "Object styles duplicate and delete by command", notes="Duplicate and delete from the panel or by command",
       items=[41, 43], part="the panel's Duplicate and Delete buttons")
def s05(c):
    c.new_doc()
    c.x("style.object.create", {"name": "O", "fill": "[Black]"})
    d = c.x("style.object.duplicate", {"name": "O"})
    c.eq(d.get("name"), "O copy", "duplicate's name")
    f = c.x("frame.create", {"rect": [36, 36, 136, 136]})
    c.x("style.object.apply", {"name": "O copy", "ids": [f["id"]]})
    r = c.x("style.object.delete", {"name": "O copy"})
    c.expect(all(k in r for k in ("name", "replacedWith", "restyled")), "delete returns name, replacedWith, restyled", r)
    names = styles_of(c, "object")
    c.expect("O copy" not in names, "O copy is gone", names)
    c.x("edit.undo")
    c.expect("O copy" in styles_of(c, "object"), "undo brings O copy back", styles_of(c, "object"))
    c.x_err("style.object.duplicate", {"name": "[None]"})
    c.x_err("style.object.delete", {"name": "[Basic Graphics Frame]"})


@check("S06", SEC, "Deleting an object style takes a replacement or [None]", notes="Deleting offers a replacement style or `[None]`",
       part="the panel's delete dialog offers the list")
def s06(c):
    c.new_doc()
    sw = _two_swatches(c)
    c.x("style.object.create", {"name": "A", "fill": sw[0]})
    c.x("style.object.create", {"name": "B", "fill": sw[1]})
    f1 = c.x("frame.create", {"rect": [36, 36, 136, 136]})
    f2 = c.x("frame.create", {"rect": [200, 36, 300, 136]})
    c.x("style.object.apply", {"name": "A", "ids": [f1["id"], f2["id"]]})
    r = c.x("style.object.delete", {"name": "A", "replaceWith": "B"})
    c.ev("delete result", r)
    doc = c.inspect()
    it = c.item(f1["id"], doc)
    c.expect(sw[1] in str(find_key(it, "fill")), f"with a replacement the frame takes B's fill ({sw[1]})", find_key(it, "fill"))
    c.expect("A" not in styles_of(c, "object"), "style A is gone")
    # [None]: the item keeps its look and has no style.
    r2 = c.x("style.object.delete", {"name": "B", "replaceWith": "[None]"})
    it = c.item(f1["id"])
    c.expect(sw[1] in str(find_key(it, "fill")), "with [None] the frame keeps its fill", find_key(it, "fill"))
    c.ev("[None] delete result", r2)


def _two_swatches(c):
    doc = c.inspect()
    sws = [s["name"] if isinstance(s, dict) else s for s in doc.get("swatches") or []]
    usable = [s for s in sws if not s.startswith("[")]
    if len(usable) < 2:
        c.blocked(f"need two colour swatches; document has {sws}")
    return usable[:2]


@check("S07", SEC, "Apply a character style with Clear Overrides", notes="Clear local overrides from Apply and the row menu",
       part="the row menu's Clear Overrides in the Character Styles panel")
def s07(c):
    c.new_doc()
    c.x("style.character.create", {"name": "C", "chars": {"size": 14}})
    f = c.frame("Override me please")
    c.select_text(f["story"], 0, 8)
    c.x("type.char", {"attrs": {"size": 30, "tracking": 100}})
    c.x("style.character.apply", {"name": "C"})
    a1 = c.attrs()
    c.ev("after plain apply", {"size": find_key(a1, "size"), "tracking": find_key(a1, "tracking")})
    c.x("style.character.apply", {"name": "C", "clearOverrides": True})
    a2 = c.attrs()
    c.eq(find_key(a2, "size"), 14, "size after Apply with Clear Overrides")
    c.expect(find_key(a2, "tracking") in (0, 0.0, None), "tracking override cleared", find_key(a2, "tracking"))


@check("S08", SEC, "Character Style Options can unset Font Family and Auto leading",
       notes="Character Style Options: unset Font Family, clear Auto leading", part="the dialog's fields (look at the screenshot)")
def s08(c):
    c.new_doc()
    c.x("style.character.create", {"name": "C", "chars": {"fontFamily": "Noto Serif", "leading": {"kind": "auto"}, "size": 15}})
    f = c.frame("Styled text")
    c.select_text(f["story"], 0, 6)
    c.x("style.character.apply", {"name": "C"})
    own = c.attrs().get("ownChars") or {}
    c.ev("ownChars before", own)
    if "fontFamily" not in own:
        c.blocked("ownChars does not show the style's fontFamily, so an unset can't be read")
    c.x("style.character.edit", {"name": "C", "chars": {"fontFamily": None, "leading": None}})
    c.select_text(f["story"], 0, 6)
    own2 = c.attrs().get("ownChars") or {}
    c.ev("ownChars after", own2)
    c.expect("fontFamily" not in own2, "the style no longer sets Font Family")
    c.expect("leading" not in own2, "the style no longer sets Leading")
    c.expect(own2.get("size") == 15, "the style still sets size 15", own2.get("size"))


@check("S09", SEC, "Renaming a paragraph style updates a Running Header variable",
       notes="Update Running Header variables and bullet and number styles", part="bullet and number character styles")
def s09(c):
    c.new_doc()
    c.x("style.paragraph.create", {"name": "Chapter"})
    c.x("variables.define", {"name": "RH", "type": "runningHeader", "style": "Chapter"})
    c.x("style.paragraph.edit", {"name": "Chapter", "rename": "Part"})
    var = None
    for v in c.x("variables.list") or []:
        if isinstance(v, dict) and v.get("name") == "RH":
            var = v
    if var is None:
        c.fail("variables.list has no RH")
    c.ev("variable after rename", var)
    c.expect("Part" in str(var) and "Chapter" not in str(var), "the variable follows the rename to Part")
    c.x("style.paragraph.create", {"name": "Other"})
    c.x("style.paragraph.delete", {"name": "Part", "replaceWith": "Other"})
    for v in c.x("variables.list") or []:
        if isinstance(v, dict) and v.get("name") == "RH":
            c.expect("Other" in str(v), "after delete with replacement the variable uses Other", v)


@check("S10", SEC, "New frames take the default object style's stroke, fill, insets and corners",
       notes="New frames take stroke, fill, insets and corners")
def s10(c):
    c.new_doc()
    sw = _two_swatches(c)
    c.x("style.object.edit", {"name": "[Basic Text Frame]", "fill": sw[0], "stroke": {"swatch": sw[1], "weight": 3},
                              "corners": {"shape": "rounded", "size": 12}, "textFrame": {"inset": 9}})
    f = c.frame("x")
    it = c.item(f["id"])
    c.ev("new text frame", it)
    c.expect(sw[0] in str(find_key(it, "fill")), "fill from the style", find_key(it, "fill"))
    c.expect(find_key(find_key(it, "stroke") or {}, "weight") == 3, "stroke weight 3 from the style", find_key(it, "stroke"))
    # Corners and insets aren't in document.inspect: read them from a render.
    from harness.fixtures import pixel
    path = c.render("default-style", scale=4)
    corner = pixel(path, 36 * 4 + 4, 36 * 4 + 4)      # 1 pt inside the frame's top-left corner
    inside = pixel(path, 36 * 4 + 40, 36 * 4 + 120)   # well inside the fill
    c.ev("pixel at the corner / inside", [corner, inside])
    c.expect(corner != inside and sum(corner[:3]) > 600, "the corner is cut away (rounded): paper shows there")
    c.x("style.object.edit", {"name": "[Basic Text Frame]", "fill": None, "stroke": None})
    c.x("frame.create", {"rect": [36, 300, 300, 400], "content": "text", "text": "HHHH"})
    bb = c.ink("default-inset", (30, 295, 310, 405))
    c.ev("text ink box in a second new frame (pt)", bb)
    c.expect(bb is not None and bb[0] >= 36 + 9 - 0.5, "text starts at the 9 pt inset", bb)
    g = c.x("frame.create", {"rect": [300, 36, 400, 136]})
    c.ev("new graphic frame stroke (built-in [Basic Graphics Frame] sets none)", find_key(c.item(g["id"]), "stroke"))


manual("S11", SEC, "Imported object styles take fill, stroke and paragraph style from base styles",
       notes="Take fill, stroke and paragraph style from base styles",
       reason="needs an IDML file from InDesign whose object styles leave these to their base style; covered by unit tests")
