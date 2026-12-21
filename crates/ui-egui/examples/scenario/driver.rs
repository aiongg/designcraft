//! The host a scenario runs against. Scenario files never name it: every step is a control
//! request or one of the observers below, so the same files run in-process and, later, against a
//! live window over the control port.

use serde_json::Value;
use std::path::{Path, PathBuf};

/// Modifier keys held during a step that sends no pointer or key event of its own (`focus_label`,
/// `hover_label`); `cmd` is the platform's command key, as in `ui.click`'s `mods`.
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub struct Held {
    pub shift: bool,
    pub alt: bool,
    pub cmd: bool,
    pub ctrl: bool,
}

impl Held {
    pub fn any(self) -> bool {
        self.shift || self.alt || self.cmd || self.ctrl
    }
}

/// Automation roots: the folders file commands may read from and write to.
pub struct Roots {
    pub read: Vec<PathBuf>,
    pub write: Vec<PathBuf>,
}

/// The prefix of an observer error that marks a scenario as not scriptable on this driver rather
/// than failed.
pub const NOT_SCRIPTABLE: &str = "not scriptable";

pub trait Driver {
    /// Short name for the report (`in-process`, `live`).
    fn name(&self) -> &'static str;
    /// One control request (`docs/control-protocol.md`). Returns once the reply has come and the
    /// synthetic input the request queued has been delivered. `Err` carries the reply's error.
    fn request(&mut self, method: &str, params: Value) -> Result<Value, String>;
    /// The accessibility tree, flattened: `{role, name, value, enabled, checked, focused, bounds}`
    /// per node, `bounds` as `[x0, y0, x1, y1]` in screen points.
    fn a11y(&mut self) -> Result<Vec<Value>, String>;
    /// Live-region messages since the last call.
    fn announcements(&mut self) -> Result<Vec<String>, String>;
    /// `{icon, tooltip}`: the pointer's cursor icon and the tooltip text shown, if any.
    fn cursor(&mut self) -> Result<Value, String>;
    /// The texts the app put on the clipboard, oldest first.
    fn clipboard_out(&mut self) -> Result<Vec<String>, String>;
    /// Gives keyboard focus to the accessibility node with this role, name and bounds (the first
    /// that matches), as a screen reader's Focus action does.
    fn focus_node(&mut self, role: &str, name: &str, bounds: [f32; 4]) -> Result<(), String>;
    /// The whole window as PNG.
    fn screenshot(&mut self, path: &Path) -> Result<(), String>;
    /// Lets `seconds` of app time pass with no input (a hover's tooltip delay).
    fn wait(&mut self, seconds: f32);
    /// Holds these modifier keys on every frame from now on (`Held::default()` releases them).
    fn hold(&mut self, mods: Held) -> Result<(), String>;
    /// Sends the following requests as an agent confined to `roots`, as `designcraft-cli mcp`'s
    /// roots confine it; `None` sends them on the person's own unconfined channel.
    fn set_roots(&mut self, roots: Option<&Roots>) -> Result<(), String>;
    /// Scrolls the node with this role, name and bounds into view when the point at fractions
    /// `frac` of its bounds lies outside the visible part of its scroll area, as a screen reader's
    /// ScrollIntoView action does. Returns the node's bounds afterwards; an error when the point
    /// stays hidden.
    fn reveal(&mut self, role: &str, name: &str, bounds: [f32; 4], frac: (f32, f32)) -> Result<[f32; 4], String>;
    /// Types `text` into whatever has keyboard focus (egui text events), as a person's typing does.
    fn type_text(&mut self, text: &str) -> Result<(), String>;
    /// The native dialogs (file dialogs, message boxes) waiting for an answer, oldest first, as
    /// `native::describe` gives them.
    fn native_dialogs(&mut self) -> Result<Vec<Value>, String>;
    /// Answers the waiting native dialog (`native::answer`); returns its description.
    fn answer_native(&mut self, arg: &Value) -> Result<Value, String>;
    /// `{closeRequests, closed}`: how often the app asked to close its window, and whether a close
    /// went through (no CancelClose answered it). The runner's process never ends on it.
    fn window(&mut self) -> Result<Value, String>;
}

/// Drives `designcraft --control PORT` over TCP. Only control requests and screenshots go through;
/// the observers the protocol has no method for yet report "not scriptable (live)".
pub struct Live {
    reader: std::io::BufReader<std::net::TcpStream>,
    writer: std::net::TcpStream,
    next_id: u64,
}

impl Live {
    pub fn connect(port: u16) -> Result<Self, String> {
        let stream = std::net::TcpStream::connect(("127.0.0.1", port)).map_err(|e| format!("connect to port {port}: {e}"))?;
        let writer = stream.try_clone().map_err(|e| e.to_string())?;
        Ok(Self { reader: std::io::BufReader::new(stream), writer, next_id: 1 })
    }
}

fn live_gap(what: &str) -> String {
    format!("{NOT_SCRIPTABLE} (live): the control protocol has no {what} method yet")
}

impl Driver for Live {
    fn name(&self) -> &'static str {
        "live"
    }

    fn request(&mut self, method: &str, params: Value) -> Result<Value, String> {
        use std::io::{BufRead, Write};
        let id = self.next_id;
        self.next_id += 1;
        let line = serde_json::json!({"id": id, "method": method, "params": params}).to_string();
        writeln!(self.writer, "{line}").map_err(|e| e.to_string())?;
        let mut reply = String::new();
        self.reader.read_line(&mut reply).map_err(|e| e.to_string())?;
        let v: Value = serde_json::from_str(&reply).map_err(|e| format!("bad reply: {e}"))?;
        unwrap_reply(v)
    }

    fn a11y(&mut self) -> Result<Vec<Value>, String> {
        Err(live_gap("accessibility tree (ui.a11y)"))
    }

    fn announcements(&mut self) -> Result<Vec<String>, String> {
        Err(live_gap("announcement log (ui.announcements)"))
    }

    fn cursor(&mut self) -> Result<Value, String> {
        Err(live_gap("cursor and tooltip"))
    }

    fn clipboard_out(&mut self) -> Result<Vec<String>, String> {
        Err(live_gap("clipboard log"))
    }

    fn focus_node(&mut self, _role: &str, _name: &str, _bounds: [f32; 4]) -> Result<(), String> {
        Err(live_gap("focus action"))
    }

    fn screenshot(&mut self, path: &Path) -> Result<(), String> {
        self.request("ui.screenshot", serde_json::json!({"path": path.to_string_lossy()})).map(drop)
    }

    fn wait(&mut self, seconds: f32) {
        std::thread::sleep(std::time::Duration::from_secs_f32(seconds));
    }

    fn hold(&mut self, mods: Held) -> Result<(), String> {
        if mods.any() { Err(live_gap("held-modifier")) } else { Ok(()) }
    }

    fn set_roots(&mut self, roots: Option<&Roots>) -> Result<(), String> {
        // The live window's agent folders are its own settings; the runner can't confine its channel.
        if roots.is_some() { Err(format!("{NOT_SCRIPTABLE} (live): automation roots are set in the window's agent settings")) } else { Ok(()) }
    }

    fn reveal(&mut self, _role: &str, _name: &str, bounds: [f32; 4], _frac: (f32, f32)) -> Result<[f32; 4], String> {
        Ok(bounds)
    }

    fn type_text(&mut self, _text: &str) -> Result<(), String> {
        Err(live_gap("typing to the focused widget"))
    }

    fn native_dialogs(&mut self) -> Result<Vec<Value>, String> {
        Err(format!("{NOT_SCRIPTABLE} (live): native dialogs are OS windows"))
    }

    fn answer_native(&mut self, _arg: &Value) -> Result<Value, String> {
        Err(format!("{NOT_SCRIPTABLE} (live): native dialogs are OS windows"))
    }

    fn window(&mut self) -> Result<Value, String> {
        Err(live_gap("window close observer"))
    }
}

/// A control reply as `Ok(result)` or `Err(error)`.
pub fn unwrap_reply(v: Value) -> Result<Value, String> {
    if v.get("ok").and_then(Value::as_bool) == Some(true) {
        Ok(v.get("result").cloned().unwrap_or(Value::Null))
    } else {
        Err(v.get("error").and_then(Value::as_str).unwrap_or("request failed").to_string())
    }
}
