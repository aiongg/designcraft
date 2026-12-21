"""Generates scenarios/foundations/FND-LINK-S*.toml and _setups.LINK.toml (PR #4662, head 5a77399ac).
Run: python3 gen/wave1_link.py  (from .thoughts/parity/harness). All fixtures are made by the app itself
(exports of small documents): our own work (AGENTS.md rule 24)."""
import pathlib
from tomlgen import scenario_text, setup_text

OUT = pathlib.Path(__file__).resolve().parent.parent / "scenarios" / "foundations"
ART, ALT = "$out/art", "$out/alt"
FS = "needs a runner action that removes, moves or copies files, makes a FIFO or a symlink (proposed: fs.remove {path}, fs.move {from, to}, fs.copy {from, to}, fs.mkfifo {path}, fs.symlink {path, to}; the runner's `fixture` only writes its four named files, and no control method deletes a file)"

# ---------------------------------------------------------------- setups
def maker(path, w, h, rgb, fmt="png", ppi=72, text=False):
    steps = [
        {"cmd": "file.new", "params": {"width": w, "height": h, "margins": 0, "pages": 1, "facingPages": False}},
        {"cmd": "frame.create", "params": {"rect": [0, 0, w, h]}, "save": "m"},
        {"cmd": "object.color", "params": {"color": rgb, "ids": ["$m/id"]}},
    ]
    if text:
        steps += [
            {"cmd": "frame.create", "params": {"rect": [10, 10, w - 10, h - 10], "content": "text", "text": "x"}, "save": "t"},
            {"cmd": "type.fillWithPlaceholder", "params": {"frame": "$t/id"}},
        ]
    if fmt == "png":
        steps.append({"cmd": "file.exportPng", "params": {"path": path, "ppi": ppi}, "save": "mk"})
    else:
        steps.append({"cmd": "file.exportJpeg", "params": {"path": path, "ppi": ppi, "quality": 100}, "save": "mk"})
    return steps


FILES = [  # name, w, h, rgb, fmt, ppi, text
    ("a.png", 8, 8, [90, 90, 90], "png", 72, False),
    ("b.png", 200, 100, [200, 40, 40], "png", 72, False),
    ("c.png", 200, 100, [40, 160, 60], "png", 72, False),
    ("wide.png", 400, 100, [40, 60, 200], "png", 72, False),
    ("tall.png", 100, 200, [220, 180, 20], "png", 72, False),
    ("x.png", 100, 50, [120, 40, 160], "png", 72, False),
    ("y.png", 100, 50, [20, 150, 150], "png", 72, False),
    ("x.jpg", 100, 50, [120, 40, 160], "jpg", 72, False),
    ("y.jpg", 100, 50, [20, 150, 150], "jpg", 72, False),
    ("z.jpg", 100, 50, [160, 90, 30], "jpg", 72, False),
    ("big.jpg", 400, 400, [230, 230, 200], "jpg", 150, True),
    ("big2.jpg", 400, 400, [200, 230, 230], "jpg", 150, True),
]
art_steps = [{"cmd": "color.settings", "params": {"enabled": True}}]
for d in (ART, ALT):
    for name, w, h, rgb, fmt, ppi, text in FILES:
        art_steps += maker(f"{d}/{name}", w, h, rgb, fmt, ppi, text)
        if name.startswith("big"):
            art_steps.append({"expect": {"saved": "mk", "path": "/files/0/bytes", "greater": 49152}, "note": "over the 48 KiB auto-embed limit, so the graphic is linked; verify: exportJpeg writes the folder's parents and the placeholder text page is large enough"})

setups = [
    ("lk-art", art_steps),
    ("lk-doc", [{"use": "lk-art"}, {"cmd": "file.new"}]),
]
comment = f"""Setups of the FND-LINK scenarios (PR #4662, head 5a77399ac).
Files in $out/art (and identical copies in $out/alt): a.png (8x8 pt page at 72 ppi, tiny), b.png and c.png (200x100 px,
different colours), wide.png (400x100), tall.png (100x200), x.png, y.png, x.jpg, y.jpg, z.jpg (100x50), big.jpg and big2.jpg
(400x400 pt page of placeholder text at 150 ppi, JPEG quality 100, checked to be over 48 KiB so they link instead of auto-embedding).
Every file is the app's own export of a small document. Files under 48 KiB placed from disk are auto-embedded (still following the file).
The runner can't delete or move a file, so every scenario that needs a missing link is not_scriptable ({FS[:60]}...)."""
(OUT / "_setups.LINK.toml").write_text("# " + comment.replace("\n", "\n# ") + "\n\n" + "\n".join(setup_text(n, s) for n, s in setups))

# ---------------------------------------------------------------- helpers
def place(save, name, x=72, y=72, w=100, d=ART):
    return {"cmd": "file.place", "params": {"path": f"{d}/{name}", "x": x, "y": y, "width": w}, "save": save}


def row(**kw):
    return {"expect": {"query": "links.list", "contains": kw}}


def fold_notes(steps):
    """A step needs one action: a note-only step joins the note of the next step (or goes to the comment)."""
    out, pending = [], []
    for st in steps:
        if set(st) == {"note"}:
            pending.append(st["note"])
            continue
        if pending:
            st = dict(st)
            st["note"] = "; ".join(pending + ([st["note"]] if "note" in st else []))
            pending = []
        out.append(st)
    return out, pending


def write(sid, title, observed, steps, features=None, comment="", setup="lk-doc", **extra):
    steps, tail = fold_notes(steps)
    if tail:
        comment = (comment + "\n" if comment else "") + "\n".join(tail)
    (OUT / f"{sid}.toml").write_text(scenario_text(sid, title, observed, steps, setup=setup, features=features, comment=comment, **extra))


def note(t, **kw):
    return {"note": t, **kw}


# ---------------------------------------------------------------- S01
write("FND-LINK-S01", "Relink one placement of a shared graphic; the other placement and its asset stay; asset relink still moves both; bad selectors change nothing", ["document"], [
    place("p1", "b.png", 72, 72, 100),
    place("p2", "b.png", 200, 72, 100),
    {"expect": {"saved": "p2", "path": "/asset", "equals": "$p1/asset"}, "note": "verify: placing one path twice shares the asset (else copy and paste the frame)"},
    {"cmd": "links.relink", "params": {"item": "$p2/id", "path": f"{ART}/c.png"}},
    {"expect": {"query": "links.list", "length": 2}},
    row(name="b.png"), row(name="c.png"),
    {"cmd": "edit.undo"},
    {"expect": {"query": "links.list", "length": 1}, "note": "one Undo restores the shared asset, no leftover asset"},
    {"cmd": "links.relink", "params": {"asset": "$p1/asset", "item": "$p2/id", "path": f"{ART}/c.png"}, "expect_error": "mutually exclusive"},
    {"cmd": "links.relink", "params": {"path": f"{ART}/c.png"}, "expect_error": "exactly one of asset, item or story"},
    {"expect": {"query": "links.list", "length": 1}},
    row(name="b.png"),
    {"cmd": "links.relink", "params": {"asset": "$p1/asset", "path": f"{ART}/c.png"}},
    {"expect": {"query": "links.list", "length": 1}},
    row(name="c.png"),
    {"expect": {"query": "links.list", "path": "/0/uses", "length": 2}, "note": "both placements follow the asset"},
], features=["GFX-068"], comment="verify: links.list rows carry `name` (the file name) and `uses`; the Links panel row count is read from links.list.")

# ---------------------------------------------------------------- S02
box_probe = lambda r: {"page": 0, "probe": r}
top, mid = [72, 72, 200, 20], [72, 110, 200, 30]
write("FND-LINK-S02", "Relink keeps the old graphic's box with Relink Preserves Image Dimensions on and the scale with it off; auto-fit frames fit either way", ["document", "render"], [
    {"cmd": "prefs.set", "params": {"relinkPreservesDimensions": True}},
    place("f1", "b.png", 72, 72, 200),
    place("f2", "b.png", 320, 72, 200),
    place("f3", "b.png", 72, 250, 200),
    {"snapshot": {"name": "white_top", "query": "ui.render", "params": box_probe([72, 400, 200, 20])}, "note": "blank page area, for the 'empty' reference"},
    {"snapshot": {"name": "b_top", "query": "ui.render", "params": box_probe(top)}, "note": "b.png fills its 200x100 box"},
    {"cmd": "links.relink", "params": {"item": "$f1/id", "path": f"{ART}/wide.png"}},
    {"note": "wide.png (4:1) fitted into a 200x100 box: 200x50, centred: the top 25 pt of the box are empty, the middle is the new colour",
     "expect": {"query": "ui.render", "params": box_probe(top), "path": "/mean", "same": "white_top"}},
    {"expect": {"query": "ui.render", "params": box_probe(mid), "path": "/mean", "changed": "white_top"}},
    {"cmd": "links.relink", "params": {"item": "$f2/id", "path": f"{ART}/c.png"}},
    {"note": "a same-ratio file fills the old box exactly", "expect": {"query": "ui.render", "params": box_probe([320, 72, 200, 20]), "path": "/mean", "changed": "white_top"}},
    {"cmd": "edit.undo"},
    {"expect": {"query": "ui.render", "params": box_probe(top), "path": "/mean", "same": "white_top"}, "note": "the undone relink is the f2 one; f1 stays relinked (one Undo = one relink)"},
    {"cmd": "edit.undo"},
    {"expect": {"query": "ui.render", "params": box_probe(top), "path": "/mean", "same": "b_top"}, "note": "second Undo restores f1's size and transform together with its asset"},
    {"note": "preference off: the scale stays (b.png is 1 pt per px), the graphic is 400 pt wide and the frame crops it"},
    {"cmd": "prefs.set", "params": {"relinkPreservesDimensions": False}},
    {"cmd": "links.relink", "params": {"item": "$f3/id", "path": f"{ART}/wide.png"}},
    {"expect": {"query": "ui.render", "params": box_probe([72, 250, 200, 20]), "path": "/mean", "changed": "white_top"}, "note": "the box is filled to its edge"},
    {"expect": {"query": "ui.render", "params": box_probe([280, 250, 100, 100]), "path": "/mean", "same": "white_top"}, "note": "cropped by the frame: nothing right of it"},
    {"note": "auto-fit frame: fitted whatever the preference", "cmd": "object.fittingOptions", "params": {"ids": ["$f2/id"], "autoFit": True, "fitting": "fitProportionally"}},
    {"cmd": "links.relink", "params": {"item": "$f2/id", "path": f"{ART}/wide.png"}},
    {"expect": {"query": "ui.render", "params": box_probe([320, 72, 200, 20]), "path": "/mean", "same": "white_top"}},
    {"expect": {"query": "ui.render", "params": box_probe([320, 110, 200, 30]), "path": "/mean", "changed": "white_top"}},
    {"cmd": "prefs.set", "params": {"relinkPreservesDimensions": True}},
    {"person": "f1 (fitted inside its box, centred, not stretched), f3 (cropped by its frame) and f2 (auto-fit)"},
], features=["GFX-119"], comment="needs: #4691 (ui.render probe). verify: file.place {x, y, width} makes a 200x100 frame for the 200x100 px file; probe results hold `mean`; tall.png (100x200, fits 50x100) is the same rule and is left to the hand test.")

# ---------------------------------------------------------------- S03
write("FND-LINK-S03", "Relink one missing graphic and the others found with it relink in the same undo step; a same-named file with other bytes stays missing", ["document", "ui", "a11y"], [
    note("draft, needs " + FS),
    {"request": {"method": "fs.copy", "params": {"from": ART, "to": "$out/moved"}}},
    place("g1", "b.png", 72, 72, 100), place("g2", "c.png", 200, 72, 100), place("g3", "wide.png", 330, 72, 200),
    {"cmd": "file.saveAs", "params": {"path": "$out/s03.designcraft"}},
    {"request": {"method": "fs.remove", "params": {"path": ART}}},
    {"cmd": "file.close"}, {"cmd": "file.open", "params": {"path": "$out/s03.designcraft"}},
    {"cmd": "prefs.set", "params": {"findMissingLinks": "off"}},
    {"cmd": "links.searchChosenFolder", "params": {"on": True}},
    {"cmd": "links.relink", "params": {"asset": "$g1/asset", "path": "$out/moved/b.png", "findOthers": True}, "save": "r"},
    {"expect": {"saved": "r", "path": "/others/relinked", "equals": 2}},
    {"expect": {"saved": "r", "path": "/others/notFound", "length": 0}},
    {"expect": {"query": "links.summary", "path": "/missing", "length": 0}},
    {"cmd": "edit.undo"},
    {"expect": {"query": "links.summary", "path": "/missing", "length": 3}, "note": "one Undo makes all three missing again"},
    {"note": "same name, other bytes: replace $out/moved/c.png by a different file first; then c.png is in others.notFound and the status line adds '; 1 still missing'"},
    {"cmd": "links.relink", "params": {"asset": "$g1/asset", "path": "$out/moved/b.png"}},
    {"expect": {"query": "links.summary", "path": "/missing", "length": 2}, "note": "without findOthers only the chosen graphic changes"},
    {"expect": {"query": "announcements", "contains": "other missing links"}, "note": "verify: status line 'Relinked b.png and 2 other missing links' is announced (UI path: menu Relink with the Link Options item on)"},
], features=["GFX-068", "GFX-117"], not_scriptable=FS)

# ---------------------------------------------------------------- S04
five = [("a", "a.png"), ("b", "b.png"), ("c", "c.png"), ("w", "wide.png"), ("t", "tall.png")]
write("FND-LINK-S04", "Relink to Folder: with the check item on only missing graphics change; off, every graphic with a same-named file there changes; one undo step each", ["document", "ui"], [
    *[place(k, n, 40 + 100 * i, 72, 80) for i, (k, n) in enumerate(five)],
    note("scripted half: all five graphics are OK. The mix of two missing and three OK graphics needs " + FS[:80] + "..."),
    {"cmd": "links.searchChosenFolder", "params": {"on": True}, "save": "opt"},
    {"expect": {"saved": "opt", "path": "/on", "equals": True}},
    {"cmd": "links.relinkFolder", "params": {"dir": ALT, "missingOnly": True}, "save": "r1"},
    {"expect": {"saved": "r1", "path": "/relinked", "equals": 0}, "note": "on: only missing graphics change; none is missing"},
    {"cmd": "links.relinkFolder", "params": {"dir": ALT, "missingOnly": False}, "save": "r2"},
    {"expect": {"saved": "r2", "path": "/relinked", "equals": 5}, "note": "off: all five with a same-named file there"},
    row(path="$out/alt/b.png"),
    {"cmd": "edit.undo"},
    row(path="$out/art/b.png"),
    {"note": "one undo step for all five", "expect": {"query": "links.list", "path": "/4/path", "contains": "/art/"}},
    {"note": "the same-folder check: relinking to the folder they already point at changes nothing", "cmd": "links.relinkFolder", "params": {"dir": ART, "missingOnly": False}, "save": "r3"},
    {"expect": {"saved": "r3", "path": "/relinked", "equals": 0}},
    {"cmd": "links.searchChosenFolder", "params": {"on": False}, "save": "opt2"},
    {"expect": {"saved": "opt2", "path": "/on", "equals": False}},
], features=["GFX-117"], comment="verify: the Link Options check item is the UI command links.searchChosenFolder (its persistence after restart is not scripted); the dialog route (menu Relink to Folder, folder picker) is a system picker and is covered by the command with dir.")

# ---------------------------------------------------------------- S05
write("FND-LINK-S05", "Relink File Extension: the selected graphic or all with that extension; bad extensions refused; a missing target leaves the graphic as it was", ["document", "ui"], [
    place("gx", "x.png", 40, 72, 80), place("gy", "y.png", 150, 72, 80), place("gz", "z.jpg", 260, 72, 80),
    {"cmd": "links.relinkFolder", "params": {"extension": ".jpg", "assets": ["$gx/asset"]}, "save": "e1"},
    {"expect": {"saved": "e1", "path": "/relinked", "equals": 1}, "note": "verify: the dot is dropped by the engine; the dialog drops it too"},
    row(name="x.jpg"), row(name="y.png"),
    {"cmd": "edit.undo"}, row(name="x.png"),
    {"note": "all graphics with the same extension: x and y relink, z (already .jpg) does not change", "cmd": "links.relinkFolder", "params": {"extension": "jpg", "assets": ["$gx/asset", "$gy/asset"]}, "save": "e2"},
    {"expect": {"saved": "e2", "path": "/relinked", "equals": 2}},
    {"cmd": "edit.undo"},
    {"cmd": "links.relinkFolder", "params": {"extension": "", "assets": ["$gx/asset"]}, "expect_error": ""},
    {"cmd": "links.relinkFolder", "params": {"extension": "a/b", "assets": ["$gx/asset"]}, "expect_error": ""},
    {"cmd": "links.relinkFolder", "params": {"extension": "abcdefghijklmnopq", "assets": ["$gx/asset"]}, "expect_error": ""},
    {"cmd": "links.relinkFolder", "params": {"extension": "tif", "assets": ["$gx/asset"]}, "save": "e3"},
    {"expect": {"saved": "e3", "path": "/relinked", "equals": 0}, "note": "no x.tif: the graphic stays; the status line says so"},
    row(name="x.png"),
    {"note": "UI: the dialog focuses its field, the checkbox exists, Escape closes it"},
    {"cmd": "selection.set", "params": {"ids": ["$gx/id"]}},
    {"cmd": "links.relinkExtensionDialog", "params": {"asset": "$gx/asset"}},
    {"expect": {"query": "a11y", "find": {"name": "New extension"}, "path": "/focused", "equals": True}},
    {"expect": {"query": "a11y", "find": {"name": "All graphics with the same extension"}, "exists": True}},
    {"dialog_set": {"field": "extension", "value": ".jpg"}},
    {"dialog_confirm": True},
    row(name="x.jpg"),
    {"cmd": "links.relinkExtensionDialog", "params": {"asset": "$gx/asset"}},
    {"key": "Escape"},
    {"expect": {"query": "ui.inspect", "path": "/dialog", "exists": False}},
    {"note": "web build: row disabled, tooltip \"Needs the desktop app: the browser can't look for files by name\" (not scripted: browser host)"},
], features=["GFX-118"], comment="verify: the empty, a/b and 17-letter extensions are refused by the engine (expect_error \"\" accepts any message: read the message in the report); a11y node names and the focused flag of the dialog field; dialog draft key `extension` and `all`.")

# ---------------------------------------------------------------- S06
write("FND-LINK-S06", "Unlink: OK and modified graphics become embedded and still draw; one placement of a shared graphic; a linked text story; Undo restores the link", ["document", "ui"], [
    place("u1", "big.jpg", 40, 72, 100), place("u2", "big2.jpg", 160, 72, 100), place("u3", "big.jpg", 280, 72, 100),
    {"note": "u3 shares u1's asset (verify)", "expect": {"saved": "u3", "path": "/asset", "equals": "$u1/asset"}},
    {"note": "u2's file changes on disk: the document's own page overwrites it", "cmd": "file.exportJpeg", "params": {"path": f"{ART}/big2.jpg", "ppi": 72, "quality": 50}},
    {"expect": {"query": "links.list", "contains": {"asset": "$u2/asset", "status": "modified"}}, "note": "verify: the links worker has finished; if status is still checking, repeat the step"},
    {"cmd": "links.unlink", "params": {"item": "$u3/id"}},
    {"expect": {"query": "links.list", "contains": {"asset": "$u1/asset", "storage": "linked"}}, "note": "the shared graphic's other placement stays linked"},
    {"cmd": "edit.undo"},
    {"cmd": "links.unlink", "params": {"asset": "$u1/asset"}, "save": "k1"},
    {"expect": {"query": "links.list", "contains": {"asset": "$u1/asset", "storage": "embedded", "status": "embedded"}}},
    {"expect": {"query": "links.list", "path": "/0/path", "exists": False}, "note": "verify: row 0 is u1; no link path any more"},
    {"cmd": "edit.undo"},
    {"expect": {"query": "links.list", "contains": {"asset": "$u1/asset", "storage": "linked"}}, "note": "Undo restores the link"},
    {"cmd": "links.unlink", "params": {"asset": "$u2/asset"}},
    {"expect": {"query": "links.list", "contains": {"asset": "$u2/asset", "status": "embedded"}}, "note": "a modified graphic keeps its older bytes (not readable from here)"},
    {"cmd": "edit.undo"},
    {"expect": {"query": "links.list", "contains": {"asset": "$u2/asset", "status": "modified"}}},
    {"note": "a linked text story: unlink matches Embed", "cmd": "frame.create", "params": {"rect": [40, 300, 300, 400], "content": "text", "text": "Linked story text."}, "save": "ts"},
    {"cmd": "file.exportText", "params": {"path": f"{ART}/story.txt", "story": "$ts/story"}},
    {"cmd": "file.place", "params": {"path": f"{ART}/story.txt", "rect": [40, 450, 300, 550], "link": True}, "save": "tl"},
    {"cmd": "links.unlink", "params": {"story": "$tl/story"}, "save": "k2"},
    {"expect": {"saved": "k2", "path": "/name", "contains": "story"}},
], features=["GFX-069"], comment="verify: file.exportText takes {path, story}; the placed text returns {story}; links.list rows keep the same order. A missing graphic (preview kept, warning; no preview fails) is S06b.")

write("FND-LINK-S06b", "Unlink a missing graphic: the question first, the preview kept with a warning; no preview fails with the relink hint", ["document", "ui"], [
    note("draft, needs " + FS),
    place("m1", "big.jpg", 40, 72, 100),
    {"cmd": "file.saveAs", "params": {"path": "$out/s06b.designcraft"}},
    {"request": {"method": "fs.remove", "params": {"path": f"{ART}/big.jpg"}}},
    {"cmd": "file.close"}, {"cmd": "file.open", "params": {"path": "$out/s06b.designcraft"}},
    {"expect": {"query": "links.list", "path": "/0/status", "equals": "missing"}},
    {"cmd": "links.unlink", "params": {"asset": "$m1/asset"}, "save": "k"},
    {"expect": {"saved": "k", "path": "/warning", "exists": True}, "note": "the preview (at most 1024 px) stays; the UI asks \"big.jpg is missing. Unlinking keeps its preview (at most 1024 px) in the document instead of the file.\" first"},
    {"cmd": "edit.undo"},
    {"note": "a graphic with no preview (the links worker had not made one before the file went): fails", "cmd": "links.unlink", "params": {"asset": "$m1/asset"}, "expect_error": "the file is missing and has no preview; relink it first"},
], features=["GFX-069"], not_scriptable=FS)

# ---------------------------------------------------------------- S07
write("FND-LINK-S07", "A small bitmap placed from disk is kept in the document and still follows its file (auto-embedded); Update, Embed, and the large image links", ["document", "ui"], [
    place("s1", "a.png", 40, 72, 60), place("s2", "big.jpg", 160, 72, 100),
    {"cmd": "file.saveAs", "params": {"path": "$out/s07.designcraft"}},
    {"cmd": "file.close"}, {"cmd": "file.open", "params": {"path": "$out/s07.designcraft"}},
    {"expect": {"query": "links.list", "contains": {"name": "a.png", "storage": "embedded", "autoEmbedded": True}}},
    {"expect": {"query": "links.list", "contains": {"name": "big.jpg", "storage": "linked"}}},
    {"note": "the small file changes on disk (the document's page is written over it)", "cmd": "file.exportPng", "params": {"path": f"{ART}/a.png", "ppi": 72}},
    {"expect": {"query": "links.list", "contains": {"name": "a.png", "status": "modified"}}, "note": "verify: the status is read after the links worker's check"},
    {"cmd": "links.update", "params": {}, "save": "up"},
    {"expect": {"query": "links.list", "contains": {"name": "a.png", "status": "ok"}}, "note": "Update brings in the new bytes"},
    {"cmd": "links.embed", "params": {"asset": "$s1/asset"}},
    {"expect": {"query": "links.list", "contains": {"name": "a.png", "storage": "embedded"}}},
    {"expect": {"query": "links.list", "path": "/0/autoEmbedded", "exists": False}, "note": "verify: row 0 is a.png; plain embedded, no autoEmbedded flag"},
    {"note": "after Embed the file no longer matters: change it again, status stays embedded", "cmd": "file.exportPng", "params": {"path": f"{ART}/a.png", "ppi": 144}},
    {"expect": {"query": "links.list", "contains": {"name": "a.png", "status": "embedded"}}},
    {"note": "not scripted here: deleting a.png (S07b), growth past 48 KiB by Update, PDF/SVG not auto-embedded, the web build, the previous version opening the file"},
], features=["GFX-056"], comment="verify: reopening goes through file.close and file.open; auto-embedded rows report storage embedded with autoEmbedded true.")

write("FND-LINK-S07b", "A missing auto-embedded graphic is shown missing in the panel but export has no warning and Preflight reports nothing", ["document", "export"], [
    note("draft, needs " + FS),
    place("s1", "a.png", 40, 72, 60),
    {"cmd": "file.saveAs", "params": {"path": "$out/s07b.designcraft"}},
    {"request": {"method": "fs.remove", "params": {"path": f"{ART}/a.png"}}},
    {"cmd": "file.close"}, {"cmd": "file.open", "params": {"path": "$out/s07b.designcraft"}},
    {"expect": {"query": "links.list", "contains": {"name": "a.png", "status": "missing"}}},
    {"expect": {"query": "links.summary", "path": "/missing", "length": 0}, "note": "an auto-embedded graphic isn't listed"},
    {"cmd": "file.exportPdf", "params": {"path": "$out/s07b.pdf"}, "save": "pdf"},
    {"expect": {"saved": "pdf", "path": "/warnings", "length": 0}},
], features=["GFX-056"], not_scriptable=FS)

# ---------------------------------------------------------------- S08
write("FND-LINK-S08", "Opening a copy of a project finds the moved links near the document (auto), asks (ask) or does nothing (off); same-size files with other bytes are not taken", ["document", "ui"], [
    note("draft, needs " + FS),
    {"cmd": "file.new"},
    {"cmd": "file.saveAs", "params": {"path": "$out/proj/doc.designcraft"}},
    place("g1", "b.png", 72, 72, 100, d="$out/proj/links"),
    {"cmd": "file.save", "params": {}},
    {"request": {"method": "fs.copy", "params": {"from": "$out/proj", "to": "$out/proj-copy"}}},
    {"request": {"method": "fs.remove", "params": {"path": "$out/proj/links"}}},
    {"cmd": "prefs.set", "params": {"findMissingLinks": "auto"}},
    {"cmd": "file.close"}, {"cmd": "app.open", "params": {"path": "$out/proj-copy/doc.designcraft"}},
    {"expect": {"query": "links.list", "path": "/0/status", "not_equals": "missing"}, "note": "verify: wait for the background search; the status line reads 'Found 1 missing links near the document'"},
    {"expect": {"query": "document.inspect", "path": "/dirty", "equals": True}},
    {"expect": {"query": "document.inspect", "path": "/canUndo", "equals": True}, "note": "undo step 'Find Missing Links'"},
    {"cmd": "links.findMissing", "params": {"dirs": ["$out/elsewhere"]}, "save": "fm", "note": "CLI form: only these folders; returns relinked, notFound, failed, truncated"},
    {"expect": {"saved": "fm", "path": "/truncated", "exists": True}},
], features=["GFX-057", "GFX-113"], comment="The `ask` and `off` runs repeat with prefs.set {findMissingLinks}; a same-size file with other content next to the link is not taken.", not_scriptable=FS)

# ---------------------------------------------------------------- S09
write("FND-LINK-S09", "findMissing returns on a folder holding a FIFO, a symlink loop and a backslash name, and relinks nothing wrongly", ["document"], [
    note("draft, needs " + FS),
    place("g1", "b.png", 72, 72, 100),
    {"cmd": "file.saveAs", "params": {"path": "$out/s09.designcraft"}},
    {"request": {"method": "fs.mkfifo", "params": {"path": "$out/hostile/pipe"}}},
    {"request": {"method": "fs.symlink", "params": {"path": "$out/hostile/loop", "to": "$out/hostile"}}},
    {"request": {"method": "fs.copy", "params": {"from": f"{ART}/c.png", "to": "$out/hostile/dir\\b.png"}}},
    {"request": {"method": "fs.remove", "params": {"path": f"{ART}/b.png"}}},
    {"cmd": "file.close"}, {"cmd": "file.open", "params": {"path": "$out/s09.designcraft"}},
    {"cmd": "links.findMissing", "params": {"dirs": ["$out/hostile"]}, "save": "fm"},
    {"expect": {"saved": "fm", "path": "/relinked", "length": 0}},
    {"expect": {"query": "links.summary", "path": "/missing", "length": 1}},
], features=["GFX-113"], not_scriptable=FS)

# ---------------------------------------------------------------- S10
write("FND-LINK-S10", "Missing or Modified Links opens once on open: counts in words, names listed, focus on Close, Escape closes, the check item stops it", ["ui", "a11y"], [
    place("g1", "big.jpg", 72, 72, 100),
    {"note": "make one linked file differ from the placed one", "cmd": "file.exportJpeg", "params": {"path": f"{ART}/big.jpg", "ppi": 72, "quality": 40}},
    {"cmd": "file.saveAs", "params": {"path": "$out/s10.designcraft"}},
    {"cmd": "prefs.set", "params": {"findMissingLinks": "off", "checkLinksOnOpen": True}},
    {"cmd": "file.close"}, {"cmd": "app.open", "params": {"path": "$out/s10.designcraft"}},
    {"expect": {"query": "ui.inspect", "path": "/dialog/id", "equals": "linkWarning"}, "note": "verify: the dialog opens after the links worker's check, a few frames after the open"},
    {"expect": {"query": "a11y", "find": {"name_contains": "linked files have changed since they were placed"}, "exists": True}},
    {"expect": {"query": "a11y", "find": {"role": "Button", "name": "Update Modified Links"}, "exists": True}},
    {"expect": {"query": "a11y", "find": {"role": "Button", "name": "Relink to Folder…"}, "exists": False}, "note": "offered only when something is missing"},
    {"expect": {"query": "a11y", "find": {"role": "Button", "name": "Close"}, "path": "/focused", "equals": True}},
    {"screenshot": "Missing or Modified Links with one changed file"},
    {"click_label": {"role": "Button", "name": "Update Modified Links"}},
    {"expect": {"query": "links.list", "contains": {"name": "big.jpg", "status": "ok"}}},
    {"note": "one undo step"},
    {"cmd": "edit.undo"},
    {"expect": {"query": "links.list", "contains": {"name": "big.jpg", "status": "modified"}}},
    {"note": "Escape closes; it does not come back"},
    {"cmd": "file.close", "params": {"discard": True}}, {"cmd": "app.open", "params": {"path": "$out/s10.designcraft"}},
    {"key": "Escape"},
    {"expect": {"query": "ui.inspect", "path": "/dialog", "exists": False}},
    {"note": "check item off: no dialog on later opens"},
    {"cmd": "prefs.set", "params": {"checkLinksOnOpen": False}},
    {"cmd": "file.close", "params": {"discard": True}}, {"cmd": "app.open", "params": {"path": "$out/s10.designcraft"}},
    {"expect": {"query": "ui.inspect", "path": "/dialog", "exists": False}},
    {"cmd": "prefs.set", "params": {"checkLinksOnOpen": True}},
], features=["GFX-058"], comment="Scripted half: one modified graphic. Missing graphics (counts, list of 10 then 'and k more', Find Missing Links…, Relink to Folder…, `ask` offering Search Near Document) need file removal: see S10b. verify: app.open runs the window's open path with the warning; file.close {discard} closes a modified document; `ui.inspect` has /dialog/id.")

write("FND-LINK-S10b", "Missing or Modified Links with missing graphics: count sentence, up to 10 names then 'and k more', all four buttons, Search Near Document on ask", ["ui", "a11y"], [
    note("draft, needs " + FS),
    *[place(f"g{i}", n, 40 + 100 * i, 72, 80) for i, n in enumerate(["a.png", "b.png", "c.png"])],
    place("gm", "big.jpg", 40, 200, 80),
    {"cmd": "file.saveAs", "params": {"path": "$out/s10b.designcraft"}},
    {"request": {"method": "fs.remove", "params": {"path": f"{ART}/b.png"}}}, {"request": {"method": "fs.remove", "params": {"path": f"{ART}/c.png"}}},
    {"cmd": "file.exportJpeg", "params": {"path": f"{ART}/big.jpg", "ppi": 72, "quality": 40}},
    {"cmd": "prefs.set", "params": {"findMissingLinks": "off", "checkLinksOnOpen": True}},
    {"cmd": "file.close"}, {"cmd": "app.open", "params": {"path": "$out/s10b.designcraft"}},
    {"expect": {"query": "a11y", "find": {"name_contains": "linked graphics are missing. They show and export at preview resolution."}, "exists": True}},
    {"expect": {"query": "a11y", "find": {"role": "Button", "name": "Find Missing Links…"}, "exists": True}},
    {"expect": {"query": "a11y", "find": {"role": "Button", "name": "Relink to Folder…"}, "exists": True}},
    {"cmd": "prefs.set", "params": {"findMissingLinks": "ask"}},
    {"note": "reopen: 'Search Near Document' is also offered"},
], features=["GFX-058"], not_scriptable=FS)

# ---------------------------------------------------------------- S11
write("FND-LINK-S11", "Export PDF with a changed link: Links Need Attention before the save step; Cancel returns to the export dialog; Update and Continue refreshes the link; summary lists it", ["ui", "document", "export"], [
    place("g1", "big.jpg", 72, 72, 100),
    {"cmd": "file.exportJpeg", "params": {"path": f"{ART}/big.jpg", "ppi": 72, "quality": 40}},
    {"expect": {"query": "links.summary", "path": "/modified", "length": 1}, "note": "headless: links.summary lists the modified link; verify: the links worker has finished"},
    {"cmd": "file.exportPdf", "params": {"path": "$out/s11.pdf"}, "save": "headless"},
    {"expect": {"saved": "headless", "path": "/path", "exists": True}, "note": "headless exports never ask"},
    {"dialog_open": "pdfExport"},
    {"dialog_confirm": True},
    {"expect": {"query": "ui.inspect", "path": "/dialog/id", "equals": "linkCheckOutput"}},
    {"expect": {"query": "a11y", "find": {"role": "Button", "name": "Cancel"}, "path": "/focused", "equals": True}, "note": "default focus is Cancel"},
    {"expect": {"query": "a11y", "find": {"role": "Button", "name": "Update and Continue"}, "exists": True}},
    {"expect": {"query": "a11y", "find": {"role": "Button", "name": "Continue Anyway"}, "exists": True}},
    {"screenshot": "Links Need Attention"},
    {"click_label": {"role": "Button", "name": "Cancel"}},
    {"expect": {"query": "ui.inspect", "path": "/dialog/id", "equals": "pdfExport"}, "note": "back in the export dialog; nothing written"},
    {"dialog_confirm": True},
    {"click_label": {"role": "Button", "name": "Update and Continue"}},
    {"expect": {"query": "links.list", "contains": {"name": "big.jpg", "status": "ok"}}, "note": "the modified link was refreshed; the save step is a system dialog (not scripted)"},
    {"note": "Print and EPUB repeat the same check (dialog ids print, epubExport); with no problems no dialog appears; the 'checking' case and Continue Anyway reach the save dialog: not scripted"},
], features=["GFX-066"], comment="Scripted half: one modified graphic (a missing graphic adds the sentence 'Missing graphics will be output at preview resolution.', see S10b's setup). verify: dialog id pdfExport opens with dialog_open and OK is dialog_confirm; the file-save step after Continue is the system picker.")

# ---------------------------------------------------------------- S12 / S13
write("FND-LINK-S12", "Find Missing Links dialog: one row per missing graphic with its page; Search, Locate and Offline act on one row; one undo step each", ["ui", "document"], [
    note("draft, needs " + FS),
    *[place(f"g{i}", n, 40 + 120 * i, 72, 100) for i, n in enumerate(["b.png", "c.png", "wide.png"])],
    {"cmd": "file.saveAs", "params": {"path": "$out/s12.designcraft"}},
    {"request": {"method": "fs.move", "params": {"from": ART, "to": "$out/art-moved"}}},
    {"cmd": "file.close"}, {"cmd": "app.open", "params": {"path": "$out/s12.designcraft"}},
    {"cmd": "links.findMissingDialog", "save": "d"},
    {"expect": {"saved": "d", "path": "/missing", "equals": 3}},
    {"expect": {"query": "a11y", "find": {"role": "ListItem", "name_contains": "Page 1"}, "exists": True}, "note": "verify: row names"},
    {"click_label": {"role": "Button", "name": "Search"}, "note": "first row"},
    {"screenshot": "Search lists candidates for that row only"},
    {"person": "Search, Locate… and Leave Offline each act on their own row"},
], features=["GFX-068", "GFX-117"], not_scriptable=FS)

write("FND-LINK-S13", "Relink pickers start in the original link's folder, the last relink pick's folder or the document's folder", ["ui", "person"], [
    {"cmd": "prefs.set", "params": {"relinkFolder": "recent"}, "save": "p"},
    {"expect": {"saved": "p", "path": "/relinkFolder", "equals": "recent"}},
    {"cmd": "prefs.set", "params": {"relinkFolder": "document"}},
    {"cmd": "prefs.set", "params": {"relinkFolder": "original"}},
    {"person": "the system file picker's starting folder for Relink…, Relink to Folder… and Relink File Extension… (and Locate in the Find dialog) with each choice"},
], features=["GFX-120"], not_scriptable="the starting folder of the system file picker can't be read by a script (needs a picker observer); the preference values are checked in S14", comment="The picker starting folder is a system dialog: no control method reads it.")

# ---------------------------------------------------------------- S14
write("FND-LINK-S14", "Four link preferences: defaults, values, the group labels, and a wrong enum value is refused without a change", ["ui", "document"], [
    {"expect": {"query": "prefs.set", "path": "/relinkPreservesDimensions", "equals": True}},
    {"expect": {"query": "prefs.set", "path": "/relinkFolder", "equals": "original"}},
    {"expect": {"query": "prefs.set", "path": "/findMissingLinks", "equals": "auto"}},
    {"expect": {"query": "prefs.set", "path": "/checkLinksOnOpen", "equals": True}},
    {"cmd": "app.preferences", "params": {}},
    {"dialog_set": {"field": "section", "value": "files"}},
    {"expect": {"query": "a11y", "find": {"name": "Relink Preserves Image Dimensions"}, "exists": True}},
    {"expect": {"query": "a11y", "find": {"name": "Default Relink Folder"}, "exists": True}},
    {"expect": {"query": "a11y", "find": {"name": "Find Missing Links When Opening"}, "exists": True}},
    {"expect": {"query": "a11y", "find": {"name": "Check Links When Opening Documents"}, "exists": True}},
    {"screenshot": "File Handling: Links group"},
    {"dialog_set": {"field": "relinkPreservesDimensions", "value": False}},
    {"dialog_set": {"field": "relinkFolder", "value": "recent"}},
    {"dialog_set": {"field": "findMissingLinks", "value": "ask"}},
    {"dialog_set": {"field": "checkLinksOnOpen", "value": False}},
    {"dialog_confirm": True},
    {"expect": {"query": "prefs.set", "path": "/relinkPreservesDimensions", "equals": False}},
    {"expect": {"query": "prefs.set", "path": "/relinkFolder", "equals": "recent"}},
    {"expect": {"query": "prefs.set", "path": "/findMissingLinks", "equals": "ask"}},
    {"expect": {"query": "prefs.set", "path": "/checkLinksOnOpen", "equals": False}},
    {"cmd": "prefs.set", "params": {"relinkFolder": "nowhere"}, "expect_error": "relinkFolder must be original, recent or document"},
    {"cmd": "prefs.set", "params": {"findMissingLinks": "sometimes"}, "expect_error": "findMissingLinks must be auto"},
    {"expect": {"query": "prefs.set", "path": "/relinkFolder", "equals": "recent"}, "note": "unchanged after the refusal"},
    {"expect": {"query": "prefs.set", "path": "/findMissingLinks", "equals": "ask"}},
    {"cmd": "prefs.set", "params": {"relinkPreservesDimensions": True, "relinkFolder": "original", "findMissingLinks": "auto", "checkLinksOnOpen": True}, "note": "put the defaults back"},
    {"note": "persistence across a restart: not scripted (the runner can't restart the app)"},
], features=["GFX-117", "GFX-119", "GFX-120", "GFX-113", "GFX-058"], comment="verify: Preferences section id `files` and the draft keys equal the prefs.set names; a11y names are the checkbox and select labels.")

# ---------------------------------------------------------------- S15 / S16 / S17
write("FND-LINK-S15", "Relink keeps a TIFF placement's layer options and drops a layered PDF placement's when the new file is a flat PNG", ["document"], [
    note("draft: needs a layered TIFF file and a layered PDF with layer visibility overridden on the placement (Object Layer Options)"),
    place("t1", "b.png", 72, 72, 100),
    {"cmd": "links.relink", "params": {"item": "$t1/id", "path": f"{ART}/c.png"}},
    {"expect": {"query": "links.list", "path": "/0/uses/0/layers", "exists": False}, "note": "a flat raster carries no layer options"},
], features=["GFX-068"], not_scriptable="needs fixtures this runner can't write: a layered TIFF (the app can't export one) and a placed layered PDF with per-placement layer overrides; a fixture writer for binary files (fixture_bytes = { name, base64 }) would unblock it. The flat-to-flat relink is in S01.")

write("FND-LINK-S16", "Edit Original, Edit With and Reveal behave as before; no link command changes their state or label", ["person", "ui"], [
    place("g1", "big.jpg", 72, 72, 100),
    {"cmd": "selection.set", "params": {"ids": ["$g1/id"]}},
    {"person": "Edit > Edit Original, Edit With > Other… and Reveal on the linked graphic: they open another application and the system's application chooser"},
], features=["GFX-070", "GFX-071"], not_scriptable="launching another application and the system's application chooser can't be scripted or observed (needs an observer of the system opener)")

write("FND-LINK-S17", "Opening a saved document with linked graphics changes nothing (not modified, no write); only the relinked placement changes size", ["document"], [
    place("g1", "big.jpg", 72, 72, 100), place("g2", "big2.jpg", 200, 72, 100),
    {"cmd": "file.saveAs", "params": {"path": "$out/s17.designcraft"}},
    {"cmd": "file.close"}, {"cmd": "file.open", "params": {"path": "$out/s17.designcraft"}},
    {"expect": {"query": "document.inspect", "path": "/dirty", "equals": False}, "note": "opening marks nothing modified"},
    {"cmd": "links.relink", "params": {"asset": "$g1/asset", "path": f"{ART}/wide.png"}},
    {"cmd": "file.save", "params": {}},
    {"cmd": "file.close"}, {"cmd": "file.open", "params": {"path": "$out/s17.designcraft"}},
    {"expect": {"query": "links.list", "contains": {"name": "wide.png"}}},
    {"expect": {"query": "document.inspect", "path": "/dirty", "equals": False}},
    {"note": "not scripted: a document written by the previous version (no autoEmbedded field) needs a binary fixture; and a document saved with the new field opening in the previous build"},
], features=["GFX-056"], comment="Scripted half: a document of this build. The old-document half needs a previous-version file (fixture writer) and the previous build.")

print("wrote", sorted(p.name for p in OUT.glob("FND-LINK-*.toml")))
