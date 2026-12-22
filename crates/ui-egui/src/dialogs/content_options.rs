//! Link Options (`contentOptions`): how linked objects and stories update. It acts on the links it was opened for, or
//! on what new links start with (`prefs.linkOptions`). A control the links differ in is neither on nor off, and only what
//! was changed is set.

use super::framework::Form;
use super::frame_forms::unless;
use super::graphic_import::keep;
use super::relink_forms::same_document;
use super::{Dialog, style_mapping};
use crate::DesignApp;
use crate::i18n::{tr, tr_context};
use crate::panels::properties::LINK_PARTS;
use craft_behavior::Mixed;
use craft_ui_panels::sections::GroupBox;
use craft_ui_widgets::buttons::Button;
use craft_ui_widgets::choice::Checkbox;
use craft_ui_widgets::contract::{Bind, Props as _, Show as _, ShowContainer as _};
use craft_ui_widgets::display::{Shade, Text};
use craft_ui_widgets::layout_components::{Row, Stack};
use craft_ui_widgets::runtime::focus::Initial;
use egui::Ui;
use serde_json::{Map, Value, json};

pub(crate) const ID: &str = "contentOptions";
pub(crate) const FORM: Form = Form::new(form).width(440.0).initial_focus(Initial::First).alt_reset(RESET);

/// Why the dialog has nothing to act on (an i18n key).
pub(crate) const SELECT_LINKED: &str = "Select a linked object or story";

/// The options a check box each stands for, beside the parts kept.
const UPDATE_ON_SAVE: &str = "updateOnSave";
const WARN: &str = "warnOnOverwrite";
const NO_BREAKS: &str = "removeForcedLineBreaks";
const MAPPING: &str = "customStyleMapping";
const FLAGS: [&str; 4] = [UPDATE_ON_SAVE, WARN, NO_BREAKS, MAPPING];
/// The draft fields that aren't options: the links' ids (`null`: new links), what the dialog opened with, whether the
/// links are of stories alone, and Reset pressed.
const IDS: &str = "ids";
const SHOWN: &str = "_shown";
const STORIES: &str = "_stories";
const RESET: &str = "_reset";

fn part_field(part: &str) -> String {
    format!("preserve.{part}")
}

/// Every draft field of an option.
fn option_fields() -> Vec<String> {
    FLAGS.into_iter().map(str::to_owned).chain(LINK_PARTS.iter().map(|(part, _)| part_field(part))).collect()
}

/// The option of the draft field `field` in `options`.
fn option<'v>(options: &'v Value, field: &str) -> &'v Value {
    match field.strip_prefix("preserve.") {
        Some(part) => &options["preserve"][part],
        None => &options[field],
    }
}

fn defaults(app: &DesignApp) -> Value {
    serde_json::to_value(&app.session.prefs.link_options).unwrap_or_default()
}

pub(crate) fn title(d: &Dialog) -> &'static str {
    if d.fields.get(IDS).is_none_or(Value::is_null) { "Link Options for New Links" } else { "Link Options" }
}

/// The linked objects and stories the dialog would act on: the rows selected in the Links panel, else what is selected
/// on the page.
pub(crate) fn targets(app: &DesignApp) -> Vec<u64> {
    let Some(st) = app.session.active() else { return Vec::new() };
    let rows = app.ui.lists.links.keys_of(Some((st.uid, st.identity_epoch)));
    let picked: Vec<u64> = rows.iter().filter(|key| key.is_in(&st.doc)).filter_map(|key| key.linked_content()).collect();
    if !picked.is_empty() || !rows.is_empty() {
        return picked;
    }
    let linked = |id: &&designcraft_doc::ItemId| st.doc.item(**id).is_some_and(|it| it.content_link.is_some());
    let items = st.selection.items.iter().filter(linked).map(|id| id.0);
    let caret = st.selection.text.as_ref().map(|t| t.story).filter(|id| st.doc.story(*id).is_some_and(|story| story.is_linked()));
    items.chain(caret.map(|id| id.0)).collect()
}

/// `app.linkOptions {ids?, newLinks?}`: opens the dialog for the links `ids`, else for those selected; with `newLinks`, or
/// without a document, for what new links start with.
pub(crate) fn open(app: &mut DesignApp, p: &Value) -> Result<Value, String> {
    if p["newLinks"] == true || app.session.active().is_none() {
        let options = defaults(app);
        return Ok(show(app, Value::Null, &[options], false));
    }
    let given: Option<Vec<u64>> = p["ids"].as_array().map(|ids| ids.iter().filter_map(Value::as_u64).collect());
    let ids = given.filter(|ids| !ids.is_empty()).unwrap_or_else(|| targets(app));
    let rows = app.session.content_link_rows();
    let rows: Vec<&Value> = rows.iter().filter(|row| crate::content_links::id_of(row).is_some_and(|id| ids.contains(&id))).collect();
    if rows.is_empty() {
        return Err(tr(&app.ui.language, SELECT_LINKED).to_owned());
    }
    let options: Vec<Value> = rows.iter().map(|row| row["options"].clone()).collect();
    let stories = rows.iter().all(|row| row["story"].is_u64());
    Ok(show(app, json!(ids), &options, stories))
}

/// Opens the dialog over the options `all` of the links `ids`.
fn show(app: &mut DesignApp, ids: Value, all: &[Value], stories: bool) -> Value {
    let mut shown = Map::new();
    for field in option_fields() {
        let first = all.first().map(|options| option(options, &field)).cloned().unwrap_or_default();
        let agreed = all.iter().all(|options| *option(options, &field) == first);
        shown.insert(field, if agreed { first } else { Value::Null });
    }
    let mut fields = shown.clone();
    fields.insert(IDS.into(), ids);
    fields.insert(STORIES.into(), json!(stories));
    fields.insert(SHOWN.into(), Value::Object(shown));
    let mut d = Dialog::new(ID, Value::Object(fields));
    d.document = app.session.active().map(|st| (st.uid, st.identity_epoch));
    super::replace_dialog(app, d);
    Value::Null
}

/// The options that were changed, in the form of `content.setOptions`; with `all`, every one that has a value.
fn chosen(d: &Dialog, all: bool) -> Value {
    let (mut options, mut kept) = (Map::new(), Map::new());
    for field in option_fields() {
        let Some(value) = d.fields.get(&field).filter(|value| value.is_boolean()) else { continue };
        if !all && d.fields.get(SHOWN).is_some_and(|shown| shown[field.as_str()] == *value) {
            continue;
        }
        match field.strip_prefix("preserve.") {
            Some(part) => kept.insert(part.to_owned(), value.clone()),
            None => options.insert(field, value.clone()),
        };
    }
    if !kept.is_empty() {
        options.insert("preserve".into(), Value::Object(kept));
    }
    Value::Object(options)
}

/// OK: one undo step for the links; for new links, the preference.
pub(crate) fn confirm(app: &mut DesignApp, mut d: Dialog) -> Result<Value, String> {
    if d.fields.remove(style_mapping::OPEN).is_some_and(|pressed| pressed == true) {
        same_document(app, &d)?;
        return style_mapping::open_over(app, d);
    }
    let ids = d.fields.get(IDS).cloned().unwrap_or_default();
    if ids.is_null() {
        // The preference takes the parts kept as a whole.
        let options = chosen(&d, true);
        return app.run("prefs.set", json!({"linkOptions": options})).or_else(|e| keep(app, d, e));
    }
    same_document(app, &d)?;
    let options = chosen(&d, false);
    if options.as_object().is_none_or(Map::is_empty) {
        return Ok(Value::Null);
    }
    app.run("content.setOptions", json!({"ids": ids, "options": options})).or_else(|e| keep(app, d, e))
}

/// A check box over `field`, neither on nor off while the links differ, off with a `reason`.
fn check(ui: &mut Ui, d: &mut Dialog, field: &str, label: String, reason: Option<&str>, lang: &str) {
    let shown = d.fields.get(field).and_then(Value::as_bool).map_or(Mixed::Mixed, Mixed::Same);
    let check = Checkbox::new(Bind::given(shown)).label(label).id_salt(("content_options_check", field.to_owned()));
    if let Some(on) = unless(check, reason, lang).show(ui).events.committed().copied() {
        d.fields.insert(field.into(), json!(on));
    }
}

fn form(app: &mut DesignApp, ui: &mut Ui, d: &mut Dialog) -> Option<bool> {
    let lang = app.ui.language.clone();
    if d.fields.remove(RESET).is_some_and(|pressed| pressed == true) {
        // The state new links start with; OK applies it.
        let options = defaults(app);
        for field in option_fields() {
            let value = option(&options, &field).clone();
            d.fields.insert(field, value);
        }
    }
    let stories = d.b(STORIES);
    let mut settings = false;
    Stack::new().id_salt("content_options").fill_width().show(ui, |ui, _| {
        check(ui, d, UPDATE_ON_SAVE, tr(&lang, "Update Link When Saving Document").to_owned(), None, &lang);
        check(ui, d, WARN, tr(&lang, "Warn if Link Update Will Overwrite Local Edits").to_owned(), None, &lang);
        let parts = tr(&lang, "Preserve Local Edits while Updating Object Links").to_owned();
        GroupBox::new(parts, None).id_salt("content_options_parts").show(ui, |ui, _| {
            Stack::new().id_salt("content_options_part_rows").show(ui, |ui, _| {
                for (part, name) in LINK_PARTS {
                    let reason = (stories && part != "frameContent").then_some("A linked story has its text alone");
                    check(ui, d, &part_field(part), tr_context(&lang, name, "links").to_owned(), reason, &lang);
                }
            });
        });
        check(ui, d, NO_BREAKS, tr(&lang, "Remove Forced Line Breaks from Story").to_owned(), None, &lang);
        Row::new().id_salt("content_options_mapping").show(ui, |ui, _| {
            check(ui, d, MAPPING, tr(&lang, "Define Custom Style Mapping").to_owned(), None, &lang);
            let reason = if app.session.active().is_none() {
                Some("Open a document first")
            } else if d.fields.get(MAPPING).is_none_or(|on| *on != true) {
                Some("Turn on Define Custom Style Mapping first")
            } else {
                None
            };
            let button = Button::new(tr(&lang, "Settings…").to_owned()).id_salt("content_options_settings");
            settings |= unless(button, reason, &lang).show(ui).clicked();
        });
        let status = d.s("status");
        if !status.is_empty() {
            Text::new(tr(&lang, &status).to_owned()).id_salt("content_options_status").shade(Shade::Muted).show(ui);
        }
    });
    // OK sees the field and opens the other dialog, which brings this one back.
    settings.then(|| {
        d.fields.insert(style_mapping::OPEN.into(), json!(true));
        true
    })
}

#[cfg(test)]
mod tests;
