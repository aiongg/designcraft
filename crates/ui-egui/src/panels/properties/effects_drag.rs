//! Dragging the fx badge of an Effects panel row: onto Remove Effects it clears the levels dragged, onto another level
//! of the object it moves the effects there (with Alt, Option on macOS, it copies them), and onto another object in the
//! document window (`canvas::effects_drop`) it copies them to the same level. Each drop is one command, so one undo step.
//! The level rows' context menu and the panel's menu do the same without a drag (`effects_menu`).

use std::any::Any;
use std::sync::Arc;

use craft_ui_widgets::contract::DropOperation;
use craft_ui_widgets::runtime::drag::{self, DropMark, DropTarget, DropZone, zone_target};
use craft_ui_widgets::runtime::env::Label;
use designcraft_doc::{ItemId, Level};
use egui::{Pos2, Rect, Ui};

use super::effects_menu::{self, Scene, level_name};
use crate::DesignApp;

/// The levels whose fx badge is dragged.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct FxDrag {
    /// The document, by its `identity_epoch`.
    pub(crate) doc: u64,
    /// The first selected object: the one the effects are copied or moved from.
    pub(crate) source: ItemId,
    pub(crate) levels: Vec<Level>,
}

impl FxDrag {
    /// The drag of `level`'s badge: with the row selected, every selected row that has a badge goes with it.
    pub(super) fn of(scene: &Scene, level: Level) -> FxDrag {
        let levels =
            if scene.levels.contains(&level) { scene.levels.iter().copied().filter(|l| scene.worn.contains(l)).collect() } else { vec![level] };
        FxDrag { doc: scene.doc, source: scene.source, levels }
    }

    /// Whether the drag's object is still the first one selected in the panel.
    fn is_from(&self, scene: &Scene) -> bool {
        self.doc == scene.doc && self.source == scene.source
    }
}

/// Why a target refused a drop, for the status line.
pub(crate) struct Refused(pub(crate) String);

/// Says why the drag that just ended was refused, if a target gave a reason.
pub(crate) fn say_refusal(app: &mut DesignApp, ui: &Ui) {
    if let Some(end) = drag::ended_with::<FxDrag>(ui.ctx(), ui.layer_id())
        && let Some(Refused(why)) = end.refused_by::<Refused>()
    {
        app.status_announced(why.clone());
    }
}

/// Why effects can't go anywhere from a `level` that has effects on other selected objects only; `group` when the first
/// one is a group.
pub(crate) fn nothing_to_copy(app: &DesignApp, level: Level, group: bool) -> String {
    crate::i18n::tr(&app.ui.language, "The first selected object has no effects on its {level} level.")
        .replace("{level}", &level_name(app, level, group))
}

/// Whether this run of the panel is the one drawn: a measuring run takes no drop, since its rects are elsewhere.
pub(super) fn is_drawn(ui: &Ui) -> bool {
    !ui.is_sizing_pass() && !craft_ui_widgets::runtime::measure::active(ui.ctx())
}

/// A level row as a target.
struct OnLevel<'a> {
    app: &'a DesignApp,
    scene: &'a Scene,
    level: Level,
    rect: Rect,
}

impl OnLevel<'_> {
    /// The level whose effects a drop brings here; why not, where the user can't see the reason.
    fn source_level(&self, payload: &FxDrag) -> Result<Level, Option<String>> {
        if !payload.is_from(self.scene) || !self.scene.editable || payload.levels == [self.level] {
            return Err(None);
        }
        let [from] = payload.levels[..] else {
            return Err(Some(crate::i18n::tr(&self.app.ui.language, "Drag one level at a time to another level.").to_owned()));
        };
        if self.scene.applied.contains(&from) { Ok(from) } else { Err(Some(nothing_to_copy(self.app, from, self.scene.group))) }
    }
}

impl DropTarget<FxDrag> for OnLevel<'_> {
    type Drop = Level;

    fn accept(&self, payload: &FxDrag, _: Pos2, _: DropOperation) -> Option<Level> {
        self.source_level(payload).ok()
    }

    fn mark(&self, _: &Level) -> DropMark {
        DropMark::Into(self.rect)
    }

    fn mark_node(&self, _: &Level) -> Option<(Arc<str>, Label)> {
        let name = crate::i18n::tr(&self.app.ui.language, "Drop target: {level} level");
        let name = name.replace("{level}", &level_name(self.app, self.level, self.scene.group));
        Some((format!("effects-drop-{}", self.level.id()).into(), Label::from(name)))
    }

    fn refusal(&self, payload: &FxDrag, _: Pos2) -> Option<Arc<dyn Any + Send + Sync>> {
        let why = self.source_level(payload).err().flatten()?;
        Some(Arc::new(Refused(why)))
    }
}

/// Takes a badge dropped on one of the level rows `rows` (each level and where its row shows), and says on the status
/// line, while it is held over one, what a drop there does.
pub(super) fn take_on_levels(app: &mut DesignApp, ui: &Ui, scene: &Scene, rows: &[(Level, Rect)]) {
    if !is_drawn(ui) {
        return;
    }
    // The modifiers of the release, which a drop delivered in a later pass keeps.
    let copies = drag::drop_modifiers(ui.ctx()).alt;
    let mut dropped = None;
    for (level, rect) in rows {
        let shown = rect.intersect(ui.clip_rect());
        if shown.is_positive() {
            let target = OnLevel { app, scene, level: *level, rect: *rect };
            let owner = ui.scope_id().with(("effects-level-drop", level.id()));
            if let Some(from) = zone_target::<FxDrag, _>(ui, owner, DropZone::new(ui.layer_id(), shown), &target) {
                dropped = Some((from, *level));
            }
        }
    }
    hover_status(app, ui, scene, rows, copies);
    if let Some((from, to)) = dropped {
        // A refusal is on the status line.
        let _ = effects_menu::transfer(app, scene, from, to, !copies);
    }
}

/// "Move effects to Fill" (or Copy) on the status line and aloud while a drop there would do that.
fn hover_status(app: &mut DesignApp, ui: &Ui, scene: &Scene, rows: &[(Level, Rect)], copies: bool) {
    let over = match drag::mark(ui.ctx()) {
        Some(DropMark::Into(mark)) if drag::active::<FxDrag>(ui.ctx()).is_some() => rows.iter().find(|(_, row)| row.contains(mark.center())),
        _ => None,
    };
    let text = over.map(|(level, _)| {
        let does = if copies { "Copy effects to {level}" } else { "Move effects to {level}" };
        crate::i18n::tr(&app.ui.language, does).replace("{level}", &level_name(app, *level, scene.group))
    });
    let said_id = egui::Id::unique("effects-drag-status");
    let said: Option<String> = ui.data(|d| d.get_temp(said_id));
    if said == text {
        return;
    }
    match text {
        Some(text) => {
            app.status_announced(text.clone());
            ui.data_mut(|d| d.insert_temp(said_id, text));
        }
        None => {
            if said.is_some_and(|said| said == app.ui.status) {
                app.status("");
            }
            ui.data_mut(|d| d.remove::<String>(said_id));
        }
    }
}

/// Remove Effects as a target.
struct OnRemove<'a> {
    scene: &'a Scene,
    rect: Rect,
    name: &'a str,
}

impl DropTarget<FxDrag> for OnRemove<'_> {
    type Drop = Vec<Level>;

    fn accept(&self, payload: &FxDrag, _: Pos2, _: DropOperation) -> Option<Vec<Level>> {
        (payload.is_from(self.scene) && self.scene.editable).then(|| payload.levels.clone())
    }

    fn mark(&self, _: &Vec<Level>) -> DropMark {
        DropMark::Into(self.rect)
    }

    fn mark_node(&self, _: &Vec<Level>) -> Option<(Arc<str>, Label)> {
        Some(("effects-drop-remove".into(), Label::from(self.name.to_owned())))
    }
}

/// Clears the levels of a badge dropped on the Remove Effects button at `rect`, which is named `name`.
pub(super) fn take_on_remove(app: &mut DesignApp, ui: &Ui, scene: &Scene, rect: Rect, name: &str) {
    let shown = rect.intersect(ui.clip_rect());
    if !shown.is_positive() || !is_drawn(ui) {
        return;
    }
    let owner = ui.scope_id().with("effects-remove-drop");
    let target = OnRemove { scene, rect, name };
    if let Some(levels) = zone_target::<FxDrag, _>(ui, owner, DropZone::new(ui.layer_id(), shown), &target) {
        // A refusal is on the status line.
        let _ = effects_menu::clear(app, scene.group, &levels);
    }
}

/// What the tests of the drag share: pointer events that take hold of a level row's badge and let it go.
#[cfg(test)]
pub(crate) mod drag_kit {
    use egui::accesskit::Role;
    use egui::{Event, Modifiers, PointerButton, Pos2, Rect, pos2, vec2};
    use egui_kittest::{
        Harness,
        kittest::{NodeT as _, Queryable as _},
    };

    use super::{FxDrag, drag};
    use crate::DesignApp;

    pub(crate) type Window = Harness<'static, DesignApp>;

    pub(crate) fn events(h: &mut Window, events: impl IntoIterator<Item = Event>) {
        let mut raw = std::mem::take(h.input_mut());
        raw.events.extend(events);
        let ctx = h.ctx.clone();
        h.state_mut().raw_input_hook(&ctx, &mut raw);
        *h.input_mut() = raw;
        h.step();
    }

    pub(crate) fn steps(h: &mut Window, count: usize) {
        for _ in 0..count {
            events(h, []);
        }
    }

    pub(crate) fn button(at: Pos2, pressed: bool, modifiers: Modifiers) -> Event {
        Event::PointerButton { pos: at, button: PointerButton::Primary, pressed, modifiers }
    }

    /// The name and place of the row whose name starts with `level` ("Stroke:").
    pub(crate) fn level_row(h: &Window, level: &str) -> (String, Rect) {
        h.query_all_by(|n| matches!(n.role(), Role::ListItem | Role::ListBoxOption) && n.label().is_some_and(|l| l.starts_with(level)))
            .next()
            .map(|n| (n.accesskit_node().label().unwrap_or_default(), n.rect()))
            .unwrap_or_else(|| panic!("a row for {level}"))
    }

    /// Presses the badge of `level`'s row and starts its drag; where it was pressed. A drag handle has no node, so this
    /// tries from the row's end, where the badge is.
    pub(crate) fn grab(h: &mut Window, level: &str) -> Pos2 {
        let row = level_row(h, level).1;
        for back in 1..=24_u8 {
            let at = pos2(row.right() - 3.0 * f32::from(back), row.center().y);
            events(h, [Event::PointerMoved(at)]);
            events(h, [button(at, true, Modifiers::NONE)]);
            for moved in [8.0, 16.0] {
                events(h, [Event::PointerMoved(at + vec2(0.0, moved))]);
            }
            if drag::active::<FxDrag>(&h.ctx).is_some() {
                return at;
            }
            events(h, [button(at + vec2(0.0, 16.0), false, Modifiers::NONE)]);
            steps(h, 2);
        }
        panic!("{level} has no badge to drag");
    }

    /// Moves the drag to `to` with `mods` held.
    pub(crate) fn hold_over(h: &mut Window, to: Pos2, mods: Modifiers) {
        events(h, [Event::ModifiersChanged(mods)]);
        for nudge in [6.0, 3.0, 0.0] {
            events(h, [Event::PointerMoved(to + vec2(nudge, 0.0))]);
        }
        steps(h, 2);
    }

    /// Drags the badge of `level`'s row to `to` and lets go there with `mods` held.
    pub(crate) fn drop_badge(h: &mut Window, level: &str, to: Pos2, mods: Modifiers) {
        grab(h, level);
        drop_held(h, to, mods);
    }

    /// Moves the drag to `to` and lets go there with `mods` held.
    pub(crate) fn drop_held(h: &mut Window, to: Pos2, mods: Modifiers) {
        hold_over(h, to, mods);
        events(h, [button(to, false, mods)]);
        events(h, [Event::ModifiersChanged(Modifiers::NONE)]);
        steps(h, 3);
    }
}
