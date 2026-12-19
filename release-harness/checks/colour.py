"""Colour, swatches, transparency and effects.

Effects are judged on page renders (c.ink: the dark-pixel box in page points, scale 1).
The Eyedropper is driven through color.sample, the command the tool sends.
"""

from harness.runner import check, manual
from harness.fixtures import pixel, fixture, write_png

SEC = "colour"
BLUE = "C=100 M=90 Y=10 K=0"


def doc1(c, **kw):
    p = {"pages": 1, "facingPages": False}
    p.update(kw)
    return c.new_doc(**p)


def rect(c, r, fill=None, stroke=None, weight=None):
    f = c.x("frame.create", {"rect": list(r), "content": "unassigned"})
    if fill:
        c.x("object.fill", {"swatch": fill, "ids": [f["id"]]})
    if stroke:
        p = {"swatch": stroke, "ids": [f["id"]]}
        if weight:
            p["weight"] = weight
        c.x("object.stroke", p)
    return f["id"]


def place(c, path, r):
    c.x("place.load", {"path": path})
    res = c.x("place.drop", {"x": r[0], "y": r[1], "rect": list(r)})
    ids = res.get("ids") if isinstance(res, dict) else None
    if not ids:
        d = c.inspect()
        ids = [it["id"] for sp in d["spreads"] for it in sp.get("items") or []][-1:]
    return ids[0]


def hexrgb(h):
    h = h.lstrip("#")
    return tuple(int(h[i:i + 2], 16) for i in (0, 2, 4))


manual("C01", SEC, "Drag a swatch onto an object, an edge, or a group member",
       notes=["Onto an object sets its fill", "Onto an edge or open path sets its stroke",
              "Over a group, the member under the pointer changes", "Target is outlined; drop is one undo step"],
       reason="a drag from a Swatches panel row onto the canvas; the control channel doesn't report swatch row positions and no command stands for the drop")

manual("C02", SEC, "Colour wheel, screen eyedropper and Add RGB Swatch",
       notes=["Colour wheel in the Color panel", "Eyedropper samples from anywhere on screen", "Keeps the colour as an RGB swatch"],
       reason="the wheel is a panel widget and the eyedropper samples the OS screen (other apps' windows); pick a colour from a web page and add it as an RGB swatch")


@check("C03", SEC, "A group casts a drop shadow and an outer glow that follow its members",
       notes=["Groups can cast drop shadows and outer glows", "Spread follows the object's visible shape"])
def c03(c):
    doc1(c)
    a = rect(c, (100, 100, 200, 200), fill="[Black]")
    b = rect(c, (300, 100, 400, 200), fill="[Black]")
    g = c.x("object.group", {"ids": [a, b]})
    gid = (g or {}).get("id") or c.inspect()["spreads"][0]["items"][-1]["id"]
    base = c.ink("plain", (50, 50, 500, 300), scale=1)
    c.x("object.effects", {"ids": [gid], "effects": {"dropShadow": {"on": True, "color": "[Black]", "opacity": 1,
                                                                      "distance": 20, "angle": -45, "size": 0, "spread": 0}}})
    sh = c.ink("shadow", (50, 50, 500, 300), scale=1, threshold=250)
    gap = c.ink("shadow-gap", (222, 105, 278, 235), scale=1, threshold=250)
    c.ev("ink plain / with shadow / in the gap between members", [base, sh, gap])
    c.expect(sh is not None and base is not None and any(abs(u - v) > 5 for u, v in zip(sh, base)),
             "the group casts a shadow past its members")
    c.expect(gap is None, "the shadow follows each member: the gap between them stays clear")
    c.x("object.effects", {"ids": [gid], "effects": {"dropShadow": {"on": False},
                                                     "outerGlow": {"on": True, "color": "[Black]", "opacity": 1,
                                                                   "size": 15, "mode": "Normal"}}})
    gl = c.ink("glow", (50, 50, 500, 300), scale=1, threshold=250)
    c.ev("ink with outer glow", gl)
    c.expect(gl is not None and gl[0] < base[0] - 3 and gl[2] > base[2] + 3, "the group glows outside its members")


@check("C04", SEC, "Pasting objects and text into another document brings their swatches",
       notes="Brings along the swatches used, so colours show", items=[])
def c04(c):
    b = doc1(c)["index"]
    doc1(c)
    c.x("swatch.create", {"name": "Brand", "color": "#c03020"})
    c.x("swatch.create", {"name": "Leaf", "color": "#20a040"})
    r = rect(c, (100, 100, 200, 200), fill="Brand")
    f = c.frame("Green words", rect=(100, 300, 400, 400))
    c.select_text(f["story"], 0, 5)
    c.x("type.char", {"attrs": {"fill": "Leaf"}})
    c.x("selection.set", {"ids": [r]})
    c.x("edit.copy", {})
    c.x("file.activate", {"index": b})
    c.x("edit.paste", {})
    sw = c.inspect()["swatches"]
    c.ev("target swatches after the object paste", sw)
    c.expect("Brand" in sw, "the pasted object's swatch came along")
    c.expect("Leaf" not in sw, "a swatch the object doesn't use stays behind")
    out = c.render("pasted-object")
    c.expect(c.ink("pasted-ink", (0, 0, 612, 792), scale=1) is not None, "the pasted object draws")
    c.ev("render", out)
    # Text: copy the green word from the first document into a frame here.
    c.x("file.activate", {"index": b + 1})
    c.select_text(f["story"], 0, 5)
    c.x("edit.copy", {})
    c.x("file.activate", {"index": b})
    t = c.frame("x", rect=(100, 300, 400, 400))
    c.select_text(t["story"], 1, 1)
    c.x("edit.paste", {})
    sw = c.inspect()["swatches"]
    c.ev("target swatches after the text paste", sw)
    c.expect("Leaf" in sw, "the pasted text's swatch came along")


@fixture("grey.png")
def _grey(path, run):
    write_png(path, 200, 150, lambda x, y: ((x + y) % 256,) * 3)


@check("C05", SEC, "Eyedropper takes the colour shown: the photo, and a stroke drawn over it",
       notes=["Picks the colour shown on the page", "Works on greyscale images and on text or strokes over photos"],
       part="a greyscale image coloured with a swatch samples as the swatch colour (no command colours a greyscale image)")
def c05(c):
    doc1(c)
    img = place(c, c.fx("small.png"), (100, 100, 300, 250))
    over = rect(c, (150, 150, 250, 200), stroke=BLUE, weight=10)
    target = rect(c, (400, 400, 450, 450), fill="[Paper]")
    c.x("selection.set", {"ids": [target]})
    s_photo = c.x("color.sample", {"at": [120, 120]})
    c.x("selection.set", {"ids": [target]})
    s_stroke = c.x("color.sample", {"at": [150, 175]})
    c.ev("sample on the photo / on the stroke", [s_photo, s_stroke])
    want = pixel(c.fx("small.png"), 20, 20)
    got = hexrgb(s_photo["color"])
    c.expect(all(abs(a - b) <= 16 for a, b in zip(got, want[:3])), "the photo sample is the pixel shown there",
             [got, want[:3]])
    r, g, b = hexrgb(s_stroke["color"])
    c.expect(b > r + 60 and b > g + 30, "over the blue stroke the sample is blue, not the photo", s_stroke["color"])
    # Greyscale image: a grey pixel samples as grey.
    gi = place(c, c.fx("grey.png"), (100, 400, 300, 550))
    c.x("selection.set", {"ids": [target]})
    s_grey = c.x("color.sample", {"at": [150, 450]})
    gr = hexrgb(s_grey["color"])
    c.ev("sample on the greyscale image", s_grey)
    c.expect(max(gr) - min(gr) <= 8, "a greyscale pixel samples grey", gr)
    c.ev("image ids", [img, over, gi])


@check("C06", SEC, "With text selected, the Eyedropper takes the fill of a shape inside a group", window=True,
       notes="With text selected, takes colour from a clicked shape, even in a group")
def c06(c):
    doc1(c)
    a = rect(c, (100, 100, 200, 200), fill="[Black]")
    b = rect(c, (300, 100, 400, 200), fill=BLUE)
    c.x("object.group", {"ids": [a, b]})
    f = c.frame("Recolour me", rect=(100, 300, 400, 400))
    c.select_text(f["story"], 0, 7)
    c.ui("ui.tool.select", {"tool": "eyedropper"})
    c.ui("ui.pointer", {"events": [{"kind": "down", "x": 350, "y": 150}, {"kind": "up", "x": 350, "y": 150}]})
    c.ui("ui.tool.select", {"tool": "selection"})
    c.select_text(f["story"], 0, 7)
    fill = (c.attrs().get("chars") or {}).get("fill")
    c.ev("text fill after the click", fill)
    c.eq(fill, BLUE, "the text took the grouped shape's fill")


@check("C07", SEC, "Directional feather is measured from the image's edges, not the frame's",
       notes="Measures from the painted image edges, not the frame")
def c07(c):
    doc1(c)
    fid = place(c, c.fx("small.png"), (100, 100, 300, 250))
    # Widen the frame to the right without scaling the image: the frame now reaches past it.
    c.x("transform.resize", {"ids": [fid], "from": [100, 100, 300, 250], "to": [100, 100, 500, 250], "content": False})
    c.ev("frame bounds", c.item(fid)["bounds"])
    plain = c.render("plain", scale=1)
    img = c.ink("image-box", (0, 0, 612, 792), scale=1, threshold=250)
    c.ev("painted image box", img)
    if not img:
        c.blocked("the placed image did not render")
    c.x("object.directionalFeather", {"ids": [fid], "on": True, "widths": [30, 30, 30, 30]})
    fe = c.render("feathered", scale=1)
    x, y = img[2] - 4, (img[1] + img[3]) / 2
    p0, p1 = pixel(plain, x, y), pixel(fe, x, y)
    c.ev("pixel 4 pt inside the image's right edge: plain / feathered", [p0, p1])
    c.expect(img[2] < 480, "the image stops well inside the frame", img)
    c.expect(sum(p1[:3]) > sum(p0[:3]) + 60, "the image fades towards its own right edge")


@check("C08", SEC, "The Color Picker opens with the hex field focused", window=True,
       notes="Hex field is focused on open, so paste works",
       part="Cmd+V of a copied hex value lands in the hex field")
def c08(c):
    doc1(c)
    r = rect(c, (100, 100, 200, 200), fill="[Black]")
    c.x("selection.set", {"ids": [r]})
    cid = next((k for k, v in c.run.commands.items() if "color picker" in str(v.get("label", "")).lower()), None)
    if not cid:
        c.blocked("no Color Picker command in engine.commands")
    c.ui("ui.menu.invoke", {"command": cid})
    c.ui("ui.text", {"text": "3366cc"})
    d = c.ui("ui.inspect", {}).get("dialog") or {}
    c.ev("dialog after typing", d)
    c.expect("3366cc" in str(d).lower(), "the typed hex went into the hex field")
    c.ui("ui.key", {"key": "Escape"})
