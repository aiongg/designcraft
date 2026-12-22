//! The Print dialog's window: craft-print's `HostedPrint` with a list of sections, over the draft.
//!
//! The draft stays the one copy of the settings. Each pass fills the hosted dialog from it, shows
//! it, writes back what the user changed and runs what they asked for.

use std::collections::BTreeSet;

use craft_print::ui::{Destination, DriverControls, HostedPrint, PrintFinish, PrintLayout, PrintSection, Printer, State};
use craft_theme::variant::Tone;
use craft_ui::dialog::{DialogHost, HeldOk, StackDialog as _};
use craft_ui::patterns::form_dialogs::{DialogFields, FieldValue, Param, ParamKind, open_fields};
use craft_ui::runtime::env::Label;
use craft_ui_widgets::contract::{Politeness, Props as _, Show as _, Sizing, announce};
use craft_ui_widgets::display::Text;
use craft_ui_widgets::runtime::env::{Direction, WordsOverride, with_env};
use serde_json::{Value, json};

use super::preview::{self, Preview};
use super::{
    ID, PRINT_SECTIONS, SAVE, SectionSpec, advanced, color, destination, failed, forget_printer, general, image_quality, listed,
    pass_through, pdf_preset, scope, separations, system_printer,
};
use crate::DesignApp;
use crate::dialogs::{Dialog, marks_bleed};

/// The hosted dialog, while the draft is open.
#[derive(Default)]
pub(crate) struct Runtime {
    dialogs: DialogHost,
    /// The printers for which Send PDF as is was cleared, for as long as the app runs.
    declined: BTreeSet<String>,
    preview: Preview,
    /// The [`NOTICE`] said last.
    noticed: String,
}

impl Runtime {
    pub(crate) fn is_open(&self) -> bool {
        self.dialogs.is_open::<HostedPrint>()
    }

    /// Takes the hosted dialog down without an answer.
    fn close(&mut self, ctx: &egui::Context) {
        self.dialogs.cancel::<HostedPrint>(ctx);
        let _ = self.dialogs.take::<HostedPrint>();
        self.preview = Preview::default();
    }
}

/// Craft words this dialog replaces: its third button keeps the settings with the document.
const RENAMED: &[(&str, &str)] = &[("printDialog.done", "Save")];

/// The draft's field for what the dialog has to say that is no refusal, in the interface language. An edit takes it away.
pub(in crate::dialogs) const NOTICE: &str = "notice";

/// Draft fields that no row has under their own name: the hosted dialog gets the others. The printer options' rows have
/// one key each ([`advanced::row_key`]).
const OWN_FIELDS: [&str; 14] = [
    NOTICE,
    "driverOptions",
    "printers",
    "defaultPrinter",
    "printer",
    "section",
    "status",
    "statusSection",
    SAVE,
    super::CARRIED,
    destination::FIELD,
    image_quality::KEY,
    preview::SHEET,
    scope::FIELD,
];

/// `options`, as (id, i18n key), for a choice or radio row.
pub(super) fn choice(lang: &str, options: &[(&str, &str)], kind: fn(Vec<(String, Label)>, Option<String>) -> ParamKind) -> ParamKind {
    kind(options.iter().map(|(id, caption)| ((*id).to_owned(), crate::i18n::tr(lang, caption).to_owned().into())).collect(), None)
}

/// Shows the dialog over the open draft, or takes it down once the draft is gone.
pub(crate) fn show(app: &mut DesignApp, ctx: &egui::Context, enabled: bool) {
    let mut host = std::mem::take(&mut app.print_dialog);
    pass(app, ctx, enabled, &mut host);
    app.print_dialog = host;
}

fn pass(app: &mut DesignApp, ctx: &egui::Context, enabled: bool, host: &mut Runtime) {
    let Some(mut d) = app.ui.dialog.clone().filter(|d| d.id == ID) else { return host.close(ctx) };
    let lang = app.ui.language.clone();
    let tr = |s: &str| crate::i18n::tr(&lang, s).to_owned();
    settle(&mut d, ctx);
    if let Some(said) = separations::settle(app, &mut d) {
        announce(ctx, said, Politeness::Polite);
    }
    if pass_through::settle(&mut d, &host.declined) {
        announce(ctx, tr("Printer takes PDF directly"), Politeness::Polite);
    }
    let status = shown_error(&lang, &d.s("status"));
    let notice = d.s(NOTICE);
    if notice != host.noticed {
        if !notice.is_empty() {
            announce(ctx, notice.clone(), Politeness::Polite);
        }
        host.noticed.clone_from(&notice);
    }
    if std::mem::take(&mut d.announce_status) && !status.is_empty() {
        announce(ctx, status.clone(), Politeness::Polite);
    }

    let specs: Vec<&'static SectionSpec> = PRINT_SECTIONS.iter().filter(|spec| (spec.shown)(app, &d)).collect();
    let Some(current) = specs.iter().find(|spec| spec.id == d.s("section")).or(specs.first()).copied() else { return };
    d.fields.insert("section".into(), json!(current.id));
    // The rows show the settings as the job has them; the draft keeps its own.
    let sent = pass_through::as_sent(&d);
    let mut fields = fields_of(&sent);
    let mut sections = Vec::with_capacity(specs.len());
    for spec in &specs {
        let rows = pass_through::dim(&lang, &d, destination::dim(&lang, &d, (spec.rows)(app, &sent)));
        // A field the draft lacks reads as its row's default before the pass, so the default is no edit.
        open_fields(&rows, &mut fields);
        sections.push(PrintSection::new(tr(spec.label), rows));
    }
    // What a row shows is what prints: a default the draft lacks goes into it. A printer option's stays the queue's.
    for (key, value) in fields.iter().filter(|(key, _)| advanced::keyword_of(key).is_none()) {
        if d.fields.get(key).is_none_or(Value::is_null) {
            d.fields.insert(key.to_owned(), serde_json::to_value(value).unwrap_or_default());
        }
    }

    let captions = scope::captions(app, &d);
    if !host.is_open() {
        say_scope(ctx, &captions);
        let mut hosted =
            HostedPrint::new(State::default(), DialogFields::default(), Vec::new()).layout(PrintLayout::Sections).title(tr("Print")).held_ok();
        // The first pass would ask for the printers, which the draft opened with.
        let _ = hosted.take_refresh();
        host.dialogs.open_in(ctx, hosted);
        host.preview = Preview::default();
    }
    let Some(hosted) = host.dialogs.get_mut::<HostedPrint>() else { return };
    // A refusal of Print or Save already stands under the rows.
    let in_notice = matches!(hosted.held_state(), Some(HeldOk::Refused(reason)) if reason.as_str() == status);
    let mut header: Vec<Param> =
        captions.into_iter().enumerate().map(|(at, caption)| Param::content_line(format!("scope.{at}"), caption)).collect();
    let to_file = destination::to_file(&d);
    if no_printers(&d) && !to_file {
        header.push(Param::content_line("noPrinters", tr("No printers found. The job goes to the system default queue.")));
    }
    if !status.is_empty() && !in_notice {
        header.push(notice_row(status));
        header.extend(failed::row(&lang, &d));
    }
    if !notice.is_empty() {
        header.push(Param::content_line(NOTICE, notice));
    }
    // The header is set only while building, so the dialog is taken out and put back.
    let idle = HostedPrint::new(State::default(), DialogFields::default(), Vec::new());
    *hosted = std::mem::replace(hosted, idle).header(header);
    hosted.set_sections(sections);
    // Its Setup… button; `Properties` would name it after another button.
    hosted.set_driver(if craft_print::HAS_DRIVER_SETTINGS_DIALOG && !to_file { DriverControls::Page } else { DriverControls::None });
    let state = hosted.state_mut();
    state.printers = printers(&d, &lang);
    state.settings.destination = Destination::Printer(destination::chosen(&d));
    fields.clone_into(hosted.fields_mut());
    let _ = hosted.set_json_field(ctx, "section", json!(tr(current.label)));
    host.preview.show_in(app, ctx, &mut d, hosted);
    general::note_refusal(&lang, ctx, &mut d, host.preview.refusal());

    let words = crate::framework_host::words_with(&lang, if to_file { destination::RENAMED } else { RENAMED });
    let direction = if crate::i18n::is_rtl(&lang) { Direction::Rtl } else { Direction::Ltr };
    // The area only gives the dialog a parent: it mounts its own modal layer.
    egui::Area::new(egui::Id::unique("designcraft_print_host")).order(egui::Order::Foreground).show(ctx, |ui| {
        if !enabled {
            ui.disable();
        }
        with_env(
            ui,
            |env| {
                env.direction = Some(direction);
                env.words = Some(WordsOverride::Replace(words));
            },
            |ui| host.dialogs.run(ui),
        );
    });
    if host.dialogs.take::<HostedPrint>().is_some() {
        host.preview = Preview::default();
        app.ui.dialog = Some(d);
        return crate::dialogs::cancel(app);
    }

    let Some(hosted) = host.dialogs.get_mut::<HostedPrint>() else { return };
    host.preview.take_from(ctx, &mut d, hosted);
    let now = hosted.fields().clone();
    if fields.bool("spreads") != Some(true)
        && now.bool("spreads") == Some(true)
        && fields.text("sequence").is_some_and(|s| !s.is_empty() && s != "all")
    {
        announce(ctx, tr("Sequence reset to All for spreads"), Politeness::Polite);
    }
    let before = d.clone();
    if write_back(&mut d, &fields, &now) {
        for said in specs.iter().filter_map(|spec| (spec.announcement)(&lang, &before, &d)) {
            announce(ctx, said, Politeness::Polite);
        }
        pass_through::remember(&before, &d, &mut host.declined);
        pdf_preset::follow(app, &before, &mut d);
        d.fields.remove("status");
        d.fields.remove("statusSection");
        d.fields.remove(NOTICE);
    }
    if let Some(Destination::Printer(name)) = hosted.take_printer_chosen()
        && let Some(said) = destination::pick(app, &mut d, name)
    {
        announce(ctx, said, Politeness::Polite);
    }
    if hosted.take_refresh() {
        refresh(app, &mut d);
    }
    #[cfg(windows)]
    if hosted.take_setup() {
        d.print_driver.requested = true;
    }
    if let Some(id) = hosted.requests_mut().take_action()
        && !failed::act(app, ctx, &mut d, &id)
    {
        (current.action)(app, &mut d, &id);
        // The action opened another dialog, which holds this draft.
        if app.ui.dialog.as_ref().is_some_and(|open| open.id != ID) {
            return host.close(ctx);
        }
        d.fields.remove("status");
        ctx.request_repaint();
    }
    if let Some(said) = general::range_announcement(app, &before, &d) {
        announce(ctx, said, Politeness::Polite);
    }
    let shown = hosted.json_fields().and_then(|fields| fields["section"].as_str().map(str::to_owned));
    if let Some(picked) = specs.iter().find(|spec| Some(tr(spec.label)) == shown).filter(|spec| spec.id != current.id) {
        d.fields.insert("section".into(), json!(picked.id));
        app.ui.print_section = picked.id.to_owned();
        ctx.request_repaint();
    }
    let answer = hosted.take_ok();
    if answer.as_ref().is_some_and(|answer| answer.finish == PrintFinish::Done) {
        d.fields.insert(SAVE.into(), json!(true));
    }
    app.ui.dialog = Some(d);
    if answer.is_some() {
        let result = crate::dialogs::confirm(app);
        match (result, app.ui.dialog.as_ref().is_some_and(|d| d.id == ID)) {
            // The message stands above the sections, with its buttons.
            (Err(_), true) if app.ui.dialog.as_ref().is_some_and(failed::is_shown) => hosted.release_ok(),
            (Err(why), true) => hosted.answer_ok(Err(shown_error(&lang, &why).into())),
            // The app is asking for the file to save to.
            (Ok(_), true) => hosted.release_ok(),
            // Done, or another dialog asks something first; the draft it holds opens a new one.
            _ => host.close(ctx),
        }
        ctx.request_repaint();
    }
}

/// Says what the dialog opens for, when it isn't the document as a whole.
fn say_scope(ctx: &egui::Context, captions: &[String]) {
    if !captions.is_empty() {
        announce(ctx, captions.join(". "), Politeness::Polite);
    }
}

/// Makes the draft consistent before it is shown: what the control channel may have set, and what
/// the printer has answered since the last pass.
fn settle(d: &mut Dialog, ctx: &egui::Context) {
    marks_bleed::settle(d);
    color::adopt_grayscale(d);
    if d.b("spreads") && d.s("sequence") != "all" {
        d.fields.insert("sequence".into(), json!("all"));
    }
    #[cfg(unix)]
    {
        let printer = d.s("printer");
        d.print_queue.poll(ctx, &printer);
        let papers = d.print_queue.papers();
        let paper = d.s("media");
        if !papers.is_empty() && !papers.iter().any(|(key, _)| *key == paper) {
            d.fields.remove("media");
        }
        let paper = d.s("media");
        d.print_queue.poll_margins(ctx, &paper);
    }
    #[cfg(windows)]
    {
        let printer = d.s("printer");
        d.print_driver.poll(ctx, &printer);
    }
    #[cfg(not(any(unix, windows)))]
    let _ = ctx;
}

/// `why`, a refusal or a failure, as the dialog shows it; empty without one.
fn shown_error(lang: &str, why: &str) -> String {
    if why.is_empty() { String::new() } else { format!("{} {}", crate::i18n::tr(lang, "Error:"), crate::i18n::tr(lang, why)) }
}

pub(super) fn no_printers(d: &Dialog) -> bool {
    d.fields.get("printers").and_then(Value::as_array).is_none_or(Vec::is_empty)
}

/// The printers of the menu. The draft's own printer is always one of them: a queue that isn't
/// listed, or none, for the system's default queue. Print is enabled for every one. Save as PDF comes last.
fn printers(d: &Dialog, lang: &str) -> Vec<Printer> {
    let default = d.fields.get("defaultPrinter").and_then(Value::as_str);
    let names = d.fields.get("printers").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str);
    let mut printers: Vec<Printer> = names.map(|name| Printer::new(name).is_default(default == Some(name))).collect();
    let current = d.s("printer");
    if !listed(d, &current) {
        let shown = if current.is_empty() { crate::i18n::tr(lang, "System default").to_owned() } else { current.clone() };
        printers.push(Printer::new(current).label(shown));
    }
    printers.push(destination::entry(lang));
    printers
}

/// Reads the system's printers again. A printer that is gone gives way to the default one, and the
/// dialog says so.
pub(super) fn refresh(app: &mut DesignApp, d: &mut Dialog) {
    let queues = match app.session.execute("file.printers", &json!({})) {
        Ok(queues) => queues,
        Err(e) => {
            d.fields.insert("status".into(), json!(e.to_string()));
            d.announce_status = true;
            return;
        }
    };
    d.fields.insert("defaultPrinter".into(), queues["default"].clone());
    d.fields.insert("printers".into(), queues["printers"].clone());
    let current = d.s("printer");
    if !current.is_empty() && !listed(d, &current) {
        forget_printer(d);
        let said = crate::i18n::tr(&app.ui.language, "The printer {name} is no longer available").replace("{name}", &current);
        d.fields.insert("status".into(), json!(said));
        d.announce_status = true;
    }
    if !listed(d, &current) {
        let next = system_printer(d);
        d.fields.insert("printer".into(), json!(next));
    }
    #[cfg(unix)]
    d.print_queue.forget();
}

/// A line above the sections: what the dialog has to say that isn't a refusal under the rows.
fn notice_row(text: String) -> Param {
    Param::custom("status", "", move |ui, _, _| Text::new(text.clone()).tone(Tone::Bad).sizing(Sizing::FillWidth).show(ui)).full_width()
}

/// The draft's settings as the rows hold them.
fn fields_of(d: &Dialog) -> DialogFields {
    let mut fields = DialogFields::default();
    for (key, value) in advanced::chosen(d) {
        fields.set(key, value);
    }
    for (key, value) in &d.fields {
        if value.is_null() || key.starts_with('_') || OWN_FIELDS.contains(&key.as_str()) {
            continue;
        }
        fields.set(key.as_str(), field_value(key, value));
    }
    marks_bleed::shown(d, &mut fields);
    fields
}

fn field_value(key: &str, value: &Value) -> FieldValue {
    match value {
        Value::Bool(on) => FieldValue::Bool(*on),
        Value::Number(n) => n.as_i64().map_or_else(|| FieldValue::Number(n.as_f64().unwrap_or_default()), FieldValue::Int),
        // The control channel may set the number as text.
        Value::String(text) if key == "copies" => text.trim().parse().map_or_else(|_| FieldValue::Text(text.clone()), FieldValue::Int),
        Value::String(text) => FieldValue::Text(text.clone()),
        other => FieldValue::Json(other.clone()),
    }
}

/// Puts the rows' edits of this pass, from `before` to `now`, into the draft. Returns whether there
/// were any.
fn write_back(d: &mut Dialog, before: &DialogFields, now: &DialogFields) -> bool {
    let mut edited = false;
    for (key, value) in now.iter().filter(|(key, value)| before.get(key) != Some(*value)) {
        let value = serde_json::to_value(value).unwrap_or_default();
        match advanced::keyword_of(key) {
            Some(keyword) => advanced::set_option(d, keyword, &value),
            None => {
                d.fields.insert(key.to_owned(), value);
            }
        }
        edited = true;
    }
    for (key, _) in before.iter().filter(|(key, _)| !now.contains(key)) {
        d.fields.remove(key);
        edited = true;
    }
    edited
}
