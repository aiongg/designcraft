//! What the Swatches panel does with colour groups besides listing them: makes, names, copies, dissolves and fills them,
//! keeps the selection and the folders in step, and says what happened.

use craft_ui_widgets::contract::{DropAt, PendingDrop, request_rename};
use craft_ui_widgets::runtime::pointer;
use egui::{Context, Id, Rect};
use serde_json::{Value, json};

use super::defaults::shown;
use super::menu::select;
use super::rows::{RowKey, RowKind, group_open, row_key, set_group_open};
use crate::DesignApp;
use crate::i18n::tr;
use crate::list_select::DocKey;

/// How long a drag rests on a folded group's folder before it opens, in seconds.
const OPENS_AFTER: f64 = 0.7;

/// `one` for one thing, else `many` with the number in place of its "{n}", in the interface language.
pub(crate) fn counted(lang: &str, one: &str, many: &str, n: usize) -> String {
    if n == 1 { tr(lang, one).to_owned() } else { tr(lang, many).replace("{n}", &n.to_string()) }
}

/// `text`, translated already, with the user's `group` in place of its "{name}".
fn with_name(text: &str, group: &str) -> String {
    text.replace("{name}", &crate::rtl::isolate(group))
}

/// How many swatches a group has, in words.
pub(super) fn count_label(lang: &str, members: usize) -> String {
    if members == 0 { tr(lang, "empty").to_owned() } else { counted(lang, "1 swatch", "{n} swatches", members) }
}

/// The accessible name of a group's row; whether it is open is the row's state.
pub(super) fn row_label(lang: &str, group: &str, members: usize) -> String {
    format!("{group}, {}, {}", tr(lang, "color group"), count_label(lang, members))
}

/// What follows the name of a mixed ink group in its parent row's accessible name.
pub(super) fn mixed_words(lang: &str, members: usize) -> String {
    format!("{}, {}", tr(lang, "Mixed ink group, parent"), count_label(lang, members))
}

/// What the header of a group shows beside its name among the chips without names.
pub(super) fn header_words(lang: &str, row: &RowKind) -> String {
    match row {
        RowKind::Swatch(_) => String::new(),
        RowKind::Group { members, .. } => count_label(lang, *members),
        RowKind::MixedGroup { members, .. } => mixed_words(lang, *members),
    }
}

fn reveal_id() -> Id {
    Id::unique("swatches-reveal")
}

/// The list of `doc` scrolls to `row` when it is drawn next.
pub(super) fn reveal(ctx: &Context, doc: DocKey, row: RowKey) {
    ctx.data_mut(|d| d.insert_temp(reveal_id(), (doc, row)));
}

/// The row the list of `doc` scrolls to in this pass.
pub(super) fn take_reveal(ctx: &Context, doc: DocKey) -> Option<RowKey> {
    let (of, row) = ctx.data(|d| d.get_temp::<(DocKey, RowKey)>(reveal_id()))?;
    ctx.data_mut(|d| d.remove::<(DocKey, RowKey)>(reveal_id()));
    (of == doc).then_some(row)
}

/// Selects the group `name` alone, open and scrolled into view.
fn present(app: &mut DesignApp, name: &str) {
    let (_, doc) = shown(app);
    let row = RowKey::Group(name.to_owned());
    if let Some(ctx) = &app.egui_ctx {
        set_group_open(ctx, name, true);
        reveal(ctx, doc, row.clone());
    }
    app.ui.lists.swatches.of(doc).set(vec![row]);
}

/// `swatch.newColorGroup` with `params`: the new group is selected, and the status line and live region name it.
pub(crate) fn create(app: &mut DesignApp, params: Value) -> Result<Value, String> {
    let made = app.run("swatch.newColorGroup", params)?;
    let name = made["name"].as_str().unwrap_or_default();
    let added = made["added"].as_u64().and_then(|n| usize::try_from(n).ok()).unwrap_or(0);
    present(app, name);
    let lang = &app.ui.language;
    let text = match added {
        0 => tr(lang, "Created empty color group {name}.").to_owned(),
        n => counted(lang, "Created color group {name} with 1 swatch.", "Created color group {name} with {n} swatches.", n),
    };
    app.status_announced(with_name(&text, name));
    Ok(made)
}

pub(super) fn duplicate(app: &mut DesignApp, name: &str) -> Result<(), String> {
    let made = app.run("swatch.duplicateColorGroup", json!({ "name": name }))?;
    present(app, made["name"].as_str().unwrap_or_default());
    let mut text = with_name(tr(&app.ui.language, "Duplicated color group {name}."), name);
    let (doc, _) = shown(app);
    let spot = |n: &Value| n.as_str().and_then(|n| doc.swatch(n)).is_some_and(|w| w.kind() == designcraft_color::SwatchKind::Spot);
    if made["swatches"].as_array().is_some_and(|names| names.iter().any(spot)) {
        text = format!("{text} {}", tr(&app.ui.language, "A copy of a spot color prints on its own plate."));
    }
    app.status_announced(text);
    Ok(())
}

/// Dissolves the group `name`; its swatches are then selected at the top level.
pub(super) fn ungroup(app: &mut DesignApp, name: &str) -> Result<(), String> {
    let members = shown(app).0.color_groups.iter().find(|g| g.name == name).map(|g| g.swatches.clone()).unwrap_or_default();
    app.run("swatch.ungroupColorGroup", json!({ "name": name }))?;
    select(app, members.iter().map(String::as_str));
    let text = with_name(tr(&app.ui.language, "Ungrouped color group {name}."), name);
    app.status_announced(text);
    Ok(())
}

/// `swatch.renameColorGroup`: the group's row stays selected, and folded if it was, under the new name. The old name keeps
/// its state too, for Undo.
pub(crate) fn rename(app: &mut DesignApp, name: &str, to: &str) -> Result<Value, String> {
    let done = app.run("swatch.renameColorGroup", json!({"name": name, "to": to}))?;
    let now = done["name"].as_str().unwrap_or(name);
    if now == name {
        return Ok(done);
    }
    if let Some(ctx) = &app.egui_ctx {
        set_group_open(ctx, now, group_open(ctx, name));
    }
    let (_, doc) = shown(app);
    let list = app.ui.lists.swatches.of(doc);
    for key in list.keys().to_vec() {
        let next = match &key {
            RowKey::Group(held) if held == name => RowKey::Group(now.to_owned()),
            RowKey::Swatch { group: Some(held), name: swatch } if held == name => {
                RowKey::Swatch { group: Some(now.to_owned()), name: swatch.clone() }
            }
            _ => continue,
        };
        list.rename(&key, next);
    }
    let text = with_name(tr(&app.ui.language, "Renamed color group to {name}."), now);
    app.status_announced(text);
    Ok(done)
}

/// The groups `names` went, and `swatches` swatches with them.
pub(crate) fn deleted(app: &mut DesignApp, names: &[String], swatches: usize) {
    let lang = &app.ui.language;
    let text = match names {
        [name] if swatches == 0 => with_name(tr(lang, "Deleted color group {name}."), name),
        [name] => {
            let text = counted(lang, "Deleted color group {name} and 1 swatch.", "Deleted color group {name} and {n} swatches.", swatches);
            with_name(&text, name)
        }
        _ => {
            let groups = counted(lang, "Deleted 1 color group.", "Deleted {n} color groups.", names.len());
            format!("{groups} {}", counted(lang, "Deleted 1 swatch.", "Deleted {n} swatches.", swatches))
        }
    };
    app.status_announced(text);
}

/// Runs `command`, which moves the swatches `names` into the group `to` or to the top level (`None`). They are selected
/// where they land, and the status line and live region say where that is; nothing when they stay where they were.
pub(super) fn move_swatches(app: &mut DesignApp, command: &str, params: Value, names: &[String], to: Option<&str>) -> Result<(), String> {
    let (before, _) = shown(app);
    let mut from: Vec<Option<String>> = Vec::new();
    for name in names {
        let group = match row_key(&before, name) {
            Some(RowKey::Swatch { group, .. }) => group,
            _ => None,
        };
        if !from.contains(&group) {
            from.push(group);
        }
    }
    let done = app.run(command, params)?;
    if done["moved"] == 0 {
        return Ok(());
    }
    select(app, names.iter().map(String::as_str));
    let lang = &app.ui.language;
    let (text, group) = match (to, from.as_slice()) {
        (Some(to), _) => (counted(lang, "Moved 1 swatch to {name}.", "Moved {n} swatches to {name}.", names.len()), to),
        (None, [Some(left)]) => (counted(lang, "Moved 1 swatch out of {name}.", "Moved {n} swatches out of {name}.", names.len()), left.as_str()),
        (None, _) => (counted(lang, "Moved 1 swatch.", "Moved {n} swatches.", names.len()), ""),
    };
    app.status_announced(with_name(&text, group));
    Ok(())
}

fn folded_id(list: Id) -> Id {
    list.with("folded-by-click")
}

/// A plain click on the folder of the group `name` in `list` folds or opens it.
pub(super) fn click_folder(ctx: &Context, list: Id, name: &str) {
    set_group_open(ctx, name, !group_open(ctx, name));
    ctx.data_mut(|d| d.insert_temp(folded_id(list), name.to_owned()));
}

/// The click on the folder of the group `name` in `list` is the second of a double click, which renames: when the first
/// one folded or opened it, it goes back to how it was.
pub(super) fn unclick_folder(ctx: &Context, list: Id, name: &str) {
    if ctx.data(|d| d.get_temp::<String>(folded_id(list))).is_some_and(|clicked| clicked == name) {
        forget_click(ctx, list);
        set_group_open(ctx, name, !group_open(ctx, name));
    }
}

/// A click on a folder in `list` did something else than [`click_folder`], so the next one takes nothing back.
pub(super) fn forget_click(ctx: &Context, list: Id) {
    ctx.data_mut(|d| d.remove::<String>(folded_id(list)));
}

/// Whether this pass brings the second press of a double click, on `rect`.
pub(super) fn second_press_on(ctx: &Context, rect: Rect) -> bool {
    let press = pointer::frame(ctx).press;
    press.is_some_and(|press| press.button == craft_behavior::PointerButton::Primary && press.clicks == 2 && rect.contains(press.origin))
}

/// Which click in a row the click on a header of the grid `list` is: `headers` are where the headers stand. The grid
/// reports a click when the button comes up, which counts no clicks.
pub(super) fn header_clicks(ctx: &Context, list: Id, headers: impl Iterator<Item = Rect>) -> u8 {
    let id = list.with("header-clicks");
    let mut headers = headers;
    if let Some(press) = pointer::frame(ctx).press {
        let on_header = press.button == craft_behavior::PointerButton::Primary && headers.any(|rect| rect.contains(press.origin));
        let clicks = if on_header { u8::try_from(press.clicks).unwrap_or(u8::MAX) } else { 0 };
        ctx.data_mut(|d| d.insert_temp(id, clicks));
    }
    ctx.data(|d| d.get_temp::<u8>(id)).unwrap_or_default()
}

/// Whether the press that `list` holds has become a drag.
pub(super) fn drag_held(ctx: &Context, list: Id) -> bool {
    let frame = pointer::frame(ctx);
    pointer::held_press_in(ctx, list).zip(frame.pos).is_some_and(|(press, at)| press.origin.distance(at) > frame.slop)
}

/// Opens the name field of the group row `key` in `list`.
pub(super) fn start_rename(ctx: &Context, list: Id, key: &RowKey) {
    request_rename(ctx, list, key);
    ctx.request_repaint();
}

/// Opens the folded group that a drag over `list` has rested on for a while, so a place inside it can be chosen.
pub(super) fn open_under_drag(ctx: &Context, list: Id, pending: Option<&PendingDrop<RowKey>>) {
    let id = list.with("drag-rests-on");
    let folded = match pending {
        Some(PendingDrop::Drop(DropAt::Onto(RowKey::Group(name)))) if !group_open(ctx, name) => name,
        _ => return ctx.data_mut(|d| d.remove::<(String, f64)>(id)),
    };
    let now = ctx.input(|i| i.time);
    let since = match ctx.data(|d| d.get_temp::<(String, f64)>(id)) {
        Some((name, since)) if name == *folded => since,
        _ => {
            ctx.data_mut(|d| d.insert_temp(id, (folded.clone(), now)));
            now
        }
    };
    let left = OPENS_AFTER - (now - since);
    if left > 0.0 {
        ctx.request_repaint_after(std::time::Duration::from_secs_f64(left));
    } else {
        set_group_open(ctx, folded, true);
        ctx.request_repaint();
    }
}
