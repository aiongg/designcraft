//! A colour dragged onto an object of the page colours that object, as in InDesign: let go over its edge and the colour
//! becomes its stroke, anywhere else inside it its fill. One command, so one undo step. A drop over no object changes
//! nothing, a locked one refuses it, and the selection stays as it was. The engine's `paint_target` picks the object.

use std::sync::Arc;

use craft_ui_widgets::contract::DropOperation;
use craft_ui_widgets::runtime::drag::{DropMark, DropTarget, DropZone, dragging, ended_with, zone_target};
use craft_ui_widgets::runtime::env::Label;
use designcraft_doc::{AnchoredSel, ItemId, SpreadRef};
use designcraft_engine::paint_target::{EDGE_PX, PaintHit, PaintProbe, paint_target};
use egui::{Pos2, Rect};
use serde_json::json;

use super::{ScreenMode, Xf};
use crate::DesignApp;
use crate::i18n::tr;
use crate::widgets::color_drag::{ColorDrag, refuse_foreign};

/// Where a colour dropped at a canvas point lands: the object, and whether on its stroke.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Landing {
    pub id: ItemId,
    /// The object anchored in text that `id` is or belongs to.
    pub anchored: Option<AnchoredSel>,
    pub stroke: bool,
    /// The object's box on screen, which the drop outlines.
    pub mark: Rect,
}

/// What is under screen point `at`, and the spread it is on; `None` off the canvas and its spreads.
fn hit(app: &DesignApp, rect: Rect, area: Rect, at: Pos2) -> Option<(PaintHit, SpreadRef)> {
    if !area.contains(at) {
        return None;
    }
    let v = app.view()?;
    let st = app.session.active()?;
    let tol = EDGE_PX / v.zoom.max(1e-6);
    let (spread, at) = st.canvas_layout().spread_containing(Xf::new(rect, v).to_canvas(at), tol)?;
    // Preview, Bleed and Slug draw only what prints.
    let probe = PaintProbe { spread, at, tol, printing: app.ui.screen_mode != ScreenMode::Normal };
    Some((paint_target(&st.doc, &app.session.cache, probe), spread))
}

/// Where a colour let go at screen point `at` over the canvas lands; `None` over no object or a locked one. `rect` is the
/// view rect the canvas maps through, `area` the part of the screen it shows: `rect` is `area` with its sides swapped
/// for a quarter turn of the view, and the same as it otherwise.
pub(crate) fn landing(app: &DesignApp, rect: Rect, area: Rect, at: Pos2) -> Option<Landing> {
    let (PaintHit::Target(target), spread) = hit(app, rect, area, at)? else { return None };
    let xf = Xf::new(rect, app.view()?);
    let st = app.session.active()?;
    let it = match target.anchored {
        Some(a) => a.object(&st.doc)?.item.descendant(target.id)?,
        None => st.doc.item(target.id).or_else(|| st.doc.anchored_item(target.id))?,
    };
    // The box of the object's path as the screen shows it, kept to the canvas: the mark is painted above every panel.
    let path = it.path.transformed(st.canvas_layout().xf(spread) * target.to_spread);
    let mark = xf.rect(path.bounds().unwrap_or(designcraft_geom::Rect::ZERO)).intersect(area);
    Some(Landing { id: target.id, anchored: target.anchored, stroke: target.stroke, mark })
}

/// The canvas as a target of colour drags.
struct CanvasTarget<'a> {
    app: &'a DesignApp,
    rect: Rect,
    area: Rect,
    /// The interface language, for the mark's name.
    lang: &'a str,
}

/// What a drop changes, as the mark is named and the status line says.
fn drop_name(lang: &str, stroke: bool) -> &'static str {
    tr(lang, if stroke { "Drop: stroke" } else { "Drop: fill" })
}

impl DropTarget<ColorDrag> for CanvasTarget<'_> {
    type Drop = (ColorDrag, Landing);

    fn accept(&self, payload: &ColorDrag, at: Pos2, _: DropOperation) -> Option<Self::Drop> {
        if is_foreign(self.app, payload) {
            return None;
        }
        landing(self.app, self.rect, self.area, at).map(|landing| (payload.clone(), landing))
    }

    fn mark(&self, drop: &Self::Drop) -> DropMark {
        DropMark::Into(drop.1.mark)
    }

    /// The mark as a read-only node: which object the drop would colour, and whether its fill or its stroke.
    fn mark_node(&self, drop: &Self::Drop) -> Option<(Arc<str>, Label)> {
        let what = if drop.1.stroke { "stroke" } else { "fill" };
        Some((format!("canvas-swatch-drop-{}-{what}", drop.1.id.0).into(), Label::from(drop_name(self.lang, drop.1.stroke).to_owned())))
    }
}

/// Takes a colour dropped on the canvas this pass and applies it to the object under it: `rect` is the view rect, `area`
/// the screen area the canvas shows.
pub(crate) fn take(app: &mut DesignApp, ui: &egui::Ui, rect: Rect, area: Rect) {
    let owner = egui::Id::unique(("canvas swatch drop", app.pane));
    let zone = DropZone::new(ui.layer_id(), area);
    let lang = app.ui.language.clone();
    crate::widgets::color_drag::paint_chip_at_pointer(app, ui.ctx());
    say_target(app, ui, owner, rect, area);
    refuse(app, ui, rect, area);
    let Some((drag, at)) = zone_target::<ColorDrag, _>(ui, owner, zone, &CanvasTarget { app, rect, area, lang: &lang }) else { return };
    let to = designcraft_engine::cmd::paint::target_ref(at.id, at.anchored);
    let slot = if at.stroke { "stroke" } else { "fill" };
    match app.run("object.applyPaint", json!({"to": to, "slot": slot, "paint": drag.to_param()})) {
        // The colour or gradient applied last, for Apply Color and Apply Gradient.
        Ok(r) => {
            if let Some(name) = r["swatch"].as_str() {
                crate::panels::remember_swatch(app, name);
            }
        }
        Err(e) => app.status_announced(e),
    }
}

/// Whether `drag` carries swatches of a document that isn't the one the canvas shows.
fn is_foreign(app: &DesignApp, drag: &ColorDrag) -> bool {
    drag.is_foreign_to(app.session.active().map(|st| (st.uid, st.identity_epoch)))
}

/// Whether no floating panel or dialog covers the canvas at `at`.
fn on_canvas(ui: &egui::Ui, at: Pos2) -> bool {
    ui.ctx().layer_id_at(at).is_none_or(|layer| layer == ui.layer_id())
}

/// While a colour is dragged over the canvas, the status line and the live region name each object it comes over and what
/// a drop there changes. The line is emptied once the drag leaves, unless something else was written there since.
fn say_target(app: &mut DesignApp, ui: &egui::Ui, owner: egui::Id, rect: Rect, area: Rect) {
    type Said = Option<(ItemId, bool, String)>;
    let key = owner.with("said");
    let drag = dragging::<ColorDrag>(ui.ctx());
    if drag.is_some() && ui.input(|i| i.pointer.any_released()) {
        // `refuse` reads the end of the drag in the next frame.
        ui.ctx().request_repaint();
    }
    let over = drag.filter(|(drag, at)| !is_foreign(app, drag) && on_canvas(ui, *at)).and_then(|(_, at)| landing(app, rect, area, at));
    let was: Said = ui.data(|d| d.get_temp::<Said>(key)).flatten();
    if over.map(|l| (l.id, l.stroke)) == was.as_ref().map(|(id, stroke, _)| (*id, *stroke)) {
        return;
    }
    let now: Said = over.map(|l| {
        let name = app.session.active().and_then(|st| {
            let it = st.doc.item(l.id).or_else(|| st.doc.anchored_item(l.id))?;
            Some(crate::panels::layers::item_label(&st.doc, it))
        });
        let what = drop_name(&app.ui.language, l.stroke);
        let text = match name {
            Some(name) => tr(&app.ui.language, "{drop} of {object}").replace("{drop}", what).replace("{object}", &crate::rtl::isolate(&name)),
            None => what.to_owned(),
        };
        (l.id, l.stroke, text)
    });
    match (&now, was) {
        (Some((_, _, text)), _) => app.status_announced(text.clone()),
        (None, Some((_, _, text))) if app.ui.status == text => app.ui.status.clear(),
        _ => {}
    }
    ui.data_mut(|d| d.insert_temp(key, now));
}

/// A colour let go over a locked object, or swatches of another document let go over the canvas, in the last frame:
/// nothing took them, and the status line says why.
fn refuse(app: &mut DesignApp, ui: &egui::Ui, rect: Rect, area: Rect) {
    let Some(end) = ended_with::<ColorDrag>(ui.ctx(), ui.layer_id()).filter(|end| end.op.is_none()) else { return };
    if !area.contains(end.at) || !on_canvas(ui, end.at) || refuse_foreign(app, &end.payload) {
        return;
    }
    if matches!(hit(app, rect, area, end.at), Some((PaintHit::Locked(_), _))) {
        let text = tr(&app.ui.language, "That object is locked").to_owned();
        app.status_announced(text);
    }
}
