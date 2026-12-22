//! Object › Effects › Global Light…: the angle and the altitude of the light that every shadow and bevel with Use Global
//! Light on shares. It belongs to the document, so the dialog needs no selection. Preview shows the new light on the page
//! while the dialog is open, and OK sets it as one undo step (`object.globalLight`).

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
use crate::effects_dialog::wrap_angle;

/// The dialog's id.
pub(crate) const ID: &str = "globalLight";
/// The params a previewing dialog shows on the page, while its interaction is open.
const PREVIEWED: &str = "_previewed";
/// The uid of the document whose light the dialog sets.
const DOC: &str = "_doc";
/// The light as the dialog opened on it.
const OPENED: &str = "_opened";
/// The status line while a document other than the dialog's is active, or its own is closed.
const OTHER_DOCUMENT: &str = "This light belongs to another document. Switch back to that document, or cancel.";
/// The status line when Global Light is chosen while the document has an action in progress.
const FINISH_INTERACTION: &str = "Finish the action in progress before you open Global Light.";

pub(crate) const FORM: crate::dialogs::framework::Form = crate::dialogs::framework::Form::new(show).width(360.0);

/// Opens the dialog on the active document's light. While the document has an action in progress it does not open, and
/// the status line says why.
pub(crate) fn open(app: &mut DesignApp) -> Result<Value, String> {
    let Some(st) = app.session.active() else { return Err("no document open".into()) };
    if st.interaction.is_some() && !crate::dialogs::open_dialog_owns_interaction(app) {
        app.status(crate::i18n::tr(&app.ui.language, FINISH_INTERACTION).to_string());
        return Err(FINISH_INTERACTION.into());
    }
    // The document's own light, not one the open dialog's preview shows.
    crate::dialogs::end_open_dialog_preview(app);
    let Some(st) = app.session.active() else { return Err("no document open".into()) };
    let light = json!({"angle": st.doc.settings.global_light, "altitude": st.doc.settings.global_altitude});
    let mut d = Dialog::new(ID, json!({"angle": light["angle"], "altitude": light["altitude"], "preview": true}));
    d.fields.insert(DOC.into(), json!(st.uid));
    d.fields.insert(OPENED.into(), light);
    crate::dialogs::replace_dialog(app, d);
    Ok(Value::Null)
}

fn num(d: &Dialog, key: &str) -> f64 {
    d.fields.get(key).and_then(Value::as_f64).unwrap_or(0.0)
}

/// The `object.globalLight` params the dialog stands for.
fn params(d: &Dialog) -> Value {
    json!({"angle": num(d, "angle"), "altitude": num(d, "altitude")})
}

/// Whether the document the dialog opened on is the active one.
fn on_its_document(app: &DesignApp, d: &Dialog) -> bool {
    let uid = d.fields.get(DOC).and_then(Value::as_u64);
    uid.is_some() && app.session.active().map(|st| st.uid) == uid
}

/// Apply: the preview goes and the light is set once. Left as it was, the dialog closes without an undo step. While
/// another document is active the dialog stays open, with the reason on its status line.
pub(crate) fn confirm(app: &mut DesignApp, d: &Dialog) -> Result<Value, String> {
    let mut d = d.clone();
    if !on_its_document(app, &d) {
        d.fields.insert("status".into(), json!(OTHER_DOCUMENT));
        app.ui.dialog = Some(d);
        return Err(OTHER_DOCUMENT.into());
    }
    if d.fields.contains_key(PREVIEWED) {
        crate::dialogs::end_dialog_preview(app, &mut d);
    }
    let p = params(&d);
    if d.fields.get(OPENED) == Some(&p) {
        return Ok(Value::Null);
    }
    app.run("object.globalLight", p)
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
    if !on_its_document(app, d) {
        d.fields.insert("status".into(), json!(OTHER_DOCUMENT));
        return;
    }
    if d.fields.get("status").and_then(Value::as_str) == Some(OTHER_DOCUMENT) {
        d.fields.remove("status");
    }
    let p = params(d);
    // The page shows this light already: as previewed, or as the document has it.
    if shown.as_ref().or(d.fields.get(OPENED)) == Some(&p) {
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
    Stack::new().id_salt("global_light_form").fill_width().show(ui, |ui, _| {
        let angle = tr("Angle:");
        field(ui, &angle, |ui| {
            if let Some(v) = dial(ui, "global_light_angle", &angle, num(d, "angle")) {
                d.fields.insert("angle".into(), json!(wrap_angle(v)));
            }
        });
        let altitude = tr("Altitude:");
        field(ui, &altitude, |ui| {
            if let Some(v) = slid(ui, "global_light_altitude", &altitude, num(d, "altitude"), UnitKind::Degrees, 0.0..=90.0) {
                d.fields.insert("altitude".into(), json!(v));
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
        app.ui.dialog.as_mut().unwrap().fields.insert("altitude".into(), json!(60.0));
        app.run("file.new", json!({})).unwrap();
        let light = |app: &DesignApp| -> Vec<f64> { app.session.documents().iter().map(|st| st.doc.settings.global_altitude).collect() };
        let before = light(&app);
        assert_eq!(crate::dialogs::confirm(&mut app), Err(OTHER_DOCUMENT.to_string()));
        assert_eq!(light(&app), before);
        assert!(app.ui.dialog.is_some(), "the dialog stays open to switch back");
    }
}
