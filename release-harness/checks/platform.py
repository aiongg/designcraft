"""Installing, updates and platforms.

Mostly installers, update channels and other operating systems, which only a person can check.
Two checks read files from this repository checkout (docs and packaging), and one reads the
app bundle the harness started.
"""

import os
import re

from harness.runner import check, manual

SEC = "platform"
REPO = os.path.abspath(os.path.join(os.path.dirname(__file__), "..", ".."))


manual("Z01", SEC, "Intel and Apple silicon downloads", notes="Separate macOS downloads for Intel and Apple silicon, next to the universal one",
       reason="release page assets: an Intel DMG, an Apple silicon DMG and the universal DMG")
manual("Z02", SEC, "Updates match the Mac's CPU", notes="Stable updates match the Mac's CPU, even under Rosetta",
       reason="Help › Check for Updates on an Intel Mac and on Apple silicon (also under Rosetta) offers that Mac's build")
manual("Z03", SEC, "Universal releases for rollback", notes="Older universal releases stay available for rollback",
       reason="release page: earlier universal DMGs still listed")
manual("Z04", SEC, "Flatpak font store", notes=["Flatpak reads the shared Craft font store", "Applies when fonts are kept in FontCraft only", "Access is read-only"],
       items=[158, 177], reason="Linux Flatpak with FontCraft: install a font with Keep in Craft apps only, Type › Reload Fonts lists it (checklist 177)")


@check("Z05", SEC, "macOS bundle carries the MIT and Apache licence texts", window=True,
       notes="macOS app bundle includes MIT and Apache licence texts")
def z05(c):
    proc = getattr(c.s, "proc", None)
    exe = (proc.args[0] if proc is not None and isinstance(proc.args, list) else None)
    if not exe or ".app" not in exe:
        c.blocked("needs the app bundle the harness started (--app …/DesignCraft.app/Contents/MacOS/DesignCraft)")
    bundle = exe[:exe.index(".app") + 4]
    texts = []
    for root, _, files in os.walk(os.path.join(bundle, "Contents")):
        if "/MacOS" in root or "/Frameworks" in root:
            continue
        for n in files:
            if "licen" in n.lower() or "copying" in n.lower():
                p = os.path.join(root, n)
                try:
                    with open(p, encoding="utf-8", errors="replace") as fh:
                        texts.append((os.path.relpath(p, bundle), fh.read(4000)))
                except OSError:
                    pass
    c.ev("licence files", [t[0] for t in texts])
    c.expect(any("MIT License" in t or "Permission is hereby granted, free of charge" in t for _, t in texts),
             "an MIT licence text is in the bundle")
    c.expect(any("Apache License" in t for _, t in texts), "an Apache licence text is in the bundle")


@check("Z06", SEC, "Docs name FreeBSD 15.1 as the minimum", notes="Docs say FreeBSD packages need FreeBSD 15.1 or later")
def z06(c):
    hits = []
    for rel in ["README.md"] + [os.path.join("docs", n) for n in sorted(os.listdir(os.path.join(REPO, "docs")))
                                if n.endswith(".md")]:
        try:
            with open(os.path.join(REPO, rel), encoding="utf-8") as fh:
                for line in fh:
                    if re.search(r"FreeBSD 15\.1 or later", line):
                        hits.append(f"{rel}: {line.strip()[:120]}")
        except OSError:
            pass
    c.ev("lines", hits)
    c.expect(bool(hits), "a doc says FreeBSD 15.1 or later")


manual("Z07", SEC, "Window appears at once", notes=["Window appears at once on launch", "Fallback interface fonts load in the background"],
       reason="launch timing; on a machine with many installed fonts the window shows before the fallback fonts finish loading")


@check("Z08", SEC, "FreeBSD package lists its runtime libraries",
       notes="Package declares its needed libraries, so the app starts after `pkg install`",
       part="on FreeBSD 15.1, pkg install the package and start DesignCraft")
def z08(c):
    p = os.path.join(REPO, "packaging", "freebsd", "runtime-deps")
    if not os.path.exists(p):
        c.fail(f"{os.path.relpath(p, REPO)} is missing")
    with open(p, encoding="utf-8") as fh:
        deps = [l.strip() for l in fh if l.strip() and not l.lstrip().startswith("#")]
    c.ev("runtime deps", deps)
    c.expect(len(deps) >= 3, "the package names its runtime libraries")


manual("Z09", SEC, "Flatpak pointer over panels", notes="Mouse pointer stays visible over panels, menus and toolbars in Flatpak", items=[157],
       reason="Linux Flatpak on Wayland (checklist 157)")
manual("Z10", SEC, "Wayland tool cursors", notes="Tool cursors sit under the pointer on Wayland", reason="Linux Wayland (XWayland window)")
manual("Z11", SEC, "Opens maximized when too big", notes="Window opens maximized when its start size exceeds the screen", items=[160, 161],
       reason="first launch on a screen smaller than the start size (checklist 160, 161)")
manual("Z12", SEC, "No graphics adapter retry", notes="Missing graphics adapter triggers one retry",
       reason="needs a machine or VM without a usable GPU adapter")
