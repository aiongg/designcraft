//! Custom Spread Flattener Settings: the flattener settings some spreads have of their own, opened by
//! the Pages panel's Spread Flattening › Custom… and by `app.spreadFlattenerSettings`. A preset picked
//! in it is copied by value. OK runs `layout.spreadFlattening`.
//!
//! The draft holds the spreads by id: pages inserted or deleted while the dialog is open move the
//! spreads behind them, and an index would then name another spread.

use craft_theme::variant::Tone;
use craft_ui_widgets::contract::{Bind, Entry, Props as _, Show as _, ShowContainer as _, Sizing};
use craft_ui_widgets::display::Text;
use craft_ui_widgets::form::Field;
use craft_ui_widgets::layout_components::Stack;
use craft_ui_widgets::pickers::Select;
use designcraft_doc::{FlattenerSettings, Spread, SpreadFlatten};
use designcraft_engine::flattener;
use egui::Ui;
use serde_json::{Value, json};

use crate::DesignApp;
use crate::dialogs::Dialog;
use crate::dialogs::framework::Form;
use crate::i18n::tr;

pub(crate) const ID: &str = "spreadFlattener";

pub(crate) const FORM: Form = Form::new(show).width(460.0);

const COMMAND: &str = "app.spreadFlattenerSettings";

/// Draft fields: the spreads' ids, the settings by their JSON names, and the preset picked last
/// (empty without one).
const SPREADS: &str = "spreads";
const SETTINGS: &str = "settings";
const PRESET: &str = "preset";

/// The settings of its own that `spread` has.
fn own_settings(spread: &Spread) -> Option<FlattenerSettings> {
    match spread.flatten {
        Some(SpreadFlatten::Custom { settings }) => Some(settings),
        _ => None,
    }
}

fn settings_of(d: &Dialog) -> FlattenerSettings {
    d.fields.get(SETTINGS).and_then(|v| serde_json::from_value(v.clone()).ok()).unwrap_or_default()
}

/// The settings of the preset with the select value `value`; `None` for no preset or one that is gone.
fn preset_settings(app: &DesignApp, value: &str) -> Option<FlattenerSettings> {
    let value = (!value.is_empty()).then(|| json!(value))?;
    flattener::resolve(&app.session, COMMAND, Some(&value)).ok().flatten().map(|(_, settings)| settings)
}

/// `app.spreadFlattenerSettings`: opens the dialog on `spreads`, else on those the Pages panel selects.
/// It starts with the settings they share, else with those of the preset PDF export uses.
pub(crate) fn command(app: &mut DesignApp, p: &Value) -> Result<Value, String> {
    crate::dialogs::end_open_dialog_preview(app);
    let st = app.session.active().ok_or("no document open")?;
    let given = p.get("spreads").filter(|v| !v.is_null()).cloned().or_else(|| crate::panels::pages::flattening_spreads(app));
    let indices = designcraft_engine::cmd::flattening_spreads(COMMAND, &st.doc, &json!({"spreads": given})).map_err(|e| e.to_string())?;
    let spreads: Vec<&Spread> = indices.iter().filter_map(|si| st.doc.spreads.get(*si)).map(|sp| &**sp).collect();
    let shared = spreads.first().and_then(|sp| own_settings(sp)).filter(|own| spreads.iter().all(|sp| own_settings(sp) == Some(*own)));
    let (preset, settings) = match shared {
        Some(settings) => (String::new(), settings),
        None => {
            let output = crate::flattener_choice::export_value(app);
            match preset_settings(app, &output) {
                Some(settings) => (output, settings),
                None => ("medium".to_owned(), flattener::builtin("medium").map(|(_, settings)| settings).unwrap_or_default()),
            }
        }
    };
    let ids: Vec<u64> = spreads.iter().map(|sp| sp.id.0).collect();
    let mut d = Dialog::new(ID, json!({SPREADS: ids, SETTINGS: settings, PRESET: preset}));
    d.document = Some((st.uid, st.identity_epoch));
    crate::dialogs::replace_dialog(app, d);
    Ok(Value::Null)
}

/// Where the draft's spreads are now, without those that are gone; why there are none to change.
fn spreads_now(app: &DesignApp, d: &Dialog) -> Result<Vec<usize>, String> {
    let lang = app.ui.language.as_str();
    let Some(st) = app.session.active().filter(|st| d.document == Some((st.uid, st.identity_epoch))) else {
        return Err(tr(lang, "The document this dialog opened on is no longer active.").to_owned());
    };
    let ids: Vec<u64> = d.fields.get(SPREADS).and_then(|v| serde_json::from_value(v.clone()).ok()).unwrap_or_default();
    let now: Vec<usize> = st.doc.spreads.iter().enumerate().filter(|(_, sp)| ids.contains(&sp.id.0)).map(|(si, _)| si).collect();
    if now.is_empty() {
        return Err(tr(lang, "The document's pages have changed. Close this dialog and choose the spreads again.").to_owned());
    }
    Ok(now)
}

/// Which spreads OK changes, or why it can't.
fn caption(app: &DesignApp, d: &Dialog) -> String {
    let lang = app.ui.language.as_str();
    let spreads = match spreads_now(app, d) {
        Ok(spreads) => spreads,
        Err(e) => return e,
    };
    let (&[si], Some(st)) = (spreads.as_slice(), app.session.active()) else {
        return tr(lang, "{count} spreads").replace("{count}", &spreads.len().to_string());
    };
    let first = st.doc.first_page_of_spread(si);
    let last = first + st.doc.spreads.get(si).map_or(0, |sp| sp.pages.len().saturating_sub(1));
    let text = if last > first { "Spread {number} (pages {first} to {last})" } else { "Spread {number} (page {first})" };
    tr(lang, text)
        .replace("{number}", &(si + 1).to_string())
        .replace("{first}", &app.session.page_label(first))
        .replace("{last}", &app.session.page_label(last))
}

fn show(app: &mut DesignApp, ui: &mut Ui, d: &mut Dialog) -> Option<bool> {
    let lang = app.ui.language.clone();
    Stack::new().id_salt("spread_flattener").fill_width().show(ui, |ui, _| {
        let caption = caption(app, d);
        Text::new(caption.clone()).sizing(Sizing::FillWidth).show(ui);
        preset_field(app, ui, d);
        let mut settings = settings_of(d);
        if crate::flattener_options_dialog::settings_fields(ui, &lang, &mut settings) {
            d.fields.insert(SETTINGS.into(), json!(settings));
            d.fields.remove("status");
        }
        // Why OK was refused, until the next edit, unless the caption says it already.
        let status = d.s("status");
        if !status.is_empty() && status != caption {
            Text::new(status).tone(Tone::Bad).sizing(Sizing::FillWidth).show(ui);
        }
    });
    None
}

/// The preset whose values the settings are, which a pick replaces; "Custom" when they are no picked
/// preset's.
fn preset_field(app: &DesignApp, ui: &mut Ui, d: &mut Dialog) {
    let lang = app.ui.language.as_str();
    let picked = d.s(PRESET);
    let current = if preset_settings(app, &picked) == Some(settings_of(d)) { picked } else { String::new() };
    // The None of an output's select has no settings to copy.
    let mut rows = crate::flattener_choice::rows(app);
    rows.retain(|(value, _)| !value.is_empty());
    if current.is_empty() {
        rows.insert(0, (String::new(), tr(lang, "Custom").to_owned()));
    }
    let entries: Vec<Entry<String>> = rows.into_iter().map(|(value, caption)| Entry::new(value, caption)).collect();
    let label = tr(lang, "Preset:").to_owned();
    Field::new(label.clone()).id_salt("spread_flattener_preset_field").sizing(Sizing::FillWidth).show(ui, |ui, _| {
        let out = Select::new(label.clone(), Bind::given(current.clone()), &entries).keeps_name(true).id_salt("spread_flattener_preset").show(ui);
        if let Some(next) = out.events.committed().filter(|next| **next != current)
            && let Some(settings) = preset_settings(app, next)
        {
            d.fields.insert(PRESET.into(), json!(next));
            d.fields.insert(SETTINGS.into(), json!(settings));
            d.fields.remove("status");
        }
    });
}

/// OK. A refusal keeps the dialog open and says why.
pub(crate) fn confirm(app: &mut DesignApp, mut d: Dialog) -> Result<Value, String> {
    let done = spreads_now(app, &d)
        .and_then(|spreads| app.run("layout.spreadFlattening", json!({"spreads": spreads, "mode": "custom", "settings": d.fields.get(SETTINGS)})));
    if let Err(e) = &done {
        d.fields.insert("status".into(), json!(e));
        d.announce_status = true;
        app.ui.dialog = Some(d);
    }
    done
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use crate::DesignApp;
    use crate::dialogs::table_layout_kit as kit;

    /// Every spread's override with its settings, as `layout.getSpreadFlattening` gives them.
    fn overrides(app: &mut DesignApp) -> Vec<Value> {
        app.run("layout.getSpreadFlattening", json!({})).unwrap()["spreads"].as_array().unwrap().clone()
    }

    fn modes(app: &mut DesignApp) -> Vec<String> {
        overrides(app).iter().map(|o| o["override"].as_str().unwrap().to_owned()).collect()
    }

    /// A picked preset fills in its values, and a value changed by hand makes them Custom. OK stores the
    /// values themselves: the dialog opens on them again, and editing the preset leaves the spread as it is.
    #[test]
    fn a_presets_values_are_copied_and_a_hand_edit_makes_them_custom() {
        let mut app = kit::app(2, false);
        app.run("preset.save", json!({"kind": "flattener", "name": "Fine", "settings": {"rasterVectorBalance": 80, "gradientPpi": 400}})).unwrap();
        app.run("app.spreadFlattenerSettings", json!({"spreads": [1]})).unwrap();
        let mut h = kit::harness(app);
        kit::pick(&mut h, "Preset:", "Fine");
        assert!(kit::picker_shows(&h, "Preset", "Fine"));
        assert_eq!(kit::draft(&h).fields["settings"]["rasterVectorBalance"], 80);

        kit::type_and_commit_named_like(&mut h, "Line Art and Text Resolution", 0, "5000");
        assert!(kit::picker_shows(&h, "Preset", "Custom"));
        let undo = kit::undo_steps(&h);
        crate::dialogs::confirm(h.state_mut()).unwrap();
        assert_eq!(kit::undo_steps(&h), undo + 1);
        let app = h.state_mut();
        let stored = overrides(app);
        assert_eq!(stored[0]["override"], "default");
        let settings = stored[1]["settings"].clone();
        assert_eq!((&settings["rasterVectorBalance"], &settings["gradientPpi"], &settings["lineArtPpi"]), (&json!(80), &json!(400), &json!(2400)));

        app.run("preset.save", json!({"kind": "flattener", "name": "Fine", "settings": {"rasterVectorBalance": 10}})).unwrap();
        assert_eq!(overrides(app), stored);
        app.run("app.spreadFlattenerSettings", json!({"spreads": [1]})).unwrap();
        assert_eq!(app.ui.dialog.as_ref().unwrap().fields["settings"], settings);
    }

    /// Pages inserted while the dialog is open: OK changes the spread it opened on where that is now, and
    /// refuses, changing nothing, once the insertion has rebuilt that spread as a new one.
    #[test]
    fn pages_inserted_meanwhile_never_make_ok_change_another_spread() {
        let mut app = kit::app(3, false);
        // A spread that doesn't shuffle keeps its id when the pages around it are laid out again.
        app.run("layout.spreadShuffle", json!({"spread": 1, "allow": false})).unwrap();
        app.run("app.spreadFlattenerSettings", json!({"spreads": [1]})).unwrap();
        app.run("layout.pages.insert", json!({"count": 1, "after": 0})).unwrap();
        crate::dialogs::confirm(&mut app).unwrap();
        assert_eq!(modes(&mut app), ["default", "default", "custom", "default"]);

        app.run("app.spreadFlattenerSettings", json!({"spreads": [3]})).unwrap();
        app.run("layout.pages.insert", json!({"count": 1, "after": 1})).unwrap();
        let before = overrides(&mut app);
        crate::dialogs::confirm(&mut app).unwrap_err();
        assert_eq!(overrides(&mut app), before);
        assert!(app.ui.dialog.as_ref().is_some_and(|d| d.id == super::ID && !d.s("status").is_empty()));
    }
}
