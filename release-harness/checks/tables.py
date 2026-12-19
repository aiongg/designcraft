"""Tables section.

Geometry comes from table.goToRow (rowBounds in spread points; null when the row is overset)
and table.get (columns, rows, cells with text, style and fill). Alternating fills are drawn,
not stored on cells, so they are read from page renders. Documents are single pages
(facingPages false) so spread and page coordinates agree.
"""

from harness.runner import check, manual, find_key
from harness.fixtures import png_pixels
from .common import styles_of

SEC = "tables"
MAGENTA, CYAN, YELLOW = "C=0 M=100 Y=0 K=0", "C=100 M=0 Y=0 K=0", "C=0 M=0 Y=100 K=0"


def doc1(c, **kw):
    p = {"facingPages": False}
    p.update(kw)
    return c.new_doc(**p)


def table_in_frame(c, rows=3, cols=3, rect=(36, 36, 400, 400), text="", **tkw):
    """A text frame holding `text` then a table at the end of it. -> (frame, story, table)."""
    f = c.frame(text, rect=rect, caret=True)
    if text:
        n = c.story(f["story"])["length"]
        c.select_text(f["story"], n, n)
        c.x("text.insert", {"text": "\n"})
    p = {"rows": rows, "cols": cols}
    p.update(tkw)
    t = c.x("table.insert", p)
    return f, t["story"], t["table"]


def row_bounds(c, story, table, row, section=None):
    """rowBounds of body row `row` (1-based) or None when overset."""
    p = {"row": row, "story": story, "table": table}
    if section:
        p["section"] = section
    return c.x("table.goToRow", p).get("rowBounds")


def cells(c, story, table):
    return c.x("table.get", {"story": story, "table": table}).get("cells") or []


def cell(c, story, table, r, col):
    for ce in cells(c, story, table):
        if ce.get("row") == r and ce.get("col") == col:
            return ce
    c.fail(f"table.get has no cell {r},{col}")


def reader(path):
    """Decode a PNG once; -> px(x, y) giving the pixel tuple."""
    w, h, ch, rows = png_pixels(path)

    def px(x, y):
        x, y = min(max(int(x), 0), w - 1), min(max(int(y), 0), h - 1)
        return tuple(rows[y][x * ch:x * ch + ch])
    return px


def tone(px):
    """Rough colour class of a rendered pixel: m(agenta) c(yan) y(ellow) k (dark) w (paper)."""
    r, g, b = px[:3]
    if r + g + b < 200:
        return "k"
    if r - g > 25 and b - g > 10:
        return "m"
    if b - r > 25:
        return "c"
    if r - b > 40 and g - b > 40:
        return "y"
    return "w"


def runs(seq):
    """Collapse a tone sequence into [tone, length] runs, skipping dark rule pixels."""
    out = []
    for t in seq:
        if t == "k":
            continue
        if out and out[-1][0] == t:
            out[-1][1] += 1
        else:
            out.append([t, 1])
    return [r for r in out if r[1] >= 3]


# -- alternating fills ---------------------------------------------------------

@check("B01", SEC, "Alternating row fills: run lengths, colours and tints draw in a repeating pattern",
       notes=["Table Options › Alternating Fills", "Set run length, colour and tint"], items=[38, 39],
       part="Table › Table Options › Alternating Fills… opens with the table's own patterns")
def b01(c):
    doc1(c)
    f, s, t = table_in_frame(c, rows=6, cols=2)
    c.x("table.setRowHeight", {"story": s, "table": t, "rows": [0, 5], "height": 30, "mode": "exactly"})
    c.x("table.options", {"story": s, "table": t, "altRows": {
        "first": 2, "firstColor": MAGENTA, "firstTint": 0.3, "next": 1, "nextColor": CYAN, "nextTint": 0.3}})
    opts = c.x("table.get", {"story": s, "table": t, "cells": False}).get("options") or {}
    alt = opts.get("altRows") or {}
    c.ev("altRows read back", alt)
    c.expect(alt.get("first") == 2 and alt.get("next") == 1, "run lengths 2 and 1 read back")
    c.expect(alt.get("firstColor") == MAGENTA and alt.get("nextColor") == CYAN, "colours read back")
    c.expect(abs((alt.get("firstTint") or 0) - 0.3) < 0.01, "tint 30% read back", alt.get("firstTint"))
    top = row_bounds(c, s, t, 1)
    bot = row_bounds(c, s, t, 6)
    if not top or not bot:
        c.fail(f"rows not laid out: {top} {bot}")
    sc = 2
    pixel = reader(c.render("alt-rows", scale=sc))
    x = (top[0] + 20) * sc
    seq = [tone(pixel(x, y)) for y in range(int(top[1] * sc) + 2, int(bot[3] * sc) - 2)]
    rr = runs(seq)
    c.ev("colour runs down column 1 (tone, px)", rr)
    c.expect([r[0] for r in rr] == ["m", "c", "m", "c"], "rows go magenta×2, cyan, magenta×2, cyan")
    if len(rr) >= 2:
        c.expect(rr[0][1] > 1.6 * rr[1][1], "the first run (2 rows) is about twice the second (1 row)")
    pink = pixel(x, (top[1] + 10) * sc)
    c.ev("first-run pixel", pink)
    c.expect(pink[1] > 120, "a 30% tint, not full magenta (green channel stays high)")


@check("B02", SEC, "Row and column fill patterns are set separately; skip at the start",
       notes="Row and column fill patterns, set separately", items=[40])
def b02(c):
    doc1(c)
    f, s, t = table_in_frame(c, rows=2, cols=4)
    c.x("table.setRowHeight", {"story": s, "table": t, "rows": [0, 1], "height": 30, "mode": "exactly"})
    c.x("table.options", {"story": s, "table": t, "altCols": {
        "first": 1, "firstColor": YELLOW, "firstTint": 1, "next": 1, "nextColor": CYAN, "nextTint": 1, "skipFirst": 1}})
    top = row_bounds(c, s, t, 1)
    if not top:
        c.fail("row 1 not laid out")
    widths = [col.get("width") for col in c.x("table.get", {"story": s, "table": t, "cells": False}).get("columns") or []]
    sc = 2
    pixel = reader(c.render("alt-cols", scale=sc))
    y = (top[1] + 15) * sc
    xs, acc = [], top[0]
    for w in widths:
        xs.append(acc + w / 2)
        acc += w
    tones = [tone(pixel(xx * sc, y)) for xx in xs]
    c.ev("column centre tones", tones)
    c.eq(tones, ["w", "y", "c", "y"], "skip 1, then yellow / cyan alternate by column")
    # Rows set afterwards leave the column pattern alone, and undo takes only the rows back.
    c.x("table.options", {"story": s, "table": t, "altRows": {"first": 1, "firstColor": MAGENTA, "next": 1, "nextColor": "[Paper]"}})
    o = c.x("table.get", {"story": s, "table": t, "cells": False}).get("options") or {}
    c.expect(bool(o.get("altRows")) and (o.get("altCols") or {}).get("skipFirst") == 1,
             "with rows set, the column pattern is unchanged", o)
    c.x("edit.undo")
    o = c.x("table.get", {"story": s, "table": t, "cells": False}).get("options") or {}
    c.expect(not o.get("altRows") and bool(o.get("altCols")), "one undo removes the rows only", o)


# -- table and cell styles ----------------------------------------------------------

manual("B03", SEC, "Table panel's style menu: Edit, Duplicate, Delete on the current style",
       notes="Table panel edits, duplicates and deletes the current style", items=[33],
       reason="the menu beside + in the Table panel needs real clicks on panel widgets; the commands it sends are B04, B05 and B06")


@check("B04", SEC, "Cell and table styles rename, duplicate and delete by command",
       notes="Commands rename, duplicate and delete styles", items=[34, 35])
def b04(c):
    doc1(c)
    f, s, t = table_in_frame(c, rows=3, cols=2)
    c.x("style.cell.create", {"name": "A", "fill": MAGENTA})
    c.x("style.cell.apply", {"name": "A", "story": s, "table": t, "rows": [0, 1], "cols": [0, 1]})
    c.x("style.cell.edit", {"name": "A", "rename": "B"})
    names = styles_of(c, "cell")
    c.expect("B" in names and "A" not in names, "rename: B listed, A gone", names)
    c.eq(cell(c, s, t, 0, 0).get("style"), "B", "cell 0,0 style after rename")
    d = c.x("style.cell.duplicate", {"name": "B"})
    c.eq(d.get("name"), "B copy", "duplicate's name")
    c.x("style.cell.delete", {"name": "B", "replaceWith": "[None]"})
    ce = cell(c, s, t, 0, 0)
    c.expect("B" not in styles_of(c, "cell"), "B is gone after delete")
    c.eq(ce.get("fill"), MAGENTA, "cell keeps its fill after delete with [None]")
    c.x("edit.undo")
    c.expect("B" in styles_of(c, "cell"), "undo brings B back", styles_of(c, "cell"))
    c.eq(cell(c, s, t, 0, 0).get("style"), "B", "undo restores the cell's style")
    # Table styles.
    c.x("style.table.create", {"name": "T1", "spaceBefore": 9})
    c.x("style.table.apply", {"name": "T1", "story": s, "table": t})
    c.x("style.table.edit", {"name": "T1", "rename": "T2"})
    g = c.x("table.get", {"story": s, "table": t, "cells": False})
    c.eq(g.get("style"), "T2", "table's style after rename")
    c.eq(c.x("style.table.duplicate", {"name": "T2"}).get("name"), "T2 copy", "table style duplicate's name")
    c.x("style.table.delete", {"name": "T2"})
    tn = styles_of(c, "table")
    c.expect("T2" not in tn and "T2 copy" in tn, "T2 deleted, its copy stays", tn)
    g = c.x("table.get", {"story": s, "table": t, "cells": False})
    c.ev("table style after delete (default [Basic Table])", g.get("style"))
    c.expect(abs(((g.get("options") or {}).get("spaceBefore") or 0) - 9) < 0.01, "the table keeps its look (Space Before 9)",
             (g.get("options") or {}).get("spaceBefore"))


@check("B05", SEC, "Cells and tables using a style follow its edits",
       notes="Tables and cells using a style follow the change", items=[37])
def b05(c):
    doc1(c)
    f, s, t = table_in_frame(c, rows=3, cols=2, headerRows=1)
    c.x("style.cell.create", {"name": "A", "fill": MAGENTA})
    c.x("style.cell.apply", {"name": "A", "story": s, "table": t, "rows": [1, 2], "cols": [0, 1]})
    c.x("style.cell.edit", {"name": "A", "fill": CYAN})
    fills = {f"{ce['row']},{ce['col']}": ce.get("fill") for ce in cells(c, s, t)}
    c.ev("fills after the edit", fills)
    c.expect(all(fills.get(f"{r},{k}") == CYAN for r in (1, 2) for k in (0, 1)), "styled cells take the new fill")
    c.x("style.cell.create", {"name": "H", "fill": YELLOW})
    c.x("style.table.create", {"name": "T", "header": "H", "spaceBefore": 6})
    c.x("style.table.apply", {"name": "T", "story": s, "table": t})
    c.x("style.table.edit", {"name": "T", "spaceBefore": 15})
    g = c.x("table.get", {"story": s, "table": t})
    c.expect(abs(((g.get("options") or {}).get("spaceBefore") or 0) - 15) < 0.01, "the table follows the style's Space Before",
             (g.get("options") or {}).get("spaceBefore"))
    hdr = [ce for ce in g.get("cells") or [] if ce.get("row") == 0]
    c.ev("header row cells", [(ce.get("style"), ce.get("fill")) for ce in hdr])
    c.expect(all(ce.get("style") == "H" or ce.get("fill") == YELLOW for ce in hdr), "the header row takes cell style H")


@check("B06", SEC, "[None] cell style can be duplicated, not edited, renamed or deleted",
       notes="`[None]` can only be duplicated, not edited", items=[36])
def b06(c):
    doc1(c)
    c.x_err("style.cell.edit", {"name": "[None]", "fill": MAGENTA})
    c.x_err("style.cell.edit", {"name": "[None]", "rename": "Renamed"})
    c.x_err("style.cell.delete", {"name": "[None]"})
    d = c.x("style.cell.duplicate", {"name": "[None]"})
    c.ev("duplicate", d)
    c.expect(d.get("name") in styles_of(c, "cell"), "the copy of [None] is listed", styles_of(c, "cell"))
    c.expect("[None]" in styles_of(c, "cell"), "[None] is still there")


# -- outer-edge selection (window) ---------------------------------------------------

def _edge_click(c, x, y):
    """Hover, then click at spread point (x, y) with the Type tool; -> (cursor, selected cell range)."""
    hov = c.ui("ui.pointer", {"events": [{"kind": "move", "x": x, "y": y}]})
    c.ui("ui.pointer", {"events": [{"kind": "down", "x": x, "y": y}, {"kind": "up", "x": x, "y": y}]})
    sel = c.inspect().get("selection") or {}
    return hov.get("cursor"), (sel.get("cells") or {}).get("range")


@check("B07", SEC, "Clicking the outer table edge selects a column, a row or the table",
       notes=["Click the outer table edge to select", "Top edge selects a column, start edge a row",
              "Top-start corner selects the table"], window=True)
def b07(c):
    doc1(c)
    f, s, t = table_in_frame(c, rows=3, cols=3, rect=(100, 100, 400, 400))
    c.ui("ui.set", {"zoom": 2})
    c.ui("ui.tool.select", {"tool": "type"})
    r1, r2 = row_bounds(c, s, t, 1), row_bounds(c, s, t, 2)
    w = (r1[2] - r1[0]) / 3
    cur, rng = _edge_click(c, r1[0] + w * 1.5, r1[1] + 0.5)
    c.ev("top edge over column 2: cursor, range", [cur, rng])
    c.expect(rng == {"r0": 0, "r1": 2, "c0": 1, "c1": 1}, "the top edge selects column 2")
    cur, rng = _edge_click(c, r2[0] + 0.5, (r2[1] + r2[3]) / 2)
    c.ev("start edge at row 2: cursor, range", [cur, rng])
    c.expect(rng == {"r0": 1, "r1": 1, "c0": 0, "c1": 2}, "the start (left) edge selects row 2")
    cur, rng = _edge_click(c, r1[0] + 0.5, r1[1] + 0.5)
    c.ev("top-start corner: cursor, range", [cur, rng])
    c.expect(rng == {"r0": 0, "r1": 2, "c0": 0, "c1": 2}, "the top-start corner selects the whole table")


@check("B08", SEC, "Outer-edge selection in right-to-left tables and over merged cells",
       notes="Works in right-to-left tables, merged cells and repeated rows", window=True,
       part="repeated header rows in a table continued into a second frame")
def b08(c):
    doc1(c)
    f, s, t = table_in_frame(c, rows=3, cols=3, rect=(100, 100, 400, 400), direction="rightToLeft")
    c.ui("ui.set", {"zoom": 2})
    c.ui("ui.tool.select", {"tool": "type"})
    r2 = row_bounds(c, s, t, 2)
    cur, rng = _edge_click(c, r2[2] - 0.5, (r2[1] + r2[3]) / 2)
    c.ev("RTL start (right) edge at row 2: cursor, range", [cur, rng])
    c.expect(rng == {"r0": 1, "r1": 1, "c0": 0, "c1": 2}, "the right edge of an RTL table selects row 2")
    f2, s2, t2 = table_in_frame(c, rows=3, cols=3, rect=(100, 450, 400, 700))
    c.x("table.merge", {"story": s2, "table": t2, "rows": [0, 0], "cols": [0, 1]})
    q1 = row_bounds(c, s2, t2, 1)
    w = (q1[2] - q1[0]) / 3
    cur, rng = _edge_click(c, q1[0] + w * 1.5, q1[1] + 0.5)
    c.ev("top edge over the merged cell's second column: cursor, range", [cur, rng])
    c.expect(bool(rng) and rng.get("r0") == 0 and rng.get("r1") == 2, "a top edge over a merged cell selects whole columns", rng)


# -- composition -----------------------------------------------------------------------

def _ink_box(c, name, rect):
    return c.ink(name, rect, scale=4)


@check("B09", SEC, "Numbers in cells line up on a decimal tab stop with no tab typed",
       notes="Numbers in cells align on a decimal tab stop without a typed tab")
def b09(c):
    doc1(c)
    f, s, t = table_in_frame(c, rows=2, cols=1, rect=(36, 36, 236, 300))
    c.x("table.setCell", {"story": s, "table": t, "rows": [0, 0], "cols": [0, 0], "text": "1.0"})
    c.x("table.setCell", {"story": s, "table": t, "rows": [1, 1], "cols": [0, 0], "text": "111.0"})
    r1, r2 = row_bounds(c, s, t, 1), row_bounds(c, s, t, 2)
    a0 = _ink_box(c, "plain-r1", (r1[0] + 2, r1[1] + 2, r1[2] - 2, r1[3] - 2))
    b0 = _ink_box(c, "plain-r2", (r2[0] + 2, r2[1] + 2, r2[2] - 2, r2[3] - 2))
    c.ev("ink boxes without a stop", [a0, b0])
    c.x("table.select", {"story": s, "table": t, "rows": [0, 1], "cols": [0, 0], "what": "cell"})
    c.x("type.tabs.add", {"position": 80, "align": "char", "alignOn": "."})
    tabs = c.x("type.tabs.get", {})
    c.ev("tab stops of the selected cell text", tabs.get("tabs"))
    a = _ink_box(c, "stop-r1", (r1[0] + 2, r1[1] + 2, r1[2] - 2, r1[3] - 2))
    b = _ink_box(c, "stop-r2", (r2[0] + 2, r2[1] + 2, r2[2] - 2, r2[3] - 2))
    c.ev("ink boxes with the decimal stop", [a, b])
    if not (a and b and a0 and b0):
        c.fail("no ink in a cell")
    c.expect(abs(a0[0] - b0[0]) < 1, "without a stop both numbers start at the inset")
    c.expect(abs(a[2] - b[2]) < 1, "with the stop the right ends line up (same digits after the point)")
    c.expect(a[0] > b[0] + 5, "and 1.0 starts further right than 111.0")
    c.expect(a[0] > a0[0] + 5, "the stop moved the number off the inset")


def _para_column_x(c, story, at):
    c.select_text(story, at, at)
    col = c.x("type.tabs.get", {}).get("column")
    return col[0] if col else None


@check("B10", SEC, "Keep All Lines Together moves a table whole to the next column, with its kept heading",
       notes=["Keep All Lines Together moves a table whole to the next column", "Paragraphs kept with it move too"])
def b10(c):
    doc1(c)
    rect = (36, 36, 436, 336)
    f = c.frame("", rect=rect, caret=True)
    c.x("object.textFrameOptions", {"ids": [f["id"]], "columns": 2, "gutter": 20})
    s = f["story"]
    c.x("text.insert", {"text": "Heading\n"})
    n = c.story(s)["length"]
    c.select_text(s, n, n)
    t = c.x("table.insert", {"rows": 6, "cols": 2})["table"]
    c.x("table.setRowHeight", {"story": s, "table": t, "rows": [0, 5], "height": 20, "mode": "exactly"})
    mid = (rect[0] + rect[2]) / 2
    before = None
    for _ in range(40):
        before = [row_bounds(c, s, t, 1), row_bounds(c, s, t, 6)]
        if before[0] and before[1] and before[0][0] < mid < before[1][0]:
            break
        c.select_text(s, 0, 0)
        c.x("text.insert", {"text": "Filler line\n"})
    else:
        c.blocked(f"setup: no filler length put row 1 in column 1 and row 6 in column 2 (last {before})")
    c.ev("rows 1 and 6 without keep", before)
    st = c.story(s)
    head_at = st["text"].encode().index(b"Heading")
    n = head_at + len("Heading\n")
    # Heading keeps with next; the table's paragraph keeps all lines together.
    c.select_text(s, head_at, head_at)
    c.x("type.para", {"attrs": {"keepWithNext": 1}})
    c.select_text(s, n, n)
    c.x("type.para", {"attrs": {"keepLinesTogether": True, "keepAllLines": True}})
    after = [row_bounds(c, s, t, 1), row_bounds(c, s, t, 6)]
    c.ev("rows 1 and 6 with Keep All Lines", after)
    c.expect(bool(after[0]) and after[0][0] > mid, "row 1 moved to column 2")
    c.expect(bool(after[1]) and after[1][0] > mid, "row 6 is in column 2 too (whole)")
    hx = _para_column_x(c, s, head_at)
    c.ev("heading paragraph's column x0 (frame inner space)", hx)
    c.expect(hx is not None and hx > (rect[2] - rect[0]) / 2 - 20, "the kept heading moved to column 2 with it")


@check("B11", SEC, "A table taller than a column still splits with Keep All Lines Together",
       notes="A table taller than a column still splits")
def b11(c):
    doc1(c)
    rect = (36, 36, 436, 336)
    f = c.frame("", rect=rect, caret=True)
    c.x("object.textFrameOptions", {"ids": [f["id"]], "columns": 2, "gutter": 20})
    s = f["story"]
    c.x("text.insert", {"text": "Intro\n"})
    n = c.story(s)["length"]
    c.select_text(s, n, n)
    t = c.x("table.insert", {"rows": 20, "cols": 2})["table"]
    c.x("table.setRowHeight", {"story": s, "table": t, "rows": [0, 19], "height": 20, "mode": "exactly"})
    c.select_text(s, n, n)
    c.x("type.para", {"attrs": {"keepLinesTogether": True, "keepAllLines": True}})
    first, last = row_bounds(c, s, t, 1), row_bounds(c, s, t, 20)
    c.ev("rows 1 and 20", [first, last])
    mid = (rect[0] + rect[2]) / 2
    c.expect(bool(first) and first[0] < mid, "row 1 stays in column 1")
    c.expect(bool(last) and last[0] > mid, "row 20 is in column 2: the table split")


@check("B12", SEC, "A table wider than its frame keeps its column widths, runs past the edge, and isn't overset",
       notes=["A table wider than its frame keeps its column widths", "It runs past the frame edge", "The frame is not overset"],
       items=[72])
def b12(c):
    doc1(c)
    rect = (36, 36, 236, 300)
    f, s, t = table_in_frame(c, rows=2, cols=3, rect=rect)
    c.x("table.setColumnWidth", {"story": s, "table": t, "rows": [0, 1], "cols": [0, 2], "width": 120})
    widths = [col.get("width") for col in c.x("table.get", {"story": s, "table": t, "cells": False}).get("columns") or []]
    c.ev("column widths", widths)
    c.expect(all(abs((w or 0) - 120) < 0.01 for w in widths), "every column keeps 120 pt")
    rb = row_bounds(c, s, t, 1)
    c.ev("row 1 bounds", rb)
    c.expect(bool(rb) and rb[2] > rect[2] + 100, "the row runs past the frame's right edge")
    st = c.story(s)
    c.expect(st.get("overset") is None, "the story is not overset", st.get("overset"))
    bb = c.ink("wide-table", (rect[2] + 5, rect[1], rect[2] + 200, rect[3]))
    c.expect(bb is not None, "the table is drawn past the frame edge", bb)


def _table_top_below_line(c, size):
    """Table top for a second line of type `size` set on fixed 24 pt leading."""
    doc1(c)
    f = c.frame("First line\nSecond line", rect=(36, 36, 400, 400), caret=True)
    s = f["story"]
    st = c.story(s)
    c.select_text(s, 0, st["length"])
    c.x("type.char", {"attrs": {"size": 10, "leading": {"kind": "points", "value": 24}}})
    sec = st["text"].encode().index(b"Second")
    c.select_text(s, sec, st["length"])
    c.x("type.char", {"attrs": {"size": size}})
    n = c.story(s)["length"]
    c.select_text(s, n, n)
    c.x("text.insert", {"text": "\n"})
    t = c.x("table.insert", {"rows": 1, "cols": 2})["table"]
    return row_bounds(c, s, t, 1)


@check("B13", SEC, "A table's Space Before is measured from the baseline above it",
       notes="Space Before is measured from the baseline above")
def b13(c):
    a = _table_top_below_line(c, 8)
    c.run.close_docs()
    b = _table_top_below_line(c, 22)
    c.ev("table top under 8 pt / 22 pt text on the same baseline", [a and a[1], b and b[1]])
    if not (a and b):
        c.fail("table not laid out")
    c.expect(abs(a[1] - b[1]) < 0.2, "the table top doesn't move with the size (descent) of the line above")


@check("B14", SEC, "Stacked tables use only the lower table's Space Before",
       notes="Stacked tables no longer add Space After to Space Before")
def b14(c):
    doc1(c)
    f = c.frame("", rect=(36, 36, 400, 500), caret=True)
    s = f["story"]
    t1 = c.x("table.insert", {"rows": 1, "cols": 2})["table"]
    n = c.story(s)["length"]
    c.select_text(s, n, n)
    t2 = c.x("table.insert", {"rows": 1, "cols": 2})["table"]
    gaps = {}
    for after in (-4, 6):
        c.x("table.options", {"story": s, "table": t1, "spaceAfter": after})
        c.x("table.options", {"story": s, "table": t2, "spaceBefore": 4})
        a, b = row_bounds(c, s, t1, 1), row_bounds(c, s, t2, 1)
        gaps[after] = None if not (a and b) else round(b[1] - a[3], 2)
    c.ev("gap between the tables for upper Space After -4 / 6", gaps)
    c.ev("story text between them", repr(c.story(s).get("text")))
    c.expect(gaps.get(-4) is not None and abs(gaps[-4] - gaps[6]) < 0.1, "the gap doesn't change with the upper table's Space After")
    c.expect(gaps.get(-4) is not None and abs(gaps[-4] - 4) < 0.2, "the gap is the lower table's Space Before (4 pt)")


manual("B15", SEC, "Rows grow to the glyphs' descent, not the font's",
       notes="Rows grow only to the glyph descent, not taller for deep descenders",
       reason="needs a font whose descent is deeper than its glyphs (many Arabic fonts, e.g. Geeza Pro on the Mac): "
              "type Arabic in a cell, the row ends just below the lowest glyph. The fonts a headless run has fill their "
              "descent, so rows with and without descenders already come out the same height")


@check("B16", SEC, "An overset table keeps its footer row inside the frame",
       notes="Footer rows and cell footnotes stay inside the frame", part="a footnote in a fixed-height cell stays inside")
def b16(c):
    doc1(c)
    rect = (36, 36, 300, 200)
    f, s, t = table_in_frame(c, rows=12, cols=2, rect=rect, footerRows=1)
    c.x("table.setRowHeight", {"story": s, "table": t, "rows": [0, 12], "height": 20, "mode": "exactly"})
    c.x("table.options", {"story": s, "table": t, "repeatFooter": True})
    ft = row_bounds(c, s, t, 1, section="footer")
    c.ev("footer row bounds (null: overset)", ft)
    c.expect(ft is None or ft[3] <= rect[3] + 0.01, "the footer row is inside the frame or overset, never below it")
    st = c.story(s)
    c.expect(st.get("overset") is not None, "the story is overset (rows didn't fit)", st.get("overset"))
    bb = c.ink("below-frame", (rect[0], rect[3] + 1, rect[2], rect[3] + 120))
    c.expect(bb is None, "nothing is drawn below the frame", bb)


@check("B17", SEC, "A page number marker in a cell shows the number, not #",
       notes="A page number in a cell shows its number, not a hash")
def b17(c):
    doc1(c)
    f, s, t = table_in_frame(c, rows=1, cols=1, rect=(36, 36, 200, 200))
    rb = row_bounds(c, s, t, 1)
    region = (rb[0] + 1, rb[1] + 1, rb[2] - 1, rb[3] - 1)
    boxes = {}
    for label, text in (("one", "1"), ("hash", "#")):
        c.x("table.setCell", {"story": s, "table": t, "rows": [0, 0], "cols": [0, 0], "text": text})
        boxes[label] = c.ink(f"cell-{label}", region, scale=4)
    c.x("table.select", {"story": s, "table": t, "rows": [0, 0], "cols": [0, 0], "what": "cell"})
    c.x("table.setCell", {"story": s, "table": t, "rows": [0, 0], "cols": [0, 0], "text": ""})
    c.x("table.select", {"story": s, "table": t, "rows": [0, 0], "cols": [0, 0], "what": "cell"})
    c.x("text.insert", {"text": "", "raw": True})
    txt = cell(c, s, t, 0, 0).get("text")
    c.ev("cell text after inserting the marker", repr(txt))
    if "" not in (txt or ""):
        c.blocked(f"the page number marker did not go into the cell (text {txt!r})")
    boxes["marker"] = c.ink("cell-marker", region, scale=4)
    c.ev("ink boxes", boxes)
    m, one, h = boxes["marker"], boxes["one"], boxes["hash"]
    c.expect(bool(m and one) and all(abs(m[i] - one[i]) < 0.6 for i in range(4)), "the marker draws like a typed 1 (page 1)")
    c.expect(bool(m and h) and any(abs(m[i] - h[i]) > 0.6 for i in range(4)), "and not like #")


manual("B18", SEC, "IDML cell edges with only a stroke priority draw no black lines",
       notes="No black lines where a cell edge sets only stroke priority",
       reason="needs an IDML table from InDesign whose spacer cells set only TopEdgeStrokePriority; a hand-written IDML would only restate the unit test")


manual("B19", SEC, "Renaming, editing and deleting a cell style reaches nested tables and tables in notes",
       notes="Rename, edit and delete reach nested tables, footnotes and endnotes",
       reason="commands can't build the case: table.insert refuses a table in a cell or a footnote (\"tables can't be nested "
              "in cells\"), so it takes an imported IDML or Word file with a nested table: rename its cell style, the nested "
              "cells follow")


@check("B20", SEC, "Deleting a cell style updates styles based on it, two levels down",
       notes="Deleting a style updates styles based on it, at any depth")
def b20(c):
    doc1(c)
    f, s, t = table_in_frame(c, rows=1, cols=2)
    c.x("style.cell.create", {"name": "A", "fill": MAGENTA})
    c.x("style.cell.create", {"name": "B", "basedOn": "A"})
    c.x("style.cell.create", {"name": "C", "basedOn": "B"})
    c.x("style.cell.create", {"name": "Z", "fill": CYAN})
    c.x("style.cell.apply", {"name": "C", "story": s, "table": t, "rows": [0, 0], "cols": [0, 1]})
    c.eq(cell(c, s, t, 0, 0).get("fill"), MAGENTA, "C inherits A's fill through B")
    c.x("style.cell.delete", {"name": "A", "replaceWith": "Z"})
    c.eq(cell(c, s, t, 0, 0).get("fill"), CYAN, "after deleting A for Z, C (two levels down) takes Z's fill")
    c.x("style.cell.edit", {"name": "Z", "fill": YELLOW})
    c.eq(cell(c, s, t, 0, 0).get("fill"), YELLOW, "and follows later edits to Z")
