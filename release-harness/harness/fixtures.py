"""Fixture files, made on demand by name.

A check asks for `c.fx("name")`; the first ask builds the file in the run's fx folder.
Register a maker with `@fixture("name")`; it gets (path, run) and writes the file.
Makers that need the engine use run.session (a document of their own, closed after).
"""

import os
import struct
import zlib

MAKERS = {}


def fixture(name):
    def deco(fn):
        if name in MAKERS:
            raise ValueError(f"duplicate fixture {name}")
        MAKERS[name] = fn
        return fn
    return deco


def ensure(run, name):
    path = os.path.join(run.fx_dir, name)
    if os.path.exists(path):
        return path
    maker = MAKERS.get(name)
    if maker is None:
        return None
    os.makedirs(run.fx_dir, exist_ok=True)
    maker(path, run)
    return path if os.path.exists(path) else None


# -- plain file writers -------------------------------------------------------

def write_png(path, w, h, pixel, alpha=False):
    """pixel(x, y) -> (r, g, b) or (r, g, b, a) bytes values 0..255."""
    ch = 4 if alpha else 3
    rows = bytearray()
    for y in range(h):
        rows.append(0)
        for x in range(w):
            rows.extend(pixel(x, y)[:ch])

    def chunk(tag, data):
        return struct.pack(">I", len(data)) + tag + data + struct.pack(">I", zlib.crc32(tag + data) & 0xFFFFFFFF)

    ihdr = struct.pack(">IIBBBBB", w, h, 8, 6 if alpha else 2, 0, 0, 0)
    with open(path, "wb") as f:
        f.write(b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", ihdr) +
                chunk(b"IDAT", zlib.compress(bytes(rows), 6)) + chunk(b"IEND", b""))


def png_size(path):
    with open(path, "rb") as f:
        head = f.read(24)
    if head[:8] != b"\x89PNG\r\n\x1a\n":
        return None
    return struct.unpack(">II", head[16:24])


def png_pixels(path):
    """Decode an 8-bit RGB/RGBA non-interlaced PNG -> (w, h, ch, rows)."""
    with open(path, "rb") as f:
        data = f.read()
    pos, idat, w = 8, b"", 0
    while pos < len(data):
        n = struct.unpack(">I", data[pos:pos + 4])[0]
        tag = data[pos + 4:pos + 8]
        body = data[pos + 8:pos + 8 + n]
        if tag == b"IHDR":
            w, h, depth, ctype = struct.unpack(">IIBB", body[:10])
            if depth != 8 or ctype not in (2, 6) or body[12] != 0:
                raise ValueError(f"unsupported PNG: depth {depth} type {ctype}")
            ch = 3 if ctype == 2 else 4
        elif tag == b"IDAT":
            idat += body
        pos += 12 + n
    raw = zlib.decompress(idat)
    stride = w * ch
    rows, prev, i = [], bytearray(stride), 0
    for _ in range(h):
        ft = raw[i]
        line = bytearray(raw[i + 1:i + 1 + stride])
        i += 1 + stride
        for x in range(stride):
            a = line[x - ch] if x >= ch else 0
            b = prev[x]
            c = prev[x - ch] if x >= ch else 0
            if ft == 1:
                line[x] = (line[x] + a) & 255
            elif ft == 2:
                line[x] = (line[x] + b) & 255
            elif ft == 3:
                line[x] = (line[x] + (a + b) // 2) & 255
            elif ft == 4:
                p = a + b - c
                pa, pb, pc = abs(p - a), abs(p - b), abs(p - c)
                line[x] = (line[x] + (a if pa <= pb and pa <= pc else b if pb <= pc else c)) & 255
        rows.append(bytes(line))
        prev = line
    return w, h, ch, rows


def pixel(path, x, y):
    w, h, ch, rows = png_pixels(path)
    return tuple(rows[int(y)][int(x) * ch:int(x) * ch + ch])


def ink_bbox(path, threshold=128, region=None):
    """Bounding box (x0, y0, x1, y1) in pixels of pixels darker than threshold, or None.
    region: (x0, y0, x1, y1) in pixels to search, default the whole image."""
    w, h, ch, rows = png_pixels(path)
    rx0, ry0, rx1, ry1 = region or (0, 0, w, h)
    rx0, ry0, rx1, ry1 = max(0, int(rx0)), max(0, int(ry0)), min(w, int(rx1)), min(h, int(ry1))
    x0, y0, x1, y1 = w, h, -1, -1
    for y in range(ry0, ry1):
        row = rows[y]
        for x in range(rx0, rx1):
            p = row[x * ch:x * ch + 3]
            if ch == 4 and row[x * ch + 3] < 128:
                continue
            if sum(p) < threshold * 3:
                x0, y0, x1, y1 = min(x0, x), min(y0, y), max(x1, x), max(y1, y)
    return None if x1 < 0 else (x0, y0, x1, y1)


# -- shared fixtures ----------------------------------------------------------

@fixture("small.png")
def _small(path, run):
    write_png(path, 200, 150, lambda x, y: (x % 256, y % 256, 128))


@fixture("big.png")
def _big(path, run):
    write_png(path, 1600, 1200, lambda x, y: ((x * 7) % 256, (y * 5) % 256, ((x + y) * 3) % 256))


@fixture("alpha.png")
def _alpha(path, run):
    # A filled disc on a transparent background (text wrap, contour checks).
    def px(x, y):
        inside = (x - 100) ** 2 + (y - 100) ** 2 < 80 ** 2
        return (200, 30, 30, 255) if inside else (0, 0, 0, 0)
    write_png(path, 200, 200, px, alpha=True)


@fixture("merge-utf8.csv")
def _csv(path, run):
    with open(path, "w", encoding="utf-8") as f:
        f.write("name;city\nJosé;Zürich\nZoë;Köln\nÅse;Malmö\n")


@fixture("doc.md")
def _md(path, run):
    with open(path, "w", encoding="utf-8") as f:
        f.write("# Heading\n\nSome **bold** text.\n\n- one\n- two\n\n| a | b |\n|---|---|\n| 1 | 2 |\n")


@fixture("sample.designcraft")
def _sample(path, run):
    """The sample document, saved by the engine under test."""
    s = run.session
    s.call("engine.execute", {"command": "file.newSample", "params": {}})
    s.call("engine.execute", {"command": "file.saveAs", "params": {"path": path}})
    _close(run)


def _close(run):
    if "file.close" in run.commands:
        try:
            run.session.call("engine.execute", {"command": "file.close", "params": {}})
        except Exception:
            pass
