//! Print Booklet's window and that of its "Print Settings…": what is kept while they are open, what a pass does before it draws
//! them, and their buttons.

use craft_behavior::overlay::MinWidth;
use craft_theme::variant::Tone;
use craft_ui_panels::dialog::Dialog as FrameworkDialog;
use craft_ui_panels::sections::{DialogRole, FooterButton};
use craft_ui_widgets::buttons::Button;
use craft_ui_widgets::choice::Segmented;
use craft_ui_widgets::contract::{Bind, Entry, LeastWidth, Politeness, Props as _, Scroll, Show as _, ShowContainer as _, Sizing, announce};
use craft_ui_widgets::display::Text;
use craft_ui_widgets::layout_components::{Row, Stack};
use craft_ui_widgets::runtime::memory::SaveKey;
use craft_ui_widgets::runtime::overlay::Backdrop;
use egui::Ui;
use serde_json::json;

use super::plan::{Level, State, problems};
use super::preview::Preview;
use super::setup::{self, Request};
use super::{
    ACTION, DOCUMENT_CHANGED, EXPORT, ID, PRINT, PRINTS, SETTINGS_ID, document, has_printer, open_settings, presets, print_settings, summary,
};
use crate::DesignApp;
use crate::dialogs::framework::{self, body_room, main_window_rect};
use crate::dialogs::print_dialog::host::{self, NOTICE};
use crate::dialogs::{Dialog, cancel};
use crate::i18n::tr;

/// The width the window opens at.
const WIDTH: f32 = 820.0;
/// The share of the main window's width a dialog takes at most.
const WIDTH_SHARE: f32 = 0.9;
/// Where the window's size is kept between openings.
const SIZE: SaveKey = SaveKey::new("designcraft.print_booklet");

/// What is kept while Print Booklet is open.
#[derive(Default)]
pub(crate) struct Runtime {
    pub(super) state: State,
    preview: Preview,
    said: Said,
    open: bool,
}

/// What of the plan was read out last.
#[derive(Debug, Default)]
struct Said {
    conflicts: Option<usize>,
    trouble: Option<String>,
}

impl Runtime {
    pub(crate) fn is_open(&self) -> bool {
        self.open
    }
}

/// Shows Print Booklet or its "Print Settings…" over the open draft, or forgets what was kept once both are gone.
pub(crate) fn show(app: &mut DesignApp, ctx: &egui::Context, enabled: bool) {
    let mut runtime = std::mem::take(&mut app.print_booklet);
    match app.ui.dialog.clone() {
        Some(d) if d.id == ID => {
            runtime.open = true;
            booklet(app, ctx, enabled, d, &mut runtime);
        }
        Some(d) if d.id == SETTINGS_ID => settings(app, ctx, enabled, d),
        _ => return,
    }
    app.print_booklet = runtime;
}

/// Leaves "Print Settings…" without its edits, for the dialog that holds it. Returns whether it was open.
pub(crate) fn leave_settings(app: &mut DesignApp) -> bool {
    if app.ui.dialog.as_ref().is_none_or(|d| d.id != SETTINGS_ID) {
        return false;
    }
    let held = app.ui.dialog.as_mut().and_then(|d| d.held.take());
    app.ui.dialog = held.map(|held| *held);
    true
}

/// Makes the draft ready to be shown: the printers' answers, the plan, and what there is to read out. Once a pass.
fn settle(app: &mut DesignApp, ctx: &egui::Context, d: &mut Dialog, runtime: &mut Runtime) {
    // What a button asked for was done, or given up.
    d.fields.remove(ACTION);
    super::settle(d);
    if PRINTS {
        let (lang, spooler) = (app.ui.language.clone(), app.print_dialog.spooler);
        if let Some((found, refreshed)) = d.print_printers.poll(ctx, &spooler) {
            if found.is_none() {
                announce(ctx, tr(&lang, host::PRINTERS_FAILED).to_owned(), Politeness::Polite);
            }
            let before = d.s("printer");
            host::printers_arrived(&lang, d, found, refreshed);
            if d.s("printer") != before {
                super::leave_printer(d);
            }
            // That the printer chosen is gone.
            let notice = d.s(NOTICE);
            if !notice.is_empty() {
                announce(ctx, notice, Politeness::Polite);
            }
        }
    }
    setup::start_margins(d, &runtime.state);
    let (answered, wait) = runtime.state.follow(app, d, ctx.input(|input| input.time));
    if let Some(wait) = wait {
        ctx.request_repaint_after(std::time::Duration::from_secs_f64(wait));
    }
    if answered && let Some(said) = runtime.said.news(app, d, &runtime.state) {
        announce(ctx, said, Politeness::Polite);
    }
    runtime.preview.update(app, ctx, d, &runtime.state);
    runtime.preview.say(ctx);
    let kept = super::remembered(d);
    if app.ui.print_booklet != kept {
        app.ui.print_booklet = kept;
    }
}

impl Said {
    /// What to read out of a new answer: a field that is wrong, or how many conflicts there are now with the first error. The
    /// first plan's conflicts are read with the Summary.
    fn news(&mut self, app: &DesignApp, d: &Dialog, state: &State) -> Option<String> {
        let lang = app.ui.language.as_str();
        let (fields, refusal) = state.faults();
        let fault = setup::errors(lang, d).into_iter().chain(fields.iter().cloned()).map(|(_, why)| why).next();
        let conflicts = state.conflicts();
        let error = conflicts.iter().find(|conflict| conflict.level == Level::Error).map(|conflict| conflict.message.clone());
        let trouble = fault.or_else(|| refusal.map(str::to_owned)).or(error);
        let count = self.conflicts.replace(conflicts.len());
        let counted = count.filter(|before| *before != conflicts.len()).map(|_| match conflicts.len() {
            0 => tr(lang, "No conflicts").to_owned(),
            1 => tr(lang, "1 conflict").to_owned(),
            n => tr(lang, "{n} conflicts").replace("{n}", &n.to_string()),
        });
        let new = trouble.clone().filter(|_| trouble != self.trouble).map(|why| summary::sentence(&why));
        self.trouble = trouble;
        let said: Vec<String> = counted.into_iter().chain(new).collect();
        (!said.is_empty()).then(|| said.join(". "))
    }
}

/// The dialog `title` in a window of its own where there are such windows, at least `width` wide.
fn frame<'a>(app: &DesignApp, ctx: &egui::Context, title: String, id: &'static str, width: f32, enabled: bool) -> FrameworkDialog<'a> {
    let opening = framework::opening(ctx, id);
    let width = width.min(main_window_rect(ctx).width() * WIDTH_SHARE);
    let dialog = FrameworkDialog::new(title)
        .id_salt(("framework_dialog", id, opening))
        .enabled(enabled)
        .backdrop(Backdrop::None)
        .drag_bounds(craft_ui::contract::overlay::DragBounds::TitleVisible)
        .closable(false)
        .outer_gesture(false);
    framework::in_own_window(dialog, framework::own_windows(app), true)
        .least_width(LeastWidth::DialogButton)
        .overlay(|overlay| overlay.min_width(MinWidth::Points(width)))
}

/// What the user did with a dialog's buttons.
enum Answer {
    None,
    /// The button at this place in the list.
    Picked(usize),
    Closed,
}

fn booklet(app: &mut DesignApp, ctx: &egui::Context, enabled: bool, mut d: Dialog, runtime: &mut Runtime) {
    settle(app, ctx, &mut d, runtime);
    let lang = app.ui.language.clone();
    let text = |s: &str| tr(&lang, s).to_owned();
    // Ctrl or Cmd with Enter presses the default button from any field; Enter alone commits the field.
    let chord = craft_keymap::Chord::parse("Mod+Enter").ok();
    let button = |action: &str, default: bool| {
        let role = if default { DialogRole::Accept } else { DialogRole::Alternative };
        let why = runtime.state.objection(app, &d, action == PRINT);
        let label = text(if action == PRINT { "Print" } else { "Export…" });
        let button = FooterButton::new(label, role).stays_open(true).enabled(enabled && why.is_none());
        let button = if let Some(chord) = chord.filter(|_| default) { button.chord(chord) } else { button };
        if let Some(why) = why { button.disabled_reason(summary::sentence(&why)) } else { button }
    };
    let prints = has_printer(&d);
    let mut actions = vec![EXPORT];
    if PRINTS {
        actions.push(PRINT);
    }
    let mut buttons = vec![FooterButton::new(text("Cancel"), DialogRole::Cancel).enabled(enabled)];
    buttons.extend(actions.iter().map(|action| button(action, (*action == PRINT) == prints)));

    let mut request = None;
    // The draft says whether the dialog is open. Without the binding, the size's key would keep that too, and a dialog once cancelled
    // would stay closed.
    let dialog =
        frame(app, ctx, text("Print Booklet"), ID, WIDTH, enabled).close_on_enter(false).opened(Bind::given(true)).remember(SIZE).buttons(buttons);
    let answer = {
        let cell = std::cell::RefCell::new((&mut *app, &mut d, &mut *runtime));
        let out = egui::Area::new(egui::Id::unique("print_booklet_host")).order(egui::Order::Foreground).show(ctx, |ui| {
            dialog
                .footer(|ui, _| {
                    let mut held = cell.borrow_mut();
                    let (app, d, runtime) = &mut *held;
                    status(app, ui, d, &runtime.state);
                })
                .show(ui, |ui, _| {
                    let mut held = cell.borrow_mut();
                    let (app, d, runtime) = &mut *held;
                    framework::announce_status(app, ui, d);
                    request = body(app, ui, d, runtime).or(request);
                })
                .output
        });
        answer(&out.inner)
    };
    app.ui.dialog = Some(d);
    if !enabled {
        return;
    }
    match answer {
        Answer::Picked(0) | Answer::Closed => cancel(app),
        Answer::Picked(at) => {
            if let (Some(action), Some(d)) = (actions.get(at - 1), app.ui.dialog.as_mut()) {
                d.fields.insert(ACTION.into(), json!(action));
                let _ = crate::dialogs::confirm(app);
            }
        }
        Answer::None => match request {
            Some(Request::PrintSettings) => {
                if let Some(d) = app.ui.dialog.take() {
                    open_settings(app, d);
                }
            }
            Some(Request::DefinePresets) => {
                let chosen = app.ui.dialog.as_ref().filter(|d| d.s("settingsFrom") == "preset").map(|d| d.s("preset"));
                if let Err(why) = presets::define(app, &chosen.unwrap_or_default())
                    && let Some(d) = app.ui.dialog.take()
                {
                    let _ = super::refuse(app, d, why);
                }
            }
            Some(Request::Refresh) => {
                if let Some(d) = app.ui.dialog.as_mut() {
                    d.print_printers.refresh();
                }
            }
            None => return,
        },
    }
    if app.ui.dialog.is_none() {
        framework::closed(ctx);
    }
    ctx.request_repaint();
}

fn answer(out: &craft_ui_panels::dialog::DialogOutput) -> Answer {
    match out.picked {
        Some(at) => Answer::Picked(at),
        None if out.closed.is_some() => Answer::Closed,
        None => Answer::None,
    }
}

/// The preview or the summary beside the setup form. The form comes first for the keyboard. Returns what a button of the form
/// asked for.
fn body(app: &DesignApp, ui: &mut Ui, d: &mut Dialog, runtime: &mut Runtime) -> Option<Request> {
    let room = body_room(ui);
    let mut request = None;
    ui.columns_const(|[left, right]| {
        let (shown, form) = if crate::i18n::is_rtl(&app.ui.language) { (right, left) } else { (left, right) };
        Stack::new().id_salt("booklet_form").fill_width().scroll(Scroll::vertical()).room_height(room).show(form, |ui, _| {
            request = setup::show(app, ui, d, &runtime.state).or(request);
        });
        Stack::new().id_salt("booklet_pane").fill_width().scroll(Scroll::vertical()).room_height(room).show(shown, |ui, _| {
            pane(app, ui, d, runtime);
        });
    });
    request
}

fn pane(app: &DesignApp, ui: &mut Ui, d: &mut Dialog, runtime: &mut Runtime) {
    let lang = app.ui.language.as_str();
    let panes = [Entry::new("preview".to_owned(), tr(lang, "Preview")), Entry::new("summary".to_owned(), tr(lang, "Summary"))];
    let chosen = if d.s("pane") == "summary" { "summary" } else { "preview" };
    let out = Segmented::new(tr(lang, "Preview or Summary"), Bind::given(chosen.to_owned()), &panes).id_salt("booklet_pane_choice").show(ui);
    if let Some(next) = out.events.committed().cloned().filter(|next| next != chosen) {
        d.fields.insert("pane".into(), json!(next));
        ui.ctx().request_repaint();
    }
    if chosen == "summary" {
        summary::show(app, ui, d, &runtime.state);
    } else {
        runtime.preview.show(lang, ui, d, &runtime.state);
    }
}

/// The line beside the buttons: the last refusal, that the document changed, or how many problems there are, with the way to
/// them.
fn status(app: &DesignApp, ui: &mut Ui, d: &mut Dialog, state: &State) {
    let lang = app.ui.language.as_str();
    let refused = d.s("status");
    let notice = d.s(NOTICE);
    let (said, tone, listed) = if document(app, d).is_none() {
        (tr(lang, DOCUMENT_CHANGED).to_owned(), Tone::Bad, false)
    } else if !refused.is_empty() {
        (host::shown_error(lang, &refused), Tone::Bad, false)
    } else if let Some(why) = state.faults().1 {
        (host::shown_error(lang, why), Tone::Bad, false)
    } else if state.error_count() > 0 {
        (problems(lang, state.error_count()), Tone::Bad, true)
    } else if !notice.is_empty() {
        (notice, Tone::Neutral, false)
    } else {
        return;
    };
    Row::new().id_salt("booklet_status").fill_width().show(ui, |ui, _| {
        Text::new(said.clone()).tone(tone).sizing(Sizing::FillWidth).show(ui);
        if listed && d.s("pane") != "summary" && Button::new(tr(lang, "Show Summary").to_owned()).id_salt("booklet_show_summary").show(ui).clicked() {
            d.fields.insert("pane".into(), json!("summary"));
            ui.ctx().request_repaint();
        }
    });
}

/// "Print Settings…", which goes back to the dialog that holds it.
fn settings(app: &mut DesignApp, ctx: &egui::Context, enabled: bool, mut d: Dialog) {
    print_settings::settle(app, ctx, &mut d);
    let lang = app.ui.language.clone();
    let text = |s: &str| tr(&lang, s).to_owned();
    let buttons = [
        FooterButton::new(text("OK"), DialogRole::Accept).enabled(enabled).stays_open(true),
        FooterButton::new(text("Cancel"), DialogRole::Cancel).enabled(enabled),
    ];
    let dialog = frame(app, ctx, text("Print Settings"), SETTINGS_ID, 640.0, enabled).close_on_enter(enabled).buttons(buttons);
    let answer = {
        let cell = std::cell::RefCell::new((&mut *app, &mut d));
        let out = egui::Area::new(egui::Id::unique("print_booklet_settings_host")).order(egui::Order::Foreground).show(ctx, |ui| {
            dialog
                .show(ui, |ui, _| {
                    let mut held = cell.borrow_mut();
                    let (app, d) = &mut *held;
                    framework::announce_status(app, ui, d);
                    print_settings::show(app, ui, d);
                    let status = d.s("status");
                    if !status.is_empty() {
                        Text::new(host::shown_error(&app.ui.language, &status)).tone(Tone::Bad).sizing(Sizing::FillWidth).show(ui);
                    }
                })
                .output
        });
        answer(&out.inner)
    };
    app.ui.dialog = Some(d);
    if !enabled {
        return;
    }
    match answer {
        Answer::Picked(0) => {
            let _ = crate::dialogs::confirm(app);
        }
        Answer::Picked(_) | Answer::Closed => {
            leave_settings(app);
        }
        Answer::None => return,
    }
    ctx.request_repaint();
}
