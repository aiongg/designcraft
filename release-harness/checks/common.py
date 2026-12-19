"""Helpers shared by the section modules. Shapes follow document.inspect and story.get."""

from harness.runner import Blocked, find_key, iter_items  # noqa: F401


def styles_of(c, kind):
    """Style names of one kind (paragraph|character|object|cell|table), from style.list."""
    return list(c.x("style.list").get(kind) or [])


def shortcuts(c, kind):
    return (c.x("style.list").get("shortcuts") or {}).get(kind) or {}


def story_entry(doc, sid):
    for s in doc.get("stories") or []:
        if s.get("id") == sid:
            return s
    return None


def overset(c, sid):
    st = story_entry(c.inspect(), sid)
    if st is None:
        raise Blocked(f"story {sid} not in document.inspect stories")
    v = st.get("overset")
    if isinstance(v, dict):
        v = v.get("overset", v)
    return bool(v) if not isinstance(v, (int, float)) or isinstance(v, bool) else v is not None


def text_of(c, sid):
    return c.story(sid).get("text", "")


def lines_of(c, sid):
    """story.get lines: list of dicts (text range, baseline, x extents as the engine gives them)."""
    st = c.story(sid)
    ls = st.get("lines")
    if ls is None:
        raise Blocked("story.get gives no lines")
    return ls, st


def line_texts(c, sid):
    ls, st = lines_of(c, sid)
    text = st.get("text", "")
    raw = text.encode()
    out = []
    for ln in ls:
        if "text" in ln:
            out.append(ln["text"])
        elif "start" in ln and "end" in ln:
            out.append(raw[ln["start"]:ln["end"]].decode(errors="replace"))
        elif "range" in ln:
            a, b = ln["range"]
            out.append(raw[a:b].decode(errors="replace"))
        else:
            raise Blocked(f"story.get line has no text range: {list(ln)}")
    return out


def baselines(c, sid):
    ls, _ = lines_of(c, sid)
    out = []
    for ln in ls:
        for k in ("baseline", "y", "baselineY"):
            if k in ln:
                out.append(ln[k])
                break
        else:
            raise Blocked(f"story.get line has no baseline: {list(ln)}")
    return out


def ub(s):
    """UTF-8 byte length (text offsets are bytes)."""
    return len(s.encode())


def at(s, sub):
    """UTF-8 byte offset of sub in s."""
    i = s.index(sub)
    return ub(s[:i])
