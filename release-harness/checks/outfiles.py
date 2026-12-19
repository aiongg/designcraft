"""Readers for exported files (PDF, JPEG, PNG, zip) and a book builder, shared by the
pages, colour and output sections. Python standard library only: no qpdf, mdls or sips."""

import os
import re
import struct
import zipfile
import zlib


# -- PDF ----------------------------------------------------------------------

class Pdf:
    """A PDF read as text: the file itself plus every Flate stream decompressed, so objects
    inside object streams and content streams can be searched too."""

    def __init__(self, path):
        with open(path, "rb") as f:
            self.raw = f.read()
        self.size = len(self.raw)
        parts = [self.raw]
        for m in re.finditer(rb"stream\r?\n", self.raw):
            start = m.end()
            end = self.raw.find(b"endstream", start)
            if end < 0:
                continue
            try:
                parts.append(zlib.decompressobj().decompress(self.raw[start:end]))
            except zlib.error:
                pass
        self.text = b"\n".join(parts).decode("latin-1")

    def count(self, pattern):
        return len(re.findall(pattern, self.text))

    def dicts_with(self, pattern):
        """Every innermost-enclosing << >> dictionary around a match of pattern."""
        out = []
        for m in re.finditer(pattern, self.text):
            d = _enclosing_dict(self.text, m.start())
            if d and d not in out:
                out.append(d)
        return out

    def pages(self):
        """Page dictionaries (/Type /Page, not /Pages)."""
        return self.dicts_with(r"/Type\s*/Page(?![A-Za-z])")

    def media_boxes(self):
        out = []
        for d in self.pages():
            b = box(d, "MediaBox")
            if b:
                out.append(b)
        return out

    def images(self):
        """Image XObjects: {width, height, cs, filter, bpc, dict}."""
        out = []
        for d in self.dicts_with(r"/Subtype\s*/Image"):
            out.append({"width": _num(d, "Width"), "height": _num(d, "Height"),
                        "cs": _name_or_obj(d, "ColorSpace"), "filter": _name_or_obj(d, "Filter"),
                        "bpc": _num(d, "BitsPerComponent"), "dict": d[:300]})
        return out


def _enclosing_dict(t, pos):
    depth, i, start = 0, pos - 1, None
    while i > 0:
        two = t[i - 1:i + 1]
        if two == ">>":
            depth += 1
            i -= 2
        elif two == "<<":
            if depth == 0:
                start = i - 1
                break
            depth -= 1
            i -= 2
        else:
            i -= 1
    if start is None:
        return None
    depth, j = 0, start
    while j < len(t) - 1:
        two = t[j:j + 2]
        if two == "<<":
            depth += 1
            j += 2
        elif two == ">>":
            depth -= 1
            j += 2
            if depth == 0:
                return t[start:j]
        else:
            j += 1
    return None


def _num(d, key):
    m = re.search(r"/" + key + r"\s+(-?[\d.]+)", d)
    return float(m.group(1)) if m else None


def _name_or_obj(d, key):
    m = re.search(r"/" + key + r"\s*(\[[^\]]*\]|/[A-Za-z0-9]+|\d+\s+\d+\s+R)", d)
    return m.group(1) if m else None


def box(d, key):
    m = re.search(r"/" + key + r"\s*\[\s*([-\d.\s]+)\]", d)
    if not m:
        return None
    v = [float(x) for x in m.group(1).split()]
    return v if len(v) == 4 else None


def wh(b):
    return (round(b[2] - b[0], 2), round(b[3] - b[1], 2))


# -- JPEG and PNG -------------------------------------------------------------

def jpeg_info(path):
    """{width, height, components, density: (unit, x, y) or None, adobe: bool, exif: bool}."""
    with open(path, "rb") as f:
        b = f.read()
    if b[:2] != b"\xff\xd8":
        return None
    info = {"density": None, "adobe": False, "exif": False}
    i = 2
    while i < len(b) - 4:
        if b[i] != 0xFF:
            i += 1
            continue
        mk = b[i + 1]
        if mk in (0xD8, 0x01) or 0xD0 <= mk <= 0xD7:
            i += 2
            continue
        n = struct.unpack(">H", b[i + 2:i + 4])[0]
        seg = b[i + 4:i + 2 + n]
        if mk == 0xE0 and seg[:5] == b"JFIF\0":
            info["density"] = (seg[7], struct.unpack(">H", seg[8:10])[0], struct.unpack(">H", seg[10:12])[0])
        elif mk == 0xE1 and seg[:6] == b"Exif\0\0":
            info["exif"] = True
        elif mk == 0xEE and seg[:5] == b"Adobe":
            info["adobe"] = True
        elif mk in (0xC0, 0xC1, 0xC2):
            info["height"], info["width"] = struct.unpack(">HH", seg[1:5])
            info["components"] = seg[5]
            return info
        elif mk == 0xDA:
            break
        i += 2 + n
    return info


def png_info(path):
    """{width, height, colorType, ppm: pixels per metre or None}."""
    with open(path, "rb") as f:
        b = f.read()
    if b[:8] != b"\x89PNG\r\n\x1a\n":
        return None
    info = {"ppm": None}
    pos = 8
    while pos < len(b):
        n = struct.unpack(">I", b[pos:pos + 4])[0]
        tag = b[pos + 4:pos + 8]
        body = b[pos + 8:pos + 8 + n]
        if tag == b"IHDR":
            info["width"], info["height"] = struct.unpack(">II", body[:8])
            info["colorType"] = body[9]
        elif tag == b"pHYs" and body[8] == 1:
            info["ppm"] = struct.unpack(">I", body[:4])[0]
        elif tag == b"IDAT":
            break
        pos += 12 + n
    return info


def jpeg_with_orientation(src, dst, orientation):
    """Copy a JPEG and insert an EXIF APP1 segment that holds only an Orientation tag."""
    with open(src, "rb") as f:
        b = f.read()
    tiff = (b"MM\0\x2a" + struct.pack(">I", 8) + struct.pack(">H", 1)
            + struct.pack(">HHIHH", 0x0112, 3, 1, orientation, 0) + struct.pack(">I", 0))
    seg = b"Exif\0\0" + tiff
    app1 = b"\xff\xe1" + struct.pack(">H", len(seg) + 2) + seg
    with open(dst, "wb") as f:
        f.write(b[:2] + app1 + b[2:])


def saved_json(c, name="doc.designcraft"):
    """The active document as the engine saves it (document.json of the package), for state
    document.inspect doesn't report (parent pages, showParentItems)."""
    import json
    p = c.out(name)
    c.x("file.saveACopy", {"path": p})
    with zipfile.ZipFile(p) as z:
        return json.loads(z.read("document.json"))


def zip_names(path):
    with zipfile.ZipFile(path) as z:
        return z.namelist()


# -- books ----------------------------------------------------------------------

def make_chapters(c, folder, specs, facing=True):
    """Save one document per spec {name, pages, heading} in folder; returns their paths.
    Each document has a 'Heading' paragraph style used by its heading text."""
    os.makedirs(folder, exist_ok=True)
    paths = []
    for sp in specs:
        c.new_doc(pages=sp.get("pages", 2), facingPages=facing)
        c.x("style.paragraph.create", {"name": "Heading"})
        f = c.frame(sp["heading"] + "\nBody text.", rect=(72, 72, 400, 300))
        c.select_text(f["story"], 0, len(sp["heading"].encode()))
        c.x("style.paragraph.apply", {"name": "Heading"})
        p = os.path.join(folder, sp["name"] + ".designcraft")
        c.x("file.saveAs", {"path": p})
        c.x("file.close", {})      # a book refuses to update chapters that are open
        c.run.opened -= 1
        paths.append(p)
    return paths


def make_book(c, folder, specs, facing=True):
    paths = make_chapters(c, folder, specs, facing)
    book = os.path.join(folder, "book.dcbook")
    c.x("book.new", {"path": book})
    for p in paths:
        c.x("book.add", {"path": p})
    return book, paths


# -- writers --------------------------------------------------------------------

def write_png_gray(path, w, h, value, icc=None):
    """8-bit greyscale PNG; value(x, y) -> 0..255."""
    rows = bytearray()
    for y in range(h):
        rows.append(0)
        rows.extend(value(x, y) for x in range(w))
    _png(path, w, h, 0, bytes(rows), icc)


def write_png_rgb_icc(path, w, h, pixel, icc):
    rows = bytearray()
    for y in range(h):
        rows.append(0)
        for x in range(w):
            rows.extend(pixel(x, y)[:3])
    _png(path, w, h, 2, bytes(rows), icc)


def _png(path, w, h, ctype, raw, icc=None):
    def chunk(tag, data):
        return struct.pack(">I", len(data)) + tag + data + struct.pack(">I", zlib.crc32(tag + data) & 0xFFFFFFFF)
    out = b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", w, h, 8, ctype, 0, 0, 0))
    if icc:
        out += chunk(b"iCCP", b"profile\0\0" + zlib.compress(icc))
    out += chunk(b"IDAT", zlib.compress(raw, 6)) + chunk(b"IEND", b"")
    with open(path, "wb") as f:
        f.write(out)


def stream_after(raw, pos):
    """The bytes of the first stream after byte offset pos (None if none)."""
    m = re.compile(rb"stream\r?\n").search(raw, pos)
    if not m:
        return None
    end = raw.find(b"endstream", m.end())
    return raw[m.end():end]


def image_streams(path):
    """(dict text, raw stream bytes) of every image XObject written as a plain object."""
    with open(path, "rb") as f:
        raw = f.read()
    out = []
    for m in re.finditer(rb"/Subtype\s*/Image", raw):
        d = _enclosing_dict(raw.decode("latin-1"), m.start())
        out.append((d, stream_after(raw, m.start())))
    return out


def icc_profiles(path):
    """Decompressed ICC profile streams in a PDF: [(n components, bytes)]."""
    with open(path, "rb") as f:
        raw = f.read()
    t = raw.decode("latin-1")
    out = []
    for m in re.finditer(r"/N\s+(\d)", t):
        d = _enclosing_dict(t, m.start())
        if not d or "/Length" not in d:
            continue
        s = stream_after(raw, m.start())
        try:
            s = zlib.decompress(s) if "FlateDecode" in d else s
        except zlib.error:
            continue
        if s and s[36:40] == b"acsp":
            out.append((int(m.group(1)), s))
    return out


def pdf_objects(raw):
    """{number: body bytes} of plain `N 0 obj ... endobj` objects, and the trailer dict text."""
    objs = {int(m.group(1)): m.group(2)
            for m in re.finditer(rb"(\d+) 0 obj\s*(.*?)\s*endobj", raw, re.S)}
    tm = list(re.finditer(rb"trailer\s*(<<.*?>>)\s*startxref", raw, re.S))
    trailer = tm[-1].group(1) if tm else None
    return objs, trailer


def pdf_write(path, objs, trailer):
    """Write objects with a fresh xref; a stream's direct /Length is set to its data length."""
    out = bytearray(b"%PDF-1.6\n%\xe2\xe3\xcf\xd3\n")
    offs = {}
    for n in sorted(objs):
        body = objs[n]
        m = re.search(rb"stream\r?\n", body)
        if m:
            data = body[m.end():]
            data = data[:data.rfind(b"endstream")].rstrip(b"\r\n")
            head = re.sub(rb"/Length\s+\d+(?!\s+\d+\s+R)", b"/Length %d" % len(data), body[:m.start()], count=1)
            body = head + b"stream\n" + data + b"\nendstream"
        offs[n] = len(out)
        out += b"%d 0 obj\n" % n + body + b"\nendobj\n"
    size = max(objs) + 1
    x = len(out)
    out += b"xref\n0 %d\n0000000000 65535 f \n" % size
    for n in range(1, size):
        out += (b"%010d 00000 n \n" % offs[n]) if n in offs else b"0000000000 65535 f \n"
    tr = re.sub(rb"/Size\s+\d+", b"/Size %d" % size, trailer)
    tr = re.sub(rb"/Prev\s+\d+", b"", tr)
    out += b"trailer\n" + tr + b"\nstartxref\n%d\n%%%%EOF\n" % x
    with open(path, "wb") as f:
        f.write(bytes(out))


def cli_path():
    """The designcraft-cli the run was given (run.py --cli), for its validate-pdf subcommand."""
    import sys
    a = sys.argv
    if "--cli" in a and a.index("--cli") + 1 < len(a):
        return os.path.expanduser(a[a.index("--cli") + 1])
    return None


def validate_pdf(c, path, standard="x4"):
    import json
    import subprocess
    cli = cli_path()
    if not cli:
        c.blocked("validate-pdf needs designcraft-cli: run with --cli")
    r = subprocess.run([cli, "validate-pdf", "--standard", standard, path], capture_output=True, text=True, timeout=300)
    try:
        return json.loads(r.stdout)
    except ValueError:
        c.blocked(f"validate-pdf gave no JSON: {r.stdout[:200]} {r.stderr[:200]}")


def pdf_write_objstm(path, objs, trailer, packed):
    """Write objs with the numbers in `packed` inside one object stream, and a cross-reference
    stream (PDF 1.5) so readers find them."""
    loose = {n: b for n, b in objs.items() if n not in packed}
    heads, data = [], b""
    for n in packed:
        heads.append(b"%d %d" % (n, len(data)))
        data += objs[n] + b"\n"
    head = b" ".join(heads) + b"\n"
    stm = max(objs) + 1
    body = head + data
    comp = zlib.compress(body)
    loose[stm] = (b"<</Type/ObjStm/N %d/First %d/Filter/FlateDecode/Length %d>>stream\n" % (len(packed), len(head), len(comp))
                  + comp + b"\nendstream")
    out = bytearray(b"%PDF-1.6\n%\xe2\xe3\xcf\xd3\n")
    offs = {}
    for n in sorted(loose):
        offs[n] = len(out)
        out += b"%d 0 obj\n" % n + loose[n] + b"\nendobj\n"
    xref = stm + 1
    offs[xref] = len(out)
    rows = b""
    for n in range(xref + 1):
        if n in offs:
            rows += struct.pack(">BIH", 1, offs[n], 0)
        elif n in packed:
            rows += struct.pack(">BIH", 2, stm, packed.index(n) if isinstance(packed, list) else list(packed).index(n))
        else:
            rows += struct.pack(">BIH", 0, 0, 65535)
    tr = re.sub(rb"/Size\s+\d+", b"", trailer)[2:-2]
    tr = re.sub(rb"/Prev\s+\d+", b"", tr)
    zrows = zlib.compress(rows)
    out += (b"%d 0 obj\n<</Type/XRef/Size %d/W[1 4 2]/Filter/FlateDecode/Length %d" % (xref, xref + 1, len(zrows))
            + tr + b">>stream\n" + zrows + b"\nendstream\nendobj\n")
    out += b"startxref\n%d\n%%%%EOF\n" % offs[xref]
    with open(path, "wb") as f:
        f.write(bytes(out))
