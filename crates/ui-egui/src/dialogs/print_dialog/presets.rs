//! Print › Print Preset: the menu of presets above the sections, Save Preset, and File › Print Presets, which prints with
//! one at once.
//!
//! A preset holds the settings a document keeps for print jobs, so what is chosen for one job (the printer and its
//! options, the pages, the destination) stays as it is when a preset is chosen, and is never saved in one.
//!
//! The draft notes what its settings were taken from ([`TAKEN`]). A preset is saved by the rule for the document's stored
//! settings ([`settings`]): a group whose result is what it was then stays as it was written there, known to this build or
//! not, and the other groups are written from the draft, whole.

use craft_ui::patterns::form_dialogs::Param;
use craft_ui::patterns::presets::{NamedPresetEvent, PresetError, PresetRow};
use designcraft_doc::OutputKind;
use designcraft_doc::presets::same_name;
use designcraft_engine::cmd::{
    DEFAULT_PRINT_PRESET, DOCUMENT_PRINT_SETTINGS, PrintOutput, print_preset_names, print_preset_warnings, print_stored_keys,
};
use designcraft_engine::presets::{Kind, KindOps as _, Source};
use serde_json::{Map, Value, json};

use super::names::Names;
use super::setup::{PaperChoice, paper_choice};
use super::{
    BOOKKEEPING, CARRIED, SectionSpec, blame, defaults, destination, document, draft, edited, general, host, kept_params, named_section, refusal,
    say, separations, settings,
};
use crate::DesignApp;
use crate::dialogs::{Dialog, marks_bleed};
use crate::i18n::tr;

/// The draft's field with the name of the chosen entry; empty when that is gone. Setting it chooses another.
pub(super) const FIELD: &str = "preset";
/// The draft's note of the entry its settings were taken from: `name`, its `settings` as they are stored, and what the
/// draft gave for them then (`shown`).
pub(super) const TAKEN: &str = "presetSettings";
/// The draft's field with the name of the preset File › Print Presets prints with; gone once the dialog shows.
pub(super) const DIRECT: &str = "_printWithPreset";
/// The draft's field for the question it waits on: `{act, name}`, with `replace` or `delete` as `act`.
const ASKED: &str = "_presetQuestion";
const REPLACE: &str = "replace";
const DELETE: &str = "delete";

/// The action of the button that opens the preset manager.
const DEFINE: &str = "presetsDefine";

const KIND: Kind<PrintOutput> = Kind::NEW;

/// The draft's fields that are chosen for one job or say what the dialog shows. The others are settings, which choosing a
/// preset replaces.
const OF_THE_JOB: [&str; 16] = [
    "printer",
    "printers",
    "defaultPrinter",
    "driverOptions",
    "destination",
    "passThrough",
    "section",
    "range",
    "pages",
    "layouts",
    "separateJobs",
    "separateSizes",
    "parentPages",
    "tileX",
    "tileY",
    FIELD,
];

/// Whether choosing a preset leaves the draft field `key`. The dialog's notes (`_…`) stay, but for those that stand for a
/// setting.
fn stays(key: &str) -> bool {
    OF_THE_JOB.contains(&key)
        || (BOOKKEEPING.contains(&key) && key != CARRIED && key != TAKEN)
        || (key.starts_with('_') && key != general::GUIDES && !separations::NOTES.contains(&key))
}

// ---------- the menu ----------

fn text(app: &DesignApp, s: &str) -> String {
    tr(&app.ui.language, s).to_owned()
}

/// What the menu lists: the entries, the one the settings are, and those that can't be renamed or deleted. The settings
/// stored with the document come first, for a dialog that has one.
pub(super) fn rows(app: &DesignApp, d: &Dialog) -> (Vec<PresetRow<String>>, Option<String>, Vec<String>) {
    let of_document = document(app, d).map(|_| PresetRow::item(DOCUMENT_PRINT_SETTINGS.to_owned(), text(app, DOCUMENT_PRINT_SETTINGS), 0));
    let presets = print_preset_names(&app.session).into_iter().map(|name| PresetRow::item(name.clone(), name, 0));
    (of_document.into_iter().chain(presets).collect(), held(d), vec![DOCUMENT_PRINT_SETTINGS.to_owned(), DEFAULT_PRINT_PRESET.to_owned()])
}

/// The button that opens the preset manager. craft-print's `PrintPresets::define` draws it beside the menu and asks for the
/// same action; this row goes once the pinned craft-libs has it.
pub(super) fn define_row(app: &DesignApp) -> Param {
    Param::content_line("printPresets", text(app, "Print Presets")).action(DEFINE, text(app, "Define…"))
}

/// Why no preset may have `name`, for the menu's name fields. The name of a saved preset passes: saving asks whether to
/// replace it.
pub(super) fn refuses(name: &str) -> Option<PresetError> {
    KIND.check_name(name).err().map(|_| PresetError::InvalidName)
}

/// The name of the entry the draft's settings are; `None` once one of them differs.
fn held(d: &Dialog) -> Option<String> {
    let taken = d.fields.get(TAKEN)?;
    let name = taken["name"].as_str().filter(|name| !name.is_empty())?;
    let now = settings::result(d);
    print_stored_keys().iter().all(|key| settings::same(&taken["shown"][*key], &now[*key])).then(|| name.to_owned())
}

/// The options of the preset the draft's settings were taken from that this build doesn't know, as a job that names the preset
/// warns of them. An edit of the settings doesn't change that the preset has them; settings stored with the document are no
/// preset's.
pub(super) fn warnings(app: &DesignApp, d: &Dialog) -> Vec<String> {
    let Some(taken) = d.fields.get(TAKEN) else { return Vec::new() };
    let of_preset = match taken["name"].as_str().unwrap_or_default() {
        "" => false,
        // Without settings of its own the document has the default preset's.
        DOCUMENT_PRINT_SETTINGS => stored(app, d).is_none(),
        _ => true,
    };
    taken["settings"].as_object().filter(|_| of_preset).map(print_preset_warnings).unwrap_or_default()
}

// ---------- choosing ----------

/// The settings of the preset `name` and its name as it is stored; none that isn't there.
pub(in crate::dialogs) fn preset(app: &DesignApp, name: &str) -> Option<(String, Map<String, Value>)> {
    let found = KIND.get(&app.session, "file.print", name, None).ok()?;
    let Some(Value::Object(settings)) = found.settings else { return None };
    Some((found.name, settings))
}

/// The print settings stored with the draft's document.
fn stored(app: &DesignApp, d: &Dialog) -> Option<Map<String, Value>> {
    document(app, d)?.doc.settings.output.get(OutputKind::Print).map(|settings| settings.0.clone())
}

/// What to say of the options `keys` that the dialog of the draft `d` shows otherwise than an entry has them: this build doesn't
/// know all of them or refuses them, or they contradict another one. Nothing for none.
pub(super) fn skipped(app: &mut DesignApp, d: &Dialog, keys: &[String]) -> Option<String> {
    if keys.is_empty() {
        return None;
    }
    let names = Names::of(app, d);
    let named: Vec<String> = keys.iter().map(|key| names.name(key).unwrap_or_else(|| key.clone())).collect();
    let said = text(app, "{n} option(s) could not be used: {keys}.");
    Some(said.replace("{n}", &keys.len().to_string()).replace("{keys}", &named.join(", ")))
}

/// Notes that the draft's settings are those of the entry `name`, stored as `settings`.
fn note(d: &mut Dialog, name: &str, settings: Map<String, Value>) {
    let shown = settings::result(d);
    d.fields.insert(FIELD.into(), json!(name));
    d.fields.insert(TAKEN.into(), json!({"name": name, "settings": settings, "shown": shown}));
}

/// Every setting back at its default; what is chosen for the job stays, as does a paper of the queue's own.
fn reset(app: &DesignApp, d: &mut Dialog) {
    let queue_paper = d.fields.get("paperSize").filter(|_| matches!(paper_choice(d), PaperChoice::Media(_))).cloned();
    d.fields.retain(|key, _| stays(key));
    if let Value::Object(defaults) = defaults() {
        for (key, value) in defaults {
            d.fields.entry(key).or_insert(value);
        }
    }
    if let Some(paper) = queue_paper {
        d.fields.insert("paperSize".into(), paper);
    }
    marks_bleed::open(d, document(app, d).map(|state| &*state.doc));
}

/// Takes what the draft gives now as what its entry gives: a choice made outside the dialog is no change of a setting.
pub(super) fn note_shown(d: &mut Dialog) {
    let shown = settings::result(d);
    if let Some(taken) = d.fields.get_mut(TAKEN) {
        taken["shown"] = shown;
    }
}

/// Makes the settings of the draft those of the entry `name`, stored as `settings`: a setting that `settings` leaves out is
/// at its default. Returns the keys of those that the dialog shows otherwise ([`skipped`]).
pub(super) fn take(app: &DesignApp, d: &mut Dialog, name: &str, settings: Map<String, Value>) -> Vec<String> {
    reset(app, d);
    let otherwise = settings::fill(&app.session, d, &settings);
    note(d, name, settings);
    otherwise.into_iter().map(|(key, _)| key).collect()
}

/// Notes what a new draft opens on: the settings stored with its document, which it holds already, else those of the
/// default preset.
pub(super) fn open(app: &mut DesignApp, d: &mut Dialog) {
    if let Some(settings) = stored(app, d) {
        note(d, DOCUMENT_PRINT_SETTINGS, settings);
        return;
    }
    let name = if document(app, d).is_some() { DOCUMENT_PRINT_SETTINGS } else { DEFAULT_PRINT_PRESET };
    let (default, settings) = preset(app, DEFAULT_PRINT_PRESET).unwrap_or_default();
    if settings.is_empty() {
        note(d, name, settings);
        return;
    }
    let keys = take(app, d, name, settings);
    if let Some(skipped) = skipped(app, d, &keys) {
        say(d, format!("{} {skipped}", text(app, "Print settings from the preset {name}.").replace("{name}", &default)));
    }
}

/// Chooses the entry `name`, whatever its case. What was chosen for the job stays, and the document is not changed.
pub(super) fn choose(app: &mut DesignApp, d: &mut Dialog, name: &str) -> Result<(), String> {
    let of_document = same_name(name, DOCUMENT_PRINT_SETTINGS) && document(app, d).is_some();
    let (shown, skipped) = if let Some(settings) = stored(app, d).filter(|_| of_document) {
        edited(d);
        reset(app, d);
        // Says itself what of them can't be used.
        settings::recall(app, d);
        note(d, DOCUMENT_PRINT_SETTINGS, settings);
        (text(app, DOCUMENT_PRINT_SETTINGS), None)
    } else {
        let asked = if of_document { DEFAULT_PRINT_PRESET } else { name };
        let (found, settings) =
            preset(app, asked).ok_or_else(|| text(app, "There is no print preset named {name}.").replace("{name}", name.trim()))?;
        let (name, shown) = if of_document { (DOCUMENT_PRINT_SETTINGS, text(app, DOCUMENT_PRINT_SETTINGS)) } else { (found.as_str(), found.clone()) };
        let keys = take(app, d, name, settings);
        let skipped = skipped(app, d, &keys);
        edited(d);
        (shown, skipped)
    };
    let mut said = vec![text(app, "Preset {name} applied.").replace("{name}", &shown)];
    said.extend(d.fields.get(host::NOTICE).and_then(Value::as_str).map(str::to_owned));
    said.extend(skipped);
    said.push(text(app, "Review the settings before printing."));
    say(d, said.join(" "));
    Ok(())
}

/// Chooses the entry that a script put into [`FIELD`]. One that isn't there leaves the settings as they are.
pub(super) fn settle(app: &mut DesignApp, d: &mut Dialog) -> Result<(), String> {
    let asked = d.s(FIELD);
    let taken = d.fields.get(TAKEN).and_then(|taken| taken["name"].as_str()).unwrap_or_default().to_owned();
    if asked.is_empty() || asked == taken {
        return Ok(());
    }
    choose(app, d, &asked).inspect_err(|_| {
        d.fields.insert(FIELD.into(), json!(taken));
    })
}

/// The entry the settings were taken from is gone or has other settings now: they belong to none.
fn let_go(d: &mut Dialog) {
    d.fields.insert(FIELD.into(), json!(""));
    if let Some(taken) = d.fields.get_mut(TAKEN) {
        taken["name"] = json!("");
    }
}

// ---------- saving ----------

/// Whether the user has a preset `name`.
pub(super) fn exists(app: &DesignApp, name: &str) -> bool {
    KIND.list(&app.session, false).iter().any(|preset| preset.source == Source::User && same_name(&preset.name, name))
}

/// The first section whose settings can't be read, and why. The pages are not saved, so they may be anything.
pub(super) fn objection(d: &Dialog) -> Option<(&'static SectionSpec, String)> {
    let mut d = d.clone();
    d.fields.insert("range".into(), json!("all"));
    d.fields.insert("parentPages".into(), json!(false));
    refusal(&d)
}

/// Saves the settings of the draft as the preset `name`, which they are then. Returns the name and how many options it has.
/// The command gets the draft's settings whole, with the names of those that stay as they were where the draft took them
/// from.
pub(super) fn save(app: &mut DesignApp, d: &mut Dialog, name: &str, replace: bool) -> Result<(String, usize), String> {
    let taken = d.fields.get(TAKEN).cloned().unwrap_or_default();
    let from = taken["settings"].as_object().cloned().unwrap_or_default();
    let keep = settings::kept(d, &taken["shown"], &from);
    let settings = settings::to_store(d, &kept_params(app, d));
    let params = json!({"kind": KIND.id(), "name": name, "settings": settings, "replace": replace, "keep": keep, "from": from});
    let saved = app.run("preset.save", params)?;
    let name = saved["name"].as_str().unwrap_or(name).to_owned();
    let settings = preset(app, &name).map(|(_, settings)| settings).unwrap_or_default();
    let count = settings.len();
    note(d, &name, settings);
    Ok((name, count))
}

/// Save Preset of the Print dialog.
fn save_as(app: &mut DesignApp, d: &mut Dialog, name: &str, replace: bool) {
    if let Some((spec, why)) = objection(d) {
        blame(d, Some(spec), &why);
        return;
    }
    if !replace && exists(app, name) {
        ask(d, REPLACE, name);
        return;
    }
    match save(app, d, name, replace) {
        Ok((name, count)) => {
            let kept = text(app, "It has {n} options; the printer, pages and layouts are not saved.").replace("{n}", &count.to_string());
            say(d, format!("{} {kept}", text(app, "Saved preset {name}.").replace("{name}", &name)));
        }
        Err(why) => {
            blame(d, named_section(&why), &why);
        }
    }
}

/// Does what the user asked for in the menu.
pub(super) fn event(app: &mut DesignApp, d: &mut Dialog, event: NamedPresetEvent<String>) {
    edited(d);
    match event {
        NamedPresetEvent::Apply(name) => {
            if let Err(why) = choose(app, d, &name) {
                blame(d, None, &why);
            }
        }
        NamedPresetEvent::Create { name, .. } => save_as(app, d, name.trim(), false),
        NamedPresetEvent::Rename { key, text: name, .. } => rename(app, d, &key, &name),
        NamedPresetEvent::Delete(name) => ask(d, DELETE, &name),
        _ => {}
    }
}

fn rename(app: &mut DesignApp, d: &mut Dialog, from: &str, to: &str) {
    match app.run("preset.rename", json!({"kind": KIND.id(), "name": from, "newName": to})) {
        Ok(renamed) => {
            let to = renamed["name"].as_str().unwrap_or(to).to_owned();
            if d.s(FIELD) == from {
                d.fields.insert(FIELD.into(), json!(to));
                if let Some(taken) = d.fields.get_mut(TAKEN) {
                    taken["name"] = json!(to);
                }
            }
            let said = text(app, "Renamed {name} to {newName}.").replace("{name}", from).replace("{newName}", &to);
            say(d, with_warning(said, &renamed));
        }
        Err(why) => {
            blame(d, None, &why);
        }
    }
}

fn delete(app: &mut DesignApp, d: &mut Dialog, name: &str) {
    match app.run("preset.delete", json!({"kind": KIND.id(), "names": [name]})) {
        Ok(deleted) => {
            if same_name(&d.s(FIELD), name) {
                let_go(d);
            }
            say(d, with_warning(text(app, "Deleted {name}.").replace("{name}", name), &deleted));
        }
        Err(why) => {
            blame(d, None, &why);
        }
    }
}

fn with_warning(said: String, result: &Value) -> String {
    match result["warning"].as_str() {
        Some(warning) => format!("{said} {warning}"),
        None => said,
    }
}

// ---------- the questions ----------

fn ask(d: &mut Dialog, act: &str, name: &str) {
    d.fields.insert(ASKED.into(), json!({"act": act, "name": name}));
}

/// Asks before the preset `name` is replaced; answered by [`take_replace`] or in [`question`].
pub(super) fn ask_replace(d: &mut Dialog, name: &str) {
    ask(d, REPLACE, name);
}

/// Whether the draft waited on replacing the preset `name`: confirming it again is the answer.
pub(super) fn take_replace(d: &mut Dialog, name: &str) -> bool {
    d.fields.remove(ASKED).is_some_and(|asked| asked["act"] == REPLACE && asked["name"].as_str().is_some_and(|asked| same_name(asked, name)))
}

/// The words of the question about replacing the preset `name`.
pub(super) fn replace_question(app: &DesignApp, name: &str) -> String {
    text(app, "A preset named {name} exists. Replace it?").replace("{name}", name)
}

/// Shows the question the draft waits on, over its dialog. Returns the preset it is about and whether to go ahead, once
/// the user has answered.
pub(super) fn question(app: &DesignApp, ctx: &egui::Context, d: &Dialog) -> Option<(String, bool)> {
    let asked = d.fields.get(ASKED)?;
    let name = asked["name"].as_str().unwrap_or_default().to_owned();
    let (title, question, accept) = if asked["act"] == DELETE {
        ("Delete Presets", text(app, "Delete {name}? This can't be undone. Export it first to keep a copy.").replace("{name}", &name), "Delete")
    } else {
        ("Replace Preset", replace_question(app, &name), "Replace")
    };
    let id = egui::Id::unique("designcraft_print_preset_question");
    let yes = crate::presets_dialog::confirm_over(ctx, &app.ui.language, id, title, question, accept)?;
    Some((name, yes))
}

/// [`question`] of the Print dialog, and what follows the answer.
pub(super) fn answer(app: &mut DesignApp, ctx: &egui::Context, d: &mut Dialog) {
    let deletes = d.fields.get(ASKED).is_some_and(|asked| asked["act"] == DELETE);
    let Some((name, yes)) = question(app, ctx, d) else { return };
    d.fields.remove(ASKED);
    match (yes, deletes) {
        (true, true) => delete(app, d, &name),
        (true, false) => save_as(app, d, &name, true),
        (false, _) => {}
    }
    ctx.request_repaint();
}

// ---------- the manager ----------

/// The button that opens the preset manager, which holds the draft and gives it back; whether `id` is its action.
pub(super) fn act(app: &mut DesignApp, d: &mut Dialog, id: &str) -> bool {
    if id != DEFINE {
        return false;
    }
    let chosen = d.s(FIELD);
    if let Err(why) = crate::presets_dialog::open(app, KIND.id(), Some(&chosen), Some(d.clone())) {
        blame(d, None, &why);
    }
    true
}

/// The draft comes back from the preset manager, where the preset it was taken from may have changed.
pub(crate) fn returned(app: &DesignApp, d: &mut Dialog) {
    let taken = d.fields.get(TAKEN).cloned().unwrap_or_default();
    let name = taken["name"].as_str().filter(|name| !name.is_empty() && *name != DOCUMENT_PRINT_SETTINGS);
    let Some(name) = name else { return };
    match preset(app, name) {
        None => {
            let_go(d);
            say(d, text(app, "Preset {name} was removed").replace("{name}", name));
        }
        Some((_, settings)) if Some(&settings) != taken["settings"].as_object() => let_go(d),
        Some(_) => {}
    }
}

// ---------- printing at once ----------

/// `file.printWithPreset {name}`: prints the document with the preset, on the printer used last, without the dialog. The
/// dialog opens with the preset when something must be said first or the job is refused. The document keeps its own settings.
pub(crate) fn print_command(app: &mut DesignApp, p: &Value) -> Result<Value, String> {
    const COMMAND: &str = "file.printWithPreset";
    let name = p.get("name").and_then(Value::as_str).ok_or_else(|| format!("{COMMAND}: `name` is the name of a print preset"))?;
    if app.session.active().is_none() {
        return Err(format!("{COMMAND}: no document is open"));
    }
    let Some((name, _)) = preset(app, name) else {
        return Err(format!("{COMMAND}: unknown print preset `{}` (one of {})", name.trim(), print_preset_names(&app.session).join(", ")));
    };
    crate::dialogs::cancel(app);
    let mut d = draft(app, json!({"section": general::SECTION.id}));
    d.fields.remove(destination::FIELD);
    choose(app, &mut d, &name)?;
    d.fields.insert(DIRECT.into(), json!(name));
    app.ui.dialog = Some(d);
    crate::dialogs::confirm(app)
}

/// The preset the draft prints with, without having been shown.
pub(super) fn direct(d: &Dialog) -> Option<&str> {
    d.fields.get(DIRECT)?.as_str()
}

/// The parameters of a print with the preset `name`: the command reads the preset itself, so it refuses what it can't use
/// and names what it leaves out.
pub(super) fn direct_params(app: &DesignApp, d: &Dialog, name: &str) -> Value {
    let printer = d.s("printer");
    let mut params = json!({"preset": name, "printer": if printer.is_empty() { Value::Null } else { json!(printer) }});
    general::settle_params(app, d, &mut params);
    params
}
