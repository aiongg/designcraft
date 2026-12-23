//! Story Editor (Edit → Edit in Story Editor, ⌘Y): the story as plain text with each paragraph's
//! style in the left column, the depth ruler beside it and the overset point marked. Edits are
//! applied as minimal range replacements, so formatting around them is kept.
//!
//! Each window of the editor is a float-only panel of the dock (`dock::FLOATING_PANELS`): a floating window that takes
//! no other panel ([`windows`]). A field shows its text with markers and other content drawn as labels: [`decor`] says
//! what is drawn, and [`display`] maps between the text shown and the story's. The selection of the field that has the
//! focus is the document's text selection, so the commands that act on that work in the editor.

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::sync::Arc;

use egui::pos2;
use serde_json::json;

use craft_ui_widgets::contract::{Politeness, announce};
use designcraft_compose::ComposedStory;
use designcraft_compose::vars::{RunningIndex, has_running, page_of};
use designcraft_compose::xref::{XrefIndex, any_xrefs};
use designcraft_doc::generated::ListLabels;
use designcraft_doc::numbering::ListCounters;
use designcraft_doc::{CellAddr, Document, MAX_TABLE_NESTING, ParaFormat, Story, StoryId, Table, TextDirection};

use crate::DesignApp;
use crate::theme::Tokens;

/// The dock panel of the editor's first window.
pub const PANEL: &str = windows::PANELS[0];
/// Width of the style name column before its bar is dragged, in screen points.
pub const STYLE_COLUMN_WIDTH: f32 = 130.0;
/// Narrowest and widest the style name column can be dragged, in screen points.
const STYLE_COLUMN_RANGE: (f32, f32) = (40.0, 400.0);
/// Width of the bar between the style name column and the text, in screen points.
const STYLE_BAR_WIDTH: f32 = 6.0;
/// Width of the depth ruler, in screen points.
const RULER_WIDTH: f32 = 34.0;
/// Least distance between two of the depth ruler's labels, in screen points.
const RULER_LABEL_GAP: f32 = 10.0;
/// Length of the depth ruler's dash beside each line, and of the one with a label, in screen points.
const RULER_DASH: f32 = 6.0;
const RULER_LONG_DASH: f32 = 26.0;
/// Beside overset text, one line of so many has the depth ruler's label for it.
const OVERSET_LABEL_ROWS: usize = 5;
/// Width of the bar beside the lines that don't fit, and of the margin before the text that holds it, in screen points.
const OVERSET_BAR: f32 = 3.0;
const OVERSET_MARGIN: f32 = 5.0;
/// Color of the bar beside the lines that don't fit.
const OVERSET_RED: egui::Color32 = egui::Color32::from_rgb(230, 40, 40);
/// Size of a style name in the column, and its row's height, in screen points.
const LABEL_SIZE: f32 = 11.0;
const LABEL_HEIGHT: f32 = 14.0;
/// Size of the depth ruler's labels, in screen points.
const RULER_LABEL_SIZE: f32 = 9.0;
/// The mark after each paragraph that a paragraph break ends, while View › Story Editor › Show Paragraph Break Marks
/// is on, as Type › Show Hidden Characters marks paragraph ends on the canvas.
const PARAGRAPH_MARK: &str = "¶";

/// Rows the text of a story without tables shows at least.
const TEXT_ROWS: usize = 20;
/// How far a table in a cell is indented from the table around it, in screen points.
const INDENT: f32 = 16.0;
/// The most owning cells a table has for its block to start expanded: a larger one starts collapsed, so that opening
/// the editor on a long price list stays fast.
const EXPANDED_CELLS: usize = 400;
/// Passes a focus move waits for its stop to show and take the focus before it is given up.
const FOCUS_PASSES: u8 = 60;
/// The cells of a table that run, or keep their height out of view, as one: a pass makes one call per run of cells, so
/// a long table costs a pass what its view shows plus one call per run.
const CHUNK_CELLS: usize = 64;

mod blocks;
mod decor;
mod display;
mod field_keys;
mod look;
mod windows;

use decor::{AtomLook, DecorCx, Decoration, Variables};
use display::{Display, DisplayOptions, Side, edit_at};
pub(crate) use field_keys::install;
pub(crate) use look::{Caret, Theme};
pub use windows::{EditorWindow, visible, window_items};
pub(crate) use windows::{
    PANELS, SIZE, edit_in_layout_command, footnotes_command, has_focus, is_focused, is_panel, new_window_command, open_command, title, typing,
    window_command,
};

/// How far an expanded footnote's text is indented from its header, in screen points.
const NOTE_INDENT: f32 = 24.0;
/// How wide each tab at a paragraph's start shows, in ems of the editor's font, whatever the paragraph's tab stops are.
const LEADING_TAB_EM: f32 = 2.0;

/// The order a table block lists its cells in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Arrange {
    /// Row by row.
    #[default]
    Rows,
    /// Column by column.
    Columns,
}

impl Arrange {
    /// Its name in `app.storyEditorTable`: `rows` or `columns`.
    pub fn name(self) -> &'static str {
        match self {
            Arrange::Rows => "rows",
            Arrange::Columns => "columns",
        }
    }

    /// The order named `name` in `app.storyEditorTable`.
    pub fn parse(name: &str) -> Option<Arrange> {
        match name {
            "rows" => Some(Arrange::Rows),
            "columns" => Some(Arrange::Columns),
            _ => None,
        }
    }
}

/// How a table block shows its table. It is kept in memory per document, story and table while the app runs, and is
/// not saved in the document.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TableView {
    /// The block lists its cells.
    pub expanded: bool,
    pub arrange: Arrange,
}

impl TableView {
    /// `table`'s view until the person changes it: arranged by rows, and expanded unless it has more than 400 owning
    /// cells.
    pub fn of(table: &Table) -> TableView {
        TableView { expanded: blocks::shown_cells(table).len() <= EXPANDED_CELLS, arrange: Arrange::Rows }
    }
}

/// The owning cells of `table` in the order `arrange` lists them: row-major or column-major, a merged cell at its
/// top-left position, columns in logical order whatever the table's direction.
fn arranged(table: &Table, arrange: Arrange) -> Vec<(usize, usize)> {
    let mut cells = blocks::shown_cells(table);
    if arrange == Arrange::Columns {
        cells.sort_by_key(|&(row, col)| (col, row));
    }
    cells
}

/// A focus stop of the editor's body. The stops follow the blocks: a text block, a table's header row, its cells' text
/// blocks (and the stops of the tables nested in them) while it is expanded, an expanded footnote's header row and its
/// text, the next text block.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stop {
    /// The text block counted from 0.
    Text(usize),
    /// The header row of a table.
    Header(u64),
    /// The header row of an expanded footnote.
    Note(u64),
    /// A text block of a table cell's text, counted from 0: one for a cell without nested tables. A footnote's address
    /// names its text, one block.
    Cell(CellAddr, usize),
}

/// Where the caret goes in the field a focus move lands in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CaretAt {
    Start,
    End,
    /// A byte of the text the field's block covers, moved back to a character boundary inside it.
    At(usize),
}

/// A focus move the body makes over the next passes: the stop it asks for focus until the stop takes it, which can
/// take more than one pass when the stop has to scroll into view first.
#[derive(Clone, Copy, Debug)]
struct PendingFocus {
    target: Target,
    stop: Stop,
    /// Where the caret goes; `None` for a header row.
    caret: Option<CaretAt>,
    /// The other end of the selection, in bytes of the text the field's block covers; `None` for a caret.
    anchor: Option<usize>,
    reveal: Reveal,
    passes: u8,
    /// The stop had the focus once ([`Changes::arrived`]). The move asks one pass more: a window that first appears in
    /// the pass the stop took the focus moves it to its first control after the body asked.
    settled: bool,
}

impl PendingFocus {
    fn new(target: Target, stop: Stop, caret: Option<CaretAt>, reveal: Reveal) -> PendingFocus {
        PendingFocus { target, stop, caret, anchor: None, reveal, passes: FOCUS_PASSES, settled: false }
    }

    /// A move to `stop` that selects its text from `ends.0` to the caret at `ends.1`.
    fn selecting(target: Target, stop: Stop, ends: (usize, usize), reveal: Reveal) -> PendingFocus {
        let (anchor, focus) = ends;
        PendingFocus { anchor: (anchor != focus).then_some(anchor), ..PendingFocus::new(target, stop, Some(CaretAt::At(focus)), reveal) }
    }
}

/// How a focus move brings a stop inside a table cell into view. The places it glides the scroll container to are
/// counted from the outermost: for the cells from the story down to the stop's own (its path), the run of cells that
/// holds the first cell is place 1, that cell place 2, the run that holds the second cell place 3, and so on. Each
/// place is asked for at most once, so that a wheel or drag scroll while the move waits is not undone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Reveal {
    /// Not asked: the pass after one that did not show a run of cells on the stop's path asks.
    Unasked,
    /// Places up to this one were asked for: a pass asks for the deepest place on the path it shows past it.
    To(usize),
    /// The glide reached the stop's own cell, or the move needs none.
    Done,
}

/// Where the focus goes when the table of a focused header row or cell is gone: the text block before the table (the
/// story's, or a text block of the cell that held it) at the end of the text it had; and the story's text block before
/// the outermost table, with its length, for when that cell is gone too.
#[derive(Clone, Copy, Debug)]
struct Fallback {
    before: Stop,
    at: usize,
    root: (usize, usize),
}

impl Default for Fallback {
    fn default() -> Self {
        Fallback { before: Stop::Text(0), at: 0, root: (0, 0) }
    }
}

/// The stop that held the focus in the last pass, and where the focus goes when its table is gone.
#[derive(Clone, Copy, Debug)]
struct FocusedStop {
    target: Target,
    stop: Stop,
    fallback: Fallback,
}

/// The view state the editor's windows share.
#[derive(Default)]
pub struct EditorView {
    /// Each table block's view, by document uid, story and table id.
    pub tables: HashMap<(u64, StoryId, u64), TableView>,
    /// The uid and revision of each open document when `tables` was last pruned.
    pruned: Vec<(u64, u64)>,
    /// The dock layout's generation the windows were last put in: a workspace switch moves it.
    generation: u64,
    /// How many windows were opened since the app started: the number of the last.
    opened: u32,
}

/// A selection in the editor's story: the cell or footnote whose text it is in, its anchor and its focus.
type Selected = (Option<CellAddr>, usize, usize);

/// The text field that had the focus in a pass.
#[derive(Clone, Debug)]
struct HeldField {
    stop: Stop,
    /// The widget egui keeps its cursor under.
    widget: egui::Id,
    /// The window listed its blocks in a scroll container. A field has another widget there than when it fills the panel.
    listed: bool,
    /// Its caret in the shown text, for the way an arrow key was going.
    caret: usize,
    /// The bytes of its story's (or cell's) text it showed.
    range: std::ops::Range<usize>,
}

/// The view state of one window.
#[derive(Default)]
struct WindowView {
    focus: Option<PendingFocus>,
    focused: Option<FocusedStop>,
    /// The cell orders of the editor's tables, kept while their document does not change.
    orders: Option<CellOrders>,
    /// The decorations of the story's text, kept while its document does not change.
    decor: Option<Arc<KeptDecor>>,
    /// The focus is in a field whose selection is the document's.
    mirrors: bool,
    /// The document's selection in the story as the last pass left it: another one was made elsewhere.
    document: Option<Selected>,
    /// The field's selection as the last pass left it: another one was made in the field.
    own: Option<Selected>,
    /// A Shift-press in another block than the selection's: the selection up to that side of its own block, made when the
    /// button is up, for until then the field pressed in takes the focus.
    stopped: Option<Selected>,
    /// The document's selection was just taken over ([`WindowView::adopt`]).
    adopted: bool,
    /// The field that had the focus in the last pass.
    held: Option<HeldField>,
    /// The field typed in during the last pass, and the text it showed before.
    typed: Option<(Stop, String)>,
    /// The field that last started over from the story's text, and a number that is new each time one does.
    restarted: Option<(Stop, u64)>,
    /// The words and characters of the selection, for the document and selection they were counted from.
    selected: Option<(Arc<Document>, Selected, (usize, usize))>,
}

impl WindowView {
    /// The body stops running: nothing holds the focus and no move waits.
    fn leave(&mut self) {
        (self.focus, self.focused, self.mirrors, self.own, self.held, self.typed) = (None, None, false, None, None, None);
        self.stopped = None;
    }

    /// The field's selection is, or is about to be, the document's selection `selection`.
    fn adopt(&mut self, selection: Option<Selected>) {
        (self.document, self.own, self.adopted) = (selection, selection, true);
    }
}

/// The decorations of the editor's story, worked out from one state of the document.
struct KeptDecor {
    doc: Arc<Document>,
    story: StoryId,
    lang: String,
    found: Vec<Decoration>,
    paras: Paras,
    /// A paragraph of the story, or of one of its cells or footnotes, has the right-to-left direction.
    both_ways: bool,
    /// What running headers show, while a variable of the story is one.
    running: Option<Arc<RunningIndex>>,
    /// The pages of the text anchors, while the story holds a cross-reference.
    xrefs: Option<Arc<XrefIndex>>,
}

/// What the editor shows of a text's paragraphs beside their text, one entry for each paragraph.
struct Paras {
    /// The bullet or number a list gives it.
    labels: Vec<Option<String>>,
    /// It has the right-to-left direction.
    rtl: Vec<bool>,
    /// Where the named lists start in each cell of the text's tables, by table id.
    cell_starts: HashMap<u64, Vec<Option<Arc<ListCounters>>>>,
}

impl Paras {
    /// The paragraphs of `text`, its named lists going on from `from`.
    fn of(doc: &Document, text: &Story, from: Option<&ListCounters>, variables: &Variables) -> Paras {
        let ranges = text.para_ranges();
        let mut lists = ListLabels::new(doc, text, &ranges);
        if let Some(from) = from {
            lists = lists.starting_from(from);
        }
        let mut labels = Vec::with_capacity(ranges.len());
        for (k, range) in ranges.iter().enumerate() {
            let label = lists.next(k, range, true, &|| variables.starts(doc)).unwrap_or_default().replace(char::is_control, " ");
            labels.push(Some(label.trim().to_owned()).filter(|label| !label.is_empty()));
        }
        let cell_starts = text.tables.keys().map(|&id| (id, lists.cell_starts(id).to_vec())).collect();
        Paras { labels, rtl: right_to_left(doc, text), cell_starts }
    }
}

/// Whether each paragraph of `text` has the right-to-left direction.
fn right_to_left(doc: &Document, text: &Story) -> Vec<bool> {
    // Paragraphs of one format mostly follow one another.
    let mut before: Option<(&ParaFormat, bool)> = None;
    let mut out = Vec::with_capacity(text.paras.len());
    for para in &text.paras {
        let rtl = match before {
            Some((same, rtl)) if same.style == para.style && same.para == para.para => rtl,
            _ => doc.styles.resolve_para(para).0.direction == TextDirection::RightToLeft,
        };
        before = Some((para, rtl));
        out.push(rtl);
    }
    out
}

/// A paragraph of `text`, or of a table cell or footnote in it, `depth` levels deep, has the right-to-left direction.
fn any_right_to_left(doc: &Document, text: &Story, depth: usize) -> bool {
    let inside = |text: &Story| depth <= MAX_TABLE_NESTING && any_right_to_left(doc, text, depth + 1);
    right_to_left(doc, text).contains(&true)
        || text.tables.values().any(|table| table.cells.iter().any(|cell| inside(&cell.text)))
        || text.notes.iter().any(|note| inside(&note.text))
}

/// The owning cells of the editor's tables in the order each lists them, worked out at one revision of the document.
struct CellOrders {
    target: Target,
    revision: u64,
    tables: HashMap<u64, (Arrange, Arc<[CellSpot]>)>,
}

/// What a pass works out that the next passes reuse: the views of tables the editor had no entry for (their defaults),
/// and the cell orders of tables the snapshot's cell orders did not have.
#[derive(Default)]
struct Memo {
    views: HashMap<u64, TableView>,
    orders: HashMap<u64, (Arrange, Arc<[CellSpot]>)>,
}

/// Sets the view of table `table` (a table of the story in a shown window, the focused one first, or of one of its
/// cells): whether its block is expanded
/// and the order it lists its cells in, each when given. Returns the view, also when neither is given. A table nested
/// deeper than the editor shows the cells of stays collapsed.
pub fn set_table_view(app: &mut DesignApp, table: u64, expanded: Option<bool>, arrange: Option<Arrange>) -> Result<TableView, String> {
    let windows = windows::windows_showing(app);
    let targets = windows.iter().filter_map(|&k| Some(app.story_editors.get(k)?.target));
    let missing = || format!("no table {table} in the story in the Story Editor");
    let st = app.session.active().ok_or("the Story Editor is not open")?;
    let holds = |t: &Target| st.doc.story(t.story).is_some_and(|story| story.find_table(table).is_some());
    let target = targets.clone().find(holds).or_else(|| targets.clone().next()).ok_or("the Story Editor is not open")?;
    let story = st.doc.story(target.story).ok_or_else(missing)?;
    let found = story.find_table(table).ok_or_else(missing)?;
    let depth = blocks::table_path(story, table).ok_or_else(missing)?.len() + 1;
    let view = app.story_editor_view.tables.entry((target.doc, target.story, table)).or_insert_with(|| TableView::of(found));
    if let Some(expanded) = expanded {
        view.expanded = expanded;
    }
    if let Some(arrange) = arrange {
        view.arrange = arrange;
    }
    if depth > MAX_TABLE_NESTING {
        view.expanded = false;
    }
    Ok(*view)
}

/// `app.storyEditorTable {table, expanded?, arrange?}`: sets how the Story Editor shows table `table` (a table of its
/// story or of one of its cells) and returns `{table, expanded, arrange}`; with neither field it only reports. Not
/// undoable: it changes the editor's view, not the document. A new arrangement is announced, and so is a new expanded
/// state unless the table's header row has the focus, whose own state reports it.
pub fn table_command(app: &mut DesignApp, p: &serde_json::Value) -> Result<serde_json::Value, String> {
    let table = p.get("table").and_then(serde_json::Value::as_u64).ok_or("missing table")?;
    let expanded = match p.get("expanded").filter(|v| !v.is_null()) {
        Some(v) => Some(v.as_bool().ok_or("expanded must be true or false")?),
        None => None,
    };
    let arrange = match p.get("arrange").filter(|v| !v.is_null()) {
        Some(v) => Some(v.as_str().and_then(Arrange::parse).ok_or("arrange must be rows or columns")?),
        None => None,
    };
    let before = set_table_view(app, table, None, None)?;
    let after = set_table_view(app, table, expanded, arrange)?;
    let on_header = app.story_editors.iter().any(|w| w.view.focused.is_some_and(|f| f.target == w.target && f.stop == Stop::Header(table)));
    let mut news = Vec::new();
    if after.arrange != before.arrange {
        news.push(match after.arrange {
            Arrange::Rows => "Cells arranged by rows",
            Arrange::Columns => "Cells arranged by columns",
        });
    }
    if after.expanded != before.expanded && !on_header {
        news.push(if after.expanded { "Table expanded" } else { "Table collapsed" });
    }
    if let Some(ctx) = &app.egui_ctx {
        for text in news {
            announce(ctx, crate::i18n::tr(&app.ui.language, text), Politeness::Polite);
        }
    }
    Ok(json!({"table": table, "expanded": after.expanded, "arrange": after.arrange.name()}))
}

/// The focus move that opens table cell `cell` of story `target` (in its text or nested in a cell) in the editor: the
/// blocks of its table and of the tables around it expand, the editor scrolls to the cell, and the cell's text block
/// that holds byte `focus` of the cell's text takes the focus with the caret there and the text from `anchor` selected.
/// A position a merged cell covers names that cell. `None` when the editor does not show the cell.
fn cell_stop(app: &mut DesignApp, target: Target, cell: CellAddr, anchor: usize, focus: usize) -> Option<PendingFocus> {
    let st = app.session.active().filter(|st| st.uid == target.doc)?;
    let story = st.doc.story(target.story)?;
    // The editor shows the cells of tables nested down to MAX_TABLE_NESTING levels.
    let path = blocks::table_path(story, cell.table).filter(|path| path.len() < MAX_TABLE_NESTING)?;
    let table = story.find_table(cell.table)?;
    if cell.col >= table.ncols() {
        return None;
    }
    let &(row, col) = table.owners().get(cell.row * table.ncols() + cell.col)?;
    let text = table.cell(row, col).map(|c| &c.text)?;
    // The last text block that starts at or before the caret.
    let mut place = (0, 0, 0);
    for (block, range) in blocks::text_ranges(text).enumerate() {
        if range.start <= focus {
            place = (block, anchor.clamp(range.start, range.end) - range.start, focus - range.start);
        }
    }
    // Each table on the way expands, so only the default arrangement is taken from a new entry.
    for id in path.iter().map(|c| c.table).chain([cell.table]) {
        app.story_editor_view.tables.entry((target.doc, target.story, id)).or_default().expanded = true;
    }
    let stop = Stop::Cell(CellAddr { table: cell.table, row, col }, place.0);
    Some(PendingFocus::selecting(target, stop, (place.1, place.2), Reveal::To(0)))
}

/// The story a window shows. Story ids are counted per document, so the window is bound to the document the story
/// belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Target {
    /// [`designcraft_engine::DocState::uid`] of the story's document.
    pub doc: u64,
    pub story: StoryId,
}

/// How the editor shows every field this frame: the View menu's settings and Preferences › Story Editor Display.
struct View {
    unit: designcraft_geom::Unit,
    /// The style name column's width, while it shows.
    style_width: Option<f32>,
    /// The depth ruler shows beside the story's text.
    ruler: bool,
    /// The text size, in points.
    size: f32,
    /// View › Story Editor › Show Paragraph Break Marks: a ¶ after each paragraph's last row, as Type › Show Hidden
    /// Characters marks paragraph ends on the canvas.
    marks: bool,
    /// Paragraph marks keep room on the left too: a paragraph has the right-to-left direction. What is typed does not
    /// count, so that typing never moves the text (issue 3531).
    both_sides: bool,
    /// The label where the text stops fitting, and the depth ruler's for the lines after it.
    overset: String,
    overset_short: String,
    theme: Theme,
    caret: Caret,
    /// The caret blinks.
    blink: bool,
}

impl View {
    /// The colours the editor is painted in.
    fn tokens(&self, ctx: &egui::Context) -> Tokens {
        self.theme.tokens().unwrap_or_else(|| Tokens::get(ctx))
    }
}

/// One text field of the editor: a text block of the story, or of the text of a table cell or footnote.
struct Field {
    /// The cell or footnote whose text it shows; `None` for the story's own text.
    cell: Option<CellAddr>,
    /// The bytes of the story's (or the cell's) text it shows.
    range: std::ops::Range<usize>,
    /// The text it shows and how that maps to the story's. Every offset below counts in it.
    display: Display,
    /// What is drawn in it.
    decor: Vec<Drawn>,
    /// The style name of each paragraph it lays out, in the interface language, after the paragraph's bullet or number.
    styles: Vec<String>,
    /// Whether each paragraph it lays out has the right-to-left direction.
    rtl: Vec<bool>,
    /// The part of it that does not fit.
    overset: Option<Overset>,
    /// The depth ruler's values, while the ruler shows beside it.
    depths: Option<Vec<(usize, f64)>>,
    /// Its accessible name: `Story Editor` for the story's text, a cell's row and column for a cell's, followed by
    /// `, after table {number}` in a text block after a table.
    name: String,
    /// The dashed line above the first text of a table cell, with the caption on it: the row's (or column's) in its
    /// first cell, none in the others.
    rule: Option<String>,
    /// How far it is indented from the editor's text column, in screen points.
    indent: f32,
    /// It refuses edits: a nested cell that `Document::text_story` does not resolve.
    read_only: bool,
}

/// The text of a field that does not fit: all from byte `at` of the shown text.
struct Overset {
    at: usize,
    /// The accessible name of the mark where the overset text starts; `None` in a field after that place.
    name: Option<String>,
}

/// A decoration in a field's shown text.
#[derive(Clone, Debug, PartialEq)]
struct Drawn {
    shown: std::ops::Range<usize>,
    look: AtomLook,
    tip: Option<String>,
    name: Option<String>,
    note: Option<u64>,
}

/// An expanded footnote, as the editor lists it.
struct NoteItem {
    id: u64,
    /// `Footnote {n}`, its number as the page shows it.
    header: String,
    field: Field,
    fallback: Fallback,
}

/// A cell of a table block.
enum CellItem {
    /// A cell of text: its blocks, the first text block under the cell's rule.
    Text(Vec<Item>),
    /// A graphic cell: its name and the caption on its rule.
    Graphic { name: String, rule: String },
}

/// A cell a table block lists: its grid position, and whether it is the first listed of its row (its column in a table
/// arranged by columns).
#[derive(Clone, Copy, Debug)]
struct CellSpot {
    row: usize,
    col: usize,
    first: bool,
}

/// A table of the story or of a cell's text, as the editor lists it. Its cells' fields are built while they show
/// ([`cell_item`]), so a long table costs what the view shows.
struct TableItem {
    id: u64,
    table: Option<Arc<Table>>,
    /// `Table: {rows} rows, {columns} columns`, with ` (nested too deep to show)` past the deepest level shown.
    header: String,
    /// The style name of the anchor's paragraph.
    style: String,
    /// The text it is anchored in stops fitting at the table: the accessible name of the mark there.
    overset: Option<String>,
    view: TableView,
    /// The owning cells it lists while expanded, in the order it lists them; none while collapsed.
    cells: Arc<[CellSpot]>,
    /// For each placed cell, the composition of its first placement that is not a repeat.
    placements: HashMap<(usize, usize), Arc<ComposedStory>>,
    /// The table does not fit its frames: a cell with no placement is overset from its start.
    clipped: bool,
    /// How deep it is nested: 1 for a table of the story's own text.
    depth: usize,
    /// Nested deeper than the editor shows the cells of: it shows only its header row and cannot be expanded.
    deep: bool,
    /// `Document::text_story` resolves its cells, so they can be edited.
    editable: bool,
    /// The page the table's anchor is on, for the variables in its cells.
    page: Option<usize>,
    /// Where the named lists start in each cell ([`Paras::cell_starts`]).
    lists: Vec<Option<Arc<ListCounters>>>,
    fallback: Fallback,
}

impl TableItem {
    /// How far its header row and its cells are indented from the editor's text column, in screen points.
    fn indent(&self) -> f32 {
        INDENT * self.depth.saturating_sub(1) as f32
    }
}

/// A block of the editor's body, or of a cell's text.
enum Item {
    Text(Field),
    Table(TableItem),
    Note(NoteItem),
}

/// What building the editor's blocks reads: the interface language, the document and story, its composition and
/// decorations, which footnotes are expanded, the table views and cell orders of the editor's story, and what the pass
/// worked out so far.
struct Lister<'a> {
    lang: &'a str,
    doc: &'a Document,
    sid: StoryId,
    cs: &'a ComposedStory,
    decor: &'a [Decoration],
    variables: &'a Variables,
    notes: &'a Notes,
    options: DisplayOptions,
    views: &'a HashMap<u64, TableView>,
    orders: &'a HashMap<u64, (Arrange, Arc<[CellSpot]>)>,
    memo: &'a std::cell::Cell<Memo>,
}

/// Which footnotes a window shows expanded: the setting for every window, and what this one shows otherwise.
#[derive(Clone, Default)]
struct Notes {
    all: bool,
    own: BTreeMap<u64, bool>,
}

impl Notes {
    fn expanded(&self, id: u64) -> bool {
        self.own.get(&id).copied().unwrap_or(self.all)
    }
}

impl Lister<'_> {
    /// The blocks of `story`: with the expanded footnotes when it is the editor's story, whose footnotes alone open.
    fn blocks(&self, story: &Story, own: bool) -> Vec<blocks::Block> {
        if own { blocks::blocks_with(story, &|id| self.notes.expanded(id)) } else { blocks::blocks(story) }
    }

    /// The decorations of the text `story` of cell or footnote `cell`, which is on page `page`.
    fn decorations(&self, story: &Story, cell: CellAddr, page: Option<usize>) -> Vec<Decoration> {
        let cx = DecorCx {
            doc: self.doc,
            sid: self.sid,
            cell: Some(cell),
            text: story,
            cs: Some(self.cs),
            page,
            lang: self.lang,
            variables: self.variables,
        };
        decor::decorate(&cx)
    }

    /// The page byte `at` of the editor's story is on, when a variable could show it.
    fn page_at(&self, at: usize) -> Option<usize> {
        if self.doc.text_variables.is_empty() { None } else { page_of(self.doc, self.cs, at) }
    }

    /// How the block of `table`, nested `depth` levels deep, shows it: collapsed past the deepest level shown. A table
    /// with no view yet takes its default, worked out once.
    fn view(&self, table: &Table, depth: usize) -> TableView {
        let mut view = match self.views.get(&table.id) {
            Some(&view) => view,
            None => {
                let mut memo = self.memo.take();
                let view = *memo.views.entry(table.id).or_insert_with(|| TableView::of(table));
                self.memo.set(memo);
                view
            }
        };
        view.expanded &= depth <= MAX_TABLE_NESTING;
        view
    }

    /// The owning cells of `table` in the order `arrange` lists them, worked out once per revision of the document.
    fn cells(&self, table: &Table, arrange: Arrange) -> Arc<[CellSpot]> {
        if let Some((_, cells)) = self.orders.get(&table.id).filter(|(at, _)| *at == arrange) {
            return cells.clone();
        }
        let mut memo = self.memo.take();
        let cells = match memo.orders.get(&table.id).filter(|(at, _)| *at == arrange) {
            Some((_, cells)) => cells.clone(),
            None => {
                let mut before = None;
                let spot = |(row, col): (usize, usize)| {
                    let line = if arrange == Arrange::Rows { row } else { col };
                    CellSpot { row, col, first: before.replace(line) != Some(line) }
                };
                let cells: Arc<[CellSpot]> = arranged(table, arrange).into_iter().map(spot).collect();
                memo.orders.insert(table.id, (arrange, cells.clone()));
                cells
            }
        };
        self.memo.set(memo);
        cells
    }
}

/// A text whose blocks the editor lists: its story, or the text of a table cell.
struct HostText<'a> {
    story: &'a Story,
    paras: &'a Paras,
    /// The cell and its accessible name; `None` for the editor's story.
    cell: Option<(CellAddr, &'a str)>,
    /// The caption on a table cell's rule.
    rule: &'a str,
    /// Its text blocks refuse edits.
    read_only: bool,
    /// How deep the tables anchored in it are nested: 1 in the editor's story.
    depth: usize,
    /// Its composition: the story's, or the cell's first placement that is not a repeat.
    cs: Option<&'a ComposedStory>,
    /// The first byte of it that does not fit.
    overset: Option<usize>,
    /// The text that does not fit starts in it, not in a text before it.
    overset_starts: bool,
    /// The depth ruler's values, beside the story's own text while the ruler shows.
    depths: Option<&'a [(usize, f64)]>,
    /// The story's text block before the outermost table, and its length; `None` in the story itself.
    root: Option<(usize, usize)>,
    /// The page it is on, for a cell.
    page: Option<usize>,
}

/// The blocks of `h`, in text order: one text block for a text without tables and expanded footnotes.
fn list_blocks(l: &Lister, h: &HostText) -> Vec<Item> {
    let split = l.blocks(h.story, h.cell.is_none());
    let last = split.len().saturating_sub(1);
    let ranges: Vec<_> = split
        .iter()
        .filter_map(|block| match block {
            blocks::Block::Text(range) => Some(range.clone()),
            blocks::Block::Table { .. } | blocks::Block::Note { .. } => None,
        })
        .collect();
    let own;
    let decorations = match h.cell {
        None => l.decor,
        Some((addr, _)) => {
            own = l.decorations(h.story, addr, h.page);
            own.as_slice()
        }
    };
    let mut found = decor::by_block(decorations, &ranges).into_iter();
    // Each footnote with its reference's decoration, both in text order.
    let mut notes = HashMap::new();
    if split.iter().any(|block| matches!(block, blocks::Block::Note { .. })) {
        notes.extend(decorations.iter().filter(|d| d.note.is_some()).zip(&h.story.notes).map(|(d, note)| (note.id, (d, &note.text))));
    }
    let mut items = Vec::with_capacity(split.len());
    let (mut texts, mut tables, mut before_len) = (0usize, 0usize, 0usize);
    let fallback = |texts: usize, before_len: usize| {
        let block = texts.saturating_sub(1);
        let before = match h.cell {
            Some((addr, _)) => Stop::Cell(addr, block),
            None => Stop::Text(block),
        };
        Fallback { before, at: before_len, root: h.root.unwrap_or((block, before_len)) }
    };
    for (i, block) in split.iter().enumerate() {
        match block {
            blocks::Block::Text(range) => {
                let mut field = text_block(l, h, range, i == last, found.next().unwrap_or_default());
                if let Some((addr, name)) = h.cell {
                    field.cell = Some(addr);
                    field.name = name.to_owned();
                    field.rule = (texts == 0).then(|| h.rule.to_owned());
                    // As far as the table the cell is in.
                    field.indent = INDENT * h.depth.saturating_sub(2) as f32;
                    field.read_only = h.read_only;
                }
                // A text block after a table is told apart from the ones before it by the tables it follows.
                if tables > 0 {
                    field.name = crate::i18n::tr(l.lang, "{name}, after table {number}")
                        .replace("{number}", &tables.to_string())
                        .replace("{name}", &field.name);
                }
                items.push(Item::Text(field));
                texts += 1;
                before_len = range.len();
            }
            blocks::Block::Table { range, table, para } => {
                items.push(Item::Table(table_item(l, h, range, (*table, *para), fallback(texts, before_len))));
                tables += 1;
            }
            blocks::Block::Note { id, .. } => {
                if let Some(&(reference, text)) = notes.get(id) {
                    items.push(Item::Note(note_item(l, *id, reference, text, fallback(texts, before_len))));
                }
            }
        }
    }
    items
}

/// The expanded footnote `id`: its header row, named as its reference is, and its text.
fn note_item(l: &Lister, id: u64, reference: &Decoration, text: &Story, fallback: Fallback) -> NoteItem {
    let header = reference.name.clone().unwrap_or_default();
    let addr = CellAddr::footnote(id);
    let page = l.page_at(reference.story.start);
    // A footnote goes where its reference does.
    let overset = l.cs.overset_at.filter(|&at| at <= reference.story.start).map(|_| 0);
    let host = HostText {
        story: text,
        paras: &Paras::of(l.doc, text, None, l.variables),
        cell: Some((addr, header.as_str())),
        rule: "",
        read_only: false,
        depth: 1,
        cs: None,
        overset,
        overset_starts: false,
        depths: None,
        root: Some(fallback.root),
        page,
    };
    let mut field = text_block(l, &host, &(0..text.text.len()), true, l.decorations(text, addr, page));
    (field.cell, field.name, field.indent) = (Some(addr), header.clone(), NOTE_INDENT);
    NoteItem { id, header, field, fallback }
}

/// What a window of the editor shows of its story this frame.
struct Snapshot {
    target: Target,
    /// The window's number.
    window: u32,
    sid: StoryId,
    doc: Arc<Document>,
    lang: String,
    cs: Arc<ComposedStory>,
    decor: Arc<KeptDecor>,
    variables: Variables,
    notes: Notes,
    /// The table views of the editor's story, by table id.
    views: HashMap<u64, TableView>,
    /// The cell orders of the editor's tables kept at the document's revision, by table id.
    orders: HashMap<u64, (Arrange, Arc<[CellSpot]>)>,
    /// What the pass works out beyond `views` and `orders`, kept for the next passes after it.
    memo: std::cell::Cell<Memo>,
    /// The document's revision.
    revision: u64,
    view: View,
    /// The words and characters of the story.
    counts: (usize, usize),
    /// The story's blocks, in text order: one text block for a story without tables and expanded footnotes.
    items: Vec<Item>,
}

impl Snapshot {
    /// The story window `k` is open on, while its document is the active one.
    fn of(app: &DesignApp, k: usize) -> Option<Snapshot> {
        let window = app.story_editors.get(k)?;
        let target = window.target;
        let st = app.session.active().filter(|st| st.uid == target.doc)?;
        let sid = target.story;
        let story = st.doc.story(sid)?;
        let cs = app.session.cache.get(&st.doc, sid, None);
        let lang = app.ui.language.as_str();
        let kept = window.view.decor.as_ref().filter(|kept| kept.story == sid && kept.lang == lang && Arc::ptr_eq(&kept.doc, &st.doc));
        let decor = kept.cloned().unwrap_or_else(|| Arc::new(KeptDecor::of(app, &st.doc, story, &cs)));
        let view = View {
            unit: st.doc.settings.vertical_units,
            style_width: app.ui.story_editor_style_column.then(|| style_column_width(app.ui.story_editor_style_width)),
            ruler: app.ui.story_editor_depth_ruler,
            size: app.ui.story_editor_size.clamp(8.0, 36.0),
            marks: app.ui.story_editor_paragraph_marks,
            both_sides: app.ui.story_editor_paragraph_marks && decor.both_ways,
            overset: crate::i18n::tr(lang, "Overset").to_owned(),
            overset_short: crate::i18n::tr(lang, "OV").to_owned(),
            theme: Theme::named(&app.ui.story_editor_theme),
            caret: Caret::named(&app.ui.story_editor_caret),
            blink: app.ui.story_editor_caret_blink,
        };
        let views: HashMap<u64, TableView> = app
            .story_editor_view
            .tables
            .iter()
            .filter(|((doc, s, _), _)| *doc == target.doc && *s == sid)
            .map(|(&(_, _, table), &v)| (table, v))
            .collect();
        let orders = match &window.view.orders {
            Some(kept) if kept.target == target && kept.revision == st.revision => kept.tables.clone(),
            _ => HashMap::new(),
        };
        let memo = std::cell::Cell::new(Memo::default());
        let depths = view.ruler.then(|| line_depths(&cs));
        let mut s = Snapshot {
            target,
            window: window.n,
            sid,
            doc: st.doc.clone(),
            lang: lang.to_owned(),
            variables: Variables::new(decor.running.clone(), decor.xrefs.clone()),
            decor: decor.clone(),
            notes: Notes { all: app.ui.story_editor_footnotes, own: window.notes.clone() },
            views,
            orders,
            memo,
            revision: st.revision,
            cs: cs.clone(),
            view,
            counts: window.counts(),
            items: Vec::new(),
        };
        let host = HostText {
            story,
            paras: &decor.paras,
            cell: None,
            rule: "",
            read_only: false,
            depth: 1,
            cs: Some(&*cs),
            overset: cs.overset_at,
            overset_starts: true,
            depths: depths.as_deref(),
            root: None,
            page: None,
        };
        s.items = list_blocks(&s.lister(), &host);
        Some(s)
    }

    fn lister(&self) -> Lister<'_> {
        Lister {
            lang: &self.lang,
            doc: &self.doc,
            sid: self.sid,
            cs: &self.cs,
            decor: &self.decor.found,
            variables: &self.variables,
            notes: &self.notes,
            options: DisplayOptions { leading_tab_em: Some(LEADING_TAB_EM) },
            views: &self.views,
            orders: &self.orders,
            memo: &self.memo,
        }
    }

    /// The story is one text block, which fills the panel rather than being listed in a scroll container.
    fn is_one_text(&self) -> bool {
        matches!(self.items.as_slice(), [Item::Text(_)])
    }
}

impl KeptDecor {
    fn of(app: &DesignApp, doc: &Arc<Document>, story: &Story, cs: &ComposedStory) -> KeptDecor {
        let lang = app.ui.language.clone();
        let running = has_running(doc, story).then(|| app.session.cache.running_index(doc));
        let xrefs = any_xrefs(story).then(|| app.session.cache.xref_index(doc));
        let variables = Variables::new(running.clone(), xrefs.clone());
        let cx = DecorCx { doc, sid: story.id, cell: None, text: story, cs: Some(cs), page: None, lang: &lang, variables: &variables };
        let found = decor::decorate(&cx);
        let paras = Paras::of(doc, story, None, &variables);
        KeptDecor { doc: doc.clone(), story: story.id, found, paras, both_ways: any_right_to_left(doc, story, 1), running, xrefs, lang }
    }
}

/// What the style name column shows for paragraph `para` of `story`: its style's name in the interface language, after
/// its bullet or number.
fn style_label(lang: &str, story: &Story, paras: &Paras, para: usize) -> String {
    let style = story.paras.get(para).map_or("", |para| crate::i18n::style_name(lang, &para.style));
    match paras.labels.get(para) {
        Some(Some(label)) => format!("{label} {style}"),
        _ => style.to_owned(),
    }
}

/// The paragraph of `story` that each paragraph `display` lays out starts in, `display` showing the text over `range`.
/// The mark for hidden text takes the returns in that text with it, and a text that ends in a return shows the empty
/// row after it.
fn laid_paras(story: &Story, range: &std::ops::Range<usize>, display: &Display) -> Vec<usize> {
    let mut from = range.start;
    let mut para = story.para_at(from);
    let mut out = vec![para];
    for (at, _) in display.text.match_indices('\n') {
        let to = range.start + display.to_story(at + 1);
        para += story.text.get(from..to).map_or(0, |text| text.matches('\n').count());
        from = to;
        out.push(para);
    }
    out
}

/// The accessible name of the mark where text stops fitting, `rest` being how the overset text starts.
fn overset_name(lang: &str, rest: &str) -> String {
    let tr = |text: &str| crate::i18n::tr(lang, text).to_owned();
    if rest.is_empty() { tr("Overset") } else { tr("Overset from “{text}”").replace("{text}", rest) }
}

/// The field of the text block over `range` of `h`: its text with `found`, the decorations that touch it, and the overset
/// point and the depth ruler's values that fall in it (in the last block, also those at the end of the story).
fn text_block(l: &Lister, h: &HostText, range: &std::ops::Range<usize>, last: bool, found: Vec<Decoration>) -> Field {
    let inside = |at: usize| range.contains(&at) || (last && at == range.end);
    let display = Display::new(&h.story.text[range.clone()], decor::substitutes(&found, range), l.options);
    let shown = |at: usize| display.to_shown(at.clamp(range.start, range.end) - range.start, Side::Before);
    let overset = h.overset.and_then(|at| {
        if inside(at) {
            let rest = || windows::title_text(h.story.text.get(at..).unwrap_or_default());
            return Some(Overset { at: shown(at), name: h.overset_starts.then(|| overset_name(l.lang, &rest())) });
        }
        (at < range.start).then_some(Overset { at: 0, name: None })
    });
    let paras = laid_paras(h.story, range, &display);
    Field {
        cell: None,
        range: range.clone(),
        styles: paras.iter().map(|&para| style_label(l.lang, h.story, h.paras, para)).collect(),
        rtl: paras.iter().map(|&para| h.paras.rtl.get(para).copied().unwrap_or(false)).collect(),
        overset,
        depths: h.depths.map(|depths| depths.iter().filter(|(at, _)| inside(*at)).map(|&(at, depth)| (shown(at), depth)).collect()),
        decor: drawn(&display, range, found),
        display,
        name: crate::i18n::tr(l.lang, "Story Editor").to_owned(),
        rule: None,
        indent: 0.0,
        read_only: false,
    }
}

/// The decorations `found` in the text over `range` as they show in `display`, in the order they start there. One whose
/// text the display does not replace, for another replacement covers it, is left out.
fn drawn(display: &Display, range: &std::ops::Range<usize>, found: Vec<Decoration>) -> Vec<Drawn> {
    // Several names can stand at one place of the text: they are told apart by their order.
    let mut pieces: HashMap<std::ops::Range<usize>, VecDeque<std::ops::Range<usize>>> = HashMap::new();
    for piece in &display.pieces {
        pieces.entry(piece.story.clone()).or_default().push_back(piece.shown.clone());
    }
    let mut out: Vec<Drawn> = Vec::with_capacity(found.len());
    for d in found {
        let story = d.story.start.max(range.start) - range.start..d.story.end.clamp(range.start, range.end) - range.start;
        let Some(shown) = pieces.get_mut(&story).and_then(VecDeque::pop_front).filter(|shown| shown.start < shown.end) else { continue };
        let Decoration { look, tip, mut name, note, .. } = d;
        if let AtomLook::Between(label) = look {
            out.extend(decor::ends(&shown, label).into_iter().map(|(shown, look)| Drawn { shown, look, tip: tip.clone(), name: name.take(), note }));
        } else {
            out.push(Drawn { shown, look, tip, name, note });
        }
    }
    out.sort_by_key(|d| d.shown.start);
    out
}

/// The table block of table `id`, anchored in paragraph `para` of `h`, covering `range` of it, shown as its view says.
/// While expanded it lists the owning cells in its arrangement, with the composition of each placed cell.
fn table_item(l: &Lister, h: &HostText, range: &std::ops::Range<usize>, (id, para): (u64, usize), fallback: Fallback) -> TableItem {
    let tr = |text: &str| crate::i18n::tr(l.lang, text).to_owned();
    let style = style_label(l.lang, h.story, h.paras, para);
    let deep = h.depth > MAX_TABLE_NESTING;
    let mut item = TableItem {
        id,
        table: None,
        header: String::new(),
        style,
        overset: None,
        view: TableView::default(),
        cells: Arc::from(Vec::new()),
        placements: HashMap::new(),
        clipped: false,
        depth: h.depth,
        deep,
        editable: true,
        page: if h.cell.is_none() { l.page_at(range.start) } else { h.page },
        lists: h.paras.cell_starts.get(&id).cloned().unwrap_or_default(),
        fallback,
    };
    let Some(table) = h.story.tables.get(&id) else { return item };
    item.table = Some(table.clone());
    item.header =
        tr("Table: {rows} rows, {columns} columns").replace("{rows}", &table.nrows().to_string()).replace("{columns}", &table.ncols().to_string());
    if deep {
        item.header.push_str(&tr(" (nested too deep to show)"));
    }
    if h.overset_starts && h.overset.is_some_and(|at| range.contains(&at)) {
        item.overset = Some(overset_name(l.lang, &item.header));
    }
    item.view = l.view(table, h.depth);
    // The story's own tables always resolve; only a nested one is looked up.
    item.editable = h.depth == 1 || l.doc.text_story(l.sid, Some(CellAddr { table: id, row: 0, col: 0 })).is_some();
    if !item.view.expanded {
        return item;
    }
    let frags: Vec<_> =
        h.cs.map(|cs| cs.frames.iter().flat_map(|frame| frame.tables.iter()).filter(|frag| frag.table == id).collect::<Vec<_>>()).unwrap_or_default();
    item.clipped = !frags.iter().any(|frag| frag.last);
    for placed in frags.iter().flat_map(|frag| frag.cells.iter()).filter(|placed| !placed.repeated) {
        item.placements.entry((placed.row, placed.col)).or_insert_with(|| placed.text.clone());
    }
    item.cells = l.cells(table, item.view.arrange);
    item
}

/// The cell `spot` of the table block `item`, named by its row and column: its text's blocks (its nested tables listed
/// as table blocks one level deeper), or the line of a graphic cell.
fn cell_item(l: &Lister, item: &TableItem, spot: CellSpot) -> Option<CellItem> {
    let table = item.table.as_ref()?;
    let cell = table.cell(spot.row, spot.col)?;
    let placed = item.placements.get(&(spot.row, spot.col));
    let overset = match placed {
        Some(cs) => cs.overset_at,
        None => item.clipped.then_some(0),
    };
    let name = cell_label(l.lang, blocks::cell_name(table, spot.row, spot.col), overset.is_some());
    let rule = if spot.first { rule_caption(l.lang, table, item.view.arrange, spot) } else { String::new() };
    if cell.graphic.is_some() {
        return Some(CellItem::Graphic { name, rule });
    }
    let from = item.lists.get(spot.row * table.ncols() + spot.col).and_then(|from| from.as_deref());
    let host = HostText {
        story: &cell.text,
        paras: &Paras::of(l.doc, &cell.text, from, l.variables),
        rule: &rule,
        cell: Some((CellAddr { table: item.id, row: spot.row, col: spot.col }, name.as_str())),
        read_only: !item.editable,
        depth: item.depth + 1,
        cs: placed.map(|cs| &**cs),
        overset,
        overset_starts: placed.is_some(),
        depths: None,
        root: Some(item.fallback.root),
        page: item.page,
    };
    Some(CellItem::Text(list_blocks(l, &host)))
}

/// The caption on the line above the first cell of a row, or of a column while `table` is arranged by columns. Header
/// and footer rows count apart from the rows between them.
fn rule_caption(lang: &str, table: &Table, arrange: Arrange, spot: CellSpot) -> String {
    let (headers, footers) = (table.header_rows(), table.nrows().saturating_sub(table.footer_rows()));
    let (text, n) = match arrange {
        Arrange::Columns => ("Column {n}", spot.col),
        Arrange::Rows if spot.row < headers => ("Header {n}", spot.row),
        Arrange::Rows if spot.row >= footers => ("Footer {n}", spot.row - footers),
        Arrange::Rows => ("Row {n}", spot.row - headers),
    };
    crate::i18n::tr(lang, text).replace("{n}", &(n + 1).to_string())
}

/// The body's focus stops in focus order, nested tables included: graphic cells take no focus.
fn stops(l: &Lister, story: &Story) -> Vec<Stop> {
    let mut out = Vec::new();
    text_stops(l, story, None, 1, &mut out);
    out
}

/// The stops of `story` (the editor's story, or the text of cell `cell`), whose tables are nested `depth` levels deep.
fn text_stops(l: &Lister, story: &Story, cell: Option<CellAddr>, depth: usize, out: &mut Vec<Stop>) {
    let mut texts = 0;
    for block in l.blocks(story, cell.is_none()) {
        match block {
            blocks::Block::Note { id, .. } => out.extend([Stop::Note(id), Stop::Cell(CellAddr::footnote(id), 0)]),
            blocks::Block::Text(_) => {
                out.push(match cell {
                    Some(addr) => Stop::Cell(addr, texts),
                    None => Stop::Text(texts),
                });
                texts += 1;
            }
            blocks::Block::Table { table: id, .. } => {
                out.push(Stop::Header(id));
                let Some(table) = story.tables.get(&id) else { continue };
                let view = l.view(table, depth);
                if !view.expanded {
                    continue;
                }
                for &CellSpot { row, col, .. } in l.cells(table, view.arrange).iter() {
                    let Some(cell) = table.cell(row, col).filter(|cell| cell.graphic.is_none()) else { continue };
                    text_stops(l, &cell.text, Some(CellAddr { table: id, row, col }), depth + 1, out);
                }
            }
        }
    }
}

/// A cell's accessible name: `Row {row}, Column {column}`, a merged cell's rows and columns, ` (header)`
/// or ` (footer)` in those rows, and ` (overset)` while its text does not fit.
fn cell_label(lang: &str, name: blocks::CellName, overset: bool) -> String {
    let tr = |text: &str| crate::i18n::tr(lang, text).to_owned();
    let n = |v: usize| v.to_string();
    let ((r0, r1), (c0, c1)) = (name.rows, name.cols);
    let mut label = match (r0 == r1, c0 == c1) {
        (true, true) => tr("Row {row}, Column {column}").replace("{row}", &n(r0)).replace("{column}", &n(c0)),
        (false, true) => tr("Rows {first}–{last}, Column {column}").replace("{first}", &n(r0)).replace("{last}", &n(r1)).replace("{column}", &n(c0)),
        (true, false) => tr("Row {row}, Columns {first}–{last}").replace("{row}", &n(r0)).replace("{first}", &n(c0)).replace("{last}", &n(c1)),
        (false, false) => tr("Rows {firstRow}–{lastRow}, Columns {firstColumn}–{lastColumn}")
            .replace("{firstRow}", &n(r0))
            .replace("{lastRow}", &n(r1))
            .replace("{firstColumn}", &n(c0))
            .replace("{lastColumn}", &n(c1)),
    };
    if name.header {
        label.push_str(&tr(" (header)"));
    } else if name.footer {
        label.push_str(&tr(" (footer)"));
    }
    if overset {
        label.push_str(&tr(" (overset)"));
    }
    label
}

/// An edit in one field: the field's cell and range, and the edit as bytes of the text the field's block covers.
struct FieldEdit {
    cell: Option<CellAddr>,
    range: std::ops::Range<usize>,
    edit: (usize, usize, String),
}

/// What the person did in the editor this frame.
#[derive(Default)]
struct Changes {
    /// The text edit of one field, as a range replacement of its text.
    edit: Option<FieldEdit>,
    /// The style name column's width the bar was dragged to.
    width: Option<f32>,
    /// The table whose header row asked to expand (`true`) or collapse.
    expand: Option<(u64, bool)>,
    /// The table whose context menu chose an arrangement.
    arrange: Option<(u64, Arrange)>,
    /// The stop that Up or Down left at its first or last row, and whether it was Down.
    cross: Option<(Stop, bool)>,
    /// The header row the focus goes back to: its context menu closed with a choice.
    refocus: Option<Stop>,
    /// The stop that holds the focus, and where the focus goes when its table is gone.
    focused: Option<(Stop, Fallback)>,
    /// The pending focus move's stop took the focus, with its caret where the move put it. A text field had it before the
    /// pass showed it: the text part hears of a focus given in a pass only in the next, and puts a caret that is not bound
    /// then at the end of the text.
    arrived: bool,
    /// The pending focus move's stop is in a cell the scroll container did not show.
    unshown: bool,
    /// The deepest place on the pending focus move's path ([`Reveal`]) the pass asked the scroll container to glide to.
    revealed: usize,
    /// The pass asked for a glide to the pending focus move's own cell.
    reached: bool,
    /// The selection of the focused field, in its story's text.
    selection: Option<Selected>,
    /// The selection the pass put in the focused field, for the focus move that waited.
    given: Option<Selected>,
    /// The focus move's field had the focus already: the pass put the selection there and the move is done.
    placed: bool,
    /// The stop the focus move waits for has the focus.
    reached_stop: bool,
    /// The caret of the focused field in its shown text.
    shown_caret: Option<usize>,
    /// The field that has the focus.
    held: Option<HeldField>,
    /// The field typed in, and the text it showed before.
    typed: Option<(Stop, String)>,
    /// The field that dropped what was typed in it, as [`WindowView::restarted`].
    restarted: Option<(Stop, u64)>,
    /// The footnote whose reference is what the field has selected: Enter opens or closes it.
    chosen_note: Option<u64>,
    /// The footnote whose reference or header row was clicked, or whose header row a key closed.
    note: Option<u64>,
    /// The place of the text a double click was at, to select its word.
    word: Option<(Option<CellAddr>, usize)>,
    /// The field a Shift-press went down in, when another one of the window holds the selection.
    stopped: Option<Stop>,
    /// The primary button is down.
    button_down: bool,
}

/// Applies `changes` to the story of window `k`: the column width, the table and footnote views and the focus moves,
/// then the text edit or the selection. A text block's edit is shifted to its story's (or cell's) text, with the returns
/// that keep tables in paragraphs of their own.
fn apply(app: &mut DesignApp, k: usize, s: &Snapshot, changes: Changes) {
    let Changes { edit, width, expand, arrange, cross, refocus, focused, arrived, unshown, revealed, reached, .. } = changes;
    let had_focus = app.story_editors.get(k).is_some_and(|w| w.view.focused.is_some());
    if let Some(pressed) = changes.stopped {
        let stopped = app.story_editors.get(k).and_then(|w| up_to_edge(&w.view, s, pressed));
        if let Some(window) = app.story_editors.get_mut(k) {
            window.view.stopped = stopped;
        }
    }
    // The focus next: `app.storyEditorTable` announces a change made away from the table's header row.
    if let Some(window) = app.story_editors.get_mut(k) {
        window.view.focused = focused.map(|(stop, fallback)| FocusedStop { target: s.target, stop, fallback });
        window.view.mirrors = changes.selection.is_some() || changes.typed.is_some();
        window.view.held = changes.held;
        window.view.restarted = changes.restarted.or(window.view.restarted);
    }
    if let Some(w) = width {
        let _ = app.run("view.storyEditorStyleColumn", json!({"width": w}));
    }
    if let Some((table, expanded)) = expand {
        let _ = app.run("app.storyEditorTable", json!({"table": table, "expanded": expanded}));
    }
    if let Some((table, arrange)) = arrange {
        let _ = app.run("app.storyEditorTable", json!({"table": table, "arrange": arrange.name()}));
    }
    if let Some(window) = app.story_editors.get_mut(k) {
        if changes.placed {
            window.view.focus = None;
        }
        move_focus(&mut window.view, s, cross, (arrived, changes.reached_stop, unshown), (revealed, reached));
        if let Some(stop) = refocus {
            window.view.focus = Some(PendingFocus::new(s.target, stop, None, Reveal::Unasked));
        }
    }
    let typed = changes.typed.is_some();
    if let Some(window) = app.story_editors.get_mut(k) {
        window.view.typed = changes.typed;
        if typed {
            window.view.stopped = None;
        }
    }
    if let Some(FieldEdit { cell, range, edit }) = edit {
        apply_edit(app, k, s, (cell, &range), edit);
        return;
    }
    if typed {
        // The story takes nothing of it: the field shows the story's text again, with the caret where it was.
        take_document_selection(app, k, document_selection(app, s));
        return;
    }
    if let Some(id) = changes.note {
        let _ = app.run("view.storyEditorFootnotes", json!({"id": id, "toggle": true, "window": s.window}));
    }
    if app.story_editors.get(k).is_some_and(|w| w.view.stopped.is_some()) {
        if !changes.button_down {
            select_to_edge(app, k, s);
        }
        return;
    }
    if let Some((cell, at)) = changes.word {
        let Some(text) = app.session.active().and_then(|st| st.doc.text_story(s.sid, cell)).map(|text| text.text.clone()) else { return };
        let (from, to) = designcraft_engine::cmd::text::word_or_spaces_at(&text, at);
        // Made here, not in the field: the next pass starts with the field's selection moved to it.
        select_in_document(app, s.sid, (cell, from, to));
        return;
    }
    mirror(app, k, s, (had_focus, changes.given), changes.selection);
}

/// What a Shift-press in the field of stop `pressed` selects: from the anchor of the selection in the field that has the
/// focus to the edge of that field's block on the side of the press.
fn up_to_edge(view: &WindowView, s: &Snapshot, pressed: Stop) -> Option<Selected> {
    let held = view.held.as_ref()?;
    let (cell, anchor, _) = view.own?;
    let stops = stops(&s.lister(), s.doc.story(s.sid)?);
    let place = |stop: Stop| stops.iter().position(|&s| s == stop);
    let edge = if place(pressed)? > place(held.stop)? { held.range.end } else { held.range.start };
    Some((cell, anchor, edge))
}

/// Makes the selection a Shift-press in another block asked for, gives its field the focus back and says why it stops.
fn select_to_edge(app: &mut DesignApp, k: usize, s: &Snapshot) {
    let Some(selection) = app.story_editors.get_mut(k).and_then(|w| w.view.stopped.take()) else { return };
    select_in_document(app, s.sid, selection);
    take_document_selection(app, k, document_selection(app, s));
    let text = crate::i18n::tr(&app.ui.language, "Select within one block.").to_owned();
    app.status_announced(text);
}

/// Runs the edit `edit` of the block over `at.1` of cell or footnote `at.0`, puts the document's caret where it ends, and
/// has the next pass start with the field's caret there: the edit can take more than the person deleted (a marker's
/// label goes whole) and can end in another block (Enter in a paragraph with an expanded footnote).
fn apply_edit(app: &mut DesignApp, k: usize, s: &Snapshot, at: (Option<CellAddr>, &std::ops::Range<usize>), edit: (usize, usize, String)) {
    let (cell, range) = at;
    let sid = s.sid;
    let typed = edit.2.clone();
    let Some(text) = app.session.active().and_then(|st| st.doc.text_story(sid, cell)) else { return };
    let (a, b, text) = blocks::story_edit(text, range, edit);
    // Returns put in around the typed text do not move the caret from its end.
    let caret = a + text.find(&typed).unwrap_or(0) + typed.len();
    // Text typed beside hidden text is not hidden with it: the mark for that would swallow it.
    let params = with_cell(json!({"story": sid.0, "start": a, "end": b, "text": text, "visible": true}), cell);
    if app.run("story.replaceRange", params).is_ok() {
        select_in_document(app, sid, (cell, caret, caret));
    }
    take_document_selection(app, k, document_selection(app, s));
}

/// Has the field of window `k` take the document's selection `now` over, at the start of the pass that comes next.
fn take_document_selection(app: &mut DesignApp, k: usize, now: Option<Selected>) {
    let moved = now.and_then(|(cell, anchor, focus)| windows::stop_at(app, k, cell, anchor, focus));
    if let Some(window) = app.story_editors.get_mut(k) {
        window.view.focus = moved;
        window.view.adopt(now);
    }
}

/// Before window `k` shows its body: when the document's selection was changed outside its field since the last pass (by
/// a key the field left to the document, a command or the canvas), or the field with the focus is gone or shows in
/// another container, the field of the document's selection takes it over before the pass's typing reaches it.
fn follow_document(app: &mut DesignApp, k: usize, s: &Snapshot) {
    let now = document_selection(app, s);
    let Some(view) = app.story_editors.get(k).map(|w| &w.view) else { return };
    let Some(focused) = view.focused.filter(|_| view.focus.is_none()) else { return };
    let in_text = matches!(focused.stop, Stop::Text(_) | Stop::Cell(..));
    let gone = matches!(focused.stop, Stop::Text(_)) && !shows_stop(&s.lister(), s, focused.stop);
    let moved_out = view.held.as_ref().is_some_and(|held| held.listed == s.is_one_text());
    if now.is_some() && (view.document != now || (in_text && (gone || moved_out))) {
        take_document_selection(app, k, now);
    } else if gone {
        let last = s.items.iter().filter(|item| matches!(item, Item::Text(_))).count().saturating_sub(1);
        if let Some(window) = app.story_editors.get_mut(k) {
            window.view.focus = Some(PendingFocus::new(s.target, Stop::Text(last), Some(CaretAt::End), Reveal::Unasked));
        }
    }
}

/// `params` with the address `cell` in the commands' form.
fn with_cell(mut params: serde_json::Value, cell: Option<CellAddr>) -> serde_json::Value {
    if let Some(c) = cell {
        params["cell"] = json!({"table": c.table, "row": c.row, "col": c.col});
    }
    params
}

/// Makes `selection` in story `sid` the document's text selection.
fn select_in_document(app: &mut DesignApp, sid: StoryId, selection: Selected) {
    let (cell, anchor, focus) = selection;
    let _ = app.run("text.select", with_cell(json!({"story": sid.0, "anchor": anchor, "focus": focus}), cell));
}

/// The document's text selection, while it is in the window's story.
fn document_selection(app: &DesignApp, s: &Snapshot) -> Option<Selected> {
    let st = app.session.active().filter(|st| st.uid == s.target.doc)?;
    st.selection.text.filter(|t| t.story == s.sid).map(|t| (t.cell, t.anchor, t.focus))
}

/// Makes the selection `field` of the focused field of window `k` the document's when it is a new one. A selection made
/// elsewhere in the meantime is left for [`follow_document`]. `before` is whether the window had the focus in the last
/// pass, and the selection this pass put in the field: that shows as much of the document's as is in the field's block,
/// so it is no new one, unless it is in another text: the document's caret in a footnote that is collapsed goes to the
/// footnote's reference with the field's. A window without the focus keeps its own.
fn mirror(app: &mut DesignApp, k: usize, s: &Snapshot, before: (bool, Option<Selected>), field: Option<Selected>) {
    let (had_focus, given) = before;
    let now = document_selection(app, s);
    let Some(window) = app.story_editors.get_mut(k) else { return };
    let view = &mut window.view;
    if view.focused.is_none() {
        view.document = now;
        view.own = None;
        return;
    }
    // A move that waits gives the field its selection first.
    if view.focus.is_some() || (had_focus && view.document != now && now.is_some() && now != field) {
        return;
    }
    view.document = now;
    let Some(field) = field else { return };
    let kept = std::mem::take(&mut view.adopted) && now.is_some_and(|(cell, ..)| cell == field.0) && given == Some(field);
    if kept || view.own == Some(field) {
        view.own = Some(field);
        return;
    }
    view.own = Some(field);
    if now != Some(field) {
        select_in_document(app, s.sid, field);
        let now = document_selection(app, s);
        if let Some(window) = app.story_editors.get_mut(k) {
            window.view.document = now;
        }
    }
}

/// Moves the pending focus move on by one pass: it ends one pass after its stop took the focus
/// ([`PendingFocus::settled`]) while the stop keeps it, wherever a key moved the caret since, when its editor shows another story, when the body no longer shows its stop, or when its
/// passes run out. A stop in a cell the scroll container did not show asks once to be scrolled into view ([`Reveal`]).
/// Then Up or Down out of stop `cross.0` asks for the next stop down (caret at its start) or the one before (caret at
/// its end).
fn move_focus(
    view: &mut WindowView,
    s: &Snapshot,
    cross: Option<(Stop, bool)>,
    (arrived, holds, unshown): (bool, bool, bool),
    (revealed, reached): (usize, bool),
) {
    if let Some(pending) = view.focus.as_mut() {
        if (holds && pending.settled) || pending.target != s.target || pending.passes == 0 || !shows_stop(&s.lister(), s, pending.stop) {
            view.focus = None;
        } else {
            pending.settled |= arrived;
            pending.passes -= 1;
            pending.reveal = match pending.reveal {
                Reveal::Unasked if unshown => Reveal::To(0),
                Reveal::To(_) if reached => Reveal::Done,
                Reveal::To(asked) => Reveal::To(asked.max(revealed)),
                other => other,
            };
        }
    }
    let Some((from, down)) = cross else { return };
    let Some(story) = s.doc.story(s.sid) else { return };
    let stops = stops(&s.lister(), story);
    let Some(at) = stops.iter().position(|&stop| stop == from) else { return };
    let next = if down { stops.get(at + 1) } else { at.checked_sub(1).and_then(|before| stops.get(before)) };
    let Some(&stop) = next else { return };
    let caret = match stop {
        Stop::Header(_) | Stop::Note(_) => None,
        Stop::Text(_) | Stop::Cell(..) => Some(if down { CaretAt::Start } else { CaretAt::End }),
    };
    view.focus = Some(PendingFocus::new(s.target, stop, caret, Reveal::Unasked));
}

/// The body shows stop `stop`: it is one of [`stops`], found without listing them all.
fn shows_stop(l: &Lister, s: &Snapshot, stop: Stop) -> bool {
    let Some(story) = s.doc.story(s.sid) else { return false };
    let open = |id: u64| s.notes.expanded(id) && story.note(id).is_some();
    match stop {
        Stop::Note(id) => open(id),
        Stop::Cell(addr, block) if addr.footnote_id().is_some() => block == 0 && addr.footnote_id().is_some_and(open),
        Stop::Text(block) => block < s.items.iter().filter(|item| matches!(item, Item::Text(_))).count(),
        Stop::Header(id) => blocks::table_path(story, id).is_some_and(|path| folded(l, story, &path).is_none()),
        Stop::Cell(addr, block) => {
            let Some(mut path) = blocks::table_path(story, addr.table) else { return false };
            let Some(table) = story.find_table(addr.table) else { return false };
            let depth = path.len() + 1;
            path.push(addr);
            folded(l, story, &path).is_none()
                && l.cells(table, l.view(table, depth).arrange).iter().any(|spot| spot.row == addr.row && spot.col == addr.col)
                && table.cell(addr.row, addr.col).is_some_and(|cell| cell.graphic.is_none() && block < blocks::text_ranges(&cell.text).count())
        }
    }
}

/// The number of text blocks of cell `addr`'s text, in the tree of `story`.
fn cell_text_blocks(story: &Story, addr: CellAddr) -> Option<usize> {
    let cell = story.find_table(addr.table)?.cell(addr.row, addr.col)?;
    Some(blocks::text_ranges(&cell.text).count())
}

/// The header row of the outermost collapsed table along `path` (cells from `story` down, outermost first): the stops
/// of the cells below it are not shown.
fn folded(l: &Lister, story: &Story, path: &[CellAddr]) -> Option<Stop> {
    let mut host = story;
    for (at, addr) in path.iter().enumerate() {
        let table = host.tables.get(&addr.table)?;
        if !l.view(table, at + 1).expanded {
            return Some(Stop::Header(addr.table));
        }
        host = &table.cell(addr.row, addr.col)?.text;
    }
    None
}

/// The focus of a stop that is gone: the header row or a cell's text block of a table that was deleted goes to the text
/// block that took the table's place, at the end of the text the block before the table had (the story's, or the text
/// block of the cell that held the table, while that cell is there); a stop under a table that collapsed goes to that
/// table's header row; a text block of a cell that lost a nested table goes to the cell's last text block; a footnote
/// that collapsed goes to its reference in the text.
fn refocus_lost_stop(view: &mut WindowView, s: &Snapshot) {
    let Some(held) = view.focused.filter(|held| held.target == s.target) else { return };
    if view.focus.is_some() {
        return;
    }
    let Some(story) = s.doc.story(s.sid) else { return };
    let l = s.lister();
    let note = match held.stop {
        Stop::Note(id) => Some(id),
        Stop::Cell(addr, _) => addr.footnote_id(),
        Stop::Text(_) | Stop::Header(_) => None,
    };
    if let Some(id) = note {
        if shows_stop(&l, s, held.stop) {
            return;
        }
        let place = story.note_anchor(id).and_then(|at| {
            let texts = l.blocks(story, true).into_iter().filter_map(|b| if let blocks::Block::Text(range) = b { Some(range) } else { None });
            texts.enumerate().find(|(_, range)| range.contains(&at)).map(|(block, range)| (block, at - range.start))
        });
        let (stop, at) = match (place, held.fallback.before) {
            (Some((block, at)), _) => (Stop::Text(block), at),
            (None, before) => (before, held.fallback.at),
        };
        view.focus = Some(PendingFocus::new(s.target, stop, Some(CaretAt::At(at)), Reveal::Unasked));
        return;
    }
    let (table, cell) = match held.stop {
        Stop::Text(_) | Stop::Note(_) => return,
        Stop::Header(id) => (id, None),
        Stop::Cell(addr, block) => (addr.table, Some((addr, block))),
    };
    let (stop, caret) = match blocks::table_path(story, table) {
        Some(mut path) => {
            path.extend(cell.map(|(addr, _)| addr));
            if let Some(header) = folded(&l, story, &path) {
                (header, None)
            } else if let Some((addr, _)) = cell
                && !story.find_table(addr.table).is_some_and(|table| {
                    let arrange = l.view(table, path.len()).arrange;
                    l.cells(table, arrange).iter().any(|spot| spot.row == addr.row && spot.col == addr.col)
                        && table.cell(addr.row, addr.col).is_some_and(|c| c.graphic.is_none())
                })
            {
                // The cell's row or column was deleted, a merge covers it, or a graphic took its text's place.
                (Stop::Header(addr.table), None)
            } else if let Some((addr, block)) = cell
                && let Some(count) = cell_text_blocks(story, addr)
                && count > 0
                && block >= count
            {
                (Stop::Cell(addr, count - 1), Some(CaretAt::End))
            } else {
                return;
            }
        }
        None => {
            let fb = held.fallback;
            let in_cell = match fb.before {
                Stop::Cell(addr, block) => blocks::table_path(story, addr.table)
                    .filter(|path| {
                        let mut path = path.clone();
                        path.push(addr);
                        folded(&l, story, &path).is_none()
                    })
                    .and_then(|_| cell_text_blocks(story, addr))
                    .filter(|&count| count > 0)
                    .map(|count| (Stop::Cell(addr, block.min(count - 1)), Some(CaretAt::At(fb.at)))),
                Stop::Text(_) | Stop::Header(_) | Stop::Note(_) => None,
            };
            in_cell.unwrap_or_else(|| {
                let texts = s.items.iter().filter(|item| matches!(item, Item::Text(_))).count();
                let (block, at) = match fb.before {
                    Stop::Text(block) => (block, fb.at),
                    Stop::Cell(..) | Stop::Header(_) | Stop::Note(_) => fb.root,
                };
                (Stop::Text(block.min(texts.saturating_sub(1))), Some(CaretAt::At(at)))
            })
        }
    };
    view.focus = Some(PendingFocus::new(s.target, stop, caret, Reveal::Unasked));
}

/// Drops the table views of documents that closed, of stories gone from their document and of tables gone from their
/// story, and cell orders of a document revision that is gone. It looks only when a document opened, closed or changed,
/// and then only at the entries of the documents that changed.
fn prune_table_views(app: &mut DesignApp) {
    let docs = app.session.documents();
    let now: Vec<(u64, u64)> = docs.iter().map(|d| (d.uid, d.revision)).collect();
    let view = &mut app.story_editor_view;
    if now == view.pruned {
        return;
    }
    let before = std::mem::take(&mut view.pruned);
    let mut ids: HashMap<(u64, StoryId), std::collections::HashSet<u64>> = HashMap::new();
    view.tables.retain(|&(doc, sid, table), _| {
        let Some(st) = docs.iter().find(|d| d.uid == doc) else { return false };
        if before.contains(&(doc, st.revision)) {
            return true;
        }
        ids.entry((doc, sid))
            .or_insert_with(|| {
                let mut out = std::collections::HashSet::new();
                if let Some(story) = st.doc.story(sid) {
                    blocks::table_ids(story, &mut out);
                }
                out
            })
            .contains(&table)
    });
    for window in &mut app.story_editors {
        window.view.orders = window.view.orders.take().filter(|kept| now.contains(&(kept.target.doc, kept.revision)));
    }
    view.pruned = now;
}

/// Keeps what the pass `s` of window `k` worked out for the next passes: the default views of the tables it saw first (a
/// view set in the meantime stays), its cell orders at the document's revision, and the decorations.
fn keep_memo(app: &mut DesignApp, k: usize, s: &Snapshot) {
    let Memo { views, orders } = s.memo.take();
    let target = s.target;
    for (table, view) in views {
        app.story_editor_view.tables.entry((target.doc, target.story, table)).or_insert(view);
    }
    let Some(window) = app.story_editors.get_mut(k).filter(|w| w.n == s.window) else { return };
    window.view.decor = Some(s.decor.clone());
    if orders.is_empty() {
        return;
    }
    match &mut window.view.orders {
        Some(kept) if kept.target == target && kept.revision == s.revision => kept.tables.extend(orders),
        kept => *kept = Some(CellOrders { target, revision: s.revision, tables: orders }),
    }
}

/// Keeps the windows with their stories: each closes with its document or story, and hides while another document is
/// active. The dock draws their panels.
pub fn show(app: &mut DesignApp, _ctx: &egui::Context) {
    windows::sync_panels(app);
    prune_table_views(app);
}

/// The contents of the window in dock panel `panel`.
pub fn body(app: &mut DesignApp, ui: &mut egui::Ui, panel: &str) {
    let Some(k) = windows::in_panel(app, panel) else { return };
    // The dock runs a panel's body more than once in a pass to find its size. The editor fills the room it is given, so
    // such a run only takes that: it knows neither the focus nor the selection of the field, and what it noted of them
    // (no focus, no selection) the run that is drawn would go on from.
    if ui.is_sizing_pass() || craft_ui_widgets::runtime::measure::active(ui.ctx()) {
        ui.allocate_rect(ui.available_rect_before_wrap(), egui::Sense::hover());
        return;
    }
    let Some(n) = app.story_editors.get(k).map(|w| w.n) else { return };
    for key in field_keys::taken(ui.ctx(), n) {
        run_key(app, k, key);
    }
    // A key can have put the window away.
    let Some(s) = Snapshot::of(app, k).filter(|_| app.story_editors.get(k).is_some_and(|w| w.shown)) else { return };
    follow_document(app, k, &s);
    let selected = selection_counts(app, k, &s);
    if let Some(window) = app.story_editors.get_mut(k) {
        refocus_lost_stop(&mut window.view, &s);
    }
    let changes = framework::body(app, k, ui, &s, selected);
    let (focused, chosen) = (changes.focused.is_some(), changes.chosen_note);
    let edits = changes.selection.is_some() || changes.edit.is_some();
    apply(app, k, &s, changes);
    keep_memo(app, k, &s);
    if focused {
        let back = crate::keys::chords(app, "app.storyEditor");
        field_keys::arm(ui.ctx(), field_keys::Armed { window: n, platform: app.keymap.platform(), back, edits, note: chosen });
    }
    let now = document_selection(app, &s);
    if app.story_editors.get(k).is_some_and(|w| w.view.focus.is_some() || w.view.document != now) {
        // The field takes the document's selection over in another pass, and a key it left to the document asks for none.
        ui.ctx().request_repaint();
    }
}

/// Drops the focus move that opening the windows asked for.
#[cfg(test)]
pub(crate) fn leave_focus(app: &mut DesignApp) {
    app.ui.docking_raise = None;
    for window in &mut app.story_editors {
        window.view.leave();
    }
}

/// Runs a key that a field of window `k` left to the document.
fn run_key(app: &mut DesignApp, k: usize, key: field_keys::Taken) {
    use field_keys::Taken;
    let _ = match key {
        Taken::Copy => app.run("edit.copy", json!({})),
        Taken::Cut => app.run("edit.cut", json!({})),
        Taken::Paste(text, plain) => app.run(if plain { "edit.pasteWithoutFormatting" } else { "edit.paste" }, json!({"text": text})),
        Taken::Undo => app.run("edit.undo", json!({})),
        Taken::Redo => app.run("edit.redo", json!({})),
        Taken::ExtendByWord(left) => extend_by_word(app, k, left),
        Taken::BackToLayout => app.run("app.storyEditor", json!({})),
        Taken::ToggleNote(id) => {
            let window = app.story_editors.get(k).map(|w| w.n);
            app.run("view.storyEditorFootnotes", json!({"id": id, "toggle": true, "window": window}))
        }
    };
}

/// Extends the document's selection by a word as the layout does, up to the edge of the block of window `k`'s field.
fn extend_by_word(app: &mut DesignApp, k: usize, left: bool) -> Result<serde_json::Value, String> {
    let moved = app.run("text.move", json!({"dir": if left { "left" } else { "right" }, "extend": true, "word": true}))?;
    let range = app.story_editors.get(k).and_then(|w| Some(w.view.held.as_ref()?.range.clone()));
    let selection = app.session.active().and_then(|st| st.selection.text);
    if let (Some(range), Some(t)) = (range, selection) {
        let focus = t.focus.clamp(range.start, range.end);
        if focus != t.focus {
            select_in_document(app, t.story, (t.cell, t.anchor, focus));
        }
    }
    Ok(moved)
}

/// The words and characters of the document's selection in window `k`, while the window's field has one.
fn selection_counts(app: &mut DesignApp, k: usize, s: &Snapshot) -> Option<(usize, usize)> {
    let view = &app.story_editors.get(k)?.view;
    let selection = view.own.filter(|&(_, anchor, focus)| view.mirrors && anchor != focus)?;
    if let Some((doc, of, counts)) = &view.selected
        && Arc::ptr_eq(doc, &s.doc)
        && *of == selection
    {
        return Some(*counts);
    }
    let (cell, anchor, focus) = selection;
    let counts = app.session.story_counts(s.sid, cell, Some(anchor.min(focus)..anchor.max(focus)))?;
    let counts = (counts.words, counts.characters);
    if let Some(window) = app.story_editors.get_mut(k) {
        window.view.selected = Some((s.doc.clone(), selection, counts));
    }
    Some(counts)
}

/// The byte of the shown text of `display` that `at` puts the caret at, on a character boundary.
fn caret_byte(display: &Display, at: CaretAt) -> usize {
    match at {
        CaretAt::Start => 0,
        CaretAt::End => display.text.len(),
        CaretAt::At(at) => designcraft_doc::floor_char_boundary(&display.text, display.to_shown(at, Side::After)),
    }
}

/// Whether the rows of `galley` (laid out from `text`) that hold the caret at byte `caret` are its first and its last.
/// A caret at a soft wrap is at the start of the row after it.
fn caret_edges(galley: &egui::Galley, text: &str, caret: usize) -> (bool, bool) {
    let at = char_offsets(text, std::iter::once(caret)).first().copied().unwrap_or(0);
    let rows = galley.rows.len();
    let mut start = 0;
    let mut row = rows.saturating_sub(1);
    for (i, r) in galley.rows.iter().enumerate() {
        let end = start + r.char_count_including_newline().0;
        if at < end {
            row = i;
            break;
        }
        start = end;
    }
    (row == 0, row + 1 >= rows)
}

/// The edit that turns `old` into `new` as one range replacement: the bytes of `old` between their common prefix and
/// suffix, and what replaces them. `None` when they are equal.
fn minimal_edit(old: &str, new: &str) -> Option<(usize, usize, String)> {
    if old == new {
        return None;
    }
    let pre = old.bytes().zip(new.bytes()).take_while(|(a, b)| a == b).count();
    let pre = (0..=pre).rev().find(|&i| old.is_char_boundary(i) && new.is_char_boundary(i)).unwrap_or(0);
    let max_suf = old.len().min(new.len()) - pre;
    let suf = old.bytes().rev().zip(new.bytes().rev()).take(max_suf).take_while(|(a, b)| a == b).count();
    let suf = (0..=suf).rev().find(|&k| old.is_char_boundary(old.len() - k) && new.is_char_boundary(new.len() - k)).unwrap_or(0);
    Some((pre, old.len() - suf, new[pre..new.len() - suf].to_string()))
}

/// The depth ruler of the field over `text` in `bar`, beside the text laid out as `galley` from screen y `top`: its
/// strip, a short dash at the foot of each line, and a longer one with a label at the row each mark's line starts on.
/// From row `overset` on, whose text does not fit, the labels are the sign `sign`.
fn paint_ruler(
    painter: &egui::Painter,
    unit: designcraft_geom::Unit,
    (text, depths): (&str, &[(usize, f64)]),
    bar: egui::Rect,
    (galley, top): (&egui::Galley, f32),
    (overset, sign): (usize, &str),
    t: &Tokens,
) {
    painter.rect_filled(bar, 0.0, t.ruler);
    let clip = painter.clip_rect().y_range();
    let dash = |y: f32, length: f32| {
        painter.line_segment([pos2(bar.max.x - length, y), pos2(bar.max.x, y)], egui::Stroke::new(1.0, t.ruler_tick));
    };
    let mark = |y: f32, label: &str| {
        dash(y, RULER_LONG_DASH);
        painter.text(pos2(bar.min.x + 2.0, y - 1.0), egui::Align2::LEFT_BOTTOM, label, egui::FontId::proportional(RULER_LABEL_SIZE), t.ruler_text);
    };
    for (at, row) in galley.rows.iter().enumerate() {
        let y = top + row.max_y();
        if !clip.contains(y) {
            continue;
        }
        if at >= overset && (at - overset).is_multiple_of(OVERSET_LABEL_ROWS) {
            mark(y, sign);
        } else {
            dash(y, RULER_DASH);
        }
    }
    let ticks = depth_ticks(depths, unit.ruler_ticks(1.0).0);
    let rows = start_rows(galley, &char_offsets(text, ticks.iter().map(|tick| tick.0)));
    let marks = ticks.iter().zip(rows).map(|(&(_, depth), row)| (top + row.1, depth));
    for (y, depth) in spaced_marks(marks, RULER_LABEL_GAP) {
        mark(y, &crate::canvas::fmt_tick(unit.from_pt(depth)));
    }
}

/// The style name column's width for a saved or dragged `width`: kept between the narrowest and
/// widest the bar allows, and the starting width when `width` is not a number.
pub(crate) fn style_column_width(width: f32) -> f32 {
    if width.is_finite() { width.clamp(STYLE_COLUMN_RANGE.0, STYLE_COLUMN_RANGE.1) } else { STYLE_COLUMN_WIDTH }
}

/// Where the paragraph break marks go, in galley coordinates, with the corner of the mark at that
/// point: just after the last row of every paragraph that a paragraph break ends, past any spaces at
/// its end. `rtl` says which paragraphs have the right-to-left direction: those end on the left,
/// whichever way their letters run and the row is laid out.
fn paragraph_mark_spots(galley: &egui::Galley, rtl: &[bool]) -> Vec<(egui::Pos2, egui::Align2)> {
    let last_rows = galley.rows.iter().filter(|row| row.ends_with_newline);
    let sides = rtl.iter().copied().chain(std::iter::repeat(false));
    last_rows
        .zip(sides)
        .map(|(row, rtl)| {
            let rect = row.rect();
            if rtl {
                (pos2(rect.min.x - 1.0, rect.min.y), egui::Align2::RIGHT_TOP)
            } else {
                (pos2(rect.max.x + 1.0, rect.min.y), egui::Align2::LEFT_TOP)
            }
        })
        .collect()
}

/// The depth ruler's values: for each composed line that fits, its first byte and how deep the
/// story's text fills its frames at that line (points). Each line covers the band of its column
/// from one leading above its bottom (its ascent and descent when larger) to its bottom; the depth
/// is the height of the bands covered so far, added up over the story's columns and threaded
/// frames. A line set below the line before it in the same column also covers the space between
/// them (paragraph spacing, or the room a wrap object takes). Lines set side by side in one column
/// (the sub-columns of a split paragraph, or text on both sides of a wrap object) cover one band,
/// so they count once.
fn line_depths(cs: &ComposedStory) -> Vec<(usize, f64)> {
    let mut out = Vec::new();
    let mut depth = 0.0;
    for ft in &cs.frames {
        let mut covered: std::collections::BTreeMap<u32, Vec<(f64, f64)>> = std::collections::BTreeMap::new();
        let mut before: Option<(u32, f64)> = None;
        for line in &ft.lines {
            let bottom = line.baseline + line.descent;
            let mut top = bottom - line.leading.max(line.ascent + line.descent);
            if let Some((column, above)) = before
                && column == line.column
                && above < top
            {
                top = above;
            }
            before = Some((line.column, bottom));
            if top.is_finite() && bottom > top {
                depth += cover(covered.entry(line.column).or_default(), top, bottom);
            }
            out.push((line.range.start, depth));
        }
    }
    out
}

/// Adds the band `top..bottom` to `bands` (sorted, apart from one another) and returns the height
/// it covers that `bands` did not.
fn cover(bands: &mut Vec<(f64, f64)>, top: f64, bottom: f64) -> f64 {
    let overlap: f64 = bands.iter().map(|&(a, b)| (b.min(bottom) - a.max(top)).max(0.0)).sum();
    let (mut a, mut b) = (top, bottom);
    bands.retain(|&(s, e)| {
        let touches = s <= b + 1e-6 && e >= a - 1e-6;
        if touches {
            (a, b) = (a.min(s), b.max(e));
        }
        !touches
    });
    let at = bands.partition_point(|&(s, _)| s < a);
    bands.insert(at, (a, b));
    (bottom - top - overlap).max(0.0)
}

/// The depth ruler's marks, one at the first line whose depth reaches each multiple of `step`
/// (points): `(line's first byte, the multiple)`. A line that passes several multiples takes the
/// deepest.
fn depth_ticks(depths: &[(usize, f64)], step: f64) -> Vec<(usize, f64)> {
    if !(step.is_finite() && step > 0.0) {
        return Vec::new();
    }
    let mut out: Vec<(usize, f64)> = Vec::new();
    let mut reached = 0.0;
    for &(at, depth) in depths {
        if !depth.is_finite() {
            continue;
        }
        let n = (depth / step).floor();
        if n > reached {
            reached = n;
            out.push((at, n * step));
        }
    }
    out
}

/// The depth ruler's marks `(y, depth)` (y ascending) that are drawn: of the marks on one editor
/// row only the deepest, and a mark on a later row only when it is at least `gap` below the one
/// drawn before it.
fn spaced_marks(marks: impl Iterator<Item = (f32, f64)>, gap: f32) -> Vec<(f32, f64)> {
    let mut out: Vec<(f32, f64)> = Vec::new();
    for mark in marks {
        match out.last_mut() {
            Some(last) if (mark.0 - last.0).abs() < 0.5 => *last = mark,
            Some(last) if mark.0 - last.0 < gap => {}
            _ => out.push(mark),
        }
    }
    out
}

/// The editor rows `(top, bottom)` (galley coordinates) that the characters `cis` (ascending) start
/// lines on, in one pass over the rows: at a soft wrap, the row a character starts rather than the
/// end of the row before.
fn start_rows(galley: &egui::Galley, cis: &[usize]) -> Vec<(f32, f32)> {
    let mut rows = galley.rows.iter().peekable();
    let mut start = 0;
    let mut out = Vec::with_capacity(cis.len());
    for &ci in cis {
        while let Some(row) = rows.peek() {
            let end = start + row.char_count_including_newline().0;
            if ci < end || rows.len() == 1 {
                break;
            }
            start = end;
            rows.next();
        }
        out.push(rows.peek().map_or((0.0, 0.0), |row| (row.min_y(), row.max_y())));
    }
    out
}

/// Where character `ci` of `galley` is: its row, and, unless it is the row's first, how far across it starts (galley
/// coordinates): at its left, or its right in a row laid out from the right.
fn char_place(galley: &egui::Galley, ci: usize) -> (usize, Option<f32>) {
    let mut start = 0;
    let last = galley.rows.len().saturating_sub(1);
    for (at, row) in galley.rows.iter().enumerate() {
        let end = start + row.char_count_including_newline().0;
        if ci < end || at == last {
            let x = match row.glyphs.get(ci.saturating_sub(start)) {
                Some(glyph) => row.pos.x + if row.rtl_paragraph { glyph.max_x() } else { glyph.pos.x },
                None if row.rtl_paragraph => row.rect().min.x,
                None => row.rect().max.x,
            };
            return (at, (ci > start).then_some(x));
        }
        start = end;
    }
    (0, None)
}

/// Character indices of the byte offsets `bytes` (ascending) in `text`, for the editor's cursors.
fn char_offsets(text: &str, bytes: impl Iterator<Item = usize>) -> Vec<usize> {
    let mut chars = text.char_indices().peekable();
    let mut count = 0;
    let mut out = Vec::new();
    for byte in bytes {
        while chars.next_if(|&(i, _)| i < byte).is_some() {
            count += 1;
        }
        out.push(count);
    }
    out
}

/// Vertical offset of the first laid-out row of each paragraph, from `(row y, row ends with a newline)` in layout
/// order. A paragraph that wraps spans several rows, so counting characters per line drifts from what the editor
/// draws; the rows themselves are the truth.
fn paragraph_start_offsets(rows: impl Iterator<Item = (f32, bool)>) -> Vec<f32> {
    let mut starts = Vec::new();
    let mut at_start = true;
    for (y, ends_with_newline) in rows {
        if at_start {
            starts.push(y);
        }
        at_start = ends_with_newline;
    }
    starts
}

/// The editor's body on the craft UI framework, while it is installed. Each text field is one app-defined component that
/// holds its text part and paints the style name column, its bar, the depth ruler and the overset marks beside the rows
/// the text part laid out. A story without tables is one such field filling the panel; a story with tables lists its
/// blocks in a scroll container: text blocks, and for each table its header line, its cell fields, each under a dashed
/// rule, and a closing rule. The counts under them are framework text.
mod framework {
    use super::{
        Arrange, AtomLook, CHUNK_CELLS, Caret, CellAddr, CellItem, CellSpot, Changes, Drawn, Fallback, Field, FieldEdit, HeldField, Item,
        LABEL_HEIGHT, LABEL_SIZE, Lister, NoteItem, OVERSET_BAR, OVERSET_MARGIN, OVERSET_RED, PendingFocus, RULER_LABEL_SIZE, RULER_WIDTH, Reveal,
        STYLE_BAR_WIDTH, Snapshot, Stop, TEXT_ROWS, TableItem, View, blocks, caret_byte, caret_edges, cell_item, char_offsets, char_place, edit_at,
        paint_ruler, paragraph_start_offsets, style_column_width,
    };
    use crate::DesignApp;
    use craft_behavior::{CursorIcon, Metrics, MoveMods, NavMove, PartKey, PlainText, PressPhase, Proposal, Sense};
    use craft_ui_widgets::contract::{
        Access, Bind, BindMut, Common, Component, Cx, Edit as _, EditResponse, Entry, Focus as _, Input, Lazy, MeasureCx, Name, NoValue, Outcome,
        PaintUi, PartsCx, Pointer as _, Props as _, Remember as _, Role, Scroll, Show as _, ShowContainer as _, Sizing, ThemeScope,
    };
    use craft_ui_widgets::controls::disclosure::DisclosureGlyph;
    use craft_ui_widgets::display::{Shade, Text};
    use craft_ui_widgets::layout_components::{Row, Stack};
    use craft_ui_widgets::menu::Menu;
    use craft_ui_widgets::primitives::{TextKey, TextLayout, TextOptions, TextRun, Wrap};
    use craft_ui_widgets::runtime::focus::{FocusRequest, KeepKeys, KeyUse};
    use craft_ui_widgets::style::{ComponentStyle, StyleCx, TypeRole};
    use egui::{FontId, Pos2, Rangef, Rect, Response, Stroke, Vec2, pos2, vec2};

    const TEXT: PartKey = PartKey::new("text");
    const BAR: PartKey = PartKey::new("bar");
    const STYLE: PartKey = PartKey::new("style");
    const DECOR: PartKey = PartKey::new("decor");
    const OVERSET: PartKey = PartKey::new("overset");
    /// The least room the text takes beside the columns, in screen points.
    const LEAST_TEXT: Vec2 = Vec2::new(120.0, 60.0);
    /// Room a text field takes beyond its laid-out rows: the text part's one-point margin above and below.
    const TEXT_SLACK: f32 = 2.0;
    /// Height of a table block's header line and of a graphic cell's line, in screen points.
    const LINE_HEIGHT: f32 = 22.0;
    /// Size of the text on those lines, in points.
    const LINE_TEXT_SIZE: f32 = 13.0;
    /// Side of the table icon on a header line, in screen points.
    const ICON: f32 = 16.0;
    /// Height of a dashed rule of a table block without a caption, the rule centred in it, in screen points.
    const RULE_ROOM: f32 = 7.0;
    /// How far from the start of a line the caption on it stands: on a table's rule, and on the overset line.
    const RULE_LEAD: f32 = 24.0;
    const OVERSET_LEAD: f32 = 4.0;
    /// How wide the accessible node of the overset label is, in screen points.
    const OVERSET_LABEL: f32 = 60.0;

    fn text_key() -> TextKey<String> {
        TextKey::new(TEXT)
    }

    /// The look of the editor's fields and lines: no surface of their own; the text parts and the columns are the body.
    #[derive(Clone, Debug, PartialEq)]
    pub(super) struct StoryTextStyle;

    impl ComponentStyle for StoryTextStyle {
        fn metrics(&self) -> Metrics {
            Metrics::new()
        }
    }

    /// A drag of the bar: the column's width and the pointer's x where it started.
    #[derive(Clone, Default)]
    struct Held {
        drag: Option<(f32, f32)>,
    }

    /// Whether the caret was on the text's first row and on its last, as the last pass laid the text out: an Up or
    /// Down there leaves the field.
    #[derive(Clone, Default)]
    struct Edges {
        first: bool,
        last: bool,
    }

    /// What a field reports: the text's edit, the column width the bar was dragged to in this pass, whether Up (`false`)
    /// or Down (`true`) left the field at its first or last row, and whether it holds the focus.
    #[derive(Debug)]
    pub(super) struct StoryTextOutput {
        pub(super) edit: EditResponse<String>,
        pub(super) width: Option<f32>,
        pub(super) cross: Option<bool>,
        pub(super) focused: bool,
        /// Where its decorations show, while the text part shows the field's text and no draft of another.
        places: Option<Vec<Place>>,
        /// The text part's laid-out text, where that is on the screen, and the part's own rectangle.
        layout: Option<(std::sync::Arc<egui::Galley>, Pos2, Rect)>,
    }

    /// One row's stretch of a decoration.
    #[derive(Clone, Copy, Debug)]
    struct Place {
        rect: Rect,
        /// The decoration, an index into [`Field::decor`].
        decor: usize,
        /// It is the decoration's first row.
        first: bool,
        /// The row is laid out from the right.
        rtl: bool,
    }

    /// Where a field's overset text starts, in screen points.
    #[derive(Clone, Copy, Debug)]
    struct OversetPlace {
        /// The top and the foot of the row it starts on.
        top: f32,
        bottom: f32,
        /// How far across the row it starts, unless with the row.
        step: Option<f32>,
        /// The row is laid out from the right. Not the paragraph's direction: the line follows the letters on the screen.
        rtl: bool,
        /// The first row that does not fit whole.
        whole: usize,
    }

    impl OversetPlace {
        /// The y of the line that stands under the last text that fits, or over the row when none on it does.
        fn line(&self) -> f32 {
            if self.step.is_some() { self.bottom } else { self.top }
        }

        /// The label's place, on the line where rows start, `across` being the width of the text.
        fn label(&self, across: Rangef) -> Rect {
            let x = if self.rtl { across.max - OVERSET_LABEL } else { across.min };
            Rect::from_min_size(pos2(x, self.line() - LABEL_HEIGHT / 2.0), vec2(OVERSET_LABEL, LABEL_HEIGHT))
        }
    }

    impl Outcome for StoryTextOutput {
        type Value = String;

        fn response(&self) -> &Response {
            &self.edit.response
        }
    }

    /// The editor draws its own text cursor: one the text part has no shape for, or one that does not blink.
    fn own_caret(view: &View) -> bool {
        view.caret != Caret::Bar || !view.blink
    }

    /// Where a field's or line's columns are: the style names and their bar while the column shows, the depth ruler
    /// while it shows, and the text in the rest, left to right, `indent` in from the ruler.
    struct Geometry {
        column: Option<Rect>,
        bar: Option<Rect>,
        ruler: Option<Rect>,
        text: Rect,
    }

    fn geometry(view: &View, rect: Rect, indent: f32) -> Geometry {
        let mut x = rect.min.x;
        let mut take = |width: Option<f32>| {
            width.map(|width| {
                let taken = Rect::from_x_y_ranges(x..=(x + width).min(rect.max.x), rect.y_range());
                x = taken.max.x;
                taken
            })
        };
        let column = take(view.style_width);
        let bar = take(view.style_width.map(|_| STYLE_BAR_WIDTH));
        let ruler = take(view.ruler.then_some(RULER_WIDTH));
        let x = (x + indent).min(rect.max.x);
        let text = Rect::from_x_y_ranges(x..=rect.max.x, rect.y_range());
        Geometry { column, bar, ruler, text }
    }

    /// The height of the dashed rule above a table cell, with its caption on it.
    fn rule_height(rule: Option<&str>) -> f32 {
        match rule {
            None => 0.0,
            Some("") => RULE_ROOM,
            Some(_) => LABEL_HEIGHT,
        }
    }

    /// A line across `across` at screen y `y`, dashed or solid, broken by the small caption `caption`, which stands `lead`
    /// in from the left end, or from the right one with `rtl`.
    fn paint_rule(
        painter: &egui::Painter,
        (across, y): (Rangef, f32),
        caption: &str,
        (lead, rtl): (f32, bool),
        (color, dashed): (egui::Color32, bool),
    ) {
        let stroke = Stroke::new(1.0, color);
        let line = |from: f32, to: f32| {
            let ends = [pos2(from, y), pos2(to, y)];
            if from >= to {
                return;
            }
            if dashed {
                painter.extend(egui::Shape::dashed_line(&ends, stroke, 4.0, 3.0));
            } else {
                painter.line_segment(ends, stroke);
            }
        };
        if caption.is_empty() {
            line(across.min, across.max);
            return;
        }
        let galley = painter.layout_no_wrap(caption.to_owned(), FontId::proportional(RULER_LABEL_SIZE), color);
        let size = galley.size();
        let x = if rtl { across.max - lead - size.x } else { across.min + lead };
        line(across.min, (x - 2.0).min(across.max));
        line((x + size.x + 2.0).max(across.min), across.max);
        painter.galley(pos2(x, y - size.y / 2.0), galley, color);
    }

    /// The line where text stops fitting, labelled `label`: over the rest of the row at `place`, down before its first
    /// character that does not fit, and under the start of the row; or straight across over a row none of which fits.
    fn paint_overset(painter: &egui::Painter, place: &OversetPlace, across: Rangef, label: &str, color: egui::Color32) {
        let stroke = Stroke::new(1.0, color);
        let mut under = across;
        if let Some(x) = place.step {
            let x = x.min(across.max).max(across.min);
            let end = if place.rtl { across.min } else { across.max };
            painter.line_segment([pos2(x, place.top), pos2(end, place.top)], stroke);
            painter.line_segment([pos2(x, place.top), pos2(x, place.bottom)], stroke);
            under = if place.rtl { Rangef::new(x, across.max) } else { Rangef::new(across.min, x) };
        }
        paint_rule(painter, (under, place.line()), label, (OVERSET_LEAD, place.rtl), (color, false));
    }

    /// Where the text part goes in the text column `column` of a field showing `value`: under the cell's rule, after the
    /// margin for the overset bar, and, while paragraph marks show, clear of the gutter they are drawn in.
    fn text_rect(view: &View, field: &Field, column: Rect) -> Rect {
        let mut text_rect = column;
        text_rect.min.y = (text_rect.min.y + rule_height(field.rule.as_deref())).min(text_rect.max.y);
        text_rect.min.x = (text_rect.min.x + OVERSET_MARGIN).min(text_rect.max.x);
        if view.marks {
            let gutter = view.size.round();
            text_rect.max.x = (text_rect.max.x - gutter).max(text_rect.min.x);
            if view.both_sides {
                // Leave a font-size worth of editing room when possible. In a narrower column,
                // let the clip trim the optional mark rather than taking space from the text.
                let left_gutter = (text_rect.width() - gutter).clamp(0.0, gutter);
                text_rect.min.x += left_gutter;
            }
        }
        text_rect
    }

    /// Where the decorations of `field` that show in `clip` are, with its text laid out as `galley` at `origin`: a
    /// rectangle for each row a decoration has characters on, whichever way they run.
    fn places(field: &Field, galley: &egui::Galley, origin: Pos2, clip: Rect) -> Vec<Place> {
        if field.decor.is_empty() {
            return Vec::new();
        }
        let mut ends: Vec<usize> = field.decor.iter().flat_map(|d| [d.shown.start, d.shown.end]).collect();
        ends.sort_unstable();
        ends.dedup();
        let chars = char_offsets(&field.display.text, ends.iter().copied());
        let char_at = |byte: usize| ends.binary_search(&byte).ok().and_then(|k| chars.get(k)).copied().unwrap_or(0);
        let spans: Vec<(usize, usize)> = field.decor.iter().map(|d| (char_at(d.shown.start), char_at(d.shown.end))).collect();
        let mut out = Vec::new();
        let mut start = 0;
        for row in &galley.rows {
            let end = start + row.char_count_including_newline().0;
            let (top, bottom) = (origin.y + row.min_y(), origin.y + row.max_y());
            if bottom >= clip.min.y && top <= clip.max.y {
                for (decor, &(from, to)) in spans.iter().enumerate().filter(|(_, (from, to))| *from < end && *to > start) {
                    let glyphs = row.glyphs.iter().skip(from.saturating_sub(start)).take(to.min(end) - from.max(start));
                    let across = glyphs.map(|g| (g.pos.x, g.max_x())).reduce(|a, b| (a.0.min(b.0), a.1.max(b.1)));
                    let Some((left, right)) = across else { continue };
                    let x = origin.x + row.pos.x;
                    let rect = Rect::from_x_y_ranges(x + left..=x + right, top..=bottom);
                    out.push(Place { rect, decor, first: from >= start, rtl: row.rtl_paragraph });
                }
            }
            start = end;
        }
        out
    }

    /// The state of the text widget that has the focus in this window: egui keeps its cursor by the widget's id, which
    /// the text part does not give out.
    fn focused_text(ctx: &egui::Context) -> Option<(egui::Id, egui::text_edit::TextEditState)> {
        let id = ctx.memory(|memory| memory.focused())?;
        Some((id, egui::text_edit::TextEditState::load(ctx, id)?))
    }

    /// The selection of the focused text field showing `text`, as bytes: its anchor and its caret.
    fn field_selection(ctx: &egui::Context, text: &str) -> Option<(usize, usize)> {
        let range = focused_text(ctx)?.1.cursor.char_range()?;
        let byte = |at: usize| text.char_indices().nth(at).map_or(text.len(), |(byte, _)| byte);
        Some((byte(range.secondary.index.0), byte(range.primary.index.0)))
    }

    /// Selects `text` of the focused text field from byte `anchor` to the caret at byte `caret`.
    fn select_in_field(ctx: &egui::Context, text: &str, (anchor, caret): (usize, usize)) {
        let Some((id, mut state)) = focused_text(ctx) else { return };
        let cursor = |at: usize| egui::text::CCursor::new(text.get(..at).map_or(0, |head| head.chars().count()));
        let (from, to) = (cursor(anchor), cursor(caret));
        // The same selection keeps the column Up and Down return to.
        if state.cursor.char_range().is_some_and(|now| now.secondary.index == from.index && now.primary.index == to.index) {
            return;
        }
        state.cursor.set_char_range(Some(egui::text::CCursorRange::two(from, to)));
        state.store(ctx, id);
    }

    /// Each paragraph's style name and the screen y of the first row it is laid out on.
    fn labels<'s>(field: &'s Field, layout: &TextLayout, origin: Pos2) -> impl Iterator<Item = (&'s String, f32)> {
        let starts = paragraph_start_offsets(layout.galley.rows.iter().map(|row| (row.pos.y, row.ends_with_newline)));
        field.styles.iter().zip(starts).map(move |(name, y)| (name, origin.y + y))
    }

    /// A text field of the editor: a text block of the story, or a table cell's text, beside its paragraphs' style names
    /// and, for the story's text, its depth ruler. The text part is the framework's multi-line text at the editor's text
    /// size; the columns are painted at the rows it laid out this pass. The bar between the names and the text resizes
    /// the column with the pointer; the column's width is also a View menu command, so the bar takes no keys, as the
    /// native bar takes none.
    #[derive(craft_ui_widgets::contract::Component, craft_ui_widgets::contract::Props)]
    #[component(content_painter)]
    pub(super) struct StoryText<'a> {
        #[common]
        common: Common,
        value: Bind<'a, String>,
        view: &'a View,
        field: &'a Field,
        /// The bar's accessible name: the first field's bar is a node of its own; the others' bars only drag.
        divider: Option<String>,
        /// The field fills the room it is given, as the one text of a story without tables does; otherwise it is as
        /// tall as its text, at least one row.
        fill: bool,
        /// The byte the caret is put at in this pass, when a focus move lands here.
        caret: Option<usize>,
        /// Another number than in the last pass drops what was typed in the field ([`ShowCx::restarts`]).
        restarts: u64,
        width: Option<f32>,
        cross: Option<bool>,
        places: Option<Vec<Place>>,
    }

    impl StoryText<'_> {
        /// Where the text laid out as `galley` at `origin` stops fitting.
        fn overset_place(&self, galley: &egui::Galley, origin: Pos2) -> Option<OversetPlace> {
            let byte = self.field.overset.as_ref()?.at;
            let char = char_offsets(&self.field.display.text, std::iter::once(byte)).first().copied().unwrap_or(0);
            let (at, step) = char_place(galley, char);
            let row = galley.rows.get(at)?;
            Some(OversetPlace {
                top: origin.y + row.min_y(),
                bottom: origin.y + row.max_y(),
                step: step.map(|x| origin.x + x),
                rtl: row.rtl_paragraph,
                whole: at + usize::from(step.is_some()),
            })
        }

        /// How far the overset line runs, `column` being the text column: beside the margin that holds the bar.
        fn overset_span(&self, column: Rect) -> Rangef {
            let text = text_rect(self.view, self.field, column);
            Rangef::new((column.min.x + OVERSET_BAR).min(text.max.x), text.max.x)
        }

        /// Draws the names and chips at `places` over their text, one in the selection `selected` (bytes of the shown
        /// text) with a heavier edge.
        fn paint_decor(&self, painter: &egui::Painter, places: &[Place], selected: Option<(usize, usize)>) {
            let t = self.view.tokens(painter.ctx());
            let size = self.view.size;
            for place in places {
                let Some(Drawn { shown, look, .. }) = self.field.decor.get(place.decor) else { continue };
                let rect = place.rect;
                let held = selected.is_some_and(|(a, b)| a.min(b) <= shown.start && shown.end <= a.max(b) && a != b);
                let edge = |color: egui::Color32| Stroke::new(if held { 2.0 } else { 1.0 }, if held { t.accent } else { color });
                let body = rect.shrink2(vec2(0.5, (rect.height() * 0.05).max(0.5)));
                match look {
                    AtomLook::Chip(label) => {
                        painter.rect(body, 3.0, t.button, edge(t.text_dim), egui::StrokeKind::Inside);
                        let font = FontId::proportional((size * 0.75).max(7.0));
                        painter.text(body.center(), egui::Align2::CENTER_CENTER, label, font, t.text);
                    }
                    AtomLook::End { label, opens } => {
                        // The mark points at the text it belongs to.
                        let right = *opens != place.rtl;
                        let (flat, tip) = if right { (body.min.x, body.max.x) } else { (body.max.x, body.min.x) };
                        let neck = tip + (flat - tip).clamp(-body.height() * 0.4, body.height() * 0.4);
                        let (top, middle, bottom) = (body.min.y, body.center().y, body.max.y);
                        let mut outline = vec![pos2(flat, top), pos2(neck, top), pos2(tip, middle), pos2(neck, bottom), pos2(flat, bottom)];
                        if !right {
                            // egui fills clockwise outlines.
                            outline.reverse();
                        }
                        painter.add(egui::Shape::convex_polygon(outline, t.button, edge(t.accent)));
                        let font = FontId::proportional((size * 0.7).max(7.0));
                        painter.text(pos2((flat + neck) / 2.0, middle), egui::Align2::CENTER_CENTER, label, font, t.text);
                    }
                    AtomLook::Name(color) => {
                        let color = color.map_or(t.text_dim, |[r, g, b]| egui::Color32::from_rgb(r, g, b));
                        painter.rect(body, 3.0, color.gamma_multiply(0.15), edge(color), egui::StrokeKind::Inside);
                    }
                    AtomLook::Variable => {
                        painter.rect(body, 2.0, t.accent.gamma_multiply(0.18), edge(t.accent.gamma_multiply(0.5)), egui::StrokeKind::Inside);
                    }
                    AtomLook::Between(_) | AtomLook::Plain => {}
                }
            }
        }

        /// Draws the text cursor in the shape the preferences choose, at `caret` of the text laid out as `galley` at
        /// `origin`. The standard blinking one is egui's own.
        fn paint_caret(&self, painter: &egui::Painter, galley: &egui::Galley, origin: Pos2, caret: egui::text::CCursor) {
            let t = self.view.tokens(painter.ctx());
            let stem = galley.pos_from_cursor(caret).translate(origin.to_vec2());
            // The character after the caret, at its own place: where the direction changes, that is not at the caret.
            let at = galley.layout_from_cursor(caret);
            let glyph = galley.rows.get(at.row).and_then(|row| Some((origin.x + row.pos.x, row.glyphs.get(at.column.0)?)));
            let next = glyph.map(|(_, glyph)| glyph.chr);
            let (left, right) = match glyph {
                Some((x, glyph)) => (x + glyph.pos.x, x + glyph.max_x()),
                None => (stem.center().x, stem.center().x + self.view.size * 0.5),
            };
            let cell = Rect::from_x_y_ranges(left..=right, stem.y_range());
            let bar = |width: f32| Rect::from_center_size(stem.center(), vec2(width, stem.height()));
            match self.view.caret {
                Caret::Bar => {
                    painter.rect_filled(bar(1.5), 0.0, t.text);
                }
                Caret::Thick => {
                    painter.rect_filled(bar(3.0), 0.0, t.text);
                }
                Caret::Underscore => {
                    painter.rect_filled(Rect::from_min_max(pos2(cell.min.x, cell.max.y - 1.5), cell.max), 0.0, t.text);
                }
                Caret::Block => {
                    painter.rect_filled(cell, 0.0, t.text);
                    if let Some(c) = next.filter(|c| !c.is_whitespace()) {
                        painter.text(cell.center(), egui::Align2::CENTER_CENTER, c, FontId::proportional(self.view.size), t.input);
                    }
                }
            }
        }
    }

    impl Component for StoryText<'_> {
        const ROLE: Role = Role::MULTILINE_TEXT_INPUT;
        const INPUT: Input = Input::Text;
        const OVERLAYS: bool = false;
        type Style = StoryTextStyle;
        type Output = StoryTextOutput;

        fn style(_: &StyleCx<'_>, _: StoryTextStyleKey) -> StoryTextStyle {
            StoryTextStyle
        }

        fn sense(&self) -> Sense {
            Sense::CLICK | Sense::FOCUS | Sense::TAKE_FOCUS
        }

        /// A filling field takes the room it is given; at least the columns and a little text. Any other field is the
        /// height of its text wrapped at the width it is offered.
        fn measure(&mut self, cx: &MeasureCx<'_, Self>) -> Vec2 {
            let ruler = if self.view.ruler { RULER_WIDTH } else { 0.0 };
            let columns = self.view.style_width.map_or(0.0, |w| w + STYLE_BAR_WIDTH) + ruler + self.field.indent;
            if self.fill {
                if let Proposal::Size(room) = cx.proposal
                    && room.x.is_finite()
                    && room.y.is_finite()
                {
                    return room;
                }
                return vec2(columns + LEAST_TEXT.x, LEAST_TEXT.y);
            }
            let offered = cx.room.filter(|width| width.is_finite()).or(match cx.proposal {
                Proposal::Width(width) if width.is_finite() => Some(width),
                Proposal::Size(room) if room.x.is_finite() => Some(room.x),
                _ => None,
            });
            let width = offered.unwrap_or(columns + LEAST_TEXT.x);
            let value = cx.value().map_or("", String::as_str);
            let g = geometry(self.view, Rect::from_min_size(Pos2::ZERO, vec2(width, 0.0)), self.field.indent);
            let wrap_at = text_rect(self.view, self.field, g.text).width().max(1.0);
            // The text part sets the text in the body role's face at the editor's size.
            let base = cx.tokens.typography.get(TypeRole::Body).size;
            let scale = if base > 0.0 { self.view.size / base } else { 1.0 };
            let line = cx.layout_at(&TextRun::new("M").role(TypeRole::Body).size_scale(scale), f32::INFINITY).size().y;
            let tall = cx.layout_at(&TextRun::new(value).role(TypeRole::Body).size_scale(scale).wrap(Wrap::Wrap), wrap_at).size().y;
            // The label of an overset line under the last row stands half below it.
            let label = if self.field.overset.as_ref().is_some_and(|o| o.name.is_some()) { LABEL_HEIGHT / 2.0 } else { 0.0 };
            vec2(width, rule_height(self.field.rule.as_deref()) + tall.max(line) + TEXT_SLACK + label)
        }

        fn height_follows_width(&self) -> bool {
            !self.fill
        }

        fn parts(&mut self, _: Rect, cx: &mut PartsCx<'_, Self>) {
            let g = geometry(self.view, cx.content_rect, self.field.indent);
            if let Some(bar) = g.bar {
                let _ = cx.part(BAR, bar).sense(Sense::DRAG).cursor(CursorIcon::ResizeHorizontal).drag_cursor(CursorIcon::ResizeHorizontal);
            }
            let mut options = TextOptions::new();
            if self.fill {
                options.lines = Some(TEXT_ROWS);
            } else {
                options.lines = Some(1);
                options.wraps = true;
            }
            options.size = Some(self.view.size);
            // The text starts at the top of the field, beside the style names and the ruler that follow its rows.
            options.top = true;
            // The editor has no edit menu of its own, as the native editor has none.
            options.own_menu = true;
            options.caret = self.caret;
            options.edit_target = Some(egui::IdSalt::new(self.restarts));
            if let Some(value) = cx.value() {
                let rect = text_rect(self.view, self.field, g.text);
                cx.text(text_key(), rect, &PlainText, value, &options);
            }
        }

        fn bind(&mut self) -> Option<BindMut<'_, String>> {
            Some(self.value.reborrow())
        }

        /// A plain Up with the caret on the first row, or Down on the last, as the last pass laid the text out, leaves the
        /// field: the body moves the focus to the stop before or after it. A drag of the bar sets the column's width:
        /// the width it had when the drag started plus how far the pointer has moved since, so the bar comes back with the
        /// pointer after the drag passes the narrowest or widest width.
        fn update(&mut self, cx: &mut Cx<'_, Self>) {
            let edges = cx.memory::<Edges>().clone();
            if cx.is_focused() {
                let leaves = |mv: NavMove, mods: MoveMods| {
                    mods == MoveMods::PLAIN && ((mv == NavMove::Up && edges.first) || (mv == NavMove::Down && edges.last))
                };
                self.cross = cx.intents().take_move_where(leaves).map(|(mv, _)| mv == NavMove::Down);
            }
            let caret = cx.edit_response().caret;
            let now = match (caret, cx.text(&text_key()).and_then(|outcome| outcome.layout.as_ref())) {
                (Some(caret), Some(layout)) => {
                    let (first, last) = caret_edges(&layout.galley, layout.full(), caret);
                    Edges { first, last }
                }
                _ => Edges::default(),
            };
            *cx.memory::<Edges>() = now;
            self.places = cx.text(&text_key()).and_then(|outcome| {
                let layout = outcome.layout.as_ref().filter(|layout| layout.full() == self.field.display.text)?;
                Some(places(self.field, &layout.galley, outcome.origin, cx.rect))
            });
            let Some(width) = self.view.style_width else { return };
            let mut held = cx.memory::<Held>().clone();
            let to = |held: &Held, x: f32| held.drag.map(|(width, origin)| style_column_width(width + x - origin));
            match cx.part(BAR).press.phase {
                PressPhase::DragStart { start, pos, .. } => {
                    held.drag = Some((width, start.origin.x));
                    self.width = to(&held, pos.x);
                }
                PressPhase::Drag { pos, .. } => self.width = to(&held, pos.x),
                PressPhase::Release { .. } => held.drag = None,
                _ => {}
            }
            *cx.memory::<Held>() = held;
        }

        fn paint(&mut self, ui: &mut PaintUi<'_>, cx: &Cx<'_, Self>) {
            let content = ui.content_painter(cx);
            let painter = &content.painter;
            let t = self.view.tokens(painter.ctx());
            let g = geometry(self.view, cx.content_rect, self.field.indent);
            if let Some(bar) = g.bar {
                let part = cx.part(BAR);
                let lit = part.hovered || part.press.phase.is_drag();
                let line = Rect::from_center_size(bar.center(), vec2(1.0, bar.height()));
                painter.rect_filled(line, 0.0, if lit { t.text_dim } else { t.section_divider });
            }
            if let Some(caption) = self.field.rule.as_deref() {
                let y = cx.content_rect.min.y + rule_height(Some(caption)) / 2.0;
                paint_rule(painter, (g.text.x_range(), y), caption, (RULE_LEAD, cx.env.direction().is_rtl()), (t.text_dim, true));
            }
            let Some(outcome) = cx.text(&text_key()) else { return };
            let Some(layout) = outcome.layout.as_ref() else { return };
            let origin = outcome.origin;
            if let Some(column) = g.column {
                for (name, y) in labels(self.field, layout, origin) {
                    let galley = crate::rtl::truncated(painter.ctx(), name, FontId::proportional(LABEL_SIZE), t.text_dim, column.width());
                    painter.galley(pos2(column.min.x, y), galley, t.text_dim);
                }
            }
            // The ruler and the overset marks place the composed story's offsets on the rows: not in a pass whose typing
            // the story does not hold yet, whose rows show other text.
            let Some(places) = &self.places else { return };
            let text = self.field.display.text.as_str();
            let selection = if cx.is_focused() { field_selection(painter.ctx(), text) } else { None };
            self.paint_decor(&painter.with_clip_rect(painter.clip_rect().intersect(outcome.rect)), places, selection);
            let overset = self.overset_place(&layout.galley, origin);
            let end = origin.y + layout.galley.size().y;
            let whole = overset.map_or(usize::MAX, |place| place.whole);
            if let (Some(ruler), Some(depths)) = (g.ruler, self.field.depths.as_ref()) {
                let bar = Rect::from_min_max(pos2(ruler.min.x, origin.y), pos2(ruler.max.x, end));
                let sign = (whole, self.view.overset_short.as_str());
                paint_ruler(painter, self.view.unit, (text, depths), bar, (&layout.galley, origin.y), sign, &t);
            }
            // A ¶ past each paragraph's last row, in the faint text, while the View menu shows them.
            if self.view.marks {
                let font = FontId::proportional(self.view.size);
                let marks = painter.with_clip_rect(g.text);
                for (at, align) in super::paragraph_mark_spots(&layout.galley, &self.field.rtl) {
                    marks.text(origin + at.to_vec2(), align, super::PARAGRAPH_MARK, font.clone(), t.text_dim);
                }
            }
            // A bar beside the rows that don't fit, and the line where they start.
            if let Some(row) = layout.galley.rows.get(whole) {
                let x = g.text.min.x;
                let bar = Rect::from_min_max(pos2(x, origin.y + row.min_y()), pos2(x + OVERSET_BAR, end));
                painter.rect_filled(bar, 0.0, OVERSET_RED);
            }
            if let Some(place) = overset.filter(|_| self.field.overset.as_ref().is_some_and(|o| o.name.is_some())) {
                paint_overset(painter, &place, self.overset_span(g.text), &self.view.overset, t.text_dim);
            }
            let own = own_caret(self.view) && cx.is_focused() && (!self.view.blink || outcome.caret_visible);
            if let Some(caret) = focused_text(painter.ctx()).filter(|_| own).and_then(|(_, state)| Some(state.cursor.char_range()?.primary)) {
                self.paint_caret(&painter.with_clip_rect(painter.clip_rect().intersect(outcome.rect)), &layout.galley, origin, caret);
            }
        }

        /// The first field's bar, each style name the column shows, each decoration with a name and the place where the
        /// text stops fitting, as nodes of their own.
        fn access(&self, access: &mut Access, cx: &Cx<'_, Self>) {
            let g = geometry(self.view, cx.content_rect, self.field.indent);
            if let (Some(bar), Some(divider)) = (g.bar, self.divider.as_ref()) {
                let node = access.node(BAR, Role::SPLITTER);
                node.name = Name::Text(divider.clone());
                node.bounds(bar);
            }
            for place in self.places.iter().flatten().filter(|place| place.first) {
                let Some(name) = self.field.decor.get(place.decor).and_then(|d| d.name.as_ref()) else { continue };
                let node = access.node(DECOR.at(place.decor as u64), Role::LABEL);
                node.name = Name::Text(name.clone());
                node.bounds(place.rect.intersect(cx.rect));
            }
            let Some(outcome) = cx.text(&text_key()) else { return };
            let Some(layout) = outcome.layout.as_ref() else { return };
            if let Some(name) = self.field.overset.as_ref().and_then(|o| o.name.as_ref()).filter(|_| self.places.is_some())
                && let Some(place) = self.overset_place(&layout.galley, outcome.origin)
            {
                let node = access.node(OVERSET, Role::LABEL);
                node.name = Name::Text(name.clone());
                let label = place.label(self.overset_span(g.text));
                // Scrolled out of the field, it is at the edge nearest to it.
                let at = cx.rect.clamp(label.min);
                node.bounds(if label.intersects(cx.rect) { label.intersect(cx.rect) } else { Rect::from_min_size(at, Vec2::ZERO) });
            }
            let Some(column) = g.column else { return };
            for (at, (name, y)) in labels(self.field, layout, outcome.origin).enumerate() {
                let rect = Rect::from_min_size(pos2(column.min.x, y), vec2(column.width(), LABEL_HEIGHT));
                if !rect.intersects(cx.rect) {
                    continue;
                }
                let node = access.node(STYLE.at(at as u64), Role::LABEL);
                node.name = Name::Text(name.clone());
                node.bounds(rect.intersect(cx.rect));
            }
        }

        fn finish(self, cx: Cx<'_, Self>) -> StoryTextOutput {
            let layout = cx.text(&text_key()).and_then(|outcome| Some((outcome.layout.as_ref()?.galley.clone(), outcome.origin, outcome.rect)));
            StoryTextOutput { edit: cx.edit_response(), width: self.width, cross: self.cross, focused: cx.is_focused(), places: self.places, layout }
        }
    }

    /// A line laid out on the editor's columns, in the faint text: a graphic cell under its rule, or a nested table's
    /// reason line.
    #[derive(craft_ui_widgets::contract::Component, craft_ui_widgets::contract::Props)]
    #[component(content_painter)]
    pub(super) struct BlockLine<'a> {
        #[common]
        common: Common,
        view: &'a View,
        /// The dashed rule above a cell, with its caption.
        rule: Option<&'a str>,
        text: &'a str,
        indent: f32,
    }

    impl Component for BlockLine<'_> {
        const ROLE: Role = Role::LABEL;
        const PARTS: bool = false;
        const STOPS: bool = false;
        const INPUT: Input = Input::Display;
        const OVERLAYS: bool = false;
        type Style = StoryTextStyle;
        type Output = Response;

        fn style(_: &StyleCx<'_>, _: BlockLineStyleKey) -> StoryTextStyle {
            StoryTextStyle
        }

        fn sense(&self) -> Sense {
            Sense::empty()
        }

        fn fills(&self) -> Option<craft_behavior::Axis> {
            Some(craft_behavior::Axis::X)
        }

        fn measure(&mut self, _: &MeasureCx<'_, Self>) -> Vec2 {
            vec2(LEAST_TEXT.x, rule_height(self.rule) + LINE_HEIGHT)
        }

        fn paint(&mut self, ui: &mut PaintUi<'_>, cx: &Cx<'_, Self>) {
            let content = ui.content_painter(cx);
            let painter = &content.painter;
            let t = self.view.tokens(painter.ctx());
            let rect = cx.content_rect;
            let g = geometry(self.view, rect, self.indent);
            let height = rule_height(self.rule);
            if let Some(caption) = self.rule {
                let y = rect.min.y + height / 2.0;
                paint_rule(painter, (g.text.x_range(), y), caption, (RULE_LEAD, cx.env.direction().is_rtl()), (t.text_dim, true));
            }
            let top = rect.min.y + height;
            let row = Rect::from_x_y_ranges(g.text.x_range(), top..=rect.max.y.max(top));
            let galley = crate::rtl::truncated(painter.ctx(), self.text, FontId::proportional(LINE_TEXT_SIZE), t.text_dim, row.width());
            painter.galley(pos2(row.min.x, row.center().y - galley.size().y / 2.0), galley, t.text_dim);
        }

        fn finish(self, cx: Cx<'_, Self>) -> Response {
            cx.response.clone()
        }
    }

    /// Where the pieces of a header row go in its text column `row`: the disclosure triangle, the icon
    /// and the label after them, mirrored in a right-to-left interface; and the span from the triangle to the label's
    /// end, which a primary click toggles.
    struct HeaderPlaces {
        triangle: Rect,
        icon: Rect,
        label: Pos2,
        galley: std::sync::Arc<egui::Galley>,
        span: Rect,
    }

    fn header_places(ctx: &egui::Context, row: Rect, label: &str, ink: egui::Color32, rtl: bool) -> HeaderPlaces {
        const GAP: f32 = 4.0;
        let square = |x: f32| Rect::from_min_size(pos2(x, row.center().y - ICON / 2.0), Vec2::splat(ICON));
        let room = (row.width() - 2.0 * (ICON + GAP)).max(0.0);
        let galley = crate::rtl::truncated(ctx, label, FontId::proportional(LINE_TEXT_SIZE), ink, room);
        let y = row.center().y - galley.size().y / 2.0;
        let (triangle, icon, label) = if rtl {
            let triangle = square(row.max.x - ICON);
            let icon = square(triangle.min.x - GAP - ICON);
            (triangle, icon, pos2(icon.min.x - GAP - galley.size().x, y))
        } else {
            let triangle = square(row.min.x);
            let icon = square(triangle.max.x + GAP);
            (triangle, icon, pos2(icon.max.x + GAP, y))
        };
        let span = triangle.union(Rect::from_min_size(label, galley.size())).union(Rect::from_x_y_ranges(triangle.x_range(), row.y_range()));
        HeaderPlaces { triangle, icon, label, galley, span }
    }

    /// What a header row reports: the expanded state a key or a click asked for, whether Up (`false`) or Down
    /// (`true`) left it, and whether it holds the focus. Its response is the opener of the table's context menu.
    #[derive(Debug)]
    pub(super) struct HeaderOutput {
        pub(super) response: Response,
        pub(super) set: Option<bool>,
        pub(super) cross: Option<bool>,
        pub(super) focused: bool,
    }

    impl Outcome for HeaderOutput {
        type Value = NoValue;

        fn response(&self) -> &Response {
            &self.response
        }
    }

    /// What the header row of a table block or an expanded footnote shows.
    struct HeaderRow<'a> {
        label: &'a str,
        /// The style name beside it.
        style: &'a str,
        icon: &'static str,
        indent: f32,
        expanded: bool,
        /// It cannot expand.
        fixed: bool,
        /// The text stops fitting at it: the accessible name of the mark there.
        overset: Option<&'a str>,
    }

    /// The header row of a table block or an expanded footnote: the disclosure triangle, an icon and the table's size or
    /// the footnote's number, for a table with its anchor paragraph's style in the column and the overset line above it
    /// while the story's text stops fitting at the table.
    /// It is one focus stop, a tree item with the expanded state. A primary click on the triangle or the label, Enter
    /// and Space toggle the block; Right Arrow expands it and Left Arrow collapses it (swapped in a right-to-left
    /// interface); Up and Down leave it for the stop before or after it. A table nested too deep to show has no
    /// triangle and does not expand. A secondary click on the row, Shift+F10 and the Menu key open its context menu,
    /// which hangs from the row's response.
    #[derive(craft_ui_widgets::contract::Component, craft_ui_widgets::contract::Props)]
    #[component(content_painter)]
    pub(super) struct BlockHeader<'a> {
        #[common]
        common: Common,
        view: &'a View,
        row: HeaderRow<'a>,
        set: Option<bool>,
        cross: Option<bool>,
    }

    impl BlockHeader<'_> {
        /// The height of the overset line above the row.
        fn overset_height(&self) -> f32 {
            if self.row.overset.is_some() { LABEL_HEIGHT } else { 0.0 }
        }

        /// The row itself in `rect`, under the overset line.
        fn row_rect(&self, mut rect: Rect) -> Rect {
            rect.min.y = (rect.min.y + self.overset_height()).min(rect.max.y);
            rect
        }

        fn places(&self, cx: &Cx<'_, Self>) -> (Geometry, HeaderPlaces) {
            let g = geometry(self.view, self.row_rect(cx.content_rect), self.row.indent);
            let ink = self.view.tokens(&cx.ctx).text;
            let places = header_places(&cx.ctx, g.text, self.row.label, ink, cx.env.direction().is_rtl());
            (g, places)
        }
    }

    impl Component for BlockHeader<'_> {
        const ROLE: Role = Role::TREE_ITEM;
        const PARTS: bool = false;
        const OVERLAYS: bool = false;
        const KEYS: KeyUse = KeyUse::of(Input::Pointer).with_keep(KeepKeys::BlockArrows).with_moves();
        type Style = StoryTextStyle;
        type Output = HeaderOutput;

        fn style(_: &StyleCx<'_>, _: BlockHeaderStyleKey) -> StoryTextStyle {
            StoryTextStyle
        }

        fn sense(&self) -> Sense {
            Sense::CLICK | Sense::FOCUS | Sense::TAKE_FOCUS
        }

        fn fills(&self) -> Option<craft_behavior::Axis> {
            Some(craft_behavior::Axis::X)
        }

        fn measure(&mut self, _: &MeasureCx<'_, Self>) -> Vec2 {
            vec2(LEAST_TEXT.x, self.overset_height() + LINE_HEIGHT)
        }

        fn update(&mut self, cx: &mut Cx<'_, Self>) {
            let mut expanded = self.row.expanded;
            let start = expanded;
            if let Some(activation) = cx.activation() {
                let released = match cx.press().phase {
                    PressPhase::Release { pos, .. } => Some(pos),
                    _ => None,
                };
                if activation.by_key || released.is_none_or(|pos| self.places(cx).1.span.contains(pos)) {
                    expanded = !expanded;
                }
            }
            let ours =
                |mv: NavMove, mods: MoveMods| mods == MoveMods::PLAIN && matches!(mv, NavMove::Up | NavMove::Down | NavMove::Back | NavMove::Forward);
            while let Some((mv, _)) = cx.intents().take_move_where(ours) {
                match mv {
                    NavMove::Forward => expanded = true,
                    NavMove::Back => expanded = false,
                    _ => self.cross = Some(mv == NavMove::Down),
                }
            }
            if expanded != start && !self.row.fixed {
                self.set = Some(expanded);
            }
        }

        fn access(&self, access: &mut Access, cx: &Cx<'_, Self>) {
            if !self.row.fixed {
                access.expanded(self.set.unwrap_or(self.row.expanded));
            }
            if let Some(name) = self.row.overset {
                let mut line = cx.content_rect;
                line.max.y = self.row_rect(line).min.y;
                let node = access.node(OVERSET, Role::LABEL);
                node.name = Name::Text(name.to_owned());
                node.bounds(line);
            }
        }

        fn paint(&mut self, ui: &mut PaintUi<'_>, cx: &Cx<'_, Self>) {
            let (g, places) = self.places(cx);
            let content = ui.content_painter(cx);
            let painter = &content.painter;
            let t = self.view.tokens(painter.ctx());
            let rect = self.row_rect(cx.content_rect);
            if let Some(column) = g.column {
                let galley = crate::rtl::truncated(painter.ctx(), self.row.style, FontId::proportional(LABEL_SIZE), t.text_dim, column.width());
                painter.galley(pos2(column.min.x, rect.center().y - galley.size().y / 2.0), galley, t.text_dim);
            }
            if !self.row.fixed {
                let open = if self.set.unwrap_or(self.row.expanded) { 1.0 } else { 0.0 };
                let points = DisclosureGlyph::new(open).path(places.triangle, cx.env.direction());
                painter.add(egui::Shape::convex_polygon(points, t.text_dim, Stroke::NONE));
            }
            crate::icons::paint_with(&content, places.icon, self.row.icon, t.text_dim);
            painter.galley(places.label, places.galley, t.text);
            if self.row.overset.is_some() {
                let y = rect.min.y - self.overset_height() / 2.0;
                paint_rule(painter, (g.text.x_range(), y), &self.view.overset, (OVERSET_LEAD, cx.env.direction().is_rtl()), (t.text_dim, false));
            }
        }

        fn finish(self, cx: Cx<'_, Self>) -> HeaderOutput {
            HeaderOutput { response: cx.response.clone(), set: self.set, cross: self.cross, focused: cx.is_focused() }
        }
    }

    /// The dashed rule that closes a table block, across the text column from the block's indent.
    #[derive(craft_ui_widgets::contract::Component, craft_ui_widgets::contract::Props)]
    #[component(content_painter)]
    pub(super) struct BlockRule<'a> {
        #[common]
        common: Common,
        view: &'a View,
        indent: f32,
    }

    impl Component for BlockRule<'_> {
        const ROLE: Role = Role::None;
        const PARTS: bool = false;
        const STOPS: bool = false;
        const INPUT: Input = Input::Display;
        const SHOWS_LABEL: bool = false;
        const OVERLAYS: bool = false;
        type Style = StoryTextStyle;
        type Output = Response;

        fn style(_: &StyleCx<'_>, _: BlockRuleStyleKey) -> StoryTextStyle {
            StoryTextStyle
        }

        fn sense(&self) -> Sense {
            Sense::empty()
        }

        fn fills(&self) -> Option<craft_behavior::Axis> {
            Some(craft_behavior::Axis::X)
        }

        fn measure(&mut self, _: &MeasureCx<'_, Self>) -> Vec2 {
            vec2(LEAST_TEXT.x, RULE_ROOM)
        }

        fn paint(&mut self, ui: &mut PaintUi<'_>, cx: &Cx<'_, Self>) {
            let content = ui.content_painter(cx);
            let t = self.view.tokens(content.painter.ctx());
            let g = geometry(self.view, cx.content_rect, self.indent);
            let y = cx.content_rect.center().y;
            paint_rule(&content.painter, (g.text.x_range(), y), "", (0.0, false), (t.text_dim, true));
        }

        fn finish(self, cx: Cx<'_, Self>) -> Response {
            cx.response.clone()
        }
    }

    /// Where a field shows: its id salt and focus stop, its bar's name, whether it fills the panel, and where the focus
    /// goes when the table it is in is gone.
    struct FieldSlot<S> {
        salt: S,
        stop: Stop,
        divider: Option<String>,
        fill: bool,
        fallback: Fallback,
    }

    /// Shows `field` at `slot` and records in `changes` its edit, its bar drag, its focus and an Up or Down that left it.
    /// While the pending focus move names its stop, it asks for the focus and puts its selection where the move says. A
    /// read-only field takes the focus and refuses edits.
    fn show_field<S: egui::AsIdSalt>(ui: &mut egui::Ui, view: &View, field: &Field, slot: FieldSlot<S>, cx: &ShowCx<'_>, changes: &mut Changes) {
        let FieldSlot { salt, stop, divider, fill, fallback } = slot;
        let asked = cx.pending.filter(|p| p.stop == stop);
        // A field that has the focus takes the move's selection here, before this pass's typing and arrow keys, which then
        // act on it. Any other is asked to take the focus. The caret is bound in both: the text part hears of the focus in
        // the pass after the one that asked for it, and puts a caret that is not bound at the end of the text then.
        let placed = asked.is_some_and(|p| cx.give_selection(ui.ctx(), field, p));
        let caret = asked.and_then(|p| p.caret).map(|at| caret_byte(&field.display, at));
        let asked = asked.filter(|_| !placed);
        changes.placed |= placed;
        let (restarts, restarted) = cx.restarts(field, stop);
        if restarted {
            changes.restarted = Some((stop, restarts));
        }
        let mut text = StoryText {
            common: Common::new(),
            value: Bind::given(field.display.text.clone()),
            view,
            field,
            divider,
            fill,
            caret,
            restarts,
            width: None,
            cross: None,
            places: None,
        }
        .label(field.name.clone())
        .id_salt(salt)
        .sizing(if fill { Sizing::Fill } else { Sizing::FillWidth });
        if field.read_only {
            text = text.read_only(true);
        }
        if asked.is_some() {
            text = text.request_focus(FocusRequest::Take);
        }
        if own_caret(view) {
            // egui draws no other shape: the field paints the cursor over the text.
            ui.visuals_mut().text_cursor.stroke.color = egui::Color32::TRANSPARENT;
        }
        let focus = |ctx: &egui::Context| ctx.memory(|memory| memory.focused());
        let before = focus(ui.ctx());
        let output = text.show(ui);
        if output.width.is_some() {
            changes.width = output.width;
        }
        if output.focused {
            changes.focused = Some((stop, fallback));
            changes.reached_stop |= asked.is_some();
            let heard = before == focus(ui.ctx());
            changes.arrived |= asked.is_some() && heard && (caret.is_none() || output.edit.caret == caret);
        }
        if let Some(down) = output.cross {
            changes.cross = Some((stop, down));
        }
        if extends_into(ui, stop, &output, cx) {
            changes.stopped = Some(stop);
        }
        if changes.edit.is_none()
            && !field.read_only
            && let Some(new) = output.edit.value()
            && let Some(shown) = edit_at(&field.display.text, new, output.edit.caret)
        {
            changes.typed = Some((stop, field.display.text.clone()));
            if let Some(edit) = field.display.story_edit(shown) {
                changes.edit = Some(FieldEdit { cell: field.cell, range: field.range.clone(), edit });
            }
        } else {
            pointer_on_decor(ui, field, &output, changes);
            if output.focused && output.places.is_some() && !field.read_only {
                field_selected(ui, field, stop, cx, (asked, placed), changes);
            }
        }
        if output.focused
            && let Some((widget, _)) = focused_text(ui.ctx())
        {
            let caret = changes.shown_caret.unwrap_or(0);
            changes.held = Some(HeldField { stop, widget, listed: cx.listed, caret, range: field.range.clone() });
        }
    }

    /// The pointer over `field`: the tooltip of the decoration under it, a click on a footnote's reference, and the word
    /// under a double click.
    fn pointer_on_decor(ui: &egui::Ui, field: &Field, output: &StoryTextOutput, changes: &mut Changes) {
        let (Some(places), Some((galley, origin, part))) = (&output.places, &output.layout) else { return };
        let ctx = ui.ctx();
        let Some(at) = ctx.pointer_hover_pos().filter(|at| part.contains(*at) && ui.clip_rect().contains(*at)) else {
            return;
        };
        if ctx.layer_id_at(at).is_some_and(|layer| layer != ui.layer_id()) {
            return;
        }
        let (clicked, doubled, down) = ui.input(|i| {
            let primary = egui::PointerButton::Primary;
            (i.pointer.button_clicked(primary), i.pointer.button_double_clicked(primary), i.pointer.any_down())
        });
        // The last drawn is in front.
        let under = |wanted: &dyn Fn(&Drawn) -> bool| {
            let mut found = places.iter().rev().filter(|place| place.rect.contains(at)).filter_map(|place| field.decor.get(place.decor));
            found.find(|d| wanted(d))
        };
        if clicked && let Some(id) = under(&|d| d.note.is_some()).and_then(|d| d.note) {
            changes.note = Some(id);
        } else if doubled && !field.read_only {
            let index = galley.cursor_from_pos(at - *origin).index.0;
            let byte = field.display.text.char_indices().nth(index).map_or(field.display.text.len(), |(byte, _)| byte);
            changes.word = Some((field.cell, field.range.start + field.display.to_story(byte)));
        }
        if !down && let Some(tip) = under(&|d| d.tip.is_some()).and_then(|d| d.tip.clone()) {
            let id = output.edit.response.id.with("story_editor_tip");
            egui::Tooltip::always_open(ctx.clone(), ui.layer_id(), id, egui::PopupAnchor::Pointer).gap(12.0).show(|ui| ui.label(tip));
        }
    }

    /// The shown bytes of `field` that focus move `p` selects: its anchor and its caret.
    fn asked_ends(field: &Field, p: &PendingFocus) -> Option<(usize, usize)> {
        let caret = caret_byte(&field.display, p.caret?);
        Some((p.anchor.map_or(caret, |at| caret_byte(&field.display, super::CaretAt::At(at))), caret))
    }

    /// Records the selection of the focused `field`, moved out of the pieces it shows whole. `given.0` is the focus move
    /// that is bringing the focus here: once its caret is in place, the text up to its other end is selected. `given.1`
    /// says that a move put its selection in the field before the pass.
    fn field_selected(ui: &egui::Ui, field: &Field, stop: Stop, cx: &ShowCx<'_>, given: (Option<&PendingFocus>, bool), changes: &mut Changes) {
        let (ctx, display) = (ui.ctx(), &field.display);
        let Some((anchor, caret)) = field_selection(ctx, &display.text) else { return };
        let before = cx.last.filter(|held| held.stop == stop).map(|held| held.caret);
        let mut ends = (display.snap(anchor, None), display.snap(caret, before));
        if anchor == caret {
            ends.0 = ends.1;
        }
        let (asked, placed) = given;
        let asked = if placed { cx.pending } else { asked.filter(|_| changes.arrived) };
        let wanted = asked.and_then(|p| asked_ends(field, p));
        if let Some(wanted) = wanted.filter(|_| !placed) {
            ends = wanted;
        }
        if ends != (anchor, caret) {
            select_in_field(ctx, &display.text, ends);
        }
        let story = |(anchor, caret): (usize, usize)| {
            let at = |shown: usize| field.range.start + display.to_story(shown);
            (field.cell, at(anchor), at(caret))
        };
        changes.shown_caret = Some(ends.1);
        changes.selection = Some(story(ends));
        changes.given = wanted.map(story);
        let whole = ends.0.min(ends.1)..ends.0.max(ends.1);
        changes.chosen_note = field.decor.iter().find(|d| d.note.is_some() && d.shown == whole).and_then(|d| d.note);
    }

    /// Whether this pass brought a press with Shift held in the field at `stop`, shown as `output`, while another field of
    /// the window holds the selection.
    fn extends_into(ui: &egui::Ui, stop: Stop, output: &StoryTextOutput, cx: &ShowCx<'_>) -> bool {
        let ctx = ui.ctx();
        let pressed = ui.input(|i| if i.modifiers.shift && i.pointer.primary_pressed() { i.pointer.press_origin() } else { None });
        output.places.is_some()
            && cx.last.is_some_and(|held| held.stop != stop)
            && pressed.is_some_and(|at| {
                output.edit.response.rect.contains(at)
                    && ui.clip_rect().contains(at)
                    && ctx.layer_id_at(at).is_none_or(|layer| layer == ui.layer_id())
            })
    }

    /// The height a cell's field is taken to have before it first shows: its rule and one row of text, a row being about
    /// 1.25 times the text size.
    fn cell_estimate(view: &View) -> f32 {
        RULE_ROOM + view.size * 1.25 + TEXT_SLACK
    }

    /// The header row `row`, under the id `salt`, asking for the focus while `asked`.
    fn block_header<S: egui::AsIdSalt>(ui: &mut egui::Ui, view: &View, row: HeaderRow<'_>, salt: S, asked: bool) -> HeaderOutput {
        let label = row.label.to_owned();
        let mut header = BlockHeader { common: Common::new(), view, row, set: None, cross: None }.label(label).id_salt(salt);
        if asked {
            header = header.request_focus(FocusRequest::Take);
        }
        header.show(ui)
    }

    /// What every block of a pass reads: the pending focus move, the cells from the story down to its stop's (which
    /// the scroll container runs and brings into view), the caret of the last pass, and the translator.
    struct ShowCx<'a> {
        pending: Option<&'a PendingFocus>,
        pending_path: Vec<CellAddr>,
        /// The field that had the focus in the last pass.
        last: Option<&'a HeldField>,
        /// [`super::WindowView::typed`] and [`super::WindowView::restarted`].
        typed: Option<&'a (Stop, String)>,
        restarted: Option<(Stop, u64)>,
        /// The blocks are listed in a scroll container.
        listed: bool,
        tr: &'a dyn Fn(&str) -> String,
    }

    impl ShowCx<'_> {
        /// The number `field` at `stop` last started over with, and whether it does so in this pass: when it was typed in
        /// and shows the same text again. The typing went to another block (a return after a paragraph whose footnote is
        /// expanded) or nowhere. The text part takes an unchanged text for one the app has yet to update, so it would keep
        /// the typed text and report it once more when it loses the focus.
        fn restarts(&self, field: &Field, stop: Stop) -> (u64, bool) {
            let last = self.restarted.map_or(0, |(_, number)| number);
            if self.typed.is_some_and(|(of, before)| *of == stop && *before == field.display.text) {
                return (last + 1, true);
            }
            (if self.restarted.is_some_and(|(of, _)| of == stop) { last } else { 0 }, false)
        }

        /// Gives `field` the selection of focus move `p` when it has the focus already, under the widget it had in the
        /// last pass. Whether it did.
        fn give_selection(&self, ctx: &egui::Context, field: &Field, p: &PendingFocus) -> bool {
            let holds = self
                .last
                .is_some_and(|held| held.stop == p.stop && held.listed == self.listed && ctx.memory(|memory| memory.focused()) == Some(held.widget));
            let Some(ends) = asked_ends(field, p).filter(|_| holds) else { return false };
            select_in_field(ctx, &field.display.text, ends);
            true
        }
    }

    /// The context menu of a table block's header row: Arrange By Rows and Arrange By Columns, the table's arrangement
    /// checked and holding the focus when the menu opens. A choice gives the focus back to the header row.
    fn arrange_menu(ui: &mut egui::Ui, table: &TableItem, opener: &Response, tr: &dyn Fn(&str) -> String, changes: &mut Changes) {
        let entries = [
            Entry::new(Arrange::Rows, tr("Arrange By Rows")).checked(table.view.arrange == Arrange::Rows),
            Entry::new(Arrange::Columns, tr("Arrange By Columns")).checked(table.view.arrange == Arrange::Columns),
        ];
        let menu = Menu::context(tr("Table"), opener).values().id_salt(("story_editor_table_menu", table.id)).pick(ui, &entries);
        if let Some(arrange) = menu.picked {
            changes.arrange = Some((table.id, arrange));
            changes.refocus = Some(Stop::Header(table.id));
        }
    }

    /// A table block: a group named like its header, holding the header row, its context menu, the reason line of a
    /// table whose cells cannot be edited, the cells while it is expanded and the closing rule. Its cells run in runs
    /// ([`cell_runs`]), each only while it is in view; out of view a run keeps the height it last had.
    fn table_block(ui: &mut egui::Ui, s: &Snapshot, table: &TableItem, cx: &ShowCx<'_>, changes: &mut Changes) {
        let view = &s.view;
        let l = s.lister();
        Stack::new().id_salt(("story_editor_table", table.id)).label(table.header.clone()).fill_width().show(ui, |ui, _| {
            let stop = Stop::Header(table.id);
            let asked = cx.pending.is_some_and(|p| p.stop == stop);
            let row = HeaderRow {
                label: &table.header,
                style: &table.style,
                icon: "panel-table",
                indent: table.indent(),
                expanded: table.view.expanded,
                fixed: table.deep,
                overset: table.overset.as_deref(),
            };
            let header = block_header(ui, view, row, ("story_editor_table_header", table.id), asked);
            if header.focused {
                changes.focused = Some((stop, table.fallback));
                changes.arrived |= asked;
                changes.reached_stop |= asked;
            }
            if let Some(expanded) = header.set {
                changes.expand = Some((table.id, expanded));
            }
            if let Some(down) = header.cross {
                changes.cross = Some((stop, down));
            }
            if !table.deep {
                arrange_menu(ui, table, &header.response, cx.tr, changes);
            }
            if !table.editable {
                let reason = (cx.tr)("Edit nested tables in Layout view");
                BlockLine { common: Common::new(), view, rule: None, text: &reason, indent: table.indent() }
                    .label(reason.clone())
                    .id_salt(("story_editor_table_reason", table.id))
                    .show(ui);
            }
            cell_runs(ui, s, &l, table, cx, changes);
            BlockRule { common: Common::new(), view, indent: table.indent() }.id_salt(("story_editor_table_rule", table.id)).show(ui);
        });
    }

    /// The cells of the expanded `table` in runs of [`CHUNK_CELLS`], keyed by the table's id (unique in the story's
    /// tree). While a focus move waits, the run and the cell on its stop's path glide into view, each place once
    /// ([`Reveal`]); the cell's own glide matters because a long run can hold it out of view.
    fn cell_runs(ui: &mut egui::Ui, s: &Snapshot, l: &Lister, table: &TableItem, cx: &ShowCx<'_>, changes: &mut Changes) {
        let estimate = cell_estimate(&s.view);
        let depth = table.depth.max(1);
        let held = cx.pending_path.get(depth - 1).copied().filter(|addr| addr.table == table.id);
        let own = held.is_some() && cx.pending_path.len() == depth;
        let asked = match cx.pending.map(|p| p.reveal) {
            Some(Reveal::To(asked)) => Some(asked),
            _ => None,
        };
        let (run_place, cell_place) = (2 * depth - 1, 2 * depth);
        let is_held = |spot: &CellSpot| held.is_some_and(|addr| addr.row == spot.row && addr.col == spot.col);
        for (at, run) in table.cells.chunks(CHUNK_CELLS).enumerate() {
            let holds = run.iter().any(is_held);
            let reveal = holds && asked.is_some_and(|asked| run_place > asked);
            if reveal {
                changes.revealed = changes.revealed.max(run_place);
            }
            let ran = Lazy::new(("story_editor_cells", table.id, table.view.arrange.name(), at), estimate * run.len() as f32).reveal(reveal).show(
                ui,
                |ui| {
                    for &spot in run {
                        if is_held(&spot) && asked.is_some_and(|asked| cell_place > asked) {
                            Lazy::new(("story_editor_cell_mark", table.id, spot.row, spot.col), 0.0).reveal(true).mark(ui);
                            changes.revealed = changes.revealed.max(cell_place);
                            changes.reached |= own;
                        }
                        cell_block(ui, s, l, table, spot, cx, changes);
                    }
                },
            );
            changes.unshown |= ran.is_none() && holds;
        }
    }

    /// The cell `spot` of `table`: a field for each text block of its text, the cell's rule above the first, and a table
    /// block for each table nested in it; or a graphic cell's line.
    fn cell_block(ui: &mut egui::Ui, s: &Snapshot, l: &Lister, table: &TableItem, spot: CellSpot, cx: &ShowCx<'_>, changes: &mut Changes) {
        match cell_item(l, table, spot) {
            Some(CellItem::Text(items)) => {
                let addr = CellAddr { table: table.id, row: spot.row, col: spot.col };
                let mut texts = 0usize;
                for item in &items {
                    match item {
                        Item::Text(field) => {
                            let salt = ("story_editor_cell_text", table.id, spot.row, spot.col, texts);
                            let slot = FieldSlot { salt, stop: Stop::Cell(addr, texts), divider: None, fill: false, fallback: table.fallback };
                            show_field(ui, &s.view, field, slot, cx, changes);
                            texts += 1;
                        }
                        Item::Table(nested) => table_block(ui, s, nested, cx, changes),
                        // A cell's text lists no footnotes: only those of the story's own text open.
                        Item::Note(_) => {}
                    }
                }
            }
            Some(CellItem::Graphic { name, rule }) => {
                let line = (cx.tr)("Graphic cell");
                BlockLine { common: Common::new(), view: &s.view, rule: Some(&rule), text: &line, indent: table.indent() }
                    .label(format!("{name}: {line}"))
                    .id_salt(("story_editor_graphic_cell", table.id, spot.row, spot.col))
                    .show(ui);
            }
            None => {}
        }
    }

    /// An expanded footnote: a group named like its header, holding the header row, which collapses it, and its text.
    fn note_block(ui: &mut egui::Ui, s: &Snapshot, note: &NoteItem, cx: &ShowCx<'_>, changes: &mut Changes) {
        let view = &s.view;
        Stack::new().id_salt(("story_editor_note", note.id)).label(note.header.clone()).fill_width().show(ui, |ui, _| {
            let stop = Stop::Note(note.id);
            let asked = cx.pending.is_some_and(|p| p.stop == stop);
            let row = HeaderRow { label: &note.header, style: "", icon: "panel-notes", indent: 0.0, expanded: true, fixed: false, overset: None };
            let header = block_header(ui, view, row, ("story_editor_note_header", note.id), asked);
            if header.focused {
                changes.focused = Some((stop, note.fallback));
                changes.arrived |= asked;
                changes.reached_stop |= asked;
            }
            if header.set == Some(false) {
                changes.note = Some(note.id);
            }
            if let Some(down) = header.cross {
                changes.cross = Some((stop, down));
            }
            let slot = FieldSlot {
                salt: ("story_editor_note_text", note.id),
                stop: Stop::Cell(CellAddr::footnote(note.id), 0),
                divider: None,
                fill: false,
                fallback: note.fallback,
            };
            show_field(ui, view, &note.field, slot, cx, changes);
        });
    }

    /// The cells from the story down to the pending focus move's stop: to its own cell, or to the cell that holds the
    /// table of its header row. Empty for a stop outside every cell.
    fn pending_path(s: &Snapshot, pending: Option<&PendingFocus>) -> Vec<CellAddr> {
        let Some(story) = s.doc.story(s.sid) else { return Vec::new() };
        let (table, cell) = match pending.map(|p| p.stop) {
            None | Some(Stop::Text(_) | Stop::Note(_)) => return Vec::new(),
            Some(Stop::Cell(addr, _)) if addr.footnote_id().is_some() => return Vec::new(),
            Some(Stop::Header(id)) => (id, None),
            Some(Stop::Cell(addr, _)) => (addr.table, Some(addr)),
        };
        let mut path = blocks::table_path(story, table).unwrap_or_default();
        path.extend(cell);
        path
    }

    /// The body of window `k`: the story's text with its columns, filling the panel, or, for a story with tables or
    /// expanded footnotes, its blocks in a scroll container; under it the counts of the story and of the
    /// selection, `selected` words and characters.
    pub(super) fn body(app: &DesignApp, k: usize, ui: &mut egui::Ui, s: &Snapshot, selected: Option<(usize, usize)>) -> Changes {
        let lang = app.ui.language.as_str();
        let tr = |text: &str| crate::i18n::tr(lang, text).to_owned();
        let window = app.story_editors.get(k);
        let pending = window.and_then(|w| w.view.focus.as_ref()).filter(|p| p.target == s.target);
        let cx = ShowCx {
            pending,
            pending_path: pending_path(s, pending),
            last: window.and_then(|w| w.view.held.as_ref()),
            typed: window.and_then(|w| w.view.typed.as_ref()),
            restarted: window.and_then(|w| w.view.restarted),
            listed: !s.is_one_text(),
            tr: &tr,
        };
        let mut changes = Changes { button_down: ui.input(|i| i.pointer.primary_down()), ..Changes::default() };
        let room = ui.available_rect_before_wrap();
        let mut body = Stack::new().id_salt("story_editor_body").fill();
        if let Some(mode) = s.view.theme.mode() {
            // A theme of the editor's own also takes the background.
            ui.painter().rect_filled(room, 0.0, s.view.tokens(ui.ctx()).panel);
            body = body.theme(ThemeScope::new().mode(mode));
        }
        body.show_at(ui, room, |ui, _| {
            if !s.is_one_text() {
                Stack::new().id_salt("story_editor_blocks").fill().scroll(Scroll::vertical()).show(ui, |ui, _| {
                    let mut divider = Some(tr("Style name column divider"));
                    let mut texts = 0usize;
                    for item in &s.items {
                        match item {
                            Item::Text(field) => {
                                let stop = Stop::Text(texts);
                                let fallback = Fallback::default();
                                // Text blocks take their salts by position, so each keeps its id while the blocks before
                                // it stay; the field's id also follows the container it is in, so adding the story's
                                // first table or deleting its last gives the text a new id.
                                if texts == 0 {
                                    let slot = FieldSlot { salt: "story_editor_text", stop, divider: divider.take(), fill: false, fallback };
                                    show_field(ui, &s.view, field, slot, &cx, &mut changes);
                                } else {
                                    let slot = FieldSlot { salt: ("story_editor_text", texts), stop, divider: divider.take(), fill: false, fallback };
                                    show_field(ui, &s.view, field, slot, &cx, &mut changes);
                                }
                                texts += 1;
                            }
                            Item::Table(table) => table_block(ui, s, table, &cx, &mut changes),
                            Item::Note(note) => note_block(ui, s, note, &cx, &mut changes),
                        }
                    }
                });
            } else if let Some(Item::Text(field)) = s.items.first() {
                // The text has a fixed id, so it keeps its focus and caret when the columns before it show or hide.
                let slot = FieldSlot {
                    salt: "story_editor_text",
                    stop: Stop::Text(0),
                    divider: Some(tr("Style name column divider")),
                    fill: true,
                    fallback: Fallback::default(),
                };
                show_field(ui, &s.view, field, slot, &cx, &mut changes);
            }
            let line = |text: &str, (words, characters): (usize, usize)| {
                tr(text).replace("{words}", &words.to_string()).replace("{characters}", &characters.to_string())
            };
            Row::new().id_salt("story_editor_counts").show(ui, |ui, _| {
                Text::new(line("{words} words, {characters} characters", s.counts)).shade(Shade::Muted).show(ui);
                if let Some(selected) = selected {
                    Text::new(line("Selection: {words} words, {characters} characters", selected)).shade(Shade::Muted).show(ui);
                }
            });
        });
        changes
    }
}

#[cfg(test)]
mod tests {
    use egui_kittest::kittest::Queryable;
    use serde_json::json;

    use crate::DesignApp;

    fn story_text(app: &DesignApp, doc: usize) -> String {
        let st = &app.session.documents()[doc];
        st.doc.stories.values().next().unwrap().text.clone()
    }

    /// A wrapped paragraph takes several rows; the next paragraph's label goes to the row after them.
    #[test]
    fn labels_follow_wrapped_rows() {
        let rows = [(0.0, false), (20.0, false), (40.0, true), (60.0, true), (80.0, false)];
        assert_eq!(super::paragraph_start_offsets(rows.into_iter()), vec![0.0, 60.0, 80.0]);
    }

    /// The depth runs on through the columns: it never goes back, and the first line of the second
    /// column is deeper than the last line of the first.
    #[test]
    fn depths_run_through_columns() {
        let mut app = DesignApp::new(designcraft_engine::Session::new(), Default::default());
        app.run("file.new", json!({})).unwrap();
        let text = "Depth ruler line of words. ".repeat(80);
        let r = app.run("frame.create", json!({"rect": [72, 72, 372, 272], "content": "text", "text": text, "caret": false})).unwrap();
        let (id, sid) = (r["id"].as_u64().unwrap(), designcraft_doc::StoryId(r["story"].as_u64().unwrap()));
        app.run("object.textFrameOptions", json!({"ids": [id], "columns": 2, "gutter": 12})).unwrap();
        let st = app.session.active().unwrap();
        let cs = app.session.cache.get(&st.doc, sid, None);
        assert!(cs.overset_at.is_some(), "the fixture overflows its frame");
        let depths = super::line_depths(&cs);
        let lines: Vec<_> = cs.frames[0].lines.iter().collect();
        let second = lines.iter().position(|l| l.column == 1).expect("text reaches the second column");
        assert!(second > 0 && depths.len() == lines.len(), "{} lines, {} depths", lines.len(), depths.len());
        assert!(depths.windows(2).all(|w| w[1].1 >= w[0].1), "depth never goes back: {depths:?}");
        assert!(depths[second].1 > depths[second - 1].1, "the second column adds to the first: {depths:?}");
    }

    /// A split paragraph's sub-columns sit side by side: a line beside one already counted adds
    /// nothing, whether the sub-columns hold several lines or one each, and the text after the
    /// split paragraphs goes on from the deeper sub-column.
    #[test]
    fn split_paragraph_sub_columns_count_once() {
        let mut app = DesignApp::new(designcraft_engine::Session::new(), Default::default());
        app.run("file.new", json!({})).unwrap();
        let text =
            format!("Opening line.\n{}\nMiddle line.\nTwo short lines set side by side.\nClosing line.", "Split column words go here. ".repeat(12));
        let r = app.run("frame.create", json!({"rect": [72, 72, 372, 672], "content": "text", "text": text, "caret": false})).unwrap();
        let sid = designcraft_doc::StoryId(r["story"].as_u64().unwrap());
        let mut doc = (*app.session.active().unwrap().doc).clone();
        for i in [1, 3] {
            doc.story_mut(sid).unwrap().paras[i].para.span_columns = Some(designcraft_doc::SpanColumns::Split(2));
        }
        let cs = designcraft_compose::compose_story(&doc, sid, &designcraft_compose::ComposeOptions::default());
        let lines = &cs.frames[0].lines;
        let depths = super::line_depths(&cs);
        assert!(lines.windows(2).any(|w| w[0].para == 1 && w[1].para == 1 && w[1].baseline < w[0].baseline), "para 1 restarts higher");
        let side =
            (1..lines.len()).find(|&i| lines[i].para == 3 && lines[i - 1].para == 3 && (lines[i].baseline - lines[i - 1].baseline).abs() < 1e-6);
        let para3: Vec<_> = lines.iter().filter(|l| l.para == 3).map(|l| (l.baseline, l.x0)).collect();
        let side = side.unwrap_or_else(|| panic!("para 3 sets one line in each sub-column: {para3:?}"));
        assert_eq!(depths[side].1, depths[side - 1].1, "the second sub-column's line adds nothing: {depths:?}");
        for (i, l) in lines.iter().enumerate().filter(|(_, l)| l.para == 1).skip(1) {
            let beside = lines[..i].iter().any(|o| o.para == 1 && o.baseline >= l.baseline - 1e-6);
            if beside {
                assert_eq!(depths[i].1, depths[i - 1].1, "line {i} sits beside one counted: {depths:?}");
            }
        }
        let last = lines.len() - 1;
        let col_top = cs.frames[0].columns[0].y0;
        let closing = lines[last].baseline + lines[last].descent - col_top;
        assert!(depths[last].1 <= closing + 1e-6, "no deeper than the frame holds it: {} > {closing}", depths[last].1);
        assert!(depths.windows(2).all(|w| w[1].1 >= w[0].1), "{depths:?}");
    }

    /// Text wrapping on both sides of an object sets one line as two segments on one baseline: the
    /// second segment adds nothing to the depth.
    #[test]
    fn segments_beside_a_wrap_object_share_their_line_depth() {
        let mut app = DesignApp::new(designcraft_engine::Session::new(), Default::default());
        app.run("file.new", json!({})).unwrap();
        let text = "Words that wrap on both sides of the box in the middle. ".repeat(20);
        let r = app.run("frame.create", json!({"rect": [72, 72, 432, 472], "content": "text", "text": text, "caret": false})).unwrap();
        let sid = designcraft_doc::StoryId(r["story"].as_u64().unwrap());
        let b = app.run("frame.create", json!({"rect": [232, 150, 272, 300], "content": "graphic"})).unwrap();
        app.run("object.textWrap", json!({"ids": [b["id"].as_u64().unwrap()], "mode": "boundingBox", "side": "bothSides"})).unwrap();
        let st = app.session.active().unwrap();
        let cs = app.session.cache.get(&st.doc, sid, None);
        let lines = &cs.frames[0].lines;
        let depths = super::line_depths(&cs);
        let pairs: Vec<usize> = (1..lines.len()).filter(|&i| (lines[i].baseline - lines[i - 1].baseline).abs() < 1e-6).collect();
        assert!(!pairs.is_empty(), "the fixture sets lines in two segments");
        for i in pairs {
            assert_eq!(depths[i].1, depths[i - 1].1, "segment {i} adds no depth: {depths:?}");
        }
        assert!(depths.windows(2).all(|w| w[1].1 >= w[0].1), "{depths:?}");
    }

    /// Space after a paragraph moves the next one down the frame, and the depth goes down with it.
    #[test]
    fn paragraph_spacing_adds_to_the_depth() {
        let mut app = DesignApp::new(designcraft_engine::Session::new(), Default::default());
        app.run("file.new", json!({})).unwrap();
        let r = app.run("frame.create", json!({"rect": [72, 72, 372, 672], "content": "text", "text": "First.\nSecond.", "caret": false})).unwrap();
        let sid = designcraft_doc::StoryId(r["story"].as_u64().unwrap());
        let mut doc = (*app.session.active().unwrap().doc).clone();
        doc.story_mut(sid).unwrap().paras[0].para.space_after = Some(72.0);
        let cs = designcraft_compose::compose_story(&doc, sid, &designcraft_compose::ComposeOptions::default());
        let lines = &cs.frames[0].lines;
        let depths = super::line_depths(&cs);
        assert_eq!(lines.len(), 2);
        let moved = (lines[1].baseline + lines[1].descent) - (lines[0].baseline + lines[0].descent);
        assert!(moved > 72.0, "the space after moves the second paragraph down: {moved}");
        assert!((depths[1].1 - depths[0].1 - moved).abs() < 1e-6, "the depth goes down as far: {depths:?}, {moved}");
    }

    /// A mark goes at the first line that reaches a multiple; a line that passes several takes only
    /// the deepest.
    #[test]
    fn ticks_go_at_the_first_line_that_reaches_a_multiple() {
        let depths = [(0, 10.0), (5, 30.0), (9, 70.0), (12, 100.0), (20, 200.0), (25, f64::NAN)];
        assert_eq!(super::depth_ticks(&depths, 60.0), vec![(9, 60.0), (20, 180.0)]);
        assert!(super::depth_ticks(&depths, 0.0).is_empty());
        assert_eq!(super::char_offsets("aé b", [0, 1, 3, 5].into_iter()), vec![0, 1, 2, 4]);
    }

    /// Several lines can start on one editor row (narrow columns, large text): only the deepest of
    /// their marks is drawn there, and marks on rows closer than a label skip, so labels never
    /// overlap and the ones kept stay spread down the ruler.
    #[test]
    fn marks_on_one_row_show_only_the_deepest_and_keep_their_spacing() {
        let marks = [(20.0, 60.0), (20.0, 120.0), (25.0, 180.0), (40.0, 240.0), (60.0, 300.0)];
        assert_eq!(super::spaced_marks(marks.into_iter(), 10.0), vec![(20.0, 120.0), (40.0, 240.0), (60.0, 300.0)]);
        let close = [(0.0, 60.0), (8.0, 120.0), (16.0, 180.0), (24.0, 240.0)];
        assert_eq!(super::spaced_marks(close.into_iter(), 10.0), vec![(0.0, 60.0), (16.0, 180.0)]);
    }

    /// A line that starts at a soft wrap in the editor is on the wrapped row, not at the end of the
    /// row before it, so the overset line and the marks sit beside the text they belong to.
    #[test]
    fn a_line_starting_at_a_soft_wrap_is_on_the_wrapped_row() {
        let ctx = egui::Context::default();
        let mut galley = None;
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            galley = Some(ui.fonts_mut(|f| f.layout("aaaa bbbb".into(), egui::FontId::proportional(14.0), egui::Color32::WHITE, 40.0)));
        });
        output.textures_delta.clear();
        let galley = galley.expect("laid out");
        assert!(galley.rows.len() >= 2, "the fixture wraps: {} rows", galley.rows.len());
        let rows = super::start_rows(&galley, &[0, 4, 5, 9, 50]);
        let (first, second) = ((galley.rows[0].min_y(), galley.rows[0].max_y()), (galley.rows[1].min_y(), galley.rows[1].max_y()));
        assert_eq!(rows, vec![first, first, second, second, (galley.rows.last().unwrap().min_y(), galley.rows.last().unwrap().max_y())]);
    }

    /// Text that stops fitting inside an editor row stops at that character; at a row's start there is no step.
    #[test]
    fn a_character_inside_a_row_has_a_place_across_it() {
        let ctx = egui::Context::default();
        let mut galley = None;
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            galley = Some(ui.fonts_mut(|f| f.layout("aaaa bbbb".into(), egui::FontId::proportional(14.0), egui::Color32::WHITE, 40.0)));
        });
        output.textures_delta.clear();
        let galley = galley.expect("laid out");
        assert_eq!(galley.rows.len(), 2, "the fixture wraps once");
        assert_eq!((super::char_place(&galley, 0), super::char_place(&galley, 5)), ((0, None), (1, None)));
        let (row, x) = super::char_place(&galley, 7);
        let (start, end) = (galley.rows[1].rect().min.x, galley.rows[1].rect().max.x);
        assert!(row == 1 && x.is_some_and(|x| x > start && x < end), "{x:?} in {start}..{end}");
        assert_eq!(super::char_place(&galley, 50), (1, Some(end)), "past the end is the end");
    }

    /// View › Story Editor › Show/Hide Depth Ruler: the ruler sits between the style column and the
    /// text, which moves right by the ruler's width; the setting is remembered.
    #[test]
    fn depth_ruler_shows_and_hides_from_the_view_menu() {
        let mut app = DesignApp::new(designcraft_engine::Session::new(), Default::default());
        app.run("file.new", json!({})).unwrap();
        let r = app.run("frame.create", json!({"rect": [72, 72, 300, 200], "content": "text", "text": "Ruler story", "caret": false})).unwrap();
        app.run("app.storyEditor", json!({"story": r["story"].as_u64().unwrap()})).unwrap();
        assert!(app.ui.story_editor_depth_ruler, "shown by default");
        let mut h = crate::test_window::open(app, egui::vec2(1440.0, 900.0));
        h.run_steps(2);
        let text_x = |h: &egui_kittest::Harness<'_, crate::test_window::Window>| {
            h.get_by(|n| n.role() == egui::accesskit::Role::TextRun && !n.is_hidden() && n.value().as_deref() == Some("Ruler story")).rect().min.x
        };
        let with = text_x(&h);
        h.state_mut().app.run("view.storyEditorDepthRuler", json!({})).unwrap();
        h.run_steps(2);
        let without = text_x(&h);
        assert!((with - without - super::RULER_WIDTH).abs() < 10.0, "the text moves by the ruler: {with} vs {without}");
        let app = &h.state().app;
        assert_eq!(crate::menus::checked(app, "view.storyEditorDepthRuler", &json!({})), Some(false));
        let saved = serde_json::to_vec(&app.ui).unwrap();
        assert!(!crate::UiState::from_preferences_json(&saved).unwrap().story_editor_depth_ruler);
    }

    fn story_editor_harness(text: &str) -> egui_kittest::Harness<'static, crate::test_window::Window> {
        let mut app = DesignApp::new(designcraft_engine::Session::new(), Default::default());
        app.run("file.new", json!({})).unwrap();
        let r = app.run("frame.create", json!({"rect": [72, 72, 300, 200], "content": "text", "text": text, "caret": false})).unwrap();
        app.run("app.storyEditor", json!({"story": r["story"].as_u64().unwrap()})).unwrap();
        let mut h = crate::test_window::open(app, egui::vec2(1440.0, 900.0));
        h.run_steps(2);
        h
    }

    /// Where the story's text starts: its text run, which sits after the style column and the ruler. (The editor's own node
    /// spans the columns and the text, so its edge does not move with them.)
    fn text_left(h: &egui_kittest::Harness<'_, crate::test_window::Window>, text: &str) -> f32 {
        h.get_by(|n| n.role() == egui::accesskit::Role::TextRun && !n.is_hidden() && n.value().as_deref() == Some(text)).rect().min.x
    }

    /// View › Story Editor › Show/Hide Style Name Column: hiding the column takes away the style
    /// names and the bar beside them, and the text moves left by their width; the setting is
    /// remembered.
    #[test]
    fn style_name_column_shows_and_hides_from_the_view_menu() {
        let mut h = story_editor_harness("Column story");
        assert!(h.state().app.ui.story_editor_style_column, "shown by default");
        let app = &h.state().app;
        let para_style = &app.session.active().unwrap().doc.stories.values().next().unwrap().paras[0].style;
        let style = crate::i18n::style_name(&app.ui.language, para_style).to_string();
        assert!(h.query_by_label(&style).is_some(), "the column names the paragraph's style {style:?}");
        assert!(h.query_by_label("Style name column divider").is_some());
        let with = text_left(&h, "Column story");
        h.state_mut().app.run("view.storyEditorStyleColumn", json!({})).unwrap();
        h.run_steps(2);
        let without = text_left(&h, "Column story");
        assert!(h.query_by_label(&style).is_none(), "no style names while the column is hidden");
        assert!(h.query_by_label("Style name column divider").is_none());
        assert!(
            (with - without - super::STYLE_COLUMN_WIDTH - super::STYLE_BAR_WIDTH).abs() < 20.0,
            "the text moves by the column: {with} vs {without}"
        );
        let app = &h.state().app;
        assert_eq!(crate::menus::checked(app, "view.storyEditorStyleColumn", &json!({})), Some(false));
        let saved = serde_json::to_vec(&app.ui).unwrap();
        assert!(!crate::UiState::from_preferences_json(&saved).unwrap().story_editor_style_column);
    }

    /// A style name wider than the column is cut short at the column's edge, so it does not run
    /// into the story text.
    #[test]
    fn a_long_style_name_stays_in_the_column() {
        let mut h = story_editor_harness("Narrow story");
        h.state_mut().app.run("view.storyEditorStyleColumn", json!({"width": 40})).unwrap();
        h.run_steps(2);
        let app = &h.state().app;
        let para_style = &app.session.active().unwrap().doc.stories.values().next().unwrap().paras[0].style;
        let style = crate::i18n::style_name(&app.ui.language, para_style).to_string();
        let name = h.get_by_label(&style).rect();
        let text = text_left(&h, "Narrow story");
        assert!(name.width() <= 40.5, "the name {style:?} is cut to the column: {name:?}");
        assert!(name.max.x <= text, "the name ends before the text: {name:?}, text at {text}");
    }

    /// Dragging the bar between the style names and the text resizes the column; the text moves
    /// with the bar, and the width is remembered for the next time the editor opens.
    #[test]
    fn dragging_the_style_column_bar_resizes_the_column() {
        use egui::{Event, Modifiers, PointerButton};
        let mut h = story_editor_harness("Resize story");
        let before = text_left(&h, "Resize story");
        let a = h.get_by_label("Style name column divider").rect().center();
        let b = a + egui::vec2(60.0, 0.0);
        h.input_mut().events.push(Event::PointerMoved(a));
        h.input_mut().events.push(Event::PointerButton { pos: a, button: PointerButton::Primary, pressed: true, modifiers: Modifiers::NONE });
        h.step();
        for k in 1..=4 {
            h.input_mut().events.push(Event::PointerMoved(a + (b - a) * (k as f32 / 4.0)));
            h.step();
        }
        h.input_mut().events.push(Event::PointerButton { pos: b, button: PointerButton::Primary, pressed: false, modifiers: Modifiers::NONE });
        h.run_steps(3);
        let width = h.state().app.ui.story_editor_style_width;
        assert!((width - super::STYLE_COLUMN_WIDTH - 60.0).abs() < 1.0, "the column is 60 points wider: {width}");
        let after = text_left(&h, "Resize story");
        assert!((after - before - 60.0).abs() < 1.0, "the text moves with the bar: {before} → {after}");
        let saved = serde_json::to_vec(&h.state().app.ui).unwrap();
        assert_eq!(crate::UiState::from_preferences_json(&saved).unwrap().story_editor_style_width, width);
    }

    /// After a drag passes the widest width, moving the pointer back brings the bar back with it:
    /// the width is the starting width plus how far the pointer moved, kept in range.
    #[test]
    fn the_style_column_bar_follows_the_pointer_back_from_a_limit() {
        use egui::{Event, Modifiers, PointerButton};
        let mut h = story_editor_harness("Limit story");
        let a = h.get_by_label("Style name column divider").rect().center();
        h.input_mut().events.push(Event::PointerMoved(a));
        h.input_mut().events.push(Event::PointerButton { pos: a, button: PointerButton::Primary, pressed: true, modifiers: Modifiers::NONE });
        h.step();
        for dx in [100.0, 200.0, 300.0, 400.0, 300.0, 200.0] {
            h.input_mut().events.push(Event::PointerMoved(a + egui::vec2(dx, 0.0)));
            h.step();
        }
        let b = a + egui::vec2(200.0, 0.0);
        h.input_mut().events.push(Event::PointerButton { pos: b, button: PointerButton::Primary, pressed: false, modifiers: Modifiers::NONE });
        h.run_steps(3);
        let width = h.state().app.ui.story_editor_style_width;
        assert!((width - super::STYLE_COLUMN_WIDTH - 200.0).abs() < 1.0, "the column is 200 points wider: {width}");
    }

    /// A saved width out of range, or not a number, gives a column the bar can still be dragged in.
    #[test]
    fn style_column_width_stays_in_range() {
        assert_eq!(super::style_column_width(200.0), 200.0);
        assert_eq!(super::style_column_width(-50.0), super::STYLE_COLUMN_RANGE.0);
        assert_eq!(super::style_column_width(1e9), super::STYLE_COLUMN_RANGE.1);
        assert_eq!(super::style_column_width(f32::NAN), super::STYLE_COLUMN_WIDTH);
        assert_eq!(super::style_column_width(f32::INFINITY), super::STYLE_COLUMN_WIDTH);
    }

    /// Showing or hiding the style name column or the depth ruler keeps the text's focus and caret:
    /// typing goes on into the story.
    #[test]
    fn typing_goes_on_after_the_columns_show_or_hide() {
        let mut h = story_editor_harness("Focus story");
        h.get_by(|n| n.role() == egui::accesskit::Role::MultilineTextInput && !n.is_hidden() && n.value().as_deref() == Some("Focus story")).focus();
        h.run_steps(2);
        h.event(egui::Event::Text("1".into()));
        h.run_steps(2);
        for (i, id) in ["view.storyEditorStyleColumn", "view.storyEditorDepthRuler", "view.storyEditorStyleColumn"].into_iter().enumerate() {
            h.state_mut().app.run(id, json!({})).unwrap();
            h.run_steps(2);
            h.event(egui::Event::Text((i + 2).to_string()));
            h.run_steps(2);
        }
        let text = story_text(&h.state().app, 0);
        assert!(text.contains("1234"), "every key reaches the story at the caret: {text:?}");
    }

    /// `view.storyEditorStyleColumn` sets the column's width and whether it shows, as the bar and
    /// the menu item do, and toggles it without either.
    #[test]
    fn the_style_column_command_takes_a_width() {
        let mut app = DesignApp::new(designcraft_engine::Session::new(), Default::default());
        assert_eq!(app.run("view.storyEditorStyleColumn", json!({"width": 250})).unwrap(), json!({"on": true, "width": 250.0}));
        assert_eq!(app.run("view.storyEditorStyleColumn", json!({"width": 1000})).unwrap()["width"], json!(400.0));
        assert_eq!(app.run("view.storyEditorStyleColumn", json!({"width": -1e40})).unwrap()["width"], json!(40.0));
        assert_eq!(app.run("view.storyEditorStyleColumn", json!({"width": 1e40})).unwrap()["width"], json!(400.0));
        assert_eq!(app.run("view.storyEditorStyleColumn", json!({"on": false})).unwrap(), json!({"on": false, "width": 400.0}));
        assert_eq!(app.run("view.storyEditorStyleColumn", json!({})).unwrap()["on"], json!(true));
        assert!(app.run("view.storyEditorStyleColumn", json!({"width": "wide"})).is_err());
        assert!(app.run("view.storyEditorStyleColumn", json!({"on": 1})).is_err());
        assert_eq!((app.ui.story_editor_style_column, app.ui.story_editor_style_width), (true, 400.0));
    }

    /// The Show/Hide Depth Ruler menu label is translated in every interface language.
    #[test]
    fn depth_ruler_menu_label_is_translated_in_every_language() {
        for (lang, _) in crate::i18n::LANGUAGES.iter().filter(|(code, _)| !code.is_empty()) {
            assert_ne!(crate::i18n::tr(lang, "Show/Hide Depth Ruler"), "Show/Hide Depth Ruler", "{lang}");
        }
    }

    /// The Show/Hide Style Name Column menu label is translated in every interface language.
    #[test]
    fn style_name_column_menu_label_is_translated_in_every_language() {
        for (lang, _) in crate::i18n::LANGUAGES.iter().filter(|(code, _)| !code.is_empty()) {
            assert_ne!(crate::i18n::tr(lang, "Show/Hide Style Name Column"), "Show/Hide Style Name Column", "{lang}");
        }
    }

    /// Showing or hiding the depth ruler keeps the text's focus and caret: typing after the toggle
    /// still reaches the story.
    #[test]
    fn depth_ruler_toggle_keeps_the_text_focused() {
        let mut app = DesignApp::new(designcraft_engine::Session::new(), Default::default());
        app.run("file.new", json!({})).unwrap();
        let r = app.run("frame.create", json!({"rect": [72, 72, 300, 200], "content": "text", "text": "Ruler story", "caret": false})).unwrap();
        // The window opens at the document's caret.
        app.run("text.select", json!({"story": r["story"], "anchor": 11, "focus": 11})).unwrap();
        app.run("app.storyEditor", json!({"story": r["story"].as_u64().unwrap()})).unwrap();
        let mut h = crate::test_window::open(app, egui::vec2(1440.0, 900.0));
        h.get_by(|n| n.role() == egui::accesskit::Role::MultilineTextInput && !n.is_hidden() && n.value().as_deref() == Some("Ruler story")).focus();
        h.run_steps(2);
        for (toggle, typed) in [("!", "Ruler story!"), ("?", "Ruler story!?")] {
            h.state_mut().app.run("view.storyEditorDepthRuler", json!({})).unwrap();
            h.run_steps(2);
            h.event(egui::Event::Text(toggle.into()));
            h.run_steps(2);
            assert_eq!(story_text(&h.state().app, 0), typed);
        }
    }

    /// Story ids are counted per document: typing in the editor after switching documents edited
    /// the other document's story with the same id.
    #[test]
    fn editor_stays_with_its_document() {
        let mut app = DesignApp::new(designcraft_engine::Session::new(), Default::default());
        let mut stories = Vec::new();
        for text in ["Alpha story", "Bravo story"] {
            app.run("file.new", json!({})).unwrap();
            let r = app.run("frame.create", json!({"rect": [72, 72, 300, 200], "content": "text", "text": text, "caret": false})).unwrap();
            stories.push(r["story"].as_u64().unwrap());
        }
        assert_eq!(stories[0], stories[1], "the fixture needs the same story id in both documents");
        app.run("file.activate", json!({"index": 0})).unwrap();
        app.run("app.storyEditor", json!({"story": stories[0]})).unwrap();
        let mut h = crate::test_window::open(app, egui::vec2(1440.0, 900.0));
        h.get_by(|n| n.role() == egui::accesskit::Role::MultilineTextInput && !n.is_hidden() && n.value().as_deref() == Some("Alpha story")).focus();
        h.run_steps(2);
        h.event(egui::Event::Text("!".into()));
        h.run_steps(2);
        let a = story_text(&h.state().app, 0);
        assert!(a.contains('!'), "typing reaches the open story: {a:?}");

        h.state_mut().app.run("file.activate", json!({"index": 1})).unwrap();
        h.run_steps(2);
        h.event(egui::Event::Text("?".into()));
        h.run_steps(2);
        assert_eq!(story_text(&h.state().app, 1), "Bravo story");
        assert_eq!(story_text(&h.state().app, 0), a);
        assert!(!h.state().app.story_editors.is_empty(), "the editor waits for its document");

        h.state_mut().app.run("file.close", json!({"index": 0})).unwrap();
        h.run_steps(2);
        assert!(h.state().app.story_editors.is_empty());
    }

    /// The editor's panel follows its document: it closes while another document is active and opens again with it;
    /// closing the panel's window closes the editor.
    #[test]
    fn the_editor_panel_follows_its_document_and_its_window() {
        let mut app = DesignApp::new(designcraft_engine::Session::new(), Default::default());
        let mut stories = Vec::new();
        for text in ["Alpha story", "Bravo story"] {
            app.run("file.new", json!({})).unwrap();
            let r = app.run("frame.create", json!({"rect": [72, 72, 300, 200], "content": "text", "text": text, "caret": false})).unwrap();
            stories.push(r["story"].as_u64().unwrap());
        }
        app.run("file.activate", json!({"index": 0})).unwrap();
        app.run("app.storyEditor", json!({"story": stories[0]})).unwrap();
        let mut h = crate::test_window::open(app, egui::vec2(1440.0, 900.0));
        let open = |h: &egui_kittest::Harness<'_, crate::test_window::Window>| {
            crate::panel_docking::floating_panels(&h.state().app).iter().any(|p| p == super::PANEL)
        };
        assert!(open(&h), "the editor opens as a floating panel");
        h.state_mut().app.run("file.activate", json!({"index": 1})).unwrap();
        h.run_steps(2);
        assert!(!open(&h), "the panel closes while another document is active");
        assert!(!h.state().app.story_editors.is_empty(), "the editor waits for its document");
        h.state_mut().app.run("file.activate", json!({"index": 0})).unwrap();
        h.run_steps(2);
        assert!(open(&h), "the panel opens again with its document");
        h.state_mut().app.run("window.panel.close", json!({"panel": super::PANEL})).unwrap();
        h.run_steps(2);
        assert!(h.state().app.story_editors.is_empty(), "closing the panel's window closes the editor");
    }

    /// Cmd+Y with the caret in a table cell opens the editor's window with that cell's field focused and the caret where
    /// it was.
    #[test]
    fn cmd_y_with_the_caret_in_a_cell_focuses_its_field() {
        use egui::accesskit::Role;
        let mut app = DesignApp::new(designcraft_engine::Session::new(), Default::default());
        app.ui.language = "en".to_owned();
        app.run("file.new", json!({})).unwrap();
        let r = app.run("frame.create", json!({"rect": [72, 72, 372, 672], "content": "text", "text": "Before\nAfter", "caret": false})).unwrap();
        let sid = r["story"].as_u64().unwrap();
        app.run("text.select", json!({"story": sid, "anchor": 7, "focus": 7})).unwrap();
        let table = app.run("table.insert", json!({"rows": 2, "cols": 2})).unwrap()["table"].as_u64().unwrap();
        app.run("story.replaceRange", json!({"story": sid, "cell": {"table": table, "row": 1, "col": 1}, "start": 0, "text": "5"})).unwrap();
        let mut h = crate::test_window::open(app, egui::vec2(1440.0, 900.0));
        let cell = designcraft_doc::CellAddr { table, row: 1, col: 1 };
        let caret = designcraft_doc::TextSel { cell: Some(cell), ..designcraft_doc::TextSel::caret(designcraft_doc::StoryId(sid), 1) };
        h.state_mut().app.session.doc_mut().unwrap().selection = designcraft_doc::Selection { text: Some(caret), ..Default::default() };
        h.run_steps(2);
        h.event(egui::Event::Key { key: egui::Key::Y, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::COMMAND });
        h.event(egui::Event::Key { key: egui::Key::Y, physical_key: None, pressed: false, repeat: false, modifiers: egui::Modifiers::COMMAND });
        h.run_steps(6);
        assert!(!h.state().app.story_editors.is_empty(), "Cmd+Y opens the editor");
        let field = h.get_by(|n| n.role() == Role::MultilineTextInput && n.label().is_some_and(|label| label.starts_with("Row 2, Column 2")));
        assert!(field.is_focused(), "the cell's field takes the focus");
        h.event(egui::Event::Text("Z".into()));
        h.run_steps(2);
        let text = h.state().app.session.active().unwrap().doc.text_story(designcraft_doc::StoryId(sid), Some(cell)).unwrap().text.clone();
        assert_eq!(text, "5Z", "the letter goes where the caret was");
    }
}

/// The editor's body on the framework, alone on a context with the framework's runtime, driven by real pointer and
/// key events.
#[cfg(not(target_arch = "wasm32"))]
#[cfg(test)]
mod framework_tests {
    use egui::{Event, Key, Modifiers, PointerButton, vec2};
    use egui_kittest::Harness;
    use egui_kittest::kittest::Queryable;
    use serde_json::{Value, json};

    use crate::DesignApp;

    type Window = Harness<'static, DesignApp>;

    /// The editor open on a story of `text` set in a frame at `frame`, its body alone in a panel of `size`.
    fn open(text: &str, frame: [f64; 4], size: egui::Vec2) -> Window {
        let mut app = DesignApp::new_for_panel_tests(designcraft_engine::Session::new(), crate::Services::default());
        app.ui.language = "en".to_owned();
        app.run("file.new", json!({})).unwrap();
        let r = app.run("frame.create", json!({"rect": frame, "content": "text", "text": text, "caret": false})).unwrap();
        app.run("app.storyEditor", json!({"story": r["story"].as_u64().unwrap()})).unwrap();
        harness(app, size)
    }

    /// The editor open on the story `Before`, a 2×2 table, `After`, and the table's id.
    fn open_with_table() -> (Window, u64) {
        let mut app = DesignApp::new_for_panel_tests(designcraft_engine::Session::new(), crate::Services::default());
        app.ui.language = "en".to_owned();
        app.run("file.new", json!({})).unwrap();
        let r = app.run("frame.create", json!({"rect": [72, 72, 372, 672], "content": "text", "text": "Before\nAfter", "caret": false})).unwrap();
        let sid = r["story"].as_u64().unwrap();
        app.run("text.select", json!({"story": sid, "anchor": 7, "focus": 7})).unwrap();
        let table = app.run("table.insert", json!({"rows": 2, "cols": 2})).unwrap()["table"].as_u64().unwrap();
        app.run("app.storyEditor", json!({"story": sid})).unwrap();
        (harness(app, vec2(560.0, 520.0)), table)
    }

    /// `app`'s editor body alone in a panel of `size`.
    fn harness(mut app: DesignApp, size: egui::Vec2) -> Window {
        let ctx = egui::Context::default();
        app.install_framework(&ctx);
        let mut ready = false;
        let mut h = Harness::builder().with_context(ctx).with_size(size).with_step_dt(0.05).build_ui_state(
            move |ui, app: &mut DesignApp| {
                if !ready {
                    crate::theme::install_fonts(ui.ctx(), &app.ui.language);
                    crate::theme::apply(ui.ctx(), &crate::theme::default_tokens());
                    ready = true;
                    return;
                }
                super::body(app, ui, super::PANEL);
            },
            app,
        );
        h.input_mut().max_texture_side = Some(8192);
        steps(&mut h, 4);
        h
    }

    fn steps(h: &mut Window, count: usize) {
        for _ in 0..count {
            let mut raw = std::mem::take(h.input_mut());
            let ctx = h.ctx.clone();
            h.state_mut().raw_input_hook(&ctx, &mut raw);
            *h.input_mut() = raw;
            h.step();
        }
    }

    fn event(h: &mut Window, event: Event) {
        h.input_mut().events.push(event);
        steps(h, 1);
    }

    fn key(h: &mut Window, key: Key) {
        event(h, Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE });
        event(h, Event::Key { key, physical_key: None, pressed: false, repeat: false, modifiers: Modifiers::NONE });
    }

    /// Presses at `from`, moves to `to` in steps and releases there.
    fn drag(h: &mut Window, from: egui::Pos2, to: egui::Pos2) {
        event(h, Event::PointerMoved(from));
        event(h, Event::PointerButton { pos: from, button: PointerButton::Primary, pressed: true, modifiers: Modifiers::NONE });
        for k in 1..=6 {
            event(h, Event::PointerMoved(from.lerp(to, k as f32 / 6.0)));
        }
        event(h, Event::PointerButton { pos: to, button: PointerButton::Primary, pressed: false, modifiers: Modifiers::NONE });
        steps(h, 3);
    }

    fn story_text(h: &Window) -> String {
        h.state().session.active().unwrap().doc.stories.values().next().unwrap().text.clone()
    }

    /// The paragraph style name the column shows for the story's first paragraph.
    fn style_name(h: &Window) -> String {
        let app = h.state();
        let style = &app.session.active().unwrap().doc.stories.values().next().unwrap().paras[0].style;
        crate::i18n::style_name(&app.ui.language, style).to_owned()
    }

    /// The parameters of every `story.replaceRange` the session ran.
    fn replacements(h: &Window) -> Vec<Value> {
        h.state().session.journal.iter().filter(|(id, _)| id == "story.replaceRange").map(|(_, params)| params.clone()).collect()
    }

    /// The bars beside overset rows painted this frame.
    fn overset_bars(h: &Window) -> Vec<egui::Rect> {
        fn bars(shape: &egui::epaint::Shape, out: &mut Vec<egui::Rect>) {
            match shape {
                egui::epaint::Shape::Vec(shapes) => shapes.iter().for_each(|s| bars(s, out)),
                egui::epaint::Shape::PaintChunk(chunk) => chunk.iter().for_each(|s| bars(&s.shape, out)),
                egui::epaint::Shape::Rect(rect) if rect.fill == super::OVERSET_RED => out.push(rect.rect),
                _ => {}
            }
        }
        let mut out = Vec::new();
        h.output().shapes.iter().for_each(|clipped| bars(&clipped.shape, &mut out));
        out
    }

    /// Where each text painted this frame that reads exactly `text` is.
    fn painted(h: &Window, text: &str) -> Vec<egui::Rect> {
        fn found(shape: &egui::epaint::Shape, text: &str, out: &mut Vec<egui::Rect>) {
            match shape {
                egui::epaint::Shape::Vec(shapes) => shapes.iter().for_each(|s| found(s, text, out)),
                egui::epaint::Shape::PaintChunk(chunk) => chunk.iter().for_each(|s| found(&s.shape, text, out)),
                egui::epaint::Shape::Text(t) if t.galley.text() == text => out.push(t.visual_bounding_rect()),
                _ => {}
            }
        }
        let mut out = Vec::new();
        h.output().shapes.iter().for_each(|clipped| found(&clipped.shape, text, &mut out));
        out
    }

    /// A key typed in the text reaches the story as one range replacement of what changed: an insert at the caret,
    /// the rest of the story kept.
    #[test]
    fn typing_applies_one_minimal_range_replacement() {
        let mut h = open("Typed story", [72.0, 72.0, 300.0, 200.0], vec2(560.0, 420.0));
        // The window opens with the focus in the text, its caret at the start.
        key(&mut h, Key::End);
        steps(&mut h, 2);
        let before = replacements(&h);
        event(&mut h, Event::Text("!".into()));
        steps(&mut h, 3);
        assert_eq!(story_text(&h), "Typed story!");
        let after = replacements(&h);
        assert_eq!(after.len(), before.len() + 1, "one key, one replacement: {after:?}");
        let last = after.last().unwrap();
        assert_eq!((&last["start"], &last["end"], &last["text"]), (&json!(11), &json!(11), &json!("!")), "only the insert: {last}");
    }

    /// Each style name sits at the row its paragraph starts on: a paragraph that wraps over several rows puts the next
    /// paragraph's name that many rows further down, while a one-row paragraph puts it one row down.
    #[test]
    fn style_names_sit_at_the_rows_their_paragraphs_start_on() {
        let long = "Words that wrap over several rows of the editor. ".repeat(8);
        let mut h = open(&format!("First\n{long}\nThird"), [72.0, 72.0, 372.0, 672.0], vec2(560.0, 600.0));
        steps(&mut h, 2);
        let style = style_name(&h);
        let mut tops: Vec<f32> = h.query_all_by_label(&style).map(|node| node.rect().min.y).collect();
        tops.sort_by(f32::total_cmp);
        assert_eq!(tops.len(), 3, "a name for each paragraph: {tops:?}");
        let (one_row, wrapped) = (tops[1] - tops[0], tops[2] - tops[1]);
        assert!(one_row > 0.0, "the second paragraph starts below the first: {tops:?}");
        assert!(wrapped > 2.0 * one_row, "the wrapped paragraph's rows come before the third name: {tops:?}");
    }

    /// Dragging the bar between the style names and the text runs the column width command with the width the
    /// pointer moved it to, and the names take the wider column.
    #[test]
    fn dragging_the_bar_resizes_the_style_column() {
        let mut h = open("Resize story", [72.0, 72.0, 300.0, 200.0], vec2(560.0, 420.0));
        let style = style_name(&h);
        let name_before = h.get_by_label(&style).rect();
        let a = h.get_by_label("Style name column divider").rect().center();
        drag(&mut h, a, a + vec2(60.0, 0.0));
        let width = h.state().ui.story_editor_style_width;
        assert!((width - super::STYLE_COLUMN_WIDTH - 60.0).abs() < 1.0, "the column is 60 points wider: {width}");
        let name_after = h.get_by_label(&style).rect();
        assert!(name_after.width() > name_before.width() + 50.0, "the name's column widened: {name_before:?} → {name_after:?}");
        let bar = h.get_by_label("Style name column divider").rect().center();
        assert!((bar.x - a.x - 60.0).abs() < 1.0, "the bar moved with the pointer: {a:?} → {bar:?}");
    }

    /// The open story, with its tables.
    fn story(h: &Window) -> &designcraft_doc::Story {
        h.state().session.active().unwrap().doc.stories.values().next().unwrap()
    }

    /// Typing in the field of a cell edits that cell's text, and the story keeps the table.
    #[test]
    fn typing_in_a_cell_field_edits_that_cell() {
        let (mut h, table) = open_with_table();
        h.get_by(|n| n.role() == egui::accesskit::Role::MultilineTextInput && n.label().is_some_and(|label| label.starts_with("Row 1, Column 1")))
            .focus();
        steps(&mut h, 2);
        event(&mut h, Event::Text("x".into()));
        steps(&mut h, 3);
        let st = story(&h);
        assert_eq!(st.find_table(table).and_then(|t| t.cell(0, 0)).map(|c| c.text.text.as_str()), Some("x"), "the cell holds the typing");
        assert!(st.text.contains(designcraft_doc::TABLE_ANCHOR), "the story keeps the table's anchor: {:?}", st.text);
    }

    /// Select All and Delete in the text before a table deletes that text only: the table stays.
    #[test]
    fn select_all_and_delete_before_a_table_keeps_the_table() {
        let (mut h, table) = open_with_table();
        h.get_by(|n| n.role() == egui::accesskit::Role::MultilineTextInput && !n.is_hidden() && n.value().as_deref() == Some("Before")).focus();
        steps(&mut h, 2);
        for pressed in [true, false] {
            event(&mut h, Event::Key { key: Key::A, physical_key: None, pressed, repeat: false, modifiers: Modifiers::COMMAND });
        }
        key(&mut h, Key::Delete);
        steps(&mut h, 3);
        let st = story(&h);
        assert!(!st.text.contains("Before"), "the text before the table is deleted: {:?}", st.text);
        assert!(st.find_table(table).is_some() && st.text.contains(designcraft_doc::TABLE_ANCHOR), "the table stays: {:?}", st.text);
        assert!(st.text.contains("After"), "the text after the table stays: {:?}", st.text);
    }

    /// Typing in a cell after a table nested in that cell adds the text to the cell and keeps the nested table: the
    /// cell's fields hold its text around the nested table, never the nested table's anchor.
    #[test]
    fn typing_after_a_nested_table_keeps_it() {
        let mut app = DesignApp::new_for_panel_tests(designcraft_engine::Session::new(), crate::Services::default());
        app.ui.language = "en".to_owned();
        app.run("file.new", json!({})).unwrap();
        let r = app.run("frame.create", json!({"rect": [72, 72, 372, 672], "content": "text", "text": "Before\nAfter", "caret": false})).unwrap();
        let sid = r["story"].as_u64().unwrap();
        app.run("text.select", json!({"story": sid, "anchor": 7, "focus": 7})).unwrap();
        let outer = app.run("table.insert", json!({"rows": 1, "cols": 1})).unwrap()["table"].as_u64().unwrap();
        // The caret is in the new table's first cell, so this table nests there.
        let inner = app.run("table.insert", json!({"rows": 1, "cols": 1})).unwrap()["table"].as_u64().unwrap();
        app.run("app.storyEditor", json!({"story": sid})).unwrap();
        let mut h = harness(app, vec2(560.0, 520.0));
        // In tree order: the outer cell's text before the nested table, the nested cell, the outer cell's text after.
        h.query_all_by(|n| {
            n.role() == egui::accesskit::Role::MultilineTextInput && n.label().is_some_and(|label| label.starts_with("Row 1, Column 1"))
        })
        .last()
        .expect("the outer cell has a field after the nested table")
        .focus();
        steps(&mut h, 2);
        event(&mut h, Event::Text("x".into()));
        steps(&mut h, 3);
        let st = story(&h);
        let cell = &st.find_table(outer).and_then(|t| t.cell(0, 0)).expect("the outer table stays").text;
        assert!(cell.text.contains('x'), "the outer cell holds the typing: {:?}", cell.text);
        assert!(st.find_table(inner).is_some() && cell.text.contains(designcraft_doc::TABLE_ANCHOR), "the nested table stays: {:?}", cell.text);
    }

    /// Down Arrow on the last row of the text before a table moves the focus to the table's header row, and Down Arrow
    /// again to the field of its first cell.
    #[test]
    fn down_arrow_crosses_from_text_to_the_table_header_and_into_its_cells() {
        use egui::accesskit::Role;
        let (mut h, _) = open_with_table();
        h.get_by(|n| n.role() == Role::MultilineTextInput && !n.is_hidden() && n.value().as_deref() == Some("Before")).focus();
        steps(&mut h, 2);
        key(&mut h, Key::ArrowDown);
        steps(&mut h, 3);
        let header = h.get_by(|n| n.role() == Role::TreeItem && n.label().is_some_and(|label| label.starts_with("Table:")));
        assert!(header.is_focused(), "Down on the text's last row focuses the table's header row");
        key(&mut h, Key::ArrowDown);
        steps(&mut h, 3);
        let cell = h.get_by(|n| n.role() == Role::MultilineTextInput && n.label().is_some_and(|label| label.starts_with("Row 1, Column 1")));
        assert!(cell.is_focused(), "Down on the header row focuses the first cell's field");
    }

    /// Text that does not fit its frames shows the overset line and the OVERSET label; a story that fits shows
    /// neither.
    #[test]
    fn overset_text_shows_the_overset_line_and_label() {
        let mut h = open(&"First line\nSecond line\nThird line\n".repeat(4), [72.0, 72.0, 372.0, 172.0], vec2(560.0, 520.0));
        steps(&mut h, 2);
        let label = painted(&h, "Overset");
        assert_eq!(label.len(), 1, "the line where the text stops fitting is labelled");
        let bars = overset_bars(&h);
        assert_eq!(bars.len(), 1, "one bar");
        assert!(bars[0].min.y > label[0].min.y && bars[0].min.y < label[0].max.y, "it starts at the line: {bars:?}, {label:?}");
        assert!(!painted(&h, "OV").is_empty(), "the ruler has a sign beside the rows that don't fit");
        let named = |n: &egui_kittest::Node<'_>| n.label().is_some_and(|label| label.starts_with("Overset"));
        assert!(h.query_by(|n| named(n) && n.label().is_some_and(|label| label.contains(" line"))).is_some(), "the mark says where");
        let mut fits = open("Fits", [72.0, 72.0, 372.0, 672.0], vec2(560.0, 520.0));
        steps(&mut fits, 2);
        assert!(fits.query_by(named).is_none());
        assert!(overset_bars(&fits).is_empty() && painted(&fits, "OV").is_empty());
    }

    /// Each row of a table has one caption, on the line above its first cell; arranged by columns, each column has one.
    #[test]
    fn a_tables_rows_or_columns_have_one_caption_each() {
        let (mut h, table) = open_with_table();
        let (rows, columns) = {
            let table = &story(&h).tables[&table];
            assert!(table.header_rows() == 0 && table.footer_rows() == 0, "the fixture has body rows only");
            (table.nrows(), table.ncols())
        };
        let captions = |h: &Window, kind: &str| (1..=4).map(|n| painted(h, &format!("{kind} {n}")).len()).sum::<usize>();
        assert_eq!((captions(&h, "Row"), captions(&h, "Column")), (rows, 0));
        h.state_mut().run("app.storyEditorTable", json!({"table": table, "arrange": "columns"})).unwrap();
        steps(&mut h, 4);
        assert_eq!((captions(&h, "Row"), captions(&h, "Column")), (0, columns));
    }
}

#[cfg(not(target_arch = "wasm32"))]
#[cfg(test)]
mod successor_tests;

#[cfg(not(target_arch = "wasm32"))]
#[cfg(test)]
mod parity_tests;
