//! The Content Conveyor: what the Content Collector put together, which item the Content Placer places next, and how.
//! It belongs to the app, not to a document: it stays while documents change.

use std::borrow::Cow;

use craft_behavior::{DisplayOrder, ItemSource, Proposal, Selection, SelectionChange};
use craft_ui_widgets::buttons::IconButton;
use craft_ui_widgets::choice::{Checkbox, Segmented};
use craft_ui_widgets::contract::{
    Bind, CollectionEvent, Entry, Props, Scroll, SelectMode, Show as _, ShowCollection as _, ShowContainer as _, Sizing, TooltipSpec, WrapWidth,
};
use craft_ui_widgets::display::{Divider, Shade, Text};
use craft_ui_widgets::layout_components::{Row, Stack};
use craft_ui_widgets::list::{ThumbAspect, ThumbPoints, ThumbSize};
use craft_ui_widgets::menu::Menu;
use craft_ui_widgets::primitives::IconSpec;
use craft_ui_widgets::runtime::{env::Env, measure};
use craft_ui_widgets::tile_grid::{CaptionPlace, CardMark, ColumnRule, Tile, TileGrid};
use egui::{Rect, Ui, pos2};
use serde_json::{Value, json};

use crate::DesignApp;
use crate::dialogs::frame_forms::unless;
use crate::i18n::tr;
use crate::panels::action_menu::{self, Part};

mod thumbs;

/// The panel's id.
pub const PANEL: &str = "conveyor";

const COLLECTOR: &str = "contentCollector";
const PLACER: &str = "contentPlacer";
const NO_DOCUMENT: &str = "Open a document first";
const EMPTY: &str = "The conveyor is empty";
/// Why there is nothing to collect: the engine's own words.
const NOTHING: &str = designcraft_engine::cmd::NOTHING_TO_LINK;
/// Why Collect All Threaded Frames is off.
const PLACING: &str = "Choose the Content Collector to change this";
/// The side of an item's picture, in points.
const PICTURE: u16 = 64;
/// The longest the counter gets: the conveyor takes 500 items.
const LONGEST_COUNT: &str = "500/500";

/// What the panel keeps between passes. Never saved.
#[derive(Default)]
pub(crate) struct State {
    thumbs: thumbs::Thumbs,
    /// The saved options were given to the engine.
    restored: bool,
    /// One of the conveyor's tools was chosen when it was last looked at.
    tool: bool,
    /// The current item the strip was last scrolled to.
    scrolled_to: Option<u64>,
    /// The menu of a tile is open, and the item it acts on.
    menu_open: bool,
    menu_on: Option<u64>,
    widths: Option<Widths>,
}

/// How wide the panel has to be, in the language and at the control height it was measured for.
struct Widths {
    language: String,
    control: f32,
    /// The toolbar on one line.
    line: f32,
    /// The widest group of the toolbar.
    group: f32,
}

/// What a row of the panel's menu runs.
#[derive(Clone, Debug)]
pub(crate) enum Run {
    Collect,
    Place(usize),
    Remove(usize),
    Clear,
}

/// What a control of the panel asks for.
enum Act {
    Tool(&'static str),
    Options(Value),
    Browse(Value),
    Command(&'static str),
    Menu(Run),
}

/// Gives the engine the options saved with the app, before the first command runs.
pub(crate) fn restore_options(app: &mut DesignApp) {
    if !std::mem::replace(&mut app.conveyor_panel.restored, true) {
        app.session.conveyor.options = app.ui.conveyor;
    }
}

/// After a command: keeps the options it changed for the next start, and opens the panel once when one of its tools is
/// chosen.
pub(crate) fn follow(app: &mut DesignApp) {
    restore_options(app);
    app.ui.conveyor = app.session.conveyor.options;
    let tool = matches!(app.session.tool_id(), COLLECTOR | PLACER);
    if tool && !std::mem::replace(&mut app.conveyor_panel.tool, tool) {
        open_beside(app);
    }
    app.conveyor_panel.tool = tool;
}

/// Opens the panel for a tool that was chosen. The keyboard stays with the page, whose arrows the Content Placer browses
/// the items with: a panel that a command raises takes it.
fn open_beside(app: &mut DesignApp) {
    if app.ui.hidden_panels == 0 && crate::panel_docking::showing(app, PANEL) {
        return;
    }
    let raised = app.ui.docking_raise.take();
    bring_up(app);
    app.ui.docking_raise = raised;
}

/// Opens the panel, or brings it to the front, and gives it the keyboard.
pub(crate) fn bring_up(app: &mut DesignApp) {
    if let Err(e) = app.run("window.panel", json!({"panel": PANEL})) {
        app.status_error("Content Conveyor", e);
    }
}

/// `ui.inspect`'s `conveyor`.
pub(crate) fn report(app: &DesignApp) -> Value {
    let mut state = app.session.conveyor.state();
    state["tool"] = json!(matches!(app.session.tool_id(), COLLECTOR | PLACER).then(|| app.session.tool_id()));
    state
}

/// An item as its tile shows it.
struct Item {
    id: u64,
    name: String,
    objects: usize,
    set: bool,
}

struct Items<'a>(&'a [Item]);

impl DisplayOrder<u64> for Items<'_> {
    fn len(&self) -> usize {
        self.0.len()
    }

    fn key(&self, at: usize) -> u64 {
        self.0.get(at).map_or(0, |item| item.id)
    }

    fn index_of(&self, key: &u64) -> Option<usize> {
        self.0.iter().position(|item| item.id == *key)
    }

    fn text(&self, at: usize) -> Option<Cow<'_, str>> {
        self.0.get(at).map(|item| Cow::Borrowed(item.name.as_str()))
    }
}

impl ItemSource<u64> for Items<'_> {}

/// What one pass shows.
struct Pass {
    lang: String,
    items: Vec<Item>,
    current: usize,
    /// Why nothing can be placed, and why nothing can be collected.
    no_place: Option<&'static str>,
    no_collect: Option<&'static str>,
    document: bool,
    /// What the counter shows instead of the current item's place, while its widest text is measured.
    count: Option<&'static str>,
}

impl Pass {
    fn of(app: &DesignApp) -> Self {
        let conveyor = &app.session.conveyor;
        let items = conveyor.entries().iter().map(|e| Item { id: e.id, name: e.name.clone(), objects: e.objects(), set: e.set }).collect::<Vec<_>>();
        let document = app.session.active();
        let selected = document.is_some_and(|st| !st.selection.items.is_empty() || st.selection.text.is_some());
        let without = document.is_none().then_some(NO_DOCUMENT);
        Pass {
            lang: app.ui.language.clone(),
            current: conveyor.current(),
            no_place: without.or(items.is_empty().then_some(EMPTY)),
            no_collect: without.or((!selected).then_some(NOTHING)),
            document: document.is_some(),
            count: None,
            items,
        }
    }

    fn tr(&self, text: &str) -> String {
        tr(&self.lang, text).to_owned()
    }

    fn empty(&self) -> Option<&'static str> {
        self.items.is_empty().then_some(EMPTY)
    }

    fn no_document(&self) -> Option<&'static str> {
        (!self.document).then_some(NO_DOCUMENT)
    }

    fn current_id(&self) -> Option<u64> {
        self.items.get(self.current).map(|item| item.id)
    }

    fn at(&self, id: u64) -> Option<usize> {
        self.items.iter().position(|item| item.id == id)
    }

    /// The number of the current item, from 1; 0 while there is nothing.
    fn number(&self) -> usize {
        if self.items.is_empty() { 0 } else { self.current + 1 }
    }
}

pub fn show(app: &mut DesignApp, ui: &mut Ui) {
    restore_options(app);
    let measuring = ui.is_sizing_pass() || measure::active(ui.ctx());
    if !measuring {
        app.conveyor_panel.thumbs.update(ui.ctx(), app.session.conveyor.entries());
    }
    let pass = Pass::of(app);
    let mut acts = Vec::new();
    let mut menu = (app.conveyor_panel.menu_open, app.conveyor_panel.menu_on);
    Stack::new().id_salt("content_conveyor").fill_width().show(ui, |ui, _| {
        tiles(app, ui, &pass, &mut menu, &mut acts);
        Row::new().id_salt("conveyor_toolbar").fill_width().wrap(true).wrap_width(WrapWidth::Room).show(ui, |ui, _| {
            toolbar(app, ui, &pass, &mut acts);
        });
    });
    if !measuring {
        (app.conveyor_panel.menu_open, app.conveyor_panel.menu_on) = menu;
        app.conveyor_panel.scrolled_to = pass.current_id();
    }
    for act in acts {
        run(app, act);
    }
    super::interactive::bottom_inset(ui);
}

/// Measures the toolbar for [`opening_width`] and [`least_width`], once per language and control height.
pub(crate) fn measure_toolbar(app: &mut DesignApp, ui: &Ui) {
    let env = Env::of(ui);
    let (control, pad) = {
        let tokens = env.tokens.tokens();
        (tokens.size.control.md, tokens.space.pad.regular)
    };
    if app.conveyor_panel.widths.as_ref().is_some_and(|w| w.language == app.ui.language && w.control == control) {
        return;
    }
    let mut pass = Pass::of(app);
    pass.count = Some(LONGEST_COUNT);
    let (line, group) = measure::run(ui.ctx(), || {
        let line = Row::new().id_salt("conveyor_line").measure_in(ui, Proposal::Ideal, |ui, _| toolbar(app, ui, &pass, &mut Vec::new())).x;
        let widths = GROUPS.iter().enumerate().map(|(at, group)| {
            let mut row = Row::new().id_salt(("conveyor_group_width", at));
            row.measure_in(ui, Proposal::Ideal, |ui, _| group_row(app, ui, &pass, (at, *group), &mut Vec::new())).x
        });
        (line, widths.fold(0.0, f32::max))
    });
    // The body's room on both sides, and as much again for its scroll bar and for rounding.
    let around = 3.0 * pad;
    app.conveyor_panel.widths =
        Some(Widths { language: app.ui.language.clone(), control, line: (line + around).ceil(), group: (group + around).ceil() });
}

/// The width the panel opens at: the toolbar on one line. `None` before a window measured it.
pub(crate) fn opening_width(app: &DesignApp) -> Option<f32> {
    app.conveyor_panel.widths.as_ref().map(|w| w.line)
}

/// The least width of the panel, at which every group of the toolbar still shows in full.
pub(crate) fn least_width(app: &DesignApp) -> f32 {
    app.conveyor_panel.widths.as_ref().map_or(0.0, |w| w.group)
}

type Group = fn(&DesignApp, &mut Ui, &Pass, &mut Vec<Act>);

/// The toolbar's groups in their order. It wraps between them only.
const GROUPS: [Group; 6] = [tools, linking, placing, browsing, collecting, loading];

fn toolbar(app: &DesignApp, ui: &mut Ui, pass: &Pass, acts: &mut Vec<Act>) {
    for (at, group) in GROUPS.iter().enumerate() {
        Row::new().id_salt(("conveyor_group", at)).show(ui, |ui, _| group_row(app, ui, pass, (at, *group), acts));
    }
}

/// A group and the divider to the one after it: at its end, so that every line of a wrapped toolbar starts with a control.
fn group_row(app: &DesignApp, ui: &mut Ui, pass: &Pass, (at, group): (usize, Group), acts: &mut Vec<Act>) {
    group(app, ui, pass, acts);
    if at + 1 < GROUPS.len() {
        Divider::vertical().show(ui);
    }
}

fn icon(name: &'static str) -> IconSpec<'static> {
    IconSpec::svg(crate::icons::id(name))
}

/// The tools, as the toolbox has them: one of the two, or neither.
fn tools(app: &DesignApp, ui: &mut Ui, pass: &Pass, acts: &mut Vec<Act>) {
    let entries = [
        Entry::new(COLLECTOR, pass.tr("Content Collector")).icon(icon("tool-collector")),
        Entry::new(PLACER, pass.tr("Content Placer")).icon(icon("tool-placer")),
    ];
    let shown = Segmented::new(pass.tr("Conveyor Tools"), Bind::given(app.session.tool_id()), &entries).id_salt("conveyor_tools").show(ui);
    if let Some(tool) = shown.events.committed() {
        acts.push(Act::Tool(tool));
    }
}

/// The check box `label` of the option `key`; it is off with a `reason`.
fn check(ui: &mut Ui, pass: &Pass, (key, label): (&'static str, &str), on: bool, reason: Option<&str>, acts: &mut Vec<Act>) {
    let shown = unless(Checkbox::new(Bind::given(on)).label(pass.tr(label)).id_salt(("conveyor_check", key)), reason, &pass.lang).show(ui);
    if let Some(now) = shown.events.committed().copied() {
        acts.push(Act::Options(json!({key: now})));
    }
}

fn linking(app: &DesignApp, ui: &mut Ui, pass: &Pass, acts: &mut Vec<Act>) {
    let options = app.session.conveyor.options;
    check(ui, pass, ("createLink", "Create Link"), options.create_link, None, acts);
    check(ui, pass, ("mapStyles", "Map Styles"), options.map_styles, None, acts);
    if icon_button(ui, pass, "style-map", "Edit Custom Style Mapping", pass.no_document()) {
        acts.push(Act::Command("app.customStyleMapping"));
    }
}

/// What happens to an item once it is placed: one of three.
fn placing(app: &DesignApp, ui: &mut Ui, pass: &Pass, acts: &mut Vec<Act>) {
    use designcraft_engine::cmd::conveyor::AfterPlacing;
    let held = match app.session.conveyor.options.place {
        AfterPlacing::Remove => "remove",
        AfterPlacing::Multiple => "multiple",
        AfterPlacing::Next => "next",
    };
    let entries = [
        Entry::new("remove", pass.tr("Remove Items from Conveyor After Placing")).icon(icon("conveyor-remove")),
        Entry::new("multiple", pass.tr("Place the Current Item Multiple Times")).icon(icon("conveyor-multiple")),
        Entry::new("next", pass.tr("Place the Item and Move to the Next")).icon(icon("conveyor-next")),
    ];
    let shown = Segmented::new(pass.tr("Place Options"), Bind::given(held), &entries).id_salt("conveyor_place").show(ui);
    if let Some(place) = shown.events.committed().filter(|place| **place != held) {
        acts.push(Act::Options(json!({"place": place})));
    }
}

fn browsing(_: &DesignApp, ui: &mut Ui, pass: &Pass, acts: &mut Vec<Act>) {
    let (n, m) = (pass.number(), pass.items.len());
    let said = pass.tr("{n} of {m}").replace("{n}", &n.to_string()).replace("{m}", &m.to_string());
    let count = pass.count.map_or_else(|| format!("{n}/{m}"), str::to_owned);
    Text::new(count).id_salt("conveyor_count").description(said).show(ui);
    let last = m.saturating_sub(1);
    let at_start = pass.empty().or((pass.current == 0).then_some("This is the first item"));
    let at_end = pass.empty().or((pass.current >= last).then_some("This is the last item"));
    // The app's icons never flip by themselves.
    let rtl = Env::of(ui).view().direction().is_rtl();
    let [first, prev, next, end] = if rtl { ["last", "next", "prev", "first"] } else { ["first", "prev", "next", "last"] };
    for (icon, label, reason, to) in [
        (first, "First Item", at_start, json!({"index": 0})),
        (prev, "Previous Item", at_start, json!({"delta": -1})),
        (next, "Next Item", at_end, json!({"delta": 1})),
        (end, "Last Item", at_end, json!({"index": last})),
    ] {
        if icon_button(ui, pass, icon, label, reason) {
            acts.push(Act::Browse(to));
        }
    }
}

fn collecting(app: &DesignApp, ui: &mut Ui, pass: &Pass, acts: &mut Vec<Act>) {
    let reason = (app.session.tool_id() == PLACER).then_some(PLACING);
    let on = app.session.conveyor.options.collect_threaded;
    check(ui, pass, ("collectThreaded", "Collect All Threaded Frames"), on, reason, acts);
}

fn loading(_: &DesignApp, ui: &mut Ui, pass: &Pass, acts: &mut Vec<Act>) {
    if icon_button(ui, pass, "conveyor-load", "Load Conveyor…", pass.no_document()) {
        acts.push(Act::Command("app.loadConveyor"));
    }
}

/// Whether the icon button `label` was pressed; it is off with a `reason`.
fn icon_button(ui: &mut Ui, pass: &Pass, picture: &'static str, label: &'static str, reason: Option<&str>) -> bool {
    let button = IconButton::new(icon(picture)).id_salt(("conveyor_button", label)).label(pass.tr(label));
    let button = if reason.is_some() { unless(button, reason, &pass.lang) } else { button.tooltip(TooltipSpec::new(pass.tr(label))) };
    button.show(ui).clicked()
}

/// The rows of the panel's menu in the window's header: they act on the current item.
pub(crate) fn panel_parts(app: &DesignApp) -> Vec<Part<Run>> {
    let pass = Pass::of(app);
    parts(&pass, pass.current)
}

/// What can be done with the conveyor and its item `at`, also without the tools.
fn parts(pass: &Pass, at: usize) -> Vec<Part<Run>> {
    let row = |id: &'static str, label: &str, reason: Option<&str>, run: Run| {
        Part::Row(action_menu::Entry::new(id, pass.tr(label), reason.map_or(Ok(run), |reason| Err(pass.tr(reason)))))
    };
    vec![
        row("collect", "Collect Selection", pass.no_collect, Run::Collect),
        row("place", "Place Current Item", pass.no_place, Run::Place(at)),
        row("remove", "Remove Item", pass.empty(), Run::Remove(at)),
        row("clear", "Clear Conveyor", pass.empty(), Run::Clear),
    ]
}

/// The items in one row that scrolls sideways: one stop of the Tab order, whose arrows move along them. The selected tile
/// is the current item. A right click opens the panel's menu for the tile under it: `menu` holds whether it is open and
/// the item it acts on.
fn tiles(app: &DesignApp, ui: &mut Ui, pass: &Pass, menu: &mut (bool, Option<u64>), acts: &mut Vec<Act>) {
    let Some(current) = pass.current_id() else {
        let hint = "Click objects with the Content Collector, or load the conveyor, to place copies of them.";
        Text::new(pass.tr(hint)).id_salt("conveyor_empty").shade(Shade::Muted).show(ui);
        *menu = (false, None);
        return;
    };
    let mut out = None;
    Stack::new().id_salt("conveyor_strip").label(pass.tr("Content Conveyor")).scroll(Scroll::horizontal()).show(ui, |ui, _| {
        let mut grid = TileGrid::<u64>::new(pass.tr("Content Conveyor"))
            .id_salt("conveyor_items")
            .thumb_size(ThumbSize::Custom(ThumbPoints::new(PICTURE)))
            .card_columns(pass.items.len())
            .column_rule(ColumnRule::Zoom)
            .sizing(Sizing::Content)
            .caption(CaptionPlace::None)
            .card()
            .card_mark(CardMark::Card)
            .select(SelectMode::Single)
            .deletable(true)
            .aspect(1.0)
            .selection(Bind::given(Selection::single(current)))
            .natural_height(true);
        if app.conveyor_panel.scrolled_to != Some(current) {
            grid = grid.reveal(current);
        }
        let shown = grid.show_items(ui, &Items(&pass.items), &mut |id, _| match pass.items.iter().find(|item| item.id == *id) {
            Some(item) => tile(app, pass, item, current == item.id),
            None => Tile::new(String::new()),
        });
        out = Some(shown.response);
    });
    let Some(out) = out else { return };
    for event in out.events {
        match event {
            CollectionEvent::Selection { change: SelectionChange::Set(keys), .. } => {
                let at = keys.last().and_then(|id| pass.at(*id)).filter(|at| *at != pass.current);
                acts.extend(at.map(|at| Act::Browse(json!({"index": at}))));
            }
            CollectionEvent::Activate(id) => acts.extend(pass.at(id).map(|at| Act::Menu(Run::Place(at)))),
            CollectionEvent::Delete(ids) => acts.extend(ids.first().and_then(|id| pass.at(*id)).map(|at| Act::Menu(Run::Remove(at)))),
            CollectionEvent::ContextMenu(request) => menu.1 = Some(request.key),
            _ => {}
        }
    }
    let on = menu.1.and_then(|id| pass.at(id));
    // Its item is gone.
    menu.0 &= menu.1.is_none() || on.is_some();
    let shown = Menu::context(pass.tr("Content Conveyor Menu"), &out.response)
        .id(egui::Id::unique("content_conveyor_tile_menu"))
        .open(Bind::bound(&mut menu.0))
        .show(ui, |ui, _| action_menu::show(ui, &parts(pass, on.unwrap_or(pass.current))));
    acts.extend(shown.inner.flatten().map(Act::Menu));
}

fn tile(app: &DesignApp, pass: &Pass, item: &Item, current: bool) -> Tile<'static> {
    let objects = (item.set || item.objects > 1).then(|| pass.tr("{n} objects").replace("{n}", &item.objects.to_string()));
    let said = objects.clone().filter(|objects| *objects != item.name);
    let now = current.then(|| pass.tr("Current"));
    let name = [Some(item.name.clone()), said, now].into_iter().flatten().collect::<Vec<_>>().join(", ");
    let tile = Tile::new(item.name.clone()).accessible_name(name.clone()).tooltip(name);
    let tile = if objects.is_some() { tile.stack(item.objects) } else { tile };
    match app.conveyor_panel.thumbs.get(item.id) {
        Some(texture) => tile.thumb(ThumbAspect::SQUARE, move |cx, slot| {
            let size = texture.size_vec2();
            let at = ThumbAspect::of_size(size.x, size.y).fit_in(slot);
            cx.picture(texture.id(), at, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), 0.0);
        }),
        None => tile.icon(IconSpec::svg(crate::icons::id("content-collector-frame"))),
    }
}

/// A refusal is in the status line by the time the command returns.
fn run(app: &mut DesignApp, act: Act) {
    match act {
        Act::Tool(tool) => app.select_tool(tool),
        Act::Options(options) => drop(app.run("conveyor.options", options)),
        Act::Browse(to) => drop(app.run("conveyor.browse", to)),
        Act::Command(id) => {
            if let Err(e) = app.run(id, json!({})) {
                app.status_announced(e);
            }
        }
        Act::Menu(row) => run_row(app, row),
    }
}

/// Runs a row of the panel's menu.
pub(crate) fn run_row(app: &mut DesignApp, row: Run) {
    let refused = match row {
        Run::Collect => app.run("app.collectSelection", json!({})),
        Run::Place(at) => {
            let current = app.run("conveyor.browse", json!({"index": at}));
            if current.is_ok() {
                place_current(app);
            }
            current
        }
        Run::Remove(at) => app.run("conveyor.remove", json!({"index": at})),
        Run::Clear => app.run("conveyor.clear", json!({})),
    };
    if let Err(e) = refused {
        app.status_announced(e);
    }
}

/// Places the current item where it was collected, on the spread in view.
fn place_current(app: &mut DesignApp) {
    let name = app.session.conveyor.entries().get(app.session.conveyor.current()).map(|entry| entry.name.clone()).unwrap_or_default();
    let spread = crate::canvas::current_spread(app);
    match app.run("conveyor.place", json!({"spread": spread})) {
        // Its warnings, if there are any, are in the status line.
        Ok(done) if done["warnings"].is_null() => {
            let placed = tr(&app.ui.language, "Placed {name}").replace("{name}", &name);
            app.status_announced(placed);
        }
        Ok(_) => {}
        Err(e) => app.status_announced(e),
    }
}

#[cfg(test)]
mod tests;
