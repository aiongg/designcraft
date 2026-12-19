#!/usr/bin/env python3
"""DesignCraft v0.23 release harness.

App run (the Mac):   python3 run.py --app /path/DesignCraft.app/Contents/MacOS/DesignCraft --out DIR
Attach to a running instance started with --control:   python3 run.py --port 7980 --out DIR
Headless dry run:    python3 run.py --cli /path/designcraft-cli --out DIR
Coverage only:       python3 run.py --coverage --notes release-notes-v0.23.0.md

--only text,styles   run some sections;  --check T01,T05   run some checks
--list               print the checks and exit
"""

import argparse
import datetime
import os
import signal
import subprocess
import sys
import time

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)

from harness import runner  # noqa: E402
from harness.session import AppSession, HeadlessSession, Lost, launch_app  # noqa: E402
import checks  # noqa: E402,F401  (registers every check)


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--app", help="DesignCraft executable to start as our own instance")
    ap.add_argument("--port", type=int, default=7980, help="control port (default 7980)")
    ap.add_argument("--cli", help="designcraft-cli for a headless dry run")
    ap.add_argument("--out", help="output folder (report.md, files/, fx/)")
    ap.add_argument("--only", help="comma-separated section keys: " + ",".join(runner.SECTION_KEYS))
    ap.add_argument("--check", help="comma-separated check ids")
    ap.add_argument("--list", action="store_true")
    ap.add_argument("--coverage", action="store_true", help="write coverage.md and exit")
    ap.add_argument("--notes", help="release notes file for --coverage")
    ap.add_argument("--allow-theme", action="store_true",
                    help="let theme checks change DesignCraft's own theme choice (the owner's window shows it too)")
    ap.add_argument("--window-headless", action="store_true",
                    help="debugging: run window checks in the headless session too (ui.pointer, ui.key, ui.tool.select work there)")
    ap.add_argument("--keep-open", action="store_true", help="leave the started app running")
    a = ap.parse_args()

    if a.allow_theme:
        import harness.session as _hs
        _hs.ALLOW_THEME = True
    if a.coverage:
        dest = os.path.join(HERE, "coverage.md")
        unmapped = runner.write_coverage(dest, a.notes)
        print(f"wrote {dest}; {len(unmapped)} release-notes lines without a check")
        for key, b, n in unmapped:
            print(f"  {key}:{n}: {b}")
        return 0

    sel = runner.REGISTRY
    if a.only:
        keys = [k.strip() for k in a.only.split(",")]
        bad = [k for k in keys if k not in runner.SECTION_KEYS]
        if bad:
            ap.error(f"unknown section {bad}; known: {runner.SECTION_KEYS}")
        sel = [c for c in sel if c.section in keys]
    if a.check:
        ids = {i.strip() for i in a.check.split(",")}
        sel = [c for c in sel if c.id in ids]
    if a.list:
        for c in sel:
            print(f"{c.id:8} {c.section:10} {c.kind:6} {'W' if c.window else ' '} {c.title}")
        return 0
    if not a.out:
        ap.error("--out is required")

    out = os.path.abspath(os.path.expanduser(a.out))
    fx = os.path.join(out, "fx")
    os.makedirs(fx, exist_ok=True)
    proc = None
    meta = {"started": datetime.datetime.now().isoformat(timespec="seconds"),
            "checks selected": len(sel)}

    def start_app():
        nonlocal proc
        cfg = os.path.join(out, "cfg")
        proc = launch_app(os.path.expanduser(a.app), a.port, cfg, os.path.join(out, "app.log"))
        s = AppSession(a.port, proc=proc)
        s.connect(wait=90)
        return s

    def restart():
        _stop(proc)
        return start_app()

    if a.app and _port_busy(a.port):
        ap.error(f"port {a.port} is in use; pick another --port, or attach without --app")
    if not a.cli and not a.app:
        # Attach to an instance someone else started with --control.
        phases = [("attached", lambda: _attach(a.port), sel, None)]
    elif a.cli and a.app:
        # Engine checks headless first; then one app session for the window checks only.
        phases = [("headless", lambda: HeadlessSession(os.path.expanduser(a.cli), out),
                   [c for c in sel if not c.window], None),
                  ("app", start_app, [c for c in sel if c.window], restart)]
    elif a.cli:
        phases = [("headless", lambda: HeadlessSession(os.path.expanduser(a.cli), out), sel, None)]
    else:
        phases = [("app", start_app, sel, restart)]

    run = runner.Run(None, out, fx)
    run.window_headless = a.window_headless
    try:
        for name, opener, checks_, restarter in phases:
            if not any(c.kind != "manual" for c in checks_):
                for c in checks_:
                    run.run_check(c)
                continue
            print(f"--- {name}: {len(checks_)} checks")
            t0 = time.time()
            run.session = opener()
            run.restart = restarter
            run.load_commands()
            meta[f"{name} engine commands"] = len(run.commands)
            if name == "app":
                meta["app"] = f"{a.app}, port {a.port}, pid {proc.pid}"
            try:
                for c in checks_:
                    run.run_check(c)
            finally:
                meta[f"{name} seconds"] = round(time.time() - t0)
                if name == "app" and not a.keep_open:
                    try:
                        run.session.call("app.quit", timeout=15)
                    except Exception:
                        pass
                    _stop(proc)
                else:
                    run.session.close()
    except KeyboardInterrupt:
        print("interrupted; writing the report for the checks that ran")
    finally:
        if a.cli:
            meta["cli"] = a.cli
        meta["finished"] = datetime.datetime.now().isoformat(timespec="seconds")
        counts = runner.write_report(run, os.path.join(out, "report.md"), meta)
        print(f"\n{counts['pass']} pass, {counts['fail']} fail, {counts['blocked']} blocked, "
              f"{counts['manual']} manual -> {os.path.join(out, 'report.md')}")
    return 0


def _attach(port):
    s = AppSession(port)
    s.connect(wait=10)
    return s


def _port_busy(port):
    import socket
    with socket.socket() as s:
        return s.connect_ex(("127.0.0.1", port)) == 0


def _stop(proc):
    """Stop only the process this harness started."""
    if proc is None:
        return
    for _ in range(20):
        if proc.poll() is not None:
            return
        time.sleep(0.5)
    try:
        os.killpg(proc.pid, signal.SIGTERM)
        proc.wait(timeout=10)
    except (ProcessLookupError, subprocess.TimeoutExpired, PermissionError):
        try:
            proc.kill()
        except ProcessLookupError:
            pass


if __name__ == "__main__":
    sys.exit(main())
