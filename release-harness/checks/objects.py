"""Frames, shapes and drawing section.

Window checks drive tools with ui.pointer in canvas space (spread points, the default space),
so they don't depend on zoom or window size. Text wrap results are read as story line counts
(story.get `lines`) or from renders: text is black and obstacles are cyan, which c.ink() and
its dark-pixel threshold ignore.
"""

import os
import struct
import time

from harness.runner import check, manual, find_key, iter_items
from harness.fixtures import fixture, write_png
from .tables import reader, tone, MAGENTA, CYAN, YELLOW

SEC = "objects"
WORDS = "Lorem ipsum dolor sit amet, consectetur adipiscing elit sed do eiusmod tempor. "


def doc1(c, **kw):
    p = {"facingPages": False}
    p.update(kw)
    return c.new_doc(**p)


def bounds(c, iid):
    return c.item(iid).get("bounds")


def rect(c, r, fill=None, **kw):
    f = c.x("frame.create", dict({"rect": list(r)}, **kw))
    if fill:
        c.x("object.fill", {"ids": [f["id"]], "swatch": fill})
    return f


def placed(c, r, name="small.png"):
    g = c.x("frame.create", {"rect": list(r), "content": "graphic"})
    c.x("file.place", {"path": c.fx(name), "frame": g["id"]})
    return g


def wrap_outline_bbox(c, iid):
    w = c.x("object.textWrapPath", {"id": iid})
    pts = [a["p"] for sp in (w.get("subpaths") or []) for a in sp.get("anchors") or []]
    c.ev("wrap outline (custom, mode, anchors)", [w.get("custom"), w.get("mode"), len(pts)])
    if not pts:
        return None
    return [min(p[0] for p in pts), min(p[1] for p in pts), max(p[0] for p in pts), max(p[1] for p in pts)]


def lines(c, sid):
    return c.story(sid).get("lines")


def close(a, b, tol=0.5):
    return a is not None and b is not None and all(abs(x - y) <= tol for x, y in zip(a, b))


def drag(c, a, b, mods=None, steps=4):
    ev = [{"kind": "down", "x": a[0], "y": a[1]}]
    for i in range(1, steps + 1):
        ev.append({"kind": "drag", "x": a[0] + (b[0] - a[0]) * i / steps, "y": a[1] + (b[1] - a[1]) * i / steps})
    ev.append({"kind": "up", "x": b[0], "y": b[1]})
    p = {"events": ev}
    if mods:
        p["mods"] = mods
    return c.ui("ui.pointer", p)


def click(c, pt, mods=None):
    p = {"events": [{"kind": "down", "x": pt[0], "y": pt[1]}, {"kind": "up", "x": pt[0], "y": pt[1]}]}
    if mods:
        p["mods"] = mods
    return c.ui("ui.pointer", p)


def selected(c):
    return list((c.inspect().get("selection") or {}).get("items") or [])


def tool(c, name):
    c.ui("ui.tool.select", {"tool": name})


# -- Free Transform (window) ---------------------------------------------------------

def _ft_setup(c):
    doc1(c)
    g = placed(c, (100, 100, 300, 250))
    c.select([g["id"]])
    tool(c, "freeTransform")
    return g["id"]


def _rotate_press(c, corner=(300, 100)):
    """A point in the rotate zone outside `corner` (top-right): 12 screen px out along the diagonal.
    The zone lies between the handle's 6.5 px hit and 18 px (crates/tools/src/select.rs rotate_zone),
    so the distance in points depends on the zoom."""
    try:
        zoom = ((c.ui("ui.inspect", {}) or {}).get("view") or {}).get("zoom") or 1.0
    except Exception:  # --window-headless has no view; its pointer works at zoom 1
        zoom = 1.0
    d = 12 / 2 ** 0.5 / zoom
    return (corner[0] + d, corner[1] - d)


def _undo_back(c, iid, b0, what):
    c.x("edit.undo")
    c.expect(close(bounds(c, iid), b0), f"one undo restores the frame after {what}", bounds(c, iid))


@check("O01", SEC, "Free Transform moves, scales with contents, reflects, rotates and shears",
       notes=["Free Transform tool", "Moves, scales, reflects, rotates and shears frames"],
       items=[54, 55, 56, 57, 58, 59], window=True)
def o01(c):
    g = _ft_setup(c)
    b0 = bounds(c, g)
    drag(c, (200, 175), (250, 205))
    b = bounds(c, g)
    c.expect(close(b, [b0[0] + 50, b0[1] + 30, b0[2] + 50, b0[3] + 30], 1), "a drag inside moves it by the drag", b)
    _undo_back(c, g, b0, "a move")
    drag(c, (300, 250), (340, 290))
    b = bounds(c, g)
    info = c.x("transform.info", {"ids": [g]})
    c.ev("after a corner drag: bounds, transform.info", [b, info])
    c.expect(b[2] > b0[2] + 30 and b[3] > b0[3] + 30, "a corner drag scales the frame")
    c.expect(info.get("scaleX", 100) != 100 or (info.get("content") or {}).get("scaleX", 100) != 100,
             "the picture scales with it (frame or content scale is no longer 100%)")
    _undo_back(c, g, b0, "a scale")
    drag(c, (300, 175), (50, 175))
    b = bounds(c, g)
    info = c.x("transform.info", {"ids": [g]})
    c.ev("after dragging the right handle past the left edge", [b, info])
    c.expect(b[0] < b0[0] - 10, "the frame now extends left of its old left edge")
    ct = info.get("content") or {}
    c.expect(any(t.get("scaleX", 100) < 0 or t.get("scaleY", 100) < 0 or abs(abs(t.get("rotation", 0)) - 180) < 1
                 for t in (info, ct)), "it is reflected (frame or picture transform)")
    _undo_back(c, g, b0, "a reflect")
    drag(c, _rotate_press(c), (330, 175))
    info = c.x("transform.info", {"ids": [g]})
    c.ev("after a drag just outside a corner", info)
    c.expect(abs(info.get("rotation", 0)) > 1, "a drag outside a corner rotates")
    _undo_back(c, g, b0, "a rotate")
    drag(c, (300, 175), (300, 215), mods={"cmd": True})
    info = c.x("transform.info", {"ids": [g]})
    c.ev("after Cmd-dragging the right side handle", info)
    c.expect(abs(info.get("shear", 0)) > 1, "Cmd on a side handle shears")
    _undo_back(c, g, b0, "a shear")
    other = rect(c, (400, 100, 500, 200), fill=CYAN)
    click(c, (450, 150))
    c.eq(selected(c), [other["id"]], "clicking another frame with the tool selects it")


@check("O02", SEC, "Free Transform: Shift keeps proportions and snaps rotation to 45°",
       notes="Shift constrains scaling and rotation", items=[55, 57], window=True)
def o02(c):
    g = _ft_setup(c)
    b0 = bounds(c, g)
    drag(c, (300, 250), (380, 262), mods={"shift": True})
    b = bounds(c, g)
    r0, r1 = (b0[2] - b0[0]) / (b0[3] - b0[1]), (b[2] - b[0]) / (b[3] - b[1])
    c.ev("aspect before / after a Shift corner drag", [r0, r1])
    c.expect(b != b0 and abs(r0 - r1) < 0.02, "Shift keeps the aspect ratio")
    _undo_back(c, g, b0, "a Shift scale")
    drag(c, _rotate_press(c), (330, 200), mods={"shift": True})
    rot = c.x("transform.info", {"ids": [g]}).get("rotation", 0)
    c.ev("rotation after a Shift rotate", rot)
    c.expect(abs(rot) > 1 and abs(rot / 45 - round(rot / 45)) < 0.01, "Shift snaps the rotation to a multiple of 45°")


@check("O03", SEC, "Free Transform: Command on a side handle shears from the opposite edge",
       notes="Command on a side handle shears from the opposite edge", items=[58], window=True)
def o03(c):
    g = _ft_setup(c)
    b0 = bounds(c, g)
    drag(c, (200, 250), (240, 250), mods={"cmd": True})
    b = bounds(c, g)
    info = c.x("transform.info", {"ids": [g]})
    c.ev("bounds and transform.info after Cmd-dragging the bottom handle right", [b, info])
    c.expect(abs(info.get("shear", 0)) > 1, "the frame is sheared")
    c.expect(abs(b[0] - b0[0]) < 0.5, "the top edge stays: the left of the bounds doesn't move (the bottom slides right)", b)
    c.expect(b[2] > b0[2] + 20, "the bottom edge moved right")


@check("O04", SEC, "Free Transform: Alt scales from the centre", notes="Alt works from the centre", items=[55], window=True)
def o04(c):
    g = _ft_setup(c)
    b0 = bounds(c, g)
    drag(c, (300, 250), (330, 270), mods={"alt": True})
    b = bounds(c, g)
    c0 = ((b0[0] + b0[2]) / 2, (b0[1] + b0[3]) / 2)
    c1 = ((b[0] + b[2]) / 2, (b[1] + b[3]) / 2)
    c.ev("centre before / after", [c0, c1])
    c.expect(b[2] - b[0] > b0[2] - b0[0] + 20, "the frame grew")
    c.expect(abs(c0[0] - c1[0]) < 0.5 and abs(c0[1] - c1[1]) < 0.5, "the centre stays")


# -- selection --------------------------------------------------------------------------

@check("O05", SEC, "Command-click selects the object behind, one deeper per click",
       notes=["Command-click selects the object behind", "Each further click goes one object deeper"], window=True)
def o05(c):
    doc1(c)
    a = rect(c, (100, 100, 300, 300), fill=MAGENTA)
    b = rect(c, (120, 120, 280, 280), fill=CYAN)
    t = rect(c, (140, 140, 260, 260), fill=YELLOW)
    tool(c, "selection")
    click(c, (200, 200))
    c.eq(selected(c), [t["id"]], "a plain click selects the front object")
    click(c, (200, 200), mods={"cmd": True})
    c.eq(selected(c), [b["id"]], "Cmd-click selects the one behind")
    click(c, (200, 200), mods={"cmd": True})
    c.eq(selected(c), [a["id"]], "a further Cmd-click goes one deeper")


@check("O06", SEC, "Anchored objects: selected as an object and resized",
       notes="Select and resize with the Selection tool",
       part="click an inline picture with the Selection tool: its frame selects and its handles resize it")
def o06(c):
    doc1(c)
    host = c.frame("Text with an inline picture.", rect=(36, 36, 400, 400))
    g = placed(c, (450, 36, 510, 96))
    c.x("anchored.insert", {"ids": [g["id"]], "story": host["story"], "pos": 5, "position": "inline"})
    c.x("anchored.select", {"story": host["story"], "index": 0})
    sel = c.inspect().get("selection") or {}
    c.ev("selection after anchored.select", sel)
    c.expect((sel.get("anchored") or {}).get("index") == 0, "the anchored frame is selected as an object")
    size0 = c.x("anchored.list", {"story": host["story"]})[0].get("size")
    c.x("anchored.resize", {"from": [0, 0, size0[0], size0[1]], "to": [0, 0, size0[0] * 1.5, size0[1] * 1.5]})
    size1 = c.x("anchored.list", {"story": host["story"]})[0].get("size")
    c.ev("anchored size before / after", [size0, size1])
    c.expect(size1[0] > size0[0] + 10 and size1[1] > size0[1] + 10, "resizing grows the anchored frame")


@check("O07", SEC, "Anchored picture: move or scale the picture, the frame stays",
       notes="Move or scale the picture inside without moving the frame")
def o07(c):
    doc1(c)
    host = c.frame("Text with an inline picture.", rect=(36, 36, 400, 400))
    g = placed(c, (450, 36, 550, 136))
    c.x("anchored.insert", {"ids": [g["id"]], "story": host["story"], "pos": 5, "position": "inline"})
    st = host["story"]
    size0 = c.x("anchored.list", {"story": st})[0].get("size")
    r0 = c.render("before")
    c.x("anchored.contentTransform", {"story": st, "index": 0, "dx": 15, "dy": 10, "scale": 1.5})
    size1 = c.x("anchored.list", {"story": st})[0].get("size")
    r1 = c.render("after")
    c.ev("anchored frame size before / after", [size0, size1])
    c.expect(size0 == size1, "the anchored frame keeps its size")
    c.expect(not c.same_image(r0, r1), "the picture inside changed (the render differs)")


def _anchor_pair(c, text="Body text for the picture and its caption."):
    host = c.frame(text, rect=(36, 36, 400, 400))
    st = host["story"]
    g = placed(c, (450, 36, 510, 96))
    cap = c.x("frame.create", {"rect": [450, 120, 550, 150], "content": "text", "text": "Caption"})
    c.x("anchored.insert", {"ids": [g["id"]], "story": st, "pos": 4, "position": "inline"})
    n = c.story(st)["length"]
    c.x("anchored.insert", {"ids": [cap["id"]], "story": st, "pos": n, "position": "inline"})
    return host, g["id"], cap["id"]


@check("O08", SEC, "An image-to-caption link survives copying the text",
       notes="Image-to-caption links survive copying",
       part="the link itself isn't reported by any command: this reads it from the refusal to link the caption twice")
def o08(c):
    doc1(c)
    host, g, cap = _anchor_pair(c)
    c.x("anchored.linkCaption", {"image": g, "caption": cap})
    st = host["story"]
    c.select_all_text(st)
    c.x("edit.copy")
    f2 = c.frame("", rect=(36, 450, 400, 700), caret=True)
    c.x("edit.paste")
    st2 = f2["story"]
    n_anch = len(c.x("anchored.list", {"story": st2}))
    c.ev("anchored objects in the pasted story", n_anch)
    if n_anch != 2:
        c.fail(f"the paste holds {n_anch} anchored objects, not 2")
    extra = placed(c, (450, 450, 500, 500))
    n = c.story(st2)["length"]
    c.x("anchored.insert", {"ids": [extra["id"]], "story": st2, "pos": n, "position": "inline"})
    # The pasted objects have ids between the original caption's and the extra picture's.
    # Linking the extra picture to each: the pasted caption refuses as "already linked".
    replies = {}
    for cand in range(cap + 1, extra["id"]):
        try:
            c.s.call("engine.execute", {"command": "anchored.linkCaption", "params": {"image": extra["id"], "caption": cand}})
            replies[cand] = "linked"
            break
        except Exception as e:  # the refusal text is the reading
            replies[cand] = str(e)[-80:]
    c.ev("linkCaption replies by candidate id", replies)
    c.expect(any("already linked" in v for v in replies.values()), "the pasted caption is still linked to the pasted picture")
    c.expect("linked" not in replies.values(), "no pasted caption was free to link")


# -- text wrap ---------------------------------------------------------------------------

def _wrap_page(c, n_words=30, frame=(36, 36, 400, 500)):
    t = c.frame(WORDS * n_words, rect=frame)
    return t


@check("O09", SEC, "Text wrap boundary: the outline follows the object with its offset",
       notes="Canvas draws it around wrapping objects, with offset", window=True,
       part="look at the screenshot: a wrap outline is drawn around the frame, 12 pt out")
def o09(c):
    doc1(c)
    _wrap_page(c)
    r = rect(c, (100, 100, 250, 250), fill=CYAN)
    c.x("object.textWrap", {"ids": [r["id"]], "mode": "boundingBox", "offset": 12})
    bb = wrap_outline_bbox(c, r["id"])
    c.expect(close(bb, [88, 88, 262, 262], 1), "the wrap outline runs 12 pt outside the frame", bb)
    c.select([r["id"]])
    c.shot("wrap-outline")


@check("O10", SEC, "Text wrap outline can be edited; text reflows",
       notes="Direct Selection and Pen tools edit the outline", items=[168, 169],
       part="drag an outline point with Direct Selection; add and delete points with the Pen tools; arrow keys move a point")
def o10(c):
    doc1(c)
    t = _wrap_page(c)
    r = rect(c, (100, 100, 250, 250), fill=CYAN)
    c.x("object.textWrap", {"ids": [r["id"]], "mode": "boundingBox", "offset": 0})
    before = c.render("before")
    path = [{"closed": True, "anchors": [{"p": [100, 100]}, {"p": [380, 100]}, {"p": [380, 250]}, {"p": [100, 250]}]}]
    c.x("object.textWrapPath", {"id": r["id"], "path": path})
    w = c.x("object.textWrapPath", {"id": r["id"]})
    c.expect(w.get("custom") is True, "the outline is a user-modified path", w.get("custom"))
    bb = wrap_outline_bbox(c, r["id"])
    c.expect(bb is not None and bb[2] > 370, "the outline reaches the new point", bb)
    after = c.render("after")
    c.expect(not c.same_image(before, after), "the text reflowed around the edited outline")
    c.x("selection.set", {"ids": [r["id"]], "wrapAnchors": [[r["id"], 0, 1]]})
    c.ev("selection with a wrap anchor", c.inspect().get("selection"))
    c.x("edit.undo")
    c.expect(c.x("object.textWrapPath", {"id": r["id"]}).get("custom") is False, "undo restores the contour outline")


@fixture("subject.png")
def _subject(path, run):
    # A dark disc on plain white (no transparency): Detect Edges must find the disc.
    write_png(path, 200, 200, lambda x, y: (25, 25, 25) if (x - 100) ** 2 + (y - 100) ** 2 < 60 ** 2 else (255, 255, 255))


@check("O11", SEC, "Detect Edges wraps around the subject of a picture on white",
       notes="Text wrap Detect Edges follows the subject of a picture", items=[104])
def o11(c):
    doc1(c)
    _wrap_page(c)
    g = placed(c, (100, 100, 300, 300), "subject.png")
    r = c.x("object.textWrap", {"ids": [g["id"]], "mode": "contour", "contour": "detectEdges", "offset": 0})
    c.ev("textWrap result", r)
    bb = wrap_outline_bbox(c, g["id"])
    c.ev("outline bbox (frame 100..300, disc 140..260)", bb)
    c.expect(bb is not None and bb[0] > 125 and bb[2] < 275 and bb[1] > 125 and bb[3] < 275,
             "the outline hugs the disc, inside the frame's bounds")


def _tiff_with_path(path, w=200, h=200, box=(0.25, 0.25, 0.5, 0.5)):
    """Uncompressed RGB TIFF with a Photoshop clipping path (resource 2000 'Path 1', 2999 clip name)."""
    def fx(v):  # 8.24 fixed
        return struct.pack(">i", int(round(v * (1 << 24))))

    x0, y0, x1, y1 = box
    pts = [(x0, y0), (x1, y0), (x1, y1), (x0, y1)]
    recs = struct.pack(">H", 6) + b"\0" * 24
    recs += struct.pack(">HH", 0, len(pts)) + b"\0" * 22
    for (px, py) in pts:
        knot = (fx(py) + fx(px)) * 3
        recs += struct.pack(">H", 1) + knot
    name = b"Path 1"

    def res(rid, rname, data):
        pn = bytes([len(rname)]) + rname
        if len(pn) % 2:
            pn += b"\0"
        body = data + (b"\0" if len(data) % 2 else b"")
        return b"8BIM" + struct.pack(">H", rid) + pn + struct.pack(">I", len(data)) + body

    clip = bytes([len(name)]) + name + struct.pack(">i", 0)
    ps = res(2000, name, recs) + res(2999, b"", clip)
    pix = bytearray()
    for y in range(h):
        for x in range(w):
            inside = x0 * w <= x < x1 * w and y0 * h <= y < y1 * h
            pix += bytes((30, 30, 30) if inside else (250, 250, 250))
    entries = []
    # Layout: header, pixels, bits-per-sample, photoshop, IFD.
    off_pix = 8
    off_bps = off_pix + len(pix)
    off_ps = off_bps + 6
    off_ifd = off_ps + len(ps) + (len(ps) % 2)
    entries = [
        (256, 4, 1, w), (257, 4, 1, h), (258, 3, 3, off_bps), (259, 3, 1, 1), (262, 3, 1, 2),
        (273, 4, 1, off_pix), (277, 3, 1, 3), (278, 4, 1, h), (279, 4, 1, len(pix)), (284, 3, 1, 1),
        (34377, 7, len(ps), off_ps),
    ]
    ifd = struct.pack("<H", len(entries))
    for tag, typ, cnt, val in entries:
        if typ == 3 and cnt == 1:
            ifd += struct.pack("<HHIHH", tag, typ, cnt, val, 0)
        else:
            ifd += struct.pack("<HHII", tag, typ, cnt, val)
    ifd += struct.pack("<I", 0)
    with open(path, "wb") as f:
        f.write(b"II*\0" + struct.pack("<I", off_ifd) + bytes(pix) + struct.pack("<HHH", 8, 8, 8) + ps
                + (b"\0" if len(ps) % 2 else b"") + ifd)


@fixture("path.tif")
def _path_tif(path, run):
    _tiff_with_path(path)


@check("O12", SEC, "Image Path contours follow a clipping path saved in a TIFF",
       notes="Image Path contours follow clipping paths in PSD, JPEG and TIFF", items=[105, 106],
       part="a PSD and a JPEG with a saved path from Photoshop wrap the same way")
def o12(c):
    doc1(c)
    _wrap_page(c)
    g = placed(c, (100, 100, 300, 300), "path.tif")
    r = c.x("object.textWrap", {"ids": [g["id"]], "mode": "contour", "contour": "photoshopPath", "offset": 0})
    c.ev("textWrap result", r)
    bb = wrap_outline_bbox(c, g["id"])
    c.ev("outline bbox (frame 100..300, path 150..200 at 72 ppi)", bb)
    c.expect(bb is not None and bb[2] - bb[0] < 120 and bb[0] > 110, "the outline follows the saved path, not the frame")
    # A picture with no saved path falls back to the frame without failing.
    g2 = placed(c, (350, 100, 450, 200))
    r2 = c.x("object.textWrap", {"ids": [g2["id"]], "mode": "contour", "contour": "photoshopPath", "contourPath": "Path 1"})
    c.ev("Image Path on a PNG with no path", r2)


@check("O13", SEC, "Distribute Spacing with a typed gap and Distribute by edges",
       notes="Distributes by edges or by spacing with a typed gap", items=[64, 65])
def o13(c):
    doc1(c)
    ids = [rect(c, r, fill=CYAN)["id"] for r in ((40, 40, 90, 90), (130, 40, 230, 90), (300, 40, 320, 90))]
    c.x("object.distribute", {"ids": ids, "axis": "horizontal", "by": "spacing", "spacing": 10})
    bs = sorted((bounds(c, i) for i in ids), key=lambda b: b[0])
    gaps = [round(bs[i + 1][0] - bs[i][2], 2) for i in range(2)]
    c.ev("gaps after Distribute Spacing 10", gaps)
    c.expect(all(abs(g - 10) < 0.1 for g in gaps), "neighbour gaps are 10 pt")
    c.x("object.distribute", {"ids": ids, "edge": "left", "spacing": 100})
    bs = sorted((bounds(c, i) for i in ids), key=lambda b: b[0])
    lefts = [round(bs[i + 1][0] - bs[i][0], 2) for i in range(2)]
    c.ev("left-edge steps after Distribute Left 100", lefts)
    c.expect(all(abs(g - 100) < 0.1 for g in lefts), "left edges are 100 pt apart")
    c.x("object.align", {"ids": ids, "edge": "left", "to": "page"})
    xs = [bounds(c, i)[0] for i in ids]
    c.expect(all(abs(x - xs[0]) < 0.1 for x in xs), "Align To Page, Left lines them up on one edge", xs)


manual("O14", SEC, "Align To is offered with nothing selected", notes="Align To works with nothing selected", items=[66],
       reason="panel widget state: with nothing selected, the Align panel's Align To menu is still shown and can be changed")


@check("O15", SEC, "Creating frames stays fast as the document grows", notes="Creating frames stays fast in large documents")
def o15(c):
    doc1(c)
    times = []
    for k in range(3):
        t0 = time.time()
        for i in range(100):
            j = k * 100 + i
            c.x("frame.create", {"rect": [10 + (j % 30) * 18, 10 + (j // 30) * 18, 24 + (j % 30) * 18, 24 + (j // 30) * 18]})
        times.append(round(time.time() - t0, 3))
    c.ev("seconds per 100 frames: first, second, third hundred", times)
    c.expect(times[2] < times[0] * 2 + 0.5, "the third hundred takes no more than about twice the first")


def _text_x_beside(c, name, band):
    """Left edge of the text ink in a horizontal band right of an obstacle."""
    bb = c.ink(name, band, scale=4)
    return None if bb is None else bb[0]


@check("O16", SEC, "Wrap offsets start at the outer edge of the stroke", notes="Offsets start at the outer edge of the stroke")
def o16(c):
    doc1(c)
    _wrap_page(c)
    r = rect(c, (36, 120, 150, 220))
    c.x("object.textWrap", {"ids": [r["id"]], "mode": "boundingBox", "offset": 6})
    c.x("object.stroke", {"ids": [r["id"]], "swatch": CYAN, "weight": 0, "align": "center"})
    a = _text_x_beside(c, "no-stroke", (140, 135, 400, 205))
    c.x("object.stroke", {"ids": [r["id"]], "swatch": CYAN, "weight": 10, "align": "center"})
    b = _text_x_beside(c, "stroke-10", (140, 135, 400, 205))
    c.ev("text left edge beside the frame: stroke 0 / 10 (centre)", [a, b])
    c.expect(a is not None and b is not None and b - a > 4, "a 10 pt centred stroke pushes the text about 5 pt further")


@check("O17", SEC, "Contour wrap offsets in a scaled text frame match bounding-box offsets",
       notes="Offsets are right in scaled text frames")
def o17(c):
    doc1(c)
    t = c.frame(WORDS * 12, rect=(36, 36, 236, 236))
    c.x("transform.set", {"ids": [t["id"]], "scaleX": 200, "scaleY": 200, "ref": 0})
    c.ev("text frame bounds after scaling 200%", bounds(c, t["id"]))
    r = rect(c, (36, 120, 150, 220))
    c.x("object.textWrap", {"ids": [r["id"]], "mode": "boundingBox", "offset": 10})
    a = _text_x_beside(c, "bbox", (140, 135, 436, 205))
    c.x("object.textWrap", {"ids": [r["id"]], "mode": "contour", "contour": "graphicFrame", "offset": 10})
    b = _text_x_beside(c, "contour", (140, 135, 436, 205))
    c.ev("text left edge: bounding box / contour", [a, b])
    c.expect(a is not None and b is not None and abs(a - b) < 1.5, "both wraps leave the same gap")


@check("O18", SEC, "Contour wrap with huge path coordinates stays fast",
       notes="Contour wrap with huge path coordinates stays fast")
def o18(c):
    doc1(c)
    _wrap_page(c)
    r = rect(c, (100, 100, 200, 200))
    c.x("object.textWrap", {"ids": [r["id"]], "mode": "contour", "contour": "graphicFrame", "offset": 2})
    huge = 1e15
    path = [{"closed": True, "anchors": [
        {"p": [100, 100], "out": [huge, -huge]}, {"p": [200, 100], "in": [-huge, huge]},
        {"p": [200, 200], "out": [huge, huge]}, {"p": [100, 200], "in": [-huge, -huge]}]}]
    t0 = time.time()
    r2, err = c.try_x("object.textWrapPath", {"id": r["id"], "path": path})
    c.ev("set huge path", err or "ok")
    c.render("huge")
    dt = time.time() - t0
    c.ev("seconds to set the path and render", round(dt, 2))
    c.expect(dt < 10, "it finishes within 10 s")


manual("O19", SEC, "IDML: text wraps around a placed graphic's stored boundary",
       notes="Text wraps around a placed graphic's stored boundary",
       reason="needs an IDML from InDesign with TextWrapPreference PathGeometry on an untraceable placed graphic")


def _side_wrap(c):
    """Text frame and a cyan obstacle over its left half with a bounding-box wrap -> (frame, obstacle, lines without wrap)."""
    t = c.frame(WORDS * 6, rect=(36, 36, 300, 500))
    base = lines(c, t["story"])
    r = rect(c, (36, 100, 170, 260), fill=CYAN)
    c.x("object.textWrap", {"ids": [r["id"]], "mode": "boundingBox", "offset": 0})
    return t, r, base


@check("O20", SEC, "A group's text wrap doesn't act on the frames inside it", notes="Text wraps around frames in the same group")
def o20(c):
    doc1(c)
    t, r, base = _side_wrap(c)
    member = lines(c, t["story"])
    out = c.frame(WORDS * 6, rect=(250, 36, 560, 500))
    out_base = lines(c, out["story"])
    c.x("object.group", {"ids": [t["id"], r["id"]]})
    grp = next((it["id"] for it in iter_items(c.inspect()) if "group" in str(it.get("kind", "")).lower()), None)
    if grp is None:
        c.fail("no group item after object.group")
    c.ev("lines of the frame in the group: no wrap / member's wrap", [base, member])
    c.x("object.textWrap", {"ids": [r["id"]], "mode": "none"})
    c.x("object.textWrap", {"ids": [grp], "mode": "boundingBox", "offset": 0})
    inside, outside = lines(c, t["story"]), lines(c, out["story"])
    c.ev("with the group's wrap: lines inside / outside (outside before)", [inside, outside, out_base])
    c.eq(inside, base, "the group's own wrap leaves its member frame alone")
    c.expect(outside != out_base, "it still wraps a frame outside the group")


@check("O21", SEC, "Objects on a hidden layer keep wrapping unless the layer suppresses it",
       notes="Hidden-layer objects wrap unless the layer suppresses it")
def o21(c):
    doc1(c)
    t, r, base = _side_wrap(c)
    layer = c.x("layer.new", {"name": "Wrap layer"})["id"]
    c.x("object.setLayer", {"ids": [r["id"]], "layer": layer})
    on = lines(c, t["story"])
    c.x("layer.set", {"id": layer, "visible": False})
    hidden = lines(c, t["story"])
    c.x("layer.set", {"id": layer, "suppressWrapWhenHidden": True})
    supp = lines(c, t["story"])
    c.ev("lines: no wrap / wrap visible / layer hidden / hidden + suppress", [base, on, hidden, supp])
    c.expect(on > base, "the wrap pushes text down (more lines)")
    c.eq(hidden, on, "hidden layer: the object still wraps")
    c.eq(supp, base, "with Suppress Text Wrap When Layer Is Hidden it stops")


def _cyan_box(px, w, h, step=2):
    x0 = y0 = 10 ** 9
    x1 = y1 = -1
    for y in range(0, h, step):
        for x in range(0, w, step):
            if tone(px(x, y)) == "c":
                x0, y0, x1, y1 = min(x0, x), min(y0, y), max(x1, x), max(y1, y)
    return None if x1 < 0 else (x0, y0, x1, y1)


@check("O22", SEC, "Text after a lowered inline graphic flows below it", notes="Text after a lowered inline graphic flows below it")
def o22(c):
    doc1(c)
    t = c.frame("Before " + WORDS * 8, rect=(36, 36, 400, 600))
    g = rect(c, (450, 36, 510, 96), fill=CYAN)
    c.x("object.textWrap", {"ids": [g["id"]], "mode": "jumpObject", "offset": 0})
    c.x("anchored.insert", {"ids": [g["id"]], "story": t["story"], "pos": 7, "position": "inline", "yOffset": -60})
    sc = 2
    path = c.render("lowered", scale=sc)
    from harness.fixtures import png_pixels, ink_bbox
    w, h, _, _ = png_pixels(path)
    px = reader(path)
    box = _cyan_box(px, w, h)
    c.ev("graphic's box (px at scale 2)", box)
    if box is None:
        c.fail("the inline graphic isn't drawn")
    c.expect(box[1] > 36 * sc + 20, "the graphic sits lowered below its line", box)
    inside = ink_bbox(path, 128, (box[0] + 2, box[1] + 2, box[2] - 2, box[3] - 2))
    c.expect(inside is None, "no text is drawn over the graphic", inside)
    below = ink_bbox(path, 128, (36 * sc, box[3] + 2, 400 * sc, h))
    c.expect(below is not None, "text continues below the graphic", below)


# -- selection and handles (window) -------------------------------------------------------

@check("O23", SEC, "A turned object's handles sit on its turned outline and resize along its axes",
       notes="Selection box and handles of a turned object turn with it", window=True,
       part="look at the screenshot: the selection box is turned with the frame")
def o23(c):
    import math
    doc1(c)
    f = rect(c, (200, 200, 400, 300), fill=CYAN)
    c.x("transform.rotate", {"ids": [f["id"]], "angle": 30})
    rot0 = c.x("transform.info", {"ids": [f["id"]]}).get("rotation")
    b0 = bounds(c, f["id"])
    c.select([f["id"]])
    tool(c, "selection")
    c.shot("turned-selection")
    cx, cy = (b0[0] + b0[2]) / 2, (b0[1] + b0[3]) / 2
    hits = {}
    for sign in (1, -1):
        a = math.radians(30 * sign)
        hx, hy = cx + 100 * math.cos(a), cy - 100 * math.sin(a)
        cur = c.ui("ui.pointer", {"events": [{"kind": "move", "x": hx, "y": hy}]}).get("cursor")
        hits[sign] = (hx, hy, cur)
    c.ev("cursor at the turned right-handle candidates", hits)
    sign = next((s for s, v in hits.items() if v[2] and "resize" in str(v[2]).lower()), None)
    if sign is None:
        c.fail("no resize cursor at either turned right-side handle position")
    hx, hy, _ = hits[sign]
    a = math.radians(30 * sign)
    drag(c, (hx, hy), (hx + 40 * math.cos(a), hy - 40 * math.sin(a)))
    info = c.x("transform.info", {"ids": [f["id"]]})
    c.ev("rotation before / after", [rot0, info.get("rotation")])
    c.expect(abs((info.get("rotation") or 0) - (rot0 or 0)) < 0.5, "the drag kept the rotation (resized along its own axis)")
    c.expect(bounds(c, f["id"]) != b0, "the frame resized")


@check("O24", SEC, "A slanted frame's X runs corner to corner", notes="A slanted frame's X mark runs corner to corner",
       window=True, part="look at the screenshot: the empty frame's X joins its slanted corners")
def o24(c):
    doc1(c)
    f = c.x("frame.create", {"rect": [200, 200, 300, 400], "content": "graphic"})
    c.x("transform.shear", {"ids": [f["id"]], "angle": 45})
    c.ev("shear", c.x("transform.info", {"ids": [f["id"]]}).get("shear"))
    c.shot("slanted-x")


@check("O25", SEC, "A short handle drag resizes on the first try", notes="Resizing and drawing frames work on the first drag",
       window=True)
def o25(c):
    doc1(c)
    f = rect(c, (200, 200, 300, 300), fill=CYAN)
    c.select([f["id"]])
    tool(c, "selection")
    drag(c, (300, 300), (304, 304), steps=1)
    b = bounds(c, f["id"])
    c.expect(b[2] > 302, "a 4 pt drag on the corner handle resized the frame", b)
    tool(c, "rectangleFrame")
    n0 = sum(1 for _ in iter_items(c.inspect()))
    drag(c, (400, 400), (460, 450), steps=1)
    n1 = sum(1 for _ in iter_items(c.inspect()))
    c.expect(n1 == n0 + 1, "the first drag with the frame tool draws a frame", [n0, n1])


@check("O26", SEC, "Object handles win over a guide under them", notes="Object handles win over nearby guides", window=True)
def o26(c):
    doc1(c)
    f = rect(c, (200, 200, 300, 300), fill=CYAN)
    c.x("guide.add", {"orientation": "vertical", "position": 300})
    g0 = c.x("guide.list")
    c.select([f["id"]])
    tool(c, "selection")
    drag(c, (300, 250), (340, 250))
    b = bounds(c, f["id"])
    g1 = c.x("guide.list")
    c.ev("guides before / after", [g0, g1])
    c.expect(b[2] > 330, "the side handle resized the frame", b)
    c.expect([g.get("position") for g in g0] == [g.get("position") for g in g1], "the guide didn't move")


@check("O27", SEC, "Direct Selection shows a pressed anchor point as selected",
       notes="Direct Selection shows a pressed anchor point as selected", window=True)
def o27(c):
    doc1(c)
    f = rect(c, (200, 200, 300, 300), fill=CYAN)
    c.x("selection.set", {"ids": []})
    tool(c, "directSelection")
    c.ui("ui.pointer", {"events": [{"kind": "down", "x": 300, "y": 200}]})
    sel = c.inspect().get("selection") or {}
    c.ui("ui.pointer", {"events": [{"kind": "up", "x": 300, "y": 200}]})
    c.ev("selection while pressed", sel)
    c.expect(bool(sel.get("anchors")), "the pressed point is in selection.anchors")


@check("O28", SEC, "A click inside an empty unfilled frame reaches the object behind",
       notes="A click in an empty unfilled frame reaches objects behind", items=[67, 68, 69], window=True)
def o28(c):
    doc1(c)
    back = rect(c, (100, 100, 300, 300), fill=CYAN)
    front = c.x("frame.create", {"rect": [150, 150, 250, 250], "content": "unassigned"})
    c.x("object.fill", {"ids": [front["id"]], "swatch": "[None]"})
    tool(c, "selection")
    c.x("selection.set", {"ids": []})
    click(c, (200, 200))
    c.eq(selected(c), [back["id"]], "a click inside the empty front frame selects the one behind")
    click(c, (250, 200))
    c.eq(selected(c), [front["id"]], "a click on its outline selects the front frame")
    filled = rect(c, (400, 100, 500, 200), fill=YELLOW)
    click(c, (450, 150))
    c.eq(selected(c), [filled["id"]], "a filled frame still selects anywhere inside")


@check("O29", SEC, "Repeated rotations of an uneven shape keep its position", notes="Repeated rotations keep position")
def o29(c):
    doc1(c)
    f = c.x("frame.create", {"rect": [100, 100, 220, 190], "shape": "polygon", "sides": 3})
    b0 = bounds(c, f["id"])
    for _ in range(12):
        c.x("transform.rotate", {"ids": [f["id"]], "angle": 30})
    b = bounds(c, f["id"])
    c.ev("bounds before / after 12 × 30°", [b0, b])
    c.expect(close(b, b0, 0.5), "a full turn in 12 steps brings it back where it was")
    for _ in range(4):
        c.x("transform.set", {"ids": [f["id"]], "rotation": 45})
        c.x("transform.set", {"ids": [f["id"]], "rotation": 0})
    c.expect(close(bounds(c, f["id"]), b0, 0.5), "setting the rotation back and forth keeps it in place too", bounds(c, f["id"]))


# -- fitting -------------------------------------------------------------------------------

def _fit_text(c, align, text="Centred title"):
    f = c.frame(text, rect=(36, 36, 500, 100))
    c.select_all_text(f["story"])
    c.x("type.para", {"attrs": {"align": align}})
    ink0 = c.ink(f"{align}-before", (36, 36, 500, 100), scale=4)
    b0 = bounds(c, f["id"])
    c.x("object.fit", {"mode": "fitFrameToContent", "ids": [f["id"]]})
    ink1 = c.ink(f"{align}-after", (30, 30, 506, 106), scale=4)
    return b0, bounds(c, f["id"]), ink0, ink1


@check("O30", SEC, "Fit Frame to Content keeps centred and right-aligned text in place",
       notes="Centred and right-aligned text stays in place", items=[70, 71, 73])
def o30(c):
    doc1(c)
    for align in ("center", "right", "left"):
        b0, b1, i0, i1 = _fit_text(c, align)
        c.ev(f"{align}: frame before / after, ink before / after", [b0, b1, i0, i1])
        c.expect(b1[2] - b1[0] < b0[2] - b0[0] - 50, f"{align}: the frame closed around the text")
        c.expect(close(i0, i1, 0.6), f"{align}: the text stays where it was")
        c.x("edit.undo")


@check("O31", SEC, "Fit Frame to Content leaves an overfull table where it is",
       notes="Overfull tables and lines are left alone", items=[72])
def o31(c):
    doc1(c)
    f = c.frame("", rect=(100, 36, 160, 200), caret=True)
    t = c.x("table.insert", {"rows": 2, "cols": 1})
    c.x("table.setColumnWidth", {"story": t["story"], "table": t["table"], "rows": [0, 1], "cols": [0, 0], "width": 120})
    c.select_all_text(f["story"])
    c.x("type.para", {"attrs": {"align": "center"}})
    r0 = c.x("table.goToRow", {"row": 1, "story": t["story"], "table": t["table"]}).get("rowBounds")
    c.x("object.fit", {"mode": "fitFrameToContent", "ids": [f["id"]]})
    r1 = c.x("table.goToRow", {"row": 1, "story": t["story"], "table": t["table"]}).get("rowBounds")
    c.ev("row 1 bounds before / after", [r0, r1])
    c.expect(bool(r0 and r1) and abs(r0[0] - r1[0]) < 0.5, "the table didn't jump sideways")


@check("O32", SEC, "Fit Frame to Content measures a hanging indent", notes="Hanging indents are measured")
def o32(c):
    doc1(c)
    f = c.frame("1.\tHanging item text", rect=(36, 36, 500, 100))
    c.select_all_text(f["story"])
    c.x("type.para", {"attrs": {"leftIndent": 24, "firstLineIndent": -24, "align": "center"}})
    i0 = c.ink("hang-before", (30, 30, 506, 106), scale=4)
    c.x("object.fit", {"mode": "fitFrameToContent", "ids": [f["id"]], "ref": 4})
    b = bounds(c, f["id"])
    i1 = c.ink("hang-after", (30, 30, 506, 106), scale=4)
    c.ev("frame after; ink before / after", [b, i0, i1])
    c.expect(bool(i1) and i1[0] >= b[0] - 0.5 and i1[2] <= b[2] + 0.5, "the text, hanging part included, is inside the frame")
    c.expect(c.story(f["story"]).get("overset") is None, "nothing is overset")


@check("O33", SEC, "Width auto-size counts paragraph indents", notes="Width auto-size includes paragraph indents")
def o33(c):
    doc1(c)
    f = c.frame("Indented line", rect=(36, 36, 400, 100))
    c.select_all_text(f["story"])
    c.x("type.para", {"attrs": {"leftIndent": 30, "rightIndent": 30}})
    c.x("object.textFrameOptions", {"ids": [f["id"]], "autoSize": "widthOnly"})
    b = bounds(c, f["id"])
    ink = c.ink("autosize", (30, 30, 406, 106), scale=4)
    c.ev("frame / ink", [b, ink])
    c.expect(c.story(f["story"]).get("lines") == 1 and c.story(f["story"]).get("overset") is None, "one line, not overset")
    c.expect(bool(ink) and (b[2] - b[0]) >= (ink[2] - ink[0]) + 58, "the frame is the text width plus both indents")


@check("O34", SEC, "Auto-Fit pictures refit when W, H or a gap changes",
       notes="Auto-Fit pictures refit on width, height or gap changes", items=[60, 61, 62, 63])
def o34(c):
    doc1(c)
    g = placed(c, (36, 36, 300, 200))
    c.x("object.fittingOptions", {"ids": [g["id"]], "autoFit": True, "fitting": "fillProportionally", "crop": 0})

    def covered(name):
        b = bounds(c, g["id"])
        px = reader(c.render(name, scale=2))
        pts = [(b[0] + 2, b[1] + 2), (b[2] - 2, b[1] + 2), (b[0] + 2, b[3] - 2), (b[2] - 2, b[3] - 2)]
        ok = all(sum(px(x * 2, y * 2)[:3]) < 740 for x, y in pts)
        c.ev(f"{name}: frame, corner pixels", [b, [px(x * 2, y * 2) for x, y in pts]])
        return ok
    c.expect(covered("start"), "the picture fills the frame")
    c.x("transform.set", {"ids": [g["id"]], "width": 450, "ref": 0})
    c.expect(covered("after-W"), "after a new W the picture fills it again")
    c.x("transform.set", {"ids": [g["id"]], "height": 400, "ref": 0})
    c.expect(covered("after-H"), "after a new H the picture fills it again")
    c.x("transform.set", {"ids": [g["id"]], "x": 100, "ref": 0})
    c.expect(covered("after-move"), "after moving by X the picture moves with it")
    b = bounds(c, g["id"])
    g2 = placed(c, (b[2] + 20, b[1], b[2] + 120, b[3]))
    c.x("object.fittingOptions", {"ids": [g2["id"]], "autoFit": True, "fitting": "fillProportionally"})
    r = c.x("gap.move", {"at": [b[2] + 10, (b[1] + b[3]) / 2], "delta": -40})
    c.ev("gap.move", r)
    c.expect(covered("after-gap"), "after moving the gap the picture beside it fills its frame again")


# -- threads and strokes -------------------------------------------------------------------

@check("O35", SEC, "Thread indicators start and end at the ports",
       notes="Thread indicators start and end at the right points", window=True,
       part="look at the screenshot (View › Show Text Threads): the thread line runs from the out port to the in port")
def o35(c):
    doc1(c)
    a = c.frame(WORDS * 20, rect=(36, 36, 200, 200))
    b = c.x("frame.create", {"rect": [300, 300, 460, 460], "content": "text"})
    c.x("text.thread", {"from": a["id"], "to": b["id"]}) if c.has_cmd("text.thread") else c.blocked("no text.thread command")
    c.ui("ui.set", {"textThreads": True})
    c.select([a["id"]])
    c.shot("threads")


@check("O36", SEC, "Hovering a text frame's out port shows the port cursor",
       notes="Hover shows a text frame's outflow port", window=True, part="the out port is drawn while hovered")
def o36(c):
    doc1(c)
    a = c.frame(WORDS * 20, rect=(36, 36, 200, 200))
    tool(c, "selection")
    c.select([a["id"]])
    cur = c.ui("ui.pointer", {"events": [{"kind": "move", "x": 200, "y": 190}]}).get("cursor")
    away = c.ui("ui.pointer", {"events": [{"kind": "move", "x": 120, "y": 120}]}).get("cursor")
    c.ev("cursor on the out port / inside the frame", [cur, away])
    c.expect(cur != away, "the out port has a cursor of its own")
    c.shot("outport")


manual("O37", SEC, "Imported dashed strokes without a stored pattern stay dashed",
       notes="Dashed strokes without a stored pattern stay dashed",
       reason="needs an IDML stroke on StrokeStyle/$ID/Dashed, which stores no dash array; object.stroke itself requires a pattern")


@check("O38", SEC, "Zero dash patterns and unknown stroke styles are refused",
       notes="Zero dash patterns and unknown stroke styles are refused")
def o38(c):
    doc1(c)
    f = rect(c, (100, 100, 200, 200))
    c.x("object.stroke", {"ids": [f["id"]], "weight": 2, "swatch": "[Black]"})
    before = c.item(f["id"]).get("stroke")
    c.x_err("object.stroke", {"ids": [f["id"]], "type": {"kind": "dashed", "pattern": [0, 0]}})
    c.x_err("object.stroke", {"ids": [f["id"]], "type": {"kind": "style", "name": "No Such Style"}})
    c.x_err("style.object.create", {"name": "Bad", "stroke": {"type": {"kind": "dashed", "pattern": [0, 0]}}})
    c.eq(c.item(f["id"]).get("stroke"), before, "the frame's stroke is unchanged")
    c.x("object.stroke", {"ids": [f["id"]], "type": {"kind": "dashed", "pattern": [4, 2]}})


# -- form fields and dialogs ------------------------------------------------------------------

@check("O39", SEC, "Copied form fields get their own free name", notes="Copied form fields get their own free name",
       items=[91, 92, 93])
def o39(c):
    doc1(c)
    f = rect(c, (100, 100, 250, 130))
    c.x("form.set", {"ids": [f["id"]], "kind": "textField", "name": "Email"})
    c.select([f["id"]])
    c.x("edit.duplicate")
    c.select([f["id"]])
    c.x("edit.copy")
    c.x("edit.paste")
    layer = c.item(f["id"]).get("layer")
    c.x("layer.duplicate", {"id": layer})
    g = c.x("frame.create", {"rect": [100, 300, 250, 330]})
    c.x("form.set", {"ids": [g["id"]], "kind": "textField", "name": "text_18446744073709551615"})
    c.select([g["id"]])
    r, err = c.try_x("edit.duplicate")
    c.expect(err is None, "duplicating a field numbered at the counter's limit works", err)
    names = [x.get("name") for x in c.x("form.list")]
    c.ev("field names", names)
    c.expect(len(names) == len(set(names)), "every field has its own name")
    c.expect({"Email", "Email 2", "Email 3"} <= set(names), "copies are numbered Email 2, Email 3")
    c.expect(len(names) >= 8, "the layer copy's fields are listed too", len(names))


manual("O40", SEC, "Rectangle dialog keeps OK disabled until W and H are measurements",
       notes="Rectangle dialog keeps OK disabled until values are measurements",
       reason="dialog state: Rectangle tool, click once, type abc in Width: OK is disabled; 10 mm: OK works")


@check("O41", SEC, "Unlock All and Show All on Spread reach parent-spread objects",
       notes="Unlock All and Show All on Spread change parent-spread objects", items=[45, 46, 47, 48])
def o41(c):
    c.new_doc(facingPages=False)
    keep = c.x("frame.create", {"rect": [300, 300, 360, 360]})
    c.x("object.setFlags", {"ids": [keep["id"]], "locked": True})
    par = {"kind": "parent", "index": 0}
    p1 = c.x("frame.create", {"rect": [36, 36, 100, 100], "spread": par})
    p2 = c.x("frame.create", {"rect": [136, 36, 200, 100], "spread": par})
    c.x("object.fill", {"ids": [p2["id"]], "swatch": "[Black]"})
    c.x("object.setFlags", {"ids": [p1["id"]], "locked": True})
    c.x("object.setFlags", {"ids": [p2["id"]], "hidden": True})
    # Select All skips locked objects: it is the lock readback (commands given ids act on locked ones).
    c.x("layout.parents.edit", {"on": True})
    c.x("edit.selectAll")
    sel0 = selected(c)
    c.ev("Select All on the parent before Unlock All", sel0)
    if p1["id"] in sel0:
        c.blocked("Select All picks the locked parent frame, so the lock can't be read back")
    c.expect(c.ink("hidden", (130, 30, 206, 106)) is None, "the hidden parent frame isn't drawn before Show All")
    c.x("object.unlockAll")
    c.x("object.showAll")
    c.x("edit.selectAll")
    sel1 = selected(c)
    c.ev("Select All on the parent after Unlock All and Show All", sel1)
    c.expect(p1["id"] in sel1, "after Unlock All the parent's locked frame is selectable")
    c.expect(c.ink("shown", (130, 30, 206, 106)) is not None, "after Show All the parent's hidden frame is drawn")
    c.x("layout.parents.edit", {"on": False})
    c.x("edit.selectAll")
    c.expect(keep["id"] not in selected(c), "the document page's locked frame stays locked", selected(c))


@check("O42", SEC, "A caption link to a non-text object gets its own error",
       notes="Caption linked to a non-text object gets its own error")
def o42(c):
    doc1(c)
    host, g, cap = _anchor_pair(c)
    g2 = placed(c, (450, 200, 500, 250))
    n = c.story(host["story"])["length"]
    c.x("anchored.insert", {"ids": [g2["id"]], "story": host["story"], "pos": n, "position": "inline"})
    m1 = c.x_err("anchored.linkCaption", {"image": g, "caption": g2["id"]})
    c.expect("text" in m1.lower() and "unique" not in m1.lower(), "linking a picture as a caption names the text problem", m1)
    c.x("anchored.linkCaption", {"image": g, "caption": cap})
    m2 = c.x_err("anchored.linkCaption", {"image": g2["id"], "caption": cap})
    c.expect(m1 != m2, "a caption claimed twice gets a different message", m2)
