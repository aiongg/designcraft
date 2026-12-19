"""Text and typography section.

Layout results the engine doesn't report (line breaks, glyph positions) are read from page
renders: c.ink() gives the dark-pixel box in page points. Documents are single pages
(facingPages false) so spread and page coordinates agree.
"""

import time

from harness.runner import check, manual, find_key
from .common import overset, story_entry, at, ub

SEC = "text"


def doc1(c, **kw):
    p = {"facingPages": False}
    p.update(kw)
    return c.new_doc(**p)


def para(c):
    return c.attrs().get("para") or {}


def chars(c):
    return c.attrs().get("chars") or {}


def select_all(c, f):
    n = c.story(f["story"])["length"]
    c.select_text(f["story"], 0, n)


def lines(c, sid):
    return c.story(sid).get("lines")


def lead(c):
    return (chars(c).get("leading") or {}).get("value")


def hidden_chars_cmd(c):
    return next((k for k, v in c.run.commands.items() if "hidden characters" in str(v.get("label", "")).lower()), None)


# -- composers, languages, CJK ----------------------------------------------------

@check("T01", SEC, "World-Ready composer: Arabic joins and mixed-direction lines order",
       notes=["World-Ready paragraph composers", "Arabic letters join", "Mixed-direction lines are ordered"],
       part="look at the two renders: World-Ready on joins the Arabic letters and orders the mixed line; off sets them unjoined left to right")
def t01(c):
    doc1(c)
    f = c.frame("مرحبا بالعالم abc 123", rect=(36, 36, 400, 120))
    select_all(c, f)
    p = para(c)
    c.ev("composer, worldReady", [p.get("composer"), p.get("worldReady")])
    if "worldReady" not in p:
        c.blocked("no worldReady paragraph attribute in type.selectionAttrs")
    c.expect(p.get("worldReady") is True, "World-Ready is on by default", p.get("worldReady"))
    on = c.render("world-ready-on")
    c.x("type.para", {"attrs": {"worldReady": False}})
    off = c.render("world-ready-off")
    c.expect(not c.same_image(on, off), "World-Ready on and off set the line differently")


@check("T02", SEC, "Hindi text hyphenates", notes="Hyphenation for eleven Indian languages",
       part="look at the render: breaks fall between syllables")
def t02(c):
    doc1(c)
    text = "प्रधानमंत्री अंतर्राष्ट्रीय विश्वविद्यालयों संविधानसभा " * 6
    f = c.frame(text, rect=(36, 36, 150, 500))
    select_all(c, f)
    c.x("type.char", {"attrs": {"language": "Hindi"}})
    lang = chars(c).get("language")
    c.ev("language", lang)
    if "hindi" not in str(lang).lower():
        c.blocked(f"language Hindi not accepted (reads {lang})")
    c.x("type.para", {"attrs": {"hyphenate": True, "align": "leftJustified"}})
    on = c.render("hindi-hyph-on")
    n_on = lines(c, f["story"])
    c.x("type.para", {"attrs": {"hyphenate": False}})
    off = c.render("hindi-hyph-off")
    n_off = lines(c, f["story"])
    c.ev("lines with/without hyphenation", [n_on, n_off])
    c.expect(not c.same_image(on, off), "hyphenation on changes the line breaks")


@check("T03", SEC, "Mojikumi Set takes the four built-in sets", notes="Mojikumi Set menu with four built-in sets",
       part="the Paragraph panel's Mojikumi Set menu lists them")
def t03(c):
    doc1(c)
    f = c.frame("「日本語」の文章、テスト。", rect=(36, 36, 300, 120))
    select_all(c, f)
    tried = {}
    for name in ("LineEndAllOneEm", "LineEndAllHalfEm", "LineEndPeriodOneEm", "LineEndPeriodHalfEm",
                 "lineEndAllOneEm", "lineEndAllHalfEm", "lineEndPeriodOneEm", "lineEndPeriodHalfEm"):
        r, err = c.try_x("type.para", {"attrs": {"mojikumi": name}})
        tried[name] = para(c).get("mojikumi") if err is None else f"error: {err[:80]}"
    c.ev("mojikumi values read back", tried)
    ok = [k for k, v in tried.items() if v == k]
    c.expect(len(ok) >= 4, "four built-in set names are taken and read back", ok)


@check("T04", SEC, "Q and H units exist for documents", notes="Q and H units in ruler menus with Show CJK Features",
       part="the ruler context menu lists Q and H with Show CJK Features on")
def t04(c):
    c.new_doc(units="q")
    prefs = c.x("document.preferences", {})
    c.ev("units after file.new units q", {k: prefs.get(k) for k in ("horizontalUnits", "verticalUnits")})
    c.expect(str(prefs.get("horizontalUnits")).lower() in ("q", "qs"), "ruler units are Q", prefs.get("horizontalUnits"))
    c.x("document.preferences", {"horizontalUnits": "ha"})
    prefs = c.x("document.preferences", {})
    c.expect(str(prefs.get("horizontalUnits")).lower() in ("ha", "h"), "ruler units can be H", prefs.get("horizontalUnits"))


@check("T05", SEC, "Ruby Adjusts Leading moves the line down", notes="Ruby can adjust the leading of its line")
def t05(c):
    doc1(c)
    f = c.frame("漢字の行\n次の行", rect=(36, 36, 300, 200))
    select_all(c, f)
    c.x("type.char", {"attrs": {"size": 20, "leading": {"kind": "points", "value": 20}}})
    c.select_text(f["story"], 0, ub("漢字"))
    c.x("type.ruby", {"text": "かんじ", "size": 12})
    a = c.ink("ruby-no-adjust", (36, 36, 300, 200))
    c.select_text(f["story"], 0, ub("漢字"))
    c.x("type.ruby", {"adjustLeading": True})
    c.select_text(f["story"], 0, ub("漢字"))
    c.expect(chars(c).get("rubyAdjustLeading") is True, "rubyAdjustLeading reads true", chars(c).get("rubyAdjustLeading"))
    b = c.ink("ruby-adjust", (36, 36, 300, 200))
    c.ev("ink without/with adjust", [a, b])
    c.expect(bool(a and b) and b[3] > a[3], "with Adjusts Leading the text block ends lower")


@check("T06", SEC, "Frame grid: grid-aligned paragraphs sit on grid rows", notes="Frame grids: grid-aligned paragraphs set lines on grid rows",
       part="look at the render: each line sits on a grid row")
def t06(c):
    c.blocked("frame grid setup is not scripted yet (no command found that makes a text frame a frame grid)")


@check("T07", SEC, "Footnotes with custom marks", notes=["Footnotes can use custom marks", "Symbols or emoji, each with a character style"],
       part="look at the render: the references show ♪ and ★")
def t07(c):
    doc1(c)
    f = c.frame("Body text one two", rect=(36, 36, 400, 300))
    c.x("style.character.create", {"name": "Mark", "chars": {"size": 14}})
    opts = c.x("footnote.options", {"customMarks": {"marks": [{"text": "♪"}, {"text": "★", "charStyle": "Mark"}], "after": "repeat"}})
    c.ev("footnote options customMarks", find_key(opts, "customMarks"))
    for pos in (13, 9, 4):
        c.select_text(f["story"], pos, pos)
        c.x("footnote.insert", {"text": f"note at {pos}"})
    notes = c.x("footnote.list", {})
    c.ev("footnotes", [n.get("text") for n in notes])
    c.expect(len(notes) == 3, "three footnotes", len(notes))
    c.render("footnote-marks")
    c.x_err("footnote.options", {"customMarks": {"marks": [{"text": "x" * 40}]}})


@check("T08", SEC, "Several tables of contents and saved TOC styles", items=[84, 85, 86],
       notes=["Several tables of contents per document", "TOC settings can be saved as styles"])
def t08(c):
    doc1(c, pages=3)
    c.x("style.paragraph.create", {"name": "Heading"})
    c.x("style.paragraph.create", {"name": "Caption"})
    f = c.frame("Alpha\nFigure one\nBeta\nFigure two", rect=(36, 36, 400, 300))
    s = f["story"]
    for word, style in (("Alpha", "Heading"), ("Beta", "Heading"), ("Figure one", "Caption"), ("Figure two", "Caption")):
        t = c.story(s)["text"]
        c.select_text(s, at(t, word), at(t, word) + ub(word))
        c.x("style.paragraph.apply", {"name": style})
    c.x("edit.deselectAll")
    t1 = c.x("toc.generate", {"styles": ["Heading"], "title": "Contents"})
    c.x("edit.deselectAll")
    t2 = c.x("toc.generate", {"styles": ["Caption"], "title": "Figures", "replace": False})
    c.ev("toc stories", [t1.get("story"), t2.get("story")])
    c.expect(t1.get("story") != t2.get("story"), "the second TOC is a separate story")
    t = c.story(s)["text"]
    c.select_text(s, at(t, "Beta"), at(t, "Beta") + 4)
    c.x("text.insert", {"text": "Gamma"})
    c.x("edit.deselectAll")
    u = c.x("toc.update", {})
    c.ev("toc.update tocs", u.get("tocs"))
    c.expect(len(u.get("tocs") or []) == 2, "toc.update refreshes both tables", len(u.get("tocs") or []))
    txt1 = c.story(t1["story"])["text"]
    txt2 = c.story(t2["story"])["text"]
    c.expect("Gamma" in txt1, "Contents shows the edited heading", txt1)
    c.expect("Figure one" in txt2 and "Alpha" not in txt2, "Figures lists only captions", txt2)
    c.x("toc.style.save", {"name": "S", "styles": ["Heading"], "title": "Contents"})
    styles = c.x("toc.styles", {})
    c.expect("S" in str(styles), "the saved TOC style is listed", styles)


@check("T09", SEC, "Find/Change dialog has pickers next to Find what and Change to",
       notes=["Find and Change fields have a picker", "Inserts breaks, spaces, wildcards and capture groups"], window=True,
       part="open the picker and insert a forced line break; look at the screenshot")
def t09(c):
    c.new_doc()
    cid = next((k for k, v in c.run.commands.items() if str(v.get("label", "")).lower().startswith("find/change")), None)
    if not cid:
        c.blocked("no Find/Change command in engine.commands")
    c.ui("ui.menu.invoke", {"command": cid})
    try:
        d = c.ui("ui.inspect").get("dialog")
        c.ev("dialog", d)
        c.expect(d is not None, "Find/Change opens")
        c.shot("find-change")
    finally:
        c.call("ui.dialog.cancel")


# -- keyboard ---------------------------------------------------------------------

@check("T10", SEC, "Leading step by command", items=[1, 2, 3, 4], notes="Alt+Up and Alt+Down change leading")
def t10(c):
    doc1(c)
    f = c.frame("Hello leading", rect=(36, 36, 300, 200))
    select_all(c, f)
    c.ev("leading before", chars(c).get("leading"))
    c.x("type.leadingStep", {"amount": 2})
    v1 = lead(c)
    c.expect(isinstance(v1, (int, float)), "Auto becomes a number", chars(c).get("leading"))
    c.x("type.leadingStep", {"amount": -2})
    v2 = lead(c)
    c.expect(v1 is not None and v2 is not None and abs((v1 - v2) - 2) < 0.01, "-2 lowers it by 2", [v1, v2])
    c.x("type.leadingStep", {"amount": 10})
    v3 = lead(c)
    c.expect(v2 is not None and v3 is not None and abs((v3 - v2) - 10) < 0.01, "+10 raises it by 10", [v2, v3])
    c.x("type.leadingStep", {"amount": -1000})
    v4 = lead(c)
    c.expect(v4 is not None and v4 >= 0, "never below 0", v4)
    f2 = c.frame("AAAA BBBB", rect=(36, 300, 300, 400))
    c.select_text(f2["story"], 0, 4)
    c.x("type.char", {"attrs": {"leading": {"kind": "points", "value": 12}}})
    c.select_text(f2["story"], 5, 9)
    c.x("type.char", {"attrs": {"leading": {"kind": "points", "value": 20}}})
    c.select_text(f2["story"], 0, 9)
    c.x("type.leadingStep", {"amount": 2})
    c.select_text(f2["story"], 0, 4)
    a = lead(c)
    c.select_text(f2["story"], 5, 9)
    b = lead(c)
    c.expect(a == 14 and b == 22, "each run rises 2 from its own value", [a, b])


@check("T11", SEC, "Alt+Up and Alt+Down step the leading in the window", notes="Alt+Up and Alt+Down change leading", items=[1], window=True)
def t11(c):
    doc1(c)
    f = c.frame("Hello leading", rect=(36, 36, 300, 200))
    c.ui("ui.tool.select", {"tool": "type"})
    select_all(c, f)
    c.x("type.char", {"attrs": {"leading": {"kind": "points", "value": 14}}})
    # Alt+Up tightens the lines and Alt+Down opens them, 2 pt a press, as in InDesign
    # (crates/tools/src/text.rs: Up -> type.leadingStep -2).
    c.ui("ui.key", {"key": "ArrowUp", "alt": True})
    time.sleep(0.5)
    c.eq(lead(c), 12, "leading after Alt+Up")
    c.ui("ui.key", {"key": "ArrowDown", "alt": True})
    time.sleep(0.5)
    c.eq(lead(c), 14, "leading after Alt+Down")


@check("T12", SEC, "Indent to Here: command, shortcut and character", items=[15, 16], notes="Indent to Here: Cmd+\\ or Ctrl+\\, changeable",
       window=True, part="change the key in Edit › Keyboard Shortcuts")
def t12(c):
    cmds = c.run.commands
    cand = [k for k, v in cmds.items() if "indent to here" in str(v.get("label", "")).lower()]
    c.ev("commands labelled Indent to Here", {k: cmds[k].get("shortcut") for k in cand})
    if not cand:
        c.fail("no command labelled Indent to Here")
    cid = cand[0]
    sc = str(cmds[cid].get("shortcut"))
    c.expect("\\" in sc, "its shortcut uses the backslash key", sc)
    doc1(c)
    f = c.frame("abc def", rect=(36, 36, 300, 200))
    c.ui("ui.tool.select", {"tool": "type"})
    c.select_text(f["story"], 3, 3)
    c.ui("ui.menu.invoke", {"command": cid})
    time.sleep(0.5)
    t = c.story(f["story"])["text"]
    c.ev("text", repr(t))
    c.expect(len(t) == len("abc def") + 1 and t.startswith("abc") and t.endswith(" def"), "one character inserted after abc", repr(t))


@check("T13", SEC, "The view follows the caret while typing", notes="The view keeps the caret line visible while typing", window=True)
def t13(c):
    doc1(c)
    f = c.frame("start", rect=(36, 36, 300, 760))
    c.ui("ui.set", {"zoom": 4})
    c.ui("ui.tool.select", {"tool": "type"})
    c.select_text(f["story"], 5, 5)
    v0 = c.ui("ui.inspect").get("view")
    for _ in range(40):
        c.ui("ui.key", {"key": "Enter"})
    c.ui("ui.text", {"text": "end"})
    time.sleep(1)
    v1 = c.ui("ui.inspect").get("view")
    c.ev("view before/after", [v0, v1])
    c.expect(v0 != v1, "the view scrolled to follow the caret")
    c.shot("caret-follow")


@check("T14", SEC, "Show Hidden Characters marks every hidden character", items=[9],
       notes=["Show Hidden Characters draws marks for hidden characters", "Every hidden character is marked, including thin spaces",
              "Left-to-right and right-to-left marks show as arrows"], window=True,
       part="look at the screenshot: each character has its own mark, the direction marks are arrows")
def t14(c):
    doc1(c)
    text = "a b c d e\tf g‎h‏i\nend"
    c.frame(text, rect=(36, 36, 400, 200))
    cid = hidden_chars_cmd(c)
    if not cid:
        c.fail("no Show Hidden Characters command")
    c.ev("toggle command", cid)
    c.ui("ui.menu.invoke", {"command": cid})
    c.ui("ui.set", {"zoom": 3})
    time.sleep(1)
    c.shot("hidden-chars")
    c.ui("ui.menu.invoke", {"command": cid})


manual("T15", SEC, "Optical kerning matches other layout apps", notes="Optical kerning matches values of other layout apps",
       reason="needs reference widths from another layout app; unit-tested against measured values")


@check("T16", SEC, "Long clusters and long paragraphs compose", notes=["Long clusters", "Long single-style paragraphs", "Stories with direct formatting"],
       part="speed is judged by feel; this checks the stories finish composing")
def t16(c):
    doc1(c)
    t0 = time.time()
    c.frame("a" + "́" * 3000 + " end", rect=(36, 36, 400, 200))
    c.inspect()
    t1 = time.time()
    long = ("Lorem ipsum dolor sit amet, consectetur adipiscing elit. " * 600).strip()
    g = c.frame(long, rect=(36, 220, 400, 760))
    c.inspect()
    t2 = time.time()
    c.ev("seconds: 3000 marks, 34k-char paragraph", [round(t1 - t0, 2), round(t2 - t1, 2)])
    c.expect(story_entry(c.inspect(), g["story"]) is not None, "the long story composed")
    c.expect(t2 - t0 < 60, "both compose within a minute")


# -- line fitting -------------------------------------------------------------------

@check("T17", SEC, "An overfull centred line stays centred", notes="A centred line wider than its column stays centred")
def t17(c):
    doc1(c)
    f = c.frame("Supercalifragilistic", rect=(200, 100, 260, 160))
    select_all(c, f)
    c.x("type.char", {"attrs": {"size": 24, "noBreak": True}})
    c.x("type.para", {"attrs": {"align": "center", "hyphenate": False}})
    bb = c.ink("overfull-centre", (0, 90, 612, 170))
    c.ev("ink box (pt)", bb)
    if not bb:
        c.fail("no ink rendered")
    left_over, right_over = 200 - bb[0], bb[2] - 260
    c.expect(left_over > 5 and right_over > 5, "the line hangs out on both sides", [left_over, right_over])
    c.expect(abs(left_over - right_over) < 6, "about equally on both sides", [left_over, right_over])


manual("T18", SEC, "A tab just past the frame edge stays on its line", notes="A tab just past the frame edge stays on its line",
       reason="needs a frame width stored with rounding from an InDesign file; unit-tested")
manual("T19", SEC, "A line fitting by hanging its last character stays whole", notes="A line fitting by hanging its last character stays whole",
       reason="kinsoku hang before a forced break; unit-tested")
manual("T20", SEC, "Ragged lines fit the width other layout apps use", notes="Ragged lines fit the width other layout apps use",
       reason="needs reference widths from another layout app; unit-tested")


@check("T21", SEC, "Words ending in -ing and -ed break at the suffix", notes="Words ending in -ing and -ed break at the suffix",
       part="look at the render: 'staffing' breaks staff-ing")
def t21(c):
    doc1(c)
    f = c.frame("xx staffing", rect=(36, 36, 90, 200))
    select_all(c, f)
    c.x("type.para", {"attrs": {"hyphenate": True}})
    c.ev("lines", lines(c, f["story"]))
    c.render("staffing")
    c.expect(not overset(c, f["story"]), "the text fits (not overset)")


@check("T22", SEC, "A web address breaks after a dot", notes="A web address breaks after a dot between letters")
def t22(c):
    doc1(c)
    f = c.frame("visit example.org/x1", rect=(36, 36, 100, 200))
    select_all(c, f)
    c.x("type.para", {"attrs": {"hyphenate": False}})
    n = lines(c, f["story"])
    bb = c.ink("web-address", (0, 30, 612, 200))
    c.ev("lines, ink box", [n, bb])
    c.expect(n is not None and n >= 3, "the address breaks over more than one line", n)
    c.expect(bb is not None and bb[2] <= 101, "no line runs past the frame's right edge", bb)


@check("T23", SEC, "Multi-character tab leaders fill the gap", notes="Multi-character tab leaders fill the whole gap",
       part="look at the render: the leader runs right up to the number")
def t23(c):
    doc1(c)
    f = c.frame("Chapter\t12", rect=(36, 36, 336, 100))
    select_all(c, f)
    c.x("type.tabs.add", {"position": 250, "align": "right", "leader": ". "})
    bb = c.ink("tab-leader", (36, 36, 336, 100))
    c.ev("ink box", bb)
    c.expect(bb is not None, "text and leader render")


manual("T24", SEC, "Negative same-style spacing counts as none", notes="Negative same-style spacing counts as none",
       reason="negative values come only from imported files (type.para refuses them); needs an IDML with -1; unit-tested")


@check("T25", SEC, "List lines use the text's leading", notes="List lines use the text's leading, not the label's")
def t25(c):
    def block(bullets):
        doc1(c)
        f = c.frame("One\nTwo\nThree", rect=(36, 36, 300, 300))
        select_all(c, f)
        if bullets:
            c.x("list.bullets", {"on": True})
        c.x("type.char", {"attrs": {"size": 8}})
        return c.ink(f"list-{bullets}", (36, 36, 300, 300))
    plain, bul = block(False), block(True)
    c.ev("ink plain / bulleted", [plain, bul])
    if not plain or not bul:
        c.fail("no ink rendered")
    hp, hb = plain[3] - plain[1], bul[3] - bul[1]
    c.expect(abs(hp - hb) < 3, "the bulleted block is as tall as the plain one (8 pt leading)", [hp, hb])


@check("T26", SEC, "A raised run doesn't move the first baseline", notes="Raised runs no longer move the first baseline")
def t26(c):
    def top(shift):
        doc1(c)
        f = c.frame("Hxxx Hxxx", rect=(36, 36, 300, 200))
        c.select_text(f["story"], 5, 9)
        c.x("type.char", {"attrs": {"baselineShift": shift}})
        return c.ink(f"raise-{shift}", (36, 36, 58, 200))
    a, b = top(0), top(6)
    c.ev("first-word ink without/with a raised second word", [a, b])
    c.expect(a is not None and a == b, "the first word stays where it was")


@check("T27", SEC, "Small Caps without a font feature draws scaled capitals", notes="Small Caps draws scaled capitals without a small caps feature")
def t27(c):
    def h(cap):
        doc1(c)
        f = c.frame("xaxe", rect=(36, 36, 300, 200))
        select_all(c, f)
        c.x("type.char", {"attrs": {"size": 40, "capitalization": cap}})
        bb = c.ink(f"caps-{cap}", (36, 36, 300, 200))
        return (round(bb[3] - bb[1], 1), round(bb[2] - bb[0], 1)) if bb else None
    n, sc, ac = h("normal"), h("smallCaps"), h("allCaps")
    c.ev("height,width normal / small caps / all caps", [n, sc, ac])
    c.expect(sc != n, "Small Caps differs from Normal")
    c.expect(bool(sc and ac) and sc[0] < ac[0], "Small Caps capitals are lower than All Caps")


@check("T28", SEC, "Overlapping GREP styles combine", notes="Overlapping character styles combine")
def t28(c):
    doc1(c)
    c.x("style.character.create", {"name": "Big", "chars": {"size": 30}})
    c.x("style.character.create", {"name": "Red", "chars": {"fill": "C=0 M=100 Y=0 K=0"}})
    c.x("style.paragraph.create", {"name": "G", "para": {"grepStyles": [{"style": "Big", "pattern": "abc"}, {"style": "Red", "pattern": "b"}]}})
    f = c.frame("xx abc xx", rect=(36, 36, 300, 200))
    select_all(c, f)
    c.x("style.paragraph.apply", {"name": "G"})
    from harness.fixtures import png_pixels
    path = c.render("grep-overlap", scale=2)
    w, h, ch, rows = png_pixels(path)
    ys = [y for y in range(72, 400) for x in range(72, 600)
          if rows[y][x * ch] > 180 and rows[y][x * ch + 1] < 90 and rows[y][x * ch + 2] > 70]
    span = (max(ys) - min(ys)) / 2 if ys else 0
    c.ev("magenta ink height (pt)", span)
    c.expect(span > 12, "the overlapped letter is both magenta and large (taller than 12 pt)")


@check("T29", SEC, "Stroke weight outside 0 to 800 pt is refused", notes="Stroke weight outside 0 to 800 pt is refused")
def t29(c):
    doc1(c)
    f = c.frame("Stroke", rect=(36, 36, 300, 200))
    select_all(c, f)
    c.x("type.char", {"attrs": {"strokeWeight": 3}})
    c.x_err("type.char", {"attrs": {"strokeWeight": 900}})
    c.x_err("type.char", {"attrs": {"strokeWeight": -5}})
    c.eq(chars(c).get("strokeWeight"), 3, "the text keeps its weight")


@check("T30", SEC, "A non-breaking hyphen the font lacks shows a hyphen", notes="Missing non-breaking hyphen shows a normal hyphen",
       part="look at the render: both words show a hyphen, not a box")
def t30(c):
    doc1(c)
    f = c.frame("1‑Kanal 1-Kanal", rect=(36, 36, 300, 200))
    c.x("document.preferences", {"glyphFallback": False})
    c.render("nb-hyphen")
    c.ev("story", c.story(f["story"])["text"])


manual("T31", SEC, "Oversized glyph outlines draw empty", notes="Oversized glyph outlines draw empty, not exhaust memory",
       reason="needs a crafted VARC font; unit-tested")


# -- text fitting in frames -----------------------------------------------------------

@check("T32", SEC, "A rounded frame doesn't overset its one line", notes="Rounded and small round frames no longer overset text")
def t32(c):
    doc1(c)
    f = c.frame("Rounded", rect=(36, 36, 236, 55))
    select_all(c, f)
    c.x("type.char", {"attrs": {"size": 19, "leading": {"kind": "points", "value": 19}}})
    c.x("object.textFrameOptions", {"ids": [f["id"]], "inset": 0, "firstBaseline": "capHeight"})
    c.x("object.cornerOptions", {"ids": [f["id"]], "shape": "rounded", "size": 0.2835})
    c.expect(not overset(c, f["story"]), "the line fits", {"overset": overset(c, f["story"])})


@check("T33", SEC, "A frame whose insets fill its height sets no line", notes="Frames with insets filling their height fit text")
def t33(c):
    doc1(c)
    f = c.frame("Text", rect=(36, 36, 236, 56))
    c.x("object.textFrameOptions", {"ids": [f["id"]], "inset": [10, 0, 10, 0], "firstBaseline": "fixed", "firstBaselineMin": 0})
    c.expect(overset(c, f["story"]), "the text is overset (no room for a line)", {"overset": overset(c, f["story"])})


manual("T34", SEC, "Slightly off-square frames keep lines inside", notes="Slightly off-square frames keep lines inside",
       reason="needs an IDML frame with a 0.02 pt slant; unit-tested")
manual("T35", SEC, "Identical rotated frames on a baseline grid set the same", notes="Identical rotated frames on a baseline grid set the same",
       reason="visual comparison of rotated frames; unit-tested")


@check("T36", SEC, "Bottom and Justify keep descenders inside", notes="Bottom and Justify keep last-line descenders inside")
def t36(c):
    for vj in ("bottom", "justify"):
        doc1(c)
        f = c.frame("gjpqy\ngjpqy", rect=(36, 36, 236, 136))
        select_all(c, f)
        c.x("type.char", {"attrs": {"size": 24}})
        c.x("object.textFrameOptions", {"ids": [f["id"]], "verticalJustification": vj, "inset": 0})
        bb = c.ink(f"vj-{vj}", (0, 0, 612, 300))
        c.ev(f"{vj} ink box", bb)
        c.expect(bb is not None and bb[3] <= 136.5, f"{vj}: descenders end inside the frame bottom (136)", bb)


manual("T37", SEC, "A last line off the frame grid's rows keeps its descenders inside", notes="A last line off the frame grid's rows keeps its descenders inside the frame",
       reason="frame grid setup is not scriptable yet")


# -- text flow -------------------------------------------------------------------------

@check("T38", SEC, "Keep with Previous holds a paragraph with the one before", notes="Keep with previous stays with the paragraph before",
       part="look at the render: 'Para two' and 'Kept' are both in the lower frame")
def t38(c):
    doc1(c)
    a = c.frame("Para one line\nPara two line\nKept line", rect=(36, 36, 300, 66))
    b = c.frame("", rect=(36, 300, 300, 400))
    c.x("text.thread", {"from": a["id"], "to": b["id"]})
    t = c.story(a["story"])["text"]
    c.select_text(a["story"], at(t, "Kept"), at(t, "Kept") + 4)
    c.x("type.para", {"attrs": {"keepWithPrevious": True}})
    top = c.ink("keep-prev", (36, 36, 300, 66))
    low = c.ink("keep-prev", (36, 300, 300, 400))
    c.ev("ink upper/lower frame", [top, low])
    c.expect(low is not None and (low[3] - low[1]) > 20, "two lines sit in the lower frame")


@check("T39", SEC, "A kept heading stays with its text in balanced columns", notes="A kept heading stays with its text in balanced columns",
       part="look at the render: the heading tops a column with its text")
def t39(c):
    doc1(c)
    body = ("Body text that runs on for a while. " * 6 + "\n") * 3
    f = c.frame(body + "Heading\n" + "After heading text. " * 8, rect=(36, 36, 400, 200))
    t = c.story(f["story"])["text"]
    c.select_text(f["story"], at(t, "Heading"), at(t, "Heading") + 7)
    c.x("type.para", {"attrs": {"keepWithNext": 2}})
    c.x("object.textFrameOptions", {"ids": [f["id"]], "columns": 2, "balanceColumns": True})
    c.render("kept-heading")
    c.ev("overset", overset(c, f["story"]))


@check("T40", SEC, "A deleted primary text frame stays deleted", notes="Deleted primary text frames and pages stay removed")
def t40(c):
    c.new_doc(facingPages=False, pages=2, primaryTextFrame=True)

    def text_frames():
        return [it for sp in c.inspect()["spreads"] for it in sp["items"] if it.get("kind") == "<text frame>"]
    frames = text_frames()
    c.ev("pages, text frames", [c.inspect().get("pageCount"), len(frames)])
    if len(frames) < 2:
        c.blocked(f"expected a primary text frame per page, found {len(frames)}")
    c.select([frames[-1]["id"]])
    c.x("edit.clear")
    n1 = len(text_frames())
    c.select_text(frames[0]["story"], 0, 0)
    c.x("text.insert", {"text": "Typed after the delete. "})
    n2 = len(text_frames())
    c.ev("text frames before, after delete, after typing", [len(frames), n1, n2])
    c.expect(n1 == len(frames) - 1 and n2 == n1, "the frame stays deleted after more typing")


# -- Japanese and Chinese ----------------------------------------------------------------

for _i, (_t, _r) in enumerate([
    ("Punctuation spacing reduces middle dots first", "mojikumi push-in order; needs a reader of Japanese layout; unit-tested"),
    ("Currency and percent signs set solid against digits", "mojikumi spacing detail; unit-tested"),
    ("More symbols set as ideographs", "mojikumi classes; unit-tested"),
    ("A tate-chu-yoko group is spaced as one ideograph", "vertical text spacing detail; unit-tested"),
    ("Justified lines without word space balance across lines", "CJK justification detail; unit-tested"),
    ("Push Out First pushes characters out wherever possible", "kinsoku detail; unit-tested"),
    ("Grid alignment uses the font's em box", "needs Noto CJK and a baseline grid comparison; unit-tested"),
]):
    manual(f"T{41 + _i}", SEC, _t, notes=_t, reason=_r)


# -- Arabic and right-to-left -------------------------------------------------------------

for _i, (_t, _r) in enumerate([
    ("Kashidas follow joining rules, also in macOS system fonts", "visual; needs a reader of Arabic (Geeza Pro on the Mac)"),
    ("Tracking no longer separates joined letters", "visual; needs a reader of Arabic"),
    ("Vocalised tatweel and kasra with small meem shape correctly", "visual; needs a reader of Arabic"),
    ("Styled marks stay on their letter", "visual; needs a reader of Arabic"),
    ("Selection highlight covers every letter of a cluster", "visual selection highlight"),
    ("Inline objects keep their place beside Latin text", "visual; inline object in mixed-direction text"),
]):
    manual(f"T{48 + _i}", SEC, _t, notes=_t, reason=_r)


# -- drop caps ---------------------------------------------------------------------------

manual("T54", SEC, "CJK drop caps are sized by ink", notes="CJK drop caps are sized by ink", reason="visual size against the lines; unit-tested")
manual("T55", SEC, "Hebrew drop caps keep vowel points", notes="Hebrew drop caps keep vowel points and clear other lines", items=[7, "7a"],
       reason="checklist items 7 and 7a: visual, needs a Hebrew font with niqqud")


@check("T56", SEC, "Width Only auto-size keeps a drop cap paragraph's breaks", notes="Width Only auto-size counts the drop cap indent", items=[8])
def t56(c):
    doc1(c)
    f = c.frame("First line second line forced third and more text here", rect=(36, 36, 300, 300))
    select_all(c, f)
    c.x("type.para", {"attrs": {"dropCapLines": 3, "dropCapChars": 1}})
    n0 = lines(c, f["story"])
    c.x("object.textFrameOptions", {"ids": [f["id"]], "autoSize": "widthOnly"})
    n1 = lines(c, f["story"])
    c.ev("lines before/after Width Only", [n0, n1])
    c.expect(not overset(c, f["story"]), "not overset")
    c.eq(n1, n0, "line count")


@check("T57", SEC, "Drop cap Characters stay when Lines change", notes="Setting Lines also sets one character", items=[5, 6],
       part="item 5 is panel-only (type.para sets exactly what it is sent): in the Paragraph panel set Lines 3 with Characters 0; Characters shows 1")
def t57(c):
    doc1(c)
    f = c.frame("Once upon a time a long text that wraps over several lines in this frame, again and again.",
                rect=(36, 36, 300, 300))
    select_all(c, f)
    c.ev("before", {k: para(c).get(k) for k in ("dropCapLines", "dropCapChars")})
    c.x("type.para", {"attrs": {"dropCapLines": 3}})
    p = para(c)
    c.ev("after type.para Lines 3 alone (automation sets exactly what it sends)", {k: p.get(k) for k in ("dropCapLines", "dropCapChars")})
    c.x("type.para", {"attrs": {"dropCapChars": 2}})
    c.x("type.para", {"attrs": {"dropCapLines": 4}})
    c.eq(para(c).get("dropCapChars"), 2, "Characters after Lines 4")


# -- fonts -------------------------------------------------------------------------------

manual("T58", SEC, "A family without Regular reports the missing style", notes="A family without Regular reports the missing style",
       reason="needs a static family without a Regular face installed")
manual("T59", SEC, "Closest style is used while system fonts scan", notes="Closest style is used while system fonts scan",
       reason="timing of the first font scan at start-up")


@check("T60", SEC, "Missing Mincho, Gothic, Minion and Myriad fall back to open-source faces",
       notes="Missing Mincho, Gothic, Minion and Myriad fall back to open-source faces")
def t60(c):
    doc1(c)
    fams = ["Kozuka Mincho Pr6N", "Kozuka Gothic Pr6N", "Minion Pro", "Myriad Pro"]
    y = 36
    for fam in fams:
        f = c.frame("Text 日本", rect=(36, y, 400, y + 40))
        select_all(c, f)
        c.x("type.char", {"attrs": {"fontFamily": fam, "fontStyle": "Regular"}})
        y += 50
    fl = c.x("font.list", {})
    rows = [r for r in fl if r.get("family") in fams]
    c.ev("font.list rows", [{k: r.get(k) for k in ("family", "matchStatus", "replacementFamily", "resolvedFamily")} for r in rows])
    if any(r.get("matchStatus") != "missing" for r in rows):
        c.ev("note", "families not reported missing are installed here, so they need no substitute")
    if not any(r.get("matchStatus") == "missing" for r in rows):
        c.blocked("every one of these families is installed on this machine")
    for r in rows:
        if r.get("matchStatus") != "missing":
            continue
        rep = r.get("replacementFamily") or r.get("resolvedFamily")
        c.expect(bool(rep) and rep != r.get("family"), f"{r.get('family')} draws with an open-source substitute", rep)


@check("T61", SEC, "Find/Replace Font lists fonts only unused styles name", notes="Find and Replace Font lists fonts named by unused styles")
def t61(c):
    doc1(c)
    c.x("style.paragraph.create", {"name": "Ghost", "chars": {"fontFamily": "Nonexistent Sans Harness"}})
    fl = c.x("font.list", {})
    row = next((r for r in fl if r.get("family") == "Nonexistent Sans Harness"), None)
    c.ev("row", row)
    c.expect(row is not None, "the font only an unused style names is listed")
    c.expect(row is not None and row.get("inStylesOnly") is True, "it is marked inStylesOnly")


manual("T62", SEC, "Reload Fonts finds styles installed later", notes="Reload Fonts finds styles installed later",
       reason="needs a font style installed while the app runs")
manual("T63", SEC, "Optical size styles resolve to the variable font", notes="Optical size styles resolve to the variable font",
       reason="needs an IDML file naming an optical-size instance of an installed variable font")
manual("T64", SEC, "An installed font is used before a bundled copy", notes="An installed font is used before a bundled copy",
       reason="needs a family both installed and bundled inside another application (e.g. Microsoft Office)")
manual("T65", SEC, "Host, Launcher and Windows-installed fonts appear in menus", notes="Host, Launcher and Windows-installed fonts appear in menus",
       reason="needs fonts installed through the ArtCraft Launcher, a Flatpak host or Windows' font service")


# -- footnotes and endnotes ---------------------------------------------------------------

@check("T66", SEC, "Footnote reference digits follow the character style's Digits", notes="Reference digits follow the character style's digit style",
       part="look at the render: the reference shows a Hindi digit")
def t66(c):
    doc1(c)
    c.x("style.character.create", {"name": "Ref", "chars": {"digits": "hindi"}})
    c.x("footnote.options", {"refCharStyle": "Ref"})
    f = c.frame("Body text", rect=(36, 36, 400, 300))
    c.select_text(f["story"], 4, 4)
    c.x("footnote.insert", {"text": "Note"})
    c.render("footnote-digits")
    c.ev("footnotes", c.x("footnote.list", {}))


manual("T67", SEC, "Italics in an endnote frame stay after updates", notes="Italics in an endnote frame stay after updates",
       reason="formatting typed in the generated endnote frame; needs the window")


@check("T68", SEC, "Changing the footnote paragraph style restyles footnotes", notes="Changing the footnote paragraph style restyles footnotes")
def t68(c):
    doc1(c)
    c.x("style.paragraph.create", {"name": "Note2", "chars": {"size": 7}})
    f = c.frame("Body text here", rect=(36, 36, 400, 300))
    c.select_text(f["story"], 4, 4)
    c.x("footnote.insert", {"text": "Footnote text that is long enough"})
    before = c.ink("fn-before", (36, 36, 400, 792))
    c.x("footnote.options", {"paraStyle": "Note2"})
    after = c.ink("fn-after", (36, 36, 400, 792))
    c.ev("ink before/after", [before, after])
    c.expect(before != after, "the existing footnote changes look")
    c.x("edit.undo")
    again = c.ink("fn-undo", (36, 36, 400, 792))
    c.expect(again == before, "one undo puts it back", again)


@check("T69", SEC, "A copied footnote reference pastes back with its note", notes="A copied reference pastes back with its note")
def t69(c):
    doc1(c)
    f = c.frame("Body text here", rect=(36, 36, 400, 300))
    c.select_text(f["story"], 4, 4)
    c.x("footnote.insert", {"text": "The note"})
    notes = c.x("footnote.list", {})
    c.ev("footnote", notes)
    anchor = notes[0].get("anchor")
    t = c.story(f["story"])["text"]
    end = anchor + len(t.encode()[anchor:].decode()[0].encode())
    c.select_text(f["story"], anchor, end)
    cp = c.x("edit.copy")
    c.ev("copy result", cp)
    c.select_text(f["story"], 0, 0)
    c.x("edit.paste", {"text": (cp or {}).get("text", "")})
    n = c.x("footnote.list", {})
    c.ev("footnotes after paste", [x.get("text") for x in n])
    c.expect(len(n) == 2, "the pasted reference brings a second footnote", len(n))
    c.expect(all("note" in str(x.get("text", "")).lower() for x in n), "both have note text")


@check("T70", SEC, "Text typed right after a reference is raised", notes="Text typed after a reference is raised",
       part="look at the render: the comma after the reference is raised like it")
def t70(c):
    doc1(c)
    f = c.frame("Body", rect=(36, 36, 400, 300))
    c.select_text(f["story"], 4, 4)
    c.x("footnote.insert", {"text": "a"})
    n = c.story(f["story"])["length"]
    c.select_text(f["story"], n, n)
    c.x("text.insert", {"text": ","})
    c.render("fn-comma")
    c.ev("story", repr(c.story(f["story"])["text"]))


manual("T71", SEC, "A note anchor shows one orange marker", notes="A note anchor shows one orange marker",
       reason="screen marker for notes; look in the window")
manual("T72", SEC, "Notes in text on a path show the marker", notes="Notes in text on a path show it too",
       reason="screen marker on type on a path; look in the window")


# -- find and change -----------------------------------------------------------------------

@check("T73", SEC, "Find searches and changes footnote text", notes="Footnote text is searched and changed")
def t73(c):
    doc1(c)
    f = c.frame("Body text here", rect=(36, 36, 400, 300))
    c.select_text(f["story"], 4, 4)
    c.x("footnote.insert", {"text": "Hidden needle"})
    c.x("edit.deselectAll")
    m = c.x("find.find", {"find": "needle", "scope": "document"})
    c.ev("matches", m)
    c.expect(len(m or []) == 1, "the footnote's word is found", len(m or []))
    r = c.x("find.change", {"find": "needle", "change": "pin", "scope": "document"})
    c.eq((r or {}).get("count"), 1, "changed count")
    c.expect("pin" in str(c.x("footnote.list", {})), "the footnote now says pin")


@check("T74", SEC, "GREP is case-sensitive by default", notes="GREP is case-sensitive unless the pattern says otherwise")
def t74(c):
    doc1(c)
    c.frame("und Und UND", rect=(36, 36, 400, 300))
    m1 = c.x("find.find", {"find": "[[:upper:]]\\w+", "grep": True, "scope": "document"})
    m2 = c.x("find.find", {"find": "(?i)und", "grep": True, "scope": "document"})
    m3 = c.x("find.find", {"find": "und", "scope": "document"})
    c.ev("matches upper / (?i) / text", [len(m1), len(m2), len(m3)])
    c.eq(len(m1), 2, "[[:upper:]]\\w+ matches")
    c.eq(len(m2), 3, "(?i)und matches")
    c.eq(len(m3), 3, "plain text search (case-insensitive) matches")


@check("T75", SEC, "Hidden character marks follow type on a path", notes="Marks follow type on a path", window=True,
       part="look at the screenshot: the marks sit along the path")
def t75(c):
    doc1(c)
    p = c.x("path.create", {"anchors": [{"p": [60, 300]}, {"p": [200, 150]}, {"p": [400, 300]}]})
    pid = (p or {}).get("id")
    if pid is None:
        c.blocked(f"path.create returned no id: {p}")
    c.x("type.onPath", {"id": pid, "text": "Hidden marks on a path ."})
    cid = hidden_chars_cmd(c)
    c.ui("ui.menu.invoke", {"command": cid})
    time.sleep(1)
    c.shot("hidden-on-path")
    c.ui("ui.menu.invoke", {"command": cid})


# -- editing and selection ------------------------------------------------------------------

def sel_range(c):
    sel = c.inspect().get("selection") or {}
    return sel


@check("T76", SEC, "End moves the caret to the end of the last line", notes="End moves the caret to the last line")
def t76(c):
    doc1(c)
    f = c.frame("one two three four five six seven eight nine ten", rect=(36, 36, 120, 300))
    n = c.story(f["story"])["length"]
    c.select_text(f["story"], n - 3, n - 3)
    c.x("text.move", {"dir": "lineEnd"})
    sel = sel_range(c)
    c.ev("selection", sel)
    c.expect(find_key(sel, "focus") == n or find_key(sel, "caret") == n or str(n) in str(sel), f"the caret is at the story end ({n})")


@check("T77", SEC, "Caret steps over whole Thai characters", notes="Caret and Delete step over whole characters")
def t77(c):
    doc1(c)
    f = c.frame("กี่ปี", rect=(36, 36, 300, 100))
    c.select_text(f["story"], 0, 0)
    c.x("text.move", {"dir": "right"})
    sel = sel_range(c)
    first = ub("กี่")
    c.ev("selection after one Right", sel)
    c.expect(find_key(sel, "focus") == first or str(first) in str(sel), f"one Right skips the whole first cluster (to byte {first})")


@check("T78", SEC, "Double-click on an empty line selects its return", notes="Double-click on an empty line selects its return")
def t78(c):
    doc1(c)
    f = c.frame("Line one\n\nLine three", rect=(36, 36, 300, 200))
    r = c.x("text.selectAt", {"frame": f["id"], "point": [60, 36 + 14.4 * 1.5 + 2], "unit": "word"})
    sel = sel_range(c)
    c.ev("selectAt result, selection", [r, sel])
    c.expect(find_key(sel, "anchor") in (9, 10) and find_key(sel, "focus") in (9, 10)
             and find_key(sel, "anchor") != find_key(sel, "focus"), "the empty paragraph's return (bytes 9..10) is selected")


@check("T79", SEC, "A Type tool click on empty page deselects text", notes="Type tool click on empty page deselects text")
def t79(c):
    doc1(c)
    f = c.frame("Some text", rect=(36, 36, 300, 100))
    c.x("tool.select", {"tool": "type"})
    c.select_text(f["story"], 0, 4)
    before = sel_range(c)
    c.call("ui.pointer", {"events": [{"kind": "down", "x": 400, "y": 500}, {"kind": "up", "x": 400, "y": 500}]})
    after = sel_range(c)
    c.ev("selection before/after the click", [before, after])
    c.expect(after != before and not find_key(after, "focus"), "no text stays selected")


@check("T80", SEC, "Eyedropper keeps the text selection", notes="Eyedropper keeps the text selection")
def t80(c):
    doc1(c)
    f = c.frame("Target text", rect=(36, 36, 300, 100))
    c.x("tool.select", {"tool": "type"})
    c.select_text(f["story"], 0, 6)
    before = sel_range(c)
    c.x("tool.select", {"tool": "eyedropper"})
    after = sel_range(c)
    c.ev("selection before/after the tool switch", [before, after])
    c.eq(after, before, "selection")


manual("T81", SEC, "Inverse selection highlight stays aligned when scrolling", notes="Inverse selection highlight stays aligned when scrolling",
       reason="screen drawing while scrolling")


@check("T82", SEC, "Text Frame Options is disabled for a story with no frame", notes="Text Frame Options is disabled for a story with no frame")
def t82(c):
    c.blocked("no scripted way found to put the caret in a story with no frame")


# -- lists, styles and variables -----------------------------------------------------------------

@check("T83", SEC, "Numbering continues past unnumbered paragraphs", notes="Numbering continues past unnumbered paragraphs and tables",
       part="look at the render: 1, 2, (plain), 3")
def t83(c):
    doc1(c)
    f = c.frame("One\nTwo\nPlain\nThree", rect=(36, 36, 300, 200))
    t = c.story(f["story"])["text"]
    for w in ("One", "Two", "Three"):
        c.select_text(f["story"], at(t, w), at(t, w) + ub(w))
        c.x("list.numbers", {"on": True})
    c.render("numbering")
    c.ev("numbered paragraphs", "One, Two, Three; Plain is not numbered")


@check("T84", SEC, "Line styles survive an IDML round trip", notes="Paragraph line styles import and export in IDML")
def t84(c):
    doc1(c)
    c.x("style.character.create", {"name": "Red", "chars": {"fill": "C=0 M=100 Y=0 K=0"}})
    c.x("style.paragraph.create", {"name": "Lined", "para": {"nestedLineStyles": [{"style": "Red", "lines": 1}]}})
    f = c.frame("Some lines of text", rect=(36, 36, 300, 200))
    select_all(c, f)
    c.x("style.paragraph.apply", {"name": "Lined"})
    c.ev("nestedLineStyles before", para(c).get("nestedLineStyles"))
    path = c.out("lines.idml")
    c.x("file.saveAs", {"path": path, "allowLoss": True})
    c.x("file.open", {"path": path})
    c.run.opened += 1
    stories = c.inspect().get("stories") or []
    if not stories:
        c.fail("the reopened IDML has no story")
    c.select_text(stories[0]["id"], 0, 3)
    p = para(c)
    c.ev("nestedLineStyles after reopen", p.get("nestedLineStyles"))
    c.expect(bool(p.get("nestedLineStyles")), "the line style is still there")


manual("T85", SEC, "Nested styles end sentences correctly in imported IDML", notes="Nested styles end sentences correctly in imported IDML",
       reason="needs an InDesign IDML with sentence and em-space nested styles")


@check("T86", SEC, "A Custom Text variable shows its text", notes="Custom Text variables show their contents")
def t86(c):
    doc1(c)
    c.x("variables.define", {"name": "Greeting", "type": "custom", "text": "Hello there"})
    f = c.frame("", rect=(36, 36, 300, 100))
    c.select_text(f["story"], 0, 0)
    c.x("variables.insert", {"name": "Greeting"})
    v = [x for x in c.x("variables.list") if x.get("name") == "Greeting"]
    c.ev("variable", v)
    c.expect(bool(v) and v[0].get("value") == "Hello there", "the variable's value is its text")
    bb = c.ink("custom-var", (36, 36, 300, 100))
    c.expect(bb is not None, "the frame shows text")


@check("T87", SEC, "File Name variable follows Save As", notes="File Name variable updates on Save As")
def t87(c):
    doc1(c)
    c.x("variables.define", {"name": "FN", "type": "fileName"})
    f = c.frame("", rect=(36, 36, 300, 100))
    c.select_text(f["story"], 0, 0)
    c.x("variables.insert", {"name": "FN"})
    c.x("file.saveAs", {"path": c.out("first-name.designcraft")})
    c.x("file.saveAs", {"path": c.out("second-name.designcraft")})
    v = [x for x in c.x("variables.list") if x.get("name") == "FN"]
    c.ev("variable", v)
    c.expect(bool(v) and "second-name" in str(v[0].get("value")), "the value names the new file")


manual("T88", SEC, "Cross-references and page number markers show the right page", notes="Cross-references and page number markers show the right page",
       reason="needs a long document with running headers and paragraphs across pages; unit-tested")


@check("T89", SEC, "Insert Math Expression edits the selected equation", notes="Insert Math Expression edits the selected equation",
       part="the dialog opens filled with the selected equation")
def t89(c):
    doc1(c)
    m = c.x("math.insert", {"latex": "x^2", "x": 100, "y": 100})
    c.ev("insert", m)
    iid = m.get("id") if isinstance(m, dict) else None
    if iid is None:
        c.blocked("math.insert returned no id")
    n0 = sum(len(sp["items"]) for sp in c.inspect()["spreads"])
    c.x("math.insert", {"id": iid, "latex": "y^3"})
    n1 = sum(len(sp["items"]) for sp in c.inspect()["spreads"])
    c.eq(n1, n0, "item count after editing (no new equation)")


# -- index ------------------------------------------------------------------------------------

@check("T90", SEC, "New Page Reference takes the selected text as topic", notes="New Page Reference fills in the selected text as topic")
def t90(c):
    doc1(c)
    f = c.frame("Marquez wrote books", rect=(36, 36, 300, 100))
    c.select_text(f["story"], 0, 7)
    c.x("index.addReference", {})
    lst = c.x("index.list", {})
    c.ev("index.list", lst)
    c.expect(any("Marquez" in str(e.get("topics")) for e in lst), "the topic is the selected text")


@check("T91", SEC, "A blank index topic is refused", notes="A blank topic is refused")
def t91(c):
    doc1(c)
    f = c.frame("Some words", rect=(36, 36, 300, 100))
    c.select_text(f["story"], 0, 0)
    c.x_err("index.addReference", {"topic": "   "})
    c.eq(len(c.x("index.list", {})), 0, "index entries")


@check("T92", SEC, "Index entries sort by their Sort text", notes="Entries go where the Sort text puts them", items=[81, 82, 83])
def t92(c):
    doc1(c, pages=2)
    f = c.frame("Gabriel Garcia Marquez Austen Beta", rect=(36, 36, 400, 200))
    t = c.story(f["story"])["text"]
    for topic, word, sort in (("Gabriel Garcia Marquez", "Gabriel", "Marquez"), ("Austen", "Austen", None), ("Beta", "Beta", "null")):
        c.select_text(f["story"], at(t, word), at(t, word) + ub(word))
        p = {"topic": topic}
        if sort:
            p["sort"] = sort
        c.x("index.addReference", p)
    lst = c.x("index.list", {})
    c.ev("index.list sorts", [e.get("sort") for e in lst])
    c.expect(any(e.get("sort") == ["Marquez"] for e in lst), "Marquez sort kept")
    c.expect(any(e.get("sort") == ["null"] for e in lst), "a Sort of null is kept as text")
    c.x("edit.deselectAll")
    g = c.x("index.generate", {"page": 2})
    txt = c.story(g["story"])["text"]
    c.ev("generated index", txt)
    ia, im, ib = txt.find("Austen"), txt.find("Marquez"), txt.find("Beta")
    c.expect(-1 not in (ia, im, ib) and ia < im < ib, "order Austen, Marquez (M), Beta (N)")


manual("T93", SEC, "A New Page Reference draft can't be written after Revert", notes="A draft can't be written after its document is reverted",
       reason="dialog draft across File › Revert; needs the window")
