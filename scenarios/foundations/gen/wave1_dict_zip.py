"""Appends the zip-archive steps to scenarios/foundations/FND-DICT-S15.toml (idempotent).
Provenance: the archives are built here with the stdlib `zipfile` from our own made-up data (a two-line .aff and .dic
for the invented language fr_CH, a README text, a folder entry); no third-party dictionary content.
Run: python3 gen/wave1_dict_zip.py (from the harness folder)."""
import base64, io, pathlib, zipfile

TOML = pathlib.Path(__file__).resolve().parent.parent / "scenarios" / "foundations" / "FND-DICT-S15.toml"
MARK = "# --- zip archives (gen/wave1_dict_zip.py) ---"


def make_zip(entries):
    buf = io.BytesIO()
    with zipfile.ZipFile(buf, "w", zipfile.ZIP_STORED) as z:
        for name, data in entries:
            info = zipfile.ZipInfo(name, date_time=(2026, 1, 1, 0, 0, 0))
            z.writestr(info, data)
    return base64.b64encode(buf.getvalue()).decode()


AFF, DIC = b"SET UTF-8\n", b"1\nmotzq\n"
archives = {
    "pack": [("README.txt", b"made-up test dictionary\n"), ("docs/", b""), ("fr_CH.aff", AFF), ("fr_CH.dic", DIC)],
    "escape": [("fr_BE.aff", AFF), ("fr_BE.dic", DIC), ("../x.dic", DIC)],
    "many": [(f"f{i:02}.txt", b"x\n") for i in range(65)],
}

out = [MARK, ""]
for name, entries in archives.items():
    out += ["[[step]]", 'fs = "write"', f'params = {{ path = "$out/dicts/{name}.zip", base64 = "{make_zip(entries)}" }}', ""]
out += [
    '[[step]]', 'cmd = "dictionary.install"', 'params = { paths = ["$out/dicts/pack.zip"] }', 'save = "z1"',
    'note = "verify: a .zip is accepted by paths; the README and the folder entry are skipped"', "",
    '[[step]]', 'expect = { saved = "z1", path = "/installed", length = 2 }', "",
    '[[step]]', 'expect = { query = "dictionary.installed", path = "/languages", contains = { language = "fr-CH" } }',
    'note = "verify: the language key spelling"', "",
    '[[step]]', 'cmd = "dictionary.install"', 'params = { paths = ["$out/dicts/escape.zip"] }', 'expect_error = ""',
    'note = "an entry named ../x.dic is refused (read the message in the report)"', "",
    '[[step]]', 'cmd = "dictionary.install"', 'params = { paths = ["$out/dicts/many.zip"] }', 'expect_error = ""',
    'note = "an archive over 64 entries is refused (read the message in the report)"', "",
]
s = TOML.read_text()
if MARK in s:
    s = s[: s.index(MARK)].rstrip("\n") + "\n\n"
else:
    s = s.rstrip("\n") + "\n\n"
TOML.write_text(s + "\n".join(out))
