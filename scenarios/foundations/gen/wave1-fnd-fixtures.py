#!/usr/bin/env python3
"""Generates the base64 fixtures of the FND-PRESET and FND-CMS scenarios and substitutes `@@NAME@@`
placeholders in the .toml files of scenarios/foundations. All data is our own work (AGENTS.md rule 24).
Run: uv run --no-project --with pillow python wave1-fnd-fixtures.py  (it rewrites placeholders in place;
the templates are kept as *.toml.in beside the files)."""
import base64, io, json, struct, sys, zlib, pathlib

b64 = lambda b: base64.b64encode(b).decode()
V = {}

# ---- FND-PRESET: preset files (the crate's envelope: format, version, then the settings fields) ----
def env(fmt, version=1, **settings):
    return json.dumps({"format": fmt, "version": version, **settings}).encode()

V["DOC_V1"] = b64(env("document", width=400, height=600, columns=2))        # equals the saved "Newsletter" of S05
V["DOC_V2"] = b64(env("document", width=400, height=600, columns=3))        # differing settings
V["TRUNC"] = b64(b'{"format":"document","version":1,"wid')
V["BADUTF8"] = b64(b'\xff\xfe{"format":"document"}\xc3\x28')
V["VER2"] = b64(env("document", version=2, width=400))
V["OTHERKIND"] = b64(env("exportJob", version=1, combine=True))
V["DEEP"] = b64(b'{"format":"document","version":1,"margins":' + b"[" * 10000 + b"]" * 10000 + b"}")
# A valid settings envelope just over 1 MiB (1 MiB = 1048576 bytes), for the size limit; plain text (quotes escaped for the TOML string), not base64.
V["BIG_PRESET"] = '{\\"format\\":\\"document\\",\\"version\\":1,\\"note\\":\\"' + "a" * 1048600 + '\\"}'  # TOML-escaped quotes
V["WRONGTYPE"] = b64(env("document", width="wide"))

# ---- FND-CMS: images and profiles ----
def icc_matrix(desc, primaries, gamma):
    """A minimal matrix/TRC RGB display profile (ICC v2.4): desc, wtpt, r/g/bXYZ, r/g/bTRC (gamma curve), cprt."""
    def s15(v): return struct.pack(">i", round(v * 65536))
    def xyz(v): return b"XYZ \0\0\0\0" + b"".join(s15(c) for c in v)
    d = desc.encode() + b"\0"
    tags = {
        b"desc": b"desc\0\0\0\0" + struct.pack(">I", len(d)) + d + b"\0" * 8 + b"\0" * 2 + b"\0" + b"\0" * 67,
        b"wtpt": xyz((0.9642, 1.0, 0.8249)),
        b"rXYZ": xyz(primaries[0]), b"gXYZ": xyz(primaries[1]), b"bXYZ": xyz(primaries[2]),
        b"cprt": b"text\0\0\0\0" + b"Own work, no copyright\0",
    }
    curve = b"curv\0\0\0\0" + struct.pack(">I", 1) + struct.pack(">H", round(gamma * 256)) + b"\0\0"
    tags[b"rTRC"] = tags[b"gTRC"] = tags[b"bTRC"] = curve
    order = [b"desc", b"cprt", b"wtpt", b"rXYZ", b"gXYZ", b"bXYZ", b"rTRC", b"gTRC", b"bTRC"]
    table, body, off = b"", b"", 128 + 4 + 12 * len(order)
    seen = {}
    for t in order:
        data = tags[t]
        key = data
        if key in seen:
            o = seen[key]
        else:
            o = off + len(body); seen[key] = o
            body += data + b"\0" * (-len(data) % 4)
        table += t + struct.pack(">II", o, len(data))
    size = 128 + 4 + len(table) + len(body)
    hdr = struct.pack(">I4sI4s4s4s", size, b"none", 0x02400000, b"mntr", b"RGB ", b"XYZ ")
    hdr += struct.pack(">12s", b"\0" * 12) + b"acsp" + b"\0" * 4 + b"\0" * 4 + b"\0" * 4 + b"\0" * 4 + b"\0" * 8
    hdr += struct.pack(">I", 0) + s15(0.9642) + s15(1.0) + s15(0.8249) + b"\0" * 4 + b"\0" * 44
    hdr = hdr[:128].ljust(128, b"\0")
    return hdr + struct.pack(">I", len(order)) + table + body

# Wide-gamut-ish primaries (D50 adapted, in the range of Adobe RGB 1998).
WIDE = icc_matrix("Fixture Wide RGB", [(0.6097, 0.3111, 0.0195), (0.2053, 0.6257, 0.0609), (0.1492, 0.0632, 0.7446)], 2.2)
V["ICC_WIDE"] = b64(WIDE)

def icc_cmyk(desc):
    """A minimal CMYK output profile (ICC v2.4, class prtr, PCS Lab): desc, cprt, wtpt, A2B0 as lut8 (4 inputs,
    2 grid points per axis, 3 outputs, identity curves). The 16 CLUT corners are an invented, roughly subtractive
    mixing of C, M, Y, K to Lab (legacy 8-bit encoding), our own data."""
    def s15(v): return struct.pack(">i", round(v * 65536))
    d = desc.encode() + b"\0"
    clut = b""
    for c in (0, 1):
        for m in (0, 1):
            for y in (0, 1):
                for k in (0, 1):
                    L = 100 * (1 - 0.9 * k) * (1 - 0.18 * (c + m + y))
                    a = 60 * (m - c) * (1 - 0.8 * k)
                    b = 60 * (y - 0.5 * c) * (1 - 0.8 * k)
                    clut += bytes([max(0, min(255, round(L * 255 / 100))), max(0, min(255, round(a + 128))), max(0, min(255, round(b + 128)))])
    ident = bytes(range(256))
    ident_m = b"".join(s15(v) for v in (1, 0, 0, 0, 1, 0, 0, 0, 1))
    lut = b"mft1\0\0\0\0" + bytes([4, 3, 2, 0]) + ident_m + ident * 4 + clut + ident * 3
    tags = {
        b"desc": b"desc\0\0\0\0" + struct.pack(">I", len(d)) + d + b"\0" * 8 + b"\0" * 2 + b"\0" + b"\0" * 67,
        b"cprt": b"text\0\0\0\0" + b"Own work, no copyright\0",
        b"wtpt": b"XYZ \0\0\0\0" + s15(0.9642) + s15(1.0) + s15(0.8249),
        b"A2B0": lut,
    }
    order = [b"desc", b"cprt", b"wtpt", b"A2B0"]
    table, body, off = b"", b"", 128 + 4 + 12 * len(order)
    for t in order:
        data = tags[t]
        table += t + struct.pack(">II", off + len(body), len(data))
        body += data + b"\0" * (-len(data) % 4)
    size = 128 + 4 + len(table) + len(body)
    hdr = struct.pack(">I4sI4s4s4s", size, b"none", 0x02400000, b"prtr", b"CMYK", b"Lab ")
    hdr += b"\0" * 12 + b"acsp" + b"\0" * 4 + b"\0" * 4 + b"\0" * 4 + b"\0" * 4 + b"\0" * 8
    hdr += struct.pack(">I", 0) + s15(0.9642) + s15(1.0) + s15(0.8249) + b"\0" * 4 + b"\0" * 44
    return hdr[:128].ljust(128, b"\0") + struct.pack(">I", len(order)) + table + body

V["ICC_CMYK"] = b64(icc_cmyk("Fixture Press CMYK"))

def png_chunks(png):
    out, p = [], 8
    while p < len(png):
        n = struct.unpack(">I", png[p:p+4])[0]; out.append((png[p+4:p+8], png[p+8:p+8+n])); p += 12 + n
    return out

def png_with_icc(png, icc, name=b"Fixture Wide RGB"):
    chunks = png_chunks(png)
    def chunk(t, d): return struct.pack(">I", len(d)) + t + d + struct.pack(">I", zlib.crc32(t + d))
    ic = chunk(b"iCCP", name + b"\0\0" + zlib.compress(icc))
    out = png[:8]
    for t, d in chunks:
        out += chunk(t, d)
        if t == b"IHDR": out += ic
    return out

try:
    from PIL import Image
    def enc(img, fmt="PNG", **kw):
        b = io.BytesIO(); img.save(b, fmt, **kw); return b.getvalue()
    rgb = Image.new("RGB", (8, 8), (200, 60, 30))
    V["PNG_RGB_EMBEDDED"] = b64(png_with_icc(enc(rgb), WIDE))
    V["PNG_RGB_UNTAGGED"] = b64(enc(Image.new("RGB", (8, 8), (30, 120, 200))))
    V["PNG_GREY"] = b64(enc(Image.new("L", (8, 8), 90)))
    pal = Image.new("P", (8, 8), 1); pal.putpalette([0, 0, 0, 255, 0, 0, 0, 255, 0] + [0] * (256 * 3 - 9))
    V["PNG_INDEXED"] = b64(enc(pal))
    V["PNG_BITMAP"] = b64(enc(Image.new("1", (8, 8), 1)))
    V["JPG_CMYK"] = b64(enc(Image.new("CMYK", (8, 8), (150, 40, 0, 0)), "JPEG"))
    V["JPG_CMYK_ICC"] = b64(enc(Image.new("CMYK", (8, 8), (150, 40, 0, 0)), "JPEG", icc_profile=icc_cmyk("Fixture Press CMYK")))
except ImportError:
    print("pillow missing: image fixtures skipped", file=sys.stderr)

# A one-page PDF and an SVG (placed vector files that Image Color Settings refuses).
def tiny_pdf():
    objs = [b"<</Type/Catalog/Pages 2 0 R>>", b"<</Type/Pages/Kids[3 0 R]/Count 1>>",
            b"<</Type/Page/Parent 2 0 R/MediaBox[0 0 100 100]/Contents 4 0 R/Resources<<>>>>",
            b"<</Length 22>>\nstream\n0 0 1 rg 0 0 50 50 re f\nendstream"]
    out, offs = b"%PDF-1.4\n", []
    for i, o in enumerate(objs, 1):
        offs.append(len(out)); out += b"%d 0 obj\n" % i + o + b"\nendobj\n"
    x = len(out)
    out += b"xref\n0 %d\n0000000000 65535 f \n" % (len(objs) + 1) + b"".join(b"%010d 00000 n \n" % o for o in offs)
    return out + b"trailer<</Size %d/Root 1 0 R>>\nstartxref\n%d\n%%%%EOF\n" % (len(objs) + 1, x)
V["PDF_TINY"] = b64(tiny_pdf())
V["SVG_TINY"] = b64(b'<svg xmlns="http://www.w3.org/2000/svg" width="40" height="40"><rect width="40" height="40" fill="#c33"/></svg>')

if __name__ == "__main__":
    here = pathlib.Path(__file__).parent; root = here / "scenarios" / "foundations"; tpls = here / "fnd-templates"
    for tpl in tpls.glob("*.toml.in"):
        text = tpl.read_text()
        for k, v in V.items():
            text = text.replace(f"@@{k}@@", v)
        left = [w for w in text.split("@@")[1::2]]
        if left: print(f"{tpl.name}: unresolved placeholders {left}", file=sys.stderr)
        (root / tpl.with_suffix("").name).write_text(text)
        print("wrote", tpl.with_suffix("").name)
