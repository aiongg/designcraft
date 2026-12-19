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
