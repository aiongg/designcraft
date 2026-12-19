"""Opening, saving, import, export and data merge.

Most checks build their input with the engine under test (save, export IDML) and then change
the file with the standard library: a .designcraft file is a zip with document.json, an IDML
package a zip of XML parts. Spreadsheet and Word fixtures are written from scratch
(BIFF8 in a compound file, ODS and DOCX zips).
"""

import base64
import json
import os
import re
import struct
import time
import zipfile

from harness.fixtures import fixture, write_png
from harness.runner import check, manual, find_key, iter_items

SEC = "files"


# -- helpers -----------------------------------------------------------------------

def doc1(c, **kw):
    p = {"facingPages": False}
    p.update(kw)
    return c.new_doc(**p)


def opened(c, cmd, params):
    """A command that opens a document; the runner closes it after the check."""
    r = c.x(cmd, params)
    c.run.opened += 1
    return r


def zread(path):
    with zipfile.ZipFile(path) as z:
        return {n: z.read(n) for n in z.namelist()}


def zwrite(path, parts, first="mimetype"):
    """Write a zip; `first` (when present) goes first and uncompressed, as packages need."""
    with zipfile.ZipFile(path, "w", zipfile.ZIP_DEFLATED) as z:
        if first in parts:
            z.writestr(zipfile.ZipInfo(first), parts[first], compress_type=zipfile.ZIP_STORED)
        for n, b in parts.items():
            if n != first:
                z.writestr(n, b)


def doc_json_patch(src, dst, fn):
    """Rewrite a .designcraft file's document.json through fn(dict) -> dict."""
    parts = zread(src)
    d = json.loads(parts["document.json"])
    parts["document.json"] = json.dumps(fn(d)).encode()
    zwrite(dst, parts)


def idml_patch(src, dst, fn):
    """fn(name, text) -> text for every XML part of an IDML package."""
    parts = zread(src)
    out = {}
    for n, b in parts.items():
        if n.endswith(".xml"):
            t = b.decode("utf-8")
            out[n] = fn(n, t).encode("utf-8")
        else:
            out[n] = b
    zwrite(dst, out)


def idml_text(path, prefix=""):
    return "\n".join(b.decode("utf-8", "replace") for n, b in zread(path).items()
                     if n.endswith(".xml") and n.startswith(prefix))


def export_idml(c, name, **extra):
    p = {"path": c.out(name)}
    p.update(extra)
    r = c.x("file.exportIdml", p)
    c.ev("exportIdml warnings", (r or {}).get("warnings"))
    return p["path"]


def all_text(c):
    out = []
    for st in c.inspect().get("stories") or []:
        try:
            out.append(c.story(st["id"]).get("text", ""))
        except Exception:
            pass
    return "\n".join(out)


def cells_of(t):
    """Flatten table.get cells to a list of dicts (rows of cells or a flat list)."""
    cells = t.get("cells") or []
    flat = []
    for row in cells:
        if isinstance(row, list):
            flat.extend(x for x in row if isinstance(x, dict))
        elif isinstance(row, dict):
            flat.append(row)
    return flat


def table_of(c, sid, cells=True):
    """table.get for the first table in a story: select its marker character first."""
    st = next((s for s in c.inspect().get("stories") or [] if s.get("id") == sid), {})
    pv = st.get("preview") or ""
    if "\ue009" not in pv:
        c.fail(f"story {sid} holds no table (preview {pv[:80]!r})")
    pos = len(pv[:pv.index("\ue009")].encode())
    c.select_text(sid, pos, pos + 3)
    return c.x("table.get", {} if cells else {"cells": False})


def page_count(c):
    return c.inspect().get("pageCount")


def walk_items(doc):
    def walk(items):
        for it in items if isinstance(items, list) else []:
            if isinstance(it, dict):
                yield it
                yield from walk(it.get("children") or it.get("items"))
    for sp in (doc.get("spreads") or []) + (doc.get("parents") or []):
        yield from walk(sp.get("items"))


def warn_text(r):
    return json.dumps((r or {}).get("warnings") or [], ensure_ascii=False).lower()


# -- fixture writers -----------------------------------------------------------------

def _cfb(stream_name, data):
    """A version-4 compound file (4096-byte sectors) holding one stream of >= 4096 bytes."""
    SS = 4096
    if len(data) < SS:
        raise ValueError("stream must be at least 4096 bytes (no mini stream written)")
    nd = -(-len(data) // SS)
    # sectors: [data...][dir][fat...]
    nfat = 1
    while (nd + 1 + nfat) > nfat * (SS // 4):
        nfat += 1
    if nfat > 109:
        raise ValueError("stream too large for header DIFAT")
    fat = [0xFFFFFFFF] * (nfat * (SS // 4))
    for i in range(nd):
        fat[i] = i + 1 if i < nd - 1 else 0xFFFFFFFE
    dir_sec = nd
    fat[dir_sec] = 0xFFFFFFFE
    for k in range(nfat):
        fat[nd + 1 + k] = 0xFFFFFFFD

    def entry(name, typ, start, size, child=0xFFFFFFFF):
        n = name.encode("utf-16-le") + b"\0\0"
        e = n.ljust(64, b"\0") + struct.pack("<HBB", len(n), typ, 1)
        e += struct.pack("<III", 0xFFFFFFFF, 0xFFFFFFFF, child) + b"\0" * 16 + b"\0" * 4 + b"\0" * 16
        e += struct.pack("<IQ", start, size)
        return e
    d = entry("Root Entry", 5, 0xFFFFFFFE, 0, child=1) + entry(stream_name, 2, 0, len(data))
    d = d.ljust(SS, b"\0")
    hdr = b"\xD0\xCF\x11\xE0\xA1\xB1\x1A\xE1" + b"\0" * 16
    hdr += struct.pack("<HHHHH", 0x3E, 4, 0xFFFE, 12, 6) + b"\0" * 6
    hdr += struct.pack("<IIIIIIIII", 0, nfat, dir_sec, 0, 4096, 0xFFFFFFFE, 0, 0xFFFFFFFE, 0)
    difat = [nd + 1 + k for k in range(nfat)] + [0xFFFFFFFF] * (109 - nfat)
    hdr += struct.pack("<109I", *difat)
    hdr = hdr.ljust(SS, b"\0")
    body = data.ljust(nd * SS, b"\0")
    fatb = struct.pack(f"<{len(fat)}I", *fat)
    return hdr + body + d + fatb


def _rec(out, kind, data):
    out += struct.pack("<HH", kind, len(data)) + data


def _bof(dt):
    return b"\x00\x06" + struct.pack("<H", dt) + b"\0" * 12


def _xls_str(s):
    wide = any(ord(ch) > 0xFF for ch in s)
    return bytes([1 if wide else 0]) + (s.encode("utf-16-le") if wide else s.encode("latin-1"))


def xls_workbook(sheets, numbers_only=False):
    """Minimal BIFF8 workbook: sheets = [(name, rows)], rows of str/number cells.
    Mirrors craft-xls's own test writer (testing.rs)."""
    sst = []
    total = 0
    for _, rows in sheets:
        for row in rows:
            for v in row:
                if isinstance(v, str) and v:
                    total += 1
                    if v not in sst:
                        sst.append(v)
    out = bytearray()
    _rec(out, 0x0809, _bof(0x0005))
    for ifmt in (0, 14):
        xf = bytearray(20)
        xf[2:4] = struct.pack("<H", ifmt)
        _rec(out, 0x00E0, bytes(xf))
    patches = []
    for name, _ in sheets:
        patches.append(len(out) + 4)
        _rec(out, 0x0085, b"\0" * 6 + bytes([len(name)]) + _xls_str(name))
    parts = [struct.pack("<iI", total, len(sst))]
    for s in sst:
        parts.append(struct.pack("<H", len(s)) + _xls_str(s))
    kind, cur = 0x00FC, b""
    for p in parts:
        if len(cur) + len(p) > 8224:
            _rec(out, kind, cur)
            kind, cur = 0x003C, b""
        cur += p
    _rec(out, kind, cur)
    _rec(out, 0x000A, b"")
    for (_, rows), at in zip(sheets, patches):
        out[at:at + 4] = struct.pack("<I", len(out))
        _rec(out, 0x0809, _bof(0x0010))
        for r, row in enumerate(rows):
            for col, v in enumerate(row):
                if v == "" or v is None:
                    continue
                if isinstance(v, str):
                    _rec(out, 0x00FD, struct.pack("<HHHI", r, col, 0, sst.index(v)))
                else:
                    _rec(out, 0x0203, struct.pack("<HHHd", r, col, 0, float(v)))
        _rec(out, 0x000A, b"")
    return _cfb("Workbook", bytes(out))


@fixture("first-sheet.xls")
def _xls(path, run):
    # The second sheet's long text makes the stream big enough for regular sectors.
    data = xls_workbook([("First", [["alpha", "beta"], [1, 2], ["gamma", "delta"]]),
                         ("Second", [["SECONDSHEET " + "z" * 3900]])])
    with open(path, "wb") as f:
        f.write(data)


@fixture("big.xls")
def _big_xls(path, run):
    # 1,563 rows x 256 columns = 400,128 cells, over the 400,000-cell placement cap.
    rows = [[float(r * 256 + col) for col in range(256)] for r in range(1563)]
    with open(path, "wb") as f:
        f.write(xls_workbook([("Big", rows)]))


@fixture("first-sheet.ods")
def _ods(path, run):
    ns = ('xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" '
          'xmlns:table="urn:oasis:names:tc:opendocument:xmlns:table:1.0" '
          'xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" office:version="1.2"')

    def cell(t, extra=""):
        return f'<table:table-cell office:value-type="string"{extra}><text:p>{t}</text:p></table:table-cell>'
    t1 = ('<table:table table:name="First"><table:table-column table:number-columns-repeated="2"/>'
          '<table:table-row>' + cell("merged", ' table:number-columns-spanned="2"') +
          '<table:covered-table-cell/></table:table-row>'
          '<table:table-row>' + cell("one") + cell("two") + '</table:table-row></table:table>')
    t2 = ('<table:table table:name="Second"><table:table-row>' + cell("SECONDSHEET") +
          '</table:table-row></table:table>')
    content = (f'<?xml version="1.0" encoding="UTF-8"?><office:document-content {ns}>'
               f'<office:body><office:spreadsheet>{t1}{t2}</office:spreadsheet></office:body>'
               '</office:document-content>')
    manifest = ('<?xml version="1.0" encoding="UTF-8"?><manifest:manifest '
                'xmlns:manifest="urn:oasis:names:tc:opendocument:xmlns:manifest:1.0" manifest:version="1.2">'
                '<manifest:file-entry manifest:full-path="/" manifest:media-type="application/vnd.oasis.opendocument.spreadsheet"/>'
                '<manifest:file-entry manifest:full-path="content.xml" manifest:media-type="text/xml"/>'
                '</manifest:manifest>')
    zwrite(path, {"mimetype": b"application/vnd.oasis.opendocument.spreadsheet",
                  "content.xml": content.encode(), "META-INF/manifest.xml": manifest.encode()})


CSV_TEXT = "name;city\nJosé;Zürich\nZoë;Köln\nÅse;Malmö\n"


@fixture("merge-cp1252.csv")
def _cp1252(path, run):
    with open(path, "wb") as f:
        f.write(CSV_TEXT.replace("\n", "\r\n").encode("cp1252"))


@fixture("merge-utf16.csv")
def _utf16(path, run):
    with open(path, "wb") as f:
        f.write(b"\xff\xfe" + CSV_TEXT.replace(";", "\t").encode("utf-16-le"))


@fixture("merge-tab.csv")
def _tab(path, run):
    with open(path, "w", encoding="utf-8") as f:
        f.write("name\tcity\nAnna\tOslo\nBen\tRiga\nCleo\tLima\n")


@fixture("merge-semicolon.csv")
def _semi(path, run):
    with open(path, "w", encoding="utf-8") as f:
        f.write("name;city\nAnna;Oslo\nBen;Riga\nCleo;Lima\n")


@fixture("merge-many.csv")
def _many(path, run):
    with open(path, "w", encoding="utf-8") as f:
        f.write("name,city\n" + "".join(f"Person{i},Town{i}\n" for i in range(12)))


W = 'xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" ' \
    'xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"'


@fixture("word.docx")
def _docx(path, run):
    """Body in style RhBody (Georgia 14 pt) with a Hyperlink-styled link; a table whose cell has
    bold and italic runs; one footnote in style RhFootnote with a RhFootRef reference."""
    styles = f'''<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:styles {W}>
<w:docDefaults><w:rPrDefault><w:rPr><w:rFonts w:ascii="Courier New" w:hAnsi="Courier New"/><w:sz w:val="20"/></w:rPr></w:rPrDefault></w:docDefaults>
<w:style w:type="paragraph" w:default="1" w:styleId="Normal"><w:name w:val="Normal"/></w:style>
<w:style w:type="paragraph" w:styleId="RhBody"><w:name w:val="RhBody"/><w:rPr><w:rFonts w:ascii="Georgia" w:hAnsi="Georgia"/><w:sz w:val="28"/></w:rPr></w:style>
<w:style w:type="paragraph" w:styleId="RhFootnote"><w:name w:val="RhFootnote"/><w:rPr><w:i/><w:sz w:val="16"/></w:rPr></w:style>
<w:style w:type="character" w:default="1" w:styleId="DefaultParagraphFont"><w:name w:val="Default Paragraph Font"/></w:style>
<w:style w:type="character" w:styleId="Hyperlink"><w:name w:val="Hyperlink"/><w:basedOn w:val="DefaultParagraphFont"/><w:rPr><w:color w:val="0563C1"/><w:u w:val="single"/></w:rPr></w:style>
<w:style w:type="character" w:styleId="RhFootRef"><w:name w:val="RhFootRef"/><w:rPr><w:vertAlign w:val="superscript"/></w:rPr></w:style>
</w:styles>'''
    body = f'''<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:document {W}><w:body>
<w:p><w:pPr><w:pStyle w:val="RhBody"/></w:pPr><w:r><w:t xml:space="preserve">Before the link </w:t></w:r><w:hyperlink r:id="rIdLink"><w:r><w:rPr><w:rStyle w:val="Hyperlink"/></w:rPr><w:t>LINKTEXT</w:t></w:r></w:hyperlink><w:r><w:t xml:space="preserve"> after.</w:t></w:r><w:r><w:rPr><w:rStyle w:val="RhFootRef"/></w:rPr><w:footnoteReference w:id="1"/></w:r></w:p>
<w:tbl><w:tblGrid><w:gridCol w:w="3000"/><w:gridCol w:w="3000"/></w:tblGrid>
<w:tr><w:tc><w:p><w:r><w:rPr><w:b/></w:rPr><w:t>BOLDCELL</w:t></w:r></w:p></w:tc><w:tc><w:p><w:r><w:rPr><w:i/></w:rPr><w:t>ITALICCELL</w:t></w:r></w:p></w:tc></w:tr>
</w:tbl>
<w:p><w:pPr><w:pStyle w:val="RhBody"/></w:pPr><w:r><w:t>End.</w:t></w:r></w:p>
<w:sectPr/></w:body></w:document>'''
    notes = f'''<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:footnotes {W}>
<w:footnote w:type="separator" w:id="-1"><w:p><w:r><w:separator/></w:r></w:p></w:footnote>
<w:footnote w:type="continuationSeparator" w:id="0"><w:p><w:r><w:continuationSeparator/></w:r></w:p></w:footnote>
<w:footnote w:id="1"><w:p><w:pPr><w:pStyle w:val="RhFootnote"/></w:pPr><w:r><w:rPr><w:rStyle w:val="RhFootRef"/></w:rPr><w:footnoteRef/></w:r><w:r><w:t xml:space="preserve"> FOOTNOTETEXT</w:t></w:r></w:p></w:footnote>
</w:footnotes>'''
    ct = '''<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
<Default Extension="xml" ContentType="application/xml"/>
<Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/>
<Override PartName="/word/styles.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml"/>
<Override PartName="/word/footnotes.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.footnotes+xml"/>
</Types>'''
    rels = '''<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/>
</Relationships>'''
    drels = '''<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rIdS" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles" Target="styles.xml"/>
<Relationship Id="rIdF" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/footnotes" Target="footnotes.xml"/>
<Relationship Id="rIdLink" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/hyperlink" Target="https://example.com/" TargetMode="External"/>
</Relationships>'''
    zwrite(path, {"[Content_Types].xml": ct.encode(), "_rels/.rels": rels.encode(),
                  "word/document.xml": body.encode(), "word/styles.xml": styles.encode(),
                  "word/footnotes.xml": notes.encode(), "word/_rels/document.xml.rels": drels.encode()},
           first="[Content_Types].xml")


@fixture("pages3.pdf")
def _pdf3(path, run):
    s = run.session
    s.call("engine.execute", {"command": "file.new", "params": {"pages": 3, "facingPages": False}})
    s.call("engine.execute", {"command": "file.exportPdf", "params": {"path": path}})
    if "file.close" in run.commands:
        s.call("engine.execute", {"command": "file.close", "params": {}})


@fixture("tiny-1.png")
def _tiny(path, run):
    write_png(path, 64, 48, lambda x, y: (200, (x * 4) % 256, (y * 5) % 256))


# -- spreadsheets and Markdown --------------------------------------------------------

def place_into_frame(c, path, rect=(36, 36, 540, 700)):
    f = c.frame("", rect=rect)
    c.select_text(f["story"], 0)
    r = c.x("file.place", {"path": path})
    c.ev("file.place", r)
    return f, r


@check("F01", SEC, "Place .xls and .ods: a table of the first sheet",
       notes="Places the first sheet", items=[123, 124])
def f01(c):
    for name, first_cell in (("first-sheet.xls", "alpha"), ("first-sheet.ods", "merged")):
        doc1(c)
        f, r = place_into_frame(c, c.fx(name))
        t = table_of(c, f["story"])
        cells = cells_of(t)
        texts = [str(x.get("text", "")) for x in cells]
        c.ev(f"{name} table rows/cols", [t.get("rows"), t.get("columns")])
        c.expect(any(first_cell in s for s in texts), f"{name}: the first sheet's cells are in the table", texts[:6])
        c.expect("SECONDSHEET" not in c.story(f["story"]).get("text", "") and not any("SECONDSHEET" in s for s in texts),
                 f"{name}: the second sheet is not placed")
        if name.endswith(".ods"):
            spans = [[x.get("text"), x.get("colSpan")] for x in cells]
            c.expect(any(x.get("colSpan") == 2 for x in cells), "ods: the merged cell spans two columns", spans[:4])


@check("F02", SEC, "A .xls over the cell cap is placed in part, with a warning",
       notes="Large .xls is placed in part, with a warning")
def f02(c):
    doc1(c)
    p = c.fx("big.xls")
    f = c.frame("", rect=(36, 36, 540, 700))
    c.select_text(f["story"], 0)
    t0 = time.time()
    try:
        r = c.s.call("engine.execute", {"command": "file.place", "params": {"path": p}}, timeout=600)
    except Exception as e:
        c.fail(f"file.place of a 400,128-cell .xls failed: {e}")
    c.ev("seconds", round(time.time() - t0, 1))
    w = warn_text(r)
    c.ev("warnings", (r or {}).get("warnings"))
    c.expect(w not in ("", "[]"), "the place returns a warning")
    c.expect("too large" not in w or "rest" in w or "not read" in w, "it is a cut warning, not a refusal")
    t = table_of(c, f["story"], cells=False)
    c.ev("table rows x columns", [t.get("rows"), t.get("columns")])
    rows, cols = t.get("rows"), t.get("columns")
    if isinstance(rows, list):
        rows = len(rows)
    if isinstance(cols, list):
        cols = len(cols)
    c.expect(isinstance(rows, int) and isinstance(cols, int) and 0 < rows * cols < 400128,
             "fewer cells than the sheet holds were placed", [rows, cols])


@check("F03", SEC, "Place Markdown: headings, bold, lists and a real table",
       notes="Place Markdown as formatted text", items=[125])
def f03(c):
    doc1(c)
    f, r = place_into_frame(c, c.fx("doc.md"))
    text = c.story(f["story"]).get("text", "")
    c.ev("text", text)
    for mark in ("#", "**", "|"):
        c.expect(mark not in text, f"no {mark!r} in the placed text")
    c.expect("Heading" in text and "bold" in text, "the words arrive")
    t = table_of(c, f["story"])
    c.expect(bool(t) and bool(cells_of(t) or t.get("rows")), "the pipe table is a table", {k: t.get(k) for k in ("rows", "columns")})
    sid = f["story"]
    c.select_text(sid, 0, 3)
    hs = c.attrs().get("paragraphStyle")
    i = text.encode().index(b"Some")
    c.select_text(sid, i, i + 3)
    bs = c.attrs().get("paragraphStyle")
    c.ev("heading style, body style", [hs, bs])
    if hs is None:
        c.blocked("type.selectionAttrs has no paragraphStyle")
    c.expect(hs != bs, "the heading has its own paragraph style")
    j = text.encode().index(b"bold")
    c.select_text(sid, j, j + 4)
    ch = c.attrs().get("chars") or {}
    c.ev("bold run attrs", {k: ch.get(k) for k in ("fontStyle", "bold", "fontWeight")})
    c.expect("bold" in json.dumps(ch).lower(), "**bold** is set bold")


# -- packages, IDML speed, recovery --------------------------------------------------

@check("F04", SEC, "Package folder and zipped package open with their Document Fonts",
       notes=["Web build opens package folders and zipped packages", "Loads their Document Fonts"],
       items=[176], part="in the web build, File › Open Package Folder… and a dropped folder (the engine path is checked here)")
def f04(c):
    c.sample()
    d = c.out("pkg")
    r = c.x("file.package", {"dir": d, "idml": False}, timeout=300)
    c.ev("package warnings", (r or {}).get("warnings"))
    files = []
    for root, _, names in os.walk(d):
        for n in names:
            full = os.path.join(root, n)
            rel = os.path.relpath(full, os.path.dirname(d))
            if "Links" + os.sep in rel + os.sep and "Document Fonts" not in rel:
                continue
            with open(full, "rb") as fh:
                files.append({"path": rel.replace(os.sep, "/"), "base64": base64.b64encode(fh.read()).decode()})
    fonts = [f["path"] for f in files if "Document Fonts/" in f["path"]]
    c.ev("package files (no Links)", [f["path"] for f in files][:12])
    if not fonts:
        # The sample's fonts are bundled ones File › Package doesn't copy: give the package a
        # font of the repository's own (assets/fonts) so the loader has something to load.
        here = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
        fdir = os.path.join(here, "assets", "fonts")
        ttf = sorted(n for n in (os.listdir(fdir) if os.path.isdir(fdir) else []) if n.lower().endswith((".ttf", ".otf")))
        if not ttf:
            c.blocked("the package has no Document Fonts and assets/fonts has no font to add")
        top = os.path.basename(d)
        with open(os.path.join(fdir, ttf[0]), "rb") as fh:
            files.append({"path": f"{top}/Document Fonts/{ttf[0]}", "base64": base64.b64encode(fh.read()).decode()})
        fonts = [ttf[0]]
        c.ev("font added to the package", ttf[0])
    r = opened(c, "file.openPackage", {"files": files})
    c.ev("openPackage", {k: r.get(k) for k in ("index", "document", "documentFonts", "warnings")})
    n = r.get("documentFonts")
    n = len(n) if isinstance(n, list) else n
    c.expect(isinstance(n, int) and n > 0, "the package folder opens with its Document Fonts loaded", n)
    zp = c.out("pkg.zip")
    with zipfile.ZipFile(zp, "w", zipfile.ZIP_DEFLATED) as z:
        for f in files:
            z.writestr(f["path"], base64.b64decode(f["base64"]))
    with open(zp, "rb") as fh:
        r2 = opened(c, "file.openBytes", {"name": "pkg.zip", "base64": base64.b64encode(fh.read()).decode()})
    c.ev("openBytes zip", r2)
    pages = page_count(c)
    c.expect(r2 is not None and (pages or 0) >= 1, "the zipped package opens as a document", pages)


@check("F05", SEC, "IDML with many linked images opens, links listed",
       notes="Opening IDML with many linked images is faster", items=[114, 116],
       part="time a real long IDML book with hundreds of linked photos: it shows in seconds")
def f05(c):
    doc1(c, pages=4)
    src = c.out("imgs")
    os.makedirs(src, exist_ok=True)
    n = 40
    for i in range(n):
        p = os.path.join(src, f"img-{i:02}.png")
        write_png(p, 300, 200, lambda x, y, i=i: ((x + i * 9) % 256, (y * 3) % 256, (i * 23) % 256))
        page = i // 10
        c.x("file.place", {"path": p, "page": page, "x": 36 + (i % 5) * 100, "y": 36 + ((i // 5) % 2) * 120, "width": 90})
    path = export_idml(c, "many.idml", embedImages=False)
    t0 = time.time()
    r = opened(c, "file.open", {"path": path})
    secs = round(time.time() - t0, 2)
    c.ev("open seconds (40 linked images)", secs)
    links = c.x("links.list", {})
    c.ev("links", len(links or []))
    c.expect(len(links or []) == n, f"all {n} linked images are listed", len(links or []))
    c.expect(not (r or {}).get("warnings") or "missing" not in warn_text(r), "no missing-link warnings", (r or {}).get("warnings"))


@check("F06", SEC, "Recovery save skips a document that hasn't changed since its checkpoint",
       notes="Recovery saves skip unchanged documents")
def f06(c):
    doc1(c)
    f = c.frame("Recovery text")
    d = c.out("recovery")
    a = c.x("file.recovery.save", {"dir": d})
    b = c.x("file.recovery.save", {"dir": d})
    c.select_text(f["story"], 0)
    c.x("text.insert", {"text": "More "})
    e = c.x("file.recovery.save", {"dir": d})
    c.ev("saved: first, unchanged, after an edit", [a, b, e])
    c.expect((a or {}).get("saved", 0) >= 1, "the first checkpoint writes the edited document")
    c.eq((b or {}).get("saved"), 0, "a second checkpoint with no change writes nothing")
    c.expect((e or {}).get("saved", 0) >= 1, "after an edit the checkpoint writes again")


# -- data merge ---------------------------------------------------------------------

@check("F07", SEC, "Data merge splits tab- and semicolon-separated CSV into fields",
       notes="Reads tab- and semicolon-separated CSV")
def f07(c):
    doc1(c)
    for name in ("merge-tab.csv", "merge-semicolon.csv"):
        r = c.x("data.source.select", {"path": c.fx(name), "name": name})
        fields = [x.get("name") if isinstance(x, dict) else x for x in r.get("fields") or []]
        c.eq(fields, ["name", "city"], f"{name}: fields with no delimiter given")
        c.eq(r.get("records"), 3, f"{name}: records")


@check("F08", SEC, "Data merge reads Windows code-page and UTF-16 CSV",
       notes="Reads Excel CSV in Windows code pages or UTF-16", items=[154])
def f08(c):
    for name in ("merge-cp1252.csv", "merge-utf16.csv"):
        doc1(c)
        f = c.frame("", rect=(36, 36, 300, 80))
        c.select_text(f["story"], 0)
        r = c.x("data.source.select", {"path": c.fx(name), "name": name})
        fields = [x.get("name") if isinstance(x, dict) else x for x in r.get("fields") or []]
        c.ev(f"{name} select", r)
        c.eq(fields, ["name", "city"], f"{name}: fields")
        c.eq(r.get("records"), 3, f"{name}: records")
        c.x("data.placeholder.add", {"field": "name", "story": f["story"], "at": 0})
        c.x("data.merge", {})
        c.run.opened += 1
        txt = all_text(c)
        c.expect("José" in txt and "Zoë" in txt, f"{name}: the merged text has José and Zoë, decoded", txt[:120])


@check("F09", SEC, "Multiple records per page on a new print document (facing pages)",
       notes="Multiple records works on new documents", items=[155, 156])
def f09(c):
    c.new_doc()  # the default new document: print, facing pages
    fp = find_key(c.inspect().get("settings") or {}, "facingPages")
    c.ev("facingPages", fp)
    f = c.frame("", rect=(36, 36, 200, 60))
    c.select_text(f["story"], 0)
    c.x("data.source.select", {"path": c.fx("merge-many.csv"), "name": "merge-many.csv"})
    c.x("data.placeholder.add", {"field": "name", "story": f["story"], "at": 0})
    r = c.x("data.merge", {"perPage": "multiple"})
    c.run.opened += 1
    c.ev("merge", r)
    c.expect(r.get("records") == 12, "all 12 records merged", r.get("records"))
    c.expect(isinstance(r.get("pages"), int) and r["pages"] < 12, "records share pages", r.get("pages"))
    c.expect(fp is True, "the template is a facing-pages document (the default new print document)", fp)


@check("F10", SEC, "Each merged record gets its own anchored objects; source data left out",
       notes="Each record gets its own anchored objects")
def f10(c):
    doc1(c)
    f = c.frame("Card ", rect=(36, 36, 300, 200))
    g = c.x("frame.create", {"rect": [400, 400, 430, 430], "content": "graphic"})
    c.x("anchored.insert", {"ids": [g["id"]], "story": f["story"], "pos": 0})
    c.select_text(f["story"], len("Card ".encode()) + 3)
    c.x("data.source.select", {"path": c.fx("merge-semicolon.csv"), "name": "merge-semicolon.csv"})
    c.x("data.placeholder.add", {"field": "name", "story": f["story"], "at": len("Card ".encode()) + 3})
    r = c.x("data.merge", {})
    c.run.opened += 1
    c.ev("merge", r)
    doc = c.inspect()
    ids = [it.get("id") for it in walk_items(doc)]
    c.expect(len(ids) == len(set(ids)), "no item id appears twice in the merged document", len(ids))
    anch = c.x("anchored.list", {})
    c.ev("anchored objects", anch)
    c.expect(len(anch or []) >= 3, "each of the 3 records has its anchored object", len(anch or []))
    p = c.out("merged.designcraft")
    c.x("file.saveAs", {"path": p})
    raw = zread(p)["document.json"].decode("utf-8", "replace")
    c.expect("merge-semicolon.csv" not in raw, "the merged file keeps no link to the data source")


@check("F11", SEC, "The merged document opens on its first spread",
       notes="Merged document opens on its first spread", window=True)
def f11(c):
    doc1(c)
    f = c.frame("", rect=(36, 36, 300, 80))
    c.select_text(f["story"], 0)
    c.x("data.source.select", {"path": c.fx("merge-many.csv"), "name": "merge-many.csv"})
    c.x("data.placeholder.add", {"field": "name", "story": f["story"], "at": 0})
    r = c.x("data.merge", {})
    c.run.opened += 1
    c.ev("merge pages", r.get("pages"))
    cur = None
    for _ in range(10):
        time.sleep(0.5)
        cur = c.ui("ui.inspect").get("currentPage")
    c.ev("currentPage", cur)
    c.expect(r.get("pages", 0) >= 4, "the merge made several pages", r.get("pages"))
    c.expect(cur in (0, 1), "the view is on the first page, not a middle or last one", cur)
    c.shot("merged-view")


# -- saving ---------------------------------------------------------------------------

manual("F12", SEC, "Save As, Save a Copy and exports write after the save panel",
       notes="Save As, Save a Copy and exports write after the save panel",
       reason="needs the operating system's Save panel; the control channel can't answer it. File › Save As on a new document, Save → the file is written and the tab takes its name; same for Save a Copy and Export PDF")
manual("F13", SEC, "A failed save shows an alert with the reason",
       notes="Failed saves show an alert with the reason",
       reason="the alert follows the menu's Save panel, which scripts can't drive (control errors stay in the status line by design). Save As into a read-only folder → an alert names the document and the reason; the document stays unsaved")


@check("F14", SEC, "Save refuses to overwrite a file changed on disk",
       notes="Save refuses to overwrite a file changed on disk")
def f14(c):
    doc1(c)
    f = c.frame("Mine")
    p = c.out("conflict.designcraft")
    c.x("file.saveAs", {"path": p})
    other = b"another writer's bytes"
    time.sleep(0.05)
    with open(p, "wb") as fh:
        fh.write(other)
    c.select_text(f["story"], 0)
    c.x("text.insert", {"text": "More "})
    msg = c.x_err("file.save", {})
    c.expect("ondiskchanged" in msg.lower().replace(" ", "") or "changed" in msg.lower(), "the refusal says the file changed on disk", msg)
    with open(p, "rb") as fh:
        c.expect(fh.read() == other, "the other writer's bytes are left on disk")
    p2 = c.out("rescue.designcraft")
    c.x("file.saveAs", {"path": p2})
    c.expect(os.path.exists(p2), "Save As to another path still saves the edits")


@check("F15", SEC, "Exports report what they left out",
       notes="Menu exports report what they left out",
       part="File › Export PDF… on a document with overset text: the status line and an alert name the left-out text")
def f15(c):
    doc1(c)
    c.frame("Overset text " * 400, rect=(36, 36, 200, 80))
    r = c.x("file.exportPdf", {"path": c.out("overset.pdf")})
    c.expect(warn_text(r) not in ("", "[]"), "the export returns a warning about the overset text", (r or {}).get("warnings"))


# -- File Open and Place, books -------------------------------------------------------

manual("F16", SEC, "File Open and Place start in the active document's folder",
       notes="Start in the active document's folder",
       reason="the starting folder is what the operating system's file panel shows. Open a saved document from a folder, File › Open and File › Place → both panels start in that folder")


@check("F17", SEC, "Place with Import Options asks a multi-page PDF which page",
       notes="Place asks which page of a multi-page PDF", window=True)
def f17(c):
    doc1(c)
    pdf = c.fx("pages3.pdf")
    before = len(list(walk_items(c.inspect())))
    r = c.call("engine.execute", {"command": "app.placeWithOptions", "params": {"path": pdf}})
    c.ev("app.placeWithOptions", r)
    dlg = c.ui("ui.inspect").get("dialog")
    c.ev("dialog", dlg)
    c.expect(isinstance(dlg, dict) and "pdf" in str(dlg.get("id", "")).lower(), "the PDF page dialog opens", (dlg or {}).get("id") if isinstance(dlg, dict) else dlg)
    c.eq(len(list(walk_items(c.inspect()))), before, "nothing is placed before a page is chosen")
    c.shot("pdf-page-dialog")
    try:
        c.ui("ui.dialog.cancel", {})
    except Exception:
        pass


def make_book(c, name="b.dcbook"):
    d = c.out("book")
    os.makedirs(d, exist_ok=True)
    doc1(c)
    c.frame("Chapter one")
    ch = os.path.join(d, "ch1.designcraft")
    c.x("file.saveAs", {"path": ch})
    bp = os.path.join(d, name)
    c.x("book.new", {"path": bp})
    c.x("book.add", {"path": ch})
    try:
        c.x("book.close", {})
    except Exception:
        pass
    return bp, ch


@check("F18", SEC, "A book file given to Open goes to the Book panel",
       notes="Open in the Book panel from File Open, drag and drop, Open With", window=True, items=[87],
       part="drag a .dcbook onto the window, and Open With DesignCraft in Finder: both show it in the Book panel")
def f18(c):
    bp, _ = make_book(c)
    r = c.call("app.open", {"path": bp})
    c.ev("app.open", r)
    bl = c.x("book.list", {})
    c.ev("book.list", bl)
    c.expect(os.path.basename(str(bl.get("path", ""))) == os.path.basename(bp), "the book is open in the Book panel", bl.get("path"))
    c.shot("book-panel")
    c.x("book.close", {})


manual("F19", SEC, "Book files show in File Open without All files",
       notes="Show in File Open without All files",
       reason="the file type filter is in the operating system's Open panel. File › Open → .dcbook files are selectable without choosing All files (Windows, Linux)")
manual("F20", SEC, "Add Document and Load Styles hide book files",
       notes="Add Document and Load Styles hide unopenable book files",
       reason="the filter is in the operating system's Open panel. Book panel › Add Document and Load Styles → .dcbook files are not listed")


@check("F21", SEC, "A package written to a relative folder keeps the images in its PDF",
       notes="Packaging into a relative folder keeps PDF images")
def f21(c):
    import subprocess
    if not c.headless:
        c.blocked("runs designcraft-cli with its own working folder; headless runs only")
    cli = c.s.proc.args[0]
    work = c.out("rel")
    os.makedirs(work, exist_ok=True)
    img = os.path.join(work, "pic.png")
    write_png(img, 400, 300, lambda x, y: (x % 256, 40, y % 256))
    doc1(c)
    c.x("file.place", {"path": img, "x": 72, "y": 72, "width": 300})
    src = os.path.join(work, "doc.designcraft")
    c.x("file.saveAs", {"path": src})
    cmd = [cli, "run", "--in", src, "--cmd", 'file.package={"dir":"pkg","pdf":true}']
    p = subprocess.run(cmd, cwd=work, capture_output=True, text=True, timeout=300)
    c.ev("exit, stderr", [p.returncode, p.stderr[-300:]])
    c.expect(p.returncode == 0, "the package command succeeds")
    pdfs = [os.path.join(r, n) for r, _, ns in os.walk(os.path.join(work, "pkg")) for n in ns if n.endswith(".pdf")]
    c.ev("pdfs", pdfs)
    if not pdfs:
        c.fail("the package has no PDF")
    with open(pdfs[0], "rb") as fh:
        data = fh.read()
    c.expect(re.search(rb"/Subtype\s*/Image", data) is not None, "the package PDF holds the image")


# -- damaged documents --------------------------------------------------------------

@check("F22", SEC, "A story with a huge saved revision number opens and stays editable",
       notes="Very large story revision numbers open and stay editable")
def f22(c):
    doc1(c)
    c.frame("Revision text")
    src = c.out("rev-src.designcraft")
    c.x("file.saveAs", {"path": src})
    dst = c.out("rev-huge.designcraft")

    def bump(d):
        for s in d["stories"].values():
            s["rev"] = 2 ** 63 + 7
        return d
    doc_json_patch(src, dst, bump)
    opened(c, "file.open", {"path": dst})
    st = (c.inspect().get("stories") or [{}])[0]
    sid = st.get("id")
    c.select_text(sid, 0)
    c.x("text.insert", {"text": "Edited "})
    t = c.story(sid).get("text", "")
    c.expect(t.startswith("Edited Revision"), "the text takes an edit after opening", t)
    c.x("edit.undo", {})
    c.expect(c.story(sid).get("text", "").startswith("Revision"), "undo works on it")


@check("F23", SEC, "A story threading a deleted frame opens; orphaned text stays unplaced",
       notes="Stale frame references open; orphaned text stays unplaced")
def f23(c):
    doc1(c)
    c.frame("Placed story")
    c.frame("Orphan story", rect=(36, 300, 300, 400))
    src = c.out("stale-src.designcraft")
    c.x("file.saveAs", {"path": src})
    dst = c.out("stale.designcraft")
    gone = {}

    def stale(d):
        sts = sorted(d["stories"].values(), key=lambda s: s["id"])
        a, b = sts[0], sts[1]
        a["frames"] = list(a["frames"]) + [987654]
        gone["frame"] = b["frames"][0]
        b["frames"] = [987655]
        for sp in d["spreads"]:
            sp["items"] = [it for it in sp["items"] if it.get("id") != gone["frame"]]
        return d
    doc_json_patch(src, dst, stale)
    r = opened(c, "file.open", {"path": dst})
    c.ev("open", r)
    doc = c.inspect()
    texts = {s["id"]: c.story(s["id"]).get("text", "") for s in doc.get("stories") or []}
    c.ev("stories", texts)
    c.expect(any("Placed story" in t for t in texts.values()), "the placed story opens with its text")
    orphan = [s for s in doc.get("stories") or [] if "Orphan" in texts.get(s["id"], "")]
    c.expect(bool(orphan), "the orphaned text is kept")
    if orphan:
        c.expect(not orphan[0].get("frames"), "the orphaned story is in no frame", orphan[0].get("frames"))


# -- linked stories -------------------------------------------------------------------

@check("F24", SEC, "Placed pages keep linked copies tied to their own parent",
       notes="Placed pages keep copies linked to the parent")
def f24(c):
    doc1(c)
    a = c.frame("PARENTTEXT")
    c.x("story.placeAndLink", {"story": a["story"], "rect": [36, 300, 300, 400]})
    src = c.out("linked-src.designcraft")
    c.x("file.saveAs", {"path": src})
    doc1(c)
    o = c.frame("UNRELATED")
    c.x("file.place", {"path": src, "layoutPage": 1, "x": 0, "y": 0})
    links = c.x("story.links", {})
    c.ev("story.links", links)
    if not links:
        c.fail("the placed page has no linked story")
    lk = links[0]
    c.expect(lk.get("parent") != o["story"], "the copy's parent is not the unrelated story", lk)
    c.expect("PARENTTEXT" in c.story(lk["parent"]).get("text", ""), "the copy's parent is the placed parent story")
    c.select_text(o["story"], 0)
    c.x("text.insert", {"text": "edit "})
    after = c.x("story.links", {})
    c.expect(not any(x.get("outOfDate") for x in after or []), "editing the unrelated story leaves the link up to date", after)


def parent_item_doc(c):
    doc1(c, pages=2)
    r = c.x("frame.create", {"spread": {"kind": "parent", "index": 0}, "rect": [72, 72, 200, 200], "content": "graphic"})
    c.x("object.fill", {"swatch": "[Black]", "ids": [r["id"]]})
    ov = c.x("layout.overrideParentItems", {"page": 0})
    c.ev("override", ov)
    return r, ov


@check("F25", SEC, "IDML page copies stay linked to their parent items",
       notes="IDML page copies stay linked; deleted overrides export")
def f25(c):
    _, ov = parent_item_doc(c)
    ov2 = c.x("layout.overrideParentItems", {"page": 1})
    if ov2 and ov2.get("ids"):
        c.x("selection.set", {"ids": ov2["ids"]})
        c.x("edit.clear", {}) if c.has_cmd("edit.clear") else c.x("object.delete", {})
    p = export_idml(c, "overrides.idml")
    xml = idml_text(p, "Spreads/")
    lists = re.findall(r'OverrideList="([^"]*)"', xml)
    c.ev("OverrideList values", lists)
    toks = [t for v in lists for t in v.split()]
    c.expect(len(toks) >= 2 and len(toks) % 2 == 0, "override lists are (parent, copy) pairs", toks)
    c.expect("n" in toks[1::2], "the deleted override is written as n")
    # document.inspect doesn't show the link, so reopen and export again: a copy that lost its
    # link would be written as a fresh id that names no item.
    opened(c, "file.open", {"path": p})
    p2 = export_idml(c, "overrides-again.idml")
    xml2 = idml_text(p2, "Spreads/")
    lists2 = re.findall(r'OverrideList="([^"]*)"', xml2)
    t2 = [t for v in lists2 for t in v.split()]
    copies = [cp for cp in t2[1::2] if cp != "n"]
    c.ev("OverrideList after reopening", lists2)
    c.expect(bool(copies) and all(re.search(rf'Self="{re.escape(cp)}"', xml2) for cp in copies),
             "after reopening, each kept copy is still paired with an item on the page", copies)


# -- IDML import ----------------------------------------------------------------------

@check("F26", SEC, "IDML import: a based-on style whose name ends in a space",
       notes="Handles style names ending in a space")
def f26(c):
    doc1(c)
    c.x("style.paragraph.create", {"name": "Base ", "chars": {"size": 23}})
    c.x("style.paragraph.create", {"name": "Child", "basedOn": "Base "})
    f = c.frame("Styled text")
    c.select_all_text(f["story"])
    c.x("style.paragraph.apply", {"name": "Child"})
    p = export_idml(c, "space.idml")
    xml = idml_text(p, "Resources/Styles")
    c.expect('Name="Base "' in xml or "ParagraphStyle/Base " in xml, "the export keeps the trailing space")
    opened(c, "file.open", {"path": p})
    sid = (c.inspect().get("stories") or [{}])[0].get("id")
    c.select_all_text(sid)
    size = (c.attrs().get("chars") or {}).get("size")
    c.eq(size, 23, "Child's text takes its base style's size after import")


def patch_open(c, src, name, fn):
    dst = c.out(name)
    idml_patch(src, dst, fn)
    r = opened(c, "file.open", {"path": dst})
    c.ev("open warnings", (r or {}).get("warnings"))
    return r


@check("F27", SEC, "IDML import: an anchored text frame whose story is missing",
       notes="Handles anchored frames with a missing story")
def f27(c):
    doc1(c)
    host = c.frame("Host text here")
    t = c.frame("Inner", rect=(400, 400, 480, 440))
    c.x("anchored.insert", {"ids": [t["id"]], "story": host["story"], "pos": 0})
    p = export_idml(c, "anchored.idml")
    hit = {"n": 0}

    def fn(n, s):
        if not n.startswith("Stories/"):
            return s

        def rep(m):
            hit["n"] += 1
            return m.group(1) + 'ParentStory="uRhMissing"'
        return re.sub(r'(<TextFrame\b[^>]*?)ParentStory="[^"]*"', rep, s)
    r = patch_open(c, p, "anchored-missing.idml", fn)
    c.ev("anchored text frames repointed", hit["n"])
    if not hit["n"]:
        c.blocked("the export has no anchored TextFrame inside a story to repoint")
    c.expect(r is not None, "the package opens")
    c.expect(any("Host text" in c.story(s["id"]).get("text", "") for s in c.inspect().get("stories") or []),
             "the host story is there")


@check("F28", SEC, "IDML import: stray private-use characters are dropped with a warning",
       notes="Handles stray private-use characters")
def f28(c):
    doc1(c)
    c.frame("Plain words")
    p = export_idml(c, "pua.idml")

    def fn(n, s):
        return s.replace("Plain words", "Plain words", 1) if n.startswith("Stories/") else s
    r = patch_open(c, p, "pua-patched.idml", fn)
    txt = all_text(c)
    c.expect("" not in txt and "Plain" in txt, "the marker character is left out of the text", txt)
    c.expect(warn_text(r) not in ("", "[]"), "the import warns about it")


@check("F29", SEC, "IDML import: over-deep nesting is dropped with a warning",
       notes="Over-deep nesting is dropped with a warning")
def f29(c):
    doc1(c)
    c.x("frame.create", {"rect": [72, 72, 144, 144], "content": "graphic"})
    p = export_idml(c, "deep.idml")
    done = {"n": 0}

    def fn(n, s):
        if not n.startswith("Spreads/") or done["n"]:
            return s
        m = re.search(r"<Rectangle\b.*?</Rectangle>", s, re.S)
        if not m:
            return s
        depth = 60
        opens = "".join(f'<Group Self="rhg{i}" ItemTransform="1 0 0 1 0 0">' for i in range(depth))
        done["n"] = depth
        return s[:m.start()] + opens + m.group(0) + "</Group>" * depth + s[m.end():]
    r = patch_open(c, p, "deep-patched.idml", fn)
    if not done["n"]:
        c.blocked("no Rectangle in the exported spread to nest")
    c.expect(r is not None, "the package opens (no crash)")
    c.expect("nest" in warn_text(r) or "deep" in warn_text(r) or "left out" in warn_text(r) or "dropped" in warn_text(r),
             "the import warns that nesting was dropped", (r or {}).get("warnings"))


manual("F30", SEC, "IDML import keeps symbol-font bullets, also from Document Fonts",
       notes="Keeps symbol-font bullets, also from Document Fonts", items=[172],
       reason="needs an InDesign IDML package whose bullets are glyphs of a symbol font, with that font in its Document Fonts folder and not installed")


@check("F31", SEC, "IDML: anchored object settings in object styles survive import and export",
       notes="Keeps anchored object settings in object styles")
def f31(c):
    doc1(c)
    c.x("style.object.create", {"name": "RhObj"})
    p = export_idml(c, "objstyle.idml")
    hit = {"n": 0}

    def fn(n, s):
        if "Styles" not in n:
            return s

        def rep(m):
            hit["n"] += 1
            head = m.group(1)
            return (head + ' EnableAnchoredObjectOptions="true">'
                    '<AnchoredObjectSetting AnchoredPosition="Anchored" AnchorPoint="TopRightAnchor" '
                    'HorizontalAlignment="RightAlign" AnchorXoffset="7"/>')
        return re.sub(r'(<ObjectStyle\b[^>]*Name="RhObj"[^>]*?)\s*>', rep, s, count=1)
    patch_open(c, p, "objstyle-patched.idml", fn)
    if not hit["n"]:
        c.blocked("the export has no ObjectStyle element for RhObj")
    p2 = export_idml(c, "objstyle-again.idml")
    xml = idml_text(p2, "Resources/Styles")
    m = re.search(r'<ObjectStyle\b[^>]*Name="RhObj".*?</ObjectStyle>', xml, re.S)
    body = m.group(0) if m else ""
    c.ev("RhObj after the round trip", body[:400])
    c.expect('EnableAnchoredObjectOptions="true"' in body, "the anchored options flag is kept")
    c.expect("TopRightAnchor" in body and "RightAlign" in body, "the anchored object settings are kept")


@check("F32", SEC, "IDML: custom image alt text is kept and reaches HTML export",
       notes="Keeps custom image alt text, also in HTML export")
def f32(c):
    doc1(c)
    c.x("file.place", {"path": c.fx("small.png"), "x": 72, "y": 72, "width": 200, "embed": True})
    p = export_idml(c, "alt.idml")
    hit = {"n": 0}

    def fn(n, s):
        if not n.startswith("Spreads/"):
            return s
        s2 = re.sub(r"(<Rectangle\b[^>]*>)",
                    r'\1<ObjectExportOption AltTextSourceType="SourceCustom" CustomAltText="Rh custom alt"/>', s, count=1)
        hit["n"] += s2 != s
        return s2
    patch_open(c, p, "alt-patched.idml", fn)
    if not hit["n"]:
        c.blocked("no Rectangle in the exported spread")
    h = c.x("file.exportHtml", {})
    html = (h or {}).get("text", "")
    c.expect('alt="Rh custom alt"' in html, "the HTML image has the custom alt text",
             re.findall(r"<img[^>]{0,200}", html)[:2])


manual("F33", SEC, "IDML import keeps text on a path",
       notes="Keeps text on a path",
       reason="needs an InDesign .indd with type on a path (the converter writes it as a TextFrame with a TextPath child); open it → the text follows the path")


@check("F34", SEC, "IDML keeps inner shadow, glows, bevel and satin",
       notes="Keeps inner shadow, glow, bevel and satin")
def f34(c):
    doc1(c)
    r = c.x("frame.create", {"rect": [72, 72, 200, 200], "content": "graphic"})
    c.x("object.fill", {"swatch": "[Black]", "ids": [r["id"]]})
    eff = {k: {"on": True} for k in ("innerShadow", "outerGlow", "innerGlow", "bevel", "satin")}
    c.x("object.effects", {"effects": eff, "ids": [r["id"]]})
    p = export_idml(c, "effects.idml")
    opened(c, "file.open", {"path": p})
    p2 = export_idml(c, "effects-again.idml")
    xml = idml_text(p2)
    for tag in ("InnerShadowSetting", "OuterGlowSetting", "InnerGlowSetting", "BevelAndEmbossSetting", "SatinSetting"):
        m = re.search(rf'<{tag}\b[^>]*Applied="true"', xml)
        c.expect(m is not None, f"{tag} is on after import and export again")


# -- IDML export ----------------------------------------------------------------------

@check("F35", SEC, "IDML export writes clean colour and tint values",
       notes="Writes clean colour and tint values")
def f35(c):
    doc1(c)
    c.x("swatch.create", {"name": "RhCmyk", "color": {"c": 85, "m": 40, "y": 7, "k": 3}})
    r = c.x("frame.create", {"rect": [72, 72, 200, 200], "content": "graphic"})
    c.x("object.fill", {"swatch": "RhCmyk", "tint": 0.4, "ids": [r["id"]]})
    p = export_idml(c, "colour.idml")
    xml = idml_text(p)
    vals = re.findall(r'\s(?:ColorValue|TintValue|FillTint)="([^"]*)"', xml)
    c.ev("colour and tint values", vals[:12])
    noisy = [v for v in vals if re.search(r"\d\.\d{5,}", v)]
    c.expect(not noisy, "no float noise in colour or tint values", noisy[:5])
    cv = re.search(r'<Color\b[^>]*Name="RhCmyk"[^>]*\sColorValue="([^"]*)"|<Color\b[^>]*\sColorValue="([^"]*)"[^>]*Name="RhCmyk"', xml)
    if cv:
        c.eq((cv.group(1) or cv.group(2)).split(), ["85", "40", "7", "3"], "RhCmyk ColorValue")


@check("F36", SEC, "IDML export draws no box around every hyperlink",
       notes="No box around every hyperlink")
def f36(c):
    doc1(c)
    f = c.frame("Visit the site")
    c.select_text(f["story"], 10, 14)
    c.x("hyperlink.create", {"url": "https://example.com/"})
    p = export_idml(c, "links.idml")
    vis = re.findall(r'<Hyperlink\b[^>]*?Visible="([^"]*)"', idml_text(p))
    c.ev("Hyperlink Visible values", vis)
    c.expect(bool(vis) and all(v == "false" for v in vis), "a link made here is written invisible")


@check("F37", SEC, "IDML save asks before dropping hyphenation exceptions",
       notes="Warns before dropping hyphenation exceptions")
def f37(c):
    doc1(c)
    c.frame("An example")
    c.x("hyphenation.addException", {"word": "ex~am~ple"})
    losses = c.x("file.idmlLosses", {})
    c.ev("idmlLosses", losses)
    c.expect((losses or {}).get("hyphenationExceptions", 0) >= 1, "the exception counts as an IDML loss")
    p = c.out("hyph.idml")
    msg = c.x_err("file.saveAs", {"path": p})
    c.expect("hyphenation" in msg.lower(), "the refusal names hyphenation exceptions", msg)
    c.expect(not os.path.exists(p), "nothing is written when refused")
    r = c.x("file.exportIdml", {"path": c.out("hyph-export.idml")})
    c.expect("hyphenation" in warn_text(r), "IDML export warns about them", (r or {}).get("warnings"))


@check("F38", SEC, "An IDML with overridden parent items exports in pairs and opens",
       notes="Files with overridden parent items open")
def f38(c):
    parent_item_doc(c)
    p = export_idml(c, "parent-overrides.idml")
    lists = re.findall(r'OverrideList="([^"]*)"', idml_text(p, "Spreads/"))
    toks = [t for v in lists for t in v.split()]
    c.ev("OverrideList", lists)
    c.expect(len(toks) >= 2 and len(toks) % 2 == 0, "each overridden parent item is written with its override")
    r = opened(c, "file.open", {"path": p})
    c.eq(page_count(c), 2, "the file opens with its pages")


# -- Word import ----------------------------------------------------------------------

def place_word(c):
    doc1(c)
    f, r = place_into_frame(c, c.fx("word.docx"))
    return f, r


@check("F39", SEC, "Word import keeps bold and italic in table cells",
       notes="Keeps bold and italic in table cells")
def f39(c):
    f, _ = place_word(c)
    t = table_of(c, f["story"])
    c.ev("cells", [x.get("text") for x in cells_of(t)])
    h = c.x("file.exportHtml", {}).get("text", "")
    m_b = re.search(r"<(b|strong)\b[^>]*>\s*BOLDCELL|font-weight:\s*(bold|700)[^>]*>\s*BOLDCELL", h)
    m_i = re.search(r"<(i|em)\b[^>]*>\s*ITALICCELL|font-style:\s*italic[^>]*>\s*ITALICCELL", h)
    c.ev("html around the cells", re.findall(r".{0,80}(?:BOLDCELL|ITALICCELL)", h)[:2])
    c.expect(m_b is not None, "the bold run in the cell is bold")
    c.expect(m_i is not None, "the italic run in the cell is italic")


@check("F40", SEC, "Word import keeps footnote paragraph and character styles",
       notes="Keeps footnote paragraph and character styles")
def f40(c):
    f, _ = place_word(c)
    sl = c.x("style.list", {})
    c.ev("styles", {k: sl.get(k) for k in ("paragraph", "character")})
    c.expect("RhFootnote" in (sl.get("paragraph") or []), "the footnote paragraph style is imported")
    c.expect("RhFootRef" in (sl.get("character") or []), "the footnote reference character style is imported")
    notes = c.x("footnote.list", {})
    c.ev("footnotes", notes)
    c.expect(any("FOOTNOTETEXT" in str(n.get("text")) for n in notes or []), "the footnote text is placed")


@check("F41", SEC, "Placed Word footnote style becomes the document's footnote style",
       notes="Placed footnote style becomes the document's")
def f41(c):
    place_word(c)
    p = c.out("word.designcraft")
    c.x("file.saveAs", {"path": p})
    d = json.loads(zread(p)["document.json"])
    fo = d.get("footnoteOptions") or {}
    c.ev("footnoteOptions", fo)
    c.expect("RhFootnote" in json.dumps(fo), "Footnote Options use the Word footnote style")


@check("F42", SEC, "Word links keep their paragraph's font and size",
       notes="Links keep their paragraph's font and size")
def f42(c):
    f, _ = place_word(c)
    sid = f["story"]
    text = c.story(sid).get("text", "")
    i = at_b(text, "Before")
    c.select_text(sid, i, i + 6)
    body = c.attrs().get("chars") or {}
    j = at_b(text, "LINKTEXT")
    c.select_text(sid, j, j + 8)
    link = c.attrs().get("chars") or {}
    pick = lambda ch: {k: ch.get(k) for k in ("fontFamily", "size")}
    c.ev("body, link", [pick(body), pick(link)])
    c.eq(pick(link), pick(body), "the link's font and size match its paragraph's")
    sl = c.x("style.list", {})
    c.expect("Default Paragraph Font" not in (sl.get("character") or []), "no Default Paragraph Font character style is added")


def at_b(s, sub):
    return len(s[:s.index(sub)].encode())


# -- HTML, EPUB, text, PPTX, XML export ------------------------------------------------

@check("F43", SEC, "HTML and reflowable EPUB include anchored linked images",
       notes="HTML and reflowable EPUB include anchored linked images")
def f43(c):
    doc1(c)
    f = c.frame("Text with a picture: ")
    g = c.x("frame.create", {"rect": [400, 400, 480, 460], "content": "graphic"})
    c.x("file.place", {"path": c.fx("small.png"), "frame": g["id"]})
    ln = c.x("links.list", {})
    c.ev("link storage", [x.get("storage") for x in ln or []])
    c.x("anchored.insert", {"ids": [g["id"]], "story": f["story"], "pos": len("Text with a picture: ".encode())})
    h = c.x("file.exportHtml", {})
    c.expect("<img" in (h or {}).get("text", ""), "the HTML has the image", (h or {}).get("warnings"))
    ep = c.out("anchored.epub")
    c.x("file.exportEpub", {"path": ep})
    names = list(zread(ep))
    imgs = [n for n in names if re.search(r"\.(png|jpe?g|gif|webp)$", n, re.I)]
    c.ev("epub images", imgs)
    c.expect(bool(imgs), "the EPUB holds the image")


@check("F44", SEC, "HTML and text export keep cross-references, list numbers and bullets",
       notes="Keep cross-references, list numbers and bullets")
def f44(c):
    doc1(c)
    f = c.frame("Chapter Start\nFirst item\nSecond item\nSee ", rect=(36, 36, 400, 300))
    sid = f["story"]
    t = c.story(sid)["text"]
    a, b = at_b(t, "First"), at_b(t, "Second item") + len("Second item")
    c.select_text(sid, a, b)
    c.x("list.bullets", {"on": True})
    t = c.story(sid)["text"]
    end = len(t.encode())
    c.select_text(sid, end)
    c.x("xref.insert", {"paragraph": "Chapter Start"})
    xr = c.x("xref.list", {})
    c.ev("xref", xr)
    h = c.x("file.exportHtml", {}).get("text", "")
    c.expect("<li" in h, "the bulleted paragraphs are list items in HTML")
    see = re.search(r"See\s*(.{0,60})", re.sub(r"<[^>]+>", "", h))
    c.ev("HTML after 'See'", see.group(1) if see else None)
    c.expect(bool(see) and "Chapter Start" in see.group(1), "the cross-reference text is in the HTML")
    tx = c.x("file.exportText", {"story": sid}).get("text", "")
    c.ev("text export", tx)
    c.expect("•" in tx or "•" in tx, "Text Only export has the bullets")
    c.expect(tx.count("Chapter Start") >= 2, "Text Only export has the cross-reference text")


@check("F45", SEC, "PowerPoint export keeps named dashed and dotted strokes",
       notes="PowerPoint export keeps named dashed and dotted strokes")
def f45(c):
    doc1(c)
    c.x("strokeStyle.new", {"name": "RhDash", "type": "dash", "pattern": [6, 3]})
    c.x("strokeStyle.new", {"name": "RhDot", "type": "dot"})
    for i, nm in enumerate(("RhDash", "RhDot")):
        r = c.x("frame.create", {"rect": [72, 72 + i * 150, 300, 172 + i * 150], "content": "graphic"})
        c.x("object.stroke", {"ids": [r["id"]], "weight": 4, "swatch": "[Black]", "type": {"kind": "style", "name": nm}})
    p = c.out("strokes.pptx")
    r = c.x("file.exportPptx", {"path": p, "rasterize": False})
    c.ev("warnings", (r or {}).get("warnings"))
    xml = "\n".join(b.decode("utf-8", "replace") for n, b in zread(p).items() if n.startswith("ppt/slides/slide"))
    dashes = re.findall(r"<a:(prstDash|custDash)\b[^>]*", xml)
    c.ev("dash elements", re.findall(r"<a:(?:prstDash|custDash)\b[^>]{0,60}", xml))
    c.expect(len(dashes) >= 2, "both shapes have a dash pattern in the slide (not solid)")


@check("F46", SEC, "XML export replaces invalid tag names from a file",
       notes="XML export replaces invalid tag names with fallback names")
def f46(c):
    doc1(c)
    f = c.frame("Tagged text")
    c.x("xml.tag", {"tag": "RhTag", "ids": [f["id"]]})
    src = c.out("xml-src.designcraft")
    c.x("file.saveAs", {"path": src})
    dst = c.out("xml-evil.designcraft")
    evil = 'a><evil x="1'
    hit = {"n": 0}

    def patch(d):
        s = json.dumps(d)
        hit["n"] = s.count('"RhTag"')
        return json.loads(s.replace('"RhTag"', json.dumps(evil)))
    doc_json_patch(src, dst, patch)
    if not hit["n"]:
        c.blocked("the saved document doesn't hold the tag name RhTag")
    opened(c, "file.open", {"path": dst})
    x = c.x("file.exportXml", {}).get("text", "")
    c.ev("xml", x[:300])
    c.expect("<evil" not in x, "the invalid name doesn't reach the markup")
    c.expect("<Object" in x, "the frame is written with the fallback tag")
