"""Pages, guides, layout and books.

Page geometry comes from document.inspect (spreads[].pages[]: bounds, margins, side, parent)
and layout.documentSetup {} (reads the setup without changing it). Item and guide coordinates
are spread coordinates.
"""

import os

from harness.runner import check, manual, find_key
from harness.fixtures import ink_bbox
from .outfiles import Pdf, make_book, saved_json, wh

SEC = "pages"


def pages_of(doc):
    return [p for sp in doc.get("spreads") or [] for p in sp.get("pages") or []]


def page_wh(p):
    b = p["bounds"]
    return (round(b[2] - b[0], 2), round(b[3] - b[1], 2))


def spread_of_page(doc, index):
    for sp in doc.get("spreads") or []:
        for p in sp.get("pages") or []:
            if p.get("index") == index:
                return sp
    return None


def setup(c):
    return c.x("layout.documentSetup", {})


# -- Adjust Layout ------------------------------------------------------------------

@check("P01", SEC, "Adjust Layout rescales page size, margins, bleed and guides",
       notes=["Adjust Layout (File menu, Alt+Shift+P)", "Rescales page size, margins, bleed and guides"],
       items=[])
def p01(c):
    meta = c.run.commands.get("layout.adjust") or {}
    c.ev("menu, shortcut", [meta.get("menu"), meta.get("shortcut")])
    c.expect("File" in (meta.get("menu") or []), "Adjust Layout is in the File menu", meta.get("menu"))
    c.expect(str(meta.get("shortcut", "")).replace(" ", "").lower() in ("alt+shift+p", "shift+alt+p"),
             "the shortcut is Alt+Shift+P", meta.get("shortcut"))
    c.new_doc(pages=1, facingPages=False, margins=36, bleed=9)
    c.x("guide.add", {"orientation": "vertical", "position": 100})
    before = setup(c)
    g0 = c.x("guide.list", {})
    after = c.x("layout.adjust", {"width": 1224, "height": 1584, "autoAdjustMargins": True, "bleed": 18})
    g1 = c.x("guide.list", {})
    c.ev("setup before", before)
    c.ev("setup after", after)
    c.expect(after["width"] > before["width"] and after["height"] > before["height"], "the page is bigger")
    c.expect(after["margins"]["top"] > before["margins"]["top"], "margins grew with the page", after["margins"])
    c.expect(after["bleed"][0] > before["bleed"][0], "the bleed changed", after["bleed"])
    p0 = g0[0]["position"] if g0 else None
    p1 = g1[0]["position"] if g1 else None
    c.ev("guide position before/after", [p0, p1])
    c.expect(p0 is not None and p1 is not None and p1 > p0, "the ruler guide moved out with the page")


@check("P02", SEC, "Adjust Layout rescales text", notes="Rescales text too")
def p02(c):
    c.new_doc(pages=1, facingPages=False)
    f = c.frame("Hello", rect=(100, 100, 300, 200))
    c.select_text(f["story"], 0, 5)
    s0 = (c.attrs().get("chars") or {}).get("size")
    b0 = c.item(f["id"])["bounds"]
    c.x("edit.deselectAll")
    c.x("layout.adjust", {"width": 1224, "height": 1584, "adjustFontSize": True})
    c.select_text(f["story"], 0, 5)
    s1 = (c.attrs().get("chars") or {}).get("size")
    b1 = c.item(f["id"])["bounds"]
    c.ev("type size before/after", [s0, s1])
    c.ev("frame before/after", [b0, b1])
    c.expect(isinstance(s0, (int, float)) and isinstance(s1, (int, float)) and s1 > s0, "the type got bigger")
    c.expect(b1[2] - b1[0] > b0[2] - b0[0], "the frame got wider")


# -- Split Spread ----------------------------------------------------------------------

def facing4(c):
    c.new_doc(pages=4, facingPages=True, margins={"top": 36, "bottom": 36, "inside": 20, "outside": 50}, bleed=9)


@check("P03", SEC, "Split Spread: each page its own spread, keeping side, margins, objects and guides",
       notes=["Split Spread into Single Pages", "Each page gets its own spread",
              "Pages keep margins, side, objects and guides"], items=[74, 75])
def p03(c):
    facing4(c)
    # Spread 1 holds pages 2 and 3; page 3 is x 612..1224.
    fr = c.x("frame.create", {"spread": 1, "rect": [700, 100, 800, 200], "content": "graphic"})
    c.x("guide.add", {"orientation": "vertical", "position": 900, "spread": 1})
    d0 = c.inspect()
    p3_0 = next(p for p in pages_of(d0) if p["index"] == 2)
    n0 = len(d0["spreads"])
    r = c.x("layout.pages.splitSpread", {"page": 3})
    c.ev("splitSpread", r)
    d1 = c.inspect()
    n1 = len(d1["spreads"])
    c.expect(n1 == n0 + 1, f"spreads went from {n0} to {n0 + 1}", n1)
    c.expect(all(len(sp["pages"]) == 1 for sp in d1["spreads"]), "every spread holds one page",
             [len(sp["pages"]) for sp in d1["spreads"]])
    c.expect(d1["settings"].get("facingPages") is True, "facing pages stay on", d1["settings"].get("facingPages"))
    sides = [p.get("side") for p in pages_of(d1)]
    c.ev("sides after", sides)
    c.expect(sides[1] == "left" and sides[2] == "right", "pages 2 and 3 keep their sides", sides)
    p3 = next(p for p in pages_of(d1) if p["index"] == 2)
    c.expect(p3["margins"] == p3_0["margins"], "page 3 keeps its margins", [p3_0["margins"], p3["margins"]])
    sp3 = spread_of_page(d1, 2)
    ids = [it["id"] for it in sp3.get("items") or []]
    c.expect(fr["id"] in ids, "the object is on page 3's spread", ids)
    if fr["id"] in ids:
        b = next(it for it in sp3["items"] if it["id"] == fr["id"])["bounds"]
        pb = p3["bounds"]
        c.expect(pb[0] <= b[0] and b[2] <= pb[2], "the object is still on page 3", [b, pb])
    gl = c.x("guide.list", {"spread": sp3["index"]})
    c.ev("guides on page 3's spread", gl)
    c.expect(any(g.get("orientation") == "vertical" for g in gl), "the ruler guide came along")
    c.x_err("layout.pages.splitSpread", {"spread": 99})


@check("P04", SEC, "Split Spread: single-page export has no neighbour in the spine bleed",
       notes="Single-page PDFs get bleed on all four sides", items=[75])
def p04(c):
    facing4(c)
    # Page 2 (left of spread 1) filled black, past its bleed; page 3 left empty.
    rect = c.x("frame.create", {"spread": 1, "rect": [-9, -9, 612, 801], "content": "unassigned"})
    c.x("object.fill", {"swatch": "[Black]", "ids": [rect["id"]]})
    before = c.x("file.exportPng", {"path": c.out("before.png"), "pages": "3", "ppi": 72, "bleed": True})
    c.x("layout.pages.splitSpread", {"page": 3})
    after = c.x("file.exportPng", {"path": c.out("after.png"), "pages": "3", "ppi": 72, "bleed": True})
    pdf = c.x("file.exportPdf", {"path": c.out("page3.pdf"), "pages": "3", "bleed": True})
    pb = before["files"][0]["path"]
    pa = after["files"][0]["path"]
    w, h = after["files"][0]["width"], after["files"][0]["height"]
    strip = (0, 20, 7, h - 20)        # the spine-side bleed strip of a right page, inside the 9 pt bleed
    ib, ia = ink_bbox(pb, 128, strip), ink_bbox(pa, 128, strip)
    c.ev("png size", [w, h])
    c.ev("ink in the spine bleed before/after the split", [ib, ia])
    c.expect(ia is None, "after the split the spine-side bleed holds nothing from page 2")
    c.expect(w >= 612 + 16 and h >= 792 + 16, "the image has bleed on both sides", [w, h])
    boxes = Pdf(pdf["path"]).media_boxes()
    c.ev("PDF MediaBox", boxes)
    c.expect(bool(boxes) and wh(boxes[0])[0] >= 612 + 17 and wh(boxes[0])[1] >= 792 + 17,
             "the PDF page is the page plus bleed on all four sides", boxes)


# -- Move pages to another document ------------------------------------------------------

@check("P05", SEC, "Move or copy pages to another open document, with objects and styles",
       notes=["Move or copy pages to another open document", "Objects and their styles come along"],
       items=[77, 78, 79, 80])
def p05(c):
    tgt = c.new_doc(pages=1, facingPages=False)["index"]
    src = c.new_doc(pages=3, facingPages=False)["index"]
    c.x("style.paragraph.create", {"name": "Moved Style"})
    c.x("swatch.create", {"name": "Moved Swatch", "color": "#11aa55"})
    f = c.frame("Text on page 2", rect=(72, 72, 300, 200), spread=1)
    c.select_text(f["story"], 0, 4)
    c.x("style.paragraph.apply", {"name": "Moved Style"})
    r = c.x("frame.create", {"spread": 1, "rect": [320, 72, 400, 200], "content": "unassigned"})
    c.x("object.fill", {"swatch": "Moved Swatch", "ids": [r["id"]]})
    res = c.x("layout.pages.moveToDocument", {"pages": "2", "document": tgt})
    c.ev("moveToDocument", res)
    c.eq(c.inspect()["pageCount"], 2, "source page count after the move")
    c.x("layout.pages.moveToDocument", {"pages": "1", "document": tgt, "deleteAfterMoving": False})
    c.eq(c.inspect()["pageCount"], 2, "source page count after a copy")
    c.x_err("layout.pages.moveToDocument", {"pages": "1", "document": 99})
    c.x("file.activate", {"index": tgt})
    d = c.inspect()
    c.eq(d["pageCount"], 3, "target page count (1 + moved + copied)")
    c.expect("Moved Style" in d["paragraphStyles"], "the paragraph style came along", d["paragraphStyles"])
    c.expect("Moved Swatch" in d["swatches"], "the swatch came along", d["swatches"])
    kinds = [it.get("kind") for sp in d["spreads"] for it in sp.get("items") or []]
    c.ev("target items", kinds)
    c.expect(len(kinds) >= 2, "the moved page's objects are in the target")
    texts = [s.get("preview", "") for s in d.get("stories") or []]
    c.expect(any("Text on page 2" in t for t in texts), "the moved text is in the target", texts)


# -- Books ----------------------------------------------------------------------------------

@check("P06", SEC, "Book: an Entire Book table of contents and chapter reordering",
       notes=["Book panel", "Table of contents can cover every chapter", "Chapters can be reordered"],
       items=[87, 88, 89],
       part="the Book panel lists the chapters and a drag reorders them")
def p06(c):
    folder = c.out("book")
    book, paths = make_book(c, folder, [{"name": f"ch{i}", "pages": 2, "heading": f"Heading of chapter {i}"}
                                        for i in (1, 2, 3)])
    c.x("book.move", {"from": 2, "to": 1})
    lst = c.x("book.list", {})
    order = [os.path.basename(d["path"]) for d in lst["documents"]]
    c.ev("order after move 2 -> 1", order)
    c.eq(order, ["ch1.designcraft", "ch3.designcraft", "ch2.designcraft"], "chapter order")
    c.expect(lst.get("numberingNeedsUpdate") is True, "the move asks for Update Numbering", lst.get("numberingNeedsUpdate"))
    pg = c.x("book.paginate", {})
    c.ev("paginate", pg)
    firsts = [d.get("firstPage") for d in c.x("book.list", {})["documents"]]
    c.ev("first pages", firsts)
    c.expect(all(isinstance(x, int) for x in firsts) and firsts == sorted(firsts) and len(set(firsts)) == 3,
             "numbering runs on through the chapters in the new order", firsts)
    c.x("book.openDocument", {"index": 0})
    c.run.opened += 1
    c.x("edit.deselectAll")
    toc = c.x("toc.generate", {"styles": ["Heading"], "title": "Contents", "scope": "entireBook"})
    c.ev("toc.generate", toc)
    txt = c.story(toc["story"])["text"] if toc.get("story") else str(find_key(toc, "text"))
    c.ev("TOC text", txt)
    c.expect(all(f"chapter {i}" in txt for i in (1, 2, 3)), "the TOC lists the headings of every chapter")
    c.expect(txt.find("chapter 3") < txt.find("chapter 2"), "the TOC follows the book order (ch3 before ch2)")


@check("P07", SEC, "Book numbering puts chapter pages on the right side",
       notes="Pages keep their side after a chapter start number changes")
def p07(c):
    folder = c.out("book")
    book, paths = make_book(c, folder, [{"name": "ch1", "pages": 3, "heading": "One"},
                                        {"name": "ch2", "pages": 2, "heading": "Two"}])
    c.x("book.paginate", {})
    firsts = [d.get("firstPage") for d in c.x("book.list", {})["documents"]]
    c.ev("first pages", firsts)
    c.x("book.openDocument", {"index": 1})
    c.run.opened += 1
    d = c.inspect()
    sides = [(p.get("name"), p.get("side")) for p in pages_of(d)]
    c.ev("chapter 2 pages (name, side)", sides)
    c.expect(bool(sides) and sides[0][1] == "left", "chapter 2 starts on an even page, on the left", sides)


# -- Parents ---------------------------------------------------------------------------------

def parent_spread(c, d, prefix):
    for sp in d.get("parents") or []:
        if str(sp.get("label", "")).startswith(prefix + "-") or sp.get("prefix") == prefix:
            return sp
    return None


@check("P08", SEC, "New Parent and Parent Options set page count, size and orientation",
       notes=["New Parent and Parent Options", "Set page count, page size and orientation"],
       part="the New Parent and Parent Options dialogs show the fields")
def p08(c):
    c.new_doc(pages=2, facingPages=True)
    r = c.x("layout.parents.new", {"pages": 3, "width": 400, "height": 600, "orientation": "landscape"})
    c.ev("layout.parents.new", r)
    pre = r.get("prefix", "B")

    def parent_pages():
        for sp in saved_json(c).get("parents") or []:
            if sp.get("id") == r.get("id") or (sp.get("parent") or {}).get("prefix") == pre:
                return sp.get("pages") or []
        c.blocked("the new parent is not in the saved document's parents")

    pp = parent_pages()
    c.ev("parent pages (w, h)", [(p.get("width"), p.get("height")) for p in pp])
    c.eq(len(pp), 3, "parent page count")
    w, h = pp[0]["width"], pp[0]["height"]
    c.expect(w > h and {round(w), round(h)} == {400, 600}, "landscape 600 x 400", (w, h))
    c.x("layout.parents.options", {"parent": pre, "pages": 1, "orientation": "portrait"})
    pp = parent_pages()
    c.ev("after Parent Options", [(p.get("width"), p.get("height")) for p in pp])
    c.eq(len(pp), 1, "parent page count after Parent Options")
    if pp:
        c.expect(pp[0]["height"] > pp[0]["width"], "portrait after Parent Options")


@check("P09", SEC, "Apply Parent to Pages takes page ranges",
       notes=['Apply Parent to Pages takes ranges such as "1-5, 8"', "`layout.pages.applyParent` accepts the same ranges"],
       part="type 1-5, 8 in the Apply Parent to Pages dialog")
def p09(c):
    c.new_doc(pages=10, facingPages=False)
    r = c.x("layout.parents.new", {})
    pre = r.get("prefix", "B")
    a = c.x("layout.pages.applyParent", {"pages": "1-5, 8", "parent": pre})
    c.ev("applyParent", a)
    parents = [p.get("parent") for p in pages_of(c.inspect())]
    c.ev("parents per page", parents)
    want = [i in (1, 2, 3, 4, 5, 8) for i in range(1, 11)]
    got = [str(p).startswith(pre + "-") for p in parents]
    c.eq(got, want, "pages 1-5 and 8 took the new parent")
    c.x_err("layout.pages.applyParent", {"pages": "3-1x", "parent": pre})


manual("P10", SEC, "Pages panel: several pages selected, a click doesn't move the view, drop line",
       notes=["Pages panel", "Shift-click or Cmd-click selects several pages", "A single click does not move the view",
              "Dragging shows a line at the drop position"],
       reason="clicks and drags on Pages panel thumbnails; the control channel doesn't report thumbnail positions")


@check("P11", SEC, "File New offers Japanese page sizes", notes="File New offers Japanese sizes such as Bunko, Shinsho and Yotsuro",
       part="the File › New dialog lists them")
def p11(c):
    pr = c.x("file.presets", {})
    pr = pr.get("presets", pr) if isinstance(pr, dict) else pr
    names = [p.get("name") for p in pr]
    c.ev("presets", names)
    mm = 72 / 25.4
    # 四六判 is listed by its reading "Shiroku"; the notes call it Yotsuro.
    want = {"Bunko": (105, 148), "Shinsho": (103, 182), "Yotsuro|Shiroku": (127, 188)}
    for n, (w, h) in want.items():
        p = next((p for p in pr if str(p.get("name", "")).split(" ")[0] in n.split("|")), None)
        c.expect(p is not None, f"{n} is offered", p and p.get("name"))
        if p:
            c.expect(abs(p["width"] - w * mm) < 1 and abs(p["height"] - h * mm) < 1, f"{n} is {w} x {h} mm",
                     [p["width"], p["height"]])
    c.new_doc(preset=next((p["name"] for p in pr if str(p.get("name", "")).startswith("Bunko")), "Bunko"))
    s = setup(c)
    c.expect(abs(s["width"] - 105 * mm) < 1, "a Bunko document is 105 mm wide", s["width"])


@check("P12", SEC, "Text frames show column guides and inset box", window=True,
       notes="Text frames show column guides and inset box with frame edges",
       part="look at the screenshot: the frame shows two columns' guides and its inset box; the second shot (frame edges off) shows none")
def p12(c):
    c.new_doc(pages=1, facingPages=False)
    f = c.frame("Columns " * 80, rect=(72, 72, 500, 400))
    c.x("selection.set", {"ids": [f["id"]]})
    c.x("frame.options", {"columns": 2, "gutter": 24, "inset": 18}) if c.has_cmd("frame.options") else None
    c.x("edit.deselectAll")
    c.ui("ui.set", {"frameEdges": True, "screenMode": "normal", "fit": "page"})
    c.shot("frame-edges-on")
    c.ui("ui.set", {"frameEdges": False})
    c.shot("frame-edges-off")
    c.ui("ui.set", {"frameEdges": True})


@check("P13", SEC, "Status bar says why a guide can't be grabbed (Lock Guides on)", window=True,
       notes=["Status bar says why a ruler guide can't be grabbed", "Guide or its layer is locked",
              "Guide is on a parent page", "Lock Guides is on"],
       part="press on a locked guide, a guide on a locked layer and a parent-page guide; the status bar names each cause")
def p13(c):
    c.new_doc(pages=1, facingPages=False)
    c.x("guide.add", {"orientation": "vertical", "position": 200})
    menu = c.ui("ui.menu.list", {})
    lock = None
    for it in (find_key(menu, "items") or menu if isinstance(menu, list) else []):
        if isinstance(it, dict) and str(it.get("label", "")).strip(" .…") == "Lock Guides":
            lock = it.get("command") or it.get("id")
    if not lock:
        lock = next((k for k, v in c.run.commands.items() if str(v.get("label", "")).strip(" .…") == "Lock Guides"), None)
    if not lock:
        c.blocked("no Lock Guides command found in ui.menu.list or engine.commands")
    c.ui("ui.menu.invoke", {"command": lock})
    c.ui("ui.tool.select", {"tool": "selection"})
    c.ui("ui.pointer", {"events": [{"kind": "down", "x": 200, "y": 300}, {"kind": "drag", "x": 260, "y": 300},
                                   {"kind": "up", "x": 260, "y": 300}]})
    ui = c.ui("ui.inspect", {}).get("ui") or {}
    msgs = [v for v in _strings(ui) if "guide" in v.lower()]
    c.ev("status texts naming guides", msgs)
    gl = c.x("guide.list", {})
    c.ev("guide after the drag", gl)
    c.ui("ui.menu.invoke", {"command": lock})
    c.expect(gl and abs(gl[0]["position"] - 200) < 0.01, "the locked guide did not move")
    c.expect(any("lock" in m.lower() for m in msgs), "the status bar says Lock Guides is on", msgs)


def _strings(v):
    if isinstance(v, str):
        yield v
    elif isinstance(v, dict):
        for x in v.values():
            yield from _strings(x)
    elif isinstance(v, list):
        for x in v:
            yield from _strings(x)


manual("P14", SEC, "Pages panel draws thumbnails from linked photos' proxies",
       notes="Pages panel uses small proxies of linked photos",
       reason="a speed change: open a document with large linked photos and the Pages panel shown; it stays responsive")

@check("P15", SEC, "Show Parent Items off on a based-on parent hides its base's items",
       notes="Overrides and Show Parent Items follow the whole based-on chain",
       part="overrides of base items on a parent page (no command makes one); this checks Show Parent Items, set in the saved file")
def p15(c):
    import json
    import zipfile
    c.new_doc(pages=1, facingPages=False)
    r = c.x("frame.create", {"spread": {"kind": "parent", "index": 0}, "rect": [100, 100, 500, 300], "content": "unassigned"})
    c.x("object.fill", {"swatch": "[Black]", "ids": [r["id"]]})
    b = c.x("layout.parents.new", {"basedOn": "A"})
    c.x("layout.pages.applyParent", {"pages": "1", "parent": b.get("prefix", "B")})
    on = c.ink("chain-on", (0, 0, 612, 792), scale=1)
    c.ev("ink with Show Parent Items on", on)
    c.expect(on is not None, "A's item shows through B on page 1")
    # Turn Show Parent Items off on B's page in the saved file and open it again.
    src = c.out("chain.designcraft")
    c.x("file.saveACopy", {"path": src})
    dst = c.out("chain-off.designcraft")
    with zipfile.ZipFile(src) as zi, zipfile.ZipFile(dst, "w") as zo:
        for info in zi.infolist():
            data = zi.read(info.filename)
            if info.filename == "document.json":
                d = json.loads(data)
                for sp in d.get("parents") or []:
                    if sp.get("id") == b.get("id"):
                        for pg in sp.get("pages") or []:
                            pg["showParentItems"] = False
                data = json.dumps(d).encode()
            zo.writestr(info, data)
    c.x("file.open", {"path": dst})
    c.run.opened += 1
    off = c.ink("chain-off", (0, 0, 612, 792), scale=1)
    c.ev("ink with Show Parent Items off on B", off)
    c.expect(off is None, "A's item no longer shows on a page using B")


# -- Document Setup ----------------------------------------------------------------------

@check("P16", SEC, "Document Setup bleed or margin changes keep resized pages", notes="Bleed or margin changes keep resized page sizes")
def p16(c):
    c.new_doc(pages=2, facingPages=False)
    c.x("layout.pageSize", {"pages": [1], "width": 500, "height": 700})
    c.x("layout.documentSetup", {"bleed": 18})
    c.x("layout.documentSetup", {"margins": 20})
    ps = pages_of(c.inspect())
    c.ev("page sizes", [page_wh(p) for p in ps])
    c.eq(page_wh(ps[0]), (500.0, 700.0), "page 1 keeps its own size")
    c.eq(page_wh(ps[1]), (612.0, 792.0), "page 2 keeps the document size")


@check("P17", SEC, "Document Setup: changing the height keeps each page's width", notes="Changing width or height keeps the other")
def p17(c):
    c.new_doc(pages=2, facingPages=False)
    c.x("layout.pageSize", {"pages": [1], "width": 500, "height": 700})
    c.x("layout.documentSetup", {"height": 800})
    ps = pages_of(c.inspect())
    c.ev("page sizes after height 800", [page_wh(p) for p in ps])
    c.eq(page_wh(ps[0])[0], 500.0, "page 1 keeps its own width")
    c.expect(all(page_wh(p)[1] == 800.0 for p in ps), "every page takes the new height")
    c.x("layout.documentSetup", {"width": 600})
    ps = pages_of(c.inspect())
    c.ev("page sizes after width 600", [page_wh(p) for p in ps])
    c.expect(all(page_wh(p)[1] == 800.0 for p in ps), "the heights stay when only the width changes")


# -- Guides and rulers -------------------------------------------------------------------

@check("P18", SEC, "Step and Repeat copies a selected ruler guide along its axis", notes="Step and Repeat works on a ruler guide")
def p18(c):
    c.new_doc(pages=1, facingPages=False)
    c.x("guide.add", {"orientation": "vertical", "position": 100})
    c.x("guide.select", {"page": 0, "index": 0})
    c.x("edit.stepAndRepeat", {"count": 3, "dx": 50, "dy": 30})
    gl = c.x("guide.list", {})
    pos = sorted(g["position"] for g in gl if g["orientation"] == "vertical")
    c.ev("vertical guides", pos)
    c.eq(len(gl), 4, "guide count")
    c.expect(len(pos) == 4 and all(abs((pos[i + 1] - pos[i]) - 50) < 0.01 for i in range(3)),
             "copies are 50 pt apart along x (dy ignored)", pos)


manual("P19", SEC, "Ruler zero point snaps to guides, margins and grids",
       notes="Ruler zero point snaps to guides, margins and grids",
       reason="a drag from the ruler corner; ui.inspect doesn't report the corner's screen position and view.zeroPoint sets the point without snapping")

manual("P20", SEC, "A guide doesn't stick to the pointer after a missed release",
       notes="Guide no longer sticks to the pointer after a missed release",
       reason="needs the mouse button released outside the window; the control channel can't drop a release")


# -- Spreads ------------------------------------------------------------------------------

@check("P21", SEC, "Items above a page don't draw over the spread above", window=True,
       notes="Items above a page don't show over the spread above",
       part="look at the screenshot: the black bar above page 2 stops halfway to page 1 and doesn't cover it")
def p21(c):
    c.new_doc(pages=3, facingPages=True)
    r = c.x("frame.create", {"spread": 1, "rect": [100, -600, 400, 100], "content": "unassigned"})
    c.x("object.fill", {"swatch": "[Black]", "ids": [r["id"]]})
    c.x("edit.deselectAll")
    c.ui("ui.set", {"zoom": 0.25})
    c.shot("spreads")


@check("P22", SEC, "The spine divider shows in Preview and Presentation", window=True,
       notes="Divider line shows in Preview and Presentation modes",
       part="look at both screenshots: a line divides the two pages of the spread")
def p22(c):
    c.new_doc(pages=3, facingPages=True)
    c.ui("ui.set", {"page": 2, "fit": "spread", "screenMode": "preview"})
    c.shot("preview")
    c.ui("ui.set", {"screenMode": "presentation"})
    c.shot("presentation")
    c.ui("ui.set", {"screenMode": "normal"})


# -- Text flow ----------------------------------------------------------------------------

@check("P23", SEC, "A paragraph that starts on an odd page stays on an odd page", notes="Odd/even page start paragraphs keep their parity")
def p23(c):
    c.new_doc(pages=6, facingPages=True)
    # Spread coordinates: page 1 spread 0 x 0..612; pages 2,3 spread 1; pages 4,5 spread 2; page 6 spread 3.
    places = [(0, 0), (1, 0), (1, 612), (2, 0), (2, 612), (3, 0)]
    frames = []
    for i, (sp, x0) in enumerate(places):
        h = 30 if i == 2 else 600    # page 3's frame is too short for the 40 pt line
        p = {"spread": sp, "rect": [x0 + 72, 72, x0 + 540, 72 + h], "content": "text"}
        if i == 0:
            p["text"] = "First paragraph\nOdd start"
        frames.append(c.x("frame.create", p))
    for a, b in zip(frames, frames[1:]):
        c.x("text.thread", {"from": a["id"], "to": b["id"]})
    s = frames[0]["story"]
    t = c.story(s)["text"]
    off = len(t.split("\n")[0].encode()) + 1
    c.select_text(s, off, len(t.encode()))
    c.x("type.char", {"attrs": {"size": 40}})
    c.x("type.para", {"attrs": {"startParagraph": "nextOddPage"}})
    got = (c.attrs().get("para") or {}).get("startParagraph")
    c.ev("startParagraph", got)
    if got is None:
        c.blocked("type.selectionAttrs para has no startParagraph")
    c.x("edit.deselectAll")
    inks = {}
    for page in (2, 3, 4):        # 0-based: pages 3, 4, 5
        inks[page + 1] = c.ink(f"page{page + 1}", (0, 0, 612, 792), page=page, scale=1)
    c.ev("ink on pages 3, 4, 5", inks)
    c.expect(inks[4] is None, "nothing lands on even page 4")
    c.expect(inks[5] is not None, "the paragraph starts on odd page 5")


@check("P24", SEC, "Smart Text Reflow stops adding pages when the text can't fit", window=True,
       notes="Smart Text Reflow stops adding pages when text can't fit")
def p24(c):
    c.new_doc(pages=1, facingPages=False, primaryTextFrame=True)
    prev = c.x("prefs.get", {}).get("smartTextReflow") if c.has_cmd("prefs.get") else None
    c.x("prefs.set", {"smartTextReflow": True})
    try:
        d = c.inspect()
        st = d["stories"][0]["id"]
        c.select_text(st, 0, 0)
        c.x("table.insert", {"rows": 1, "cols": 1})
        c.x("table.setRowHeight", {"height": 2000, "mode": "exactly", "row": 0, "col": 0})
        c.x("edit.deselectAll")
        n = c.inspect()["pageCount"]
        c.ev("pages after a row taller than any column", n)
        c.expect(n <= 3, "Smart Text Reflow did not keep adding pages", n)
    finally:
        if prev is not None:
            c.x("prefs.set", {"smartTextReflow": prev})
