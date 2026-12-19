"""PDF export, printing and preflight.

Exported files are read with the Python standard library (checks/outfiles.py): PDF objects
and Flate streams, JPEG and PNG headers, zip listings. Print checks only ever use dryRun:
no job is sent. The PDF/X lines run designcraft-cli validate-pdf on files the engine wrote,
some edited in place to break one rule.
"""

import os
import re

from harness.runner import check, manual
from harness.fixtures import fixture, write_png, ink_bbox, pixel
from .outfiles import (Pdf, wh, jpeg_info, png_info, jpeg_with_orientation, zip_names, make_book,
                       write_png_gray, write_png_rgb_icc, image_streams, icc_profiles, pdf_objects,
                       pdf_write, pdf_write_objstm, validate_pdf)

SEC = "output"
BLUE = "C=100 M=90 Y=10 K=0"


def doc1(c, **kw):
    p = {"pages": 1, "facingPages": False}
    p.update(kw)
    return c.new_doc(**p)


def place(c, path, r):
    c.x("place.load", {"path": path})
    res = c.x("place.drop", {"x": r[0], "y": r[1], "rect": list(r)})
    ids = res.get("ids") if isinstance(res, dict) else None
    if not ids:
        d = c.inspect()
        ids = [it["id"] for sp in d["spreads"] for it in sp.get("items") or []][-1:]
    return ids[0]


def rect(c, r, fill=None):
    f = c.x("frame.create", {"rect": list(r), "content": "unassigned"})
    if fill:
        c.x("object.fill", {"swatch": fill, "ids": [f["id"]]})
    return f["id"]


def pdf(c, name, **params):
    params["path"] = c.out(name)
    params.setdefault("created", 1700000000)
    r = c.x("file.exportPdf", params)
    return Pdf(r["path"]), r


def warn_text(r):
    return " | ".join(str(w) for w in (r.get("warnings") or []))


@fixture("gray-big.png")
def _gray_big(path, run):
    write_png_gray(path, 1600, 1200, lambda x, y: (x * 3 + y * 5) % 256)


# -- PDF image settings ------------------------------------------------------------

def _two_images(c):
    doc1(c)
    place(c, c.fx("big.png"), (36, 36, 288, 225))
    place(c, c.fx("gray-big.png"), (36, 300, 288, 489))


def _by_class(imgs):
    col = [i for i in imgs if i["cs"] and ("RGB" in i["cs"] or "CMYK" in i["cs"] or " R" in i["cs"]) and "Gray" not in i["cs"]]
    gry = [i for i in imgs if i["cs"] and "Gray" in i["cs"]]
    return col, gry


@check("X01", SEC, "Colour and grey images downsample and compress by their own settings",
       notes="Colour, grey and mono images downsample and compress separately", items=[130, 131, 132])
def x01(c):
    _two_images(c)
    jpeg72 = {"downsample": "bicubic", "ppi": 72, "compression": "jpeg", "quality": "low"}
    keep = {"downsample": "none", "compression": "zip"}
    a, _ = pdf(c, "colour-jpeg.pdf", compression={"color": jpeg72, "gray": keep})
    b, _ = pdf(c, "grey-jpeg.pdf", compression={"color": keep, "gray": jpeg72})
    ia, ib = a.images(), b.images()
    c.ev("images A (colour jpeg 72, grey zip)", [(i["width"], i["cs"], i["filter"]) for i in ia])
    c.ev("images B (colour zip, grey jpeg 72)", [(i["width"], i["cs"], i["filter"]) for i in ib])
    ca, ga = _by_class(ia)
    cb, gb = _by_class(ib)
    if not (ca and ga and cb and gb):
        c.blocked("could not tell the colour and grey images apart by /ColorSpace")
    c.expect(ca[0]["width"] < 1600 and "DCT" in str(ca[0]["filter"]), "A: the colour image is downsampled JPEG")
    c.expect(ga[0]["width"] == 1600 and "DCT" not in str(ga[0]["filter"]), "A: the grey image keeps its pixels, lossless")
    c.expect(cb[0]["width"] == 1600 and "DCT" not in str(cb[0]["filter"]), "B: the colour image keeps its pixels, lossless")
    c.expect(gb[0]["width"] < 1600 and "DCT" in str(gb[0]["filter"]), "B: the grey image is downsampled JPEG")


@check("X02", SEC, "Export converts RGB colours to the CMYK destination", notes="Colours convert to a CMYK destination",
       items=[133, 134])
def x02(c):
    doc1(c)
    c.x("swatch.create", {"name": "RGB Green", "color": "#20c040"})
    rect(c, (36, 36, 300, 300), fill="RGB Green")
    place(c, c.fx("small.png"), (36, 320, 236, 470))
    d, _ = pdf(c, "dest.pdf", output={"conversion": "destination"})
    n, _ = pdf(c, "none.pdf", output={"conversion": "none"})
    rg_d, rg_n = d.count(r"[\d.]+\s+[\d.]+\s+[\d.]+\s+(?:rg|RG)\b"), n.count(r"[\d.]+\s+[\d.]+\s+[\d.]+\s+(?:rg|RG)\b")
    k_d = d.count(r"[\d.]+\s+[\d.]+\s+[\d.]+\s+[\d.]+\s+(?:k|K)\b") + d.count(r"/DeviceCMYK")
    c.ev("RGB colour ops destination/none", [rg_d, rg_n])
    c.ev("CMYK colour ops or DeviceCMYK in destination", k_d)
    c.ev("image colour spaces destination", [i["cs"] for i in d.images()])
    c.expect(rg_n > 0, "without conversion the RGB swatch is written as RGB")
    c.expect(rg_d == 0 and k_d > 0, "with the CMYK destination no RGB colour is left")


@check("X03", SEC, "A placed CMYK JPEG stays a CMYK JPEG in the PDF", notes="CMYK images stay CMYK JPEG")
def x03(c):
    doc1(c)
    rect(c, (0, 0, 612, 792), fill=BLUE)
    r = c.x("file.exportJpeg", {"path": c.out("cmyk.jpg"), "pages": "1", "ppi": 72, "colorSpace": "cmyk"})
    src = r["files"][0]["path"]
    c.ev("source JPEG", jpeg_info(src))
    c.x("file.close", {})
    c.run.opened -= 1
    doc1(c)
    place(c, src, (36, 36, 342, 432))
    _, rr = pdf(c, "placed.pdf")
    jpgs = [(d, s) for d, s in image_streams(rr["path"]) if "DCTDecode" in (d or "")]
    c.ev("DCT images", [(d or "")[:160] for d, _ in jpgs])
    comps = [jpeg_info_bytes(s).get("components") for _, s in jpgs if s]
    c.ev("JPEG components", comps)
    c.expect(4 in comps, "the image is still a 4-channel (CMYK) JPEG")


def jpeg_info_bytes(b):
    import tempfile
    with tempfile.NamedTemporaryFile(suffix=".jpg", delete=False) as f:
        f.write(b)
    try:
        return jpeg_info(f.name) or {}
    finally:
        os.unlink(f.name)


@check("X04", SEC, "Flattener Preview lists what export rasterises", notes="Shows what PDF export rasterises",
       part="Window › Output › Flattener Preview highlights the same area")
def x04(c):
    doc1(c)
    a = rect(c, (100, 100, 300, 300), fill=BLUE)
    plain = c.x("file.flattenerPreview", {"page": 1})
    c.x("object.effects", {"ids": [a], "opacity": 0.5})
    rect(c, (200, 200, 400, 400), fill="[Black]")
    tr = c.x("file.flattenerPreview", {"page": 1})
    c.ev("preview without / with transparency", [plain, tr])
    regions = [r for sp in tr.get("spreads") or [] for r in sp.get("regions") or []]
    c.expect(not any(sp.get("regions") or sp.get("transparent") for sp in plain.get("spreads") or []),
             "no transparency: nothing is rasterised")
    c.expect(bool(regions), "with transparency the preview lists rasterised regions")


# -- Books ------------------------------------------------------------------------

@check("X05", SEC, "Export Book to PDF takes the Export PDF options", notes="Takes the same options as File > Export to PDF",
       part="the Book panel's Export Book to PDF dialog shows the same options", items=[143, 144])
def x05(c):
    make_book(c, c.out("book"), [{"name": "ch1", "pages": 2, "heading": "One"}, {"name": "ch2", "pages": 2, "heading": "Two"}])
    c.x("book.paginate", {})
    a = c.x("book.exportPdf", {"path": c.out("plain.pdf"), "pages": "2-3"})
    b = c.x("book.exportPdf", {"path": c.out("bleed-marks.pdf"), "pages": "2-3", "bleed": True, "marks": True})
    ma, mb = Pdf(a["path"]).media_boxes(), Pdf(b["path"]).media_boxes()
    c.ev("MediaBoxes plain / bleed+marks", [ma, mb])
    c.eq(len(ma), 2, "page range 2-3 gives two pages")
    c.expect(ma and mb and wh(mb[0])[0] > wh(ma[0])[0] + 10, "bleed and marks make the pages bigger")


@check("X06", SEC, "Book PDF: a standard across chapters is refused, within one chapter allowed",
       notes="Multi-chapter pages can't use PDF standard, tagging, view settings or metadata yet", items=[145])
def x06(c):
    make_book(c, c.out("book"), [{"name": "ch1", "pages": 2, "heading": "One"}, {"name": "ch2", "pages": 2, "heading": "Two"}])
    c.x("book.paginate", {})
    msg = c.x_err("book.exportPdf", {"path": c.out("x4-all.pdf"), "standard": "x4"})
    c.expect("chapter" in msg.lower() or "one" in msg.lower(), "the refusal says why", msg)
    c.x_err("book.exportPdf", {"path": c.out("tagged-all.pdf"), "tagged": True})
    r = c.x("book.exportPdf", {"path": c.out("x4-one.pdf"), "pages": "1-2", "standard": "x4"})
    c.ev("one chapter with x4", r)
    c.expect(os.path.exists(r["path"]), "one chapter's pages export with a standard")


# -- Export Images ----------------------------------------------------------------------

@check("X07", SEC, "Export Images: numbered JPEG and PNG per page or spread, as commands",
       notes=["Numbered JPEG or PNG per page or spread", "Also available as commands"], items=[139],
       part="File › Export Images… opens the dialog")
def x07(c):
    c.new_doc(pages=4, facingPages=True)
    j = c.x("file.exportJpeg", {"path": c.out("out.jpg"), "pages": "1-3", "ppi": 72})
    names = [os.path.basename(f["path"]) for f in j["files"]]
    c.ev("JPEG per page", names)
    c.expect(len(names) == 3 and len(set(names)) == 3 and all(os.path.exists(f["path"]) for f in j["files"]),
             "three numbered JPEG files")
    s = c.x("file.exportPng", {"path": c.out("spread.png"), "pages": "1-4", "spreads": True, "ppi": 72})
    sn = [(os.path.basename(f["path"]), f["width"]) for f in s["files"]]
    c.ev("PNG per spread", sn)
    c.eq(len(sn), 3, "a 4-page facing document has 3 spreads")
    c.expect(any(w > 1.8 * sn[0][1] for _, w in sn), "a two-page spread image is twice as wide", sn)


@check("X08", SEC, "Export Images: range, resolution, quality and colour space",
       notes="Page range, resolution, quality, RGB/CMYK/grey options", items=[141, 142])
def x08(c):
    doc1(c)
    place(c, c.fx("big.png"), (36, 36, 576, 441))
    hi = c.x("file.exportJpeg", {"path": c.out("q95.jpg"), "ppi": 150, "quality": 95})["files"][0]
    lo = c.x("file.exportJpeg", {"path": c.out("q30.jpg"), "ppi": 150, "quality": 30})["files"][0]
    ji = jpeg_info(hi["path"])
    c.ev("q95 / q30 bytes", [hi["bytes"], lo["bytes"]])
    c.ev("JPEG header", ji)
    c.expect(lo["bytes"] < hi["bytes"], "lower quality is smaller")
    c.expect(abs(ji["width"] - 612 * 150 / 72) < 3, "150 ppi gives 1275 px across", ji["width"])
    c.expect(ji["density"] and ji["density"][1] == 150, "the JPEG records 150 ppi", ji["density"])
    cm = c.x("file.exportJpeg", {"path": c.out("cmyk.jpg"), "colorSpace": "cmyk", "ppi": 72})["files"][0]
    c.eq(jpeg_info(cm["path"]).get("components"), 4, "CMYK JPEG components")
    g = c.x("file.exportPng", {"path": c.out("gray.png"), "colorSpace": "gray", "ppi": 72})["files"][0]
    gi = png_info(g["path"])
    c.ev("grey PNG", gi)
    c.expect(gi["colorType"] in (0, 4), "the grey PNG is greyscale", gi["colorType"])
    c.expect(gi["ppm"] and abs(gi["ppm"] - 72 / 0.0254) < 2, "the PNG records 72 ppi", gi["ppm"])
    c.x_err("file.exportPng", {"path": c.out("cmyk.png"), "colorSpace": "cmyk"})


# -- Print (dry runs only) ----------------------------------------------------------------

def dry(c, cmd="file.print", **p):
    p["dryRun"] = True
    if cmd == "file.printBooklet":
        p["print"] = True
    r, err = c.try_x(cmd, p)
    if err and ("no printer" in err.lower() or "no default printer" in err.lower() or "printers" in err.lower()):
        c.blocked(f"no printer queue on this machine for a dry run: {err[:200]}")
    if err:
        c.fail(err)
    return r


@check("X09", SEC, "Print: page sequence, reverse order, scaling, marks, bleed, PDF/X",
       notes="Page sequence, reverse order, scaling, marks, bleeds, PDF/X", items=[149],
       part="File › Print… shows these settings")
def x09(c):
    c.new_doc(pages=5, facingPages=False)
    a = dry(c)
    o = dry(c, sequence="odd", reverseOrder=True, scaling="exact", marks=True, bleed=True, standard="x4")
    c.ev("all / odd reversed", [a, o])
    c.expect(o.get("pages") == 3 and a.get("pages") == 5, "odd prints 3 of 5 pages", [a.get("pages"), o.get("pages")])


@check("X10", SEC, "Print two-sided: printer default, one-sided, long and short edge",
       notes="Two-sided setting: printer default, one-sided, long or short edge", items=[151])
def x10(c):
    doc1(c)
    got = {}
    for v in ("default", "off", "longEdge", "shortEdge"):
        got[v] = str(dry(c, duplex=v).get("command"))
    c.ev("commands", got)
    c.expect("two-sided-long-edge" in got["longEdge"], "long edge asks for two-sided-long-edge")
    c.expect("two-sided-short-edge" in got["shortEdge"], "short edge asks for two-sided-short-edge")
    c.expect("one-sided" in got["off"], "off asks for one-sided")
    c.expect(not any(s in got["default"] for s in ("one-sided", "two-sided")), "printer default sends no sides option")
    msg = c.x_err("file.print", {"dryRun": True, "duplex": "bogus"})
    c.expect("duplex" in msg, "an unknown duplex value is refused by name", msg)


@check("X11", SEC, "Scripts set collation, two-sided, scaling, grayscale, order and driver options",
       notes=["Scripts and automation can set print options", "Collation, two-sided, scaling, grayscale, page order, driver options"],
       items=[152])
def x11(c):
    c.new_doc(pages=3, facingPages=False)
    r = dry(c, copies=2, collate=False, duplex="longEdge", scaling="exact", grayscale=True, reverseOrder=True)
    cmd = str(r.get("command"))
    c.ev("dry run", r)
    c.eq(r.get("copies"), 2, "copies")
    c.expect("two-sided-long-edge" in cmd, "two-sided reaches the command", cmd)
    c.expect("collate" in cmd.lower(), "collation reaches the command", cmd)
    pr = c.x("file.printers", {})
    c.ev("printers", pr)
    if pr.get("default") or pr.get("printers"):
        p = pr.get("default") or pr["printers"][0]
        opts = c.x("file.printerOptions", {"printer": p})
        c.ev("driver options", (opts.get("options") or [])[:3])
        if opts.get("options"):
            o = opts["options"][0]
            v = (o.get("choices") or [{}])[0].get("value", o.get("default"))
            d = dry(c, printer=p, driverOptions={o["key"]: v})
            c.expect(o["key"] in str(d.get("command")), "a driver option reaches the command", d.get("command"))


@check("X12", SEC, "Print Booklet fits spreads on a chosen paper and orientation",
       notes="Asks for paper size and orientation, fits each spread", items=[146, 147],
       part="File › Print Booklet asks for the paper size and orientation")
def x12(c):
    c.new_doc(pages=8, facingPages=True, preset="A5")
    a = c.x("file.printBooklet", {"path": c.out("a4.pdf"), "paper": "A4", "orientation": "landscape"})
    n = c.x("file.printBooklet", {"path": c.out("nopaper.pdf")})
    ma, mn = Pdf(a["path"]).media_boxes(), Pdf(n["path"]).media_boxes()
    c.ev("sheets", [a.get("sheets"), n.get("sheets")])
    c.ev("A4 landscape / own size", [wh(ma[0]) if ma else None, wh(mn[0]) if mn else None])
    c.eq(a.get("sheets"), 4, "8 pages make 4 printer spreads")
    c.expect(ma and abs(wh(ma[0])[0] - 841.9) < 1 and abs(wh(ma[0])[1] - 595.3) < 1, "each sheet is A4 landscape")
    c.expect(mn and abs(wh(mn[0])[0] - 2 * 419.5) < 2, "without a paper the sheet is two A5 pages wide")


@check("X13", SEC, "Print Booklet goes to a printer with copies and two-sided",
       notes="Can print directly, with copies and two-sided", items=[149, 150])
def x13(c):
    c.new_doc(pages=4, facingPages=True)
    r = dry(c, "file.printBooklet", copies=2)
    a = dry(c, "file.printBooklet", duplex="auto")
    c.ev("dry runs", [r, a])
    c.eq(r.get("copies"), 2, "copies")
    c.expect("two-sided" in str(a.get("command")), "auto asks for two-sided", a.get("command"))
    c.x_err("file.printBooklet", {"print": True, "path": c.out("x.pdf")})


# -- Preflight ------------------------------------------------------------------------------

def issues(c, **p):
    r = c.x("preflight.run", p)
    return r.get("issues", r) if isinstance(r, dict) else r


@check("X14", SEC, "Preflight flags total ink over the limit", notes="Flags total ink over your limit")
def x14(c):
    doc1(c)
    rect(c, (100, 100, 300, 300), fill="[Registration]")
    with_limit = issues(c, inkLimit=300)
    without = issues(c)
    ink = [i for i in with_limit if "ink" in (str(i.get("kind")) + str(i.get("message"))).lower()]
    c.ev("issues with inkLimit 300", with_limit)
    c.expect(bool(ink), "a 400% fill is flagged at a 300% limit")
    c.expect(not any("ink" in str(i.get("kind")).lower() for i in without), "no ink issue without a limit")


@check("X15", SEC, "Preflight warns on hyphenation in a language with no patterns",
       notes="Warns on hyphenation without language patterns", items=[165])
def x15(c):
    doc1(c)
    f = c.frame("Привет мир это длинный русский текст для проверки переносов", rect=(36, 36, 300, 200))
    n = c.story(f["story"])["length"]
    c.select_text(f["story"], 0, n)
    c.x("type.char", {"attrs": {"language": "Russian"}})
    c.x("type.para", {"attrs": {"hyphenate": True}})
    e = c.frame("English text that hyphenates with the bundled patterns", rect=(36, 300, 300, 400))
    c.select_text(e["story"], 0, c.story(e["story"])["length"])
    c.x("type.para", {"attrs": {"hyphenate": True}})
    c.x("edit.deselectAll")
    iss = issues(c)
    hy = [i for i in iss if "hyphen" in str(i.get("message")).lower()]
    c.ev("hyphenation issues", hy)
    c.expect(len(hy) == 1, "one warning")
    c.expect(hy and "russian" in str(hy[0]).lower(), "it names the language")


@check("X16", SEC, "Preflight warns that some exports drop ruby", notes="Warns when export may drop ruby or kenten")
def x16(c):
    doc1(c)
    f = c.frame("漢字の行", rect=(36, 36, 300, 200))
    before = [i for i in issues(c) if "ruby" in str(i).lower()]
    c.select_text(f["story"], 0, len("漢字".encode()))
    c.x("type.ruby", {"text": "かんじ"})
    c.x("edit.deselectAll")
    after = [i for i in issues(c) if "ruby" in str(i).lower()]
    c.ev("ruby issues before / after", [before, after])
    c.expect(not before and after, "a ruby warning appears once there is ruby")


@check("X17", SEC, "PDF export names missing-glyph characters, page and frame",
       notes="PDF export names missing-glyph characters, page and frame")
def x17(c):
    doc1(c)
    c.frame("Runic \u16a0 here", rect=(36, 36, 300, 200))
    _, r = pdf(c, "missing.pdf")
    w = warn_text(r)
    c.ev("warnings", w)
    c.expect("\u16a0" in w or "16A0" in w.upper(), "the warning names the character")
    c.expect("page" in w.lower() and "frame" in w.lower(), "the warning names page and frame")


@check("X18", SEC, "Screen and Email converts to sRGB, without a CMYK profile, and is small",
       notes=["Screen and Email preset converts to sRGB", "Files are much smaller (90 KB instead of 2.1 MB)"],
       items=[136, 137], part="the Screen and Email preset in Export PDF selects this output")
def x18(c):
    doc1(c)
    c.frame("A few words of text in black.", rect=(36, 36, 300, 200))
    s, _ = pdf(c, "srgb.pdf", output={"conversion": "destination", "destination": "sRGB IEC61966-2.1"})
    p, _ = pdf(c, "print.pdf")
    c.ev("bytes sRGB / default", [s.size, p.size])
    c.ev("DefaultCMYK, DeviceCMYK in sRGB file", [s.count("/DefaultCMYK"), s.count("/DeviceCMYK")])
    c.expect(s.count("/DefaultCMYK") == 0 and s.count("/DeviceCMYK") == 0, "no CMYK in the sRGB file")
    c.expect(s.size * 4 < p.size, "the sRGB file is far smaller")


manual("X19", SEC, "PDF export save dialog proposes the last file name", notes="PDF export save dialog proposes the last file name",
       reason="the OS save dialog: export twice, the second dialog proposes the first name")
manual("X20", SEC, "macOS: Export PDF options stay closed after saving; name remembered",
       notes=["macOS: the Export PDF options window stays closed after saving", "Name is remembered after reopening"],
       reason="macOS dialogs and window order, outside the control channel")


@check("X21", SEC, "Print: grayscale and two-sided reach the chosen queue; its paper sizes",
       notes=["Grayscale and two-sided settings reach the chosen queue", "Dialog lists that queue's paper sizes"],
       part="the Print dialog lists the queue's paper sizes", items=[153])
def x21(c):
    doc1(c)
    pr = c.x("file.printers", {})
    c.ev("printers", pr)
    if not pr.get("printers"):
        c.blocked("no printer queue on this machine")
    p = pr.get("default") or pr["printers"][0]
    media = c.x("file.printerMedia", {"printer": p})
    c.ev("media", (media.get("sizes") or [])[:5])
    c.expect(bool(media.get("sizes")), "the queue lists its paper sizes")
    r = dry(c, printer=p, grayscale=True, duplex="longEdge")
    cmd = str(r.get("command"))
    c.ev("command", cmd)
    c.expect(p in cmd, "the job goes to the chosen queue")
    c.expect("two-sided-long-edge" in cmd, "two-sided reaches the queue")
    c.expect("gray" in cmd.lower() or "mono" in cmd.lower(), "grayscale reaches the queue")


manual("X22", SEC, "Windows: Properties choices reach the print job, and a failure keeps Print open",
       notes=["Windows: Properties choices reach the print job", "Windows: a Properties failure keeps Print open and shows why"],
       reason="Windows printer driver dialogs; not on this Mac")


@check("X23", SEC, "Print refuses odd/even with spreads and counts printed sheets",
       notes=["Odd or even sequence with spreads is rejected", "Printed sheets are counted right"])
def x23(c):
    c.new_doc(pages=4, facingPages=True)
    msg = c.x_err("file.print", {"dryRun": True, "sequence": "odd", "spreads": True})
    c.expect("spread" in msg.lower(), "the refusal names spreads", msg)
    r = dry(c, spreads=True)
    c.ev("spreads dry run", r)
    c.eq(r.get("pages"), 3, "4 facing pages print as 3 sheets")


# -- PDF/X ------------------------------------------------------------------------------------

@check("X24", SEC, "PDF/X-1a uses the Color Settings intent and black point compensation", window=True,
       notes="PDF/X-1a export uses Color Settings intent and black point compensation")
def x24(c):
    doc1(c)
    c.x("swatch.create", {"name": "Vivid", "color": "#00ff40"})
    rect(c, (36, 36, 576, 756), fill="Vivid")
    old = c.x("color.settings", {})
    try:
        c.x("color.settings", {"intent": "perceptual", "bpc": True})
        a, _ = pdf(c, "perceptual.pdf", standard="x1a")
        c.x("color.settings", {"intent": "absolute", "bpc": False})
        b, _ = pdf(c, "absolute.pdf", standard="x1a")
    finally:
        c.x("color.settings", {"intent": old.get("intent"), "bpc": old.get("bpc")})
    ka = re.findall(r"([\d.]+ [\d.]+ [\d.]+ [\d.]+) k\b", a.text)
    kb = re.findall(r"([\d.]+ [\d.]+ [\d.]+ [\d.]+) k\b", b.text)
    c.ev("CMYK fills perceptual / absolute", [ka[:3], kb[:3]])
    c.expect(bool(ka) and bool(kb), "the green is written as CMYK")
    c.expect(ka != kb, "the intent changes the CMYK numbers")


def _x4(c, text="Hello"):
    doc1(c)
    c.frame(text, rect=(72, 72, 300, 200))
    _, r = pdf(c, "x4.pdf", standard="x4")
    return r["path"]


def _edited(c, src, name, fn):
    with open(src, "rb") as f:
        raw = f.read()
    objs, trailer = pdf_objects(raw)
    if not objs or trailer is None:
        c.blocked("the X-4 file has no plain objects to edit")
    fn(objs)
    p = c.out(name)
    pdf_write(p, objs, trailer)
    return p


def _page_obj(objs):
    for n, b in objs.items():
        if re.search(rb"/Type\s*/Page(?![a-zA-Z])", b):
            return n
    return None


def _issues(v):
    return [str(i) for i in (v.get("issues") or [])]


@check("X25", SEC, "PDF/X-4 check flags a missing trim box on a page inside an object stream",
       notes="PDF/X-4 check flags a missing trim box in compressed pages")
def x25(c):
    src = _x4(c)

    with open(src, "rb") as f:
        objs, trailer = pdf_objects(f.read())
    n = _page_obj(objs)
    if n is None or trailer is None:
        c.blocked("no plain page object in the X-4 file")
    ok, bad = c.out("objstm-trim.pdf"), c.out("objstm-notrim.pdf")
    pdf_write_objstm(ok, objs, trailer, [n])
    objs[n] = re.sub(rb"/TrimBox\s*\[[^\]]*\]", b"", objs[n])
    pdf_write_objstm(bad, objs, trailer, [n])
    vo, vb = validate_pdf(c, ok), validate_pdf(c, bad)
    c.ev("issues with / without TrimBox", [_issues(vo), _issues(vb)])
    c.expect(not any("trim" in i.lower() for i in _issues(vo)), "with a trim box, no trim issue")
    c.expect(any("trim" in i.lower() for i in _issues(vb)), "without one, the trim box is flagged")


@check("X26", SEC, "PDF/X-4 check flags page boxes that don't nest", notes="PDF/X-4 check flags page boxes not nested")
def x26(c):
    src = _x4(c)
    v0 = validate_pdf(c, src)

    def grow(objs):
        n = _page_obj(objs)
        objs[n] = re.sub(rb"/TrimBox\s*\[[^\]]*\]", b"/TrimBox[0 0 700 792]", objs[n])

    v1 = validate_pdf(c, _edited(c, src, "trim-past-media.pdf", grow))
    c.ev("issues before / after", [_issues(v0), _issues(v1)])
    c.expect(v0.get("valid") is True, "the engine's own X-4 file passes", v0.get("valid"))
    c.expect(v1.get("valid") is False and _issues(v1), "a trim box past the media box is flagged")


@check("X27", SEC, "A malformed trim box is reported once, not as missing and too large",
       notes="Trim box no longer reported as both missing and too large")
def x27(c):
    src = _x4(c)

    def five(objs):
        n = _page_obj(objs)
        objs[n] = re.sub(rb"/TrimBox\s*\[[^\]]*\]", b"/TrimBox[0 0 900 900 1]", objs[n])

    v = validate_pdf(c, _edited(c, src, "trim5.pdf", five))
    iss = [i.lower() for i in _issues(v)]
    c.ev("issues", iss)
    missing = any("needs a trim box" in i or "no trim box" in i or "missing" in i and "trim" in i for i in iss)
    large = any("trim" in i and ("past" in i or "large" in i or "extends" in i or "nest" in i) for i in iss)
    c.expect(not (missing and large), "not both missing and too large")


@check("X28", SEC, "PDF/X-4 metadata with another namespace prefix passes",
       notes="Metadata with other namespace prefixes or attribute form passes",
       part="attribute-form XMP properties (only the prefix form is scripted)")
def x28(c):
    src = _x4(c)
    found = {}

    def reprefix(objs):
        for n, b in objs.items():
            if b"GTS_PDFXVersion" in b and b"stream" in b:
                m = re.search(rb"xmlns:(\w+)=\"http://www\.npes\.org/pdfx/ns/id/\"", b)
                if m:
                    old = m.group(1)
                    found["prefix"] = old.decode()
                    objs[n] = b.replace(old + b":", b"zq:").replace(b"xmlns:" + old + b"=", b"xmlns:zq=")

    p = _edited(c, src, "xmp-prefix.pdf", reprefix)
    if "prefix" not in found:
        c.blocked("no uncompressed XMP with the PDF/X id namespace found in the X-4 file")
    v = validate_pdf(c, p)
    c.ev("prefix renamed from", found["prefix"])
    c.ev("issues", _issues(v))
    c.expect(v.get("valid") is True, "the file with prefix zq passes")


@check("X29", SEC, "Placed RGB image with an embedded profile passes X-4 and keeps its ICC",
       notes="Placed RGB images with embedded profiles pass, keeping ICC")
def x29(c):
    doc1(c)
    c.x("swatch.create", {"name": "RGB Red", "color": "#e02020"})
    rect(c, (36, 36, 200, 200), fill="RGB Red")
    rgb = []
    for sp in ("/System/Library/ColorSync/Profiles/sRGB Profile.icc", "/usr/share/color/icc/ghostscript/srgb.icc",
               "/usr/share/color/icc/colord/sRGB.icc", "C:/Windows/System32/spool/drivers/color/sRGB Color Space Profile.icm"):
        if os.path.exists(sp):
            with open(sp, "rb") as f:
                rgb.append(f.read())
            c.ev("RGB profile embedded in the test PNG", sp)
            break
    if not rgb:
        _, r0 = pdf(c, "profiles.pdf", output={"conversion": "none"})
        rgb = [b for n, b in icc_profiles(r0["path"]) if n == 3]
    if not rgb:
        c.blocked("no RGB ICC profile on this system to embed in the test PNG")
    png = c.out("icc.png")
    write_png_rgb_icc(png, 120, 90, lambda x, y: (x * 2, y * 2, 90), rgb[0])
    doc1(c)
    place(c, png, (72, 72, 312, 252))
    _, r = pdf(c, "x4.pdf", standard="x4")
    v = validate_pdf(c, r["path"])
    imgs = Pdf(r["path"]).images()
    c.ev("image colour spaces", [i["cs"] for i in imgs])
    c.ev("issues", _issues(v))
    c.expect(v.get("valid") is True, "the X-4 file passes")
    c.expect(not any("DeviceRGB" in str(i["cs"]) for i in imgs), "the image is not DeviceRGB (keeps its ICC)")


manual("X30", SEC, "PDF/X-4 font embedding check gets through long books",
       notes="Font embedding check no longer stops early on long books",
       reason="needs a book of about 300 text pages (over 100,000 content operations); validate its X-4 export with designcraft-cli validate-pdf")


@check("X31", SEC, "Separations: the lowered-resolution warning has one decimal and names the request",
       notes="Separations warning shows one decimal and names clamped requests")
def x31(c):
    doc1(c, preset="A3")
    r = c.x("ink.separations", {"page": 1, "dpi": 300})
    w = warn_text(r)
    c.ev("dpi used / warnings", [r.get("dpi"), w])
    c.expect(bool(w), "a lowered resolution warns")
    nums = re.findall(r"\d+\.\d+", w)
    c.expect(nums and all(len(n.split(".")[1]) == 1 for n in nums), "values have one decimal", nums)
    c.expect("300" in w, "the warning names the 300 dpi asked for")


# -- Tagged PDF ---------------------------------------------------------------------------------

manual("X32", SEC, "Tagged PDF: an anchored text frame reads in place", notes="Anchored text frames read in place within their paragraph",
       reason="reading order needs a screen reader or a PDF structure viewer (Acrobat's Tags panel)")


@check("X33", SEC, "Tagged PDF keeps text hyperlinks in the structure tree",
       notes="Text hyperlinks and cross-references stay in the structure tree",
       part="cross-references (the scripted part is a URL hyperlink)")
def x33(c):
    doc1(c)
    f = c.frame("Visit the site today", rect=(72, 72, 400, 200))
    c.select_text(f["story"], 6, 14)
    c.x("hyperlink.create", {"url": "https://example.com/"})
    c.x("edit.deselectAll")
    p, _ = pdf(c, "tagged.pdf", tagged=True)
    c.ev("/S /Link, /OBJR, /Annots", [p.count(r"/S\s*/Link"), p.count(r"/OBJR"), p.count(r"/Subtype\s*/Link")])
    c.expect(p.count(r"/Subtype\s*/Link") >= 1, "the link annotation is there")
    c.expect(p.count(r"/S\s*/Link") >= 1 and p.count(r"/OBJR") >= 1, "a Link element holds the annotation in the structure tree")


@check("X34", SEC, "Tagged PDF marks bulleted and numbered lists", notes="Bulleted and numbered lists are marked as lists")
def x34(c):
    doc1(c)
    f = c.frame("one\ntwo\nthree", rect=(72, 72, 400, 300))
    c.select_text(f["story"], 0, c.story(f["story"])["length"])
    c.x("type.para", {"attrs": {"listType": "bullets"}})
    c.ev("list attrs", {k: v for k, v in (c.attrs().get("para") or {}).items() if "list" in k.lower() or "bullet" in k.lower()})
    c.x("edit.deselectAll")
    p, _ = pdf(c, "list.pdf", tagged=True)
    counts = [p.count(r"/S\s*/L(?![a-zA-Z])"), p.count(r"/S\s*/LI(?![a-zA-Z])"), p.count(r"/S\s*/LBody")]
    c.ev("/L, /LI, /LBody", counts)
    c.expect(counts[0] >= 1 and counts[1] >= 3, "a list element with three items")


manual("X35", SEC, "Tagged PDF: All Caps paragraphs extract in full", notes="All Caps paragraphs keep full text on extraction",
       reason="text extraction needs a PDF text extractor (copy from the PDF in a viewer); the harness has no text decoder")


# -- Parent page items ---------------------------------------------------------------------

@check("X36", SEC, "A link on a parent page exports on every page that shows it",
       notes="Links and text export on every page showing them")
def x36(c):
    c.new_doc(pages=3, facingPages=False)
    f = c.x("frame.create", {"spread": {"kind": "parent", "index": 0}, "rect": [72, 72, 300, 120], "content": "text",
                             "text": "Parent link"})
    c.select_text(f["story"], 0, 6)
    c.x("hyperlink.create", {"url": "https://example.com/parent"})
    c.x("edit.deselectAll")
    p, _ = pdf(c, "parent-links.pdf")
    n = p.count(r"https://example\.com/parent")
    c.ev("URI occurrences, pages", [n, len(p.pages())])
    c.expect(n >= 3, "the link is on all three pages", n)


@check("X37", SEC, "A frame turned form field exports its field", notes="Text in a frame turned form field stays visible",
       part="open the PDF: the field shows, and no hidden copy of the frame's text sits under it")
def x37(c):
    doc1(c)
    f = c.frame("Field text", rect=(72, 72, 300, 120))
    c.x("form.set", {"ids": [f["id"]], "kind": "textField", "name": "f1"})
    p, _ = pdf(c, "form.pdf")
    c.ev("widgets", p.count(r"/Subtype\s*/Widget"))
    c.expect(p.count(r"/Subtype\s*/Widget") >= 1, "the field is in the PDF")


@check("X38", SEC, "Page transitions are written on every page", notes="PDF transitions and form updates find page objects via cross-reference table")
def x38(c):
    c.new_doc(pages=3, facingPages=False)
    c.x("page.transition", {"all": True, "kind": "dissolve"})
    p, _ = pdf(c, "transitions.pdf")
    n = sum(1 for d in p.pages() if "/Trans" in d)
    c.ev("pages with /Trans", [n, len(p.pages())])
    c.eq(n, 3, "pages with a transition")


@check("X39", SEC, "The PDF asks viewers to show the document title", notes="Viewer title bar can show the document title")
def x39(c):
    doc1(c)
    p, _ = pdf(c, "title.pdf", title="Harness Title")
    c.ev("DisplayDocTitle, Title", [p.count(r"/DisplayDocTitle\s*true"), p.count(r"Harness Title")])
    c.expect(p.count(r"/DisplayDocTitle\s*true") >= 1, "DisplayDocTitle is true")


manual("X40", SEC, "Placed PDF layers hidden by the placement stay hidden", notes="Placed PDF layers hidden by the placement stay hidden",
       reason="needs a PDF with optional-content layers; nothing in the harness writes one")


@check("X41", SEC, "A photo with EXIF rotation is placed upright", notes="Photos with EXIF rotation draw upright",
       part="open the exported PDF: the photo is upright")
def x41(c):
    c.new_doc(pages=1, facingPages=False, width=200, height=100)
    rect(c, (0, 0, 100, 100), fill="[Black]")
    j = c.x("file.exportJpeg", {"path": c.out("land.jpg"), "ppi": 72})["files"][0]["path"]
    c.x("file.close", {})
    c.run.opened -= 1
    rot = c.out("rot6.jpg")
    jpeg_with_orientation(j, rot, 6)
    doc1(c)
    c.x("place.load", {"path": rot})
    c.x("place.drop", {"x": 100, "y": 100})
    d = c.inspect()
    it = [i for sp in d["spreads"] for i in sp.get("items") or []][-1]
    b = it["bounds"]
    c.ev("placed bounds", b)
    c.expect(b[3] - b[1] > b[2] - b[0], "the 200 x 100 photo turned 90° is placed portrait")
    pdf(c, "rot.pdf")
    ink = c.ink("upright", (0, 0, 612, 792), scale=1)
    c.ev("black half (ink box)", ink)
    c.expect(ink and ink[3] - ink[1] < (b[3] - b[1]) * 0.75, "the black half lies across the top, as turned")


@check("X42", SEC, "A very large object keeps a blurred shadow in PDF", notes="Large objects with soft shadows keep the blurred shadow")
def x42(c):
    c.new_doc(pages=1, facingPages=False, width=2400, height=2400)
    a = rect(c, (100, 100, 2100, 2100), fill=BLUE)
    p0, _ = pdf(c, "noshadow.pdf")
    c.x("object.effects", {"ids": [a], "effects": {"dropShadow": {"on": True, "size": 30, "distance": 20}}})
    p1, _ = pdf(c, "shadow.pdf")
    c.ev("images without / with shadow", [len(p0.images()), len(p1.images())])
    c.expect(len(p1.images()) > len(p0.images()), "the soft shadow is written as an image")


@check("X43", SEC, "Table cell edges overprint", notes="Overprint applies to table cell edges, paragraph shading and rules",
       part="paragraph shading and rules set to overprint")
def x43(c):
    doc1(c)
    f = c.frame("", rect=(72, 72, 400, 300))
    c.select_text(f["story"], 0, 0)
    c.x("table.insert", {"rows": 2, "cols": 2})
    c.x("edit.deselectAll")
    p, _ = pdf(c, "table.pdf")
    c.ev("/OP true", p.count(r"/OP\s*true"))
    c.expect(p.count(r"/OP\s*true") >= 1, "the black cell edges overprint")


manual("X44", SEC, "An empty missing-glyph outline prints as nothing", notes="Empty missing-glyph outlines print as nothing; screen still shows a box",
       reason="needs a font whose .notdef glyph is empty; none ships with the harness")
manual("X45", SEC, "All Caps sharp s exports as shown", notes="All Caps text with sharp s exports as shown, extraction intact",
       reason="type ß in All Caps, export, copy the text from the PDF; the harness has no PDF text decoder")
manual("X46", SEC, "Book PDF export size limit names too-large chapters", notes="Book PDF export has a size limit and names too-large chapters",
       reason="reaching the limit needs a book larger than the cap; not practical in a release run")


@check("X47", SEC, "Batch PDF export reports overset text", notes="Batch PDF exports report overset text per file")
def x47(c):
    doc1(c)
    c.frame("Overset " * 400, rect=(72, 72, 200, 120))
    r = c.x("file.exportBatch", {"dir": c.out("batch"), "job": {"versions": [{"name": "v", "format": "pdf"}]}})
    c.ev("exportBatch", r)
    w = " ".join(str(x) for x in r.get("warnings") or [])
    c.expect(re.search(r"overset|do(?:es)? not fit", w) and ".pdf" in w, "the warnings report the overset text and name the file", w)


@check("X48", SEC, "PNG export at a metric size has no light edge", notes="PNG page exports at metric sizes have no light edge fringe")
def x48(c):
    doc1(c, preset="A5")
    rect(c, (-9, -9, 440, 610), fill="[Black]")
    f = c.x("file.exportPng", {"path": c.out("a5.png"), "ppi": 150})["files"][0]
    w, h = f["width"], f["height"]
    inner = pixel(f["path"], w // 2, h // 2)
    last = [pixel(f["path"], w - 1, h // 2), pixel(f["path"], w // 2, h - 1), pixel(f["path"], w - 1, h - 1)]
    c.ev("size, middle pixel, edge pixels", [(w, h), inner, last])
    c.expect(all(abs(sum(p[:3]) - sum(inner[:3])) <= 12 and (len(p) < 4 or p[3] > 240) for p in last),
             "the last column and row are as dark as the middle")


@check("X49", SEC, "PowerPoint export embeds fonts only when asked", notes="PowerPoint export embeds fonts only when asked")
def x49(c):
    doc1(c)
    c.frame("Slide text", rect=(72, 72, 400, 200))
    a = c.x("file.exportPptx", {"path": c.out("plain.pptx")})
    b = c.x("file.exportPptx", {"path": c.out("fonts.pptx"), "embedFonts": True})
    fa = [n for n in zip_names(a["path"]) if "font" in n.lower()]
    fb = [n for n in zip_names(b["path"]) if "font" in n.lower()]
    c.ev("font parts default / embedFonts", [fa, fb])
    c.expect(not fa, "no fonts by default")
    c.expect(bool(fb), "fonts with embedFonts")
