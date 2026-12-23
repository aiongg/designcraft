//! Print › Print Preset: the menu of presets above the sections, Save Preset, and File › Print Presets, which prints with
//! one at once.
//!
//! A preset holds the settings a document keeps for print jobs, and the printer with the paper of its own. What is chosen for
//! one job (the pages, the printer's other options) stays as it is when a preset is chosen, and is never saved in one. A preset
//! without a printer leaves the printer as it is, as does one whose printer isn't there.
//!
//! The draft notes what its settings were taken from ([`TAKEN`]). A preset is saved by the rule for the document's stored
//! settings ([`settings`]): a group whose result is what it was then stays as it was written there, known to this build or
//! not, and the other groups are written from the draft, whole.

use craft_ui::patterns::presets::{NamedPresetEvent, PresetError, PresetRow};
use designcraft_doc::OutputKind;
use designcraft_doc::presets::same_name;
use designcraft_engine::cmd::{DEFAULT_PRINT_PRESET, PrintOutput, print_preset_names, print_preset_warnings, print_stored_keys};
use designcraft_engine::presets::{Kind, KindOps as _, Source};
use serde_json::{Map, Value, json};

use super::names::Names;
use super::setup::{self, PaperChoice, paper_choice};
use super::{
    BOOKKEEPING, CARRIED, PRINTER_CHOSEN, SectionSpec, blame, defaults, destination, document, draft, edited, forget_printer, general, host, listed,
    named_section, print_seed, refusal, say, scope, separations, settings,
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
/// The draft's note of the printer it had before a preset chose one that nobody has looked for yet: `{printer, chosen,
/// destination}`.
const BEFORE: &str = "_printerBefore";
/// The draft's field for the question it waits on: `{act, name}`, with `replace` or `delete` as `act`.
const ASKED: &str = "_presetQuestion";
const REPLACE: &str = "replace";
const DELETE: &str = "delete";

/// The settings of a preset that no document keeps, as `file.print` names them: the printer, and the paper of its own.
const PRINTER: &str = "printer";
const MEDIA: &str = "media";

const KIND: Kind<PrintOutput> = Kind::NEW;

/// The draft's fields that are chosen for one job or say what the dialog shows, and the printer, which [`take_printer`] sees
/// to. The others are settings, which choosing a preset replaces.
const OF_THE_JOB: [&str; 15] = [
    PRINTER,
    "printers",
    "defaultPrinter",
    "driverOptions",
    "destination",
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

/// What the menu lists: the entries, the one the settings are, and those that can't be renamed or deleted.
pub(super) fn rows(app: &DesignApp, d: &Dialog) -> (Vec<PresetRow<String>>, Option<String>, Vec<String>) {
    let presets = print_preset_names(&app.session).into_iter().map(|name| PresetRow::item(name.clone(), name, 0));
    (presets.collect(), held(d), vec![DEFAULT_PRINT_PRESET.to_owned()])
}

/// Why no preset may have `name`, for the menu's name fields. The name of a saved preset passes: saving asks whether to
/// replace it.
pub(super) fn refuses(name: &str) -> Option<PresetError> {
    KIND.check_name(name).err().map(|_| PresetError::InvalidName)
}

/// What the draft gives for the settings a preset holds. A job for a file has no printer.
fn result(d: &Dialog) -> Value {
    let mut result = settings::result(d);
    let printer = Some(d.s(PRINTER)).filter(|name| !name.is_empty() && !destination::to_file(d));
    let paper = match paper_choice(d) {
        PaperChoice::Media(key) if printer.is_some() => Some(key),
        _ => None,
    };
    result[PRINTER] = json!(printer);
    result[MEDIA] = json!(paper);
    result
}

/// Whether the results `a` and `b` are the same for each of `keys`.
fn agree(a: &Value, b: &Value, keys: &[&str]) -> bool {
    keys.iter().all(|key| settings::same(&a[*key], &b[*key]))
}

/// The name of the entry the draft's settings are; `None` once one of them differs. An entry without a printer is for any.
fn held(d: &Dialog) -> Option<String> {
    let taken = d.fields.get(TAKEN)?;
    let name = taken["name"].as_str().filter(|name| !name.is_empty())?;
    let (shown, now) = (&taken["shown"], result(d));
    let of_printer = taken["settings"][PRINTER].is_null() || agree(shown, &now, &[PRINTER]);
    (of_printer && agree(shown, &now, &[MEDIA]) && agree(shown, &now, print_stored_keys())).then(|| name.to_owned())
}

/// The options of the preset the draft's settings were taken from that this build doesn't know, as a job that names the preset
/// warns of them. An edit of the settings doesn't change that the preset has them; settings stored with the document are no
/// preset's.
pub(super) fn warnings(d: &Dialog) -> Vec<String> {
    let Some(taken) = d.fields.get(TAKEN).filter(|taken| taken["name"] != "") else { return Vec::new() };
    taken["settings"].as_object().map(print_preset_warnings).unwrap_or_default()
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

/// `settings` without the printer and its paper: what a document can keep of them.
pub(super) fn without_printer(settings: &Map<String, Value>) -> Map<String, Value> {
    settings.iter().filter(|(key, _)| ![PRINTER, MEDIA].contains(&key.as_str())).map(|(key, value)| (key.clone(), value.clone())).collect()
}

/// The names of the settings `keys` in the dialog of the draft `d`.
fn named(app: &mut DesignApp, d: &Dialog, keys: &[String]) -> String {
    let names = Names::of(app, d);
    let named: Vec<String> = keys.iter().map(|key| names.name(key).unwrap_or_else(|| key.clone())).collect();
    named.join(", ")
}

/// What to say of the options `keys` of the entry the draft `d` was taken from that its dialog shows otherwise than the entry
/// has them: this build doesn't know all of them or refuses them, they contradict another one, or the printer isn't there.
/// Nothing for none.
pub(super) fn skipped(app: &mut DesignApp, d: &Dialog, keys: &[String]) -> Option<String> {
    let missing = d.fields.get(TAKEN).and_then(|taken| taken["settings"][PRINTER].as_str()).filter(|_| keys.iter().any(|key| key == PRINTER));
    let missing = missing.map(|name| missing_printer(&app.ui.language, name));
    let others: Vec<String> = keys.iter().filter(|key| missing.is_none() || *key != PRINTER).cloned().collect();
    let mut said = Vec::new();
    if !others.is_empty() {
        let named = named(app, d, &others);
        let text = text(app, "{n} option(s) could not be used: {keys}.");
        said.push(text.replace("{n}", &others.len().to_string()).replace("{keys}", &named));
    }
    said.extend(missing);
    (!said.is_empty()).then(|| said.join(" "))
}

fn missing_printer(lang: &str, name: &str) -> String {
    tr(lang, "The preset's printer {name} isn't available, so the preset doesn't change the printer.").replace("{name}", name)
}

/// Notes that the draft's settings are those of the entry `name`, stored as `settings`; an empty name for settings that are no
/// preset's.
fn note(d: &mut Dialog, name: &str, settings: Map<String, Value>) {
    let shown = result(d);
    d.fields.insert(FIELD.into(), json!(name));
    d.fields.insert(TAKEN.into(), json!({"name": name, "settings": settings, "shown": shown}));
}

/// Every setting back at its default; what is chosen for the job stays, as does the printer.
fn reset(app: &DesignApp, d: &mut Dialog) {
    d.fields.retain(|key, _| stays(key));
    if let Value::Object(defaults) = defaults() {
        for (key, value) in defaults {
            d.fields.entry(key).or_insert(value);
        }
    }
    marks_bleed::open(d, document(app, d).map(|state| &*state.doc));
}

/// Takes what the draft gives now as what its entry gives: a choice made outside the dialog is no change of a setting.
pub(super) fn note_shown(d: &mut Dialog) {
    let shown = result(d);
    if let Some(taken) = d.fields.get_mut(TAKEN) {
        taken["shown"] = shown;
    }
}

/// The printer doesn't offer the paper `key` any more, which the draft had: when its entry chose both, that is no change of a
/// setting.
pub(super) fn paper_gone(d: &mut Dialog, key: &str) {
    let printer = result(d)[PRINTER].clone();
    if let Some(taken) = d.fields.get_mut(TAKEN)
        && taken["shown"][PRINTER] == printer
        && taken["shown"][MEDIA] == key
    {
        taken["shown"][MEDIA] = Value::Null;
    }
}

/// [`note_shown`] for the printer and its paper only: what the system answered about them is no change of a setting.
pub(super) fn note_printer(d: &mut Dialog) {
    let now = result(d);
    if let Some(taken) = d.fields.get_mut(TAKEN) {
        for key in [PRINTER, MEDIA] {
            taken["shown"][key] = now[key].clone();
        }
    }
}

/// Makes the settings of the draft those of the entry `name`, stored as `settings`: a setting that `settings` leaves out is
/// at its default, a printer left out stays. Returns the keys of those that the dialog shows otherwise ([`skipped`]).
pub(super) fn take(app: &DesignApp, d: &mut Dialog, name: &str, settings: Map<String, Value>) -> Vec<String> {
    reset(app, d);
    let mut otherwise: Vec<String> = settings::fill(&app.session, d, &without_printer(&settings)).into_iter().map(|(key, _)| key).collect();
    otherwise.extend(take_printer(d, &settings).into_iter().map(str::to_owned));
    note(d, name, settings);
    scope::settings_replaced(d);
    otherwise
}

/// Chooses the printer that `settings` name, and the paper of its own. A printer that the system doesn't list leaves the
/// draft's; one that nobody has looked for yet gives way again in [`take_back_printer`] if it isn't there. Returns the keys of
/// what the draft can't have.
fn take_printer(d: &mut Dialog, settings: &Map<String, Value>) -> Vec<&'static str> {
    printer_picked(d);
    let text = |key: &str| settings.get(key).and_then(Value::as_str).filter(|name| !name.trim().is_empty());
    let given = |key: &&'static str| settings.get(*key).is_some_and(|value| !value.is_null());
    let Some(printer) = text(PRINTER) else { return [PRINTER, MEDIA].into_iter().filter(given).collect() };
    if d.s(PRINTER) != printer || destination::to_file(d) {
        let looked_for = d.fields.get("printers").is_some_and(Value::is_array);
        if looked_for && !listed(d, printer) {
            return vec![PRINTER];
        }
        if !looked_for {
            let before = json!({"printer": d.s(PRINTER), "chosen": d.b(PRINTER_CHOSEN), "destination": d.fields.get(destination::FIELD)});
            d.fields.insert(BEFORE.into(), before);
        }
        d.fields.remove(destination::FIELD);
        if d.s(PRINTER) != printer {
            forget_printer(d);
            d.fields.insert(PRINTER.into(), json!(printer));
        }
    }
    d.fields.insert(PRINTER_CHOSEN.into(), json!(true));
    match text(MEDIA) {
        // Only a CUPS queue takes a paper by its key.
        Some(paper) if cfg!(unix) => setup::choose_media(d, paper),
        _ => return [MEDIA].into_iter().filter(given).collect(),
    }
    Vec::new()
}

/// Someone else than a preset chose the draft's printer, which stays then.
pub(super) fn printer_picked(d: &mut Dialog) {
    d.fields.remove(BEFORE);
}

/// The system has listed its printers. When the one a preset chose isn't among them, the draft gets back what it had, and says
/// so. Returns whether it did.
pub(super) fn take_back_printer(lang: &str, d: &mut Dialog) -> bool {
    let Some(before) = d.fields.remove(BEFORE) else { return false };
    let missing = d.s(PRINTER);
    if listed(d, &missing) {
        return false;
    }
    let notice = d.s(host::NOTICE);
    forget_printer(d);
    d.fields.insert(PRINTER.into(), before["printer"].clone());
    d.fields.insert(PRINTER_CHOSEN.into(), before["chosen"].clone());
    if !before["destination"].is_null() {
        d.fields.insert(destination::FIELD.into(), before["destination"].clone());
    }
    say(d, format!("{notice} {}", missing_printer(lang, &missing)).trim().to_owned());
    true
}

/// The preset that the draft's settings, those `stored` with its document, equal: the first one of the menu that gives every
/// setting as the draft has it, and the printer. Settings that the dialog can't show whole equal none.
fn equal(app: &DesignApp, d: &Dialog, stored: &Map<String, Value>) -> Option<(String, Map<String, Value>)> {
    let mut blank = d.clone();
    reset(app, &mut blank);
    let whole = |settings: &Map<String, Value>| settings::shown_by(&app.session, &blank, settings).1.is_empty();
    if !whole(stored) {
        return None;
    }
    let now = result(d);
    print_preset_names(&app.session).into_iter().find_map(|name| {
        let (name, settings) = preset(app, &name)?;
        let options = without_printer(&settings);
        let mut filled = blank.clone();
        print_seed(&mut filled, &Value::Object(options.clone()));
        let gives = |key: &str| settings.get(key).cloned().unwrap_or_default();
        let of_printer = gives(PRINTER).is_null() || gives(PRINTER) == now[PRINTER];
        let equal = of_printer && gives(MEDIA) == now[MEDIA] && agree(&settings::result(&filled), &now, print_stored_keys()) && whole(&options);
        equal.then_some((name, settings))
    })
}

/// Notes what a new draft opens on: the settings stored with its document, which it holds already, else those of the
/// default preset. The menu shows the preset that they are.
pub(super) fn open(app: &mut DesignApp, d: &mut Dialog) {
    if let Some(stored) = stored(app, d) {
        let (name, settings) = equal(app, d, &stored).unwrap_or_else(|| (String::new(), stored));
        note(d, &name, settings);
        return;
    }
    let (default, settings) = preset(app, DEFAULT_PRINT_PRESET).unwrap_or_else(|| (DEFAULT_PRINT_PRESET.to_owned(), Map::new()));
    if settings.is_empty() {
        note(d, &default, settings);
        return;
    }
    let keys = take(app, d, &default, settings);
    if let Some(skipped) = skipped(app, d, &keys) {
        say(d, format!("{} {skipped}", text(app, "Print settings from the preset {name}.").replace("{name}", &default)));
    }
}

/// Chooses the preset `name`, whatever its case. What was chosen for the job stays, and the document is not changed.
pub(super) fn choose(app: &mut DesignApp, d: &mut Dialog, name: &str) -> Result<(), String> {
    let (name, settings) =
        preset(app, name).ok_or_else(|| text(app, "There is no print preset named {name}.").replace("{name}", name.trim()))?;
    let keys = take(app, d, &name, settings);
    let skipped = skipped(app, d, &keys);
    edited(d);
    let mut said = vec![text(app, "Preset {name} applied.").replace("{name}", &name)];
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

/// A preset as it was saved.
pub(super) struct Saved {
    pub(super) name: String,
    /// How many options it has.
    options: usize,
    /// What to say of the options it keeps that the dialog can't use, if there are any.
    pub(super) unused: Option<String>,
}

/// Saves the settings of the draft as the preset `name`, which they are then. The command gets the draft's settings whole, with
/// the names of those that stay as they were where the draft took them from.
pub(super) fn save(app: &mut DesignApp, d: &mut Dialog, name: &str, replace: bool) -> Result<Saved, String> {
    let taken = d.fields.get(TAKEN).cloned().unwrap_or_default();
    let from = taken["settings"].as_object().cloned().unwrap_or_default();
    let now = result(d);
    let mut keep = settings::kept(&now, &taken["shown"], &from, &[]);
    // Which group they are in depends on both: a paper goes with its printer, and gives way to another paper.
    keep.retain(|key| ![PRINTER, MEDIA].contains(key));
    for (key, with) in [(PRINTER, &[PRINTER, MEDIA][..]), (MEDIA, &[PRINTER, MEDIA, "paper"][..])] {
        if from.contains_key(key) && agree(&taken["shown"], &now, with) {
            keep.push(key);
        }
    }
    let mut settings = settings::to_store(d);
    for key in [PRINTER, MEDIA] {
        if !now[key].is_null() {
            settings[key] = now[key].clone();
        }
    }
    let params = json!({"kind": KIND.id(), "name": name, "settings": settings, "replace": replace, "keep": keep, "from": from});
    let saved = app.run("preset.save", params)?;
    let name = saved["name"].as_str().unwrap_or(name).to_owned();
    let settings = preset(app, &name).map(|(_, settings)| settings).unwrap_or_default();
    let unused = unused(app, d, &settings);
    let options = settings.len();
    note(d, &name, settings);
    Ok(Saved { name, options, unused })
}

/// What to say of the options of the preset `settings`, just saved from the draft, that the dialog can't use.
fn unused(app: &mut DesignApp, d: &Dialog, settings: &Map<String, Value>) -> Option<String> {
    let mut filled = d.clone();
    reset(app, &mut filled);
    let mut keys: Vec<String> = settings::fill(&app.session, &mut filled, &without_printer(settings)).into_iter().map(|(key, _)| key).collect();
    let now = result(d);
    keys.extend([PRINTER, MEDIA].into_iter().filter(|key| settings.get(*key).is_some_and(|value| *value != now[*key])).map(str::to_owned));
    if keys.is_empty() {
        return None;
    }
    let named = named(app, d, &keys);
    let said = text(app, "It keeps {n} option(s) that can't be used here: {keys}.");
    Some(said.replace("{n}", &keys.len().to_string()).replace("{keys}", &named))
}

/// Save Preset of the Print dialog. The preset the settings were taken from is replaced without a question.
fn save_as(app: &mut DesignApp, d: &mut Dialog, name: &str, replace: bool) {
    if let Some((spec, why)) = objection(d) {
        blame(d, Some(spec), &why);
        return;
    }
    let own = d.fields.get(TAKEN).and_then(|taken| taken["name"].as_str()).is_some_and(|own| !own.is_empty() && same_name(own, name));
    if !replace && !own && exists(app, name) {
        ask(d, REPLACE, name);
        return;
    }
    match save(app, d, name, replace || own) {
        Ok(Saved { name, options, unused }) => {
            let kept = text(app, "It has {n} options; the pages, layouts and printer options are not saved.").replace("{n}", &options.to_string());
            let said = [Some(text(app, "Saved preset {name}.").replace("{name}", &name)), Some(kept), unused];
            say(d, said.into_iter().flatten().collect::<Vec<_>>().join(" "));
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

// ---------- printing at once ----------

/// `file.printWithPreset {name}`: prints the document with the preset, on its printer or else the one used last, without the dialog. The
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
    if d.s(PRINTER) != app.ui.print_printer {
        // The default preset's, which this job isn't printed with.
        forget_printer(&mut d);
        d.fields.insert(PRINTER.into(), json!(app.ui.print_printer));
        d.fields.remove(PRINTER_CHOSEN);
    }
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
    let printer = d.s(PRINTER);
    let mut params = json!({"preset": name, "printer": if printer.is_empty() { Value::Null } else { json!(printer) }});
    general::settle_params(app, d, &mut params);
    params
}
