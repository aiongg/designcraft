//! New… and Edit… of the print presets in the preset manager: the Print dialog's sections without what is chosen for one
//! job, under the preset's name and its printer. OK saves it and goes back to the manager.
//!
//! The window is drawn here because the pinned craft-print has only an editor without sections. Its
//! `PrintMode::Settings`, which shows the header rows and the sections, takes the place of [`window`].

use std::sync::atomic::{AtomicU64, Ordering};

use craft_behavior::keyed;
use craft_print::ui::PrintSection;
use craft_ui::layout_components::Stack;
use craft_ui::list::ListRow;
use craft_ui::patterns::form_dialogs::{DialogFields, FormDialog, HostRequests, Param, ParamKind, ParamRows, SectionList};
use craft_ui::runtime::env::Label;
use craft_ui_widgets::contract::{Bind, Politeness, ShowContainer as _, announce};
use craft_ui_widgets::runtime::env::{Direction, WordsOverride, with_env};
use designcraft_doc::presets::same_name;
use designcraft_engine::cmd::{DEFAULT_PRINT_PRESET, PrintOutput};
use designcraft_engine::presets::{Kind, KindOps as _};
use serde_json::{Map, Value, json};

use super::{DOCUMENT, PRINT_SECTIONS, SectionSpec, edited, host, named_section, presets, refuse, say, separations, setup, summary};
use crate::DesignApp;
use crate::dialogs::{Dialog, doc_unit};
use crate::i18n::tr;

/// The dialog's id.
pub(crate) const ID: &str = "printPreset";

/// The draft's field, and the row, for the preset's name.
const NAME: &str = "name";
/// The draft's field, and the row, for the preset's printer; empty for none.
const PRINTER: &str = "printer";
/// The draft's field for the name of the preset being edited; none for a new one.
const EDITED: &str = "_editedPreset";
/// The draft's field for which opening of the dialog this is.
const OPENING: &str = "_opening";

/// Counts the openings: each one gets a fresh window.
static OPENINGS: AtomicU64 = AtomicU64::new(0);

const KIND: Kind<PrintOutput> = Kind::NEW;

/// The rows, by key, of what is chosen for one job.
const OF_THE_JOB: [&str; 12] = [
    "range",
    "pages",
    "rangeNote",
    "sameSizeNote",
    "layouts",
    "separateJobs",
    "separateSizes",
    "parentPages",
    "tileX",
    "tileY",
    "tileNote",
    "sheetCount",
];

/// Edits a new preset, which starts from the default one.
pub(crate) fn new(app: &mut DesignApp) {
    let settings = saved(app, DEFAULT_PRINT_PRESET).unwrap_or_default();
    let free = (1..).map(|n| format!("Print Preset {n}")).find(|name| !presets::exists(app, name));
    open(app, settings, &free.unwrap_or_default(), None);
}

/// Edits the user preset `name`.
pub(crate) fn edit(app: &mut DesignApp, name: &str) {
    let settings = saved(app, name).unwrap_or_default();
    open(app, settings, name, Some(name));
}

/// Edits a new preset `name` with the settings of another one.
pub(crate) fn copy(app: &mut DesignApp, settings: &Value, name: &str) {
    open(app, settings.as_object().cloned().unwrap_or_default(), name, None);
}

/// The settings of the preset `name`, the user's before the built-in one.
fn saved(app: &DesignApp, name: &str) -> Option<Map<String, Value>> {
    KIND.get(&app.session, "preset.get", name, None).ok()?.settings?.as_object().cloned()
}

fn open(app: &mut DesignApp, settings: Map<String, Value>, name: &str, edited: Option<&str>) {
    let manager = app.ui.dialog.take().filter(|d| d.id == crate::presets_dialog::ID);
    let mut d = Dialog::new(ID, json!({}));
    d.unit = doc_unit(app);
    if app.session.active().is_some() {
        d.fields.insert(DOCUMENT.into(), crate::object_style_dialog::document_key(app));
    }
    let keys = presets::take(app, &mut d, "", settings);
    d.fields.insert(NAME.into(), json!(name));
    if let Some(edited) = edited {
        d.fields.insert(EDITED.into(), json!(edited));
    }
    d.fields.insert(OPENING.into(), json!(OPENINGS.fetch_add(1, Ordering::Relaxed)));
    d.held = manager.map(Box::new);
    if let Some(skipped) = presets::skipped(app, &d, &keys) {
        let stay = tr(&app.ui.language, "They stay in the preset until you change the settings they belong to.");
        say(&mut d, format!("{skipped} {stay}"));
    }
    app.ui.dialog = Some(d);
}

/// The title: which preset is edited, if one is.
pub(crate) fn title(lang: &str, d: &Dialog) -> String {
    match d.s(EDITED) {
        edited if edited.is_empty() => tr(lang, "New Print Preset").to_owned(),
        edited => tr(lang, "Edit Print Preset: {name}").replace("{name}", &edited),
    }
}

/// Why the preset can't have the name typed, in the interface language where the reason is one of this dialog's.
fn name_refusal(d: &Dialog) -> Option<String> {
    let name = d.s(NAME);
    if name.trim().is_empty() {
        return Some("Enter a name for the preset.".to_owned());
    }
    KIND.check_name(&name).err()
}

/// OK: the sections' checks, then the preset, then the manager again with the preset chosen. A name that another
/// preset has is asked about first; confirming again replaces that one.
pub(crate) fn confirm(app: &mut DesignApp, mut d: Dialog) -> Result<Value, String> {
    if let Some(why) = name_refusal(&d) {
        return refuse(app, d, None, why);
    }
    // The control channel may have changed the draft since it was last shown.
    separations::settle(app, &mut d);
    let name = d.s(NAME).trim().to_owned();
    let replace = presets::take_replace(&mut d, &name) || same_name(&d.s(EDITED), &name);
    if let Some((spec, why)) = presets::objection(&d) {
        return refuse(app, d, Some(spec), why);
    }
    if !replace && presets::exists(app, &name) {
        presets::ask_replace(&mut d, &name);
        app.ui.dialog = Some(d);
        return Err(presets::replace_question(app, &name));
    }
    match presets::save(app, &mut d, &name, replace) {
        Ok(presets::Saved { name, unused, .. }) => {
            let said = tr(&app.ui.language, "Saved preset {name}.").replace("{name}", &name);
            let said = unused.map_or_else(|| said.clone(), |unused| format!("{said} {unused}"));
            if let Some(mut manager) = d.held.as_deref().cloned() {
                crate::presets_dialog::saved(&mut manager, KIND.id(), &name, said.clone());
                app.ui.dialog = Some(manager);
            }
            app.status(said);
            Ok(json!({"name": name}))
        }
        Err(why) => refuse(app, d, named_section(&why), why),
    }
}

/// Goes back to the manager the dialog was opened from.
pub(crate) fn back(app: &mut DesignApp, d: &Dialog) {
    if let Some(manager) = d.held.as_deref().cloned() {
        app.ui.dialog = Some(manager);
    }
}

/// Takes what the system has answered about its printers and the papers of the preset's.
fn settle_printer(app: &DesignApp, ctx: &egui::Context, d: &mut Dialog) {
    let (lang, spooler) = (app.ui.language.as_str(), app.print_dialog.spooler);
    match d.print_printers.poll(ctx, &spooler) {
        Some((Some(found), _)) => {
            d.fields.insert("printers".into(), json!(found.names));
        }
        Some((None, _)) => announce(ctx, tr(lang, host::PRINTERS_FAILED).to_owned(), Politeness::Polite),
        None => {}
    }
    #[cfg(unix)]
    {
        let printer = d.s(PRINTER);
        for failed in d.print_queue.poll(ctx, &printer, &spooler) {
            announce(ctx, tr(lang, failed).to_owned(), Politeness::Polite);
        }
    }
}

/// The printer that choosing the preset chooses. One that the system doesn't list stays listed here.
fn printer_row(lang: &str, d: &Dialog) -> Param {
    let mut names: Vec<String> = d.fields.get("printers").and_then(|names| serde_json::from_value(names.clone()).ok()).unwrap_or_default();
    let current = d.s(PRINTER);
    if !current.is_empty() && !names.contains(&current) {
        names.push(current);
    }
    let mut printers = vec![(String::new(), Label::from(tr(lang, "Don't change the printer").to_owned()))];
    printers.extend(names.into_iter().map(|name| (name.clone(), Label::from(name))));
    Param::new(PRINTER, tr(lang, "Printer:").to_owned(), ParamKind::choice(printers, None))
}

/// Draws the dialog over the open draft, then does what the user did in it.
pub(crate) fn show(app: &mut DesignApp, ctx: &egui::Context, enabled: bool) {
    let Some(mut d) = app.ui.dialog.clone().filter(|d| d.id == ID) else { return };
    let lang = app.ui.language.clone();
    host::settle_fields(&mut d);
    settle_printer(app, ctx, &mut d);
    if let Some(said) = separations::settle(app, &mut d) {
        announce(ctx, said, Politeness::Polite);
    }
    let status = host::shown_refusal(app, &d, &d.s("status"));
    let notice = d.s(host::NOTICE);
    if std::mem::take(&mut d.announce_status) && !status.is_empty() {
        announce(ctx, status.clone(), Politeness::Polite);
    }
    // The summary reads a document.
    let has_document = app.session.active().is_some();
    let specs: Vec<&'static SectionSpec> =
        PRINT_SECTIONS.iter().filter(|spec| (spec.shown)(app, &d) && (has_document || spec.id != summary::SECTION.id)).collect();
    let Some(current) = specs.iter().find(|spec| spec.id == d.s("section")).or(specs.first()).copied() else { return };
    d.fields.insert("section".into(), json!(current.id));
    let (mut fields, sections) = host::sections(app, &mut d, &specs, |row| !OF_THE_JOB.contains(&row.key.as_str()));

    fields.set(PRINTER, d.s(PRINTER));
    let mut header = vec![Param::new(NAME, tr(&lang, "Preset name:").to_owned(), ParamKind::text(""))];
    let refused = name_refusal(&d);
    if let Some(why) = refused.as_deref().filter(|_| !d.s(NAME).trim().is_empty()) {
        header.push(Param::content_line("nameRefused", host::shown_error(&lang, why)));
    }
    header.push(printer_row(&lang, &d));
    if !status.is_empty() {
        header.push(host::notice_row("status", status));
    }
    if !notice.is_empty() {
        header.push(Param::content_line(host::NOTICE, notice));
    }
    let opening = d.fields.get(OPENING).and_then(Value::as_u64).unwrap_or(0);
    let form = Form { title: title(&lang, &d), header, sections, shown: tr(&lang, current.label).to_owned(), can_save: refused.is_none() };
    let mut out = window(ctx, &lang, enabled, opening, &form, fields.clone());

    let before = d.clone();
    if host::write_back(&mut d, &fields, &out.fields) {
        for said in specs.iter().filter_map(|spec| (spec.announcement)(&lang, &before, &d)) {
            announce(ctx, said, Politeness::Polite);
        }
        // The queue's own paper goes with its printer.
        if d.s(PRINTER) != before.s(PRINTER) {
            setup::forget_media(&mut d);
        }
        edited(&mut d);
    }
    if let Some(picked) = specs.iter().find(|spec| out.section.as_deref() == Some(tr(&lang, spec.label))) {
        d.fields.insert("section".into(), json!(picked.id));
        ctx.request_repaint();
    }
    if let Some(id) = out.requests.take_action() {
        edited(&mut d);
        (current.action)(app, &mut d, &id);
        // The action opened another dialog, which holds this draft.
        if app.ui.dialog.as_ref().is_some_and(|open| open.id != ID) {
            return;
        }
        ctx.request_repaint();
    }
    let answer = presets::question(app, ctx, &d);
    app.ui.dialog = Some(d);
    match answer {
        // The draft still waits on the question, so confirming it is the answer.
        Some((_, true)) => {
            let _ = crate::dialogs::confirm(app);
        }
        Some((name, false)) => {
            if let Some(d) = app.ui.dialog.as_mut() {
                presets::take_replace(d, &name);
            }
        }
        None if out.saves => {
            let _ = crate::dialogs::confirm(app);
        }
        None if out.closes => crate::dialogs::cancel(app),
        None => return,
    }
    ctx.request_repaint();
}

/// What the window shows.
struct Form {
    title: String,
    header: Vec<Param>,
    sections: Vec<PrintSection>,
    /// The title of the section shown.
    shown: String,
    can_save: bool,
}

/// What the user did in the window in one pass.
struct Done {
    fields: DialogFields,
    /// The title of the section picked.
    section: Option<String>,
    requests: HostRequests,
    saves: bool,
    closes: bool,
}

/// The window: the header rows over a list of sections beside the shown one, with OK and Cancel.
fn window(ctx: &egui::Context, lang: &str, enabled: bool, opening: u64, form: &Form, mut fields: DialogFields) -> Done {
    let titles: Vec<String> = form.sections.iter().map(|section| section.title.as_str().to_owned()).collect();
    let source = keyed(&titles, |title: &String| title.clone());
    let names = tr(lang, "Sections").to_owned();
    let mut picked = None;
    let words = crate::framework_host::words_with(lang, &[]);
    let direction = if crate::i18n::is_rtl(lang) { Direction::Rtl } else { Direction::Ltr };
    // The area only gives the dialog a parent: it mounts its own modal layer. Its id names the opening, so each one starts
    // fresh.
    let area = egui::Area::new(egui::Id::unique("designcraft_print_preset_host").with(opening)).order(egui::Order::Foreground);
    let out = area.show(ctx, |ui| {
        if !enabled {
            ui.disable();
        }
        with_env(
            ui,
            |env| {
                env.direction = Some(direction);
                env.words = Some(WordsOverride::Replace(words));
            },
            |ui| {
                let dialog = FormDialog::new(form.title.clone(), Bind::bound(&mut fields)).ok_label(tr(lang, "OK").to_owned());
                dialog.accept_stays_open(true).show(ui, |ui, cx, values| {
                    Stack::new().show(ui, |ui, _| {
                        cx.requests().absorb(&mut ParamRows::new(form.title.clone(), &form.header, Bind::bound(&mut *values)).show(ui));
                        let chosen = SectionList::new(names.clone(), &source, form.shown.clone()).show(
                            ui,
                            |title| ListRow::new(Label::from(title.clone())),
                            |ui| {
                                if let Some(section) = form.sections.iter().find(|section| section.title.as_str() == form.shown) {
                                    let rows = ParamRows::new(section.title.clone(), &section.params, Bind::bound(&mut *values));
                                    cx.requests().absorb(&mut rows.show(ui));
                                }
                            },
                        );
                        picked = chosen.or(picked.take());
                    });
                    form.can_save
                })
            },
        )
    });
    let out = out.inner;
    Done { fields, section: picked, requests: out.requests, saves: out.picked == Some(0), closes: out.closed.is_some() }
}
