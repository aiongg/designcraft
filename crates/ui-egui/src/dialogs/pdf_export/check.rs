//! Check Before Export, the first group of the Summary: what `file.exportCheck` finds for the settings shown, with a
//! button for what can be fixed from here. It informs; only what the export itself refuses keeps Export off.
//!
//! The check runs on a thread ([`ExportCheck`]): linked files can be on a slow share, and Estimate Size makes the whole
//! file. It is asked again [`DEBOUNCE`] seconds after the last change of the settings or the document. What it found before stays
//! until then.

use std::hash::{DefaultHasher, Hash as _, Hasher as _};

use craft_theme::variant::Tone;
use craft_ui_widgets::buttons::Button;
use craft_ui_widgets::contract::{Politeness, Props as _, Show as _, ShowContainer as _, Sizing, announce, clicked};
use craft_ui_widgets::display::Text;
use craft_ui_widgets::layout_components::Stack;
use designcraft_engine::cmd::{ExportCheck, LinkListChecks, pdf_preset_workflow};
use egui::Ui;
use serde_json::{Value, json};

use super::ID;
use super::model;
use crate::DesignApp;
use crate::dialogs::Dialog;
use crate::i18n::tr;

/// The field of the workflow chosen in the group; empty while the check infers it. It goes with the dialog.
pub(super) const WORKFLOW: &str = "checkWorkflow";
pub(super) const WORKFLOWS: [(&str, &str); 3] = [("print", "Print"), ("screen", "Screen"), ("review", "Review")];

/// Seconds without a change before the check runs.
const DEBOUNCE: f64 = 0.3;

/// The check of the open dialog.
#[derive(Default)]
pub(crate) struct Check {
    /// The settings and document it is about.
    key: u64,
    /// When it runs next, in the interface's time.
    due: Option<f64>,
    running: Option<Running>,
    found: Option<Found>,
    /// Estimate Size was pressed for these settings.
    estimate: bool,
    /// The count last said, so that a change away from the focus is announced.
    said: Option<usize>,
    /// The linked files read so far.
    files: LinkListChecks,
}

struct Running {
    key: u64,
    estimates: bool,
    /// The settings changed since: its result is for nobody.
    stopped: bool,
    check: ExportCheck,
}

/// What a check found.
#[derive(Clone, Default)]
pub(super) struct Found {
    pub workflow: String,
    pub items: Vec<Item>,
}

#[derive(Clone)]
pub(super) struct Item {
    pub id: String,
    severity: String,
    pub message: String,
    action: Option<Value>,
}

impl Item {
    fn of(v: &Value) -> Self {
        let text = |key: &str| v[key].as_str().unwrap_or_default().to_owned();
        Item { id: text("id"), severity: text("severity"), message: text("message"), action: v.get("action").cloned() }
    }
}

impl Found {
    /// How many items are to be fixed.
    pub fn to_fix(&self) -> usize {
        self.items.iter().filter(|item| item.severity != "info").count()
    }
}

/// What the group shows.
#[derive(Clone, Default)]
pub(super) struct Shown {
    /// `None` until the first check has ended.
    pub found: Option<Found>,
    pub estimating: bool,
}

/// The parameters of the check of `d`. A held preset for a screen or a review says what the file is for, also once its settings
/// were changed: only another preset or a choice in the group changes that. For any other, the check infers it.
fn params(app: &DesignApp, d: &Dialog) -> Value {
    let mut p = super::summary_params(app, d);
    let chosen = d.s(WORKFLOW);
    if !chosen.is_empty() {
        p["workflow"] = json!(chosen);
    } else if let Some(held) = pdf_preset_workflow(&app.session, &d.s("preset")).filter(|held| *held != "print") {
        p["workflow"] = json!(held);
    }
    p
}

/// Brings the check of the open dialog `d` up to date and says what to show of it: nothing for a book, whose documents
/// aren't open, and for the preset editor.
pub(super) fn update(app: &mut DesignApp, ctx: &egui::Context, d: &Dialog) -> Option<Shown> {
    if d.b("book") || super::is_editor(d) {
        app.export_check = None;
        return None;
    }
    let uid = app.session.active()?.uid;
    let params = params(app, d);
    let mut hasher = DefaultHasher::new();
    // Only the hash is kept: the parameters can hold passwords. Opening the Summary looks at the files again.
    (params.to_string(), d.s("section") == "summary", designcraft_color::cms::generation()).hash(&mut hasher);
    app.session.active().map(|st| (st.uid, st.identity_epoch, st.revision)).hash(&mut hasher);
    // Links found missing or put back, and the end of the check a document's opening starts.
    (designcraft_doc::asset_data::link_generation(), app.link_problems(uid).is_none()).hash(&mut hasher);
    let key = hasher.finish();
    let now = ctx.input(|i| i.time);

    let mut check = app.export_check.take().unwrap_or_default();
    if check.key != key || check.found.is_none() && check.running.is_none() && check.due.is_none() {
        // The first check of a dialog doesn't wait: nothing is shown yet.
        let wait = if check.found.is_some() { DEBOUNCE } else { 0.0 };
        (check.key, check.due, check.estimate) = (key, Some(now + wait), false);
    }
    if let Some(end) = check.running.as_ref().and_then(|running| running.check.end()) {
        check.files = end.files;
        if let Some(running) = check.running.take().filter(|running| running.key == key && !running.stopped) {
            check.estimate &= !running.estimates;
            check.found = Some(found(end.result, &app.ui.language));
        }
    }
    if let Some(due) = check.due {
        if now < due {
            ctx.request_repaint_after(std::time::Duration::from_secs_f64(due - now));
        } else if let Some(running) = check.running.as_mut() {
            // One at a time: on a share that doesn't answer, each would wait on a thread of its own. This one wakes the
            // window when it ends.
            if running.key != key {
                running.stopped = true;
                running.check.stop();
            }
        } else {
            let files = std::mem::take(&mut check.files);
            check.due = None;
            let estimates = check.estimate;
            let mut params = params;
            params["estimate"] = json!(estimates);
            let wake = ctx.clone();
            match ExportCheck::start(&app.session, params, files, move || wake.request_repaint()) {
                Ok(started) => check.running = Some(Running { key, estimates, stopped: false, check: started }),
                Err(e) => check.found = Some(found(Err(e.to_string()), &app.ui.language)),
            }
        }
    }
    let settled = check.running.is_none() && check.due.is_none();
    if let Some(count) = check.found.as_ref().map(Found::to_fix).filter(|_| settled) {
        if check.said.is_some_and(|said| said != count) {
            announce(ctx, to_fix_text(&app.ui.language, count), Politeness::Polite);
        }
        check.said = Some(count);
    }
    let shown = Shown { found: check.found.clone(), estimating: check.estimate };
    app.export_check = Some(check);
    Some(shown)
}

/// The result of a check as the group shows it. One that was refused is one error, in the engine's words.
fn found(result: Result<Value, String>, lang: &str) -> Found {
    match result {
        Ok(r) => Found {
            workflow: r["workflow"].as_str().unwrap_or("print").to_owned(),
            items: r["items"].as_array().into_iter().flatten().map(Item::of).collect(),
        },
        Err(e) => Found {
            workflow: "print".into(),
            items: vec![Item { id: "refused".into(), severity: "error".into(), message: tr(lang, &e).to_owned(), action: None }],
        },
    }
}

fn to_fix_text(lang: &str, count: usize) -> String {
    match count {
        0 => tr(lang, "Nothing to fix.").to_owned(),
        1 => tr(lang, "1 item to fix").to_owned(),
        n => tr(lang, "{n} items to fix").replace("{n}", &n.to_string()),
    }
}

/// The Summary's name in the section list, with the count of what is to be fixed. `None` for the plain name.
pub(super) fn section_name(lang: &str, shown: Option<&Shown>) -> Option<String> {
    let count = shown?.found.as_ref()?.to_fix();
    (count > 0).then(|| tr(lang, "Summary ({n} to fix)").replace("{n}", &count.to_string()))
}

/// Draws the items of `shown` and Estimate Size. The id of the item whose button was pressed, or [`ESTIMATE`].
/// `stops`: the export is refused as the settings are.
pub(super) fn rows(ui: &mut Ui, lang: &str, shown: &Shown, stops: bool) -> Option<String> {
    let mut pressed = None;
    let muted = |ui: &mut Ui, text: &str| super::view::note(ui, tr(lang, text));
    let Some(found) = &shown.found else {
        muted(ui, "Checking\u{2026}");
        return None;
    };
    if found.to_fix() == 0 {
        Text::new(tr(lang, "Nothing to fix.").to_owned()).sizing(Sizing::FillWidth).show(ui);
    }
    for (at, item) in found.items.iter().enumerate() {
        Stack::new().id_salt(("pdf_export_check_item", at)).fill_width().show(ui, |ui, _| {
            let (word, tone) = match item.severity.as_str() {
                "error" => ("Error", Some(Tone::Bad)),
                "warning" => ("Warning", Some(Tone::Warn)),
                _ => ("Info", None),
            };
            let text = Text::new(format!("{}: {}", tr(lang, word), tr(lang, &item.message))).sizing(Sizing::FillWidth);
            match tone {
                Some(tone) => text.tone(tone).show(ui),
                None => text.show(ui),
            };
            let label = item.action.as_ref().and_then(|action| action["label"].as_str());
            if let Some(label) = label
                && clicked(&Button::new(tr(lang, label).to_owned()).id_salt(("pdf_export_check", at)).show(ui))
            {
                pressed = Some(item.id.clone());
            }
        });
    }
    if found.workflow == "screen" {
        let label = tr(lang, if shown.estimating { "Estimating\u{2026}" } else { "Estimate Size" }).to_owned();
        if clicked(&Button::new(label).enabled(!shown.estimating).id_salt("pdf_export_estimate").show(ui)) {
            pressed = Some(ESTIMATE.to_owned());
        }
    }
    if !stops {
        muted(ui, "Nothing here stops the export.");
    }
    pressed
}

/// What [`rows`] answers for the Estimate Size button: no item has this id.
pub(super) const ESTIMATE: &str = "";

/// `app.exportCheckEstimate`: makes the file of the open dialog's settings in memory, for its size.
pub(crate) fn estimate(app: &mut DesignApp) -> Result<Value, String> {
    let open = app.ui.dialog.as_ref().is_some_and(|d| d.id == ID);
    let check = app.export_check.as_mut().filter(|_| open).ok_or("app.exportCheckEstimate: Export PDF is not open")?;
    check.estimate = true;
    check.due = Some(0.0);
    Ok(Value::Null)
}

/// `app.exportCheckAction`: what the button of the item `id` does. A dialog it opens has Export PDF under it, which shows again
/// when that one closes.
pub(crate) fn act(app: &mut DesignApp, p: &Value) -> Result<Value, String> {
    let id = p.get("id").and_then(Value::as_str).ok_or("app.exportCheckAction: `id` is missing")?;
    if app.ui.dialog.as_ref().is_none_or(|d| d.id != ID) {
        return Err("app.exportCheckAction: Export PDF is not open".into());
    }
    let items = app.export_check.as_ref().and_then(|check| check.found.as_ref()).map(|found| found.items.as_slice()).unwrap_or_default();
    let action = items.iter().find(|item| item.id == id).and_then(|item| item.action.clone());
    let action = action.ok_or_else(|| format!("app.exportCheckAction: no item `{id}` has a button now"))?;
    if let (Some(options), Some(d)) = (action["options"].as_object(), app.ui.dialog.as_mut()) {
        model::fill(d, options);
        return Ok(Value::Null);
    }
    match action["command"].as_str().unwrap_or_default() {
        // Asks first when it would replace edits made in the layout.
        "links.update" => {
            crate::panels::properties::update_links(app, action["params"].clone());
            Ok(Value::Null)
        }
        "layout.documentSetup" => {
            crate::dialogs::open_document_setup(app);
            Ok(Value::Null)
        }
        command => app.run(command, action["params"].clone()),
    }
}
