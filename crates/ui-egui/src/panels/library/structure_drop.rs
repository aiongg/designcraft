//! Library items dropped on the Structure list of the Tags panel: an element that holds others takes them, the root too.

use std::sync::Arc;

use craft_ui_widgets::contract::{DropAt, DropKind, DropOperation, DropPlace, Props as _, Show as _, Sizing};
use craft_ui_widgets::display::{Shade, Text};
use craft_ui_widgets::runtime::drag::{self, DropMark, DropTarget, DropZone, zone_target};
use craft_ui_widgets::runtime::env::Label;
use craft_ui_widgets::runtime::measure;
use craft_ui_widgets::style::TypeRole;
use egui::{Pos2, Rect, Ui};

use super::LibraryDrag;
use crate::DesignApp;
use crate::i18n::tr;

/// Whether every item of `drag` can go into the structure of the active document.
fn has_elements(app: &DesignApp, drag: &LibraryDrag) -> bool {
    let library = app.session.libraries.get(drag.library);
    let item = |id: &String| library.and_then(|library| library.items.iter().find(|item| item.id == *id));
    app.session.active().is_some() && drag.items.iter().all(|id| item(id).is_some_and(|item| item.xml && item.problem.is_none()))
}

/// The drops the list takes. `holds` answers the element a row stands for when it can hold others.
pub(crate) fn on_element<'a, K>(app: &DesignApp, holds: impl Fn(&K) -> Option<u64> + 'a) -> DropKind<'a, K> {
    let fits = drag_fits(app);
    DropKind::new(DropPlace::Onto, move |_: &LibraryDrag, at: &DropAt<K>| fits && at.key().and_then(&holds).is_some())
}

/// Whether what is dragged now can go into the structure.
fn drag_fits(app: &DesignApp) -> bool {
    app.egui_ctx.as_ref().and_then(drag::active::<LibraryDrag>).is_some_and(|drag| has_elements(app, &drag))
}

/// The name of the root over the list.
struct OnRoot<'a> {
    app: &'a DesignApp,
    rect: Rect,
}

impl DropTarget<LibraryDrag> for OnRoot<'_> {
    type Drop = LibraryDrag;

    fn accept(&self, drag: &LibraryDrag, _: Pos2, _: DropOperation) -> Option<LibraryDrag> {
        has_elements(self.app, drag).then(|| drag.clone())
    }

    fn mark(&self, _: &LibraryDrag) -> DropMark {
        DropMark::Into(self.rect)
    }

    fn mark_node(&self, _: &LibraryDrag) -> Option<(Arc<str>, Label)> {
        Some(("structure-root-drop".into(), Label::from(tr(&self.app.ui.language, "Place into the root element").to_owned())))
    }
}

/// Takes items dropped on the root, whose name is at `rect`.
pub(crate) fn on_root(app: &DesignApp, ui: &Ui, rect: Rect) -> Option<LibraryDrag> {
    if ui.is_sizing_pass() || measure::active(ui.ctx()) {
        return None;
    }
    // The whole width of the panel, not only the name.
    let rect = Rect::from_x_y_ranges(ui.max_rect().x_range(), rect.y_range());
    zone_target::<LibraryDrag, _>(ui, egui::Id::unique("structure_root_drop"), DropZone::new(ui.layer_id(), rect), &OnRoot { app, rect })
}

/// Says in words, under the list at `rect`, whether the items dragged over it can go where the pointer is.
pub(crate) fn hint(app: &DesignApp, ui: &mut Ui, rect: Rect) {
    let Some((drag, at)) = drag::dragging::<LibraryDrag>(ui.ctx()) else { return };
    if !rect.contains(at) {
        return;
    }
    let text = if !has_elements(app, &drag) {
        "Can't drop here: the items have no XML tags"
    } else if drag::mark(ui.ctx()).is_some() {
        "Place into this element"
    } else {
        "Can't drop here: this element holds no others"
    };
    let text = tr(&app.ui.language, text).to_owned();
    Text::new(text).id_salt("tags_structure_drop").role(TypeRole::Caption).shade(Shade::Muted).sizing(Sizing::FillWidth).show(ui);
}
