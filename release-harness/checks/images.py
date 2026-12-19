"""Images, links and placed files section.

Fixtures are written here with the standard library: a three-page PDF (and the same file as a
multi-artboard .ai), a PDF with two optional-content layers, a PDF that needs a password,
a 1-bit PNG, and a TIFF whose first directory is a reduced-resolution preview.
Link state is read from links.list (status, path, pixels, uses[].page, uses[].layers).
"""

import json
import os
import shutil
import struct
import time
import zipfile
import zlib

from harness.runner import check, manual, find_key
from harness.fixtures import fixture, write_png
from .tables import reader, tone, CYAN

SEC = "images"


def doc1(c, **kw):
    p = {"facingPages": False}
    p.update(kw)
    return c.new_doc(**p)


def graphic(c, r, path, **kw):
    g = c.x("frame.create", {"rect": list(r), "content": "graphic"})
    p = {"path": path, "frame": g["id"]}
    p.update(kw)
    res = c.x("file.place", p)
    return g["id"], res.get("asset")


def links(c):
    return [l for l in c.x("links.list") or [] if "asset" in l]


def link(c, asset):
    for l in links(c):
        if l.get("asset") == asset:
            return l
    c.fail(f"asset {asset} not in links.list")


def own_dir(c, name):
    d = os.path.join(c.run.out_dir, "files", c.chk.id, name)
    os.makedirs(d, exist_ok=True)
    return d


# -- fixtures -----------------------------------------------------------------------------

def _pdf(objs, trailer_extra=b""):
    """objs: list of bytes bodies for objects 1..n; returns a PDF file."""
    out = bytearray(b"%PDF-1.6\n%\xe2\xe3\xcf\xd3\n")
    offs = []
    for i, body in enumerate(objs, 1):
        offs.append(len(out))
        out += b"%d 0 obj\n" % i + body + b"\nendobj\n"
    xref = len(out)
    out += b"xref\n0 %d\n0000000000 65535 f \n" % (len(objs) + 1)
    for o in offs:
        out += b"%010d 00000 n \n" % o
    out += b"trailer\n<< /Size %d /Root 1 0 R " % (len(objs) + 1) + trailer_extra + b">>\nstartxref\n%d\n%%%%EOF\n" % xref
    return bytes(out)


def _stream(data):
    return b"<< /Length %d >>\nstream\n" % len(data) + data + b"\nendstream"


def _layered_pdf(encrypt=False):
    content = (b"/OC /oc1 BDC 0 0 1 rg 20 20 80 80 re f EMC\n"
               b"/OC /oc2 BDC 1 0 0 rg 100 100 80 80 re f EMC\n")
    objs = [
        b"<< /Type /Catalog /Pages 2 0 R /OCProperties << /OCGs [5 0 R 6 0 R] /D << /Order [5 0 R 6 0 R] /ON [5 0 R 6 0 R] >> >> >>",
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /Contents 4 0 R "
        b"/Resources << /Properties << /oc1 5 0 R /oc2 6 0 R >> >> >>",
        _stream(content),
        b"<< /Type /OCG /Name (Layer A) >>",
        b"<< /Type /OCG /Name (Layer B) >>",
    ]
    extra = b""
    if encrypt:
        # A Standard security handler whose O and U entries match no password, the empty one included.
        objs.append(b"<< /Filter /Standard /V 2 /R 3 /Length 128 /P -3904 /O <" + b"7a" * 32 + b"> /U <" + b"3c" * 32 + b"> >>")
        extra = b"/Encrypt 7 0 R /ID [<00112233445566778899aabbccddeeff><00112233445566778899aabbccddeeff>] "
    return _pdf(objs, extra)


@fixture("layers.pdf")
def _layers(path, run):
    with open(path, "wb") as f:
        f.write(_layered_pdf())


@fixture("locked.pdf")
def _locked(path, run):
    with open(path, "wb") as f:
        f.write(_layered_pdf(encrypt=True))


def _engine(run, cmd, params=None):
    return run.session.call("engine.execute", {"command": cmd, "params": params or {}})


@fixture("pages3-marked.pdf")
def _pages3(path, run):
    """Three pages, each with a black box in a different place (so renders tell them apart)."""
    _engine(run, "file.new", {"facingPages": False})
    _engine(run, "layout.pages.insert", {"count": 2})
    for i in range(3):
        f = _engine(run, "frame.create", {"rect": [50 + 120 * i, 50, 150 + 120 * i, 150], "spread": i})
        _engine(run, "object.fill", {"ids": [f["id"]], "swatch": "[Black]"})
    _engine(run, "file.exportPdf", {"path": path})
    try:
        _engine(run, "file.close")
    except Exception:
        pass


@fixture("art3.ai")
def _art3(path, run):
    from harness.fixtures import ensure
    src = ensure(run, "pages3.pdf")
    if src:
        shutil.copyfile(src, path)


@fixture("bit1.png")
def _bit1(path, run):
    """1-bit greyscale PNG: 10 px black and white vertical stripes."""
    w, h = 200, 100
    rows = bytearray()
    for _ in range(h):
        rows.append(0)
        bits = [0 if (x // 10) % 2 == 0 else 1 for x in range(w)]
        for i in range(0, w, 8):
            b = 0
            for k in range(8):
                b = (b << 1) | (bits[i + k] if i + k < w else 0)
            rows.append(b)

    def chunk(tag, data):
        return struct.pack(">I", len(data)) + tag + data + struct.pack(">I", zlib.crc32(tag + data) & 0xFFFFFFFF)
    with open(path, "wb") as f:
        f.write(b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", w, h, 1, 0, 0, 0, 0))
                + chunk(b"IDAT", zlib.compress(bytes(rows))) + chunk(b"IEND", b""))


def _tiff_ifd(entries, next_off):
    ifd = struct.pack("<H", len(entries))
    for tag, typ, cnt, val in entries:
        if typ == 3 and cnt == 1:
            ifd += struct.pack("<HHIHH", tag, typ, cnt, val, 0)
        else:
            ifd += struct.pack("<HHII", tag, typ, cnt, val)
    return ifd + struct.pack("<I", next_off)


@fixture("preview.tif")
def _preview_tif(path, run):
    """Two directories: a 50x40 reduced-resolution preview first (NewSubfileType 1), then the 400x300 image."""
    def pix(w, h, col):
        return bytes(col) * (w * h)
    small = pix(50, 40, (240, 20, 20))
    big = bytearray()
    for y in range(300):
        for x in range(400):
            big += bytes((x % 256, y % 256, 90))
    data = bytearray(b"II*\0" + b"\0\0\0\0")
    off_small = len(data); data += small
    off_big = len(data); data += big
    off_bps = len(data); data += struct.pack("<HHH", 8, 8, 8)
    off_ifd1 = len(data)
    ifd1_len = 2 + 11 * 12 + 4
    off_ifd2 = off_ifd1 + ifd1_len

    def entries(w, h, off, n, sub):
        return [(254, 4, 1, sub), (256, 4, 1, w), (257, 4, 1, h), (258, 3, 3, off_bps), (259, 3, 1, 1), (262, 3, 1, 2),
                (273, 4, 1, off), (277, 3, 1, 3), (278, 4, 1, h), (279, 4, 1, n), (284, 3, 1, 1)]
    data += _tiff_ifd(entries(50, 40, off_small, len(small), 1), off_ifd2)
    data += _tiff_ifd(entries(400, 300, off_big, len(big), 0), 0)
    data[4:8] = struct.pack("<I", off_ifd1)
    with open(path, "wb") as f:
        f.write(bytes(data))


# -- placing PDF pages and artboards -------------------------------------------------------

@check("I01", SEC, "Place a chosen artboard of a multi-artboard .ai", notes="Place a chosen artboard of a multi-artboard .ai file",
       items=[119], part="File › Place… of the .ai opens the Place Artboard dialog with Artboard (1-3)")
def i01(c):
    doc1(c)
    g, asset = graphic(c, (36, 36, 336, 436), c.fx("art3.ai"), pdfPage=2)
    info = c.x("object.pdfPageInfo", {"id": g})
    c.ev("pdfPageInfo", info)
    c.eq(info.get("page"), 2, "the placed artboard")
    c.expect(bool(info.get("artboards")), "the file is treated as an .ai with artboards", info.get("artboards"))


@check("I02", SEC, "Object › Placed PDF Page changes the page shown, keeps crop and position, undoes in one step",
       notes="Object > Placed PDF Page changes the page or artboard of a placed PDF", items=[120, 121, 122])
def i02(c):
    doc1(c)
    g, asset = graphic(c, (36, 36, 336, 436), c.fx("pages3-marked.pdf"), pdfPage=1)
    i1 = c.x("object.pdfPageInfo", {"id": g})
    b1 = c.item(g).get("bounds")
    r1 = c.render("page1")
    c.ev("info before", i1)
    c.expect(i1.get("page") == 1 and (i1.get("pages") or 0) >= 3, "page 1 of 3 shown")
    c.x("object.pdfPage", {"ids": [g], "page": 3})
    i3 = c.x("object.pdfPageInfo", {"id": g})
    c.eq(i3.get("page"), 3, "page after the change")
    c.eq(i3.get("crop"), i1.get("crop"), "crop unchanged")
    c.eq(c.item(g).get("bounds"), b1, "frame bounds unchanged")
    c.expect(not c.same_image(r1, c.render("page3")), "the picture changed")
    c.x_err("object.pdfPage", {"ids": [g], "page": 0})
    c.x_err("object.pdfPage", {"ids": [g], "page": 999})
    c.x("edit.undo")
    c.eq(c.x("object.pdfPageInfo", {"id": g}).get("page"), 1, "one undo brings page 1 back")


# -- links panel ----------------------------------------------------------------------------

def _wait_status(c, assets, want, secs=10):
    end = time.time() + secs
    st = {}
    while True:
        if c.has_cmd("links.progress"):
            c.x("links.progress")
        st = {a: link(c, a).get("status") for a in assets}
        if all(v == want for v in st.values()) or time.time() > end:
            return st
        time.sleep(0.5)


def _two_linked(c, d):
    paths = []
    for name, col in (("one.png", (200, 30, 30)), ("two.png", (30, 30, 200))):
        p = os.path.join(d, name)
        write_png(p, 40, 30, lambda x, y, col=col: col)
        paths.append(p)
    a = graphic(c, (36, 36, 136, 136), paths[0])[1]
    b = graphic(c, (200, 36, 300, 136), paths[1])[1]
    return paths, a, b


@check("I03", SEC, "Update All reloads every modified link, in one undo step",
       notes="Update All reloads every modified link", items=[107, 108],
       part="the Links panel's Update All button is enabled while links are modified")
def i03(c):
    doc1(c)
    d = own_dir(c, "links")
    paths, a, b = _two_linked(c, d)
    px0 = {x: link(c, x).get("pixels") for x in (a, b)}
    for p in paths:
        write_png(p, 80, 60, lambda x, y: (20, 160, 20))
    st = _wait_status(c, (a, b), "modified")
    c.ev("status after the files changed (headless may stay checking)", st)
    r = c.x("links.update", {})
    c.ev("links.update", r)
    px1 = {x: link(c, x).get("pixels") for x in (a, b)}
    c.ev("pixels before / after", [px0, px1])
    c.expect(all(px1[x] == [80, 60] for x in (a, b)), "both links reloaded the new files")
    c.expect(all(link(c, x).get("status") in ("ok", "checking") for x in (a, b)), "both are no longer modified")
    c.x("edit.undo")
    c.eq({x: link(c, x).get("pixels") for x in (a, b)}, px0, "one undo restores both old pictures")


manual("I04", SEC, "Links panel columns sort", notes="Name, Status and Page columns sort the list", items=[109, 110],
       reason="panel header clicks: Name ascending, descending, document order; Status puts missing first; Page")


@check("I05", SEC, "Linked files are checked when the window regains focus",
       notes="Linked files are checked when the window regains focus", window=True, items=[97])
def i05(c):
    doc1(c)
    d = own_dir(c, "links")
    paths, a, b = _two_linked(c, d)
    _wait_status(c, (a,), "ok")
    write_png(paths[0], 80, 60, lambda x, y: (20, 160, 20))
    c.ui("ui.focus")
    st = _wait_status(c, (a,), "modified")
    c.ev("status after focus", st)
    c.eq(st.get(a), "modified", "the changed file shows as modified")
    os.remove(paths[1])
    c.ui("ui.focus")
    st = _wait_status(c, (b,), "missing")
    c.eq(st.get(b), "missing", "a deleted file shows as missing")
    write_png(paths[1], 40, 30, lambda x, y: (30, 30, 200))
    c.ui("ui.focus")
    st = _wait_status(c, (b,), "ok")
    c.eq(st.get(b), "ok", "a restored file shows as ok again")


@check("I06", SEC, "Place grid: Cmd + arrow keys set the gaps while dragging",
       notes="Place grid: Cmd (macOS) or Ctrl (Windows, Linux) with arrow keys sets gaps while dragging",
       items=[127, 128, 129], window=True, part="the live preview matches the placed grid")
def i06(c):
    doc1(c)
    files = [{"path": c.fx("small.png")} for _ in range(4)]
    c.x("place.load", {"files": files})
    c.ui("ui.tool.select", {"tool": "placeGun"})
    before = {it["id"] for it in c.inspect()["spreads"][0]["items"]}
    c.ui("ui.pointer", {"events": [{"kind": "down", "x": 50, "y": 50}, {"kind": "drag", "x": 200, "y": 200},
                                   {"kind": "drag", "x": 400, "y": 400}]})
    # Plain arrows make the grid 2 x 2 (Right adds a column, Up a row); Cmd + arrows then widen the gaps
    # (crates/tools/src/nav.rs).
    c.ui("ui.key", {"key": "ArrowRight"})
    c.ui("ui.key", {"key": "ArrowUp"})
    for _ in range(4):
        c.ui("ui.key", {"key": "ArrowRight", "cmd": True})
        c.ui("ui.key", {"key": "ArrowUp", "cmd": True})
    c.ui("ui.pointer", {"events": [{"kind": "drag", "x": 401, "y": 401}, {"kind": "up", "x": 401, "y": 401}]})
    new = [it for it in c.inspect()["spreads"][0]["items"] if it["id"] not in before]
    bs = sorted((it["bounds"] for it in new), key=lambda b: (round(b[1]), b[0]))
    c.ev("placed frames", bs)
    if len(bs) < 4:
        c.fail(f"{len(bs)} frames placed, not 4")
    xs = sorted({round(b[0], 1) for b in bs})
    ys = sorted({round(b[1], 1) for b in bs})
    hgap = min((b2[0] - b1[2]) for b1 in bs for b2 in bs if b2[0] > b1[2] - 0.1 and abs(b1[1] - b2[1]) < 1) if len(xs) > 1 else None
    vgap = min((b2[1] - b1[3]) for b1 in bs for b2 in bs if b2[1] > b1[3] - 0.1 and abs(b1[0] - b2[0]) < 1) if len(ys) > 1 else None
    c.ev("horizontal / vertical gap", [hgap, vgap])
    c.expect(hgap is not None and hgap > 6.5, "Cmd+Right widened the horizontal gap past the 6 pt default")
    c.expect(vgap is not None and vgap > 6.5, "Cmd+Up widened the vertical gap")


manual("I07", SEC, "A single image dropped without a position loads the place cursor",
       notes="A single image dropped without a position loads the placement cursor",
       reason="an OS file drop that carries no position can't be produced through the control channel")


manual("I08", SEC, "Linked graphics up to 1 GiB in packaged IDML and INDD files",
       notes="Linked graphics up to 1 GiB import and relink in packaged IDML and INDD files",
       reason="needs a packaged IDML or INDD with a linked graphic between 512 MiB and 1 GiB")


manual("I09", SEC, "Relinking to a flat raster drops the old layer overrides", notes="Old layer overrides are dropped",
       reason="the overrides are Object Layer Options imported from IDML (GraphicLayerOptions); no command sets them "
              "(object.layerOptions keeps a placed PDF's layer visibility in a separate field). Open an IDML whose placed "
              "PSD or PDF hides a layer, relink it to a PNG: the Links panel shows no layer override for it")
manual("I23", SEC, "links.list shows the layer overrides that remain", notes="The Links list shows the remaining overrides",
       reason="same IDML as I09, two placements of layered files with hidden layers: after relinking one to a PNG, "
              "links.list (uses[].layers) and the Links panel still list the other's hidden layers")


def _rewrite_paths(src, dst, mapping):
    """Copy a .designcraft (zip) with link paths replaced in document.json."""
    with zipfile.ZipFile(src) as zin, zipfile.ZipFile(dst, "w") as zout:
        for info in zin.infolist():
            data = zin.read(info.filename)
            if info.filename == "document.json":
                text = data.decode()
                for old, new in mapping.items():
                    text = text.replace(json.dumps(old)[1:-1], json.dumps(new)[1:-1])
                data = text.encode()
            ct = zipfile.ZIP_STORED if info.filename == "mimetype" else zipfile.ZIP_DEFLATED
            zout.writestr(info, data, compress_type=ct)


@check("I10", SEC, "Relink to Folder finds Windows and server paths, skips files that fail, undoes in one step",
       notes=["Relink to Folder", "Finds files for Windows and server paths", "Skips files that fail to load"],
       items=[111, 112, 113])
def i10(c):
    doc1(c)
    d = own_dir(c, "relink")
    orig = os.path.join(d, "orig")
    os.makedirs(orig, exist_ok=True)
    for name, col in (("fig.png", (200, 30, 30)), ("logo.png", (30, 30, 200)), ("bad.png", (30, 200, 30))):
        write_png(os.path.join(orig, name), 30, 20, lambda x, y, col=col: col)
    graphic(c, (36, 36, 136, 136), os.path.join(orig, "fig.png"))
    graphic(c, (200, 36, 300, 136), os.path.join(orig, "logo.png"))
    graphic(c, (36, 200, 136, 300), os.path.join(orig, "bad.png"))
    saved = os.path.join(d, "doc.designcraft")
    c.x("file.saveAs", {"path": saved})
    win = os.path.join(d, "win.designcraft")
    _rewrite_paths(saved, win, {os.path.join(orig, "fig.png"): "C:\\Art\\fig.png",
                                os.path.join(orig, "logo.png"): "\\\\server\\share\\Art\\logo.png",
                                os.path.join(orig, "bad.png"): "C:\\Art\\bad.png"})
    new = os.path.join(d, "new")
    os.makedirs(new, exist_ok=True)
    shutil.copyfile(os.path.join(orig, "fig.png"), os.path.join(new, "fig.png"))
    shutil.copyfile(os.path.join(orig, "logo.png"), os.path.join(new, "logo.png"))
    with open(os.path.join(new, "bad.png"), "wb") as f:
        f.write(b"not an image at all")
    c.x("file.open", {"path": win})
    c.run.opened += 1
    before = {l["name"]: l.get("path") for l in links(c)}
    c.ev("link paths after opening", before)
    c.ev("link status after opening", {l["name"]: [l.get("status"), l.get("refused")] for l in links(c)})
    r = c.x("links.relinkFolder", {"dir": new, "missingOnly": False})
    c.ev("relinkFolder", r)
    c.eq(r.get("relinked"), 2, "fig.png (C:\\ path) and logo.png (\\\\server path) relinked")
    failed = [f.get("name") for f in r.get("failed") or []]
    c.expect("bad.png" in failed, "the file that fails to load is listed as failed", failed)
    after = {l["name"]: l.get("path") for l in links(c)}
    c.expect(after.get("fig.png", "").startswith(new) and after.get("bad.png") == before.get("bad.png"),
             "found files point into the folder; the failed one is unchanged", after)
    c.x("edit.undo")
    c.eq({l["name"]: l.get("path") for l in links(c)}, before, "one undo puts every link back")


@check("I11", SEC, "Links list and text frame scaling stay fast with many placements",
       notes="Faster Links panel and text frame scaling with many placements")
def i11(c):
    doc1(c)
    p = c.fx("small.png")
    for i in range(150):
        x, y = 20 + (i % 15) * 38, 20 + (i // 15) * 38
        graphic(c, (x, y, x + 30, y + 30), p)
    t0 = time.time()
    ls = links(c)
    dt_list = time.time() - t0
    uses = sum(len(l.get("uses") or []) for l in ls)
    t = c.frame("Paragraph of text.\n" * 400, rect=(36, 450, 300, 700))
    t0 = time.time()
    c.x("transform.scale", {"ids": [t["id"]], "sx": 1.2, "sy": 1.2})
    dt_scale = time.time() - t0
    c.ev("placements listed; seconds for links.list / scaling a 400-paragraph frame", [uses, round(dt_list, 3), round(dt_scale, 3)])
    c.eq(uses, 150, "every placement is listed")
    c.expect(dt_list < 2, "links.list answers within 2 s")
    c.expect(dt_scale < 2, "scaling the text frame takes under 2 s")


@check("I12", SEC, "Placing a layered PDF with Bounding Box (All Layers)",
       notes="Faster, lighter placing of layered PDFs with Bounding Box (All Layers)",
       part="speed and memory with a large layered PDF (a 17 MiB file placed in about 20 ms)")
def i12(c):
    doc1(c)
    t0 = time.time()
    g, a = graphic(c, (36, 36, 336, 336), c.fx("layers.pdf"), pdfCrop="contentAll")
    dt = time.time() - t0
    info = c.x("object.pdfPageInfo", {"id": g})
    c.ev("pdfPageInfo, seconds", [info, round(dt, 3)])
    c.eq(info.get("crop"), "contentAll", "the crop is Bounding Box (All Layers)")
    c.expect(c.ink("placed", (36, 36, 336, 336)) is not None, "the PDF is drawn")


@check("I13", SEC, "A TIFF whose first directory is a reduced-resolution preview places at full size",
       notes=["Opening a TIFF at reduced resolution", "Works with layered files with previews"],
       part="a large layered TIFF from Photoshop (with a preview) opens and draws its proxy quickly")
def i13(c):
    doc1(c)
    g, a = graphic(c, (36, 36, 436, 336), c.fx("preview.tif"))
    l = link(c, a)
    c.ev("links.list entry", l)
    c.eq(l.get("pixels"), [400, 300], "the full image, not the 50×40 preview")
    px = reader(c.render("tiff", scale=1))
    p = px(40, 300)
    c.expect(not (p[0] > 200 and p[1] < 60 and p[2] < 60), "the drawn picture is the full image, not the red preview", p)


manual("I14", SEC, "Oversized TIFF layer metadata is refused for the reduced decode",
       notes="Refuses oversized layer metadata",
       reason="needs a TIFF whose Photoshop layer data exceeds the reduced decode's budget (hundreds of MiB); covered by unit tests")


@check("I15", SEC, "Replacing a picture keeps its crop, zoom and fitting options",
       notes="Keeps the old crop, zoom and fitting options")
def i15(c):
    doc1(c)
    g, a = graphic(c, (36, 36, 236, 236), c.fx("small.png"))
    c.x("object.fittingOptions", {"ids": [g], "fitting": "centerContent", "align": 0})
    c.x("transform.set", {"ids": [g], "content": True, "scaleX": 150, "scaleY": 150})
    c.x("transform.move", {"ids": [g], "content": True, "dx": -10, "dy": -5})
    i0 = c.x("transform.info", {"ids": [g]}).get("content")
    d = own_dir(c, "repl")
    p2 = os.path.join(d, "other.png")
    write_png(p2, 200, 150, lambda x, y: (30, 30, 200))
    c.x("file.place", {"path": p2, "frame": g})
    i1 = c.x("transform.info", {"ids": [g]}).get("content")
    c.ev("content transform before / after replacing", [i0, i1])
    c.expect(bool(i1) and abs(i1.get("scaleX", 0) - i0.get("scaleX", 1)) < 0.5, "the zoom (150%) is kept")
    c.expect(link(c, c.item(g).get("asset")).get("name") == "other.png", "the frame shows the new file")


@check("I16", SEC, "A password-protected PDF is reported as password-protected", notes="A password-protected PDF is reported as such, not corrupt",
       items=[117, 118])
def i16(c):
    doc1(c)
    g = c.x("frame.create", {"rect": [36, 36, 236, 236], "content": "graphic"})
    msg = c.x_err("file.place", {"path": c.fx("locked.pdf"), "frame": g["id"]})
    c.expect("password" in msg.lower(), "the message names the password", msg)
    c.expect("corrupt" not in msg.lower(), "and doesn't call the file corrupt")
    c.x("file.place", {"path": c.fx("layers.pdf"), "frame": g["id"]})


@check("I17", SEC, "Uncoloured 1-bit bitmaps keep white pixels transparent",
       notes="Uncoloured 1-bit bitmaps keep white pixels transparent, on screen and in PDF export",
       part="open the exported PDF: the cyan shows between the black stripes")
def i17(c):
    doc1(c)
    back = c.x("frame.create", {"rect": [36, 36, 236, 136]})
    c.x("object.fill", {"ids": [back["id"]], "swatch": CYAN})
    g, a = graphic(c, (36, 36, 236, 136), c.fx("bit1.png"))
    c.x("object.fittingOptions", {"ids": [g], "fitting": "fitContentToFrame"})
    c.x("object.fit", {"ids": [g], "mode": "fitContentToFrame"})
    px = reader(c.render("bitmap", scale=1))
    black, white = px(36 + 5, 86), px(36 + 15, 86)
    c.ev("pixel in a black stripe / a white stripe", [black, white])
    c.expect(tone(black) == "k", "black pixels draw black")
    c.expect(tone(white) == "c", "white pixels let the cyan behind show")
    pdf = c.out("bitmap.pdf")
    c.x("file.exportPdf", {"path": pdf})
    with open(pdf, "rb") as f:
        data = f.read()
    c.ev("PDF has an image mask or bitmap", [b"/ImageMask true" in data, b"/BitsPerComponent 1" in data])
    c.expect(b"/ImageMask true" in data or b"/Mask" in data or b"/SMask" in data, "the PDF draws the bitmap with a mask")


manual("I18", SEC, "IDML: embedded Windows metafile images show their bitmap",
       notes="Embedded Windows metafile images show their bitmap", reason="needs an IDML from InDesign with an embedded WMF graphic")
manual("I19", SEC, "IDML: PDF-compatible .ai logos keep crop and placed size",
       notes="PDF-compatible `.ai` logos keep crop and placed size", reason="needs an IDML from InDesign placing .ai logos")
manual("I20", SEC, "IDML: charts cropped to bounding box keep proportions and labels",
       notes="Charts cropped to bounding box keep proportions and labels",
       reason="needs an IDML from InDesign with an .ai chart placed with Crop to Bounding Box")
manual("I21", SEC, "Links panel selection clears when the list empties",
       notes="Selection clears when the list is empty, so Undo leaves no stale row",
       reason="Links panel row state: delete the only placed graphic, Undo: the link returns with no row selected")


@check("I22", SEC, "A linked text frame anchored in another story lists its host frame's page",
       notes="A linked frame anchored in another story shows its page", items=[110])
def i22(c):
    doc1(c, pages=2)
    d = own_dir(c, "txt")
    p = os.path.join(d, "story.txt")
    with open(p, "w") as f:
        f.write("Linked text file.\n")
    host = c.x("frame.create", {"rect": [36, 36, 400, 400], "content": "text", "text": "Host text on page two.", "spread": 1})
    c.x("selection.set", {"ids": []})
    r = c.x("file.place", {"path": p, "rect": [450, 36, 550, 100], "link": True})
    c.ev("place", r)
    fid = (c.story(r["story"]).get("frames") or [None])[0]
    c.x("anchored.insert", {"ids": [fid], "story": host["story"], "pos": 4, "position": "inline"})
    rows = [l for l in c.x("links.list") or [] if "story" in l]
    c.ev("linked text rows", rows)
    if not rows:
        c.fail("links.list lists no linked text file")
    uses = rows[0].get("uses") or []
    c.expect(bool(uses) and str(uses[0].get("page")) == "2", "the anchored text frame's link shows page 2", uses)
