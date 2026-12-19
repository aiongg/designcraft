"""Languages, right-to-left text and accessibility.

Engine checks read paragraph, story, table and document direction, spelling and languages back
through type.selectionAttrs, story options, table.options, layout.documentSetup and the
spelling.* readers. IDML alt text is read from the package XML, since document.inspect doesn't
report it. Interface-language checks (window) switch app.language in the test instance's own
settings folder and switch back.
"""

import zipfile

from harness.runner import check, manual
from .common import at, ub
from .interface import menu_entries, find_entry, invoke, docking, ui_field, ui_state, settle

SEC = "languages"


def doc1(c, **kw):
    p = {"facingPages": False}
    p.update(kw)
    return c.new_doc(**p)


def select_all(c, f):
    c.select_text(f["story"], 0, c.story(f["story"])["length"])


# -- interface languages --------------------------------------------------------------

@check("L01", SEC, "Hebrew interface mirrors the layout", window=True,
       notes=["Hebrew interface language", "Mirrored interface layout"],
       part="look at the screenshot: menus and panels in Hebrew, the dock on the left, the menu bar right to left")
def l01(c):
    start = ui_field(ui_state(c), "language")
    try:
        c.x("app.language", {"lang": "he"})
        settle(1.5)
        ins = ui_state(c)
        c.eq(ui_field(ins, "language"), "he", "interface language")
        d = docking(c)
        c.eq(d.get("rightToLeft"), True, "panel layout is right to left")
        c.shot("hebrew-ui")
    finally:
        c.try_x("app.language", {"lang": start or ""})
        settle()


@check("L02", SEC, "Right-to-left paragraphs, stories, tables and documents",
       notes="Right-to-left direction for paragraphs, stories, tables and documents")
def l02(c):
    doc1(c)
    f = c.frame("שלום עולם", rect=(36, 36, 300, 200))
    select_all(c, f)
    c.x("type.para", {"attrs": {"direction": "rightToLeft"}})
    c.eq((c.attrs().get("para") or {}).get("direction"), "rightToLeft", "paragraph direction")
    c.x("story.setDirection", {"story": f["story"], "direction": "rightToLeft"})
    c.eq((c.attrs().get("storyOptions") or {}).get("direction"), "rightToLeft", "story direction")
    c.select_text(f["story"], c.story(f["story"])["length"])
    c.x("table.insert", {"rows": 2, "cols": 2})
    c.eq(((c.x("table.options", {}) or {}).get("options") or {}).get("direction"), "rightToLeft",
         "a table in a right-to-left paragraph runs right to left")
    c.x("layout.documentSetup", {"binding": "rightToLeft"})
    c.eq(c.x("layout.documentSetup", {}).get("binding"), "rightToLeft", "document binding")


@check("L03", SEC, "Turkish interface language", window=True, items=[175],
       notes="Turkish interface language",
       part="with the craft-i18n catalog installed, Preferences lists Türkçe and the menus are Turkish after a restart")
def l03(c):
    start = ui_field(ui_state(c), "language")
    try:
        r, err = c.try_x("app.language", {"lang": "tr"})
        c.ev("app.language tr", r if err is None else err)
        if err is None:
            c.eq(ui_field(ui_state(c), "language"), "tr", "interface language")
            c.shot("turkish-ui")
        else:
            c.expect("unavailable" in err or "catalog" in err, "without the catalog the refusal says so", err)
    finally:
        c.try_x("app.language", {"lang": start or ""})


manual("L04", SEC, "Swedish strings", notes="Swedish: 139 strings",
       reason="translation coverage; switch to Svenska and skim the menus (no completeness tests by rule)")
manual("L05", SEC, "Georgian strings", notes="Georgian: 106 strings",
       reason="translation coverage; switch to ქართული and skim the menus (no completeness tests by rule)")
manual("L06", SEC, "Dialog status lines translated", notes="Dialog status messages use the interface language",
       reason="needs a dialog whose status line shows in another interface language; look at Data Merge's status in German")


# -- right-to-left paragraph tools ------------------------------------------------------

@check("L07", SEC, "Right-to-left text is detected for Arabic and Hebrew", items=[20, 21],
       notes=["Right-to-left paragraph tools", "Paragraph Direction buttons show for Arabic and Hebrew text"],
       part="the Paragraph Direction buttons show in the Control bar, Paragraph panel and Properties for Hebrew and Arabic, not for English")
def l07(c):
    doc1(c)
    for text, want in (("שלום", True), ("مرحبا", True), ("abc", False)):
        f = c.frame(text, rect=(36, 36, 300, 100))
        c.select_text(f["story"], 1)
        c.eq(c.attrs().get("rightToLeftText"), want, f"rightToLeftText for {text}")


@check("L08", SEC, "Type › Insert Special Character › Other inserts LRM and RLM", window=True, items=[22],
       notes="Insert Special Character › Other adds Left-to-Right Mark and Right-to-Left Mark")
def l08(c):
    doc1(c)
    f = c.frame("שלום C++", rect=(36, 36, 300, 100))
    es = menu_entries(c)
    got = {}
    for label, ch in (("Left-to-Right Mark", "‎"), ("Right-to-Left Mark", "‏")):
        e = find_entry(es, ("Type", "Insert Special Character", "Other"), label)
        c.expect(e is not None, f"menu Type › Insert Special Character › Other › {label}", e)
        if not e:
            continue
        c.select_text(f["story"], c.story(f["story"])["length"])
        invoke(c, e)
        settle(0.4)
        got[label] = ch in c.story(f["story"])["text"]
    c.ev("inserted", got)
    c.expect(got and all(got.values()), "both marks are in the story text")


# -- spelling -----------------------------------------------------------------------------

def spell_doc(c):
    doc1(c)
    text = "teh quick brown fox. bonjour mondde"
    f = c.frame(text, rect=(36, 36, 400, 120))
    c.select_text(f["story"], at(text, "bonjour"), ub(text))
    c.x("type.char", {"attrs": {"language": "French"}})
    return f, text


@check("L09", SEC, "Spelling in each text's language; English from the bundled list", items=[23, 25],
       notes=["Spelling check in each text's own language", "English uses the bundled word list"])
def l09(c):
    f, text = spell_doc(c)
    st = {l.get("tag") or l.get("language"): l for l in c.x("spelling.status", {}).get("languages") or []}
    c.ev("spelling.status", st)
    en = next((l for l in st.values() if str(l.get("tag", "")).startswith("en")), None)
    fr = next((l for l in st.values() if str(l.get("tag", "")).startswith("fr")), None)
    c.expect(en and en.get("checked") is True, "English is checked with no dictionary installed", en)
    c.expect(fr is not None, "French is reported as a language of the text", list(st))
    issues = c.x("spelling.check", {"story": f["story"]})
    words = {i.get("word"): i for i in issues or []}
    c.ev("issues", {w: (i.get("language"), i.get("suggestions", [])[:3]) for w, i in words.items()})
    c.expect("teh" in words and words["teh"].get("language") == "en", "teh is marked as English")
    c.expect("bonjour" not in words, "French bonjour is not marked by the English list")
    if fr and not fr.get("checked"):
        c.expect("mondde" not in words, "no French dictionary: French text has no marks")
    elif fr:
        c.expect("mondde" in words and words["mondde"].get("language") == "fr", "mondde is marked as French")


@check("L10", SEC, "A suggestion replaces the misspelling", items=[23],
       notes="Right-click suggestions",
       part="right-click teh in the window: the menu lists the suggestions")
def l10(c):
    f, text = spell_doc(c)
    issues = [i for i in c.x("spelling.check", {"story": f["story"]}) or [] if i.get("word") == "teh"]
    if not issues:
        c.fail("teh is not marked")
    i = issues[0]
    c.expect("the" in (i.get("suggestions") or []), "the is suggested", i.get("suggestions"))
    a = c.x("spelling.at", {"story": f["story"], "at": i["start"] + 1})
    issue = a.get("issue")
    c.expect(isinstance(issue, dict) and issue.get("word") == "teh", "spelling.at finds the same misspelling", a)
    c.x("spelling.change", {"story": f["story"], "start": i["start"], "end": i["end"], "to": "the", "word": "teh"})
    c.expect(c.story(f["story"])["text"].startswith("the quick"), "replaced", c.story(f["story"])["text"][:20])


@check("L11", SEC, "Other languages need a Hunspell dictionary", items=[24],
       notes="Other languages use a Hunspell dictionary",
       part="put fr_FR.aff and fr_FR.dic in the dictionaries settings folder: French is checked and mondde is marked")
def l11(c):
    spell_doc(c)
    st = c.x("spelling.status", {}).get("languages") or []
    fr = next((l for l in st if str(l.get("tag", "")).startswith("fr")), None)
    c.ev("French status", fr)
    c.expect(fr is not None and isinstance(fr.get("checked"), bool), "French reports whether a dictionary is there")


@check("L12", SEC, "Estonian hyphenates", notes="Estonian hyphenation and text language menu entry",
       part="the Character panel's Language menu lists Estonian; the render breaks words between syllables")
def l12(c):
    doc1(c)
    text = "Rahvusvahelistumine majanduskasvuprognoosid kõrgharidusasutused põllumajandusministeerium " * 5
    f = c.frame(text, rect=(36, 36, 160, 600))
    select_all(c, f)
    c.x("type.char", {"attrs": {"language": "Estonian"}})
    lang = (c.attrs().get("chars") or {}).get("language")
    c.eq(lang, "Estonian", "language")
    c.x("type.para", {"attrs": {"hyphenate": True, "align": "leftJustified"}})
    on = c.render("et-hyph-on")
    c.x("type.para", {"attrs": {"hyphenate": False}})
    off = c.render("et-hyph-off")
    c.expect(not c.same_image(on, off), "hyphenation changes the line breaks")


@check("L13", SEC, "IDML keeps alt text and decorative marks", notes="IDML keeps image alt text and decorative-image marks")
def l13(c):
    doc1(c)
    a = c.x("frame.create", {"rect": [36, 36, 100, 100], "content": "unassigned"})["id"]
    b = c.x("frame.create", {"rect": [136, 36, 200, 100], "content": "unassigned"})["id"]
    c.x("object.exportOptions", {"ids": [a], "altText": "RH alt text", "artifact": False})
    c.x("object.exportOptions", {"ids": [b], "artifact": True})

    def options(path):
        with zipfile.ZipFile(path) as z:
            xml = "".join(z.read(n).decode("utf-8", "replace") for n in z.namelist() if n.startswith("Spreads/"))
        return xml.count('CustomAltText="RH alt text"'), xml.count("SourceDecorativeImage")

    p1 = c.out("alt1.idml")
    c.x("file.exportIdml", {"path": p1})
    n1 = options(p1)
    c.ev("alt texts, decorative marks written", n1)
    c.expect(n1[0] == 1 and n1[1] >= 1, "the export writes both")
    c.x("file.openIdml", {"path": p1})
    c.run.opened += 1
    p2 = c.out("alt2.idml")
    c.x("file.exportIdml", {"path": p2})
    n2 = options(p2)
    c.eq(n2, n1, "reopened and exported again: both survive")


# -- right-to-left text ---------------------------------------------------------------------

@check("L14", SEC, "Tracking in right-to-left text", notes="Tracking opens the gap between the intended letters",
       part="look at the render: the gap opens after the first letter in reading order (left of it)")
def l14(c):
    doc1(c)
    r = (36, 36, 400, 120)
    f = c.frame("שלום", rect=r)
    select_all(c, f)
    c.x("type.para", {"attrs": {"direction": "rightToLeft"}})
    c.x("type.char", {"attrs": {"size": 36}})
    a = c.ink("rtl-track0", r)
    c.select_text(f["story"], 0, ub("ש"))
    c.x("type.char", {"attrs": {"tracking": 1000}})
    b = c.ink("rtl-track1000", r)
    c.ev("ink boxes", [a, b])
    c.expect(a and b and (b[2] - b[0]) > (a[2] - a[0]) + 20, "tracking opens a gap")


manual("L15", SEC, "Footnote brackets right to left", notes="Footnote number brackets show in the right direction",
       reason="visual; footnote in a right-to-left paragraph with Document Footnote Options prefix ( and suffix )")
manual("L16", SEC, "RTL paragraph marks in the Story Editor", notes="Paragraph marks stay inside the Story Editor column",
       reason="visual; Story Editor with Show Paragraph Break Marks on a right-to-left story")
manual("L17", SEC, "Ideographic space from the macOS input method", notes="Space types a full-width space on macOS",
       reason="needs the macOS Japanese input method; the control channel bypasses winit, where the bug was")
manual("L18", SEC, "Japanese Inches Decimal name", notes="Inches Decimal unit is named デシマルインチ",
       reason="translated label; Japanese interface, Preferences › Units & Increments")
manual("L19", SEC, "Japanese Fill Frame Proportionally", notes="Fill Frame Proportionally no longer reads as a colour command",
       reason="translated label; Japanese interface, Object › Fitting reads フレーム全体を内容で埋める")
