//! The Story Editor's windows: which stories are open, in which panels, and the commands that open, show, hide and
//! list them. Opening, focusing and closing a window changes nothing in a document.
//!
//! The dock knows its panels by fixed ids, so the windows share [`PANELS`]; a window takes the first free one. The
//! number a window is called by ([`EditorWindow::n`]) is its own and is not used again while the app runs.

use std::collections::BTreeMap;
use std::sync::Arc;

use craft_ui_widgets::contract::{Politeness, announce};
use designcraft_doc::{CellAddr, Document, StoryId, without_markers};
use egui::{Pos2, Vec2, pos2, vec2};
use serde_json::{Value, json};

use super::{CaretAt, PendingFocus, Reveal, Stop, Target, WindowView, blocks};
use crate::DesignApp;
use crate::menus::Item;

/// The dock panels of the windows. The first is the one the single window of earlier versions had, whose place saved
/// workspaces hold.
pub(crate) const PANELS: [&str; 16] = [
    "storyEditor",
    "storyEditor.2",
    "storyEditor.3",
    "storyEditor.4",
    "storyEditor.5",
    "storyEditor.6",
    "storyEditor.7",
    "storyEditor.8",
    "storyEditor.9",
    "storyEditor.10",
    "storyEditor.11",
    "storyEditor.12",
    "storyEditor.13",
    "storyEditor.14",
    "storyEditor.15",
    "storyEditor.16",
];

/// The size a window opens at.
pub(crate) const SIZE: Vec2 = vec2(560.0, 520.0);
/// How far right and down a window opens from the one before it, in screen points.
const CASCADE: f32 = 24.0;
/// Why no window opens: every panel holds one that shows, or no story is selected.
const FULL: &str = "Close a Story Editor window before opening another.";
const NO_TEXT: &str = "Select a text frame or place the cursor in text.";
/// The most characters of a story's text its window's title shows.
const TITLE_CHARS: usize = 24;

/// `panel` is one of the Story Editor's.
pub(crate) fn is_panel(panel: &str) -> bool {
    PANELS.contains(&panel)
}

/// One window of the Story Editor.
pub struct EditorWindow {
    /// The number the window is called by, counted from 1 over the time the app runs.
    pub n: u32,
    pub target: Target,
    /// The window shows while its document is the active one; Edit in Layout hides it.
    pub shown: bool,
    /// Its dock panel, an index into [`PANELS`].
    panel: usize,
    /// The panel is closed because the window is hidden, not because the person closed it.
    put_away: bool,
    /// Where it was last, and its size there.
    place: Option<Pos2>,
    size: Option<Vec2>,
    /// The footnotes this window shows otherwise than `UiState::story_editor_footnotes` says, by id.
    pub(super) notes: BTreeMap<u64, bool>,
    pub(super) view: WindowView,
    title: Title,
}

/// A window's title and its story's counts, worked out from one state of the document.
#[derive(Default)]
struct Title {
    /// The document they were worked out from, while it was the active one. Its revision would not do: moving the caret
    /// changes that too, and counting reads the whole story.
    doc: Option<Arc<Document>>,
    story: String,
    words: usize,
    characters: usize,
}

impl EditorWindow {
    /// The dock panel the window is in.
    pub(crate) fn panel(&self) -> &'static str {
        PANELS.get(self.panel).copied().unwrap_or(PANELS[0])
    }

    /// Whether the window shows footnote `id` expanded, `all` being the setting for every window.
    pub(super) fn expands(&self, id: u64, all: bool) -> bool {
        self.notes.get(&id).copied().unwrap_or(all)
    }

    /// The words and characters of its story.
    pub(super) fn counts(&self) -> (usize, usize) {
        (self.title.words, self.title.characters)
    }
}

/// The index of window `n`.
fn index_of(app: &DesignApp, n: u32) -> Option<usize> {
    app.story_editors.iter().position(|w| w.n == n)
}

/// The window in dock panel `panel`.
pub(super) fn in_panel(app: &DesignApp, panel: &str) -> Option<usize> {
    app.story_editors.iter().position(|w| w.panel() == panel)
}

/// The window's document is the active one and the window is not hidden.
fn on_screen(app: &DesignApp, window: &EditorWindow) -> bool {
    window.shown && app.session.active().is_some_and(|st| st.uid == window.target.doc)
}

/// A window of the Story Editor is on the screen.
pub fn visible(app: &DesignApp) -> bool {
    app.story_editors.iter().any(|w| on_screen(app, w))
}

/// The window that has the focus: the one whose panel the dock last gave it to, or is about to.
pub(super) fn focused(app: &DesignApp) -> Option<usize> {
    let panel = app.ui.docking_raise.as_deref().filter(|p| is_panel(p)).or(app.ui.docking_focused.as_deref())?;
    in_panel(app, panel).filter(|&k| app.story_editors.get(k).is_some_and(|w| on_screen(app, w)))
}

/// A window of the Story Editor has the focus, so New Window and Edit in Layout act on it.
pub(crate) fn has_focus(app: &DesignApp) -> bool {
    focused(app).is_some()
}

/// The focus is in a text field of the Story Editor whose selection is the document's.
pub(crate) fn typing(app: &DesignApp) -> bool {
    focused(app).and_then(|k| app.story_editors.get(k)).is_some_and(|w| w.view.mirrors)
}

/// The windows on the screen, the focused one first.
pub(super) fn windows_showing(app: &DesignApp) -> Vec<usize> {
    let mut out: Vec<usize> = (0..app.story_editors.len()).filter(|&k| app.story_editors.get(k).is_some_and(|w| on_screen(app, w))).collect();
    let first = focused(app);
    out.sort_by_key(|&k| Some(k) != first);
    out
}

/// The title of the window in `panel`: the start of its story's text and the word count, and the window's number while
/// another window is open on the story.
pub(crate) fn title(app: &DesignApp, panel: &str) -> Option<String> {
    let window = in_panel(app, panel).and_then(|k| app.story_editors.get(k))?;
    let words = window.title.words.to_string();
    let title = crate::i18n::tr(&app.ui.language, "{title} — {count} words").replace("{count}", &words);
    Some(title.replace("{title}", &name(app, window)))
}

/// What a window is called: the start of its story's text, with its number while another window shows the story.
fn name(app: &DesignApp, window: &EditorWindow) -> String {
    let story = if window.title.story.is_empty() { crate::i18n::tr(&app.ui.language, "Untitled story") } else { &window.title.story };
    let alone = app.story_editors.iter().filter(|w| w.target == window.target).count() < 2;
    if alone { story.to_owned() } else { format!("{story} : {}", window.n) }
}

/// How `text` starts, on one line: a paragraph break, a tab or another run of white space is one space.
fn title_text(text: &str) -> String {
    let mut start = String::new();
    let mut gap = false;
    let mut left = TITLE_CHARS;
    for c in without_markers(text) {
        if c.is_whitespace() {
            gap = !start.is_empty();
        } else if !c.is_control() {
            let wanted = if gap { 2 } else { 1 };
            if left < wanted {
                break;
            }
            left -= wanted;
            if std::mem::take(&mut gap) {
                start.push(' ');
            }
            start.push(c);
        }
    }
    start
}

/// Brings every window's title and counts up to its document.
fn refresh_titles(app: &mut DesignApp) {
    for k in 0..app.story_editors.len() {
        let Some(window) = app.story_editors.get(k) else { continue };
        let Target { doc, story } = window.target;
        let Some(st) = app.session.documents().iter().find(|d| d.uid == doc) else { continue };
        if window.title.doc.as_ref().is_some_and(|kept| Arc::ptr_eq(kept, &st.doc)) {
            continue;
        }
        let text = st.doc.story(story).map_or("", |s| s.text.as_str());
        let start = title_text(text);
        // The counts read the composition, which only the active document has at hand.
        let active = app.session.active().is_some_and(|active| active.uid == doc);
        let counts = if active { app.session.story_counts(story, None, None) } else { None };
        let kept = (window.title.words, window.title.characters);
        let (words, characters) = counts.map_or(kept, |c| (c.words, c.characters));
        let title = Title { doc: active.then(|| st.doc.clone()), story: start, words, characters };
        if let Some(window) = app.story_editors.get_mut(k) {
            window.title = title;
        }
    }
}

/// `app.storyEditor {story?, stories?}`: opens a window on each of the stories, or shows the one it has, and gives the
/// first the focus. With neither, the stories are those of the text selection or of the selected text frames. Run for
/// the story of the focused window, it goes back to the layout ([`edit_in_layout`]).
pub(crate) fn open_command(app: &mut DesignApp, p: &Value) -> Result<Value, String> {
    let given = |v: &Value| v.as_u64().map(StoryId).ok_or("story and stories take story ids");
    let named = match (p.get("stories").filter(|v| !v.is_null()), p.get("story").filter(|v| !v.is_null())) {
        (Some(Value::Array(list)), _) => Some(list.iter().map(given).collect::<Result<Vec<_>, _>>()?),
        (Some(_), _) => return Err("stories must be a list of story ids".into()),
        (None, Some(story)) => Some(vec![given(story)?]),
        (None, None) => None,
    };
    let focus = focused(app);
    // The shortcut in a window that has the focus goes back to the layout, wherever the document's selection is.
    if named.is_none()
        && let Some(k) = focus
    {
        return edit_in_layout(app, k);
    }
    let Some(st) = app.session.active() else { return Err(refuse(app, NO_TEXT)) };
    let doc = st.uid;
    let found = named.unwrap_or_else(|| match st.selection.text {
        Some(text) => vec![text.story],
        None => st.selection.items.iter().filter_map(|id| Some(st.doc.item(*id)?.text_frame()?.story)).collect(),
    });
    let mut stories: Vec<StoryId> = Vec::new();
    for story in found {
        if st.doc.story(story).is_none() {
            return Err(format!("no story {}", story.0));
        }
        if !stories.contains(&story) {
            stories.push(story);
        }
    }
    let Some(&first) = stories.first() else { return Err(refuse(app, NO_TEXT)) };
    let target = |story: StoryId| Target { doc, story };
    if stories.len() == 1
        && let Some(k) = focus
        && app.story_editors.get(k).is_some_and(|w| w.target == target(first))
    {
        return edit_in_layout(app, k);
    }
    // Hidden windows give way to new ones ([`add`]), so only the shown ones count.
    let showing = |story: StoryId| app.story_editors.iter().any(|w| w.shown && w.target == target(story));
    let more = stories.iter().filter(|&&story| !showing(story)).count();
    if app.story_editors.iter().filter(|w| w.shown).count() + more > PANELS.len() {
        return Err(refuse(app, FULL));
    }
    let mut opened = Vec::new();
    for &story in &stories {
        let k = match shown_first(app, target(story)) {
            Some(k) => k,
            None => {
                let k = add(app, target(story)).ok_or_else(|| refuse(app, FULL))?;
                let place = opening_place(app).map(|at| free_place(app, at, SIZE));
                if let Some(window) = app.story_editors.get_mut(k) {
                    window.place = place;
                }
                k
            }
        };
        if let Some(window) = app.story_editors.get_mut(k) {
            // From here on it does not give way to the ones after it.
            window.shown = true;
            opened.push(window.n);
        }
    }
    // The last window shown is in front and takes the focus: the first story's.
    for &n in opened.iter().rev() {
        if let Some(k) = index_of(app, n) {
            bring_up(app, k);
        }
    }
    if let Some(k) = opened.first().and_then(|&n| index_of(app, n)) {
        focus_selection(app, k);
    }
    Ok(json!({ "windows": opened }))
}

/// Says in the status line and the live region why no window opens, for a menu or a shortcut shows no error of a UI
/// command, and returns it.
fn refuse(app: &mut DesignApp, why: &str) -> String {
    let text = crate::i18n::tr(&app.ui.language, why).to_owned();
    app.status_announced(text.clone());
    text
}

/// The window to show for `target`: one that is on the screen before one that is hidden.
fn shown_first(app: &DesignApp, target: Target) -> Option<usize> {
    let on = |shown: bool| app.story_editors.iter().position(|w| w.target == target && w.shown == shown);
    on(true).or_else(|| on(false))
}

/// Adds a hidden window on `target` in a free panel. With every panel taken it is in place of the hidden window that
/// opened first; `None` when all of them show.
fn add(app: &mut DesignApp, target: Target) -> Option<usize> {
    if app.story_editors.len() >= PANELS.len() {
        let hidden = app.story_editors.iter().position(|w| !w.shown)?;
        app.story_editors.remove(hidden);
    }
    let panel = (0..PANELS.len()).find(|&panel| app.story_editors.iter().all(|w| w.panel != panel))?;
    app.story_editor_view.opened += 1;
    app.story_editors.push(EditorWindow {
        n: app.story_editor_view.opened,
        target,
        shown: false,
        panel,
        put_away: true,
        place: None,
        size: None,
        notes: BTreeMap::new(),
        view: WindowView::default(),
        title: Title::default(),
    });
    refresh_titles(app);
    Some(app.story_editors.len() - 1)
}

/// Shows window `k` in front, where and as large as it was last.
fn bring_up(app: &mut DesignApp, k: usize) {
    let Some(window) = app.story_editors.get_mut(k) else { return };
    let (panel, place, size) = (window.panel(), window.place, window.size);
    window.shown = true;
    window.put_away = false;
    let open = crate::panel_docking::floating_panels(app).iter().any(|p| p == panel);
    if open {
        let _ = crate::panel_docking::command(app, "window.panel", &json!({ "panel": panel }));
        return;
    }
    let mut params = json!({ "panel": panel });
    if let Some(at) = place {
        params["x"] = json!(at.x);
        params["y"] = json!(at.y);
    }
    if let Some(size) = size {
        params["width"] = json!(size.x);
        params["height"] = json!(size.y);
    }
    let _ = crate::panel_docking::command(app, "window.panel.float", &params);
}

/// Keeps where window `k` is and its size, while it shows.
fn note_place(app: &mut DesignApp, k: usize) {
    let Some(panel) = app.story_editors.get(k).map(EditorWindow::panel) else { return };
    let rect = crate::panel_docking::floating_rect(app, panel);
    if let (Some(rect), Some(window)) = (rect, app.story_editors.get_mut(k)) {
        (window.place, window.size) = (Some(rect.min), Some(rect.size()));
    }
}

/// Closes the panel of window `k`, which stays open and remembers its place.
fn put_away(app: &mut DesignApp, k: usize) {
    let Some(panel) = app.story_editors.get(k).map(EditorWindow::panel) else { return };
    note_place(app, k);
    if let Some(window) = app.story_editors.get_mut(k) {
        window.put_away = true;
        // Its body, which moves and follows the focus, does not run while it is away.
        window.view.leave();
    }
    let _ = crate::panel_docking::command(app, "window.panel.dock", &json!({ "panel": panel }));
}

/// The first window's place: at the lower left of the canvas, clear of the frame the story is in.
fn opening_place(app: &DesignApp) -> Option<Pos2> {
    const MARGIN: f32 = 16.0;
    let canvas = app.canvas_rect?;
    Some(inside_canvas(app, pos2(canvas.min.x + MARGIN, canvas.max.y - SIZE.y - MARGIN), SIZE))
}

/// The first place in steps right and down from `at` where no other window lies, as far as a window of `size`
/// there stays inside the canvas.
fn free_place(app: &DesignApp, mut at: Pos2, size: Vec2) -> Pos2 {
    let taken: Vec<Pos2> = app
        .story_editors
        .iter()
        .filter(|w| w.shown)
        .filter_map(|w| crate::panel_docking::floating_rect(app, w.panel()).map(|r| r.min).or(w.place))
        .collect();
    // Each window is in the way of at most one step.
    for _ in &taken {
        if !taken.iter().any(|t| (*t - at).abs().max_elem() < CASCADE / 2.0) {
            break;
        }
        at = inside_canvas(app, at + Vec2::splat(CASCADE), size);
    }
    at
}

/// `at` moved so that a window of `size` there is inside the canvas, as far as its size lets it.
fn inside_canvas(app: &DesignApp, at: Pos2, size: Vec2) -> Pos2 {
    let Some(canvas) = app.canvas_rect else { return at };
    let most = (canvas.max - size).max(canvas.min);
    at.clamp(canvas.min, most)
}

/// `app.editInLayout`: hides the focused window, which stays open, and gives the focus to the canvas, scrolled to the
/// document's text selection, the one the window had.
pub(crate) fn edit_in_layout_command(app: &mut DesignApp) -> Result<Value, String> {
    let k = focused(app).ok_or("no Story Editor window has the focus")?;
    edit_in_layout(app, k)
}

fn edit_in_layout(app: &mut DesignApp, k: usize) -> Result<Value, String> {
    let n = app.story_editors.get(k).map(|w| w.n);
    put_away(app, k);
    if let Some(window) = app.story_editors.get_mut(k) {
        window.shown = false;
    }
    app.ui.docking_raise = None;
    app.ui.docking_focused = Some(crate::panel_docking::CANVAS.to_owned());
    crate::canvas::reveal_caret(app);
    if let Some(ctx) = &app.egui_ctx {
        // With nothing focused at the end of the pass the canvas takes the focus.
        ctx.memory_mut(|m| {
            if let Some(id) = m.focused() {
                m.surrender_focus(id);
            }
        });
        announce(ctx, crate::i18n::tr(&app.ui.language, "Layout view"), Politeness::Polite);
    }
    Ok(json!({ "hidden": n }))
}

/// Window `p.n`, or the focused one when it is left out.
fn named_window(app: &DesignApp, p: &Value) -> Result<usize, String> {
    match p.get("n").filter(|v| !v.is_null()) {
        Some(n) => {
            let n = n.as_u64().and_then(|n| u32::try_from(n).ok()).ok_or("n must be a window's number")?;
            index_of(app, n).ok_or_else(|| format!("no Story Editor window {n}"))
        }
        None => focused(app).ok_or_else(|| "no Story Editor window has the focus".to_owned()),
    }
}

/// `app.storyEditorNewWindow {n?}`: another window on the story of window `n` (default the focused one), of its size,
/// a step right and down of it, with its footnotes as they are there and its selection.
pub(crate) fn new_window_command(app: &mut DesignApp, p: &Value) -> Result<Value, String> {
    let from = named_window(app, p)?;
    let Some((target, notes, panel)) = app.story_editors.get(from).map(|w| (w.target, w.notes.clone(), w.panel())) else {
        return Err("no Story Editor window has the focus".into());
    };
    if app.session.active().is_none_or(|st| st.uid != target.doc) {
        return Err("the window's document is not the active one".into());
    }
    let rect = crate::panel_docking::floating_rect(app, panel);
    let k = add(app, target).ok_or_else(|| refuse(app, FULL))?;
    let place = match rect {
        Some(rect) => Some(free_place(app, rect.min, rect.size())),
        None => opening_place(app).map(|at| free_place(app, at, SIZE)),
    };
    let mut n = 0;
    if let Some(window) = app.story_editors.get_mut(k) {
        (window.notes, window.place, window.size, n) = (notes, place, rect.map(|r| r.size()), window.n);
    }
    bring_up(app, k);
    focus_selection(app, k);
    Ok(json!({ "n": n }))
}

/// `app.storyEditorWindow {n}`: shows window `n` in front and gives it the focus, after making its document the active
/// one.
pub(crate) fn window_command(app: &mut DesignApp, p: &Value) -> Result<Value, String> {
    if p.get("n").is_none_or(Value::is_null) {
        return Err("missing n, the window's number".into());
    }
    let k = named_window(app, p)?;
    let Some((n, doc)) = app.story_editors.get(k).map(|w| (w.n, w.target.doc)) else { return Err("no such window".into()) };
    if app.session.active().is_none_or(|st| st.uid != doc) {
        let index = app.session.documents().iter().position(|d| d.uid == doc).ok_or("the window's document is closed")?;
        app.run("file.activate", json!({ "index": index }))?;
        sync_panels(app);
    }
    if let Some(k) = index_of(app, n) {
        bring_up(app, k);
        focus_selection(app, k);
    }
    Ok(json!({ "n": n }))
}

/// `view.storyEditorFootnotes {expanded?, id?, window?}`: expands or collapses every footnote in every window, or with
/// `id` that footnote in window `window` (default the focused one). With neither `expanded` nor `id` it only reports.
/// `toggle: true` turns the state round, which the menu row asks for.
pub(crate) fn footnotes_command(app: &mut DesignApp, p: &Value) -> Result<Value, String> {
    let flag = |key: &str| match p.get(key).filter(|v| !v.is_null()) {
        Some(v) => v.as_bool().map(Some).ok_or_else(|| format!("{key} must be true or false")),
        None => Ok(None),
    };
    let (expanded, toggle) = (flag("expanded")?, flag("toggle")? == Some(true));
    let window = p.get("window").filter(|v| !v.is_null()).cloned();
    let which = json!({ "n": window.unwrap_or_default() });
    let all = app.ui.story_editor_footnotes;
    match p.get("id").filter(|v| !v.is_null()) {
        Some(id) => {
            let id = id.as_u64().ok_or("id must be a footnote's id")?;
            let k = named_window(app, &which)?;
            let target = app.story_editors.get(k).map(|w| w.target).ok_or("no such window")?;
            let st = app.session.documents().iter().find(|d| d.uid == target.doc);
            if st.and_then(|st| st.doc.story(target.story)?.note(id)).is_none() {
                return Err(format!("no footnote {id} in the story in the Story Editor"));
            }
            if let Some(window) = app.story_editors.get_mut(k)
                && (toggle || expanded.is_some())
            {
                let on = expanded.unwrap_or(!window.expands(id, all));
                window.notes.insert(id, on);
            }
        }
        None if toggle || expanded.is_some() => {
            app.ui.story_editor_footnotes = expanded.unwrap_or(!all);
            for window in &mut app.story_editors {
                window.notes.clear();
            }
        }
        None => {}
    }
    // The blocks changed under a text field that has the focus: it goes back to where the caret was.
    let held = |w: &EditorWindow| w.view.focused.is_some_and(|f| matches!(f.stop, Stop::Text(_)));
    for k in 0..app.story_editors.len() {
        if (toggle || expanded.is_some()) && app.story_editors.get(k).is_some_and(held) {
            focus_selection(app, k);
        }
    }
    let shown = named_window(app, &which).ok().and_then(|k| app.story_editors.get(k));
    let overrides: BTreeMap<String, bool> = shown.map(|w| w.notes.iter().map(|(id, on)| (id.to_string(), *on)).collect()).unwrap_or_default();
    Ok(json!({ "expanded": app.ui.story_editor_footnotes, "overrides": overrides }))
}

/// Puts the pending focus of window `k` at the document's text selection when it is in the window's story, else at the
/// story's start.
pub(super) fn focus_selection(app: &mut DesignApp, k: usize) {
    let Some(target) = app.story_editors.get(k).map(|w| w.target) else { return };
    let Some(st) = app.session.active().filter(|st| st.uid == target.doc) else { return };
    let selection = st.selection.text.filter(|t| t.story == target.story);
    let start = PendingFocus::new(target, Stop::Text(0), Some(CaretAt::Start), Reveal::Unasked);
    let focus = match selection {
        None => Some(start),
        Some(t) => stop_at(app, k, t.cell, t.anchor, t.focus).or(Some(start)),
    };
    if let Some(window) = app.story_editors.get_mut(k) {
        window.view.focus = focus;
        window.view.adopt(selection.map(|t| (t.cell, t.anchor, t.focus)));
    }
}

/// The focus move of window `k` to the selection from `anchor` to `focus` in its story's text, or in the text of table
/// cell or footnote `cell`. The block is the one with the focus while the selection covers it, else the one that holds
/// `focus`; an end outside it goes to its edge. The caret in a collapsed footnote goes to the footnote's reference. `None` when the editor does not show the text.
pub(super) fn stop_at(app: &mut DesignApp, k: usize, cell: Option<CellAddr>, anchor: usize, focus: usize) -> Option<PendingFocus> {
    let window = app.story_editors.get(k)?;
    let target = window.target;
    let st = app.session.active().filter(|st| st.uid == target.doc)?;
    let story = st.doc.story(target.story)?;
    let all = app.ui.story_editor_footnotes;
    match cell {
        Some(cell) if cell.footnote_id().is_none() => super::cell_stop(app, target, cell, anchor, focus),
        Some(cell) if cell.footnote_id().is_some_and(|id| story.note(id).is_some() && window.expands(id, all)) => {
            Some(PendingFocus::selecting(target, Stop::Cell(cell, 0), (anchor, focus), Reveal::Unasked))
        }
        cell => {
            let (anchor, focus) = match cell.and_then(|c| story.note_anchor(c.footnote_id()?)) {
                Some(at) => (at, at),
                None if cell.is_some() => return None,
                None => (anchor, focus),
            };
            let expanded = |id: u64| window.expands(id, all);
            let ranges = blocks::blocks_with(story, &expanded).into_iter().filter_map(|b| match b {
                blocks::Block::Text(range) => Some(range),
                blocks::Block::Table { .. } | blocks::Block::Note { .. } => None,
            });
            let ranges: Vec<_> = ranges.collect();
            let held = match window.view.focused.map(|f| f.stop) {
                Some(Stop::Text(block)) => Some(block),
                _ => None,
            };
            let covers = |range: &std::ops::Range<usize>| anchor.min(focus) <= range.start && range.end <= anchor.max(focus) && anchor != focus;
            let block = held
                .filter(|&block| ranges.get(block).is_some_and(covers))
                .unwrap_or_else(|| ranges.iter().take_while(|range| range.start <= focus).count().saturating_sub(1));
            let range = ranges.get(block)?;
            let place = |at: usize| at.clamp(range.start, range.end) - range.start;
            Some(PendingFocus::selecting(target, Stop::Text(block), (place(anchor), place(focus)), Reveal::Unasked))
        }
    }
}

/// Closes the windows whose document or story is gone and those whose panel the person closed, and shows or puts away
/// the others as their documents become active or not.
pub(super) fn sync_panels(app: &mut DesignApp) {
    let docs = app.session.documents();
    let active = app.session.active().map(|st| st.uid);
    app.story_editors.retain(|w| {
        let doc = docs.iter().find(|d| d.uid == w.target.doc);
        doc.is_some_and(|d| active != Some(d.uid) || d.doc.story(w.target.story).is_some())
    });
    // Another workspace came with a layout that has none of the windows: nobody closed them.
    let generation = app.ui.docking_generation;
    let switched = std::mem::replace(&mut app.story_editor_view.generation, generation) != generation;
    let mut open: Vec<String> = crate::panel_docking::floating_panels(app).into_iter().filter(|p| is_panel(p)).collect();
    let mut k = 0;
    while let Some(window) = app.story_editors.get(k) {
        let panel = window.panel();
        let is_open = open.iter().any(|p| p == panel);
        open.retain(|p| p != panel);
        match (on_screen(app, window), is_open) {
            // The person closed it.
            (true, false) if !window.put_away && !switched => {
                app.story_editors.remove(k);
                continue;
            }
            (true, false) => bring_up(app, k),
            (false, true) => put_away(app, k),
            (true, true) => note_place(app, k),
            (false, false) => {}
        }
        k += 1;
    }
    // A panel with no window: a saved workspace held it.
    for panel in open {
        let _ = crate::panel_docking::command(app, "window.panel.dock", &json!({ "panel": panel }));
    }
    refresh_titles(app);
}

/// The Window menu's rows for the open windows, after a separator: `Story Editor: {title}`, or for a window of a
/// document that is not the active one `{document}: {title}`.
pub fn window_items(app: &DesignApp) -> Vec<Item> {
    let active = app.session.active().map(|st| st.uid);
    let row = |window: &EditorWindow| {
        let title = name(app, window);
        let doc = app.session.documents().iter().find(|d| d.uid == window.target.doc).filter(|d| active != Some(d.uid));
        let label = match doc {
            Some(doc) => format!("{}: {title}", doc.doc.title),
            None => crate::i18n::tr(&app.ui.language, "Story Editor: {title}").replace("{title}", &title),
        };
        Item::Cmd { label, id: "app.storyEditorWindow".into(), params: json!({ "n": window.n }), shortcut: None }
    };
    let mut out: Vec<Item> = app.story_editors.iter().map(row).collect();
    if !out.is_empty() {
        out.insert(0, Item::Sep);
    }
    out
}

/// Whether window `n` has the focus, the Window menu's check mark.
pub(crate) fn is_focused(app: &DesignApp, n: u64) -> bool {
    focused(app).and_then(|k| app.story_editors.get(k)).is_some_and(|w| u64::from(w.n) == n)
}
