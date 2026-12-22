//! The Content Conveyor: what the Content Collector put together, which item the Content Placer places next, and how.
//! It belongs to the app, not to a document: it stays while documents change.

use std::borrow::Cow;

use craft_behavior::{DisplayOrder, IconId, ItemSource, Selection, SelectionChange};
use craft_ui_widgets::buttons::{Button, IconButton};
use craft_ui_widgets::choice::{Checkbox, Segmented};
use craft_ui_widgets::contract::{
    Bind, CollectionEvent, Entry, Props, SelectMode, Show as _, ShowCollection as _, ShowContainer as _, TooltipSpec, Trigger,
};
use craft_ui_widgets::display::{Shade, Text};
use craft_ui_widgets::layout_components::Stack;
use craft_ui_widgets::list::ThumbAspect;
use craft_ui_widgets::menu::{Menu, MenuItem};
use craft_ui_widgets::pickers::Select;
use craft_ui_widgets::primitives::IconSpec;
use craft_ui_widgets::tile_grid::{Tile, TileGrid};
use egui::{Rect, Ui, pos2};
use serde_json::{Value, json};

use crate::DesignApp;
use crate::dialogs::frame_forms::unless;
use crate::i18n::tr;

mod thumbs;

/// The panel's id.
pub const PANEL: &str = "conveyor";

const COLLECTOR: &str = "contentCollector";
const PLACER: &str = "contentPlacer";
const NO_DOCUMENT: &str = "Open a document first";
const EMPTY: &str = "The conveyor is empty";
/// Why there is nothing to collect: the engine's own words.
const NOTHING: &str = designcraft_engine::cmd::NOTHING_TO_LINK;

/// What the panel keeps between passes. Never saved.
#[derive(Default)]
pub(crate) struct State {
    thumbs: thumbs::Thumbs,
    /// The saved options were given to the engine.
    restored: bool,
    /// One of the conveyor's tools was chosen when it was last looked at.
    tool: bool,
}

/// What a control of the panel asks for.
enum Act {
    Tool(&'static str),
    Options(Value),
    Browse(Value),
    Place,
    Remove(usize),
    Run(&'static str, Value),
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
    menu: bool,
}

impl Pass {
    fn of(app: &DesignApp, ui: &Ui) -> Self {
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
            menu: ui.data(|d| d.get_temp(menu_id())).unwrap_or_default(),
            items,
        }
    }

    fn tr(&self, text: &str) -> String {
        tr(&self.lang, text).to_owned()
    }

    fn empty(&self) -> Option<&'static str> {
        self.items.is_empty().then_some(EMPTY)
    }

    /// "3 of 7"; "0 of 0" while there is nothing.
    fn place(&self) -> String {
        let n = if self.items.is_empty() { 0 } else { self.current + 1 };
        self.tr("{n} of {m}").replace("{n}", &n.to_string()).replace("{m}", &self.items.len().to_string())
    }
}

fn menu_id() -> egui::Id {
    egui::Id::unique("content_conveyor_menu")
}

pub fn show(app: &mut DesignApp, ui: &mut Ui) {
    restore_options(app);
    let measuring = ui.is_sizing_pass() || craft_ui_widgets::runtime::measure::active(ui.ctx());
    if !measuring {
        app.conveyor_panel.thumbs.update(ui.ctx(), app.session.conveyor.entries());
    }
    let pass = Pass::of(app, ui);
    let mut acts = Vec::new();
    let mut menu = pass.menu;
    Stack::new().id_salt("content_conveyor").fill_width().show(ui, |ui, _| {
        tools(app, ui, &pass, &mut acts);
        options(app, ui, &pass, &mut acts);
        browse(ui, &pass, &mut menu, &mut acts);
        tiles(app, ui, &pass, &mut acts);
    });
    if menu != pass.menu {
        ui.data_mut(|d| d.insert_temp(menu_id(), menu));
    }
    for act in acts {
        run(app, act);
    }
    super::interactive::bottom_inset(ui);
}

/// The tools, as the toolbox has them: one of the two, or neither.
fn tools(app: &DesignApp, ui: &mut Ui, pass: &Pass, acts: &mut Vec<Act>) {
    let entries = [Entry::new(COLLECTOR, pass.tr("Content Collector")), Entry::new(PLACER, pass.tr("Content Placer"))];
    let shown = Segmented::new(pass.tr("Conveyor Tools"), Bind::given(app.session.tool_id()), &entries).id_salt("conveyor_tools").show(ui);
    if let Some(tool) = shown.events.committed() {
        acts.push(Act::Tool(tool));
    }
}

fn check(ui: &mut Ui, pass: &Pass, key: &'static str, label: &str, on: bool, acts: &mut Vec<Act>) {
    let shown = Checkbox::new(Bind::given(on)).label(pass.tr(label)).id_salt(("conveyor_check", key)).show(ui);
    if let Some(now) = shown.events.committed().copied() {
        acts.push(Act::Options(json!({key: now})));
    }
}

fn options(app: &DesignApp, ui: &mut Ui, pass: &Pass, acts: &mut Vec<Act>) {
    use designcraft_engine::cmd::conveyor::AfterPlacing;
    let options = app.session.conveyor.options;
    ui.horizontal_wrapped(|ui| {
        check(ui, pass, "createLink", "Create Link", options.create_link, acts);
        check(ui, pass, "mapStyles", "Map Styles", options.map_styles, acts);
        let label = pass.tr("Edit Custom Style Mapping");
        let button =
            icon_button(ui, crate::icons::id("panel-pstyles"), "conveyor_mapping", label, (!pass.document).then_some(NO_DOCUMENT), &pass.lang);
        if button {
            acts.push(Act::Run("app.customStyleMapping", json!({})));
        }
        check(ui, pass, "collectThreaded", "Collect All Threaded Frames", options.collect_threaded, acts);
    });
    let places = [
        (AfterPlacing::Remove, "remove", "Remove Items from Conveyor After Placing"),
        (AfterPlacing::Multiple, "multiple", "Place the Current Item Multiple Times"),
        (AfterPlacing::Next, "next", "Place the Item and Move to the Next"),
    ];
    let held = places.iter().find(|(place, ..)| *place == options.place).map_or("remove", |(_, id, _)| *id);
    let entries: Vec<Entry<&'static str>> = places.iter().map(|(_, id, label)| Entry::new(*id, pass.tr(label))).collect();
    let shown = Select::new(pass.tr("Place Options"), Bind::given(held), &entries).id_salt("conveyor_place").show(ui);
    if let Some(place) = shown.events.committed().filter(|place| **place != held) {
        acts.push(Act::Options(json!({"place": place})));
    }
}

/// Whether the icon button `label` was pressed; it is off with a `reason`.
fn icon_button(ui: &mut Ui, icon: IconId, salt: &'static str, label: String, reason: Option<&str>, lang: &str) -> bool {
    let button = IconButton::new(IconSpec::svg(icon)).id_salt(salt).label(label.clone());
    let button = if reason.is_some() { unless(button, reason, lang) } else { button.tooltip(TooltipSpec::new(label)) };
    button.show(ui).clicked()
}

fn text_button(ui: &mut Ui, pass: &Pass, salt: &'static str, label: &str, reason: Option<&str>) -> bool {
    unless(Button::new(pass.tr(label)).id_salt(salt), reason, &pass.lang).show(ui).clicked()
}

fn browse(ui: &mut Ui, pass: &Pass, menu: &mut bool, acts: &mut Vec<Act>) {
    ui.horizontal_wrapped(|ui| {
        for (by, icon, label) in [(-1, "prev", "Previous Item"), (1, "next", "Next Item")] {
            let at_end = if by < 0 { pass.current == 0 } else { pass.current + 1 >= pass.items.len() };
            let reason = pass.empty().or(at_end.then_some(if by < 0 { "This is the first item" } else { "This is the last item" }));
            if icon_button(ui, crate::icons::id(icon), label, pass.tr(label), reason, &pass.lang) {
                acts.push(Act::Browse(json!({"delta": by})));
            }
        }
        Text::new(pass.place()).id_salt("conveyor_place_of").show(ui);
        if text_button(ui, pass, "conveyor_load", "Load Conveyor…", (!pass.document).then_some(NO_DOCUMENT)) {
            acts.push(Act::Run("app.loadConveyor", json!({})));
        }
        if text_button(ui, pass, "conveyor_clear", "Clear", pass.empty()) {
            acts.push(Act::Run("conveyor.clear", json!({})));
        }
        if text_button(ui, pass, "conveyor_place_current", "Place Current Item", pass.no_place) {
            acts.push(Act::Place);
        }
        panel_menu(ui, pass, menu, acts);
    });
}

/// The panel's menu: what else can be done with the conveyor, also without the tools.
fn panel_menu(ui: &mut Ui, pass: &Pass, open: &mut bool, acts: &mut Vec<Act>) {
    let label = pass.tr("Content Conveyor Menu");
    let opener = IconButton::new(IconSpec::svg(crate::icons::id("menu")))
        .id_salt("conveyor_menu")
        .label(label.clone())
        .tooltip(TooltipSpec::new(label.clone()))
        .show(ui);
    if opener.clicked() {
        *open = !*open;
    }
    let shown = Menu::new(label).open(Bind::bound(open)).opened_by(&opener, Trigger::Click).show(ui, |ui, _| {
        let mut chosen = None;
        let mut row = |ui: &mut Ui, label: &str, reason: Option<&str>, act: Act| {
            let mut item = MenuItem::new(pass.tr(label)).id_salt(label.to_owned());
            if let Some(reason) = reason {
                item = item.disabled_reason(pass.tr(reason));
            }
            if item.show(ui).ran {
                chosen = Some(act);
            }
        };
        row(ui, "Collect Selection", pass.no_collect, Act::Run("app.collectSelection", json!({})));
        row(ui, "Load Conveyor…", (!pass.document).then_some(NO_DOCUMENT), Act::Run("app.loadConveyor", json!({})));
        row(ui, "Clear Conveyor", pass.empty(), Act::Run("conveyor.clear", json!({})));
        row(ui, "Remove Item", pass.empty(), Act::Remove(pass.current));
        row(ui, "Link Options for New Links…", None, Act::Run("app.linkOptions", json!({"newLinks": true})));
        chosen
    });
    acts.extend(shown.inner.flatten());
}

/// The items: one stop of the Tab order, whose arrows move along them. The selected tile is the current item.
fn tiles(app: &DesignApp, ui: &mut Ui, pass: &Pass, acts: &mut Vec<Act>) {
    if pass.items.is_empty() {
        let hint = "Click objects with the Content Collector, or load the conveyor, to place copies of them.";
        Text::new(pass.tr(hint)).id_salt("conveyor_empty").shade(Shade::Muted).show(ui);
        return;
    }
    let current = pass.items.get(pass.current).map(|item| item.id);
    let selection = current.map_or_else(|| Selection::new(Vec::new(), None, None), Selection::single);
    let shown = TileGrid::<u64>::new(pass.tr("Content Conveyor"))
        .id_salt("conveyor_items")
        .card()
        .detail_line()
        .select(SelectMode::Single)
        .deletable(true)
        .aspect(1.0)
        .selection(Bind::given(selection))
        .natural_height(true)
        .show_items(ui, &Items(&pass.items), &mut |id, _| match pass.items.iter().find(|item| item.id == *id) {
            Some(item) => tile(app, pass, item, current == Some(item.id)),
            None => Tile::new(String::new()),
        });
    let at = |id: u64| pass.items.iter().position(|item| item.id == id);
    for event in shown.response.events {
        match event {
            CollectionEvent::Selection { change: SelectionChange::Set(keys), .. } => {
                acts.extend(keys.last().and_then(|id| at(*id)).filter(|at| *at != pass.current).map(|at| Act::Browse(json!({"index": at}))));
            }
            CollectionEvent::Activate(id) => {
                acts.extend(at(id).map(|at| Act::Browse(json!({"index": at}))));
                acts.push(Act::Place);
            }
            CollectionEvent::Delete(ids) => acts.extend(ids.first().and_then(|id| at(*id)).map(Act::Remove)),
            _ => {}
        }
    }
}

fn tile(app: &DesignApp, pass: &Pass, item: &Item, current: bool) -> Tile<'static> {
    let objects = (item.set || item.objects > 1).then(|| pass.tr("{n} objects").replace("{n}", &item.objects.to_string()));
    let said = objects.clone().filter(|objects| *objects != item.name);
    let now = current.then(|| pass.tr("Current"));
    let name = [Some(item.name.clone()), said, now].into_iter().flatten().collect::<Vec<_>>().join(", ");
    let tile = Tile::new(item.name.clone()).accessible_name(name.clone()).tooltip(name);
    let tile = match objects {
        Some(objects) => tile.detail(objects),
        None => tile,
    };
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
        Act::Remove(index) => drop(app.run("conveyor.remove", json!({"index": index}))),
        Act::Place => place_current(app),
        Act::Run(id, params) => {
            if let Err(e) = app.run(id, params) {
                app.status_announced(e);
            }
        }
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
