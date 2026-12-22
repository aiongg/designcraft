//! Object Layer Options: which layers the selected graphics show. The dialog lists those of the first graphic that has
//! any; a change goes by the layer's key to every graphic it was opened for.

use super::layer_list::{self, Layer};
use super::{Dialog, placements};
use crate::DesignApp;
use serde_json::{Value, json};

/// The dialog over the selected graphics; the error says that none has layers.
pub(crate) fn dialog(app: &mut DesignApp) -> Result<Dialog, String> {
    if !designcraft_engine::cmd::selection_can_have_layers(&app.session) {
        return Err("Select a placed graphic with layers".into());
    }
    let listed = app.session.execute("object.graphicLayers", &json!({})).map_err(|e| e.to_string())?;
    let layers = listed["layers"].as_array().into_iter().flatten().map(|layer| {
        json!({
            "name": layer["name"], "key": layer.get("key").unwrap_or(&layer["name"]), "depth": layer["depth"],
            "visible": layer["visible"], "original": layer["originalVisible"], "shown": layer["visible"],
        })
    });
    let mut fields = placements::fields(app);
    fields.insert("layers".into(), layers.collect());
    for key in ["comps", "problem", "warnings", "approximate", "approximated"] {
        if let Some(told) = listed.get(key) {
            fields.insert(key.into(), told.clone());
        }
    }
    Ok(Dialog::new("layerOptions", Value::Object(fields)))
}

/// What `object.graphicLayers` or `object.layerOptions` answers of a picture that isn't drawn exactly.
fn approximation(lang: &str, answer: impl Fn(&str) -> Value) -> Option<String> {
    if answer("approximate") != true {
        return None;
    }
    layer_list::approximation(lang, answer("approximated").as_u64())
}

/// The note under the list of `d`: about the layers the graphic shows, so there is none once `layers` differ from them.
pub(super) fn note(d: &Dialog, layers: &[Layer], lang: &str) -> Option<String> {
    let rows = d.fields.get("layers").and_then(Value::as_array)?;
    let as_shown = rows.iter().zip(layers).all(|(row, layer)| row["shown"] == layer.visible);
    if as_shown { approximation(lang, |key| d.fields.get(key).cloned().unwrap_or_default()) } else { None }
}

/// Has the status line say of the change `done` that its pictures aren't exact.
fn tell(app: &mut DesignApp, done: Value) -> Value {
    if let Some(note) = approximation(&app.ui.language, |key| done[key].clone()) {
        app.status_announced(note);
    }
    done
}

/// The dialog's OK.
pub(super) fn confirm(app: &mut DesignApp, d: Dialog) -> Result<Value, String> {
    let rows = d.fields.get("layers").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
    let Some(ids) = d.fields.get("ids").filter(|ids| ids.is_array()) else {
        // A dialog a script opened over fields of its own: it gives the selection the whole choice.
        let hidden: Vec<Value> = rows.iter().filter(|layer| layer["visible"] == false).map(|layer| json!(Layer::read(layer).key)).collect();
        // Without `useDefaults`, a list with nothing turned off resets the graphics to their files' layers: showing
        // every layer is a choice too, and only `false` makes it.
        let use_defaults = d.fields.get("useDefaults").and_then(Value::as_bool).unwrap_or(hidden.is_empty());
        let hidden = if use_defaults { Vec::new() } else { hidden };
        return app.run("object.layerOptions", json!({"hidden": hidden, "useDefaults": use_defaults})).map(|done| tell(app, done));
    };
    let mut params = if d.b("useDefaults") {
        json!({"hidden": [], "useDefaults": true})
    } else {
        // Without `shown`, after Use File Defaults, a row differs from what every graphic may show.
        let changed = |row: &&Value| row["shown"] != row["visible"];
        let changes: Vec<Value> = rows.iter().filter(changed).map(|row| Layer::read(row).change()).collect();
        if changes.is_empty() {
            return Ok(Value::Null);
        }
        json!({"layers": changes})
    };
    params["ids"] = ids.clone();
    match placements::activate(app, &d).and_then(|()| app.run("object.layerOptions", params)) {
        Ok(done) => Ok(tell(app, done)),
        Err(e) => super::graphic_import::keep(app, d, e),
    }
}

#[cfg(test)]
mod tests {
    use super::super::graphic_import::option_tests::{layered_pdf, layered_psd};
    use super::super::{confirm as ok, table_layout_kit as kit};
    use super::*;
    use designcraft_engine::cmd::base64_encode;
    use egui::accesskit::Role;

    const CHECK: &[Role] = &[Role::CheckBox];

    fn place(app: &mut DesignApp, name: &str, bytes: &[u8]) -> u64 {
        let placed = app.run("file.place", json!({"base64": base64_encode(bytes), "name": name, "x": 0, "y": 0, "width": 100})).unwrap();
        placed["id"].as_u64().unwrap()
    }

    fn hidden(app: &DesignApp, id: u64) -> Vec<String> {
        app.session.doc().unwrap().doc.item(designcraft_doc::ItemId(id)).unwrap().pdf_hidden_layers.clone()
    }

    /// A change goes by name to the graphics the dialog was opened for that have the layer, whatever is selected at OK, as
    /// one undo step; the others stay as they were. Other edits meanwhile are no matter; one that gives a graphic another
    /// file refuses it.
    #[test]
    fn a_layer_changes_in_every_graphic_the_dialog_was_opened_for() {
        let mut app = kit::app(1, false);
        let both = place(&mut app, "both.pdf", &layered_pdf(&[("Text", true), ("Photo", true)]));
        let text = place(&mut app, "text.pdf", &layered_pdf(&[("Text", true), ("Notes", true)]));
        app.run("object.layerOptions", json!({"ids": [text], "hidden": ["Notes"]})).unwrap();
        app.run("selection.set", json!({"ids": [both, text]})).unwrap();
        kit::open(&mut app, "app.layerOptions");
        let mut h = kit::harness(app);
        kit::click(&mut h, CHECK, "Show layer Photo", 0);
        h.state_mut().run("selection.set", json!({"ids": [text]})).unwrap();
        let steps = kit::undo_steps(&h);
        kit::click(&mut h, &[Role::Button], "OK", 0);
        assert_eq!(kit::undo_steps(&h), steps + 1);
        let app = h.state_mut();
        assert_eq!((hidden(app, both), hidden(app, text)), (vec!["Photo".to_string()], vec!["Notes".to_string()]));

        app.run("selection.set", json!({"ids": [both, text]})).unwrap();
        kit::open(app, "app.layerOptions");
        let d = app.ui.dialog.as_mut().unwrap();
        d.fields["layers"][0]["visible"] = json!(false);
        app.run("frame.create", json!({"rect": [0, 0, 10, 10]})).unwrap();
        let other = base64_encode(&layered_pdf(&[("Text", true)]));
        app.run("file.place", json!({"base64": other, "name": "other.pdf", "frame": text})).unwrap();
        assert!(ok(app).unwrap_err().contains("changed"));
        assert!(!app.ui.dialog.as_ref().unwrap().s("status").is_empty(), "the dialog stays and says why");
        assert_eq!(hidden(app, both), ["Photo"]);
    }

    /// Of two layers with one name in a PSD, OK hides the one chosen, in one undo step; the other PSD the dialog was opened
    /// for hides its own at the same place. A comp brings both back to what it shows.
    #[test]
    fn a_layer_of_a_psd_is_a_choice_of_its_own() {
        let mut app = kit::app(1, false);
        let ids = ["a.psd", "b.psd"].map(|name| place(&mut app, name, &layered_psd()));
        app.run("selection.set", json!({"ids": ids})).unwrap();
        kit::open(&mut app, "app.layerOptions");
        let mut h = kit::harness(app);
        kit::click(&mut h, CHECK, "Show layer Logo", 1);
        let steps = kit::undo_steps(&h);
        kit::click(&mut h, &[Role::Button], "OK", 0);
        assert_eq!(kit::undo_steps(&h), steps + 1);
        assert_eq!(ids.map(|id| hidden(h.state(), id)), [["Art/Logo"], ["Art/Logo"]]);

        kit::open(h.state_mut(), "app.layerOptions");
        kit::steps(&mut h, 3);
        assert!(kit::picker_shows(&h, "Layer Comp", "Web"), "the layers show as that comp has them");
        kit::pick(&mut h, "Layer Comp", "Print");
        kit::click(&mut h, &[Role::Button], "OK", 0);
        assert_eq!(ids.map(|id| hidden(h.state(), id)), [["Logo"], ["Logo"]]);
    }

    /// A graphic without layers gets the reason, not an empty dialog.
    #[test]
    fn a_graphic_without_layers_opens_no_dialog() {
        let mut app = kit::app(1, false);
        let plain = place(&mut app, "plain.pdf", &layered_pdf(&[]));
        app.run("selection.set", json!({"ids": [plain]})).unwrap();
        assert!(app.run("app.layerOptions", json!({})).unwrap_err().contains("this graphic has no layers"));
        assert!(app.ui.dialog.is_none());
    }
}
