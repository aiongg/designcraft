//! Update Link and Update All Links for linked content, from the Links panel and from a badge: asks first where the options
//! of a link say so and edits made here would be lost (`updateContent`). `content.update` itself never asks.

use craft_ui_widgets::contract::{Props as _, Show as _, ShowContainer as _, Sizing};
use craft_ui_widgets::display::Text;
use craft_ui_widgets::layout_components::Stack;
use egui::Ui;
use serde_json::{Value, json};

use super::{id_of, notice};
use crate::DesignApp;
use crate::dialogs::Dialog;
use crate::dialogs::framework::Form;
use crate::dialogs::relink_forms::same_document;
use crate::i18n::tr;
use crate::panels::properties::{edited_linked_stories, run_update_links};

/// The dialog's id.
pub(crate) const ID: &str = "updateContent";
/// The dialog's form. Enter cancels: Update is for a click, or for Space on its button.
pub(crate) const FORM: Form = Form::new(form).width(380.0).fixed_size().cancels_on_enter();

/// The most names the question lists.
const LISTED: usize = 10;

/// The links an update is of.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Content {
    /// Every link whose parent has changed.
    Changed,
    /// The linked objects and stories with these ids.
    These(Vec<u64>),
}

impl Content {
    fn holds(&self, row: &Value) -> bool {
        match self {
            Content::Changed => row["status"] == "modified",
            Content::These(ids) => id_of(row).is_some_and(|id| ids.contains(&id)),
        }
    }

    fn params(&self) -> Value {
        match self {
            Content::Changed => json!({}),
            Content::These(ids) => json!({"ids": ids}),
        }
    }
}

/// Whether an update of the link `row` takes edits away that its options neither keep nor give up.
fn asks(row: &Value) -> bool {
    let options = &row["options"];
    let lost = |part: &str| {
        // A story has its text alone, which is the content of its frames.
        let part = if part == "text" { "frameContent" } else { part };
        options["preserve"][part] != true
    };
    options["warnOnOverwrite"] == true && row["localEdits"].as_array().into_iter().flatten().filter_map(Value::as_str).any(lost)
}

/// Updates the links to files `files` names (the parameters of `links.update`) and the linked content `content`, asking
/// once first when edits made here would be lost. `None` when it asks, or when nothing could be updated.
pub(crate) fn update(app: &mut DesignApp, files: Option<Value>, content: &Content) -> Option<Value> {
    // The files of closed parents are read here, as the update reads them: what they hold decides what is lost.
    let listed = app.session.execute("content.links", &json!({})).ok().and_then(|v| v.as_array().cloned()).unwrap_or_default();
    let rows: Vec<&Value> = listed.iter().filter(|row| content.holds(row)).collect();
    let name = |row: &&Value| row["name"].as_str().unwrap_or_default().to_owned();
    let mut lost: Vec<String> = files.as_ref().map(|files| edited_linked_stories(app, files)).unwrap_or_default();
    lost.extend(rows.iter().filter(|row| asks(row)).map(name));
    let only = if let [row] = rows.as_slice() { Some(name(row)) } else { None };
    if lost.is_empty() {
        return run(app, files, content, only.as_deref());
    }
    let ids = match content {
        Content::Changed => Value::Null,
        Content::These(ids) => json!(ids),
    };
    let mut question = Dialog::new(ID, json!({"files": files, "ids": ids, "name": only, "count": lost.len(), "names": lost}));
    question.document = app.session.active().map(|st| (st.uid, st.identity_epoch));
    crate::dialogs::replace_dialog(app, question);
    None
}

fn run(app: &mut DesignApp, files: Option<Value>, content: &Content, name: Option<&str>) -> Option<Value> {
    // Its refusal is in the status line, where the line about the content takes its place.
    let refused = files.and_then(|files| run_update_links(app, files).err());
    let result = app.run("content.update", content.params()).ok()?;
    let said = notice::updated(&app.ui.language, name, &result);
    app.status_announced(refused.into_iter().chain([said]).collect::<Vec<_>>().join("; "));
    Some(result)
}

/// The question's Update.
pub(crate) fn confirm(app: &mut DesignApp, d: &Dialog) -> Result<Value, String> {
    same_document(app, d)?;
    let given = |key: &str| d.fields.get(key).filter(|v| !v.is_null());
    let content = match given("ids").and_then(Value::as_array) {
        Some(ids) => Content::These(ids.iter().filter_map(Value::as_u64).collect()),
        None => Content::Changed,
    };
    let name = given("name").and_then(Value::as_str);
    Ok(run(app, given("files").cloned(), &content, name).unwrap_or(Value::Null))
}

/// What the dialog asks.
fn question(lang: &str, d: &Dialog) -> (String, Vec<String>) {
    let names: Vec<String> = d.fields.get("names").and_then(|names| serde_json::from_value(names.clone()).ok()).unwrap_or_default();
    if let [name] = names.as_slice() {
        return (tr(lang, "Updating {name} replaces edits you made to it. Update anyway?").replace("{name}", name), Vec::new());
    }
    let text = tr(lang, "{n} of these links have local edits. Update anyway?").replace("{n}", &names.len().to_string());
    (text, names.into_iter().take(LISTED).collect())
}

fn form(app: &mut DesignApp, ui: &mut Ui, d: &mut Dialog) -> Option<bool> {
    let (text, names) = question(&app.ui.language, d);
    Stack::new().id_salt("update_content").fill_width().show(ui, |ui, _| {
        Text::new(text.clone()).sizing(Sizing::FillWidth).show(ui);
        for (at, name) in names.iter().enumerate() {
            Text::new(name.clone()).id_salt(("update_content_name", at)).sizing(Sizing::FillWidth).show(ui);
        }
    });
    None
}
