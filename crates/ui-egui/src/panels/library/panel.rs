//! One pass of the Library panel, in three steps, since the framework runs a body to measure it before the run that shows
//! it. [`Pass::of`] works out what the pass shows. The body only reads the app and leaves what the user did in an
//! [`Outcome`]; every run of it lays out the same. [`Pass::finish`] keeps the outcome of the run that showed the panel and
//! runs what was chosen.

use std::cell::RefCell;
use std::sync::Arc;

use craft_ui_widgets::buttons::{Button, IconButton};
use craft_ui_widgets::contract::{CollectionEvent, Props as _, Show as _, ShowCollection as _, ShowContainer as _, Sizing, TooltipSpec};
use craft_ui_widgets::display::{Divider, Shade, Text};
use craft_ui_widgets::layout_components::{Row, Stack};
use craft_ui_widgets::primitives::IconSpec;
use craft_ui_widgets::runtime::drag::{self, DropZone, zone_target};
use craft_ui_widgets::runtime::measure;
use craft_ui_widgets::style::TypeRole;
use craft_ui_widgets::tabs::{Tab, TabKind, TabStrip};
use designcraft_engine::cmd::library::Library;
use egui::{Id, Rect, Ui};

use super::items;
use super::menu::{self, Actions};
use super::run::{self, Run};
use super::state::{FileView, Shown, shown, view_of};
use super::{LibraryDrag, key, targets};
use crate::DesignApp;
use crate::i18n::tr;
use crate::list_select::{ListSelection, NameSelect};

/// What a run of the body leaves for [`Pass::finish`].
#[derive(Default)]
pub(super) struct Outcome {
    /// The conveyor's Clear was pressed.
    clear_conveyor: bool,
    pub run: Option<Run>,
    /// The tab the user picked.
    activate: Option<u32>,
    front: Option<Draft>,
    tabs: Vec<(u32, Rect)>,
}

/// What the user changed in the items of the library in front.
#[derive(Clone)]
pub(super) struct Draft {
    /// The selection of the panel; [`ListSelection::of`] the library's key gives its own.
    pub picked: ListSelection<String>,
    /// The user changed it in this pass.
    pub picked_now: bool,
    /// The list's area on the screen.
    pub area: Rect,
    pub menu_open: bool,
    /// Select by Name was chosen.
    pub name_an_item: bool,
}

/// The library in front.
pub(super) struct Front {
    pub handle: u32,
    pub view: FileView,
    pub shown: Arc<Shown>,
    /// Whether a subset shows.
    filtered: bool,
    /// The item the list scrolls to.
    pub reveal: Option<String>,
    /// Select-by-name, and whether it holds this pass's press.
    pub names: NameSelect,
    pub held: bool,
    /// The element the selected items can go into, looked up while a menu shows it.
    pub element: Option<u64>,
    pub draft: Draft,
    /// The items the run showed, whose pictures the next frame needs.
    pub wanted: RefCell<Vec<String>>,
}

impl Front {
    pub fn list_id(&self) -> Id {
        list_id(self.handle, &self.view)
    }

    fn of(app: &mut DesignApp, ui: &Ui, measuring: bool, lang: &str) -> Option<Self> {
        let library = app.session.libraries.front()?;
        let handle = library.handle;
        let view = view_of(&app.ui.library_views, &app.ui.library_tabs, library);
        let tab = app.ui.library_tabs.of(handle);
        let shown = shown(tab, library, view.sort());
        let (filtered, reveal) = (!tab.filters.is_empty(), tab.reveal.clone().filter(|id| shown.index.contains_key(id)));
        let mut picked = app.ui.lists.library.clone();
        picked.of(key(handle)).settle(|id| shown.index.contains_key(id));
        let (ctx, list) = (ui.ctx(), list_id(handle, &view));
        let area = ctx.data(|d| d.get_temp::<Rect>(area_memory(list))).unwrap_or(Rect::NOTHING);
        let menu_open = ctx.data(|d| d.get_temp::<bool>(menu_memory(list))).unwrap_or_default();
        let mut names = NameSelect::load(ctx, list, lang);
        let mut held = false;
        if !measuring && ui.is_enabled() && !shown.places.is_empty() {
            held = names.before(ui, area, list);
            names.clone().keep(ctx);
        }
        let element = if menu_open { menu::structure_target(app) } else { None };
        let draft = Draft { picked, picked_now: false, area, menu_open, name_an_item: false };
        Some(Front { handle, view, shown, filtered, reveal, names, held, element, draft, wanted: RefCell::default() })
    }
}

fn list_id(library: u32, view: &FileView) -> Id {
    Id::unique(("library_list", library, view.view.id()))
}

fn area_memory(list: Id) -> Id {
    list.with("area")
}

pub(super) fn menu_memory(list: Id) -> Id {
    list.with("row-menu")
}

/// What one pass of the panel shows.
pub(super) struct Pass {
    pub lang: String,
    measuring: bool,
    conveyor: Vec<String>,
    front: Option<Front>,
}

/// The Library panel: the conveyor, a tab for each open library, the items of the one in front and the footer.
pub(super) fn show(app: &mut DesignApp, ui: &mut Ui) {
    let measuring = ui.is_sizing_pass() || measure::active(ui.ctx());
    let pass = Pass::of(app, ui, measuring);
    let shared: &DesignApp = app;
    let mut shown = Stack::new().id_salt("library_panel").fill().show(ui, |ui, _| body(shared, &pass, ui));
    let ran = shown.settle(|_, _| ()).is_some();
    if ran && let Some(outcome) = shown.inner {
        pass.finish(app, ui, outcome);
    }
}

impl Pass {
    /// Whether what is dropped in `ui` now is taken: the body also runs to be measured, and a disabled panel takes nothing.
    pub fn live(&self, ui: &Ui) -> bool {
        ui.is_enabled() && !self.measuring && !measure::active(ui.ctx())
    }

    fn of(app: &mut DesignApp, ui: &Ui, measuring: bool) -> Self {
        let lang = app.ui.language.clone();
        let conveyor = app.session.conveyor.iter().map(|collected| collected.0.clone()).collect();
        let front = Front::of(app, ui, measuring, &lang);
        Pass { lang, measuring, conveyor, front }
    }

    fn finish(self, app: &mut DesignApp, ui: &Ui, outcome: Outcome) {
        let ctx = ui.ctx();
        // A disabled panel takes no objects from the canvas either.
        let (panel, tabs) = if ui.is_enabled() { (ui.max_rect(), outcome.tabs) } else { (Rect::NOTHING, Vec::new()) };
        targets::remember(ctx, ui.layer_id(), panel, tabs);
        if let Some((front, draft)) = self.front.zip(outcome.front) {
            let list = front.list_id();
            let mut picked = draft.picked;
            if draft.picked_now && !picked.of(key(front.handle)).is_empty() {
                picked.forget_others();
            }
            app.ui.lists.library = picked;
            app.ui.library_tabs.of(front.handle).reveal = None;
            ctx.data_mut(|d| {
                d.insert_temp(area_memory(list), draft.area);
                d.insert_temp(menu_memory(list), draft.menu_open);
            });
            if draft.name_an_item {
                let mut names = front.names;
                names.arm(ctx, list);
                names.keep(ctx);
            }
            let wanted = front.wanted.into_inner();
            app.ui.library_tabs.pictures.make(&mut app.session, ctx, front.handle, &wanted);
        }
        targets::outline(app, ui);
        if outcome.clear_conveyor {
            let _ = app.run("conveyor.clear", serde_json::json!({}));
        }
        if let Some(library) = outcome.activate
            && let Err(e) = app.run("library.activate", serde_json::json!({"library": library}))
        {
            run::fail(app, e);
        }
        if let Some(chosen) = outcome.run {
            run::run(app, ctx, chosen);
        }
    }
}

fn caption(ui: &mut Ui, text: String) {
    Text::new(text).role(TypeRole::Caption).shade(Shade::Muted).sizing(Sizing::FillWidth).show(ui);
}

fn body(app: &DesignApp, pass: &Pass, ui: &mut Ui) -> Outcome {
    let lang = pass.lang.as_str();
    let mut out = Outcome { clear_conveyor: super::conveyor_section(ui, &pass.conveyor, lang), ..Outcome::default() };
    Divider::horizontal().show(ui);
    let library = pass.front.as_ref().and_then(|front| Some((front, app.session.libraries.get(front.handle)?)));
    let Some((front, library)) = library else {
        caption(ui, tr(lang, "No library open.").to_owned());
        Row::new().id_salt("library_files").show(ui, |ui, _| {
            for (id, label, run) in [("library_new", "New Library…", Run::New), ("library_open", "Open Library…", Run::Open)] {
                if Button::new(tr(lang, label).to_owned()).id_salt(id).show(ui).clicked() {
                    out.run = Some(run);
                }
            }
        });
        return out;
    };
    tabs(app, pass, ui, front, &mut out);
    if front.filtered {
        subset_line(ui, front, library, lang, &mut out);
    }
    let mut draft = front.draft.clone();
    let chosen = if front.shown.places.is_empty() {
        let empty = if front.filtered { "No items match." } else { "The library is empty. Select objects, then choose New Library Item." };
        Text::new(tr(lang, empty).to_owned()).role(TypeRole::Body).shade(Shade::Muted).sizing(Sizing::FillWidth).show(ui);
        None
    } else {
        items::show(app, pass, ui, front, library, &mut draft)
    };
    out.run = out.run.take().or(chosen);
    let picked = draft.picked.of(key(front.handle)).keys().to_vec();
    status_line(app, pass, ui, front, library, picked.len());
    let actions = Actions::of(app, library, &picked, front.element);
    footer(pass, ui, front, &actions, picked.last(), &mut out);
    out.front = Some(draft);
    out
}

/// The tabs of the open libraries. Items dropped on one go into its library.
fn tabs(app: &DesignApp, pass: &Pass, ui: &mut Ui, front: &Front, out: &mut Outcome) {
    let lang = pass.lang.as_str();
    let open: Vec<(u32, String, String)> = app.session.libraries.iter().map(|library| named(library, lang)).collect();
    let source = craft_behavior::keyed(&open, |(handle, ..)| *handle);
    let shown = TabStrip::new(tr(lang, "Open Libraries").to_owned())
        .id_salt("library_tabs")
        .kind(TabKind::Text)
        .shown(front.handle)
        .natural_height(true)
        .show_items(ui, &source, &mut |handle, _| {
            let (name, path) = open.iter().find(|(open, ..)| open == handle).map(|(_, name, path)| (name.clone(), path.clone())).unwrap_or_default();
            Tab::new(name).tooltip(path)
        });
    for event in shown.response.events {
        if let CollectionEvent::Selection { change: craft_behavior::SelectionChange::Set(keys), .. } = event {
            out.activate = keys.last().copied();
        }
    }
    out.activate = shown.picked.or(out.activate).filter(|handle| *handle != front.handle);
    if pass.live(ui) {
        for (to, rect) in &shown.tab_rects {
            let Some(library) = app.session.libraries.get(*to) else { continue };
            let zone = DropZone::new(ui.layer_id(), *rect);
            let target = targets::OnTab { app, library, rect: *rect, moves: drag::drop_modifiers(ui.ctx()).alt };
            if let Some(chosen) = zone_target::<LibraryDrag, _>(ui, Id::unique(("library_tab_drop", *to)), zone, &target) {
                out.run = Some(chosen);
            }
        }
    }
    out.tabs = shown.tab_rects;
}

/// A tab: the handle of its library, what it is called and the tooltip.
fn named(library: &Library, lang: &str) -> (u32, String, String) {
    let name = library.name();
    let label = if library.read_only { tr(lang, "{name} (Read only)").replace("{name}", &name) } else { name };
    let tip = library.path.clone().unwrap_or_else(|| tr(lang, "This library isn't in a file").to_owned());
    (library.handle, label, tip)
}

/// How many items the subset has, and the way back to all of them.
fn subset_line(ui: &mut Ui, front: &Front, library: &Library, lang: &str, out: &mut Outcome) {
    let text = tr(lang, "{n} of {m} items").replace("{n}", &front.shown.places.len().to_string()).replace("{m}", &library.items.len().to_string());
    Row::new().id_salt("library_subset").fill_width().show(ui, |ui, _| {
        Text::new(text.clone()).role(TypeRole::Caption).sizing(Sizing::FillWidth).show(ui);
        let button = Button::new(tr(lang, "Show All").to_owned()).id_salt("library_show_all").size(craft_theme::ControlSize::Sm);
        if button.show(ui).clicked() {
            out.run = Some(Run::ShowAll);
        }
    });
}

/// The line under the items: what a drag over the panel would do, else how many items are selected.
fn status_line(app: &DesignApp, pass: &Pass, ui: &mut Ui, front: &Front, library: &Library, picked: usize) {
    let lang = pass.lang.as_str();
    let text = targets::hint(app, ui.ctx(), lang).unwrap_or_else(|| {
        if picked > 0 {
            return tr(lang, "{n} selected").replace("{n}", &picked.to_string());
        }
        super::counted(lang, front.shown.places.len(), "1 item", "{n} items")
    });
    let text = if library.read_only { format!("{text} · {}", super::read_only(&library.name(), lang)) } else { text };
    caption(ui, text);
}

/// The buttons under the items. The last one also takes dragged items.
fn footer(pass: &Pass, ui: &mut Ui, front: &Front, actions: &Actions<'_>, lead: Option<&String>, out: &mut Outcome) {
    Row::new().id_salt("library_footer").show(ui, |ui, _| {
        for (entry, icon) in actions.footer() {
            let explanation = entry.explanation();
            let tip = explanation.iter().fold(entry.label.clone(), |tip, text| format!("{tip}\n{text}"));
            // The library and the item are in the id: a held press can't end on another item's button.
            let mut button = IconButton::new(IconSpec::svg(crate::icons::id(icon)))
                .id_salt(("library_footer", front.handle, lead.cloned(), entry.id))
                .size(craft_theme::ControlSize::Sm)
                .label(entry.label.clone())
                .tooltip(TooltipSpec::new(tip.clone()).disabled_text(tip))
                .enabled(entry.run.is_ok());
            if let Some(text) = explanation {
                button = button.description(text);
            }
            let shown = button.show(ui);
            if shown.clicked() {
                out.run = entry.run.clone().ok();
            }
            if entry.id == "delete" && pass.live(ui) {
                let rect = shown.response.rect;
                let target = targets::OnDelete { library: front.handle, rect, lang: &pass.lang };
                let zone = DropZone::new(ui.layer_id(), rect);
                if let Some(chosen) = zone_target::<LibraryDrag, _>(ui, Id::unique("library_delete_drop"), zone, &target) {
                    out.run = Some(chosen);
                }
            }
        }
    });
}
