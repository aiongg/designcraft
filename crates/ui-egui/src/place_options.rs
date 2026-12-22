//! File › Place Options: the choices a file dialog has no room for, kept between sessions. Only the window's own
//! ways to place read them (File › Place, a dropped file, the Properties and task bar buttons); an engine command
//! takes what it is to do as parameters.

use designcraft_doc::PdfCrop;
use serde_json::{Map, Value, json};

use crate::DesignApp;

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct PlaceOptions {
    /// Each file's import options are asked for before it is placed.
    pub show_import_options: bool,
    /// One selected frame takes the picture, in place of its own.
    pub replace_selected: bool,
    /// A caption is asked for after each picture placed.
    pub create_static_captions: bool,
    /// The crops last chosen in the import options of a PDF and of an .ai file, for files placed without asking.
    #[serde(deserialize_with = "known_crop", skip_serializing_if = "Option::is_none")]
    pub pdf_crop: Option<PdfCrop>,
    #[serde(deserialize_with = "known_crop", skip_serializing_if = "Option::is_none")]
    pub artwork_crop: Option<PdfCrop>,
    /// The import options show a preview.
    pub show_preview: bool,
}

/// A crop by its name; one this build doesn't know is none, so the other settings still load.
fn known_crop<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<Option<PdfCrop>, D::Error> {
    let name = <Option<String> as serde::Deserialize>::deserialize(deserializer)?;
    Ok(name.as_deref().and_then(PdfCrop::from_name))
}

impl Default for PlaceOptions {
    fn default() -> Self {
        Self {
            show_import_options: false,
            replace_selected: true,
            create_static_captions: false,
            pdf_crop: None,
            artwork_crop: None,
            show_preview: true,
        }
    }
}

impl PlaceOptions {
    /// The switch a `place.options` key names.
    fn switch(&mut self, key: &str) -> Option<&mut bool> {
        Some(match key {
            "showImportOptions" => &mut self.show_import_options,
            "replaceSelected" => &mut self.replace_selected,
            "createStaticCaptions" => &mut self.create_static_captions,
            _ => return None,
        })
    }

    /// `place.options`: these options with `p` applied, or why `p` can't be.
    fn with(mut self, p: &Value) -> Result<Self, String> {
        const ID: &str = "place.options";
        let none = Map::new();
        let keys = match p {
            Value::Null => &none,
            Value::Object(keys) => keys,
            _ => return Err(format!("{ID}: expected an object of options")),
        };
        for (key, value) in keys {
            if key == "toggle" {
                let name = value.as_str().unwrap_or_default();
                let on = self.switch(name).ok_or_else(|| format!("{ID}: unknown option `{name}`"))?;
                *on = !*on;
                continue;
            }
            let on = self.switch(key).ok_or_else(|| format!("{ID}: unknown option `{key}`"))?;
            *on = value.as_bool().ok_or_else(|| format!("{ID}: {key} must be true or false"))?;
        }
        Ok(self)
    }
}

impl PlaceOptions {
    /// The `caption` a `file.place` or `place.load` of the window's gets.
    pub(crate) fn caption(self) -> Value {
        if self.create_static_captions { json!("click") } else { json!(false) }
    }

    /// The crop last chosen for a PDF, or for an .ai file (`artwork`).
    pub(crate) fn last_crop(&self, artwork: bool) -> Option<PdfCrop> {
        if artwork { self.artwork_crop } else { self.pdf_crop }
    }

    pub(crate) fn remember_crop(&mut self, artwork: bool, crop: PdfCrop) {
        *(if artwork { &mut self.artwork_crop } else { &mut self.pdf_crop }) = Some(crop);
    }

    /// The switches, as `place.options` answers them.
    fn switches(&self) -> Value {
        json!({
            "showImportOptions": self.show_import_options,
            "replaceSelected": self.replace_selected,
            "createStaticCaptions": self.create_static_captions,
        })
    }
}

/// `place.options {…}`: sets the options given, a refused call none, and answers every switch.
pub(crate) fn run(app: &mut DesignApp, p: &Value) -> Result<Value, String> {
    app.ui.place_options = app.ui.place_options.with(p)?;
    Ok(app.ui.place_options.switches())
}

/// Whether the option a File › Place Options row toggles is on.
pub(crate) fn checked(app: &DesignApp, params: &Value) -> Option<bool> {
    let mut options = app.ui.place_options;
    options.switch(params.get("toggle")?.as_str()?).map(|on| *on)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::import_queue::Way;

    /// A refused call changes nothing, also when a good key comes before the bad one.
    #[test]
    fn place_options_apply_whole_or_not_at_all() {
        let start = PlaceOptions::default();
        assert!(start.with(&json!({"createStaticCaptions": true, "replace": false})).unwrap_err().contains("replace"));
        assert!(start.with(&json!({"replaceSelected": 1})).is_err());
        let set = start.with(&json!({"toggle": "replaceSelected"})).unwrap();
        assert_ne!(set.replace_selected, start.replace_selected);
        assert_eq!(PlaceOptions { replace_selected: start.replace_selected, ..set }, start, "the others stay");
    }

    /// File › Place replaces the selected frame's picture only while the option is on, a frame named by Replace Image
    /// takes the file either way, and Edit names the replacement.
    #[test]
    fn file_place_follows_replace_selected_item_and_edit_names_the_step() {
        let mut app = DesignApp::new(designcraft_engine::Session::new(), crate::Services::default());
        app.run("file.new", json!({})).unwrap();
        let svg = |side: u32| {
            let svg = format!("<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{side}\" height=\"{side}\"><rect width=\"9\" height=\"9\"/></svg>");
            designcraft_engine::cmd::base64_encode(svg.as_bytes())
        };
        let frame = app.run("frame.create", json!({"rect": [10, 10, 100, 100], "content": "graphic"})).unwrap()["id"].as_u64().unwrap();
        app.run("file.place", json!({"base64": svg(10), "name": "old.svg", "frame": frame})).unwrap();
        app.run("selection.set", json!({"ids": [frame]})).unwrap();
        assert_eq!(crate::menus::history_row_label(&app, "edit.undo").as_deref(), Some("Undo Place"));

        app.run("place.options", json!({"replaceSelected": false})).unwrap();
        assert_eq!(app.place_file(Way::Place, json!({"base64": svg(20), "name": "new.svg"}), "new.svg".into()).unwrap()["replaced"], false);
        assert!(app.session.loaded.is_some(), "the picture waits in the place cursor");
        assert_eq!(
            app.place_file(Way::Place, json!({"base64": svg(20), "name": "new.svg", "frame": frame}), "new.svg".into()).unwrap()["replaced"],
            true
        );
        assert_eq!(crate::menus::history_row_label(&app, "edit.undo").as_deref(), Some("Undo Replace"));
        app.run("edit.undo", json!({})).unwrap();
        assert_eq!(crate::menus::history_row_label(&app, "edit.redo").as_deref(), Some("Redo Replace"));

        app.run("place.options", json!({"replaceSelected": true})).unwrap();
        app.run("selection.set", json!({"ids": [frame]})).unwrap();
        let after = app.place_file(Way::Place, json!({"base64": svg(20), "name": "new.svg"}), "new.svg".into()).unwrap();
        assert_eq!(after["replaced"], false, "a picture waits already: this one goes after it");
        app.run("place.cancel", json!({})).unwrap();
        app.run("selection.set", json!({"ids": [frame]})).unwrap();
        assert_eq!(app.place_file(Way::Place, json!({"base64": svg(20), "name": "new.svg"}), "new.svg".into()).unwrap()["replaced"], true);
    }
}
