//! New Color Group: the group's name, and whether it holds the selected swatches or the ones the selected objects use.

use super::Dialog;
use super::framework::Form;
use super::text_forms::{line, message};
use crate::DesignApp;
use crate::effects_dialog::form::edited;
use crate::i18n::tr;
use crate::list_select::DocKey;
use crate::panels::swatches::RowKey;
use craft_ui_widgets::choice::{Radio, RadioGroup};
use craft_ui_widgets::contract::{Bind, Props as _, Show as _, ShowContainer as _, TooltipSpec};
use craft_ui_widgets::form::Field;
use craft_ui_widgets::layout_components::Stack;
use craft_ui_widgets::runtime::focus::Initial;
use craft_ui_widgets::text::TextField;
use designcraft_doc::{ColorGroup, Selection};
use egui::Ui;
use serde_json::{Value, json};

pub(crate) const ID: &str = "newColorGroup";

/// The draft: `name`, `source` ([`SWATCHES`] or [`ITEMS`]), and what each source had when the dialog opened: `swatches`
/// (names) and `items` (whether objects are selected).
pub(crate) const FORM: Form = Form::new(form).initial_focus(Initial::First);

const SWATCHES: &str = "swatches";
const ITEMS: &str = "items";

/// Whether objects are selected, one anchored in text included.
pub(crate) fn has_objects(selection: &Selection) -> bool {
    !selection.items.is_empty() || selection.anchored.is_some()
}

/// `app.newColorGroupDialog {name?, source?}`.
pub fn open(app: &mut DesignApp, params: &Value) -> Result<Value, String> {
    let d = dialog(app, params.clone())?;
    super::replace_dialog(app, d);
    Ok(Value::Null)
}

/// The dialog over the draft `fields`, bound to the active document. Several selected swatches come before selected
/// objects, those before one swatch: a click that applies a swatch selects it too.
pub(crate) fn dialog(app: &DesignApp, fields: Value) -> Result<Dialog, String> {
    let st = app.session.active().ok_or("no document open")?;
    let doc = (st.uid, st.identity_epoch);
    let picked = app.ui.lists.swatches.keys_of(Some(doc)).iter().filter_map(RowKey::swatch);
    // A mixed ink group's swatches stay in it.
    let can_go = |n: &&str| st.doc.swatch(n).is_some_and(|w| !w.locked) && st.doc.mixed_ink_group_of(n).is_none();
    let swatches: Vec<&str> = picked.filter(can_go).collect();
    let items = has_objects(&st.selection);
    let source = match fields.get("source").and_then(Value::as_str) {
        Some(SWATCHES) if !swatches.is_empty() => SWATCHES,
        Some(ITEMS) if items => ITEMS,
        _ if items && swatches.len() < 2 => ITEMS,
        _ => SWATCHES,
    };
    let name = ColorGroup::free_name(&st.doc.color_groups);
    let mut d = Dialog::new(ID, fields);
    d.document = Some(doc);
    d.fields.entry("name").or_insert(json!(name));
    d.fields.insert("source".into(), json!(source));
    d.fields.insert("swatches".into(), json!(swatches));
    d.fields.insert("items".into(), json!(items));
    Ok(d)
}

fn active_document(app: &DesignApp) -> Option<DocKey> {
    app.session.active().map(|st| (st.uid, st.identity_epoch))
}

fn has_swatches(d: &Dialog) -> bool {
    d.fields.get("swatches").and_then(Value::as_array).is_some_and(|names| !names.is_empty())
}

fn form(app: &mut DesignApp, ui: &mut Ui, d: &mut Dialog) -> Option<bool> {
    let lang = app.ui.language.clone();
    if active_document(app) != d.document {
        line(ui, tr(&lang, "The document this dialog opened on is no longer active."));
        return None;
    }
    let (name, source, status) = (d.s("name"), d.s("source"), d.s("status"));
    let sources = [
        (SWATCHES, "Selected Swatches", has_swatches(d), "Select swatches first"),
        (ITEMS, "Selected Page Item(s)", d.b("items"), "Select objects first"),
    ];
    Stack::new().id_salt("new_color_group").fill_width().show(ui, |ui, _| {
        let typed = Field::new(tr(&lang, "Name:").to_owned()).id_salt("new_color_group_name").show(ui, |ui, _| {
            let field = TextField::new(tr(&lang, "Name").to_owned(), Bind::given(name.clone())).id_salt("new_color_group_text");
            edited(field.limit(None::<usize>).show(ui).events, name.clone())
        });
        if !status.is_empty() {
            message(ui, tr(&lang, &status), true);
        }
        let shown =
            RadioGroup::new(tr(&lang, "Create from:").to_owned(), Bind::given(source.clone())).id_salt("new_color_group_from").show(ui, |ui, _| {
                Stack::new().id_salt("new_color_group_radios").show(ui, |ui, _| {
                    for (id, label, enabled, why) in sources {
                        let label = tr(&lang, label).to_owned();
                        let radio = Radio::new(id.to_owned()).label(label.clone()).id_salt(("new_color_group_source", id));
                        if enabled {
                            radio.show(ui);
                        } else {
                            let why = tr(&lang, why).to_owned();
                            radio.enabled(false).tooltip(TooltipSpec::new(label).disabled_text(why.clone())).description(why).show(ui);
                        }
                    }
                });
            });
        let picked = shown.output.events.landed().filter(|next| **next != source).cloned();
        for (field, value) in [("name", typed.inner.flatten()), ("source", picked)] {
            if let Some(value) = value {
                d.fields.insert(field.into(), json!(value));
                // The refusal was about the last draft.
                d.fields.remove("status");
            }
        }
    });
    None
}

/// OK: one `swatch.newColorGroup`. A refusal (a taken name, another document in front) keeps the dialog open with the
/// reason, announced.
pub(crate) fn confirm(app: &mut DesignApp, mut d: Dialog) -> Result<Value, String> {
    let made = if d.document.is_none() || d.document != active_document(app) {
        Err(tr(&app.ui.language, "The document this dialog opened on is no longer active.").to_owned())
    } else {
        let mut params = json!({ "name": d.s("name") });
        if d.s("source") == ITEMS {
            params["fromItems"] = json!(d.b("items"));
        } else if has_swatches(&d) {
            params["swatches"] = d.fields.get("swatches").cloned().unwrap_or_default();
        }
        crate::panels::swatches::create_group(app, params)
    };
    if let Err(e) = &made {
        d.fields.insert("status".into(), json!(e));
        d.announce_status = true;
        app.ui.dialog = Some(d);
    }
    made
}

#[cfg(test)]
mod tests {
    use super::super::framework::style_forms::tests::app_of;
    use super::*;

    fn pick(app: &mut DesignApp, names: &[&str]) {
        let doc = active_document(app).unwrap();
        let row = |name: &&str| RowKey::Swatch { group: None, name: (*name).to_owned() };
        app.ui.lists.swatches.of(doc).set(names.iter().map(row).collect());
    }

    /// The dialog starts on several selected swatches, else on the selected objects; OK makes that group, and a taken
    /// name keeps the dialog open with the reason.
    #[test]
    fn the_group_holds_the_chosen_source_and_a_taken_name_asks_again() {
        let mut app = app_of();
        for name in ["Red", "Gold", "Sea"] {
            app.run("swatch.create", json!({"name": name, "color": "#c03060"})).unwrap();
        }
        let id = app.run("frame.create", json!({"rect": [72, 72, 200, 200], "content": "unassigned"})).unwrap()["id"].clone();
        app.run("object.fill", json!({"swatch": "Sea", "ids": [id]})).unwrap();
        app.run("selection.set", json!({"ids": [id]})).unwrap();
        let groups = |app: &DesignApp| app.session.active().unwrap().doc.color_groups.clone();

        pick(&mut app, &["Red"]);
        open(&mut app, &json!({"name": "Poster"})).unwrap();
        crate::dialogs::confirm(&mut app).unwrap();
        assert_eq!((groups(&app)[0].name.as_str(), groups(&app)[0].swatches.as_slice()), ("Poster", &["Sea".to_owned()][..]));

        pick(&mut app, &["Red", "Gold"]);
        open(&mut app, &json!({"name": "Poster"})).unwrap();
        assert!(crate::dialogs::confirm(&mut app).is_err());
        let d = app.ui.dialog.as_mut().expect("the dialog stays");
        assert!(d.s("status").contains("a group named `Poster` exists"));
        d.fields.insert("name".into(), json!("Warm"));
        crate::dialogs::confirm(&mut app).unwrap();
        assert!(app.ui.dialog.is_none());
        assert_eq!(groups(&app)[1].swatches, ["Red", "Gold"]);
    }
}
