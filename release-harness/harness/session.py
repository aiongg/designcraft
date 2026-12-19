"""Transports to a DesignCraft engine.

AppSession talks to a window started with `--control PORT` (JSON lines over TCP).
HeadlessSession runs `designcraft-cli mcp --headless` and maps the same method names
onto its MCP tools, for dry runs where no window exists. Window-only methods raise
NeedsWindow there.
"""

import json
import os
import socket
import subprocess
import time


class RemoteError(Exception):
    """The engine answered with an error."""


class NeedsWindow(Exception):
    """The method needs a DesignCraft window; this session has none."""


class Refused(Exception):
    """The harness refuses to send this request (it would change shared settings)."""


class Lost(Exception):
    """The connection to the engine is gone (the app quit or crashed)."""


# Appearance commands that change every Craft app unless scoped to DesignCraft.
_SUITE_COMMANDS = {
    "window.theme", "window.appearanceMode", "window.contrast", "window.motion",
    "window.brightness", "window.appearanceApplyMine",
}
_SUITE_UI_SET_KEYS = {"brightness", "theme", "appearanceMode", "contrast", "motion"}
# Control methods whose input egui consumes in later frames.
_QUEUED_INPUT = {"ui.key", "ui.text", "ui.ime", "ui.click", "ui.drag", "ui.move", "ui.paste", "ui.menu.invoke"}

# DesignCraft's own theme choice (scope "app") also lives in the suite store the owner's
# window reads, so any theme change shows there. Off unless the run passes --allow-theme.
ALLOW_THEME = False


def guard(method, params):
    """Refuse requests that would change the suite-wide theme store, which the
    test instance shares with the owner's own window."""
    params = params or {}
    if method in ("engine.execute", "ui.menu.invoke"):
        cmd = params.get("command")
        inner = params.get("params") or {}
        if cmd in _SUITE_COMMANDS and inner.get("scope") != "app":
            raise Refused(f"{cmd} without scope \"app\" would change every Craft app's theme")
        if cmd in _SUITE_COMMANDS and not ALLOW_THEME:
            raise Refused(f"{cmd} changes the theme the owner's own DesignCraft window shows; run with --allow-theme")
    if method == "ui.set" and _SUITE_UI_SET_KEYS & set(params):
        if params.get("scope") != "app":
            raise Refused("ui.set with a theme key needs scope \"app\"")
        if not ALLOW_THEME:
            raise Refused("ui.set theme keys change the owner's own DesignCraft window; run with --allow-theme")


class AppSession:
    mode = "app"

    def __init__(self, port, host="127.0.0.1", proc=None):
        self.addr = (host, port)
        self.proc = proc
        self.sock = None
        self.buf = b""
        self.next_id = 1

    # -- connection -------------------------------------------------------
    def connect(self, wait=60.0):
        deadline = time.time() + wait
        last = None
        while time.time() < deadline:
            if self.proc is not None and self.proc.poll() is not None:
                raise Lost(f"app exited with code {self.proc.returncode} before it answered")
            try:
                self.sock = socket.create_connection(self.addr, timeout=5)
                self.buf = b""
                self.call("document.inspect", timeout=30)
                return
            except (OSError, Lost, RemoteError) as e:
                last = e
                self._close()
                time.sleep(1)
        raise Lost(f"no answer on port {self.addr[1]} after {wait:.0f} s: {last}")

    def _close(self):
        if self.sock:
            try:
                self.sock.close()
            except OSError:
                pass
        self.sock = None

    def alive(self):
        return self.proc is None or self.proc.poll() is None

    # -- requests ---------------------------------------------------------
    def call(self, method, params=None, timeout=120):
        guard(method, params)
        if self.sock is None:
            try:
                self.sock = socket.create_connection(self.addr, timeout=5)
                self.buf = b""
            except OSError as e:
                raise Lost(f"cannot connect: {e}")
        rid = self.next_id
        self.next_id += 1
        req = {"id": rid, "method": method}
        if params is not None:
            req["params"] = params
        line = json.dumps(req, ensure_ascii=False).encode() + b"\n"
        try:
            self.sock.settimeout(timeout)
            self.sock.sendall(line)
            while b"\n" not in self.buf:
                chunk = self.sock.recv(1 << 20)
                if not chunk:
                    raise Lost("connection closed by the app")
                self.buf += chunk
        except socket.timeout:
            self._close()
            raise Lost(f"{method}: no reply within {timeout} s")
        except OSError as e:
            self._close()
            raise Lost(f"{method}: {e}")
        raw, self.buf = self.buf.split(b"\n", 1)
        reply = json.loads(raw)
        if not reply.get("ok", False):
            err = reply.get("error", "unknown error")
            if "closing the connection" in str(err):
                self._close()
            raise RemoteError(str(err))
        if method in _QUEUED_INPUT:
            self._settle()
        return reply.get("result")

    def _settle(self):
        """Key, text and egui pointer input is queued for later frames. A window macOS doesn't
        repaint on its own (in the background) only runs a frame when a request arrives, so
        send a few cheap requests to let the queue drain before the check reads state."""
        for _ in range(4):
            time.sleep(0.12)
            self.call("ui.docking", timeout=30)

    def close(self):
        self._close()


class HeadlessSession:
    """`designcraft-cli mcp --headless` over stdio (newline-delimited JSON-RPC)."""

    mode = "headless"

    _TOOLS = {
        "document.inspect": "inspect_document",
        "engine.commands": "list_commands",
        "ui.pointer": "pointer",
        "ui.key": "key",
        "ui.text": "type_text",
        "ui.ime": "ime",
        "ui.tool.select": "select_tool",
        "agent.folders": "agent_folders",
    }

    def __init__(self, cli, root, sample=True):
        args = [cli, "mcp", "--headless", "--automation-read-root", root,
                "--automation-write-root", root]
        self.proc = subprocess.Popen(args, stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                                     stderr=subprocess.DEVNULL, text=True, encoding="utf-8")
        self.next_id = 1
        self._rpc("initialize", {"protocolVersion": "2025-06-18", "capabilities": {},
                                  "clientInfo": {"name": "release-harness", "version": "1"}})
        self.proc.stdin.write(json.dumps({"jsonrpc": "2.0", "method": "notifications/initialized"}) + "\n")
        self.proc.stdin.flush()
        if sample:
            self.call("engine.execute", {"command": "file.new", "params": {}})

    def connect(self, wait=0):
        pass

    def alive(self):
        return self.proc.poll() is None

    def _rpc(self, method, params):
        rid = self.next_id
        self.next_id += 1
        self.proc.stdin.write(json.dumps({"jsonrpc": "2.0", "id": rid, "method": method,
                                          "params": params}, ensure_ascii=False) + "\n")
        self.proc.stdin.flush()
        while True:
            line = self.proc.stdout.readline()
            if not line:
                raise Lost("headless CLI exited")
            msg = json.loads(line)
            if msg.get("id") == rid:
                if "error" in msg:
                    raise RemoteError(msg["error"].get("message", str(msg["error"])))
                return msg["result"]

    def _tool(self, name, args):
        r = self._rpc("tools/call", {"name": name, "arguments": args})
        text = "".join(c.get("text", "") for c in r.get("content", []) if c.get("type") == "text")
        if r.get("isError"):
            raise RemoteError(text)
        try:
            return json.loads(text) if text else None
        except json.JSONDecodeError:
            return text

    def call(self, method, params=None, timeout=120):
        guard(method, params)
        params = params or {}
        if method == "engine.execute":
            args = {"command": params["command"]}
            if params.get("params") is not None:
                args["params"] = params["params"]
            return self._tool("execute", args)
        if method == "ui.render":
            args = {k: v for k, v in params.items() if k in ("page", "path", "scale")}
            return self._tool("render_page", args)
        if method in self._TOOLS:
            return self._tool(self._TOOLS[method], params)
        raise NeedsWindow(f"{method} needs the app window")

    def close(self):
        try:
            self.proc.stdin.close()
            self.proc.wait(timeout=10)
        except Exception:
            self.proc.kill()


def launch_app(app, port, config_dir, log_path, sample=True):
    """Start a DesignCraft instance of our own with its own settings folder."""
    os.makedirs(config_dir, exist_ok=True)
    env = dict(os.environ)
    env["DESIGNCRAFT_CONFIG_DIR"] = config_dir
    env.pop("DESIGNCRAFT_CONTROL_PORT", None)
    args = [app, "--control", str(port)]
    if sample:
        args.insert(1, "--sample")
    log = open(log_path, "ab")
    return subprocess.Popen(args, env=env, stdout=log, stderr=subprocess.STDOUT,
                            start_new_session=True)
