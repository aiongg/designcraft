//! Runs one scenario's steps on a driver and checks its expectations.

use crate::driver::{Driver, Held, NOT_SCRIPTABLE, Roots};
use crate::format::{Scenario, Setups};
use serde_json::{Map, Value, json};
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, PartialEq, Eq, Debug, serde::Serialize, serde::Deserialize)]
pub enum Status {
    Met,
    Failed,
    NotScriptable,
    Person,
}

impl Status {
    pub fn label(self) -> &'static str {
        match self {
            Status::Met => "met",
            Status::Failed => "failed",
            Status::NotScriptable => "not scriptable",
            Status::Person => "person",
        }
    }
}

#[derive(serde::Serialize, serde::Deserialize)]
pub struct Failure {
    /// Where: `setup <name> step n` or `step n`.
    pub at: String,
    /// The report-relative file holding the failed query's whole result.
    pub dump: Option<String>,
    pub step: String,
    pub expected: String,
    pub actual: String,
}

#[derive(serde::Serialize, serde::Deserialize)]
pub struct Shot {
    /// Relative to the report folder.
    pub file: String,
    pub label: String,
    /// What the owner should look at, for a person step.
    pub person: Option<String>,
}

#[derive(serde::Serialize, serde::Deserialize)]
pub struct Outcome {
    pub status: Status,
    pub failure: Option<Failure>,
    /// Why it is not scriptable.
    pub reason: Option<String>,
    pub shots: Vec<Shot>,
    pub final_shot: Option<String>,
    pub notes: Vec<String>,
}

impl Outcome {
    /// A scenario during which the app or the runner panicked.
    pub fn panicked(message: String) -> Self {
        let failure =
            Failure { at: "scenario".into(), dump: None, step: String::new(), expected: "no panic".into(), actual: format!("panic: {message}") };
        Outcome { status: Status::Failed, failure: Some(failure), reason: None, shots: vec![], final_shot: None, notes: vec![] }
    }
}

/// Why a step didn't pass.
struct StepError {
    expected: String,
    actual: String,
    not_scriptable: bool,
    /// The whole query result of a failed expectation, for `dumps/<id>.json`.
    full: Option<Value>,
}

fn fail(expected: impl Into<String>, actual: impl Into<String>) -> StepError {
    StepError { expected: expected.into(), actual: actual.into(), not_scriptable: false, full: None }
}

/// A driver or engine error as a step failure; an observer this driver lacks as not scriptable.
fn from_err(what: &str, e: String) -> StepError {
    StepError { not_scriptable: e.starts_with(NOT_SCRIPTABLE), expected: format!("{what} succeeds"), actual: e, full: None }
}

const ACTIONS: &[&str] = &[
    "request",
    "cmd",
    "menu",
    "key",
    "text",
    "tool",
    "click",
    "drag",
    "pointer",
    "paste",
    "clipboard_set",
    "caret_paragraph",
    "dialog_open",
    "dialog_set",
    "dialog_confirm",
    "dialog_cancel",
    "caret",
    "select",
    "click_label",
    "focus_label",
    "click_in",
    "click_cell",
    "hover_cell",
    "drag_cell",
    "hover",
    "hover_label",
    "type_text",
    "native_answer",
    "fixture",
    "fs",
    "wait_until",
    "screenshot",
    "person",
    "expect",
    "snapshot",
    "use",
];

struct Runner<'a> {
    d: &'a mut dyn Driver,
    setups: &'a Setups,
    /// `out` as an absolute path, for `$out` in step values.
    out_abs: PathBuf,
    /// `out` with its links followed: the folder file actions are confined to.
    out_real: PathBuf,
    id: String,
    vars: Map<String, Value>,
    snaps: Map<String, Value>,
    shots: Vec<Shot>,
    menus: Option<(Value, Value)>,
    depth: usize,
}

pub fn run(d: &mut dyn Driver, s: &Scenario, setups: &Setups, out: &Path) -> Outcome {
    if let Some(reason) = &s.not_scriptable {
        return Outcome {
            status: Status::NotScriptable,
            failure: None,
            reason: Some(reason.clone()),
            shots: vec![],
            final_shot: None,
            notes: vec![],
        };
    }
    let out_abs = std::path::absolute(out).unwrap_or_else(|_| out.to_path_buf());
    let out_real = std::fs::canonicalize(&out_abs).unwrap_or_else(|_| out_abs.clone());
    let mut r = Runner { d, setups, out_abs, out_real, id: s.id.clone(), vars: Map::new(), snaps: Map::new(), shots: vec![], menus: None, depth: 0 };
    let mut notes = Vec::new();
    let mut failure = None;
    let mut reason = None;
    let mut not_scriptable = false;
    let mut result = r.apply_roots(s.roots.as_ref());
    if let (Ok(()), Some(name)) = (&result, &s.setup) {
        result = r.run_setup(name);
    }
    if result.is_ok() && s.steps.is_empty() {
        result = Err(Box::new(("scenario".into(), String::new(), fail("at least one [[step]]", "none"))));
    }
    if result.is_ok() {
        // Announcements the setup made are not the scenario's.
        let _ = r.d.announcements();
        result = r.run_steps(&s.steps, "step");
    }
    if let Err(located) = result {
        let (at, step, e) = *located;
        if e.not_scriptable {
            not_scriptable = true;
            reason = Some(e.actual);
        } else {
            let dump = e.full.and_then(|v| {
                let file = format!("dumps/{}.json", s.id);
                let text = serde_json::to_string_pretty(&v).ok()?;
                std::fs::create_dir_all(out.join("dumps")).ok()?;
                std::fs::write(out.join(&file), text).ok()?;
                Some(file)
            });
            failure = Some(Failure { at, dump, step, expected: e.expected, actual: e.actual });
        }
    }
    // The in-process host never shows a native dialog, so one the scenario left unanswered would
    // otherwise go unnoticed.
    if let Ok(waiting) = r.d.native_dialogs() {
        for w in waiting {
            notes.push(format!("native dialog left unanswered: {}", short(&w, 200)));
        }
    }
    // The next scenario starts unconfined, with no key held.
    let _ = r.d.hold(Held::default());
    if s.roots.is_some()
        && let Err(e) = r.d.set_roots(None)
    {
        notes.push(format!("automation roots not cleared: {e}"));
    }
    let final_file = format!("shots/{}-final.png", s.id);
    let final_shot = match r.d.screenshot(&r.out_abs.join(&final_file)) {
        Ok(()) => Some(final_file),
        Err(e) => {
            notes.push(format!("final screenshot failed: {e}"));
            None
        }
    };
    let status = if not_scriptable {
        Status::NotScriptable
    } else if failure.is_some() {
        Status::Failed
    } else if r.shots.iter().any(|s| s.person.is_some()) {
        Status::Person
    } else {
        Status::Met
    };
    Outcome { status, failure, reason, shots: r.shots, final_shot, notes }
}

/// Settings the process keeps across fresh apps, which a scenario may change: the colour settings
/// (`color.settings`, process-wide in the engine). The first call records them; each later call
/// puts them back. Preferences, the session and the UI state are the app's, new for each scenario
/// in-process.
pub fn restore_process_state(d: &mut dyn Driver, baseline: &mut Option<Value>) -> Result<(), String> {
    match baseline {
        None => {
            let v = d.request("engine.execute", json!({"command": "color.settings", "params": {}}))?;
            // The settings themselves, not what the reply derives from them.
            let kept: Map<String, Value> = v
                .as_object()
                .into_iter()
                .flatten()
                .filter(|(k, v)| !matches!(k.as_str(), "preset" | "engine") && (v.is_string() || v.is_boolean() || v.is_number()))
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect();
            *baseline = Some(Value::Object(kept));
            Ok(())
        }
        Some(b) => d.request("engine.execute", json!({"command": "color.settings", "params": b})).map(drop),
    }
}

/// Problems a scenario has before it runs: an unknown setup, a step without exactly one known
/// action, an unknown `use`. Empty when it would load and start.
pub fn check(s: &Scenario, setups: &Setups) -> Vec<String> {
    fn steps(list: &[Value], label: &str, setups: &Setups, depth: usize, out: &mut Vec<String>) {
        for (i, step) in list.iter().enumerate() {
            let at = format!("{label} {}", i + 1);
            let Value::Object(map) = step else {
                out.push(format!("{at}: not a table"));
                continue;
            };
            if let Some(name) = map.get("use") {
                match name.as_str().and_then(|n| setups.get(n).map(|st| (n, st))) {
                    Some((n, st)) if depth < 8 => steps(st, &format!("setup {n} step"), setups, depth + 1, out),
                    Some(_) => out.push(format!("{at}: setups nested more than 8 deep")),
                    None => out.push(format!("{at}: no setup named {}", short(name, 60))),
                }
                continue;
            }
            let actions: Vec<&str> = ACTIONS.iter().copied().filter(|a| map.contains_key(*a)).collect();
            if actions.len() != 1 {
                out.push(format!("{at}: needs exactly one action, has {actions:?}"));
            }
            if let Some(op) = map.get("fs")
                && !op.as_str().is_some_and(|op| crate::files::OPS.contains(&op))
            {
                out.push(format!("{at}: fs = {} is not one of {}", short(op, 40), crate::files::OPS.join(", ")));
            }
            if let Err(e) = step_mods(step) {
                out.push(format!("{at}: {}", e.expected));
            }
        }
    }
    let mut out = Vec::new();
    if s.not_scriptable.is_some() {
        return out;
    }
    if let Some(name) = &s.setup {
        match setups.get(name) {
            Some(st) => steps(st, &format!("setup {name} step"), setups, 1, &mut out),
            None => out.push(format!("no setup named {name}")),
        }
    }
    if s.steps.is_empty() {
        out.push("no [[step]] (nothing would be checked)".into());
    }
    for k in &s.unknown_keys {
        out.push(format!("unknown key `{k}`"));
    }
    if let Some(roots) = &s.roots
        && roots.as_object().is_none_or(|o| o.keys().any(|k| k != "read" && k != "write"))
    {
        out.push(format!("roots = {} is not {{ read?, write? }}", short(roots, 80)));
    }
    steps(&s.steps, "step", setups, 0, &mut out);
    out.dedup();
    out
}

/// A failed step: where, the step, and why (boxed: results stay small).
type Located = Box<(String, String, StepError)>;

impl Runner<'_> {
    fn run_setup(&mut self, name: &str) -> Result<(), Located> {
        let steps =
            self.setups.get(name).cloned().ok_or_else(|| {
                Box::new((format!("setup {name}"), String::new(), fail(format!("a setup named `{name}` in a _setups file"), "none")))
            })?;
        self.depth += 1;
        if self.depth > 8 {
            return Err(Box::new((format!("setup {name}"), String::new(), fail("setups nested at most 8 deep", "more"))));
        }
        let r = self.run_steps(&steps, &format!("setup {name} step"));
        self.depth -= 1;
        r
    }

    fn run_steps(&mut self, steps: &[Value], label: &str) -> Result<(), Located> {
        for (i, step) in steps.iter().enumerate() {
            let at = format!("{label} {}", i + 1);
            if let Some(name) = step.get("use").and_then(Value::as_str) {
                self.run_setup(name)?;
                continue;
            }
            self.step(step, &at).map_err(|e| Box::new((at.clone(), short(step, 240), e)))?;
        }
        Ok(())
    }

    fn step(&mut self, raw: &Value, at: &str) -> Result<(), StepError> {
        let Value::Object(map) = raw else { return Err(fail("a table", short(raw, 80))) };
        let actions: Vec<&str> = ACTIONS.iter().copied().filter(|a| map.contains_key(*a)).collect();
        let [action] = actions[..] else {
            return Err(fail(format!("exactly one action ({})", ACTIONS.join(", ")), format!("{actions:?}")));
        };
        let step = self.substitute(raw)?;
        let arg = step.get(action).cloned().unwrap_or(Value::Null);
        let result = match action {
            "expect" => return self.expect(&arg),
            "wait_until" => return self.wait_until(&arg),
            "snapshot" => {
                let name = arg.get("name").and_then(Value::as_str).ok_or_else(|| fail("snapshot.name", "none"))?.to_string();
                let v = self.query(&arg)?;
                self.snaps.insert(name, v);
                return Ok(());
            }
            "screenshot" | "person" => {
                let n = self.shots.len() + 1;
                let file = format!("shots/{}-{n:02}.png", self.id);
                self.d.screenshot(&self.out_abs.join(&file)).map_err(|e| from_err("screenshot", e))?;
                let text = arg.as_str().unwrap_or_default().to_string();
                let (label, person) = if action == "person" { (at.to_string(), Some(text)) } else { (text, None) };
                self.shots.push(Shot { file, label, person });
                return Ok(());
            }
            _ => self.action(action, &arg, &step),
        };
        match (result, step.get("expect_error").and_then(Value::as_str)) {
            (Ok(v), None) => {
                if let Some(name) = step.get("save").and_then(Value::as_str) {
                    self.vars.insert(name.to_string(), v);
                }
                Ok(())
            }
            (Ok(v), Some(want)) => Err(fail(format!("an error containing \"{want}\""), format!("success: {}", short(&v, 200)))),
            (Err(e), Some(_)) if e.not_scriptable => Err(e),
            (Err(e), Some(want)) if e.actual.contains(want) => Ok(()),
            (Err(e), Some(want)) => Err(fail(format!("an error containing \"{want}\""), e.actual)),
            (Err(e), None) => Err(e),
        }
    }

    fn req(&mut self, method: &str, params: Value) -> Result<Value, StepError> {
        self.d.request(method, params).map_err(|e| from_err(method, e))
    }

    fn action(&mut self, action: &str, arg: &Value, step: &Value) -> Result<Value, StepError> {
        let params = || step.get("params").cloned().unwrap_or_else(|| json!({}));
        match action {
            "request" => {
                let m = arg.get("method").and_then(Value::as_str).ok_or_else(|| fail("request.method", "none"))?;
                self.req(m, arg.get("params").cloned().unwrap_or_else(|| json!({})))
            }
            "cmd" => {
                let id = arg.as_str().ok_or_else(|| fail("cmd = \"command.id\"", short(arg, 80)))?;
                self.req("engine.execute", json!({"command": id, "params": params()}))
            }
            "menu" => {
                let path = arg.as_str().ok_or_else(|| fail("menu = \"Menu › Item\"", short(arg, 80)))?;
                let (id, menu_params) = self.resolve_menu(path)?;
                let mut p = json!({"command": id});
                if let Some(mp) = menu_params {
                    p["params"] = mp;
                }
                self.req("ui.menu.invoke", p)
            }
            "key" => {
                let combo = arg.as_str().ok_or_else(|| fail("key = \"Shift+ArrowRight\"", short(arg, 80)))?;
                let p = parse_key(combo)?;
                let times = step.get("repeat").and_then(Value::as_u64).unwrap_or(1);
                let mut last = Value::Null;
                for _ in 0..times {
                    last = self.req("ui.key", p.clone())?;
                }
                Ok(last)
            }
            "text" => self.req("ui.text", json!({"text": arg})),
            "type_text" => {
                let text = arg.as_str().ok_or_else(|| fail("type_text = \"letters\"", short(arg, 80)))?;
                self.d.type_text(text).map_err(|e| from_err("type_text", e))?;
                Ok(Value::Null)
            }
            "native_answer" => self.d.answer_native(arg).map_err(|e| from_err("native_answer", e)),
            "tool" => self.req("ui.tool.select", json!({"tool": arg})),
            "click" => {
                let mut p = match arg {
                    Value::Array(xy) => json!({"x": xy.first(), "y": xy.get(1)}),
                    _ => arg.clone(),
                };
                need_object(&p, "click = [x, y] or { x, y, … }", arg)?;
                self.canvas_to_screen(&mut p, &[("x", "y")])?;
                merge_mods(&mut p, step)?;
                self.req("ui.click", p)
            }
            "drag" => {
                let mut p = arg.clone();
                need_object(&p, "drag = { x, y, toX, toY, … }", arg)?;
                self.canvas_to_screen(&mut p, &[("x", "y"), ("toX", "toY")])?;
                merge_mods(&mut p, step)?;
                self.req("ui.drag", p)
            }
            "hover" => {
                let mut p = match arg {
                    Value::Array(xy) => json!({"x": xy.first(), "y": xy.get(1)}),
                    _ => arg.clone(),
                };
                self.canvas_to_screen(&mut p, &[("x", "y")])?;
                self.hover(p)
            }
            "hover_label" => self.holding(step, |r| {
                let (x, y) = r.label_point(arg)?;
                r.hover(json!({"x": x, "y": y}))
            }),
            "fixture" => {
                let name = arg.as_str().ok_or_else(|| fail("fixture = \"<name>\"", short(arg, 80)))?;
                let as_name = step.get("as").and_then(Value::as_str);
                let path =
                    crate::fixtures::write(name, as_name, &self.out_abs.join("fixtures")).map_err(|e| fail(format!("fixture {name} written"), e))?;
                Ok(json!({"path": path.to_string_lossy()}))
            }
            "fs" => {
                let op = arg.as_str().ok_or_else(|| fail(format!("fs = one of {}", crate::files::OPS.join(", ")), short(arg, 80)))?;
                crate::files::action(op, &params(), &self.out_real).map_err(|e| from_err(&format!("fs {op}"), e))
            }
            "pointer" => {
                // An event may name a table cell (`cell = { row, col, fx, fy, dx, dy, … }`, as in
                // `click_cell`) instead of x and y.
                let mut p = arg.clone();
                if let Some(events) = p.get_mut("events").and_then(Value::as_array_mut) {
                    for e in events {
                        if let Some(at) = e.get("cell").cloned() {
                            let (x, y) = self.cell_point(&at)?;
                            e["x"] = json!(x);
                            e["y"] = json!(y);
                            if let Some(o) = e.as_object_mut() {
                                o.remove("cell");
                            }
                        }
                    }
                }
                self.req("ui.pointer", p)
            }
            "clipboard_set" => self.req("ui.clipboard.set", if arg.is_string() { json!({"text": arg}) } else { arg.clone() }),
            "paste" => self.req("ui.paste", if arg.is_string() { json!({"text": arg}) } else { arg.clone() }),
            "dialog_open" => self.req("ui.dialog.open", if arg.is_string() { json!({"id": arg}) } else { arg.clone() }),
            "dialog_set" => self.req("ui.dialog.set", arg.clone()),
            "dialog_confirm" => self.req("ui.dialog.confirm", json!({})),
            "dialog_cancel" => self.req("ui.dialog.cancel", json!({})),
            "caret" => {
                // The caret in a cell: the cell selected, then the caret to its text's start or end.
                let mut p = table_target(arg);
                p["row"] = arg.get("row").cloned().unwrap_or(json!(0));
                p["col"] = arg.get("col").cloned().unwrap_or(json!(0));
                let at = arg.get("at").and_then(Value::as_str).unwrap_or("end");
                let dir = match at {
                    "start" => "storyStart",
                    "end" => "storyEnd",
                    other => return Err(fail("caret.at = start | end", other)),
                };
                let r = self.req("engine.execute", json!({"command": "table.select", "params": p}))?;
                self.req("engine.execute", json!({"command": "text.move", "params": {"dir": dir}}))?;
                Ok(r)
            }
            "caret_paragraph" => {
                // The caret at the start or end of a story paragraph, by its index: offsets come from
                // the story's text (paragraphs are its "\n"-separated parts; offsets are UTF-8 bytes).
                let story = arg.get("story").cloned().ok_or_else(|| fail("caret_paragraph.story", "none"))?;
                let index =
                    arg.get("index").and_then(Value::as_u64).ok_or_else(|| fail("caret_paragraph.index (a number)", short(arg, 120)))? as usize;
                let at = arg.get("at").and_then(Value::as_str).unwrap_or("start");
                if !matches!(at, "start" | "end") {
                    return Err(fail("caret_paragraph.at = start | end", at));
                }
                let got = self.req("engine.execute", json!({"command": "story.get", "params": {"story": story}}))?;
                let text = got.get("text").and_then(Value::as_str).ok_or_else(|| fail("story.get text", short(&got, 120)))?;
                let mut start = 0;
                let mut para = None;
                for (i, p) in text.split('\n').enumerate() {
                    if i == index {
                        para = Some(p);
                        break;
                    }
                    start += p.len() + 1;
                }
                let para = para.ok_or_else(|| fail(format!("a paragraph {index}"), format!("{} paragraphs", text.split('\n').count())))?;
                let at = if at == "start" { start } else { start + para.len() };
                self.req("engine.execute", json!({"command": "text.select", "params": {"story": story, "anchor": at, "focus": at}}))
            }
            "select" => {
                let mut p = table_target(arg);
                for k in ["rows", "cols", "row", "col", "what"] {
                    if let Some(v) = arg.get(k) {
                        p[k] = v.clone();
                    }
                }
                self.req("engine.execute", json!({"command": "table.select", "params": p}))
            }
            "focus_label" => self.holding(step, |r| {
                let find = if arg.is_string() { json!({"name": arg}) } else { arg.clone() };
                let nodes = r.d.a11y().map_err(|e| from_err("a11y", e))?;
                let node = find_node(&nodes, &find).ok_or_else(|| fail(format!("a node {}", short(&find, 120)), "none in the accessibility tree"))?;
                let b: Vec<f32> = node
                    .get("bounds")
                    .and_then(Value::as_array)
                    .map(|b| b.iter().map(|v| v.as_f64().unwrap_or(0.0) as f32).collect())
                    .unwrap_or_default();
                let bounds: [f32; 4] = b.try_into().map_err(|_| fail("bounds on the node", short(&node, 160)))?;
                let text = |k: &str| node.get(k).and_then(Value::as_str).unwrap_or_default().to_string();
                let bounds = r.d.reveal(&text("role"), &text("name"), bounds, (0.5, 0.5)).map_err(|e| from_err("scroll into view", e))?;
                r.d.focus_node(&text("role"), &text("name"), bounds).map_err(|e| from_err("focus_label", e))?;
                Ok(Value::Null)
            }),
            "click_label" => {
                let (x, y) = self.label_point(arg)?;
                let mut p = json!({"x": x, "y": y});
                merge_mods(&mut p, step)?;
                self.req("ui.click", p)
            }
            "click_in" => {
                // A point inside a rect (`[x0, y0, x1, y1]`) at fractions `fx`, `fy` of its size:
                // in canvas space (document coordinates, through the active tool) or on screen.
                let r = arg
                    .get("rect")
                    .and_then(Value::as_array)
                    .filter(|r| r.len() == 4)
                    .ok_or_else(|| fail("click_in.rect = [x0, y0, x1, y1]", short(arg, 120)))?;
                let n = |i: usize| r.get(i).and_then(Value::as_f64).unwrap_or(0.0);
                let f = |k: &str| arg.get(k).and_then(Value::as_f64).unwrap_or(0.5);
                let (x, y) = (n(0) + (n(2) - n(0)) * f("fx"), n(1) + (n(3) - n(1)) * f("fy"));
                if arg.get("space").and_then(Value::as_str) == Some("screen") {
                    let mut p = json!({"x": x, "y": y});
                    merge_mods(&mut p, step)?;
                    self.req("ui.click", p)
                } else {
                    let mut p = json!({"events": [{"kind": "down", "x": x, "y": y}, {"kind": "up", "x": x, "y": y}]});
                    merge_mods(&mut p, step)?;
                    if let Some(o) = p.as_object_mut() {
                        o.remove("button");
                        o.remove("count");
                    }
                    self.req("ui.pointer", p)
                }
            }
            "click_cell" => {
                // A click at a point of a table cell's drawn rect (`table.layout`): through the
                // active tool in canvas space, or with `real = true` as real pointer input.
                let (x, y) = self.cell_point(arg)?;
                if arg.get("real").and_then(Value::as_bool) == Some(true) {
                    let mut p = json!({"x": x, "y": y, "space": "canvas"});
                    self.canvas_to_screen(&mut p, &[("x", "y")])?;
                    merge_mods(&mut p, step)?;
                    self.req("ui.click", p)
                } else {
                    let mut p = json!({"events": [{"kind": "down", "x": x, "y": y}, {"kind": "up", "x": x, "y": y}]});
                    merge_mods(&mut p, step)?;
                    if let Some(o) = p.as_object_mut() {
                        o.remove("button");
                        o.remove("count");
                    }
                    self.req("ui.pointer", p)
                }
            }
            "hover_cell" => {
                let (x, y) = self.cell_point(arg)?;
                let mut p = json!({"x": x, "y": y, "space": "canvas"});
                self.canvas_to_screen(&mut p, &[("x", "y")])?;
                self.hover(p)
            }
            "drag_cell" => {
                // A real drag from one cell point to another (`to = { … }`) or by an offset
                // (`by = [dx, dy]`); `mods` and `modsAt` as in `drag`.
                let from = arg.get("from").ok_or_else(|| fail("drag_cell.from = { row, col, … }", short(arg, 120)))?;
                let (x, y) = self.cell_point(from)?;
                let (tx, ty) = if let Some(to) = arg.get("to") {
                    self.cell_point(to)?
                } else {
                    let by = arg.get("by").and_then(Value::as_array).filter(|b| b.len() == 2);
                    let by = by.ok_or_else(|| fail("drag_cell.to = { … } or by = [dx, dy]", short(arg, 120)))?;
                    (x + by[0].as_f64().unwrap_or(0.0), y + by[1].as_f64().unwrap_or(0.0))
                };
                let mut p = json!({"x": x, "y": y, "toX": tx, "toY": ty, "space": "canvas"});
                for k in ["mods", "modsAt"] {
                    if let Some(v) = arg.get(k) {
                        p[k] = v.clone();
                    }
                }
                self.canvas_to_screen(&mut p, &[("x", "y"), ("toX", "toY")])?;
                merge_mods(&mut p, step)?;
                self.req("ui.drag", p)
            }
            other => Err(fail("a known action", other)),
        }
    }

    /// A point of a table cell's drawn rect on the spread, in canvas coordinates: `fx`, `fy`
    /// (fractions of the rect, default 0.5) plus `dx`, `dy` (points). The cell is named as in
    /// [`Self::cell_rect`]. `x_of = { … }` takes the x from another cell's point (the same fields).
    fn cell_point(&mut self, arg: &Value) -> Result<(f64, f64), StepError> {
        let [x0, y0, x1, y1] = self.cell_rect(arg)?;
        let f = |k: &str| arg.get(k).and_then(Value::as_f64);
        let mut x = x0 + (x1 - x0) * f("fx").unwrap_or(0.5) + f("dx").unwrap_or(0.0);
        if let Some(other) = arg.get("x_of") {
            x = self.cell_point(other)?.0;
        }
        Ok((x, y0 + (y1 - y0) * f("fy").unwrap_or(0.5) + f("dy").unwrap_or(0.0)))
    }

    /// A table cell's drawn rect `[x0, y0, x1, y1]` on the spread, in canvas coordinates, from
    /// `table.layout`. `arg` names the cell: `row`, `col`; `story`, `table` (default: the table the
    /// selection is in); `repeated` picks a repeated header or footer copy (default false); `frame`
    /// and `nth` choose among several fragments of the same cell.
    fn cell_rect(&mut self, arg: &Value) -> Result<[f64; 4], StepError> {
        let mut target = table_target(arg);
        if let Some(o) = target.as_object_mut() {
            o.remove("frame");
        }
        let layout = self.req("engine.execute", json!({"command": "table.layout", "params": target}))?;
        let num = |k: &str| arg.get(k).and_then(Value::as_u64);
        let (Some(row), Some(col)) = (num("row"), num("col")) else {
            return Err(fail("a cell { row, col, … }", short(arg, 160)));
        };
        let repeated = arg.get("repeated").and_then(Value::as_bool).unwrap_or(false);
        let frame = num("frame");
        let nth = num("nth").unwrap_or(0) as usize;
        let cell = layout
            .get("cells")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter(|c| {
                c.get("row").and_then(Value::as_u64) == Some(row)
                    && c.get("col").and_then(Value::as_u64) == Some(col)
                    && c.get("repeated").and_then(Value::as_bool).unwrap_or(false) == repeated
                    && frame.is_none_or(|f| c.get("frame").and_then(Value::as_u64) == Some(f))
            })
            .nth(nth)
            .ok_or_else(|| fail(format!("a drawn cell {}", short(arg, 160)), "none in table.layout"))?;
        let r: Vec<f64> =
            cell.get("rect").and_then(Value::as_array).map(|a| a.iter().map(|v| v.as_f64().unwrap_or(0.0)).collect()).unwrap_or_default();
        let page = cell.get("page").and_then(Value::as_u64).ok_or_else(|| fail("a cell on a page", short(cell, 200)))?;
        if r.len() != 4 {
            return Err(fail("a cell rect [x, y, w, h]", short(cell, 200)));
        }
        // The cell's rect is in its page's coordinates; the pointer takes the spread's.
        let doc = self.req("document.inspect", json!({}))?;
        let page_x = doc
            .get("spreads")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .flat_map(|s| s.get("pages").and_then(Value::as_array).into_iter().flatten())
            .find(|p| p.get("index").and_then(Value::as_u64) == Some(page))
            .and_then(|p| p.get("bounds").and_then(Value::as_array).and_then(|b| b.first()).and_then(Value::as_f64))
            .ok_or_else(|| fail(format!("page {page} in document.inspect"), "none"))?;
        Ok([page_x + r[0], r[1], page_x + r[0] + r[2], r[1] + r[3]])
    }

    /// The middle of the first accessibility node matching `arg` (a name, or fields to match), in
    /// screen points.
    fn label_point(&mut self, arg: &Value) -> Result<(f64, f64), StepError> {
        let mut find = if arg.is_string() { json!({"name": arg}) } else { arg.clone() };
        // `fx`, `fy`: the point's fractions of the node's bounds (default the middle), for nodes whose
        // middle is shared with another node, such as the edge proxy's lines.
        let frac = |find: &mut Value, k: &str| find.as_object_mut().and_then(|o| o.remove(k)).and_then(|v| v.as_f64()).unwrap_or(0.5);
        let (fx, fy) = (frac(&mut find, "fx"), frac(&mut find, "fy"));
        let nodes = self.d.a11y().map_err(|e| from_err("a11y", e))?;
        let node = find_node(&nodes, &find).ok_or_else(|| fail(format!("a node {}", short(&find, 120)), "none in the accessibility tree"))?;
        let b: Vec<f32> =
            node.get("bounds").and_then(Value::as_array).map(|b| b.iter().map(|v| v.as_f64().unwrap_or(0.0) as f32).collect()).unwrap_or_default();
        let bounds: [f32; 4] = b.try_into().map_err(|_| fail("bounds on the node", short(&node, 160)))?;
        // A row below the fold of its list is scrolled into view first, as a person scrolls to it.
        let text = |k: &str| node.get(k).and_then(Value::as_str).unwrap_or_default().to_string();
        let b = self.d.reveal(&text("role"), &text("name"), bounds, (fx as f32, fy as f32)).map_err(|e| from_err("scroll into view", e))?;
        let n = |i: usize| f64::from(b[i]);
        Ok((n(0) + (n(2) - n(0)) * fx, n(1) + (n(3) - n(1)) * fy))
    }

    /// Moves the real pointer to `p` (`{x, y}`, screen points) and waits out egui's tooltip delay
    /// (0.5 s after the pointer stops) with time to spare.
    fn hover(&mut self, p: Value) -> Result<Value, StepError> {
        self.req("ui.move", json!({"x": p.get("x"), "y": p.get("y")}))?;
        self.d.wait(HOVER_WAIT_S);
        Ok(Value::Null)
    }

    /// With `space = "canvas"`, turns each (x, y) key pair of `p` from canvas coordinates (the
    /// document coordinates `ui.pointer` and `table.goToRow` use) into screen points through the
    /// active view (`ui.inspect`'s `canvasRect` and `view`), so real pointer input lands on the
    /// same spot of the page whatever the window layout. Removes `space`.
    fn canvas_to_screen(&mut self, p: &mut Value, pairs: &[(&str, &str)]) -> Result<(), StepError> {
        let Some(obj) = p.as_object_mut() else { return Ok(()) };
        match obj.remove("space").as_ref().and_then(Value::as_str) {
            None | Some("screen") => return Ok(()),
            Some("canvas") => {}
            Some(other) => return Err(fail("space = \"screen\" or \"canvas\"", other)),
        }
        let ui = self.req("ui.inspect", json!({}))?;
        let rect = ui.get("canvasRect").and_then(Value::as_array).filter(|r| r.len() == 4).ok_or_else(|| fail("a canvas in ui.inspect", "none"))?;
        let view = ui.get("view").filter(|v| v.is_object()).ok_or_else(|| fail("a view in ui.inspect", "none"))?;
        if view.get("rotation").and_then(Value::as_u64).unwrap_or(0) % 4 != 0 {
            return Err(fail("an unrotated view for canvas-space pointer input", short(view, 120)));
        }
        let zoom = view.get("zoom").and_then(Value::as_f64).ok_or_else(|| fail("view.zoom", short(view, 120)))?;
        let origin = view.get("origin").ok_or_else(|| fail("view.origin", short(view, 120)))?;
        let coord = |k: &str, i: usize| origin.get(k).or_else(|| origin.get(i)).and_then(Value::as_f64).unwrap_or(0.0);
        let (ox, oy) = (coord("x", 0), coord("y", 1));
        let (left, top) = (rect[0].as_f64().unwrap_or(0.0), rect[1].as_f64().unwrap_or(0.0));
        for (kx, ky) in pairs {
            if let (Some(x), Some(y)) = (obj.get(*kx).and_then(Value::as_f64), obj.get(*ky).and_then(Value::as_f64)) {
                obj.insert(kx.to_string(), json!(left + (x - ox) * zoom));
                obj.insert(ky.to_string(), json!(top + (y - oy) * zoom));
            }
        }
        Ok(())
    }

    /// `Menu › Sub › Item` to the menu entry's command id and the params the entry carries.
    fn resolve_menu(&mut self, path: &str) -> Result<(String, Option<Value>), StepError> {
        if self.menus.is_none() {
            let menus = self.req("ui.menu.list", json!({}))?;
            let commands = self.req("engine.commands", json!({}))?;
            self.menus = Some((menus, commands));
        }
        let Some((menus, commands)) = &self.menus else { unreachable!() };
        let norm = |s: &str| s.trim().trim_end_matches('…').trim_end_matches("...").trim().to_lowercase();
        let parts: Vec<String> = path.split(['›', '>']).map(norm).collect();
        let Some((leaf, dirs)) = parts.split_last() else { return Err(fail("a menu path", path)) };
        let label_of = |id: &str| {
            commands
                .as_array()
                .and_then(|a| a.iter().find(|c| c.get("id").and_then(Value::as_str) == Some(id)))
                .and_then(|c| c.get("label").and_then(Value::as_str))
                .map(str::to_string)
        };
        for top in menus.as_array().into_iter().flatten() {
            let (Some(name), Some(entries)) = (top.get(0).and_then(Value::as_str), top.get(1).and_then(Value::as_array)) else { continue };
            let mut stack = vec![norm(name)];
            for e in entries.iter().filter_map(Value::as_str) {
                if let Some(sub) = e.strip_prefix('>') {
                    stack.push(norm(sub));
                } else if e == "<" {
                    stack.pop();
                } else if let Some((_, rest)) = e.split_once(':') {
                    let mut it = rest.splitn(3, '|');
                    let id = it.next().unwrap_or_default();
                    let label = it.next().map(str::to_string).or_else(|| label_of(id)).unwrap_or_default();
                    if stack == dirs && norm(&label) == *leaf {
                        let params = it.next().and_then(|p| serde_json::from_str(p).ok());
                        return Ok((id.to_string(), params));
                    }
                }
            }
        }
        Err(fail(format!("a menu item {path}"), "no such item in the menus"))
    }

    fn query(&mut self, q: &Value) -> Result<Value, StepError> {
        let name = q.get("query").and_then(Value::as_str).ok_or_else(|| fail("query = \"…\"", short(q, 120)))?;
        let params = q.get("params").cloned().unwrap_or_else(|| json!({}));
        let v = match name {
            "a11y" => {
                let nodes = self.d.a11y().map_err(|e| from_err("a11y", e))?;
                match q.get("find") {
                    Some(f) => find_node(&nodes, f).unwrap_or(Value::Null),
                    None => Value::Array(nodes),
                }
            }
            "tab_walk" => {
                // The app's own focus runtime decides where Tab goes, so the walk presses the key and
                // reads the focused node after each press, until focus comes back to the first one.
                let p = parse_key(params.get("key").and_then(Value::as_str).unwrap_or("Tab"))?;
                let max = params.get("max").and_then(Value::as_u64).unwrap_or(60);
                let mut walk: Vec<Value> = Vec::new();
                let mut first = None;
                for _ in 0..max {
                    self.req("ui.key", p.clone())?;
                    let nodes = self.d.a11y().map_err(|e| from_err("a11y", e))?;
                    let focused = nodes.iter().find(|n| n.get("focused") == Some(&Value::Bool(true)));
                    let at = focused.map(|n| json!({"role": n.get("role"), "name": n.get("name"), "bounds": n.get("bounds")}));
                    if at.is_some() && at == first {
                        break;
                    }
                    first = first.or_else(|| at.clone());
                    walk.push(focused.map_or(Value::Null, |n| json!({"role": n.get("role"), "name": n.get("name")})));
                }
                Value::Array(walk)
            }
            "announcements" => json!(self.d.announcements().map_err(|e| from_err("announcements", e))?),
            "native_dialogs" => json!(self.d.native_dialogs().map_err(|e| from_err("native_dialogs", e))?),
            "window" => self.d.window().map_err(|e| from_err("window", e))?,
            "cursor" => self.d.cursor().map_err(|e| from_err("cursor", e))?,
            "clipboard" => json!(self.d.clipboard_out().map_err(|e| from_err("clipboard", e))?),
            "selection" => self.req("document.inspect", json!({}))?.get("selection").cloned().unwrap_or(Value::Null),
            "zip_entry" => crate::exports::zip_entry(&params).map_err(|e| from_err("zip_entry", e))?,
            "pdf_text" => crate::exports::pdf_text(&params).map_err(|e| from_err("pdf_text", e))?,
            "file" => crate::files::read(&params, &self.out_real).map_err(|e| from_err("file", e))?,
            "document" => self.req("document.inspect", json!({}))?,
            "cell_rect" => {
                let [x0, y0, x1, y1] = self.cell_rect(&params)?;
                json!({"x0": x0, "y0": y0, "x1": x1, "y1": y1})
            }
            m if ["ui.", "document.", "engine.", "app.", "agent."].iter().any(|p| m.starts_with(p)) => match self.req(m, params.clone()) {
                // `document.history` and the like are engine queries, not control methods.
                Err(e) if m.starts_with("document.") && e.actual.contains("unknown method") => {
                    self.req("engine.execute", json!({"command": m, "params": params}))?
                }
                r => r?,
            },
            cmd => self.req("engine.execute", json!({"command": cmd, "params": params}))?,
        };
        Ok(v)
    }

    fn expect(&mut self, e: &Value) -> Result<(), StepError> {
        // `error = "…"`: the query must fail with that text.
        let want_error = e.get("error").map(|w| w.as_str().unwrap_or_default().to_string());
        // `saved = "name"`: check a result kept earlier with `save`, without running a query.
        let queried = match e.get("saved").and_then(Value::as_str) {
            Some(n) => self.vars.get(n).cloned().ok_or_else(|| fail(format!("a saved value {n}"), "none saved")),
            None => self.query(e),
        };
        let v = match (queried, want_error) {
            (Ok(v), None) => v,
            (Ok(v), Some(want)) => return Err(fail(format!("an error containing \"{want}\""), format!("success: {}", short(&v, 200)))),
            (Err(err), Some(want)) if !err.not_scriptable => {
                return if err.actual.contains(&want) { Ok(()) } else { Err(fail(format!("an error containing \"{want}\""), err.actual)) };
            }
            (Err(err), _) => return Err(err),
        };
        // `save = "name"` keeps the whole result for later `$name/pointer` references.
        if let Some(name) = e.get("save").and_then(Value::as_str) {
            self.vars.insert(name.to_string(), v.clone());
        }
        // `{$name/pointer}` segments of the path are taken from saved values.
        let path = self.expand_path(e.get("path").and_then(Value::as_str).unwrap_or(""))?;
        let path = path.as_str();
        let actual = v.pointer(path).cloned();
        let shown = |a: &Option<Value>| a.as_ref().map_or("nothing at that path".to_string(), |a| short(a, 300));
        let at = if path.is_empty() { String::new() } else { format!("{path} ") };
        // A snapshot by name: the same path in it, or `name/pointer` for another place in it.
        let snap = |name: &Value| -> Result<Option<Value>, StepError> {
            let n = name.as_str().ok_or_else(|| fail("a snapshot name", short(name, 60)))?;
            let (n, ptr) = n.split_once('/').map_or((n, path.to_string()), |(n, p)| (n, format!("/{p}")));
            let s = self.snaps.get(n).ok_or_else(|| fail(format!("a snapshot named {n}"), "none taken"))?;
            Ok(s.pointer(&ptr).cloned())
        };
        // `corners = true`: an array rect is `[x0, y0, x1, y1]` (accessibility bounds), not `[x, y, w, h]`.
        let corners = e.get("corners").and_then(Value::as_bool).unwrap_or(false);
        let mut checked = false;
        for (k, want) in e.as_object().into_iter().flatten() {
            let ok = match k.as_str() {
                "query" | "saved" | "save" | "params" | "path" | "find" | "note" | "corners" => continue,
                "equals" => actual.as_ref().is_some_and(|a| json_eq(a, want)),
                "not_equals" => actual.as_ref().is_some_and(|a| !json_eq(a, want)),
                "contains" => actual.as_ref().is_some_and(|a| contains(a, want)),
                "not_contains" => actual.as_ref().is_some_and(|a| !contains(a, want)),
                "exists" => actual.as_ref().is_some_and(|a| !a.is_null()) == want.as_bool().unwrap_or(true),
                "length" => actual.as_ref().and_then(length).map(|n| n as f64) == want.as_f64(),
                "changed" => actual != snap(want)?,
                "same" => actual.is_some() && actual == snap(want)?,
                "greater" | "less" => {
                    let bound = if want.is_string() { snap(want)?.and_then(|v| v.as_f64()) } else { want.as_f64() };
                    match (actual.as_ref().and_then(Value::as_f64), bound) {
                        (Some(a), Some(b)) => (k == "greater" && a - b > NUM_TOLERANCE) || (k == "less" && b - a > NUM_TOLERANCE),
                        _ => false,
                    }
                }
                "inside" | "overlaps" | "outside" => {
                    let other = if want.is_string() { snap(want)? } else { Some(want.clone()) };
                    match (actual.as_ref().and_then(|a| rect_of(a, corners)), other.as_ref().and_then(|o| rect_of(o, corners))) {
                        (Some(a), Some(b)) => rect_relation(k, a, b),
                        (_, None) => return Err(fail(format!("{k}: a rect [x, y, w, h] or {{x0, y0, x1, y1}}"), short(want, 120))),
                        _ => false,
                    }
                }
                "order" | "in_a_row" => match (actual.as_ref(), want) {
                    (Some(Value::Array(items)), Value::Array(wanted)) => in_order(items, wanted, k == "in_a_row"),
                    (_, Value::Array(_)) => false,
                    _ => return Err(fail(format!("{k} = [a list of elements]"), short(want, 120))),
                },
                other => {
                    return Err(fail(
                        "a known check (equals, not_equals, contains, not_contains, exists, length, changed, same, greater, less, inside, overlaps, outside, order, in_a_row)",
                        other,
                    ));
                }
            };
            checked = true;
            if !ok {
                let want_shown = match k.as_str() {
                    "changed" | "same" | "greater" | "less" | "inside" | "overlaps" | "outside" if want.is_string() => {
                        format!("{at}{k} {} ({})", want.as_str().unwrap_or_default(), shown(&snap(want)?))
                    }
                    _ => format!("{at}{k} {}", short(want, 300)),
                };
                // A list of objects without the wanted one: show the closest element, cut to the wanted keys.
                let got = match (k.as_str(), actual.as_ref(), want) {
                    ("contains", Some(Value::Array(items)), Value::Object(_)) => {
                        closest(items, want).map_or_else(|| shown(&actual), |c| format!("closest element {}", short(&c, 300)))
                    }
                    _ => shown(&actual),
                };
                return Err(StepError { full: Some(v.clone()), ..fail(want_shown, got) });
            }
        }
        if !checked {
            return Err(fail("a check in expect", "none"));
        }
        Ok(())
    }

    /// `{$name/pointer}` segments of a JSON pointer replaced by that saved value (a string or a
    /// number), escaped as a pointer segment: `/states/{$item/id}`.
    fn expand_path(&self, path: &str) -> Result<String, StepError> {
        let mut out = String::new();
        let mut rest = path;
        while let Some(i) = rest.find("{$") {
            out.push_str(&rest[..i]);
            let after = &rest[i + 1..];
            let end = after.find('}').ok_or_else(|| fail("a closing } in the path", path))?;
            let key = match self.substitute(&Value::String(after[..end].to_string()))? {
                Value::String(s) => s,
                Value::Number(n) => n.to_string(),
                other => return Err(fail(format!("a string or number for {{{}}} in the path", &after[..end]), short(&other, 80))),
            };
            out.push_str(&key.replace('~', "~0").replace('/', "~1"));
            rest = &after[end + 1..];
        }
        out.push_str(rest);
        Ok(out)
    }

    /// `wait_until = { query, path?, <checks>, frames?, seconds? }`: the expectation, tried again
    /// after each frame until it holds; at most `frames` tries (default 120), or for `seconds` of
    /// real time when given. Fails with the last value seen.
    fn wait_until(&mut self, arg: &Value) -> Result<(), StepError> {
        let mut e = arg.clone();
        let o = e.as_object_mut().ok_or_else(|| fail("wait_until = { query, path?, <checks>, frames? }", short(arg, 120)))?;
        let frames = match o.remove("frames") {
            None => WAIT_FRAMES,
            Some(v) => v.as_u64().filter(|n| *n > 0).ok_or_else(|| fail("frames = a positive whole number", short(&v, 40)))?,
        };
        let seconds = match o.remove("seconds") {
            None => None,
            Some(v) => Some(v.as_f64().filter(|s| *s > 0.0).ok_or_else(|| fail("seconds = a positive number", short(&v, 40)))?),
        };
        let started = std::time::Instant::now();
        let mut tries = 0u64;
        loop {
            match self.expect(&e) {
                Ok(()) => return Ok(()),
                Err(err) if err.not_scriptable => return Err(err),
                Err(err) => {
                    tries += 1;
                    let over = match seconds {
                        Some(s) => started.elapsed().as_secs_f64() >= s,
                        None => tries >= frames,
                    };
                    if over {
                        let limit = seconds.map_or(format!("{frames} frames"), |s| format!("{s} s"));
                        return Err(StepError {
                            expected: format!("{} within {limit}", err.expected),
                            actual: format!("{} (last seen, after {tries} tries)", err.actual),
                            ..err
                        });
                    }
                    self.d.wait(1.0 / 60.0);
                }
            }
        }
    }

    /// Runs `f` with the step's `mods` held on every frame, for actions that send no pointer or key
    /// event of their own to carry them (`focus_label`, `hover_label`).
    fn holding(&mut self, step: &Value, f: impl FnOnce(&mut Self) -> Result<Value, StepError>) -> Result<Value, StepError> {
        let m = step_mods(step)?;
        let held = Held { shift: m.contains(&"shift"), alt: m.contains(&"alt"), cmd: m.contains(&"cmd"), ctrl: m.contains(&"ctrl") };
        if !held.any() {
            return f(self);
        }
        self.d.hold(held).map_err(|e| from_err("mods", e))?;
        let r = f(self);
        let _ = self.d.hold(Held::default());
        r
    }

    /// The scenario's `roots = { read?, write? }`: its requests run as an agent's confined to those
    /// folders, each list `["$out"]` when not given. Folders under `$out` are made first.
    fn apply_roots(&mut self, roots: Option<&Value>) -> Result<(), Located> {
        let Some(given) = roots else { return Ok(()) };
        let located = |e: StepError| Box::new(("roots".to_string(), short(given, 160), e));
        let v = self.substitute(given).map_err(located)?;
        let mut lists = Vec::new();
        for k in ["read", "write"] {
            let list: Vec<PathBuf> = match v.get(k) {
                None => vec![self.out_abs.clone()],
                Some(Value::Array(a)) => a.iter().filter_map(Value::as_str).map(PathBuf::from).collect(),
                Some(other) => return Err(located(fail(format!("roots.{k} = [folders]"), short(other, 80)))),
            };
            for p in list.iter().filter(|p| p.starts_with(&self.out_abs)) {
                std::fs::create_dir_all(p).map_err(|e| located(fail(format!("{} made", p.display()), e.to_string())))?;
            }
            lists.push(list);
        }
        let write = lists.pop().unwrap_or_default();
        let read = lists.pop().unwrap_or_default();
        self.d.set_roots(Some(&Roots { read, write })).map_err(|e| located(from_err("roots", e)))
    }

    /// `"$name"` and `"$name/json/pointer"` strings anywhere in the step become saved values.
    fn substitute(&self, v: &Value) -> Result<Value, StepError> {
        Ok(match v {
            // `$out` is the scenario's output folder: `"$out/book.epub"`.
            Value::String(s) if s == "$out" || s.starts_with("$out/") => Value::String(format!("{}{}", self.out_abs.display(), &s[4..])),
            // TOML has no null: `"$null"` stands for JSON null.
            Value::String(s) if s == NULL_TOKEN => Value::Null,
            Value::String(s) if s.starts_with('$') && s.len() > 1 => {
                let rest = &s[1..];
                let (name, ptr) = rest.find('/').map_or((rest, ""), |i| (&rest[..i], &rest[i..]));
                let ptr = self.expand_path(ptr)?;
                let base = self.vars.get(name).ok_or_else(|| fail(format!("a saved value ${name}"), "none saved"))?;
                // A saved null stays null.
                base.pointer(&ptr).cloned().ok_or_else(|| fail(format!("{ptr} in ${name}"), short(base, 160)))?
            }
            Value::Array(a) => Value::Array(a.iter().map(|x| self.substitute(x)).collect::<Result<_, _>>()?),
            Value::Object(o) => {
                let mut m = Map::new();
                for (k, x) in o {
                    m.insert(k.clone(), self.substitute(x)?);
                }
                Value::Object(m)
            }
            other => other.clone(),
        })
    }
}

/// The string that stands for JSON null in step values (TOML has no null).
const NULL_TOKEN: &str = "$null";

/// Tries a `wait_until` makes when it gives no `frames`.
const WAIT_FRAMES: u64 = 120;

/// Seconds a hover waits: egui shows a tooltip 0.5 s after the pointer comes to rest.
const HOVER_WAIT_S: f32 = 1.0;

/// `story` and `table` of a caret or select step, when it names them.
fn table_target(arg: &Value) -> Value {
    let mut p = json!({});
    for k in ["story", "table", "frame"] {
        if let Some(v) = arg.get(k) {
            p[k] = v.clone();
        }
    }
    p
}

/// Fails a step whose pointer argument isn't a table.
fn need_object(p: &Value, expected: &str, arg: &Value) -> Result<(), StepError> {
    if p.is_object() { Ok(()) } else { Err(fail(expected, short(arg, 80))) }
}

/// The step's `button` and `count`, and its modifier flags as `mods` (held from the press; a
/// `mods` the action already gives keeps its own keys).
fn merge_mods(p: &mut Value, step: &Value) -> Result<(), StepError> {
    let listed = step_mods(step)?;
    // A non-table value is rejected by the action or by the request; indexing it would panic.
    if !p.is_object() {
        return Ok(());
    }
    for k in ["button", "count"] {
        if let Some(v) = step.get(k) {
            p[k] = v.clone();
        }
    }
    for k in ["shift", "alt", "cmd", "ctrl"] {
        if let Some(v) = step.get(k) {
            if !p.get("mods").is_some_and(Value::is_object) {
                p["mods"] = json!({});
            }
            if p["mods"].get(k).is_none() {
                p["mods"][k] = v.clone();
            }
        }
    }
    for k in listed {
        if !p.get("mods").is_some_and(Value::is_object) {
            p["mods"] = json!({});
        }
        if p["mods"].get(k).is_none() {
            p["mods"][k] = json!(true);
        }
    }
    Ok(())
}

/// The step's `mods = ["cmd", "shift", "alt", "ctrl"]`: modifier keys held for the action (`cmd`
/// is the platform's command key). A field of its own, since `cmd = …` is the engine-command action.
fn step_mods(step: &Value) -> Result<Vec<&'static str>, StepError> {
    let Some(list) = step.get("mods") else { return Ok(vec![]) };
    let names = list.as_array().ok_or_else(|| fail("mods = [\"cmd\", \"shift\", \"alt\", \"ctrl\"]", short(list, 80)))?;
    names
        .iter()
        .map(|n| match n.as_str().map(str::to_lowercase).as_deref() {
            Some("shift") => Ok("shift"),
            Some("alt" | "option") => Ok("alt"),
            Some("cmd" | "command") => Ok("cmd"),
            Some("ctrl" | "control") => Ok("ctrl"),
            _ => Err(fail("mods names: cmd, shift, alt, ctrl", short(n, 40))),
        })
        .collect()
}

/// A rect as `[x0, y0, x1, y1]` with x0 ≤ x1 and y0 ≤ y1: an array `[x, y, w, h]` (or `[x0, y0,
/// x1, y1]` with `corners`), or an object `{x0, y0, x1, y1}`, `{x, y, w, h}` or `{x, y, width, height}`.
fn rect_of(v: &Value, corners: bool) -> Option<[f64; 4]> {
    let n = |k: &str| v.get(k).and_then(Value::as_f64);
    let [x0, y0, x1, y1] = match v {
        Value::Array(a) if a.len() == 4 => {
            let a: Vec<f64> = a.iter().map(Value::as_f64).collect::<Option<_>>()?;
            if corners { [a[0], a[1], a[2], a[3]] } else { [a[0], a[1], a[0] + a[2], a[1] + a[3]] }
        }
        Value::Object(_) => {
            if let (Some(x0), Some(y0), Some(x1), Some(y1)) = (n("x0"), n("y0"), n("x1"), n("y1")) {
                [x0, y0, x1, y1]
            } else {
                let (x, y) = (n("x")?, n("y")?);
                let (w, h) = (n("w").or_else(|| n("width"))?, n("h").or_else(|| n("height"))?);
                [x, y, x + w, y + h]
            }
        }
        _ => return None,
    };
    Some([x0.min(x1), y0.min(y1), x0.max(x1), y0.max(y1)])
}

/// `inside`: `a` lies within `b` (edges may touch); `overlaps`: they share area, a rule (zero width
/// or height) counting when it runs through the other's inside; `outside`: they don't overlap.
fn rect_relation(kind: &str, a: [f64; 4], b: [f64; 4]) -> bool {
    let t = NUM_TOLERANCE;
    // Along one axis: a point (zero length) must lie strictly inside the other span.
    let axis = |a0: f64, a1: f64, b0: f64, b1: f64| if a1 - a0 <= t { a0 > b0 + t && a0 < b1 - t } else { a0 < b1 - t && b0 < a1 - t };
    let overlaps = axis(a[0], a[2], b[0], b[2]) && axis(a[1], a[3], b[1], b[3]);
    match kind {
        "inside" => a[0] >= b[0] - t && a[1] >= b[1] - t && a[2] <= b[2] + t && a[3] <= b[3] + t,
        "overlaps" => overlaps,
        _ => !overlaps,
    }
}

/// Whether each of `wanted` is in `items` (an element matching as in `contains`), in that order;
/// with `adjacent`, each right after the one before. In an accessibility dump (nodes with
/// `role` and `parent`), what lies inside a matching node and unnamed `GenericContainer` nodes
/// don't count as between: a list wraps each option in a container and gives a row child nodes.
fn in_order(items: &[Value], wanted: &[Value], adjacent: bool) -> bool {
    let matches = |x: &Value, w: &Value| subset(x, w);
    if wanted.is_empty() {
        return true;
    }
    if adjacent {
        let dump = items.iter().all(|x| x.get("role").is_some() && x.get("parent").is_some());
        let wanted_at = |i: usize| wanted.iter().any(|w| matches(&items[i], w));
        let parent = |i: usize| items[i].get("parent").and_then(Value::as_u64).map(|p| p as usize).filter(|p| *p < i);
        let inside_wanted = |i: usize| std::iter::successors(parent(i), |p| parent(*p)).any(wanted_at);
        let wrapper = |x: &Value| x.get("role").and_then(Value::as_str) == Some("GenericContainer") && x.get("name").is_none_or(Value::is_null);
        let items: Vec<&Value> =
            items.iter().enumerate().filter(|(i, x)| !dump || wanted_at(*i) || !(wrapper(x) || inside_wanted(*i))).map(|(_, x)| x).collect();
        return (0..items.len()).any(|start| wanted.iter().enumerate().all(|(j, w)| items.get(start + j).is_some_and(|x| matches(x, w))));
    }
    let mut from = 0;
    for w in wanted {
        match items[from..].iter().position(|x| matches(x, w)) {
            Some(i) => from += i + 1,
            None => return false,
        }
    }
    true
}

/// `"Shift+Alt+ArrowRight"` to `ui.key` params. `Cmd` is the platform's command key (Ctrl off
/// macOS).
fn parse_key(combo: &str) -> Result<Value, StepError> {
    let mut p = json!({});
    let parts: Vec<&str> = if combo == "+" || combo.ends_with("++") { vec![combo.trim_end_matches('+'), "Plus"] } else { combo.split('+').collect() };
    let Some((key, mods)) = parts.split_last() else { return Err(fail("a key", combo)) };
    for m in mods.iter().filter(|m| !m.is_empty()) {
        let k = match m.to_lowercase().as_str() {
            "shift" => "shift",
            "alt" | "option" | "opt" => "alt",
            "cmd" | "command" => "cmd",
            "ctrl" | "control" => "ctrl",
            other => return Err(fail("Shift, Alt, Cmd or Ctrl", other)),
        };
        p[k] = json!(true);
    }
    p["key"] = json!(key);
    Ok(p)
}

/// The first node whose fields match `find`: `role` and `name` exactly, `name_contains` as a
/// substring, any other field by equality.
fn find_node(nodes: &[Value], find: &Value) -> Option<Value> {
    let f = find.as_object()?;
    nodes
        .iter()
        .find(|n| {
            f.iter().all(|(k, want)| match k.as_str() {
                "name_contains" => n.get("name").and_then(Value::as_str).zip(want.as_str()).is_some_and(|(a, b)| a.contains(b)),
                _ => n.get(k).is_some_and(|a| json_eq(a, want)),
            })
        })
        .cloned()
}

/// How far apart two numbers may be and still compare equal: the engine stores many values as f32,
/// so a tint of 0.2 reads back as 0.20000000298.
const NUM_TOLERANCE: f64 = 1e-5;

fn json_eq(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => match (x.as_f64(), y.as_f64()) {
            (Some(x), Some(y)) => (x - y).abs() <= NUM_TOLERANCE,
            _ => x == y,
        },
        (Value::Array(x), Value::Array(y)) => x.len() == y.len() && x.iter().zip(y).all(|(x, y)| json_eq(x, y)),
        (Value::Object(x), Value::Object(y)) => x.len() == y.len() && x.iter().all(|(k, v)| y.get(k).is_some_and(|w| json_eq(v, w))),
        _ => a == b,
    }
}

/// Every key of `want` is in `a` with a matching value.
fn subset(a: &Value, want: &Value) -> bool {
    match (a, want) {
        (Value::Object(x), Value::Object(y)) => y.iter().all(|(k, w)| x.get(k).is_some_and(|v| subset(v, w))),
        _ => json_eq(a, want),
    }
}

fn contains(a: &Value, want: &Value) -> bool {
    match a {
        Value::String(s) => want.as_str().is_some_and(|w| s.contains(w)),
        Value::Array(items) => items.iter().any(|x| subset(x, want) || (x.is_string() && want.is_string() && contains(x, want))),
        Value::Object(_) => subset(a, want),
        _ => false,
    }
}

/// The object in `items` that matches most of `want`'s keys (at least one), with only those keys.
fn closest(items: &[Value], want: &Value) -> Option<Value> {
    let keys = want.as_object()?;
    let score = |x: &Value| keys.iter().filter(|(k, w)| x.get(k.as_str()).is_some_and(|v| subset(v, w))).count();
    let best = items.iter().filter(|x| x.is_object()).max_by_key(|x| score(x)).filter(|x| score(x) > 0)?;
    Some(Value::Object(keys.keys().filter_map(|k| best.get(k).map(|v| (k.clone(), v.clone()))).collect()))
}

fn length(v: &Value) -> Option<usize> {
    match v {
        Value::Array(a) => Some(a.len()),
        Value::String(s) => Some(s.chars().count()),
        Value::Object(o) => Some(o.len()),
        _ => None,
    }
}

/// A value on one line, cut at `max` characters.
pub fn short(v: &Value, max: usize) -> String {
    let s = match v {
        Value::String(s) => format!("{s:?}"),
        _ => v.to_string(),
    };
    if s.chars().count() > max { format!("{}…", s.chars().take(max).collect::<String>()) } else { s }
}
