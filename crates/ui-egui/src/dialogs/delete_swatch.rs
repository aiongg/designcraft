//! Delete Swatch, for swatches in use: what uses them keeps its look with unnamed colours, or takes another swatch.
//! Swatches nothing uses are deleted without it ([`request`]).

use super::Dialog;
use super::framework::Form;
use super::text_forms::{line, message, pick};
use crate::DesignApp;
use crate::i18n::tr;
use crate::list_select::DocKey;
use craft_ui_widgets::choice::{Radio, RadioGroup};
use craft_ui_widgets::contract::{Bind, Props as _, Show as _, ShowContainer as _, TooltipSpec};
use craft_ui_widgets::layout_components::Stack;
use craft_ui_widgets::runtime::focus::Initial;
use designcraft_color::SwatchValue;
use designcraft_doc::Document;
use egui::Ui;
use serde_json::{Value, json};

pub(crate) const ID: &str = "deleteSwatch";

/// The draft: `names` (the swatches to delete), `groups` (the colour groups deleted with them, when that is what is
/// deleted), `inUse` (those of them something uses), `with` ([`UNNAMED`] or
/// [`DEFINED`]) and `replaceWith` (the swatch [`DEFINED`] takes).
pub(crate) const FORM: Form = Form::new(form).width(380.0).initial_focus(Initial::First).description(question).fixed_size();

const UNNAMED: &str = "unnamed";
const DEFINED: &str = "defined";

/// Delete Swatch for the swatches `names` of the active document: deleted at once when nothing uses them, else the
/// dialog asks what takes their place. A refusal goes to the status line and the live region.
pub fn request(app: &mut DesignApp, names: Vec<String>) {
    let deleted = match usage(app, &names) {
        Ok(used) if used.asks => {
            let d = bound(app, json!({"names": names}), &used.in_use);
            super::replace_dialog(app, d);
            return;
        }
        Ok(_) => delete(app, json!({"names": names})),
        Err(e) => Err(e),
    };
    if let Err(e) = deleted {
        app.status_announced(e);
    }
}

/// Delete Color Group for the groups `groups`, with every swatch in them, as [`request`] does for swatches.
pub fn request_groups(app: &mut DesignApp, groups: Vec<String>) {
    let members = members(app, &groups);
    let deleted = match usage(app, &members) {
        Ok(used) if used.asks => {
            let d = bound(app, json!({"names": members, "groups": groups}), &used.in_use);
            super::replace_dialog(app, d);
            return;
        }
        Ok(_) => delete_groups(app, &groups, json!({"names": groups})),
        Err(e) => Err(e),
    };
    if let Err(e) = deleted {
        app.status_announced(e);
    }
}

/// The swatches that go with the colour groups `groups` of the active document, each once. A special swatch that a damaged
/// document has in a group stays.
fn members(app: &DesignApp, groups: &[String]) -> Vec<String> {
    let Some(st) = app.session.active() else { return Vec::new() };
    let mut names: Vec<String> = Vec::new();
    for group in groups {
        let held = st.doc.color_groups.iter().find(|g| g.name == *group).map_or(&[][..], |g| g.swatches.as_slice());
        for name in held {
            if !names.contains(name) && st.doc.swatch(name).is_some_and(|w| !w.locked) {
                names.push(name.clone());
            }
        }
    }
    names
}

/// `app.deleteSwatchDialog {names}` or `{groups}`: opens the dialog for swatches in use.
pub fn open(app: &mut DesignApp, params: &Value) -> Result<Value, String> {
    let d = dialog(app, params.clone())?;
    super::replace_dialog(app, d);
    Ok(Value::Null)
}

/// The dialog over the draft `fields` (its `names` at least), bound to the active document. Refused when nothing uses
/// the swatches, or they can't be deleted.
pub(crate) fn dialog(app: &mut DesignApp, mut fields: Value) -> Result<Dialog, String> {
    let groups = strings(fields.get("groups"));
    if !groups.is_empty() {
        fields["names"] = json!(members(app, &groups));
    }
    let names = strings(fields.get("names"));
    let used = usage(app, &names)?;
    if used.asks {
        return Ok(bound(app, fields, &used.in_use));
    }
    Err("Delete Swatch: nothing uses these swatches, or they can't be deleted; swatch.delete needs no replacement".into())
}

/// What `swatch.usage` says about the swatches to delete.
struct Usage {
    in_use: Vec<String>,
    /// Whether their delete needs a replacement: some are in use, and no special swatch or placed graphic refuses it
    /// whatever the replacement.
    asks: bool,
}

fn usage(app: &mut DesignApp, names: &[String]) -> Result<Usage, String> {
    if names.is_empty() {
        return Ok(Usage { in_use: Vec::new(), asks: false });
    }
    let used = app.run("swatch.usage", json!({"names": names}))?;
    let swatches = used["swatches"].as_array().map(Vec::as_slice).unwrap_or_default();
    let in_use: Vec<String> = swatches.iter().filter(|u| u["inUse"] == true).filter_map(|u| u["name"].as_str()).map(str::to_owned).collect();
    let locked = app.session.active().is_some_and(|st| names.iter().any(|n| st.doc.swatch(n).is_some_and(|w| w.locked)));
    let asks = !in_use.is_empty() && !locked && !swatches.iter().any(|u| u["placed"] == true);
    Ok(Usage { in_use, asks })
}

fn bound(app: &DesignApp, fields: Value, in_use: &[String]) -> Dialog {
    let mut d = Dialog::new(ID, fields);
    d.document = active_document(app);
    d.fields.insert("inUse".into(), json!(in_use));
    d.fields.entry("with").or_insert(json!(UNNAMED));
    let first = app.session.active().and_then(|st| replacements(&st.doc, &names(&d)).into_iter().next());
    d.fields.entry("replaceWith").or_insert(json!(first.unwrap_or_default()));
    d
}

fn active_document(app: &DesignApp) -> Option<DocKey> {
    app.session.active().map(|st| (st.uid, st.identity_epoch))
}

fn strings(value: Option<&Value>) -> Vec<String> {
    value.and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).map(str::to_owned).collect()
}

fn names(d: &Dialog) -> Vec<String> {
    strings(d.fields.get("names"))
}

/// The colour swatches of `doc` that can take the place of `deleted`, in the Swatches panel's order. The engine takes
/// only these for the base of a tint.
fn replacements(doc: &Document, deleted: &[String]) -> Vec<String> {
    let mut names = doc.swatch_display_order();
    names.retain(|n| !deleted.contains(n) && doc.swatch(n).is_some_and(|w| matches!(w.value, SwatchValue::Color { .. })));
    names
}

/// Runs `swatch.delete`; the deleted swatches leave the selection of the Swatches list.
fn delete(app: &mut DesignApp, params: Value) -> Result<Value, String> {
    let done = app.run("swatch.delete", params)?;
    if let Some(doc) = active_document(app) {
        app.ui.lists.swatches.of(doc).clear();
    }
    Ok(done)
}

/// Runs `swatch.deleteColorGroup` for the groups `groups`; the selection of the Swatches list goes with them.
fn delete_groups(app: &mut DesignApp, groups: &[String], params: Value) -> Result<Value, String> {
    let done = app.run("swatch.deleteColorGroup", params)?;
    if let Some(doc) = active_document(app) {
        app.ui.lists.swatches.of(doc).clear();
    }
    let swatches = done["deleted"].as_u64().and_then(|n| usize::try_from(n).ok()).unwrap_or(0);
    crate::panels::swatches::groups_deleted(app, groups, swatches);
    Ok(done)
}

/// What the dialog asks: which swatch, or how many of the selected ones, something uses.
fn question(app: &DesignApp, d: &Dialog) -> String {
    let lang = &app.ui.language;
    let (names, used) = (names(d), strings(d.fields.get("inUse")));
    let groups = strings(d.fields.get("groups"));
    if let [group] = groups.as_slice() {
        let text = match used.len() {
            1 => tr(lang, "1 swatch in the color group {name} is in use. Choose what replaces it.").to_owned(),
            n => tr(lang, "{n} swatches in the color group {name} are in use. Choose what replaces them.").replace("{n}", &n.to_string()),
        };
        return text.replace("{name}", &crate::rtl::isolate(group));
    }
    if !groups.is_empty() {
        return match used.len() {
            1 => tr(lang, "1 swatch in the selected color groups is in use. Choose what replaces it.").to_owned(),
            n => tr(lang, "{n} swatches in the selected color groups are in use. Choose what replaces them.").replace("{n}", &n.to_string()),
        };
    }
    match (names.as_slice(), used.len()) {
        ([name], _) => tr(lang, "{name} is in use. Choose what replaces it.").replace("{name}", &crate::rtl::isolate(name)),
        (_, 1) => tr(lang, "1 of the selected swatches is in use. Choose what replaces it.").to_owned(),
        (_, n) => tr(lang, "{n} of the selected swatches are in use. Choose what replaces them.").replace("{n}", &n.to_string()),
    }
}

fn form(app: &mut DesignApp, ui: &mut Ui, d: &mut Dialog) -> Option<bool> {
    let lang = app.ui.language.clone();
    let st = app.session.active().filter(|st| Some((st.uid, st.identity_epoch)) == d.document);
    let Some(st) = st else {
        line(ui, tr(&lang, "The document this dialog opened on is no longer active."));
        return None;
    };
    let choices: Vec<(String, String)> = replacements(&st.doc, &names(d)).into_iter().map(|n| (n.clone(), n)).collect();
    let question = question(app, d);
    let (with, replace) = (d.s("with"), d.s("replaceWith"));
    let defined = tr(&lang, "Defined Swatch").to_owned();
    let none_left = choices.is_empty().then(|| tr(&lang, "No other color swatch is left to choose").to_owned());
    let status = d.s("status");
    Stack::new().id_salt("delete_swatch").fill_width().show(ui, |ui, _| {
        line(ui, &question);
        let shown =
            RadioGroup::new(tr(&lang, "Replace with:").to_owned(), Bind::given(with.clone())).id_salt("delete_swatch_with").show(ui, |ui, _| {
                Stack::new().id_salt("delete_swatch_radios").show(ui, |ui, _| {
                    Radio::new(UNNAMED.to_owned()).label(tr(&lang, "Unnamed Swatch").to_owned()).id_salt("delete_swatch_unnamed").show(ui);
                    let radio = Radio::new(DEFINED.to_owned()).label(defined.clone()).id_salt("delete_swatch_defined");
                    let radio = match &none_left {
                        Some(why) => {
                            radio.enabled(false).tooltip(TooltipSpec::new(defined.clone()).disabled_text(why.clone())).description(why.clone())
                        }
                        None => radio,
                    };
                    radio.show(ui);
                });
            });
        let picked = shown.output.events.landed().filter(|next| **next != with).cloned();
        let chosen = pick(ui, "delete_swatch_replace", &defined, &replace, &choices, with == DEFINED && !choices.is_empty());
        for (field, value) in [("with", picked), ("replaceWith", chosen)] {
            if let Some(value) = value {
                d.fields.insert(field.into(), json!(value));
                // The refusal was about the last choice.
                d.fields.remove("status");
            }
        }
        if !status.is_empty() {
            message(ui, tr(&lang, &status), true);
        }
    });
    None
}

/// Delete: one `swatch.delete` or `swatch.deleteColorGroup` with the choice made. A refusal (another document in front, a swatch gone since) keeps the
/// dialog open with the reason, announced.
pub(crate) fn confirm(app: &mut DesignApp, mut d: Dialog) -> Result<Value, String> {
    let done = if d.document.is_none() || d.document != active_document(app) {
        Err(tr(&app.ui.language, "The document this dialog opened on is no longer active.").to_owned())
    } else {
        let groups = strings(d.fields.get("groups"));
        let mut params = json!({"names": if groups.is_empty() { names(&d) } else { groups.clone() }});
        if d.s("with") == DEFINED {
            params["replaceWith"] = json!(d.s("replaceWith"));
        } else {
            params["unnamed"] = json!(true);
        }
        if groups.is_empty() { delete(app, params) } else { delete_groups(app, &groups, params) }
    };
    if let Err(e) = &done {
        d.fields.insert("status".into(), json!(e));
        d.announce_status = true;
        app.ui.dialog = Some(d);
    }
    done
}

#[cfg(test)]
mod tests {
    use super::super::framework::style_forms::tests::{Window, app_of, choose, click, open, shows};
    use super::*;
    use crate::panels::swatches::RowKey;
    use designcraft_doc::ItemId;
    use egui::accesskit::Role;

    /// "Brand" fills a frame and is selected in the Swatches list; nothing uses "Sea".
    fn app() -> (DesignApp, ItemId) {
        let mut app = app_of();
        app.run("swatch.create", json!({"name": "Brand", "color": "#c03060"})).unwrap();
        app.run("swatch.create", json!({"name": "Sea", "color": "#108080"})).unwrap();
        let id = app.run("frame.create", json!({"rect": [72, 72, 200, 200], "content": "unassigned"})).unwrap()["id"].as_u64().unwrap();
        app.run("object.fill", json!({"swatch": "Brand", "ids": [id]})).unwrap();
        select(&mut app, "Brand");
        (app, ItemId(id))
    }

    fn select(app: &mut DesignApp, name: &str) {
        let doc = active_document(app).unwrap();
        app.ui.lists.swatches.of(doc).set(vec![RowKey::Swatch { group: None, name: name.to_owned() }]);
    }

    fn doc(app: &DesignApp) -> &Document {
        &app.session.active().unwrap().doc
    }

    fn asked() -> (Window, ItemId) {
        let (mut app, id) = app();
        request(&mut app, vec!["Brand".to_owned()]);
        (open(app), id)
    }

    fn nothing_selected(app: &DesignApp) -> bool {
        app.ui.lists.swatches.keys_of(active_document(app)).is_empty()
    }

    #[test]
    fn a_swatch_in_use_keeps_its_look_by_default_takes_the_chosen_swatch_or_stays() {
        let (mut h, id) = asked();
        assert!(shows(&h, "Brand is in use. Choose what replaces it."));
        let look = doc(h.state()).resolve_color("Brand", 1.0);
        click(&mut h, Role::Button, "Delete");
        assert!(h.state().ui.dialog.is_none() && nothing_selected(h.state()));
        let d = doc(h.state());
        let fill = &d.item(id).unwrap().fill.swatch;
        assert!(d.swatch("Brand").is_none() && d.swatch(fill).unwrap().hidden, "the fill is an unnamed colour");
        assert_eq!(d.resolve_color(fill, 1.0), look);

        let (mut h, id) = asked();
        click(&mut h, Role::RadioButton, "Defined Swatch");
        choose(&mut h, "Defined Swatch", "Sea");
        click(&mut h, Role::Button, "Delete");
        let d = doc(h.state());
        assert!(d.swatch("Brand").is_none());
        assert_eq!(d.item(id).unwrap().fill.swatch, "Sea");

        let (mut h, _) = asked();
        let before = h.state().session.active().unwrap().doc.clone();
        click(&mut h, Role::Button, "Cancel");
        assert!(h.state().ui.dialog.is_none());
        assert_eq!(doc(h.state()), before.as_ref());
        assert!(!nothing_selected(h.state()), "the selection stays with the swatch");
    }

    #[test]
    fn an_unused_swatch_is_deleted_with_no_dialog() {
        let (mut app, _) = app();
        select(&mut app, "Sea");
        request(&mut app, vec!["Sea".to_owned()]);
        assert!(app.ui.dialog.is_none() && doc(&app).swatch("Sea").is_none());
        assert!(nothing_selected(&app));
    }

    /// A colour group goes with its swatches: at once when nothing uses them, else after the question.
    #[test]
    fn a_color_group_is_deleted_with_its_swatches_and_asks_for_those_in_use() {
        let (mut app, id) = app();
        app.run("swatch.newColorGroup", json!({"name": "Kit", "swatches": ["Brand"]})).unwrap();
        app.run("swatch.newColorGroup", json!({"name": "Spare", "swatches": ["Sea"]})).unwrap();
        request_groups(&mut app, vec!["Spare".to_owned()]);
        assert!(app.ui.dialog.is_none() && doc(&app).swatch("Sea").is_none());
        assert_eq!(doc(&app).color_groups.len(), 1);

        app.run("swatch.create", json!({"name": "Sea", "color": "#108080"})).unwrap();
        request_groups(&mut app, vec!["Kit".to_owned()]);
        let mut h = open(app);
        assert!(shows(&h, "1 swatch in the color group Kit is in use. Choose what replaces it."));
        click(&mut h, Role::RadioButton, "Defined Swatch");
        choose(&mut h, "Defined Swatch", "Sea");
        click(&mut h, Role::Button, "Delete");
        let d = doc(h.state());
        assert!(d.color_groups.is_empty() && d.swatch("Brand").is_none());
        assert_eq!(d.item(id).unwrap().fill.swatch, "Sea");
    }

    /// A special swatch that a damaged document has in the group doesn't keep the dialog from asking.
    #[test]
    fn a_group_with_a_special_swatch_in_it_still_asks_what_replaces_the_others() {
        let (mut app, _) = app();
        app.run("swatch.newColorGroup", json!({"name": "Kit", "swatches": ["Brand"]})).unwrap();
        app.session
            .edit(|d, _| {
                d.color_groups[0].swatches.push("[Black]".into());
                Ok(())
            })
            .unwrap();
        request_groups(&mut app, vec!["Kit".to_owned()]);
        assert_eq!(app.ui.dialog.as_ref().map(|d| d.id.as_str()), Some(ID));
        crate::dialogs::confirm(&mut app).unwrap();
        assert!(doc(&app).color_groups.is_empty() && doc(&app).swatch("[Black]").is_some());
    }

    #[test]
    fn delete_is_refused_once_another_document_is_in_front() {
        let (mut app, _) = app();
        request(&mut app, vec!["Brand".to_owned()]);
        app.run("file.new", json!({})).unwrap();
        app.run("swatch.create", json!({"name": "Brand", "color": "#20a040"})).unwrap();
        assert!(crate::dialogs::confirm(&mut app).is_err());
        assert!(app.ui.dialog.is_some(), "the dialog stays, with the reason");
        assert!(app.session.documents().iter().all(|st| st.doc.swatch("Brand").is_some()));
    }
}
