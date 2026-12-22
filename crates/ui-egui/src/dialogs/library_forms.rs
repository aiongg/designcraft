//! The dialogs of the Library panel: Library Item Information, Show Library Subset, and the questions before items are
//! deleted and before a library that is in no file is closed.

use craft_ui_widgets::buttons::Button;
use craft_ui_widgets::choice::{Radio, RadioGroup};
use craft_ui_widgets::contract::{Bind, Entry, Props as _, Scroll, Show as _, ShowContainer as _, Sizing};
use craft_ui_widgets::display::{Shade, Text};
use craft_ui_widgets::form::Field;
use craft_ui_widgets::layout_components::{Row, Stack};
use craft_ui_widgets::pickers::Select;
use craft_ui_widgets::style::TypeRole;
use craft_ui_widgets::text::TextField;
use designcraft_engine::cmd::library::{ItemKind, LibraryFilter, LibraryItem, MAX_DESCRIPTION, MAX_NAME};
use egui::Ui;
use serde_json::{Value, json};

use super::framework::{Form, body_room};
use super::{Dialog, replace_dialog};
use crate::DesignApp;
use crate::i18n::tr;
use crate::panels::library::{date, kind_label, read_only, run};

pub(crate) const INFORMATION: &str = "libraryItemInformation";
pub(crate) const SUBSET: &str = "librarySubset";
pub(crate) const DELETE: &str = "libraryDelete";
pub(crate) const CLOSE: &str = "libraryClose";

/// The draft field Close Without Saving sets.
const DISCARD: &str = "discard";
/// The most rows of Show Library Subset.
const MAX_ROWS: usize = 6;
/// The set-up of a new row: it finds everything until something is typed.
fn new_row() -> Value {
    json!({"category": "name", "include": true, "value": "", "type": "image"})
}

pub(crate) fn form(id: &str) -> Option<Form> {
    match id {
        INFORMATION => Some(Form::new(information).width(420.0)),
        SUBSET => Some(Form::new(subset).width(560.0)),
        DELETE => Some(Form::new(delete).width(380.0).fixed_size().cancel_default()),
        CLOSE => Some(Form::new(close).width(420.0).extra(&[("Close Without Saving", DISCARD)]).fixed_size()),
        _ => None,
    }
}

/// The title of the dialog `id` (an i18n key).
pub(crate) fn title(id: &str) -> Option<&'static str> {
    match id {
        INFORMATION => Some("Library Item Information"),
        SUBSET => Some("Show Library Subset"),
        DELETE => Some("Delete Library Items"),
        CLOSE => Some("Close Library"),
        _ => None,
    }
}

/// The label of the accepting button, where it isn't OK (an i18n key).
pub(crate) fn accept_label(id: &str) -> Option<&'static str> {
    match id {
        DELETE => Some("Delete"),
        CLOSE => Some("Save Library…"),
        _ => None,
    }
}

/// Why the dialog can't be accepted as it is, in the language `lang`.
pub(crate) fn problem(d: &Dialog, lang: &str) -> Option<String> {
    match d.id.as_str() {
        INFORMATION => {
            let name = d.s("name");
            if name.trim().is_empty() {
                return Some(tr(lang, "Enter a name").to_owned());
            }
            let too_long = |text: &str, most: usize, what: &str| {
                (text.chars().count() > most).then(|| tr(lang, what).replace("{n}", &most.to_string()))
            };
            too_long(name.trim(), MAX_NAME, "A name has at most {n} characters")
                .or_else(|| too_long(&d.s("description"), MAX_DESCRIPTION, "A description has at most {n} characters"))
        }
        SUBSET => LibraryFilter::read(&filter(d)).err().map(|problem| tr(lang, &problem).to_owned()),
        _ => None,
    }
}

/// OK of the dialog `d`.
pub(crate) fn confirm(app: &mut DesignApp, d: Dialog) -> Result<Value, String> {
    let done = match d.id.as_str() {
        INFORMATION => confirm_information(app, &d),
        SUBSET => confirm_subset(app, &d),
        DELETE => library_of(app, &d).and_then(|library| run::delete(app, library, &ids(&d))),
        _ => confirm_close(app, &d),
    };
    if let Err(e) = &done {
        // The dialog stays with what was typed; the questions have nothing to keep.
        if matches!(d.id.as_str(), INFORMATION | SUBSET) {
            let mut d = d;
            d.fields.insert("status".into(), json!(e));
            d.announce_status = true;
            app.ui.dialog = Some(d);
        } else {
            run::fail(app, e.clone());
        }
    }
    done.map(|()| Value::Null)
}

/// The library the dialog is about, or that it is closed by now.
fn library_of(app: &DesignApp, d: &Dialog) -> Result<u32, String> {
    let library = d.fields.get("library").and_then(Value::as_u64).and_then(|library| u32::try_from(library).ok());
    let open = library.filter(|library| app.session.libraries.get(*library).is_some());
    open.ok_or_else(|| tr(&app.ui.language, "The library was closed; nothing was changed").to_owned())
}

fn ids(d: &Dialog) -> Vec<String> {
    d.fields.get("items").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).map(str::to_owned).collect()
}

/// The status line of a refused OK.
fn status(ui: &mut Ui, d: &Dialog, lang: &str) {
    if let Some(text) = d.fields.get("status").and_then(Value::as_str).filter(|text| !text.is_empty()) {
        Text::new(tr(lang, text).to_owned()).shade(Shade::Muted).sizing(Sizing::FillWidth).show(ui);
    }
}

/// A text field over the draft field `key`, `lines` lines high.
fn text_field(ui: &mut Ui, d: &mut Dialog, key: &str, label: String, lines: usize) {
    let mut text = d.s(key);
    let field = TextField::new(label, Bind::given(text.clone())).id_salt(("library_text", key.to_owned())).limit(None::<usize>);
    let field = if lines > 1 { field.lines(lines).max_lines(lines) } else { field };
    for event in field.show(ui).events {
        event.apply(&mut text);
    }
    if text != d.s(key) {
        d.fields.insert(key.into(), Value::String(text));
    }
}

/// A menu named `label` that shows `current` of `entries` (value and i18n key). Returns another value that was picked.
fn choice(ui: &mut Ui, salt: impl std::hash::Hash + std::fmt::Debug, label: String, current: &str, entries: &[(&str, &str)], lang: &str) -> Option<String> {
    let entries: Vec<Entry<String>> = entries.iter().map(|(value, label)| Entry::new((*value).to_owned(), tr(lang, label).to_owned())).collect();
    let out = Select::new(label, Bind::given(current.to_owned()), &entries).id_salt(("library_choice", salt)).show(ui);
    out.events.committed().filter(|next| *next != current).cloned()
}

fn types() -> [(&'static str, &'static str); 6] {
    ItemKind::ALL.map(|kind| (kind.key(), kind_label(kind)))
}

/// The size of an item's snippet for people.
fn size(item: &LibraryItem) -> String {
    let bytes = (item.snippet.len() / 4 * 3) as f64;
    if bytes < 1024.0 * 1024.0 { format!("{:.0} KB", (bytes / 1024.0).ceil()) } else { format!("{:.1} MB", bytes / (1024.0 * 1024.0)) }
}

/// Opens Library Item Information for item `item` of the library in front.
pub(crate) fn open_information(app: &mut DesignApp, item: &str) -> Result<(), String> {
    let lang = app.ui.language.clone();
    let library = app.session.libraries.front().ok_or("no library open")?;
    if library.read_only {
        return Err(read_only(&library.name(), &lang));
    }
    let found = library.items.iter().find(|found| found.id == item).ok_or_else(|| tr(&lang, "The item is no longer in the library").to_owned())?;
    let facts = [
        tr(&lang, "Created {date}").replace("{date}", &found.created.map_or_else(|| "-".into(), |at| format!("{} UTC", date(Some(at))))),
        tr(&lang, "{n} objects").replace("{n}", &found.objects.to_string()),
        size(found),
    ];
    let fields = json!({
        "library": library.handle,
        "item": item,
        "name": found.name,
        "type": found.kind.key(),
        "description": found.description,
        "facts": facts,
    });
    replace_dialog(app, Dialog::new(INFORMATION, fields));
    Ok(())
}

/// Opens Library Item Information for the selected objects, which OK adds to `library`.
pub(crate) fn open_new_item(app: &mut DesignApp, library: u32) -> Result<(), String> {
    let defaults = app.session.execute("library.defaults", &json!({})).map_err(|e| e.to_string())?;
    let st = app.session.active().ok_or("no document")?;
    let selected: Vec<u64> = st.selection.items.iter().map(|id| id.0).collect();
    let document = Some((st.uid, st.identity_epoch));
    let objects = tr(&app.ui.language, "{n} objects").replace("{n}", &defaults["objects"].as_u64().unwrap_or_default().to_string());
    let fields = json!({
        "library": library,
        "name": defaults["name"],
        "type": defaults["type"],
        "description": "",
        "facts": [objects],
        "selected": selected,
    });
    let mut dialog = Dialog::new(INFORMATION, fields);
    dialog.document = document;
    replace_dialog(app, dialog);
    Ok(())
}

fn information(app: &mut DesignApp, ui: &mut Ui, d: &mut Dialog) -> Option<bool> {
    let lang = app.ui.language.clone();
    let said = |s: &str| tr(&lang, s).to_owned();
    let wrong = problem(d, &lang);
    Stack::new().id_salt("library_information").fill_width().show(ui, |ui, _| {
        Field::new(said("Item Name")).id_salt("library_name_field").show(ui, |ui, _| text_field(ui, d, "name", said("Item Name"), 1));
        if let Some(wrong) = &wrong {
            Text::new(wrong.clone()).role(TypeRole::Caption).sizing(Sizing::FillWidth).show(ui);
        }
        Field::new(said("Object Type")).id_salt("library_type_field").show(ui, |ui, _| {
            if let Some(next) = choice(ui, "type", said("Object Type"), &d.s("type"), &types(), &lang) {
                d.fields.insert("type".into(), json!(next));
            }
        });
        Field::new(said("Description")).id_salt("library_description_field").show(ui, |ui, _| {
            text_field(ui, d, "description", said("Description"), 4);
        });
        let facts: Vec<&str> = d.fields.get("facts").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).collect();
        Text::new(facts.join(" · ")).role(TypeRole::Caption).shade(Shade::Muted).sizing(Sizing::FillWidth).show(ui);
        status(ui, d, &lang);
    });
    None
}

fn confirm_information(app: &mut DesignApp, d: &Dialog) -> Result<(), String> {
    let library = library_of(app, d)?;
    let mut params = json!({"library": library, "name": d.s("name"), "type": d.s("type"), "description": d.s("description")});
    if let Some(item) = d.fields.get("item") {
        params["item"] = item.clone();
        return app.run("library.setInfo", params).map(drop);
    }
    // The objects are those selected when the dialog opened.
    let now = app.session.active().map(|st| {
        let selected: Vec<u64> = st.selection.items.iter().map(|id| id.0).collect();
        ((st.uid, st.identity_epoch), json!(selected))
    });
    if now.as_ref().map(|(document, _)| *document) != d.document || now.map(|(_, selected)| selected).as_ref() != d.fields.get("selected") {
        return Err(tr(&app.ui.language, "Other objects are selected now; nothing was added").to_owned());
    }
    run::add(app, params)
}

/// Opens Show Library Subset for the library in front.
pub(crate) fn open_subset(app: &mut DesignApp) -> Result<(), String> {
    let library = app.session.libraries.front().ok_or("no library open")?.handle;
    let filtered = app.ui.library_tabs.get(library).is_some_and(|tab| !tab.filters.is_empty());
    let fields = json!({"library": library, "filtered": filtered, "scope": "all", "mode": "all", "rows": [new_row()]});
    replace_dialog(app, Dialog::new(SUBSET, fields));
    Ok(())
}

/// The search in the draft `d` as `library.list` takes it.
fn filter(d: &Dialog) -> Value {
    let rows = d.fields.get("rows").and_then(Value::as_array).into_iter().flatten();
    let rows: Vec<Value> = rows
        .map(|row| {
            let of_type = row["category"] == "type";
            json!({"category": row["category"], "include": row["include"], "value": row[if of_type { "type" } else { "value" }]})
        })
        .collect();
    json!({"mode": d.s("mode"), "rows": rows})
}

/// A pair of radio buttons over the draft field `key`: value, i18n key and whether it can be chosen.
fn radios(ui: &mut Ui, d: &mut Dialog, key: &str, label: String, entries: [(&str, &str, bool); 2], lang: &str) {
    let before = d.s(key);
    let picked = RadioGroup::new(label, Bind::given(before.clone())).id_salt(("library_radio", key.to_owned())).show(ui, |ui, _| {
        Row::new().id_salt(("library_radio_row", key.to_owned())).show(ui, |ui, _| {
            for (value, caption, enabled) in entries {
                Radio::new(value.to_owned()).label(tr(lang, caption).to_owned()).enabled(enabled).show(ui);
            }
        });
    });
    let mut next = before.clone();
    for event in picked.output.events {
        event.apply(&mut next);
    }
    if next != before {
        d.fields.insert(key.into(), json!(next));
    }
}

const CATEGORIES: [(&str, &str); 4] = [("name", "Item Name"), ("created", "Creation Date"), ("type", "Object Type"), ("description", "Description")];

/// One row of the search, `at` in the list.
fn subset_row(ui: &mut Ui, at: usize, row: &mut Value, lang: &str) {
    // Each control says which row it is in.
    let named = |label: &str| format!("{} {}", tr(lang, label), at + 1);
    Row::new().id_salt(("library_subset_row", at)).fill_width().show(ui, |ui, _| {
        let category = row["category"].as_str().unwrap_or("name").to_owned();
        if let Some(next) = choice(ui, ("category", at), named("Search in"), &category, &CATEGORIES, lang) {
            row["category"] = json!(next);
        }
        let include = if row["include"] == false { "exclude" } else { "include" };
        if let Some(next) = choice(ui, ("include", at), named("Keep"), include, &[("include", "Include"), ("exclude", "Exclude")], lang) {
            row["include"] = json!(next == "include");
        }
        if category == "type" {
            let kind = row["type"].as_str().unwrap_or("image").to_owned();
            if let Some(next) = choice(ui, ("type", at), named("Object Type"), &kind, &types(), lang) {
                row["type"] = json!(next);
            }
            return;
        }
        let before = row["value"].as_str().unwrap_or_default().to_owned();
        let mut value = before.clone();
        let field = TextField::new(named("Value"), Bind::given(value.clone())).id_salt(("library_subset_value", at)).sizing(Sizing::FillWidth);
        let field = if category == "created" { field.placeholder("YYYY-MM-DD".to_owned()) } else { field };
        for event in field.show(ui).events {
            event.apply(&mut value);
        }
        if value != before {
            row["value"] = json!(value);
        }
    });
}

fn subset(app: &mut DesignApp, ui: &mut Ui, d: &mut Dialog) -> Option<bool> {
    let lang = app.ui.language.clone();
    let said = |s: &str| tr(&lang, s).to_owned();
    let wrong = problem(d, &lang);
    let filtered = d.b("filtered");
    Stack::new().id_salt("library_subset").fill_width().scroll(Scroll::vertical()).room_height(body_room(ui)).show(ui, |ui, _| {
        let scopes = [("all", "Search Entire Library", true), ("shown", "Search Currently Shown Items", filtered)];
        radios(ui, d, "scope", said("Search in"), scopes, &lang);
        let mut rows: Vec<Value> = d.fields.get("rows").and_then(Value::as_array).cloned().unwrap_or_default();
        for (at, row) in rows.iter_mut().enumerate() {
            subset_row(ui, at, row, &lang);
        }
        if rows.iter().any(|row| row["category"] == "created") {
            let note = said("A day or a range: 2026-12-18 or 2026-12-18 to 2026-12-19. Days are counted in UTC.");
            Text::new(note).role(TypeRole::Caption).shade(Shade::Muted).sizing(Sizing::FillWidth).show(ui);
        }
        if let Some(wrong) = &wrong {
            Text::new(wrong.clone()).role(TypeRole::Caption).sizing(Sizing::FillWidth).show(ui);
        }
        Row::new().id_salt("library_subset_choices").show(ui, |ui, _| {
            if Button::new(said("More Choices")).id_salt("library_more").enabled(rows.len() < MAX_ROWS).show(ui).clicked() {
                rows.push(new_row());
            }
            if Button::new(said("Fewer Choices")).id_salt("library_fewer").enabled(rows.len() > 1).show(ui).clicked() {
                rows.pop();
            }
        });
        if rows.len() > 1 {
            radios(ui, d, "mode", said("Match"), [("all", "Match All", true), ("any", "Match Any One", true)], &lang);
        }
        d.fields.insert("rows".into(), Value::Array(rows));
        status(ui, d, &lang);
    });
    None
}

fn confirm_subset(app: &mut DesignApp, d: &Dialog) -> Result<(), String> {
    let library = library_of(app, d)?;
    app.run("library.showSubset", json!({"library": library, "filter": filter(d), "shown": d.s("scope") == "shown"})).map(drop)
}

/// Asks before `items` of the library in front are deleted.
pub(crate) fn ask_delete(app: &mut DesignApp, items: Vec<String>) -> Result<(), String> {
    let lang = app.ui.language.clone();
    let library = app.session.libraries.front().ok_or("no library open")?;
    if library.read_only {
        return Err(read_only(&library.name(), &lang));
    }
    if items.is_empty() {
        return Err(tr(&lang, "Select items first").to_owned());
    }
    let question = tr(&lang, "Delete {n} items from {library}?").replace("{n}", &items.len().to_string()).replace("{library}", &library.name());
    let fields = json!({"library": library.handle, "items": items, "question": question});
    replace_dialog(app, Dialog::new(DELETE, fields));
    Ok(())
}

/// The question of a dialog, and what else there is to say about it.
fn question(ui: &mut Ui, d: &Dialog, more: String) -> Option<bool> {
    Stack::new().id_salt("library_question").fill_width().show(ui, |ui, _| {
        Text::new(d.s("question")).role(TypeRole::BodyStrong).sizing(Sizing::FillWidth).show(ui);
        Text::new(more.clone()).sizing(Sizing::FillWidth).show(ui);
    });
    None
}

fn delete(app: &mut DesignApp, ui: &mut Ui, d: &mut Dialog) -> Option<bool> {
    question(ui, d, tr(&app.ui.language, "This removes them from the library file. It can't be undone.").to_owned())
}

/// Asks before the library `library`, which is in no file, is closed.
pub(crate) fn ask_close(app: &mut DesignApp, library: u32) -> Result<(), String> {
    let open = app.session.libraries.get(library).ok_or("no library open")?;
    let question = tr(&app.ui.language, "Save {name} before closing it?").replace("{name}", &open.name());
    replace_dialog(app, Dialog::new(CLOSE, json!({"library": library, "question": question})));
    Ok(())
}

fn close(app: &mut DesignApp, ui: &mut Ui, d: &mut Dialog) -> Option<bool> {
    question(ui, d, tr(&app.ui.language, "Its items aren't in a file. Without saving they are lost.").to_owned())
}

fn confirm_close(app: &mut DesignApp, d: &Dialog) -> Result<(), String> {
    let library = library_of(app, d)?;
    if d.b(DISCARD) {
        return run::close_now(app, library);
    }
    run::save(app, library, move |app| {
        if let Err(e) = run::close_now(app, library) {
            run::fail(app, e);
        }
    })
}
