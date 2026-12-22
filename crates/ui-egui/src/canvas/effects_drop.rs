//! An fx badge dragged from the Effects panel onto an object in the document window copies the dragged level's effects to
//! the same level of that object, which keeps its opacity and blend mode. One command, so one undo step.

use std::any::Any;
use std::sync::Arc;

use craft_ui_widgets::contract::DropOperation;
use craft_ui_widgets::runtime::drag::{DropMark, DropTarget, DropZone, zone_target};
use craft_ui_widgets::runtime::env::Label;
use designcraft_doc::{ItemId, Level};
use egui::{Pos2, Rect};

use super::Xf;
use crate::DesignApp;
use crate::panels::layers::item_label;
use crate::panels::properties::effects_drag::{FxDrag, Refused, nothing_to_copy, say_refusal};
use crate::panels::properties::effects_menu;

/// How far from an object, in screen pixels, a drop still lands on it, as a click there selects it.
const REACH_PX: f64 = 4.0;

/// A refusal with nothing to tell.
const SILENT: Option<String> = None;

/// Where a dropped badge lands.
struct Landing {
    level: Level,
    from: ItemId,
    to: ItemId,
    /// The object's name, as the Layers panel shows it.
    name: String,
    /// The object's box on screen, which the drop outlines.
    mark: Rect,
}

/// The canvas as a target: `rect` is the view rect it maps through, `area` the part of the screen it shows (see
/// [`super::swatch_drop::landing`]).
struct EffectsTarget<'a> {
    app: &'a DesignApp,
    rect: Rect,
    area: Rect,
}

impl EffectsTarget<'_> {
    fn tr(&self, s: &str) -> String {
        crate::i18n::tr(&self.app.ui.language, s).to_owned()
    }

    /// Where `drag` let go at `at` lands. An error carries what to tell the user; over no object, over the effects' own
    /// one and in another document there is nothing to say.
    fn landing(&self, drag: &FxDrag, at: Pos2) -> Result<Landing, Option<String>> {
        let st = self.app.session.active().filter(|st| st.identity_epoch == drag.doc).ok_or(SILENT)?;
        let v = self.app.view().filter(|_| self.area.contains(at)).ok_or(SILENT)?;
        let (doc, layout, xf) = (&st.doc, st.canvas_layout(), Xf::new(self.rect, v));
        let tol = REACH_PX / v.zoom.max(1e-6);
        let (spread, p) = layout.spread_containing(xf.to_canvas(at), tol).ok_or(SILENT)?;
        // The object a click selects: a group as a whole, nothing on a hidden or locked layer.
        let id = doc.pick_stack(spread, p, tol, &st.selection.items).next().ok_or(SILENT)?;
        let it = doc.item(id).ok_or(SILENT)?;
        let mut own = false;
        it.walk(&mut |member| own |= member.id == drag.source);
        if own {
            return Err(SILENT);
        }
        let [level] = drag.levels[..] else {
            return Err(Some(self.tr("Drag one level at a time to another object.")));
        };
        let from = doc.item(drag.source).ok_or(SILENT)?;
        if !effects_menu::has_effects(from, level) {
            return Err(Some(nothing_to_copy(self.app, level, from.is_group())));
        }
        let name = item_label(doc, it);
        if it.transparency(level).is_none() {
            let why = self.tr("{object} has no {level} level.");
            return Err(Some(why.replace("{level}", &effects_menu::level_name(self.app, level, false)).replace("{object}", &name)));
        }
        if it.locked {
            return Err(Some(self.tr("{object} is locked.").replace("{object}", &name)));
        }
        let shown = layout.xf(spread) * it.xf;
        let mark = xf.rect(it.path.transformed(shown).bounds().unwrap_or(designcraft_geom::Rect::ZERO)).intersect(self.area);
        Ok(Landing { level, from: drag.source, to: id, name, mark })
    }
}

impl DropTarget<FxDrag> for EffectsTarget<'_> {
    type Drop = Landing;

    fn accept(&self, payload: &FxDrag, at: Pos2, _: DropOperation) -> Option<Landing> {
        self.landing(payload, at).ok()
    }

    fn mark(&self, drop: &Landing) -> DropMark {
        DropMark::Into(drop.mark)
    }

    fn mark_node(&self, drop: &Landing) -> Option<(Arc<str>, Label)> {
        let name = self.tr("Copy effects to {level}").replace("{level}", &drop.name);
        Some((format!("canvas-effects-drop-{}", drop.to.0).into(), Label::from(name)))
    }

    fn refusal(&self, payload: &FxDrag, at: Pos2) -> Option<Arc<dyn Any + Send + Sync>> {
        let why = self.landing(payload, at).err().flatten()?;
        Some(Arc::new(Refused(why)))
    }
}

/// Takes an fx badge dropped on the canvas this pass: `rect` is the view rect, `area` the screen area the canvas shows.
pub(crate) fn take(app: &mut DesignApp, ui: &egui::Ui, rect: Rect, area: Rect) {
    let owner = egui::Id::unique(("canvas effects drop", app.pane));
    let zone = DropZone::new(ui.layer_id(), area);
    let dropped = zone_target::<FxDrag, _>(ui, owner, zone, &EffectsTarget { app, rect, area });
    say_refusal(app, ui);
    if let Some(Landing { level, from, to, name, .. }) = dropped {
        // A refusal is on the status line.
        let _ = effects_menu::copy_to_objects(app, from, level, &[to], &name);
    }
}
