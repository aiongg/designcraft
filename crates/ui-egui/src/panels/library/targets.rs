//! Where things are dropped in the Library panel: items on a tab, which copies or moves them, and on the Delete button, and
//! objects of the canvas on the panel or a tab, which adds them. Each says in words what a release would do.

use craft_ui_widgets::contract::DropOperation;
use craft_ui_widgets::runtime::drag::{self, DropMark, DropTarget};
use craft_ui_widgets::runtime::env::Label;
use designcraft_engine::cmd::library::Library;
use egui::{Id, LayerId, Pos2, Rect, Ui};
use std::sync::Arc;

use super::LibraryDrag;
use super::run::Run;
use crate::DesignApp;
use crate::i18n::tr;

/// The tab of `library` for dragged items.
pub(super) struct OnTab<'a> {
    pub app: &'a DesignApp,
    pub library: &'a Library,
    pub rect: Rect,
    /// Alt (Option) is held: the items move instead of being copied.
    pub moves: bool,
}

impl OnTab<'_> {
    fn text(&self, lang: &str) -> String {
        tr(lang, if self.moves { "Move to {name}" } else { "Copy to {name}" }).replace("{name}", &self.library.name())
    }

    /// Why the items of `drag` can't go there.
    fn refused(&self, drag: &LibraryDrag, lang: &str) -> Option<String> {
        if self.library.read_only {
            return Some(super::read_only(&self.library.name(), lang));
        }
        let from = self.app.session.libraries.get(drag.library)?;
        (self.moves && from.read_only).then(|| super::read_only(&from.name(), lang))
    }
}

impl DropTarget<LibraryDrag> for OnTab<'_> {
    type Drop = Run;

    fn accept(&self, drag: &LibraryDrag, _: Pos2, _: DropOperation) -> Option<Run> {
        if drag.library == self.library.handle || self.refused(drag, "en").is_some() {
            return None;
        }
        Some(Run::Copy { from: drag.library, to: self.library.handle, items: drag.items.clone(), moves: self.moves })
    }

    fn mark(&self, _: &Run) -> DropMark {
        DropMark::Into(self.rect)
    }

    fn mark_node(&self, _: &Run) -> Option<(Arc<str>, Label)> {
        Some((format!("library-tab-drop-{}", self.library.handle).into(), Label::from(self.text(&self.app.ui.language))))
    }
}

/// The Delete button for items of the library in front.
pub(super) struct OnDelete<'a> {
    pub library: u32,
    pub rect: Rect,
    pub lang: &'a str,
}

impl DropTarget<LibraryDrag> for OnDelete<'_> {
    type Drop = Run;

    fn accept(&self, drag: &LibraryDrag, _: Pos2, _: DropOperation) -> Option<Run> {
        (drag.library == self.library).then(|| Run::Delete(drag.items.clone()))
    }

    fn mark(&self, _: &Run) -> DropMark {
        DropMark::Into(self.rect)
    }

    fn mark_node(&self, _: &Run) -> Option<(Arc<str>, Label)> {
        Some(("library-delete-drop".into(), Label::from(tr(self.lang, "Delete Library Item").to_owned())))
    }
}

/// Where the panel was drawn last.
#[derive(Clone)]
struct Drawn {
    layer: LayerId,
    panel: Rect,
    tabs: Vec<(u32, Rect)>,
}

fn drawn_memory() -> Id {
    Id::unique("library_panel_drawn")
}

pub(super) fn remember(ctx: &egui::Context, layer: LayerId, panel: Rect, tabs: Vec<(u32, Rect)>) {
    ctx.data_mut(|d| d.insert_temp(drawn_memory(), Drawn { layer, panel, tabs }));
}

fn drawn(app: &DesignApp, ctx: &egui::Context) -> Option<Drawn> {
    if app.ui.hidden_panels != 0 || !crate::panel_docking::showing(app, "library") {
        return None;
    }
    ctx.data(|d| d.get_temp::<Drawn>(drawn_memory()))
}

/// The library that objects of the canvas go into when they are let go at `at`: that of the tab there, else the one in
/// front, with the area it covers. `None` off the panel.
fn library_at(app: &DesignApp, ctx: &egui::Context, at: Pos2) -> Option<(u32, Rect)> {
    let drawn = drawn(app, ctx)?;
    if !drawn.panel.contains(at) || ctx.layer_id_at(at) != Some(drawn.layer) {
        return None;
    }
    let front = app.session.libraries.front()?.handle;
    let tab = drawn.tabs.into_iter().find(|(_, tab)| tab.contains(at));
    Some(tab.unwrap_or((front, drawn.panel)))
}

/// [`library_at`] for objects being moved now with a selection tool.
fn moved_over(app: &DesignApp, ctx: &egui::Context) -> Option<(u32, Rect)> {
    let at = ctx.input(|i| i.pointer.latest_pos())?;
    if !crate::canvas::moving_objects(app) { None } else { library_at(app, ctx, at) }
}

/// Outlines where moved objects would be added.
pub(super) fn outline(app: &DesignApp, ui: &Ui) {
    if let Some((_, area)) = moved_over(app, ui.ctx()).filter(|(library, _)| writable(app, *library)) {
        let accent = crate::theme::Tokens::get(ui.ctx()).accent;
        ui.painter().rect_stroke(area.shrink(1.0), 2.0, egui::Stroke::new(2.0, accent), egui::StrokeKind::Inside);
    }
}

fn writable(app: &DesignApp, library: u32) -> bool {
    app.session.libraries.get(library).is_some_and(|library| !library.read_only)
}

/// What a release over the panel would do with what is dragged now, or why nothing.
pub(super) fn hint(app: &DesignApp, ctx: &egui::Context, lang: &str) -> Option<String> {
    if let Some((library, _)) = moved_over(app, ctx) {
        let library = app.session.libraries.get(library)?;
        return Some(if library.read_only {
            super::read_only(&library.name(), lang)
        } else {
            tr(lang, "Add to {library}").replace("{library}", &library.name())
        });
    }
    let (drag, at) = drag::dragging::<LibraryDrag>(ctx)?;
    let (to, rect) = drawn(app, ctx)?.tabs.into_iter().find(|(_, tab)| tab.contains(at))?;
    let tab = OnTab { app, library: app.session.libraries.get(to)?, rect, moves: drag::drop_modifiers(ctx).alt };
    if to == drag.library {
        return None;
    }
    Some(tab.refused(&drag, lang).unwrap_or_else(|| tab.text(lang)))
}

/// Takes the objects a selection tool was moving when they are let go at `at` over the panel: they go back to where they
/// were and are added to the library. Answers whether it did, so the press is over for the canvas.
pub(crate) fn add_moved(app: &mut DesignApp, ctx: &egui::Context, at: Pos2) -> bool {
    if !crate::canvas::moving_objects(app) {
        return false;
    }
    let Some((library, _)) = library_at(app, ctx, at) else { return false };
    app.session.abandon_gesture();
    let ask = ctx.input(|i| i.modifiers.alt);
    if let Err(e) = super::run::add_selection(app, library, ask) {
        super::run::fail(app, e);
    }
    ctx.request_repaint();
    true
}
