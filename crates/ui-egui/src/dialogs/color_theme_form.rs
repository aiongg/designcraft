//! Color Theme Tool Options: how a theme's colours are stored when they are applied or added to the swatches. The draft
//! holds the choice's id under `convert`; OK stores it with `colorTheme.options`.

use super::Dialog;
use super::framework::Form;
use crate::DesignApp;
use crate::panels::color_theme::conversion_select;
use craft_ui_widgets::contract::{Props as _, ShowContainer as _};
use craft_ui_widgets::layout_components::Stack;
use designcraft_engine::cmd::color_theme::ThemeConversion;
use egui::Ui;
use serde_json::{Value, json};

pub(crate) const ID: &str = "colorThemeOptions";

pub(crate) const FORM: Form = Form::new(form);

/// The dialog over the stored choice, with `fields` over it.
pub(crate) fn dialog(app: &DesignApp, fields: Value) -> Dialog {
    let mut d = Dialog::new(ID, json!({"convert": app.session.prefs.color_theme_convert.id()}));
    if let Value::Object(fields) = fields {
        d.fields.extend(fields);
    }
    d
}

pub(super) fn confirm(app: &mut DesignApp, d: &Dialog) -> Result<Value, String> {
    app.run("colorTheme.options", json!({"convert": d.s("convert")}))
}

fn form(app: &mut DesignApp, ui: &mut Ui, d: &mut Dialog) -> Option<bool> {
    let held = d.s("convert");
    let shown = ThemeConversion::ALL.into_iter().find(|c| c.id() == held).unwrap_or_default();
    Stack::new().id_salt("color_theme_options").fill_width().show(ui, |ui, _| {
        if let Some(convert) = conversion_select(ui, &app.ui.language, "options", shown) {
            d.fields.insert("convert".into(), json!(convert.id()));
        }
    });
    None
}

#[cfg(test)]
mod tests {
    use super::super::table_layout_kit as kit;
    use super::*;
    use egui::accesskit::Role;

    /// Cancel leaves the setting as it was, OK stores the choice, and the dialog opens on it.
    #[test]
    fn cancel_keeps_the_conversion_and_ok_stores_it() {
        let mut app = kit::app(1, false);
        kit::open(&mut app, "app.colorThemeOptions");
        let mut h = kit::harness(app);
        let stored = |h: &egui_kittest::Harness<'_, DesignApp>| h.state().session.prefs.color_theme_convert;
        assert_eq!(kit::draft(&h).s("convert"), "intent");
        for (button, then) in [("Cancel", ThemeConversion::Intent), ("OK", ThemeConversion::Cmyk)] {
            kit::pick(&mut h, "When applying colors:", "Convert to CMYK");
            assert_eq!(stored(&h), ThemeConversion::Intent, "the list edits the draft only");
            kit::click(&mut h, &[Role::Button], button, 0);
            assert!(h.state().ui.dialog.is_none());
            assert_eq!(stored(&h), then, "{button}");
            kit::reopen(&mut h, "app.colorThemeOptions");
            assert_eq!(kit::draft(&h).s("convert"), then.id());
        }
    }
}
