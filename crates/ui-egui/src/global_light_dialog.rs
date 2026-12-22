//! Object › Effects › Global Light…: the angle and the altitude of the light that every shadow and bevel with Use Global
//! Light on shares. It belongs to the document, so the dialog needs no selection. Preview shows the new light on the page
//! while the dialog is open, and OK sets it as one undo step (`object.globalLight`). Only a value the user edited is
//! shown and set: the other follows the document, which Undo, Revert or a command can change while the dialog is open. As
//! in every dialog with a preview, what a command changes while an edited value is previewed goes with the preview.

use craft_ui_widgets::contract::ShowContainer as _;
use craft_ui_widgets::contract::{Props as _, Show as _};
use craft_ui_widgets::display::{Shade, Text};
use craft_ui_widgets::layout_components::Stack;
use craft_ui_widgets::runtime::env::UnitKind;
use egui::Ui;
use serde_json::{Value, json};

use crate::DesignApp;
use crate::dialogs::Dialog;
use crate::effects_dialog::form::{check, dial, field, slid};
use crate::effects_dialog::{DOCUMENT_CLOSED, wrap_angle};

/// The dialog's id.
pub(crate) const ID: &str = "globalLight";
/// The params a previewing dialog shows on the page, while its interaction is open.
const PREVIEWED: &str = "_previewed";
/// The uid of the document whose light the dialog sets.
const DOC: &str = "_doc";
/// The values of the light, as `object.globalLight` names them.
const KEYS: [&str; 2] = ["angle", "altitude"];
/// Which of [`KEYS`] the user edited.
const EDITED: &str = "_edited";
/// The status line while a document other than the dialog's is active.
const OTHER_DOCUMENT: &str = "This light belongs to another document. Switch back to that document, or cancel.";
/// The status line when Global Light is chosen while the document has an action in progress.
const FINISH_INTERACTION: &str = "Finish the action in progress before you open Global Light.";

pub(crate) const FORM: crate::dialogs::framework::Form = crate::dialogs::framework::Form::new(show).width(360.0);

/// Opens the dialog on the active document's light. While the document has an action in progress it does not open, and
/// the status line says why.
pub(crate) fn open(app: &mut DesignApp) -> Result<Value, String> {
    let Some(st) = app.session.active() else { return Err("no document open".into()) };
    if st.interaction.is_some() && !crate::dialogs::open_dialog_owns_interaction(app) {
        app.status_announced(crate::i18n::tr(&app.ui.language, FINISH_INTERACTION).to_string());
        return Err(FINISH_INTERACTION.into());
    }
    // The document's own light, not one the open dialog's preview shows.
    crate::dialogs::end_open_dialog_preview(app);
    let Some(st) = app.session.active() else { return Err("no document open".into()) };
    let mut d = Dialog::new(ID, json!({"preview": true}));
    d.fields.insert(DOC.into(), json!(st.uid));
    follow_document(app, &mut d);
    crate::dialogs::replace_dialog(app, d);
    Ok(Value::Null)
}

fn num(d: &Dialog, key: &str) -> f64 {
    d.fields.get(key).and_then(Value::as_f64).unwrap_or(0.0)
}

/// The user's edit of the angle or the altitude.
fn edit(d: &mut Dialog, key: &str, value: f64) {
    d.fields.insert(key.into(), json!(value));
    let edited = d.fields.entry(EDITED).or_insert_with(|| json!([]));
    if let Some(all) = edited.as_array_mut()
        && !all.iter().any(|k| k == key)
    {
        all.push(json!(key));
    }
}

fn is_edited(d: &Dialog, key: &str) -> bool {
    d.fields.get(EDITED).and_then(Value::as_array).is_some_and(|all| all.iter().any(|k| k == key))
}

/// The light of the dialog's document without a preview on top, in the order of [`KEYS`]. None once it is closed.
fn document_light(app: &DesignApp, d: &Dialog) -> Option<[f64; 2]> {
    let uid = d.fields.get(DOC).and_then(Value::as_u64)?;
    let st = app.session.documents().iter().find(|st| st.uid == uid)?;
    let doc = st.interaction.as_ref().map_or(&st.doc, |it| &it.doc);
    Some([doc.settings.global_light, doc.settings.global_altitude])
}

/// Shows the document's light in the fields the user did not edit.
fn follow_document(app: &DesignApp, d: &mut Dialog) {
    let Some(light) = document_light(app, d) else { return };
    for (key, now) in KEYS.into_iter().zip(light) {
        if !is_edited(d, key) {
            d.fields.insert(key.into(), json!(now));
        }
    }
}

/// The `object.globalLight` params the dialog stands for: the edited values that differ from the document's.
fn params(app: &DesignApp, d: &Dialog) -> Value {
    let light = document_light(app, d).unwrap_or_default();
    let changed = KEYS.into_iter().zip(light).filter(|(key, now)| is_edited(d, key) && num(d, key) != *now);
    Value::Object(changed.map(|(key, _)| (key.to_owned(), json!(num(d, key)))).collect())
}

/// Why the light can't be set now: another document is active, or the dialog's is closed.
fn elsewhere(app: &DesignApp, d: &Dialog) -> Option<&'static str> {
    let uid = d.fields.get(DOC).and_then(Value::as_u64);
    if uid.is_some() && app.session.active().map(|st| st.uid) == uid {
        return None;
    }
    Some(if document_light(app, d).is_some() { OTHER_DOCUMENT } else { DOCUMENT_CLOSED })
}

/// Apply: the preview goes and the edited values are set once. With none that differs from the document's, the dialog
/// closes without an undo step. While another document is active, or the dialog's is closed, the dialog stays open with
/// the reason on its status line.
pub(crate) fn confirm(app: &mut DesignApp, d: &Dialog) -> Result<Value, String> {
    let mut d = d.clone();
    if let Some(e) = elsewhere(app, &d) {
        d.fields.insert("status".into(), json!(e));
        app.ui.dialog = Some(d);
        return Err(e.into());
    }
    if d.fields.contains_key(PREVIEWED) {
        crate::dialogs::end_dialog_preview(app, &mut d);
    }
    let p = params(app, &d);
    if p == json!({}) {
        return Ok(Value::Null);
    }
    crate::panels::properties::effects_menu::apply(app, "object.globalLight", p)
}

/// Preview on: the light shows on the page (redone when a value changes); off: it goes.
fn preview(app: &mut DesignApp, d: &mut Dialog) {
    let shown = d.fields.get(PREVIEWED).cloned();
    if !d.fields.get("preview").and_then(Value::as_bool).unwrap_or(false) {
        if shown.is_some() || d.fields.contains_key(crate::dialogs::PREVIEW_DOC) {
            crate::dialogs::end_dialog_preview(app, d);
            d.fields.remove("status");
        }
        crate::dialogs::clear_preview_replaced(d);
        return;
    }
    if crate::dialogs::preview_in_other_document(app, d) {
        return;
    }
    if let Some(e) = elsewhere(app, d) {
        d.fields.insert("status".into(), json!(e));
        return;
    }
    if d.fields.get("status").and_then(Value::as_str) == Some(OTHER_DOCUMENT) {
        d.fields.remove("status");
    }
    let p = params(app, d);
    if shown.as_ref() == Some(&p) {
        return;
    }
    // Nothing edited (yet, or any more): the page as the document has it.
    if p == json!({}) {
        if shown.is_some() {
            crate::dialogs::take_off_dialog_preview(app, d);
        }
        return;
    }
    if shown.is_none() {
        if let Err(e) = app.session.begin_interaction("Global Light") {
            d.fields.insert("status".into(), json!(e.to_string()));
            return;
        }
        crate::dialogs::record_preview_owner(app, d);
    }
    match app.session.preview("object.globalLight", p.clone()) {
        Ok(()) => d.fields.remove("status"),
        Err(e) => d.fields.insert("status".into(), json!(e.to_string())),
    };
    d.fields.insert(PREVIEWED.into(), p);
}

/// Angle (a dial and degrees), Altitude (a slider and degrees) and Preview.
fn show(app: &mut DesignApp, ui: &mut Ui, d: &mut Dialog) -> Option<bool> {
    let lang = app.ui.language.clone();
    let tr = |s: &str| crate::i18n::tr(&lang, s).to_owned();
    follow_document(app, d);
    Stack::new().id_salt("global_light_form").fill_width().show(ui, |ui, _| {
        let angle = tr("Angle:");
        field(ui, &angle, |ui| {
            if let Some(v) = dial(ui, "global_light_angle", &angle, num(d, "angle")) {
                edit(d, "angle", wrap_angle(v));
            }
        });
        let altitude = tr("Altitude:");
        field(ui, &altitude, |ui| {
            if let Some(v) = slid(ui, "global_light_altitude", &altitude, num(d, "altitude"), UnitKind::Degrees, 0.0..=90.0) {
                edit(d, "altitude", v);
            }
        });
        if let Some(on) = check(ui, "global_light_preview", &tr("Preview"), d.fields.get("preview").and_then(Value::as_bool).unwrap_or(false)) {
            d.fields.insert("preview".into(), json!(on));
        }
        if let Some(status) = d.fields.get("status").and_then(Value::as_str) {
            Text::new(tr(status)).shade(Shade::Muted).show(ui);
        }
    });
    // Once per shown pass, never from a measuring one.
    if !ui.is_sizing_pass() && !craft_ui_widgets::runtime::measure::active(ui.ctx()) {
        preview(app, d);
    }
    None
}

#[cfg(not(target_arch = "wasm32"))]
#[cfg(test)]
mod tests {
    use super::*;
    use crate::dialogs::table_layout_kit as kit;
    use egui::accesskit::Role;

    /// With nothing selected, Global Light opens on the document's light. A typed altitude shows on the page while the
    /// dialog is open, without an undo step; Cancel puts it back, and OK sets it in one undo step.
    #[test]
    fn the_global_light_dialog_previews_and_applies_once() {
        let mut app = kit::app(1, false);
        app.run("selection.set", json!({"ids": []})).unwrap();
        crate::menus::run_ui(&mut app, "effects.globalLight", &Value::Null).unwrap().unwrap();
        let mut h = kit::harness_sized(app, egui::vec2(1000.0, 800.0));
        let altitude = |app: &DesignApp| app.session.doc().unwrap().doc.settings.global_altitude;
        let undo = |app: &DesignApp| app.session.doc().unwrap().history.undo.len();
        let (before, steps) = (altitude(h.state()), undo(h.state()));
        kit::type_and_commit(&mut h, "Altitude:", 0, "60");
        kit::steps(&mut h, 3);
        assert_eq!((altitude(h.state()), undo(h.state())), (60.0, steps), "previewed");
        kit::click(&mut h, &[Role::Button], "Cancel", 0);
        assert_eq!((altitude(h.state()), undo(h.state())), (before, steps));

        crate::menus::activate(h.state_mut(), "object.globalLight", &Value::Null);
        kit::steps(&mut h, 3);
        assert_eq!(kit::draft(&h).id, ID, "the command opens this dialog, not a form of its parameters");
        kit::type_and_commit(&mut h, "Altitude:", 0, "75");
        kit::steps(&mut h, 3);
        kit::click(&mut h, &[Role::Button], "OK", 0);
        assert!(h.state().ui.dialog.is_none());
        assert_eq!((altitude(h.state()), undo(h.state())), (75.0, steps + 1));
        h.state_mut().run("edit.undo", json!({})).unwrap();
        assert_eq!(altitude(h.state()), before);
    }

    /// The light is the one of the document the dialog opened on: OK while another document is active changes neither.
    #[test]
    fn the_global_light_dialog_stays_with_its_document() {
        let mut app = kit::app(1, false);
        open(&mut app).unwrap();
        edit(app.ui.dialog.as_mut().unwrap(), "altitude", 60.0);
        app.run("file.new", json!({})).unwrap();
        let light = |app: &DesignApp| -> Vec<f64> { app.session.documents().iter().map(|st| st.doc.settings.global_altitude).collect() };
        let before = light(&app);
        assert_eq!(crate::dialogs::confirm(&mut app), Err(OTHER_DOCUMENT.to_string()));
        assert_eq!(light(&app), before);
        assert!(app.ui.dialog.is_some(), "the dialog stays open to switch back");
        // The other document closes, then the dialog's own.
        app.session.execute("file.close", &json!({})).unwrap();
        app.session.execute("file.close", &json!({})).unwrap();
        assert_eq!(crate::dialogs::confirm(&mut app), Err(DOCUMENT_CLOSED.to_string()));
    }

    /// A step while the dialog is open: a command, or the user's edit of a value.
    enum Step {
        Run(&'static str, Value),
        Edit(&'static str, f64),
    }

    /// The document's light can change under the open dialog: by a command while nothing is previewed, and by Undo, Redo
    /// and Revert, which end the preview. OK sets the values the user edited over what the document has by then, leaves
    /// the others to the document, and makes one undo step or, with nothing to change, none.
    #[test]
    fn ok_sets_only_the_values_edited_in_the_dialog() {
        let undo = || Step::Run("edit.undo", json!({}));
        // The document starts at (120, 30), is set to the angle 45 and saved so, and the dialog opens.
        let cases = [
            ("edit, then undo the angle", vec![Step::Edit("altitude", 60.0), undo()], (120.0, 60.0), 1),
            ("undo the angle, no edit", vec![undo()], (120.0, 30.0), 0),
            ("a command, then edit", vec![Step::Run("object.globalLight", json!({"angle": 10})), Step::Edit("altitude", 70.0)], (10.0, 70.0), 1),
            ("a command, no edit", vec![Step::Run("object.globalLight", json!({"altitude": 5}))], (45.0, 5.0), 0),
            ("edit, undo, redo", vec![Step::Edit("altitude", 60.0), undo(), Step::Run("edit.redo", json!({}))], (45.0, 60.0), 1),
            ("edit, undo, edit again", vec![Step::Edit("altitude", 60.0), undo(), Step::Edit("altitude", 70.0)], (120.0, 70.0), 1),
            (
                "edit, then revert",
                vec![Step::Run("object.globalLight", json!({"angle": 50})), Step::Edit("altitude", 60.0), Step::Run("file.revert", json!({}))],
                (45.0, 60.0),
                1,
            ),
            ("revert, no edit", vec![Step::Run("object.globalLight", json!({"angle": 50})), Step::Run("file.revert", json!({}))], (45.0, 30.0), 0),
            ("edit and back", vec![Step::Edit("altitude", 60.0), Step::Edit("altitude", 30.0)], (45.0, 30.0), 0),
            ("edit both", vec![Step::Edit("altitude", 60.0), Step::Edit("angle", -20.0)], (-20.0, 60.0), 1),
        ];
        let dir = tempfile::tempdir().unwrap();
        for (n, (name, steps, light, undo_steps)) in cases.into_iter().enumerate() {
            let mut app = kit::app(1, false);
            app.run("object.globalLight", json!({"angle": 120, "altitude": 30})).unwrap();
            app.run("object.globalLight", json!({"angle": 45})).unwrap();
            app.run("file.saveAs", json!({"path": dir.path().join(format!("light-{n}.designcraft"))})).unwrap();
            open(&mut app).unwrap();
            for step in steps {
                match step {
                    Step::Run(id, p) => {
                        app.run(id, p).unwrap();
                    }
                    Step::Edit(key, v) => edit(app.ui.dialog.as_mut().unwrap(), key, v),
                }
                // What a shown pass does after the user's input.
                let mut d = app.ui.dialog.take().unwrap();
                follow_document(&app, &mut d);
                preview(&mut app, &mut d);
                app.ui.dialog = Some(d);
            }
            let undo = |app: &DesignApp| app.session.doc().unwrap().history.undo.len();
            let before = undo(&app);
            crate::dialogs::confirm(&mut app).unwrap();
            let s = &app.session.doc().unwrap().doc.settings;
            assert_eq!((s.global_light, s.global_altitude), light, "{name}");
            assert_eq!(undo(&app), before + undo_steps, "{name}: undo steps");
        }
    }
}
