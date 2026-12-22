//! Parents that go to or come from another document: Move Parent, and the alert that Move Parent and Load Parent Pages show
//! when a parent is there already.

use craft_theme::variant::Tone;
use craft_ui_widgets::choice::{Radio, RadioGroup};
use craft_ui_widgets::contract::{Bind, Props as _, Show as _, ShowContainer as _, Sizing};
use craft_ui_widgets::display::Text;
use craft_ui_widgets::form::{Field, FieldGroup};
use craft_ui_widgets::layout_components::Stack;
use designcraft_doc::{ParentInfo, SpreadId};
use egui::Ui;
use serde_json::{Value, json};

use super::Form;
use super::simple_forms::{check, choice, status, tr};
use crate::DesignApp;
use crate::dialogs::Dialog;
use crate::dialogs::command_form::other_documents;

/// Move Parent: to which open document, and whether the parents leave this one.
pub(crate) const MOVE: &str = "moveParent";
/// Move Parent, when the other document has one of the parents.
pub(crate) const MOVE_ALERT: &str = "moveParentAlert";
/// Load Parent Pages, when the document has one of the parents, or its pages have another size.
pub(crate) const LOAD_ALERT: &str = "loadParents";

pub(crate) const MOVE_FORM: Form = Form::new(move_parent).width(380.0).fixed_size();
pub(crate) const ALERT_FORM: Form = Form::new(parent_alert).width(440.0).fixed_size();

const MOVE_COMMAND: &str = "layout.parents.moveToDocument";

/// Move Parent with `fields` (`parents`: ids, `to`: the uid of the document they go to), bound to the active document.
pub(crate) fn move_dialog(app: &DesignApp, fields: Value) -> Dialog {
    let mut d = Dialog::new(MOVE, fields);
    if !d.fields.contains_key("to")
        && let Some((uid, _)) = other_documents(app).first()
    {
        d.fields.insert("to".into(), json!(uid.to_string()));
    }
    d.document = app.session.active().map(|st| (st.uid, st.identity_epoch));
    d
}

/// Move Parent… for the parents `ids`, to the first other open document.
pub(crate) fn open_move(app: &mut DesignApp, ids: &[SpreadId]) {
    let ids: Vec<u64> = ids.iter().map(|id| id.0).collect();
    app.ui.dialog = Some(move_dialog(app, json!({"parents": ids, "deleteAfterMoving": false})));
}

/// The labels of the parents a Move Parent draft names, from the document it was opened in.
fn moving(app: &DesignApp, d: &Dialog) -> String {
    let st = d.document.and_then(|(uid, epoch)| app.session.documents().iter().find(|st| st.uid == uid && st.identity_epoch == epoch));
    let ids: Vec<u64> = d.fields.get("parents").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_u64).collect();
    let parents = st.into_iter().flat_map(|st| &st.doc.parents).filter(|sp| ids.contains(&sp.id.0));
    parents.filter_map(|sp| sp.parent.as_ref().map(ParentInfo::label)).collect::<Vec<_>>().join(", ")
}

fn move_parent(app: &mut DesignApp, ui: &mut Ui, d: &mut Dialog) -> Option<bool> {
    let documents: Vec<(String, String)> = other_documents(app).into_iter().map(|(uid, title)| (uid.to_string(), title)).collect();
    let (title, to, delete) = (tr(app, "Move Parent"), tr(app, "Move to:"), tr(app, "Delete Parent After Moving"));
    let parents = moving(app, d);
    Stack::new().id_salt("parent_move").fill_width().show(ui, |ui, _| {
        Text::new(parents.clone()).sizing(Sizing::FillWidth).show(ui);
        FieldGroup::new(title.clone()).show(ui, |ui, _| {
            Field::new(to.clone()).id_salt("parent_move_to").show(ui, |ui, _| choice(ui, d, "to", to.clone(), &documents, true));
        });
        check(ui, d, "deleteAfterMoving", delete.clone(), true);
        refusal(app, ui, d);
    });
    None
}

fn refusal(app: &DesignApp, ui: &mut Ui, d: &Dialog) {
    if let Some(message) = status(app, d) {
        Text::new(message).tone(Tone::Bad).sizing(Sizing::FillWidth).show(ui);
    }
}

fn strings(d: &Dialog, key: &str) -> Vec<String> {
    d.fields.get(key).and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).map(str::to_owned).collect()
}

/// Which parents are there already and what happens to them, and whether the page sizes differ.
fn parent_alert(app: &mut DesignApp, ui: &mut Ui, d: &mut Dialog) -> Option<bool> {
    let same = strings(d, "same");
    let clash = tr(
        app,
        if d.id == MOVE_ALERT {
            "Some parent pages have the same name as parents in the other document."
        } else {
            "Some parent pages have the same name as parents in this document."
        },
    );
    let sizes = tr(app, "The loaded parent pages have a different page size.");
    let what = tr(app, "Parent pages of the same name");
    let choices = [("replace", tr(app, "Replace parent pages")), ("rename", tr(app, "Rename parent pages"))];
    Stack::new().id_salt("parent_alert").fill_width().show(ui, |ui, _| {
        if !same.is_empty() {
            Text::new(clash.clone()).sizing(Sizing::FillWidth).show(ui);
            Text::new(same.join(", ")).sizing(Sizing::FillWidth).show(ui);
        }
        if d.b("sizesDiffer") {
            Text::new(sizes.clone()).sizing(Sizing::FillWidth).show(ui);
        }
        let before = d.s("conflicts");
        let shown = RadioGroup::new(what.clone(), Bind::given(before.clone())).id_salt("parent_alert_choice").enabled(!same.is_empty()).show(
            ui,
            |ui, _| {
                Stack::new().show(ui, |ui, _| {
                    for (value, caption) in &choices {
                        Radio::new((*value).to_owned()).label(caption.clone()).enabled(!same.is_empty()).show(ui);
                    }
                });
            },
        );
        let mut next = before.clone();
        for event in shown.output.events {
            event.apply(&mut next);
        }
        if next != before {
            d.fields.insert("conflicts".into(), json!(next));
        }
        refusal(app, ui, d);
    });
    None
}

/// The parents that are there already, of what a `.list` command found: the label, and the one there when that differs.
pub(crate) fn clashes(found: &Value) -> Vec<String> {
    let rows = found.get("parents").and_then(Value::as_array).into_iter().flatten();
    let row = |p: &Value| {
        let (label, with) = (p.get("label")?.as_str()?, p.get("clashesWith")?.as_str()?);
        Some(if label == with { label.to_owned() } else { format!("{label} → {with}") })
    };
    rows.filter_map(row).collect()
}

/// OK of Move Parent, and Move of its alert. A refusal keeps the dialog open and says why.
pub(crate) fn confirm_move(app: &mut DesignApp, mut d: Dialog) -> Result<Value, String> {
    let r = run_move(app, &d);
    if let Err(e) = &r {
        d.fields.insert("status".into(), json!(e));
        d.announce_status = true;
        app.ui.dialog = Some(d);
    }
    r
}

fn run_move(app: &mut DesignApp, d: &Dialog) -> Result<Value, String> {
    let active = app.session.active().map(|st| (st.uid, st.identity_epoch));
    if active.is_none() || active != d.document {
        return Err(tr(app, "The document the parents are in is no longer the active one."));
    }
    let to = d.s("to");
    let Some((index, title)) = app.session.documents().iter().enumerate().find(|(_, st)| st.uid.to_string() == to).map(|(i, st)| (i, st.title()))
    else {
        return Err(tr(app, "The document to move to is no longer open."));
    };
    let mut params = json!({"parents": d.fields.get("parents"), "document": index});
    if d.id == MOVE_ALERT {
        params["conflicts"] = json!(d.s("conflicts"));
    } else {
        let same = clashes(&app.run("layout.parents.moveToDocument.list", params.clone())?);
        if !same.is_empty() {
            let mut alert = d.clone();
            alert.id = MOVE_ALERT.into();
            alert.fields.remove("status");
            alert.fields.insert("same".into(), json!(same));
            alert.fields.insert("conflicts".into(), json!("rename"));
            app.ui.dialog = Some(alert);
            return Ok(Value::Null);
        }
    }
    let delete = d.b("deleteAfterMoving");
    params["deleteAfterMoving"] = json!(delete);
    let result = app.run(MOVE_COMMAND, params)?;
    if delete {
        app.views.clear();
    }
    let text = if delete { "Moved to {document}: {names}" } else { "Copied to {document}: {names}" };
    let text = tr(app, text).replace("{document}", &title).replace("{names}", &names(&result, "parents"));
    say(app, text, &result);
    Ok(result)
}

/// The labels a result lists under `key`, as they are in the document the parents came into.
fn names(result: &Value, key: &str) -> String {
    let rows = result.get(key).and_then(Value::as_array).into_iter().flatten();
    rows.filter_map(|p| p.get("to")?.as_str()).collect::<Vec<_>>().join(", ")
}

/// Says that the parents in `result` came from a file.
pub(crate) fn say_loaded(app: &mut DesignApp, result: &Value) {
    let text = tr(app, "Parent pages loaded: {names}").replace("{names}", &names(result, "loaded"));
    say(app, text, result);
}

/// `text`, and what else the user should know of `result`: new prefixes, overrides that lost their parent object, button
/// actions left out and warnings.
pub(super) fn say(app: &mut DesignApp, text: String, result: &Value) {
    let count = |key: &str| result.get(key).and_then(Value::as_u64).unwrap_or(0);
    let mut notes = vec![text];
    let renamed = result.get("renamed").and_then(Value::as_array).into_iter().flatten();
    let renamed: Vec<String> = renamed.filter_map(|r| Some(format!("{} → {}", r.get("from")?.as_str()?, r.get("to")?.as_str()?))).collect();
    if !renamed.is_empty() {
        notes.push(tr(app, "renamed: {names}").replace("{names}", &renamed.join(", ")));
    }
    match count("detachedOverrides") {
        0 => {}
        1 => notes.push(tr(app, "1 local override became an ordinary object")),
        n => notes.push(tr(app, "{n} local overrides became ordinary objects").replace("{n}", &n.to_string())),
    }
    let dropped = count("droppedActions");
    if dropped > 0 {
        notes.push(tr(app, "{n} button actions left out: their targets were not copied").replace("{n}", &dropped.to_string()));
    }
    notes.extend(result.get("warnings").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).map(str::to_owned));
    app.status_announced(notes.join("; "));
}
