"""Tiny TOML writer for the scenario generators (steps are ordered dicts of one action plus options)."""
import json
import re

BARE = re.compile(r"^[A-Za-z0-9_-]+$")


def val(v):
    if isinstance(v, bool):
        return "true" if v else "false"
    if isinstance(v, (int, float)):
        return repr(v)
    if isinstance(v, str):
        return json.dumps(v, ensure_ascii=True)
    if isinstance(v, (list, tuple)):
        return "[" + ", ".join(val(x) for x in v) + "]"
    if isinstance(v, dict):
        if not v:
            return "{}"
        return "{ " + ", ".join(f"{k if BARE.match(k) else json.dumps(k)} = {val(x)}" for k, x in v.items()) + " }"
    raise TypeError(v)


def step_lines(table, st):
    out = [f"[[{table}]]"]
    for k, v in st.items():
        out.append(f"{k} = {val(v)}")
    return out


def setup_text(name, steps, comment=""):
    out = []
    if comment:
        out += ["# " + ln for ln in comment.strip().splitlines()]
    for st in steps:
        out += step_lines(name, st)
        out.append("")
    return "\n".join(out) + "\n"


def scenario_text(sid, title, observed, steps, setup=None, features=None, comment="", **extra):
    out = []
    if comment:
        out += ["# " + ln for ln in comment.strip().splitlines()]
    out.append(f"id = {val(sid)}")
    out.append(f"title = {val(title)}")
    out.append(f"features = {val(features or [])}")
    out.append(f"observed_by = {val(observed)}")
    if setup:
        out.append(f"setup = {val(setup)}")
    for k, v in extra.items():
        out.append(f"{k} = {val(v)}")
    out.append("")
    for st in steps:
        out += step_lines("step", st)
        out.append("")
    return "\n".join(out) + "\n"
