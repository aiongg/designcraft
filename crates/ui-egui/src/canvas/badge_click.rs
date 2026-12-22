//! Clicks on the link badges the canvas draws: a Modified badge updates its graphic, a Missing one asks for the file to
//! relink to, and a Linked one shows the placement's row in the Links panel. Linked content has the same badges for the
//! state of its parent.
//!
//! The press belongs to the badge until its release, which acts where it lands on the same badge; elsewhere nothing
//! happens. Shift, Alt and Cmd/Ctrl change nothing about a badge click, except Alt while text is edited, where the press
//! is the Hand tool's as it is anywhere else on the canvas.

use std::sync::Arc;

use craft_ui_widgets::runtime::overlay::{OpenFilter, any_open, open_popups};
use designcraft_doc::{Document, ItemId, SpreadRef};
use egui::{Color32, Pos2, Rect};

use super::column_guides::{COLUMN_DRAG, ColumnDrag};
use super::frames::{LinkBadge, content_badges, link_statuses, slot_link_badges};
use super::guides::{GUIDE_DRAG, GuideDrag, over_handle};
use super::input::{
    context_menu_open, modal_open, press_count, primary_release_before_press, primary_release_pos, recent_primary_press, release_clicks,
};
use super::rulers::ZERO_POINT_DRAG;
use super::scroll::{mods, navigation_space};
use super::{CanvasLayout, Clicks, Cursor, DesignApp, ScreenMode, Xf, json};
use crate::content_links::update::Content;
use crate::i18n::tr;
use crate::panels::properties::LinkKey;

/// How far from a badge's centre (screen points) a press still hits it.
const HIT_RADIUS: f32 = 9.0;
/// The shortest top edge (screen points) whose badge takes clicks. On a shorter one the badge would leave too little of
/// the frame to select and move it by.
const LEAST_EDGE: f32 = 4.0 * HIT_RADIUS;

/// The placement a badge marks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Marked {
    /// The row of the Links panel it is about: a graphic, a linked object or a linked story.
    pub(super) link: LinkKey,
    pub(super) item: ItemId,
    /// The spread it shows on: a parent item shows on every spread its parent page is applied to.
    pub(super) slot: SpreadRef,
    /// The frame is large enough on screen for the badge to take clicks ([`takes_clicks`]).
    pub(super) clickable: bool,
}

/// Whether the badge of a frame whose top edge is `edge` screen points long takes clicks.
pub(super) fn takes_clicks(edge: f32) -> bool {
    edge >= LEAST_EDGE
}

/// A badge on the canvas.
#[derive(Clone, Copy, Debug)]
pub(super) struct Shown {
    /// The part of its spread's pasteboard in view, which cuts the badge off.
    pub(super) clip: Rect,
    pub(super) at: Pos2,
    pub(super) kind: LinkBadge,
    pub(super) color: Color32,
    pub(super) of: Marked,
}

/// The badge a press went down on.
#[derive(Clone, Copy, Debug)]
struct Hit {
    doc: u64,
    kind: LinkBadge,
    of: Marked,
}

/// A primary press the badges hold. `on` is `None` for the second and later presses of a double click, which do nothing.
#[derive(Clone, Copy, Debug)]
struct Press {
    on: Option<Hit>,
    clicks: Clicks,
}

/// The badges the canvas shows inside `clip`, in drawing order (the topmost last): none in the preview modes or with View ›
/// Extras › Show Link Badge off.
pub(super) fn shown(app: &mut DesignApp, ctx: &egui::Context, clip: Rect, doc: &Document, layout: &CanvasLayout, xf: &Xf) -> Vec<Shown> {
    let mut out = Vec::new();
    if !app.ui.link_badge || app.ui.screen_mode != ScreenMode::Normal {
        return out;
    }
    let status = link_statuses(app, ctx, doc);
    let content = content_badges(app, ctx);
    let mut badges = Vec::new();
    for slot in &layout.slots {
        let clip = xf.rect(slot.pasteboard).intersect(clip);
        if !clip.is_positive() {
            continue;
        }
        slot_link_badges(doc, slot, xf, &status, &content, &mut badges);
        out.extend(badges.drain(..).map(|(at, kind, color, of)| Shown { clip, at, kind, color, of }));
    }
    out
}

/// The topmost badge that takes clicks at screen point `p`.
fn at(badges: &[Shown], p: Pos2) -> Option<&Shown> {
    badges.iter().rev().find(|b| b.of.clickable && b.clip.contains(p) && (b.at - p).length() <= HIT_RADIUS)
}

/// The badge at screen point `p` of the active document, seen through `clip`.
fn hit(app: &mut DesignApp, ctx: &egui::Context, clip: Rect, xf: &Xf, p: Pos2) -> Option<Hit> {
    let st = app.session.active()?;
    let (uid, doc, layout) = (st.uid, Arc::clone(&st.doc), st.canvas_layout());
    let badges = shown(app, ctx, clip, &doc, &layout, xf);
    at(&badges, p).map(|b| Hit { doc: uid, kind: b.kind, of: b.of })
}

fn press_id(pane: u8) -> egui::Id {
    egui::Id::unique(("canvas_badge_press", pane))
}

/// The last click a badge took, to tell the second press of a double click.
fn clicks_id(pane: u8) -> egui::Id {
    egui::Id::unique(("canvas_badge_clicks", pane))
}

/// Whether a press at screen point `p` may go to a badge: not while the view is being moved, a gesture, a path or a
/// composition is unfinished, a place, text or table cursor is loaded, a menu, popup or dialog is open, or a handle of
/// the selection is there.
fn free(app: &mut DesignApp, ui: &egui::Ui, xf: &Xf, p: Pos2) -> bool {
    let ctx = ui.ctx();
    let pane = app.pane;
    let (alt, middle) = ui.input(|i| (i.modifiers.alt, i.pointer.middle_down()));
    let navigating = middle || navigation_space(app, ctx) || (alt && app.session.wants_text());
    let dragging = ui.data(|d| {
        d.get_temp::<bool>(egui::Id::unique(("canvas_pointer_down", pane))).unwrap_or(false)
            || d.get_temp::<bool>(egui::Id::unique(("canvas_alt_hand", pane))).unwrap_or(false)
            || d.get_temp::<GuideDrag>(egui::Id::unique(GUIDE_DRAG)).is_some()
            || d.get_temp::<ColumnDrag>(egui::Id::unique((COLUMN_DRAG, pane))).is_some()
            || d.get_temp::<Pos2>(egui::Id::unique((ZERO_POINT_DRAG, pane))).is_some()
    });
    // The place cursor by its tool: it can wait for a click with no graphic loaded.
    let tool = matches!(app.session.tool_id(), "hand" | "placeGun" | "contentCollector" | "contentPlacer")
        || app.session.tool_busy()
        || app.session.tool_composing()
        || app.ui.table_cursor.is_some()
        || app.session.active().is_some_and(|st| st.interaction.is_some());
    let covered = modal_open(app)
        || app.ui.about
        || context_menu_open(ctx)
        || !open_popups(ctx).is_empty()
        || any_open(ctx, OpenFilter::AnyModal)
        || egui::Popup::is_any_open(ctx);
    if navigating || dragging || tool || covered || over_handle(app, xf, p) {
        return false;
    }
    // The Selection tool holds the loaded text cursor itself; only the cursors it shows for it tell.
    let (m, vi) = (ui.input(|i| mods(i, false)), app.view_info());
    !matches!(app.session.cursor(xf.to_canvas(p), m, vi), Cursor::LoadedText | Cursor::ThreadLink | Cursor::Unthread | Cursor::NotAllowed)
}

/// Routes this pass's primary button to the badges, seen through `view`. True while a badge holds the press, its release
/// included: nothing else on the canvas may see the pointer in that pass.
pub(super) fn take(app: &mut DesignApp, ui: &egui::Ui, resp: &egui::Response, xf: &Xf, view: Rect) -> bool {
    let id = press_id(app.pane);
    let mut press: Option<Press> = ui.data(|d| d.get_temp(id));
    let (pressed, mut released, down, origin, latest, now) = ui.input(|i| {
        (
            i.pointer.primary_pressed(),
            i.pointer.primary_released(),
            i.pointer.primary_down(),
            i.pointer.press_origin(),
            i.pointer.latest_pos(),
            i.time,
        )
    });
    if pressed {
        // The pass of a new press can carry the release of the one before it.
        let (before, after) = ui.input(|i| primary_release_before_press(&i.events));
        if let Some(held) = press.take()
            && let Some(p) = before
        {
            finish(app, ui, xf, view, held, p, now);
        }
        if before.is_some() {
            released = after;
        }
        if let Some(o) = origin.or_else(|| recent_primary_press(ui)).filter(|o| view.contains(*o) && resp.hovered())
            && free(app, ui, xf, o)
        {
            let (delay, dist) = ui.ctx().options(|o| (o.input_options.max_double_click_delay, o.input_options.max_click_dist));
            let n = press_count(ui.data(|d| d.get_temp(clicks_id(app.pane))), o, now, delay, dist);
            let clicks = Clicks { at: f64::NEG_INFINITY, pos: o, n };
            // The first click may have changed or removed the badge: the later presses are its double click all the same.
            press = if n > 1 { Some(Press { on: None, clicks }) } else { hit(app, ui.ctx(), view, xf, o).map(|on| Press { on: Some(on), clicks }) };
        }
    }
    let Some(held) = press else {
        ui.data_mut(|d| d.remove::<Press>(id));
        return false;
    };
    if down && !released {
        ui.data_mut(|d| d.insert_temp(id, held));
        return true;
    }
    ui.data_mut(|d| d.remove::<Press>(id));
    // A release missed while something else had the pointer does nothing.
    if released && let Some(p) = ui.input(|i| primary_release_pos(&i.events)).or(latest) {
        finish(app, ui, xf, view, held, p, now);
    }
    true
}

/// Ends `press` with its release at `p`.
fn finish(app: &mut DesignApp, ui: &egui::Ui, xf: &Xf, view: Rect, press: Press, p: Pos2, now: f64) {
    let clicks = match press.on {
        Some(on) => {
            if hit(app, ui.ctx(), view, xf, p).is_none_or(|over| (over.doc, over.of) != (on.doc, on.of)) {
                return;
            }
            act(app, on);
            Clicks { at: now, pos: p, n: 1 }
        }
        None => release_clicks(press.clicks, p, now, ui.ctx().options(|o| o.input_options.max_click_dist)),
    };
    ui.data_mut(|d| d.insert_temp(clicks_id(app.pane), clicks));
}

/// What a click on the badge does.
fn act(app: &mut DesignApp, on: Hit) {
    let LinkKey::Asset(asset) = on.of.link else { return act_on_content(app, on) };
    match on.kind {
        LinkBadge::Modified => {
            let name = name_of(app, on.of.link);
            let updated = crate::panels::properties::update_links(app, json!({"assets": [asset.0]}));
            // Refused, or found up to date after all: nothing was updated. An update that warns has said so itself.
            if updated.is_some_and(|r| r["updated"] != 0 && crate::panels::properties::update_warnings(&r).is_none()) {
                let text = tr(&app.ui.language, "Updated {name}").replace("{name}", &name);
                app.status_announced(text);
            }
        }
        // A browser hands over the chosen file's bytes, not a path: they arrive through the inbox.
        LinkBadge::Missing if app.services.open_async.is_some() => app.request_files(&format!("relink:{}", asset.0)),
        LinkBadge::Missing => crate::panels::properties::relink_link(app, asset.0, false),
        LinkBadge::Linked | LinkBadge::Checking => crate::panels::properties::show_placement(app, asset, on.of.item),
    }
}

/// [`act`] for linked content: the same as its row in the Links panel does.
fn act_on_content(app: &mut DesignApp, on: Hit) {
    let link = on.of.link;
    let Some(id) = link.linked_content() else { return };
    let elsewhere = content_row(app, id).is_some_and(|row| row["parent"]["documentId"].is_string());
    match on.kind {
        LinkBadge::Modified => {
            crate::content_links::update::update(app, None, &Content::These(vec![id]));
        }
        // A parent of this document can't be looked for in a file, and a browser has no file to look in.
        LinkBadge::Missing if elsewhere && app.services.open_async.is_none() && !cfg!(target_arch = "wasm32") => {
            crate::panels::properties::relink_parent(app, link);
        }
        LinkBadge::Missing | LinkBadge::Linked | LinkBadge::Checking => crate::panels::properties::show_link(app, link),
    }
}

/// What the Links panel's row says of the linked object or story `id`.
fn content_row(app: &DesignApp, id: u64) -> Option<serde_json::Value> {
    crate::content_links::known(app).iter().find(|row| crate::content_links::id_of(row) == Some(id)).cloned()
}

/// The name of what `link` stands for, as the Links panel shows it: a graphic's file name, the name of linked content.
fn name_of(app: &DesignApp, link: LinkKey) -> String {
    let LinkKey::Asset(asset) = link else {
        let row = link.linked_content().and_then(|id| content_row(app, id));
        return row.and_then(|row| row["name"].as_str().map(str::to_owned)).unwrap_or_default();
    };
    app.session.active().and_then(|st| st.doc.assets.get(&asset)).map(|a| a.name.clone()).unwrap_or_default()
}

/// With the pointer at `p` over one of the drawn `badges`: the pointing hand, and a tooltip saying what a click does. False
/// where the pointer is the tool's.
pub(super) fn hover(app: &mut DesignApp, ui: &egui::Ui, resp: &egui::Response, xf: &Xf, badges: &[Shown], p: Pos2) -> bool {
    let Some(b) = at(badges, p) else { return false };
    let held = ui.data(|d| d.get_temp::<Press>(press_id(app.pane))).is_some();
    if !held {
        if ui.input(|i| i.pointer.any_down()) || !free(app, ui, xf, p) {
            return false;
        }
        let text = match b.kind {
            LinkBadge::Modified => "{name}: Modified. Click to update",
            LinkBadge::Missing if b.of.link.linked_content().is_some() => "{name}: Missing Parent",
            LinkBadge::Missing => "{name}: Missing. Click to relink",
            // Also a file whose check hasn't answered yet, so it doesn't say the link is up to date.
            LinkBadge::Linked => "{name}: Linked",
            LinkBadge::Checking => "{name}: Checking…",
        };
        resp.clone().on_hover_text_at_pointer(tr(&app.ui.language, text).replace("{name}", &name_of(app, b.of.link)));
    }
    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    true
}

#[cfg(test)]
mod tests;
