//! Items dragged from the Library panel onto the canvas: their outline follows the pointer, in its middle, and a release
//! places them there, on a page or on the pasteboard, in one undo step.

use std::sync::Arc;

use craft_ui_widgets::contract::DropOperation;
use craft_ui_widgets::runtime::drag::{self, DropMark, DropTarget, DropZone, zone_target};
use craft_ui_widgets::runtime::env::Label;
use designcraft_doc::SpreadRef;
use designcraft_geom::Point;
use egui::{Pos2, Rect, vec2};
use serde_json::json;

use super::Xf;
use crate::DesignApp;
use crate::panels::library::{LibraryDrag, run};

/// The canvas as a target of library items.
struct Canvas<'a> {
    app: &'a DesignApp,
    rect: Rect,
    area: Rect,
    /// The size of what is dragged, in points.
    size: (f64, f64),
}

/// Where dragged items go: the spread, the middle of them on it and their outline on the screen.
struct Landing {
    spread: SpreadRef,
    at: Point,
    outline: Rect,
}

impl DropTarget<LibraryDrag> for Canvas<'_> {
    type Drop = (LibraryDrag, Landing);

    fn accept(&self, drag: &LibraryDrag, at: Pos2, _: DropOperation) -> Option<Self::Drop> {
        if !self.area.contains(at) {
            return None;
        }
        let view = self.app.view()?;
        let xf = Xf::new(self.rect, view);
        let (spread, point) = self.app.session.active()?.canvas_layout().spread_at(xf.to_canvas(at))?;
        let (width, height) = ((self.size.0 * view.zoom) as f32, (self.size.1 * view.zoom) as f32);
        let size = if view.rotation.is_multiple_of(2) { vec2(width, height) } else { vec2(height, width) };
        // A line has no height, but its outline must be seen.
        let outline = Rect::from_center_size(at, size.max(vec2(4.0, 4.0))).intersect(self.area);
        Some((drag.clone(), Landing { spread, at: point, outline }))
    }

    fn mark(&self, (_, landing): &Self::Drop) -> DropMark {
        DropMark::Into(landing.outline)
    }

    fn mark_node(&self, _: &Self::Drop) -> Option<(Arc<str>, Label)> {
        Some(("canvas-library-drop".into(), Label::from(crate::i18n::tr(&self.app.ui.language, "Place Item(s)").to_owned())))
    }
}

/// The size of the items of `drag`, asked of the engine once for each drag. `None` when one can't be read.
fn size(app: &mut DesignApp, drag: &LibraryDrag) -> Option<(f64, f64)> {
    if let Some((_, size)) = app.ui.library_tabs.carried.as_ref().filter(|(carried, _)| carried == drag) {
        return *size;
    }
    let bounds = app.session.execute("library.bounds", &json!({"library": drag.library, "items": drag.items}));
    let size = bounds.ok().and_then(|bounds| Some((bounds["width"].as_f64()?, bounds["height"].as_f64()?)));
    app.ui.library_tabs.carried = Some((drag.clone(), size));
    size
}

/// Takes library items dropped on the canvas this pass: `rect` is the view rect, `area` the screen area it shows.
pub(super) fn take(app: &mut DesignApp, ui: &egui::Ui, rect: Rect, area: Rect) {
    let Some(drag) = drag::active::<LibraryDrag>(ui.ctx()) else {
        app.ui.library_tabs.carried = None;
        return;
    };
    let Some(size) = size(app, &drag) else { return };
    let owner = egui::Id::unique(("canvas library drop", app.pane));
    let zone = DropZone::new(ui.layer_id(), area);
    let target = Canvas { app, rect, area, size };
    let Some((drag, landing)) = zone_target::<LibraryDrag, _>(ui, owner, zone, &target) else { return };
    run::place_dropped(app, &drag, &json!(landing.spread), (landing.at.x, landing.at.y), size);
}
