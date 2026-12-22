//! Flattener Preview Preset: the preset the Flattener Preview panel flattens with, opened by its
//! Choose Preset… button and by `app.flattenerPreviewPreset`. OK keeps the choice and refreshes the
//! highlight; the export dialogs keep theirs.

use craft_ui_widgets::contract::{Bind, Entry, Props as _, Show as _, ShowContainer as _, Sizing};
use craft_ui_widgets::form::Field;
use craft_ui_widgets::pickers::Select;
use designcraft_engine::flattener;
use egui::Ui;
use serde_json::{Value, json};

use crate::DesignApp;
use crate::dialogs::Dialog;
use crate::dialogs::framework::Form;
use crate::flattener_preview::NO_PRESET;
use crate::i18n::tr;
use crate::state::FlattenerHighlight as H;

pub(crate) const ID: &str = "flattenerPreviewPreset";

pub(crate) const FORM: Form = Form::new(show).width(360.0);

pub(crate) const TITLE: &str = "Flattener Preview Preset";

/// The value chosen, as `UiState::flattener_preset` keeps it.
const PRESET: &str = "preset";

pub(crate) fn open(app: &mut DesignApp) {
    let stored = app.ui.flattener_preset.clone();
    // A preset that is gone shows as what the preview uses in its place.
    let now = if stored == NO_PRESET { stored } else { flattener::choice(&app.session, &stored).unwrap_or_default() };
    crate::dialogs::end_open_dialog_preview(app);
    crate::dialogs::replace_dialog(app, Dialog::new(ID, json!({PRESET: now})));
}

fn show(app: &mut DesignApp, ui: &mut Ui, d: &mut Dialog) -> Option<bool> {
    let lang = app.ui.language.as_str();
    let rows: Vec<(String, String)> = std::iter::once((String::new(), tr(lang, "Same as Export PDF").to_owned()))
        // The select's None has the empty value, which here follows Export PDF.
        .chain(crate::flattener_choice::rows(app).into_iter().map(|(v, name)| (if v.is_empty() { NO_PRESET.to_owned() } else { v }, name)))
        .collect();
    let now = d.s(PRESET);
    let at = rows.iter().position(|(v, _)| *v == now).unwrap_or(0);
    let entries: Vec<_> = rows.iter().enumerate().map(|(i, (_, name))| Entry::new(i, name.clone())).collect();
    let label = tr(lang, "Preset:").to_owned();
    Field::new(label.clone()).id_salt("flattener_preview_preset_field").sizing(Sizing::FillWidth).show(ui, |ui, _| {
        let out = Select::new(label.clone(), Bind::given(at), &entries).id_salt("flattener_preview_preset").show(ui);
        if let Some((value, _)) = out.events.committed().and_then(|i| rows.get(*i)) {
            d.fields.insert(PRESET.into(), json!(value));
        }
    });
    None
}

/// OK: refreshes whether or not Auto Refresh is on, when there is a highlight and a spread to show it on.
pub(crate) fn confirm(app: &mut DesignApp, d: &Dialog) -> Result<Value, String> {
    let done = app.run("view.flattenerPreview", json!({"preset": d.s(PRESET)}))?;
    if app.ui.flattener_highlight != H::None {
        // Without a document spread in view there is nothing to refresh.
        let _ = crate::flattener_preview::refresh(app);
    }
    Ok(done)
}
