//! The app hosted in this process, as `examples/ui_shot.rs` hosts it: an `egui_kittest` harness
//! with offscreen wgpu, the window's control channel and its raw-input hook. Frames are stepped
//! one at a time, so a request waits for its reply and for its queued input instead of sleeping.
//! Only screenshots render: between them the frames' texture uploads are submitted without
//! drawing (see [`InProcess::flush_uploads`]).

use crate::driver::{Driver, Held, Roots, unwrap_reply};
use designcraft_engine::Session;
use designcraft_engine::clipboard::OwnCopy;
use designcraft_ui_egui::control::AgentScope;
use designcraft_ui_egui::{ControlRequest, DesignApp, Services};
use egui::accesskit::{Live, Role, Toggled};
use egui_kittest::kittest::NodeT;
use serde_json::{Value, json};
use std::cell::RefCell;
use std::collections::HashMap;
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

/// Frames a request may take to be answered.
const REPLY_FRAMES: usize = 600;
/// Frames the queued input of one request may take to be delivered.
const DRAIN_FRAMES: usize = 20_000;
/// Quiet frames after the last injected event before a request counts as settled.
const QUIET_FRAMES: usize = 3;
/// Frames a scroll into view may take to come to rest.
const SCROLL_FRAMES: usize = 120;
/// Real time a request's end waits at most for the canvas's background render and image decodes.
const BACKGROUND_WAIT: std::time::Duration = std::time::Duration::from_secs(5);
/// Real time without a finished image decode after which images still pending count as stuck.
const IMAGES_QUIET: std::time::Duration = std::time::Duration::from_millis(300);

/// The test clipboard: what the app last copied, and every text it copied.
#[derive(Default)]
struct Clip {
    text: Option<String>,
    own: Option<OwnCopy>,
    log: Vec<String>,
    /// Another application copied (`ui.clipboard.set`): the system clipboard no longer holds a copy
    /// made here. Until then it is taken to, as a person's Copy leaves it, because control's own
    /// Copy never writes the system clipboard but the menu paths of Paste After and Paste Before
    /// check it.
    foreign: bool,
    /// What the emulated system clipboard reports as this app's copy.
    held: Option<OwnCopy>,
}

pub struct InProcess {
    harness: egui_kittest::Harness<'static, DesignApp>,
    tx: std::sync::mpsc::Sender<ControlRequest>,
    clip: Rc<RefCell<Clip>>,
    /// Announcement texts not yet read, and the status node's parts on the last frame.
    announced: Vec<String>,
    status_parts: Vec<String>,
    /// The agent scope requests are sent with (`Driver::set_roots`); `None`: the person's channel.
    scope: Option<Arc<AgentScope>>,
    window: Window,
    /// The harness renderer's device and queue, shared with it.
    gpu: egui_wgpu::RenderState,
}

/// The window's close requests, as eframe would handle them: a `Close` viewport command becomes a
/// close request on the next frame, and the window closes unless that frame answers `CancelClose`.
#[derive(Default)]
struct Window {
    requests: u32,
    /// Deliver a close request on the next frame.
    deliver: bool,
    closed: bool,
}

impl InProcess {
    /// A fresh window with no document open, `width`×`height` points at 2×.
    pub fn new(width: f32, height: f32) -> Self {
        let clip = Rc::new(RefCell::new(Clip {
            held: Some(OwnCopy::Text(Arc::new(designcraft_doc::Story::new(designcraft_doc::StoryId(0))))),
            ..Default::default()
        }));
        let services = Services {
            write: Some(Box::new(|p: &str, b: &[u8]| std::fs::write(p, b).map_err(|e| e.to_string()))),
            read: Some(Box::new(|p: &str| std::fs::read(p).map_err(|e| e.to_string()))),
            clipboard_text: Some(Box::new({
                let clip = clip.clone();
                move || clip.borrow().text.clone()
            })),
            clipboard_write: Some(Box::new({
                let clip = clip.clone();
                move |formats, own| {
                    let mut c = clip.borrow_mut();
                    if let Some(t) = &formats.text {
                        c.log.push(t.clone());
                    }
                    c.text = formats.text;
                    c.own = own;
                }
            })),
            clipboard_own: Some(Box::new({
                let clip = clip.clone();
                move || {
                    let c = clip.borrow();
                    if c.foreign { None } else { c.own.clone().or_else(|| c.held.clone()) }
                }
            })),
            ..Default::default()
        };
        let (tx, rx) = std::sync::mpsc::channel::<ControlRequest>();
        let mut app = DesignApp::new(Session::new(), services).with_control(rx);
        app.integrated_titlebar = cfg!(target_os = "macos");
        app.custom_titlebar = cfg!(target_os = "windows");
        // The craft UI framework's runtime goes on the context before its first pass, as the desktop shell does.
        let ctx = egui::Context::default();
        app.install_framework(&ctx);
        let ready = Arc::new(AtomicBool::new(false));
        let gpu = egui_kittest::wgpu::create_render_state(egui_kittest::wgpu::default_wgpu_setup(), egui_wgpu::RendererOptions::PREDICTABLE);

        let mut harness = egui_kittest::Harness::builder()
            .with_context(ctx)
            .with_size(egui::vec2(width, height))
            .with_step_dt(1.0 / 60.0)
            .with_pixels_per_point(2.0)
            .with_max_steps(1_000_000)
            .renderer(egui_kittest::wgpu::WgpuTestRenderer::from_render_state(gpu.clone()))
            .build_ui_state(
                {
                    let ready = ready.clone();
                    move |ui, app: &mut DesignApp| {
                        // The builder runs frames before `max_texture_side` can be raised: wait for it.
                        if !ready.load(Ordering::Relaxed) {
                            return;
                        }
                        let ctx = ui.ctx().clone();
                        app.logic(&ctx);
                        app.ui(ui);
                    }
                },
                app,
            );
        harness.input_mut().max_texture_side = Some(8192);
        ready.store(true, Ordering::Relaxed);
        let mut me = Self { harness, tx, clip, announced: vec![], status_parts: vec![], scope: None, window: Window::default(), gpu };
        for _ in 0..6 {
            me.step();
        }
        me
    }

    /// One frame, with the app's synthetic input injected like the windowed app's raw-input hook
    /// does. Returns whether the hook injected any event.
    fn step(&mut self) -> bool {
        let mut raw = std::mem::take(self.harness.input_mut());
        let delivering = std::mem::take(&mut self.window.deliver);
        if delivering {
            raw.viewports.entry(egui::ViewportId::ROOT).or_default().events.push(egui::ViewportEvent::Close);
        }
        let before = raw.events.len();
        let ctx = self.harness.ctx.clone();
        self.harness.state_mut().raw_input_hook(&ctx, &mut raw);
        let injected = raw.events.len() > before;
        *self.harness.input_mut() = raw;
        self.harness.step();
        self.note_announcements();
        self.note_close(delivering);
        injected
    }

    /// The end of a request: the canvas's background render and image decodes finish, as they
    /// would while a person reads the screen, and the frames' texture uploads are submitted. The
    /// window keeps stepping meanwhile, as it keeps painting while a render runs.
    fn rest(&mut self) {
        let started = std::time::Instant::now();
        let mut generation = designcraft_render::images::generation();
        let mut moved = started;
        while started.elapsed() < BACKGROUND_WAIT {
            let canvas = &self.harness.state().canvas;
            if canvas.pending.is_none() {
                // Images still decoding: the canvas renders again as each lands. One that never
                // lands (a broken file) leaves the flag up, so stop once the decodes go quiet.
                let Some(shown) = canvas.shown.as_ref().filter(|s| s.images_pending) else { break };
                let now = designcraft_render::images::generation();
                if now != generation {
                    generation = now;
                    moved = std::time::Instant::now();
                }
                // A newer generation than the one drawn is rendered within the canvas's batch time.
                if now == shown.images && moved.elapsed() > IMAGES_QUIET {
                    break;
                }
            }
            std::thread::sleep(std::time::Duration::from_millis(2));
            self.step();
        }
        self.flush_uploads();
    }

    /// Reads the frame's viewport commands for the window's close requests (see [`Window`]).
    fn note_close(&mut self, delivered: bool) {
        let commands = self.harness.output().viewport_output.get(&egui::ViewportId::ROOT).map(|v| v.commands.as_slice()).unwrap_or_default();
        let cancelled = commands.iter().any(|c| matches!(c, egui::ViewportCommand::CancelClose));
        let close = commands.iter().any(|c| matches!(c, egui::ViewportCommand::Close));
        if delivered && !cancelled {
            self.window.closed = true;
        }
        if close {
            self.window.requests += 1;
            self.window.deliver = true;
        }
    }

    /// Submits the texture uploads of the frames since the last submit, without drawing. Each
    /// frame queues its font-atlas and image changes on the GPU queue; left unsubmitted, they pile
    /// up until the next screenshot's render times out (see `ui_shot.rs`). Rendering the whole
    /// window to submit them costs a software rasterizer far more, and nothing but a screenshot
    /// reads the pixels (the app paints through no paint callbacks).
    fn flush_uploads(&mut self) {
        self.gpu.queue.submit([]);
        let _ = self.gpu.device.poll(egui_wgpu::wgpu::PollType::Wait { submission_index: None, timeout: None });
    }

    /// Steps until the hook has had nothing to inject for a few frames, then submits the frames'
    /// texture uploads.
    fn settle(&mut self) -> Result<(), String> {
        let mut quiet = 0;
        for _ in 0..DRAIN_FRAMES {
            if self.step() {
                quiet = 0;
            } else {
                quiet += 1;
                if quiet >= QUIET_FRAMES {
                    self.rest();
                    return Ok(());
                }
            }
        }
        Err(format!("queued input still running after {DRAIN_FRAMES} frames"))
    }

    /// The visible accessibility node with this role, name and bounds.
    fn node_at(&self, role: &str, name: &str, bounds: [f32; 4]) -> Option<egui_kittest::Node<'_>> {
        self.harness.root().children_recursive().find(|node| {
            let n = node.accesskit_node();
            if n.is_hidden() || n.bounding_box().is_none() || format!("{:?}", n.role()) != role || n.label().as_deref().unwrap_or_default() != name {
                return false;
            }
            let r = node.rect();
            [r.min.x, r.min.y, r.max.x, r.max.y] == bounds
        })
    }

    /// The part of the egui widget behind node `id` (the node or its nearest ancestor that is one)
    /// that the last frame left visible: its rect within its clip. A widget with an empty rect of
    /// its own (a craft list row registers one) says nothing about where it is drawn: the widget
    /// around it does.
    fn visible_rect(&self, id: egui::accesskit::NodeId) -> Option<egui::Rect> {
        let ctx = self.harness.ctx.clone();
        let visible = |id: egui::accesskit::NodeId| {
            ctx.viewport(|vp| {
                vp.prev_pass
                    .widgets
                    .layers()
                    .flat_map(|(_, ws)| ws.iter())
                    .find(|w| w.id.accesskit_id() == id && w.rect.is_positive())
                    .map(|w| w.interact_rect)
            })
        };
        let start = self.harness.root().children_recursive().find(|n| n.accesskit_node().locate().0 == id)?;
        let mut node = Some(start.accesskit_node());
        while let Some(n) = node {
            if let Some(rect) = visible(n.locate().0) {
                return Some(rect);
            }
            node = n.parent();
        }
        None
    }

    /// Whether `point` of node `id`, with these accessibility bounds, is drawn where a click there
    /// reaches it. A list reports a row scrolled out of view with its bounds cut to nothing at the
    /// view's edge; an egui widget keeps its whole rect, clipped by the widget around it.
    ///
    /// A node with no thickness along one axis (the Stroke panel's proxy lines) is a line, not a
    /// cut-off row: it counts as shown when its whole segment lies inside the visible rect, away
    /// from the edge where a cut row sits. A node under 1 px along both axes is nothing.
    fn shown(&self, id: egui::accesskit::NodeId, bounds: [f32; 4], point: egui::Pos2) -> bool {
        let (w, h) = (bounds[2] - bounds[0], bounds[3] - bounds[1]);
        if w >= 1.0 && h >= 1.0 {
            return self.visible_rect(id).is_none_or(|v| v.contains(point));
        }
        let is_line = (w >= 1.0 && h >= 0.0) || (h >= 1.0 && w >= 0.0);
        if !is_line {
            return false;
        }
        let segment = egui::Rect::from_min_max(egui::pos2(bounds[0], bounds[1]), egui::pos2(bounds[2], bounds[3]));
        self.visible_rect(id).is_some_and(|v| v.shrink(0.5).contains_rect(segment))
    }

    /// The craft runtime keeps each announcement on one live status node for a short while
    /// (its parts joined by ". "); a part that wasn't there on the previous frame is new.
    fn note_announcements(&mut self) {
        let mut parts = Vec::new();
        for node in self.harness.root().children_recursive() {
            let n = node.accesskit_node();
            if n.live() == Live::Off || n.role() != Role::Status {
                continue;
            }
            if let Some(label) = n.label() {
                let label = label.trim_end_matches('\u{200b}');
                parts.extend(label.split(". ").filter(|p| !p.is_empty()).map(str::to_string));
            }
        }
        for p in &parts {
            if !self.status_parts.contains(p) {
                self.announced.push(p.clone());
            }
        }
        self.status_parts = parts;
    }
}

impl Driver for InProcess {
    fn name(&self) -> &'static str {
        "in-process"
    }

    fn request(&mut self, method: &str, params: Value) -> Result<Value, String> {
        // The window's screenshot is taken by the native host after the frame; here it is a render.
        if method == "ui.screenshot" {
            let path = params.get("path").and_then(Value::as_str).ok_or("ui.screenshot needs `path` in-process")?;
            self.screenshot(Path::new(path))?;
            return Ok(json!({"path": path}));
        }
        if method == "ui.clipboard.set" {
            self.clip.borrow_mut().foreign = true;
        }
        let (req, reply) = match &self.scope {
            Some(scope) => {
                let (tx, rx) = std::sync::mpsc::channel();
                (ControlRequest::for_agent(method.to_string(), params, tx, scope.clone()), rx)
            }
            None => ControlRequest::new(method, params),
        };
        self.tx.send(req).map_err(|e| e.to_string())?;
        let mut answer = None;
        for _ in 0..REPLY_FRAMES {
            self.step();
            if let Ok(r) = reply.try_recv() {
                answer = Some(r);
                break;
            }
        }
        let answer = answer.ok_or_else(|| format!("{method}: no reply after {REPLY_FRAMES} frames"))?;
        self.settle()?;
        unwrap_reply(answer)
    }

    fn a11y(&mut self) -> Result<Vec<Value>, String> {
        let mut out = Vec::new();
        // Dump position of each listed node, so a child can name its parent. A hidden node's
        // descendants are hidden too, so a listed node's parent is listed (or is the root).
        let mut listed: HashMap<u128, usize> = HashMap::new();
        for node in self.harness.root().children_recursive() {
            let n = node.accesskit_node();
            if n.is_hidden() {
                continue;
            }
            let (parent, index) = match n.parent_and_index() {
                Some((p, i)) => (listed.get(&u128::from(p.id())).copied(), Some(i)),
                None => (None, None),
            };
            listed.insert(u128::from(n.id()), out.len());
            let read_only = n.is_read_only_supported().then(|| n.data().is_read_only());
            let bounds = n.bounding_box().map(|_| {
                let r = node.rect();
                json!([r.min.x, r.min.y, r.max.x, r.max.y])
            });
            let checked = n.toggled().map(|t| match t {
                Toggled::True => json!(true),
                Toggled::False => json!(false),
                Toggled::Mixed => json!("mixed"),
            });
            out.push(json!({
                "role": format!("{:?}", n.role()),
                "name": n.label(),
                "value": n.value(),
                "description": n.description(),
                "enabled": !n.is_disabled(),
                "checked": checked,
                "selected": n.is_selected(),
                "current": n.data().aria_current().map(|c| format!("{c:?}")),
                "focused": n.is_focused(),
                "bounds": bounds,
                "expanded": n.data().is_expanded(),
                "read_only": read_only,
                "parent": parent,
                "index": index,
            }));
        }
        Ok(out)
    }

    fn announcements(&mut self) -> Result<Vec<String>, String> {
        Ok(std::mem::take(&mut self.announced))
    }

    fn cursor(&mut self) -> Result<Value, String> {
        let icon = format!("{:?}", self.harness.output().platform_output.cursor_icon);
        // The tooltip node's own text, or else its labelled descendants' (egui puts a text tooltip's
        // label in a child node).
        let text = |n: &egui_kittest::Node<'_>| n.accesskit_node().label().or_else(|| n.accesskit_node().value());
        let tooltip = self
            .harness
            .root()
            .children_recursive()
            .find(|n| n.accesskit_node().role() == Role::Tooltip && !n.accesskit_node().is_hidden())
            .and_then(|n| {
                text(&n).or_else(|| {
                    let parts: Vec<String> = n.children_recursive().filter_map(|c| text(&c)).collect();
                    (!parts.is_empty()).then(|| parts.join(" "))
                })
            });
        Ok(json!({"icon": icon, "tooltip": tooltip}))
    }

    fn clipboard_out(&mut self) -> Result<Vec<String>, String> {
        Ok(self.clip.borrow().log.clone())
    }

    fn wait(&mut self, seconds: f32) {
        // Frames are 1/60 s of app time each (the harness's step_dt).
        for _ in 0..(seconds * 60.0).ceil() as usize {
            self.step();
        }
        self.rest();
    }

    fn focus_node(&mut self, role: &str, name: &str, bounds: [f32; 4]) -> Result<(), String> {
        self.node_at(role, name, bounds).ok_or_else(|| format!("no node {role} \"{name}\" to focus"))?.focus();
        self.settle()
    }

    fn reveal(&mut self, role: &str, name: &str, bounds: [f32; 4], frac: (f32, f32)) -> Result<[f32; 4], String> {
        let point = |b: [f32; 4]| egui::pos2(b[0] + (b[2] - b[0]) * frac.0, b[1] + (b[3] - b[1]) * frac.1);
        let node = self.node_at(role, name, bounds).ok_or_else(|| format!("no node {role} \"{name}\" to scroll into view"))?;
        let (id, tree) = node.accesskit_node().locate();
        if self.shown(id, bounds, point(bounds)) {
            return Ok(bounds);
        }
        // To the node itself: egui answers it for a widget, a craft list for one of its rows.
        self.harness.input_mut().events.push(egui::Event::AccessKitActionRequest(egui::accesskit::ActionRequest {
            action: egui::accesskit::Action::ScrollIntoView,
            target_node: id,
            target_tree: tree,
            data: None,
        }));
        self.settle()?;
        // Found again by role and name: a list may give a row another node as it scrolls. A
        // scroll may take a few frames: wait until the node stays put.
        let place = |me: &Self| {
            me.harness
                .root()
                .children_recursive()
                .find(|n| {
                    let a = n.accesskit_node();
                    !a.is_hidden()
                        && a.bounding_box().is_some()
                        && format!("{:?}", a.role()) == role
                        && a.label().as_deref().unwrap_or_default() == name
                })
                .map(|n| {
                    let r = n.rect();
                    (n.accesskit_node().locate().0, [r.min.x, r.min.y, r.max.x, r.max.y])
                })
        };
        let mut last = place(self);
        let mut still = 0;
        for _ in 0..SCROLL_FRAMES {
            self.step();
            let now = place(self);
            still = if now == last { still + 1 } else { 0 };
            last = now;
            if still >= QUIET_FRAMES {
                break;
            }
        }
        self.rest();
        let (id, after) = last.ok_or_else(|| format!("{role} \"{name}\" is gone after scrolling it into view"))?;
        if self.shown(id, after, point(after)) {
            return Ok(after);
        }
        let p = point(after);
        let visible =
            self.visible_rect(id).map_or("unknown".to_string(), |v| format!("({:.0}, {:.0})–({:.0}, {:.0})", v.min.x, v.min.y, v.max.x, v.max.y));
        Err(format!(
            "{role} \"{name}\": the point to use ({:.0}, {:.0}) lies outside the visible part of its panel {visible}, even after scrolling it into view (bounds before {bounds:?}, after {after:?})",
            p.x, p.y
        ))
    }

    fn type_text(&mut self, text: &str) -> Result<(), String> {
        self.harness.input_mut().events.push(egui::Event::Text(text.to_string()));
        self.settle()
    }

    fn native_dialogs(&mut self) -> Result<Vec<Value>, String> {
        Ok(self.harness.state().native_dialogs_waiting().iter().map(crate::native::describe).collect())
    }

    fn answer_native(&mut self, arg: &Value) -> Result<Value, String> {
        let waiting = self.harness.state().native_dialogs_waiting();
        let first = waiting.first().ok_or("no native dialog is waiting")?;
        let answer = crate::native::answer(first, arg)?;
        let described = crate::native::describe(first);
        self.harness.state_mut().answer_native_dialog(answer)?;
        self.settle()?;
        Ok(described)
    }

    fn window(&mut self) -> Result<Value, String> {
        Ok(json!({"closeRequests": self.window.requests, "closed": self.window.closed}))
    }

    fn hold(&mut self, mods: Held) -> Result<(), String> {
        // egui keeps the modifier state between frames and changes it on this event.
        let m =
            egui::Modifiers { alt: mods.alt, ctrl: mods.ctrl, shift: mods.shift, mac_cmd: mods.cmd && cfg!(target_os = "macos"), command: mods.cmd };
        self.harness.input_mut().events.push(egui::Event::ModifiersChanged(m));
        self.step();
        Ok(())
    }

    fn set_roots(&mut self, roots: Option<&Roots>) -> Result<(), String> {
        self.scope = match roots {
            None => None,
            Some(r) => {
                let read: Vec<&Path> = r.read.iter().map(|p| p.as_path()).collect();
                let write: Vec<&Path> = r.write.iter().map(|p| p.as_path()).collect();
                let folders = json!({"read_folder": r.read.first(), "write_folder": r.write.first()});
                // Roots of neither kind grant nothing (never everything).
                let roots = designcraft_engine::file_access::AutomationRoots::new(&read, &write)?
                    .unwrap_or_else(designcraft_engine::file_access::AutomationRoots::none);
                Some(Arc::new(AgentScope { roots, folders }))
            }
        };
        Ok(())
    }

    fn screenshot(&mut self, path: &Path) -> Result<(), String> {
        for _ in 0..3 {
            self.step();
        }
        let img = self.harness.render()?;
        img.save(path).map_err(|e| format!("save {}: {e}", path.display()))
    }
}
