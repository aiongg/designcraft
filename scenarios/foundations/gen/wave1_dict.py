"""Generates scenarios/foundations/FND-DICT-S*.toml and _setups.DICT.toml.
PR 1 = #4671 head 9df77edf3 (in the rollup). PR 2 = #4680 (head a012ff494 when written, NOT in the rollup): scenarios
(or the halves) that need it carry `needs: #4680` in their comment. Run: python3 gen/wave1_dict.py (from the harness folder)."""
import pathlib
from tomlgen import scenario_text, setup_text

OUT = pathlib.Path(__file__).resolve().parent.parent / "scenarios" / "foundations"
P2 = "needs: #4680 (user dictionaries, install and remove; not in the rollup: the commands don't exist at 9df77edf3)"
DIR = "$out/dicts"


def fold_notes(steps):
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


def write(sid, title, observed, steps, features=None, comment="", setup="dc-doc", **extra):
    steps, tail = fold_notes(steps)
    if tail:
        comment = (comment + "\n" if comment else "") + "\n".join(tail)
    (OUT / f"{sid}.toml").write_text(scenario_text(sid, title, observed, steps, setup=setup, features=features, comment=comment, **extra))


# ---------------------------------------------------------------- setups
def frame(save, rect, text):
    return [
        {"cmd": "frame.create", "params": {"rect": rect, "content": "text", "text": text}, "save": save},
        {"cmd": "text.select", "params": {"story": f"${save}/story", "anchor": 0, "focus": 0}},
    ]


setups = [
    ("dc-doc", [{"cmd": "file.new"}]),
    ("dc-p2", [{"cmd": "file.new"},
               {"expect": {"query": "dictionary.list", "path": "/available", "equals": True}, "note": "verify: the runner host has a settings folder; with `available: false` every PR 2 scenario fails here with a clear message"}]),
]
comment = """Setups of the FND-DICT scenarios. PR 1 #4671 (9df77edf3) is in the rollup; dc-p2 is for the scenarios that need #4680.
Text files for user dictionaries are the app's own exports (`file.exportText` of a story); no binary fixtures are used."""
(OUT / "_setups.DICT.toml").write_text("# " + comment.replace("\n", "\n# ") + "\n\n" + "\n".join(setup_text(n, s) for n, s in setups))

flagged = lambda word, **kw: {"expect": {"query": "spelling.check", "params": {"suggestions": False, **kw.pop("params", {})}, "contains": {"word": word}, **kw}}
accepted = lambda word, **kw: {"expect": {"query": "spelling.check", "params": {"suggestions": False, **kw.pop("params", {})}, "not_contains": {"word": word}, **kw}}
hlist = lambda w: {"expect": {"query": "hyphenation.list", "contains": w}}
pdf = lambda path, **kw: {"expect": {"query": "pdf_text", "params": {"path": path, "page": 1}, **kw}}


def export(path):
    return {"cmd": "file.exportPdf", "params": {"path": path}}


def textfile(save, path, text):
    """A text file of the app's own making (a one-frame story exported as text)."""
    return [
        {"cmd": "frame.create", "params": {"rect": [10, 10, 300, 60], "content": "text", "text": text}, "save": save},
        {"cmd": "file.exportText", "params": {"path": path, "story": f"${save}/story"}},
    ]


# ---------------------------------------------------------------- PR 2 scenarios (full drafts)
write("FND-DICT-S01", "Add to Dictionary writes the default user dictionary; the word is accepted in every document and is not saved in the document", ["ui", "document"], [
    *frame("f", [72, 72, 400, 200], "A Quillfeather here."),
    flagged("Quillfeather"),
    {"cmd": "dictionary.addWord", "params": {"word": "Quillfeather", "language": "en-us"}},
    accepted("Quillfeather"),
    {"expect": {"query": "dictionary.list", "params": {"language": "en-us"}, "path": "/dictionaries/0/isDefault", "equals": True}},
    {"expect": {"query": "dictionary.list", "params": {"language": "en-us"}, "path": "/dictionaries/0/state", "equals": "ok"}},
    {"expect": {"query": "dictionary.list", "params": {"language": "en-us"}, "path": "/dictionaries/0/added", "equals": 1}},
    {"expect": {"query": "spelling.words", "length": 0}, "note": "the document's own list stays empty"},
    {"cmd": "file.new"},
    *frame("g", [72, 72, 400, 200], "A Quillfeather here."),
    accepted("Quillfeather"),
    {"note": "the file <settings>/custom-dictionary.en-us.txt holds the word on its own line"},
    {"expect": {"query": "dictionary.words", "params": {"language": "en-us"}, "contains": "Quillfeather"}},
    {"note": "restart: not scripted (the runner can't restart the app)"},
], features=["LAN-022", "LAN-027"], setup="dc-p2", comment=P2 + ". verify: the document's language is tagged English: USA by default.")

write("FND-DICT-S02", "Manage the list for a language: New, Add, Move, Remove (never deletes a file), duplicates and the implicit default refused", ["ui", "a11y", "document"], [
    *textfile("sh", f"{DIR}/Shared.txt", "alpha"),
    {"cmd": "dictionary.new", "params": {"language": "fr", "path": f"{DIR}/Clients.txt"}, "save": "l1"},
    {"cmd": "dictionary.add", "params": {"language": "fr", "path": f"{DIR}/Shared.txt"}, "save": "l2"},
    {"expect": {"saved": "l2", "path": "/dictionaries", "contains": {"name": "Clients"}}},
    {"expect": {"saved": "l2", "path": "/dictionaries", "contains": {"name": "Shared"}}},
    {"cmd": "dictionary.move", "params": {"language": "fr", "path": f"{DIR}/Shared.txt", "index": 0}, "save": "m1"},
    {"expect": {"saved": "m1", "path": "/dictionaries/0/name", "equals": "Shared"}},
    {"cmd": "dictionary.move", "params": {"language": "fr", "path": f"{DIR}/Shared.txt", "index": 99}, "save": "m2"},
    {"expect": {"query": "dictionary.list", "params": {"language": "fr"}, "path": "/dictionaries/0/name", "not_equals": "Shared"}, "note": "an index past the end clamps: Shared is last"},
    {"cmd": "dictionary.add", "params": {"language": "fr", "path": f"{DIR}/Shared.txt"}, "expect_error": ""},
    {"cmd": "dictionary.new", "params": {"language": "fr", "path": f"{DIR}/Clients.txt"}, "expect_error": ""},
    {"cmd": "dictionary.remove", "params": {"language": "fr", "path": f"{DIR}/Clients.txt"}},
    {"cmd": "dictionary.add", "params": {"language": "fr", "path": f"{DIR}/Clients.txt"}, "note": "the file was kept: it can be added again"},
    {"note": "the implicit default: Remove fails with the spec's text; verify: the default row's path comes from dictionary.list {language: de}"},
    {"cmd": "dictionary.list", "params": {"language": "de"}, "save": "de"},
    {"cmd": "dictionary.remove", "params": {"language": "de", "path": "$de/dictionaries/0/path"}, "expect_error": "Each language keeps at least one user dictionary."},
    {"cmd": "app.dictionaryPreferences"},
    {"expect": {"query": "a11y", "find": {"name": "Changes to the list are saved at once."}, "exists": True}},
    {"expect": {"query": "a11y", "find": {"role": "ListItem", "name_contains": "Shared"}, "exists": True}},
    {"key": "Escape"},
    {"expect": {"query": "dictionary.list", "params": {"language": "fr"}, "path": "/dictionaries", "contains": {"name": "Shared"}}, "note": "changes remain after Cancel"},
    {"screenshot": "not scripted: Alt+Up / Alt+Down and drag on a row, and the live-region texts 'Clients moved to position 2' and 'Clients removed from the list' (verify with `announcements` after pressing the keys)"},
], features=["LAN-027"], setup="dc-p2", comment=P2 + ". verify: the Preferences dialog's row names `<name>, <state>`; file.exportText writes the story text as given.")

write("FND-DICT-S03", "Language chain and the All Languages scope: dialect runs read the dialect, language and * dictionaries; a language run does not read its dialects", ["document"], [
    {"note": "English stands in for French (a French spelling dictionary may not be installed): keys en = fr, en-gb = fr-ca, * = all"},
    *textfile("t", f"{DIR}/x.txt", "x"),
    {"cmd": "dictionary.new", "params": {"language": "en", "path": f"{DIR}/en.txt"}},
    {"cmd": "dictionary.new", "params": {"language": "en-gb", "path": f"{DIR}/en-gb.txt"}},
    {"cmd": "dictionary.new", "params": {"language": "*", "path": f"{DIR}/all.txt"}},
    {"cmd": "dictionary.addWord", "params": {"word": "zqenw", "language": "en", "dictionary": f"{DIR}/en.txt"}},
    {"cmd": "dictionary.addWord", "params": {"word": "zqgbw", "language": "en-gb", "dictionary": f"{DIR}/en-gb.txt"}},
    {"cmd": "dictionary.addWord", "params": {"word": "zqallw", "language": "*", "dictionary": f"{DIR}/all.txt"}},
    *frame("gb", [20, 20, 300, 60], "zqenw zqgbw zqallw"),
    {"cmd": "type.char", "params": {"attrs": {"language": "English: UK"}}, "note": "verify: the run is tagged by selecting the whole story first"},
    *frame("us", [20, 100, 300, 140], "zqenw zqgbw zqallw"),
    {"cmd": "type.char", "params": {"attrs": {"language": "English: USA"}}},
    {"expect": {"query": "spelling.check", "params": {"story": "$gb/story", "suggestions": False}, "length": 0}, "note": "en-gb run: en-gb, en and * words are all accepted"},
    {"expect": {"query": "spelling.check", "params": {"story": "$us/story", "suggestions": False}, "contains": {"word": "zqgbw"}}, "note": "en-us run: not the en-gb word"},
    {"expect": {"query": "spelling.check", "params": {"story": "$us/story", "suggestions": False}, "not_contains": {"word": "zqenw"}}},
    {"expect": {"query": "spelling.check", "params": {"story": "$us/story", "suggestions": False}, "not_contains": {"word": "zqallw"}}},
    {"expect": {"query": "dictionary.words", "params": {"language": "en-gb", "list": "added"}, "contains": "zqgbw"}},
    {"expect": {"query": "spelling.status", "path": "/languages/0/userDictionaries", "exists": True}, "note": "verify: spelling.status reports userDictionaries for each key"},
], features=["LAN-018", "LAN-022"], setup="dc-p2", comment=P2 + ". The spec uses fr, fr-ca; the stand-in keeps the box from depending on an installed French dictionary. verify: language names `English: UK` and `English: USA`.")

# ---------------------------------------------------------------- S04 (PR 1 document half, PR 2 half)
write("FND-DICT-S04", "A removed word is flagged and never suggested; adding it again clears the flag; Undo restores the document list (document lists)", ["document", "ui"], [
    *frame("f", [72, 72, 400, 200], "which wich"),
    {"expect": {"query": "spelling.check", "params": {"suggestions": True}, "contains": {"word": "wich"}}},
    {"expect": {"query": "spelling.check", "path": "/0/suggestions", "contains": "which"}, "note": "verify: the first finding is wich and its suggestions hold which"},
    accepted("which"),
    {"cmd": "spelling.setWords", "params": {"list": "removed", "words": ["which"]}},
    flagged("which"),
    {"expect": {"query": "spelling.check", "params": {"suggestions": True}, "path": "/1/suggestions", "not_contains": "which"}, "note": "never among suggestions; verify: the second finding is wich"},
    {"expect": {"query": "spelling.words", "params": {"list": "removed"}, "contains": "which"}},
    {"cmd": "spelling.addWord", "params": {"word": "which"}},
    accepted("which"),
    {"expect": {"query": "spelling.words", "params": {"list": "removed"}, "length": 0}, "note": "adding a word takes it off the removed list"},
    {"cmd": "spelling.setWords", "params": {"list": "removed", "words": ["which"]}},
    {"cmd": "edit.undo"},
    {"expect": {"query": "spelling.words", "params": {"list": "removed"}, "length": 0}, "note": "one Undo restores the document list"},
    {"cmd": "spelling.setWords", "params": {"list": "removed", "words": ["two words"]}, "expect_error": "isn't a single word of at most 64 letters"},
    {"cmd": "spelling.addWord", "params": {"word": "x" * 65}, "expect_error": "isn't a single word of at most 64 letters"},
], features=["LAN-018"], comment="PR 1 (#4671): the document's removed list. The user dictionary's own removed list (`dictionary.addWord {list: removed}`, the sibling <stem>.removed.txt) is S04b.")

write("FND-DICT-S04b", "A user dictionary's removed words: a sibling .removed.txt, adding takes it off the removed list, a document-removed word wins over a user-dictionary add", ["document", "ui"], [
    *frame("f", [72, 72, 400, 200], "which"),
    {"cmd": "dictionary.new", "params": {"language": "en-us", "path": f"{DIR}/en.txt"}},
    {"cmd": "dictionary.addWord", "params": {"word": "which", "language": "en-us", "list": "removed", "dictionary": f"{DIR}/en.txt"}},
    flagged("which"),
    {"expect": {"query": "dictionary.words", "params": {"language": "en-us", "dictionary": f"{DIR}/en.txt", "list": "removed"}, "contains": "which"}},
    {"expect": {"query": "dictionary.words", "params": {"language": "en-us", "dictionary": f"{DIR}/en.txt", "list": "added"}, "not_contains": "which"}, "note": "the main file's format is unchanged: removed words are in <stem>.removed.txt"},
    {"cmd": "dictionary.addWord", "params": {"word": "which", "language": "en-us", "dictionary": f"{DIR}/en.txt"}},
    accepted("which"),
    {"expect": {"query": "dictionary.words", "params": {"language": "en-us", "dictionary": f"{DIR}/en.txt", "list": "removed"}, "not_contains": "which"}},
    {"cmd": "spelling.setWords", "params": {"list": "removed", "words": ["which"]}},
    flagged("which"),
    {"note": "the document decides first: flagged though the user dictionary adds it"},
    {"cmd": "dictionary.addWord", "params": {"word": "two words", "language": "en-us"}, "expect_error": "isn't a single word of at most 64 letters"},
], features=["LAN-018"], setup="dc-p2", comment=P2)

# ---------------------------------------------------------------- S05
write("FND-DICT-S05", "Ignore All is for the session only: the word is accepted until the app closes and is not saved in the document", ["document"], [
    *frame("f", [72, 72, 400, 200], "A Xzqvb word."),
    flagged("Xzqvb"),
    {"cmd": "spelling.ignoreWord", "params": {"word": "Xzqvb"}},
    accepted("Xzqvb"),
    {"expect": {"query": "spelling.words", "length": 0}, "note": "nothing is saved in the document"},
    {"cmd": "spelling.setWords", "params": {"list": "removed", "words": ["Xzqvb"]}},
    flagged("Xzqvb"),
    {"note": "a removed word of the document beats Ignore All; restart (ignored words gone): not scripted"},
], features=["LAN-018"], comment="PR 1: Ignore All with no language. Per-language ignore, ignoredWords and unignoreWord are S05b.")

write("FND-DICT-S05b", "Ignored words are per language and can be taken back", ["document"], [
    *frame("de", [20, 20, 300, 60], "Xzqvb"),
    {"cmd": "type.char", "params": {"attrs": {"language": "German"}}},
    *frame("en", [20, 100, 300, 140], "Xzqvb"),
    {"cmd": "spelling.ignoreWord", "params": {"word": "Xzqvb", "language": "de"}},
    {"expect": {"query": "spelling.check", "params": {"story": "$de/story", "suggestions": False}, "length": 0}, "note": "verify: German has a dictionary or the run is unchecked (then also length 0)"},
    {"expect": {"query": "spelling.check", "params": {"story": "$en/story", "suggestions": False}, "contains": {"word": "Xzqvb"}}},
    {"expect": {"query": "spelling.ignoredWords", "params": {"language": "de"}, "contains": "xzqvb"}, "note": "verify: the command's name and case (the spec names spelling.ignoredWords)"},
    {"cmd": "spelling.unignoreWord", "params": {"word": "Xzqvb", "language": "de"}},
    {"expect": {"query": "spelling.ignoredWords", "params": {"language": "de"}, "length": 0}},
    {"cmd": "spelling.ignoreWord", "params": {"word": "Xzqvb"}, "note": "no language: All Languages"},
    {"expect": {"query": "spelling.check", "params": {"story": "$en/story", "suggestions": False}, "length": 0}},
], features=["LAN-018"], setup="dc-p2", comment=P2 + ". The whole file is PR 2's per-language form of the command.")

# ---------------------------------------------------------------- S06 / S07
LONG = "extraordinarily"
NARROW = [72, 72, 122, 400]
write("FND-DICT-S06", "Tilde ranks and the literal tilde: entries are stored as typed; a no-tilde word is never hyphenated; a ranked entry breaks only at its tildes", ["render", "document"], [
    *frame("f", NARROW, f"{LONG} {LONG} {LONG}"),
    {"cmd": "type.para", "params": {"hyphenate": True, "hyphLastWord": True, "hyphMinWord": 5}},
    {"cmd": "hyphenation.addException", "params": {"word": LONG}},
    hlist("~extraordinarily"),
    export("$out/s06-never.pdf"),
    pdf("$out/s06-never.pdf", not_contains="-"),
    {"note": "a leading ~ and a no-tilde entry are never hyphenated; a ranked entry replaces it and breaks only at its tildes"},
    {"cmd": "hyphenation.addException", "params": {"word": "ex~tra~~ordi~~~nar~ily"}},
    hlist("ex~tra~~ordi~~~nar~ily"),
    export("$out/s06-ranked.pdf"),
    pdf("$out/s06-ranked.pdf", contains="-"),
    *[pdf("$out/s06-ranked.pdf", not_contains=c) for c in ("extr-", "extrao-", "extraor-", "extraord-", "extraordin-", "extraordina-", "extraordinar-", "extraordinari-")],
    {"cmd": "hyphenation.addException", "params": {"word": "a\\~b~c"}},
    hlist("a\\~b~c"),
    {"cmd": "hyphenation.addException", "params": {"word": "~never"}},
    hlist("~never"),
    {"cmd": "hyphenation.addException", "params": {"word": "plain"}},
    hlist("~plain"),
    {"cmd": "hyphenation.addException", "params": {"word": "x~"}, "note": "an entry ending in a tilde is stored as given (verify: accepted or refused with a message)"},
    {"cmd": "type.para", "params": {"composer": "singleLine"}},
    export("$out/s06-single.pdf"),
    pdf("$out/s06-single.pdf", contains="-"),
    {"screenshot": "the ranked exception in a narrow column"},
    {"person": "rank order at line ends: widen the frame step by step (68, 80, 95 pt) and look which break each width takes: rank 1 `ex-`/`extra-` before rank 2 `extraordi-` before rank 3 `extraordinar-`; no script can judge 'otherwise comparable line quality'"},
], features=["LAN-024"], comment="PR 1. Observed through the exported PDF text (pdf_text needs poppler's pdftotext). verify: the 50 pt column is narrower than the word at the default font, `hyphMinWord` and `composer` (`singleLine`) are type.para keys, a hyphen only appears where a word breaks, and the page's text is one frame.")

write("FND-DICT-S07", "Exceptions obey the paragraph's hyphenation limits: minimum word length, letters after the first and before the last, capitalised words", ["render"], [
    *frame("a", [72, 72, 112, 400], "abcdefgh uvwxyz abcdefgh"),
    {"cmd": "type.para", "params": {"hyphenate": True, "hyphLastWord": True, "hyphMinWord": 8, "hyphAfterFirst": 3, "hyphBeforeLast": 3, "hyphCapitalized": False}},
    *frame("b", [200, 72, 240, 400], "Capitalword Capitalword"),
    {"cmd": "type.para", "params": {"hyphenate": True, "hyphLastWord": True, "hyphMinWord": 8, "hyphAfterFirst": 3, "hyphBeforeLast": 3, "hyphCapitalized": False}},
    {"cmd": "hyphenation.addException", "params": {"word": "a~bcd~efgh"}},
    {"cmd": "hyphenation.addException", "params": {"word": "uv~wx~yz"}},
    {"cmd": "hyphenation.addException", "params": {"word": "Ca~pital~word"}},
    export("$out/s07.pdf"),
    pdf("$out/s07.pdf", contains="abcd-"),
    pdf("$out/s07.pdf", not_contains="a-"),
    pdf("$out/s07.pdf", not_contains="uv-"),
    pdf("$out/s07.pdf", not_contains="uvwx-"),
    pdf("$out/s07.pdf", not_contains="Ca-"),
    pdf("$out/s07.pdf", not_contains="Capital-"),
    {"screenshot": "limits applied to the exception points"},
], features=["LAN-024"], comment="PR 1. verify: paragraph keys hyphMinWord, hyphAfterFirst, hyphBeforeLast, hyphCapitalized (camelCase of hyph_min_word ...); the 40 pt columns are narrower than every word, so a word breaks at an allowed point or overflows.")

# ---------------------------------------------------------------- S08
write("FND-DICT-S08", "Hyphenate preview: the field fills with ~ at the breaks composition would use; a short word comes back plain with source none", ["ui", "document"], [
    {"cmd": "dictionary.hyphenate", "params": {"word": LONG}, "save": "h1"},
    {"expect": {"saved": "h1", "path": "/word", "contains": "~"}},
    {"expect": {"saved": "h1", "path": "/source", "not_equals": "none"}, "note": "verify: installed, patterns, dictionary or heuristic; English has bundled patterns"},
    {"cmd": "dictionary.hyphenate", "params": {"word": "cat"}, "save": "h2"},
    {"expect": {"saved": "h2", "path": "/source", "equals": "none"}},
    {"expect": {"saved": "h2", "path": "/word", "equals": "cat"}},
    {"menu": "Edit › Spelling › User Dictionary…"},
    {"dialog_set": {"field": "word", "value": LONG}},
    {"click_label": {"role": "Button", "name": "Hyphenate"}},
    {"expect": {"query": "ui.inspect", "path": "/dialog/fields/word", "contains": "~"}, "note": "verify: ui.inspect exposes the draft"},
    {"expect": {"query": "a11y", "find": {"name_contains": "~~ marks a second-choice break"}, "exists": True}, "note": "the help line"},
    {"screenshot": "User Dictionary after Hyphenate"},
    {"note": "a German word with an installed hyph_de.dic (source installed): S15 (needs #4680)"},
], features=["LAN-024"], comment="PR 1. The `installed` source needs installed files (#4680, S15).")

# ---------------------------------------------------------------- S09
write("FND-DICT-S09", "Compose Using: default both, one undo step, saved only when not both; the control is disabled with no document", ["document", "ui"], [
    {"expect": {"query": "document.preferences", "path": "/composeUsing", "equals": "both"}},
    *frame("f", NARROW, f"{LONG} {LONG}"),
    {"cmd": "type.para", "params": {"hyphenate": True, "hyphLastWord": True}},
    {"cmd": "hyphenation.addException", "params": {"word": "exam~ple"}},
    {"cmd": "document.preferences", "params": {"composeUsing": "document"}},
    {"expect": {"query": "document.preferences", "path": "/composeUsing", "equals": "document"}},
    {"cmd": "edit.undo"},
    {"expect": {"query": "document.preferences", "path": "/composeUsing", "equals": "both"}, "note": "one undo step"},
    {"cmd": "app.preferences"},
    {"dialog_set": {"field": "section", "value": "dictionary"}},
    {"expect": {"query": "a11y", "find": {"name_contains": "Compose Using"}, "exists": True}},
    {"dialog_set": {"field": "composeUsing", "value": "document"}},
    {"dialog_confirm": True},
    {"expect": {"query": "document.preferences", "path": "/composeUsing", "equals": "document"}},
    {"cmd": "file.saveAs", "params": {"path": "$out/s09-doc.designcraft"}},
    {"expect": {"query": "zip_entry", "params": {"path": "$out/s09-doc.designcraft", "entry": "document.json"}, "contains": "composeUsing"}, "note": "verify: the saved JSON is the entry document.json"},
    {"cmd": "document.preferences", "params": {"composeUsing": "both"}},
    {"cmd": "file.saveAs", "params": {"path": "$out/s09-both.designcraft"}},
    {"expect": {"query": "zip_entry", "params": {"path": "$out/s09-both.designcraft", "entry": "document.json"}, "not_contains": "composeUsing"}, "note": "omitted when both"},
    {"cmd": "file.close", "params": {"discard": True}},
    {"cmd": "app.preferences"},
    {"dialog_set": {"field": "section", "value": "dictionary"}},
    {"expect": {"query": "a11y", "find": {"name": "Open a document to choose its word list"}, "exists": True}},
    {"key": "Escape"},
], features=["LAN-028"], comment="PR 1. The choice made visible: with user dictionaries loaded, User Dictionary alone, Document alone and both compose differently: S09b (needs #4680). In this build the dialog offers Document and 'User Dictionary and Document' (User Dictionary only when the document already has it). verify: file.close {discard}.")

write("FND-DICT-S09b", "Compose Using with a user dictionary entry: Document, User Dictionary, both (document wins)", ["render", "document", "ui"], [
    *frame("f", NARROW, f"example example example"),
    {"cmd": "type.para", "params": {"hyphenate": True, "hyphLastWord": True}},
    {"cmd": "dictionary.addWord", "params": {"word": "ex~am~ple", "language": "*"}},
    {"cmd": "hyphenation.addException", "params": {"word": "exam~ple"}},
    {"cmd": "document.preferences", "params": {"composeUsing": "document"}},
    export("$out/s09b-doc.pdf"),
    pdf("$out/s09b-doc.pdf", contains="exam-"),
    pdf("$out/s09b-doc.pdf", not_contains="ex-"),
    {"cmd": "document.preferences", "params": {"composeUsing": "userDictionary"}},
    export("$out/s09b-user.pdf"),
    pdf("$out/s09b-user.pdf", contains="ex-"),
    pdf("$out/s09b-user.pdf", not_contains="exam-"),
    {"cmd": "document.preferences", "params": {"composeUsing": "both"}},
    export("$out/s09b-both.pdf"),
    pdf("$out/s09b-both.pdf", contains="exam-"),
    pdf("$out/s09b-both.pdf", not_contains="ex-"),
    {"cmd": "edit.undo"},
    {"expect": {"query": "document.preferences", "path": "/composeUsing", "equals": "userDictionary"}},
], features=["LAN-028"], setup="dc-p2", comment=P2 + ". verify: 'example' in a 50 pt column breaks at one of its entry's points; `ex-` also matches inside other words only if the text had them.")

# ---------------------------------------------------------------- S10 / S11
write("FND-DICT-S10", "Merge User Dictionary into Document: counts, the document wins, * merges first, one undo step; the Save-time setting adds no undo step", ["document"], [
    {"cmd": "dictionary.new", "params": {"language": "*", "path": f"{DIR}/all.txt"}},
    {"cmd": "dictionary.new", "params": {"language": "fr", "path": f"{DIR}/fr.txt"}},
    {"cmd": "dictionary.addWord", "params": {"word": "zqmerge", "language": "*", "dictionary": f"{DIR}/all.txt"}},
    {"cmd": "dictionary.addWord", "params": {"word": "which", "language": "fr", "list": "removed", "dictionary": f"{DIR}/fr.txt"}},
    {"cmd": "dictionary.addWord", "params": {"word": "ex~am~ple", "language": "fr", "dictionary": f"{DIR}/fr.txt"}},
    {"cmd": "file.new"},
    {"cmd": "hyphenation.addException", "params": {"word": "exam~ple"}, "note": "the document's own entry wins the conflict"},
    {"cmd": "dictionary.mergeIntoDocument", "save": "m"},
    {"expect": {"saved": "m", "path": "/added", "equals": 1}},
    {"expect": {"saved": "m", "path": "/removed", "equals": 1}},
    {"expect": {"saved": "m", "path": "/exceptions", "equals": 0}, "note": "the conflicting exception is not copied; verify the count's meaning"},
    {"expect": {"query": "spelling.words", "contains": "zqmerge"}},
    hlist("exam~ple"),
    {"cmd": "edit.undo"},
    {"expect": {"query": "spelling.words", "length": 0}},
    {"cmd": "dictionary.settings", "params": {"mergeIntoDocument": True}},
    {"cmd": "file.saveAs", "params": {"path": "$out/s10.designcraft"}},
    {"expect": {"query": "spelling.words", "contains": "zqmerge"}, "note": "Save merged first"},
    {"cmd": "dictionary.settings", "params": {"mergeIntoDocument": False}},
], features=["LAN-028"], setup="dc-p2", comment=P2 + ". The Package route is not repeated here (verify by hand). verify: whether the save-time merge adds an undo step is read from the history with document.inspect canUndo before and after.")

write("FND-DICT-S11", "Word list choice on open: only a file with conflicting breaks asks; each button sets composeUsing; Keep Both is the default; headless open reports wordListConflicts", ["ui", "a11y", "document"], [
    {"cmd": "dictionary.addWord", "params": {"word": "exam~ple", "language": "*"}},
    {"cmd": "file.new"},
    {"cmd": "hyphenation.addException", "params": {"word": "ex~ample"}},
    {"cmd": "file.saveAs", "params": {"path": "$out/s11-conflict.designcraft"}},
    {"cmd": "file.new"},
    {"cmd": "file.saveAs", "params": {"path": "$out/s11-plain.designcraft"}},
    {"cmd": "file.open", "params": {"path": "$out/s11-conflict.designcraft"}, "save": "o1"},
    {"expect": {"saved": "o1", "path": "/wordListConflicts", "equals": 1}, "note": "headless open shows nothing and returns the count"},
    {"cmd": "file.open", "params": {"path": "$out/s11-plain.designcraft"}, "save": "o2"},
    {"expect": {"saved": "o2", "path": "/wordListConflicts", "equals": 0}},
    {"cmd": "app.open", "params": {"path": "$out/s11-conflict.designcraft"}},
    {"expect": {"query": "a11y", "find": {"name_contains": "hyphenate 1 words differently"}, "exists": True}, "note": "verify: the dialog text"},
    {"expect": {"query": "a11y", "find": {"role": "Button", "name": "Keep Both (Document First)"}, "path": "/focused", "equals": True}},
    {"click_label": {"role": "Button", "name": "Document Word List"}},
    {"expect": {"query": "document.preferences", "path": "/composeUsing", "equals": "document"}},
    {"cmd": "edit.undo"},
    {"expect": {"query": "document.preferences", "path": "/composeUsing", "equals": "both"}, "note": "one undo step"},
    {"note": "User Dictionary Word List and Escape (= Keep Both): the same pattern on a fresh open of the file"},
], features=["LAN-029"], setup="dc-p2", comment=P2 + ". verify: `app.open` goes through the window's open path that shows the choice dialog; dialog and button names.")

# ---------------------------------------------------------------- S12-S16
FSD = "needs a runner action that moves or removes a file, and for S12 an app restart on a settings folder (proposed: fs.move {from, to}, fs.remove {path}, restart {config}); no control method does either"
write("FND-DICT-S12", "Missing dictionary marker, alert and relink", ["ui", "a11y", "document"], [
    *textfile("a", f"{DIR}/Lost1.txt", "alpha"), *textfile("b", f"{DIR}/Lost2.txt", "beta"),
    {"cmd": "dictionary.add", "params": {"language": "en-us", "path": f"{DIR}/Lost1.txt"}},
    {"cmd": "dictionary.add", "params": {"language": "en-us", "path": f"{DIR}/Lost2.txt"}},
    {"request": {"method": "fs.move", "params": {"from": f"{DIR}/Lost1.txt", "to": f"{DIR}/Found1.txt"}}},
    {"request": {"method": "fs.remove", "params": {"path": f"{DIR}/Lost2.txt"}}},
    {"expect": {"query": "dictionary.list", "params": {"language": "en-us"}, "path": "/dictionaries", "contains": {"state": "missing"}}},
    {"cmd": "dictionary.relink", "params": {"language": "en-us", "path": f"{DIR}/Lost1.txt", "to": f"{DIR}/Found1.txt"}},
    {"cmd": "dictionary.relink", "params": {"language": "en-us", "path": f"{DIR}/Lost2.txt", "to": f"{DIR}/nothing.txt"}, "expect_error": ""},
    {"cmd": "dictionary.remove", "params": {"language": "en-us", "path": f"{DIR}/Lost2.txt"}},
    {"cmd": "app.dictionaryPreferences"},
    {"expect": {"query": "a11y", "find": {"role": "ListItem", "name_contains": "missing"}, "exists": True}},
], features=["LAN-035", "LAN-036"], not_scriptable=FSD, comment=P2)

write("FND-DICT-S13", "Shared locked dictionaries: a lock file, a second session reads but cannot edit; a read-only file is used, not edited", ["ui", "document"], [
    {"cmd": "dictionary.new", "params": {"language": "en-us", "path": f"{DIR}/shared.txt"}},
    {"expect": {"query": "dictionary.list", "params": {"language": "en-us"}, "path": "/dictionaries", "contains": {"state": "locked"}}},
], features=["LAN-034"], not_scriptable="needs two app instances on one settings folder (or a held <file>.lock written by another process) and a read-only file; the runner hosts one app and has no file-permission action (proposed: a second host `host = \"b\"` and fs.chmod)", comment=P2)

write("FND-DICT-S14", "Corrupt, unsupported and oversized files: the binary file is refused with the export-as-text message", ["ui", "document"], [
    {"cmd": "file.exportPng", "params": {"path": f"{DIR}/binary.txt", "ppi": 72}, "note": "a binary file (the app's own PNG) named like a dictionary"},
    {"cmd": "dictionary.add", "params": {"language": "en-us", "path": f"{DIR}/binary.txt"}, "expect_error": "isn't a text file"},
    {"note": "the spec's text is 'This dictionary format can't be read. Export its words as a text file and add that file.' for the reference application's binary dictionary (a signature check); a PNG is refused as 'not a text file' (verify the exact text)"},
    {"expect": {"query": "dictionary.list", "params": {"language": "en-us"}, "path": "/dictionaries", "not_contains": {"name": "binary"}}},
], features=["LAN-027"], setup="dc-p2", comment=P2 + ". Not scripted: a user-dictionaries.json that isn't valid JSON (startup), a file over the word or byte caps (needs a large text fixture: a fixture writer for generated bytes).")

write("FND-DICT-S15", "Install dictionary and hyphenation files: flat copy, repeat refused, replace, a lone .dic refused, English and unmatched-stem warnings", ["ui", "document", "render"], [
    *textfile("a1", f"{DIR}/de_CH.aff", "SET UTF-8"),
    *textfile("a2", f"{DIR}/de_CH.dic", "1\nzqwort"),
    *textfile("a3", f"{DIR}/hyph_de_CH.dic", "UTF-8\n.ab1c"),
    *textfile("a4", f"{DIR}/lone.dic", "1\nword"),
    *textfile("a5", f"{DIR}/hyph_en_US.dic", "UTF-8\n.ab1c"),
    *textfile("a6", f"{DIR}/zz_zz.dic", "1\nword"), *textfile("a7", f"{DIR}/zz_zz.aff", "SET UTF-8"),
    {"cmd": "dictionary.install", "params": {"paths": [f"{DIR}/de_CH.aff", f"{DIR}/de_CH.dic"]}, "save": "i1"},
    {"expect": {"saved": "i1", "path": "/installed", "contains": {"kind": "spelling"}}},
    {"cmd": "dictionary.install", "params": {"paths": [f"{DIR}/hyph_de_CH.dic"]}, "save": "i2"},
    {"expect": {"saved": "i2", "path": "/installed", "contains": {"kind": "hyphenation"}}},
    {"cmd": "dictionary.install", "params": {"paths": [f"{DIR}/de_CH.aff", f"{DIR}/de_CH.dic"]}, "expect_error": "is already installed"},
    {"cmd": "dictionary.install", "params": {"paths": [f"{DIR}/de_CH.aff", f"{DIR}/de_CH.dic"], "replace": True}, "save": "i3"},
    {"expect": {"saved": "i3", "path": "/installed", "length": 2}},
    {"cmd": "dictionary.install", "params": {"paths": [f"{DIR}/lone.dic"]}, "expect_error": ""},
    {"cmd": "dictionary.install", "params": {"paths": [f"{DIR}/hyph_en_US.dic"]}, "save": "i4"},
    {"expect": {"saved": "i4", "path": "/warnings", "contains": "English keeps its bundled hyphenation dictionary."}},
    {"cmd": "dictionary.install", "params": {"paths": [f"{DIR}/zz_zz.aff", f"{DIR}/zz_zz.dic"]}, "save": "i5"},
    {"expect": {"saved": "i5", "path": "/warnings/0", "contains": "No language uses"}},
    {"expect": {"query": "dictionary.installed", "path": "/languages", "contains": {"language": "de-CH"}}, "note": "verify: the language key spelling"},
    {"note": "not scripted: a .zip with a README and a folder entry, `../x.dic`, an archive over 256 MiB or 64 entries (needs a binary archive fixture writer); the confirmation text and the live region '3 files installed' (read announcements after the Install… dialog)"},
], features=["LAN-020", "LAN-021"], setup="dc-p2", comment=P2 + ". The files are text written by the app; whether Hunspell-style minimal files install without a load error is verify.")

write("FND-DICT-S16", "Remove an installed dictionary: the file and its partner leave; a pack or system dictionary is refused", ["ui", "document"], [
    *textfile("a1", f"{DIR}/de_CH.aff", "SET UTF-8"), *textfile("a2", f"{DIR}/de_CH.dic", "1\nzqwort"),
    {"cmd": "dictionary.install", "params": {"paths": [f"{DIR}/de_CH.aff", f"{DIR}/de_CH.dic"]}},
    {"cmd": "dictionary.uninstall", "params": {"file": "de_CH.dic"}, "save": "u"},
    {"expect": {"saved": "u", "path": "/removed", "length": 2}, "note": "the .dic and its .aff partner"},
    {"expect": {"query": "dictionary.installed", "path": "/languages", "not_contains": {"language": "de-CH"}}},
    {"cmd": "dictionary.uninstall", "params": {"file": "en_US.dic"}, "expect_error": "remove it there", "note": "verify: the system or app dictionary's file name; the message is 'This dictionary comes from <source>; remove it there.'"},
], features=["LAN-021"], setup="dc-p2", comment=P2)

# ---------------------------------------------------------------- S17 / S18 / S19 / S20
write("FND-DICT-S17", "Spelling decision order (document lists, ignored words, tilde-stripped exceptions)", ["document"], [
    *frame("f", [72, 72, 400, 200], "Zorp Quilx Xzqvb Blorft"),
    {"cmd": "spelling.setWords", "params": {"list": "removed", "words": ["Zorp"]}},
    {"cmd": "spelling.setWords", "params": {"list": "added", "words": ["Quilx"]}},
    {"cmd": "spelling.ignoreWord", "params": {"word": "Xzqvb"}},
    {"cmd": "spelling.ignoreWord", "params": {"word": "Zorp"}},
    {"cmd": "hyphenation.addException", "params": {"word": "blor~ft"}},
    flagged("Zorp"),
    accepted("Quilx"),
    accepted("Xzqvb"),
    accepted("Blorft"),
    {"note": "the document's removed list beats Ignore All (Zorp is flagged); an ignored word is accepted only when no list decided; a tilde-stripped exception counts as an added word; the user dictionaries' place in the order is S17b"},
], features=["LAN-018"], comment="PR 1: the document's lists only.")

write("FND-DICT-S17b", "Spelling decision order with user dictionaries: the document first, then the language's, then All Languages", ["document"], [
    *frame("f", [72, 72, 400, 200], "Zorp Wunk"),
    {"cmd": "dictionary.addWord", "params": {"word": "Zorp", "language": "*"}},
    {"cmd": "dictionary.addWord", "params": {"word": "Wunk", "language": "en-us", "list": "removed"}},
    {"cmd": "spelling.setWords", "params": {"list": "removed", "words": ["Zorp"]}},
    {"cmd": "spelling.addWord", "params": {"word": "Wunk"}},
    flagged("Zorp"),
    accepted("Wunk"),
], features=["LAN-018"], setup="dc-p2", comment=P2)

write("FND-DICT-S18", "Save and reopen: removed words and composeUsing are kept (omitted when both); IDML losses count them; an old file needs a previous-version fixture", ["document", "export"], [
    *frame("f", [72, 72, 400, 200], "which wich"),
    {"cmd": "spelling.setWords", "params": {"list": "removed", "words": ["which"]}},
    {"cmd": "document.preferences", "params": {"composeUsing": "document"}},
    {"expect": {"query": "file.idmlLosses", "path": "/removedWords", "equals": 1}},
    {"expect": {"query": "file.idmlLosses", "path": "/composeUsing", "equals": True}},
    {"cmd": "file.saveAs", "params": {"path": "$out/s18.designcraft"}},
    {"expect": {"query": "zip_entry", "params": {"path": "$out/s18.designcraft", "entry": "document.json"}, "contains": "removedWords"}, "note": "verify: the entry name; no format version bump (the file's version field is unchanged from an older save)"},
    {"cmd": "file.close"},
    {"cmd": "file.open", "params": {"path": "$out/s18.designcraft"}},
    {"expect": {"query": "spelling.words", "params": {"list": "removed"}, "contains": "which"}},
    {"expect": {"query": "document.preferences", "path": "/composeUsing", "equals": "document"}},
    {"cmd": "file.saveAs", "params": {"path": "$out/s18.idml", "allowLoss": True}, "note": "an IDML save drops removed words without error"},
    {"expect": {"query": "file.idmlLosses", "path": "/hyphenationExceptions", "equals": 0}},
    {"note": "not scripted: an old document with userWords and exceptions saved before this package (needs a previous-version file), and a new file opened in an older build"},
], features=[], comment="PR 1. verify: file.saveAs {allowLoss} for an .idml path; the entry name of the saved JSON.")

write("FND-DICT-S19", "No settings folder and headless reach", ["ui", "document"], [
    {"cmd": "dictionary.list", "save": "l"},
    {"expect": {"saved": "l", "path": "/available", "equals": False}},
    {"cmd": "dictionary.new", "params": {"language": "fr", "path": f"{DIR}/x.txt"}, "expect_error": "User dictionaries need a settings folder; words can still be added to the document."},
], features=[], not_scriptable="needs a host started with DESIGNCRAFT_NO_PREFS (or the web build) and an MCP session with automation roots; the runner hosts one app with one environment (proposed: a host option `env = { DESIGNCRAFT_NO_PREFS = 1 }` and `roots`)", comment=P2)

write("FND-DICT-S20", "Preferences page accessibility: rows are list items named '<name>, <state>' with the path as description; state is icon plus word", ["a11y", "person"], [
    *textfile("a", f"{DIR}/Clients.txt", "alpha"),
    {"cmd": "dictionary.add", "params": {"language": "en-us", "path": f"{DIR}/Clients.txt"}},
    {"cmd": "app.dictionaryPreferences"},
    {"expect": {"query": "a11y", "find": {"role": "ListItem", "name": "Clients, ok"}, "path": "/description", "contains": "Clients.txt"}, "note": "verify: the row's name and description wording"},
    {"expect": {"query": "a11y", "find": {"role": "ListItem", "name_contains": "Clients"}, "exists": True}},
    {"key": "Tab", "repeat": 3},
    {"screenshot": "Dictionary page with focus after three Tabs"},
    {"person": "keyboard order with no trap; state shown by icon and word, contrast; a real screen reader's speech of the rows and announcements"},
], features=["LAN-027"], setup="dc-p2", comment=P2)

print("wrote", sorted(p.name for p in OUT.glob("FND-DICT-*.toml")))
