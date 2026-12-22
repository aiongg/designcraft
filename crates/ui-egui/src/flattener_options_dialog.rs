//! Flattener Preset Options: the name and settings of a transparency flattener preset, opened by the
//! preset manager's New… and Edit… and by `app.flattenerPresetOptions`. OK saves through the
//! `preset.*` commands, so presets stay out of the document's undo history.
//!
//! [`open_custom`] shows the same settings without a name, for one output that saves no preset. The
//! dialog it was opened from waits in `Dialog::under` and comes back on OK and Cancel. Other dialogs
//! draw the settings with [`settings_fields`].

use craft_theme::variant::Tone;
use craft_ui_widgets::choice::Checkbox;
use craft_ui_widgets::contract::{Bind, Politeness, Props as _, Show as _, ShowContainer as _, Sizing, announce};
use craft_ui_widgets::display::{Shade, Text};
use craft_ui_widgets::form::{Field, FieldGroup, Help, SliderField, SliderFieldLayout};
use craft_ui_widgets::layout_components::Stack;
use craft_ui_widgets::runtime::env::Label;
use craft_ui_widgets::text::{NumberField, StepArrows, TextField};
use designcraft_doc::FlattenerSettings;
use designcraft_doc::presets::same_name;
use designcraft_engine::flattener;
use designcraft_engine::presets::{self, PresetKind, Source};
use egui::Ui;
use serde_json::{Value, json};

use crate::DesignApp;
use crate::dialogs::Dialog;
use crate::dialogs::framework::Form;
use crate::i18n::tr;

pub(crate) const ID: &str = "flattenerPreset";

pub(crate) const FORM: Form = Form::new(show).width(460.0).accepts(accepts);

/// Draft fields: the preset's name (absent for [`open_custom`]), the name it had when it was opened
/// to be edited, and the settings by their JSON names.
const NAME: &str = "name";
const ORIGINAL: &str = "original";
const SETTINGS: &str = "settings";

/// The kind's id in `preset.*` commands.
const KIND: &str = FlattenerSettings::ID;

/// A preset name's length limit.
const NAME_CHARS: usize = 100;

pub(crate) fn title(d: &Dialog) -> &'static str {
    if is_custom(d) { "Transparency Flattener Settings" } else { "Flattener Preset Options" }
}

fn is_custom(d: &Dialog) -> bool {
    !d.fields.contains_key(NAME)
}

/// The draft's settings as `preset.save` would store them, or why it refuses them.
fn checked_settings(d: &Dialog) -> Result<FlattenerSettings, String> {
    let kind = presets::kind(KIND).ok_or_else(|| presets::unknown_kind(KIND))?;
    let settings = kind.normalise("preset.save", d.fields.get(SETTINGS).unwrap_or(&Value::Null)).map_err(|e| e.to_string())?;
    serde_json::from_value(settings).map_err(|e| e.to_string())
}

/// A draft's `settings` as the controls show them: one that isn't a value of its setting shows as
/// the default, and OK refuses it until an edit has replaced it by what is shown.
pub(crate) fn shown_settings(settings: Option<&Value>) -> FlattenerSettings {
    let mut shown = json!(FlattenerSettings::default());
    for (key, value) in settings.and_then(Value::as_object).into_iter().flatten() {
        let mut with = shown.clone();
        with[key.as_str()] = value.clone();
        if serde_json::from_value::<FlattenerSettings>(with.clone()).is_ok() {
            shown = with;
        }
    }
    serde_json::from_value(shown).unwrap_or_default()
}

/// Opens the dialog with `fields` over the preset manager when that is open, which it returns to.
fn open(app: &mut DesignApp, fields: Value) {
    let under = app.ui.dialog.take().and_then(|mut d| match d.id.as_str() {
        crate::presets_dialog::ID => Some(Box::new(d)),
        // Opened again over itself: it still returns to the manager under it.
        ID => d.under.take(),
        _ => None,
    });
    let mut d = Dialog::new(ID, fields);
    d.under = under;
    app.ui.dialog = Some(d);
}

/// A new preset: the settings of preset `based_on` and its name with "copy", or the defaults and the
/// first free "Untitled Preset".
pub(crate) fn open_new(app: &mut DesignApp, based_on: Option<&str>) -> Result<(), String> {
    let (name, settings) = match based_on {
        Some(base) => {
            let kind = presets::kind(KIND).ok_or_else(|| presets::unknown_kind(KIND))?;
            let settings = presets::get::<FlattenerSettings>(&app.session, base).ok_or_else(|| format!("unknown preset `{base}`"))?;
            let copy = kind
                .copy_name(&app.session, base)
                .ok_or_else(|| tr(&app.ui.language, "No free name for a copy of {name}.").replace("{name}", base))?;
            (copy, settings)
        }
        None => (untitled(app), FlattenerSettings::default()),
    };
    open_copy(app, &settings, &name);
    Ok(())
}

/// A new preset with `settings`, named `name` until the user names it.
pub(crate) fn open_copy(app: &mut DesignApp, settings: &FlattenerSettings, name: &str) {
    open(app, json!({NAME: name, SETTINGS: settings}));
}

/// Preset Options for user preset `name`; built-ins can't be edited.
pub(crate) fn open_edit(app: &mut DesignApp, name: &str) -> Result<(), String> {
    let found = presets::saved::<FlattenerSettings>(&app.session).into_iter().find(|(n, _)| same_name(n, name.trim()));
    let Some((name, settings)) = found else {
        return Err(match flattener::builtin(name) {
            Some((builtin, _)) => format!("`{builtin}` is a built-in preset; give `basedOn` to make a preset from it"),
            None => format!("unknown preset `{name}`"),
        });
    };
    open(app, json!({NAME: name, ORIGINAL: name, SETTINGS: settings}));
    Ok(())
}

/// The settings alone, starting from `settings`, over the open dialog. OK puts them as an object in
/// that dialog's `flatten` field; no preset is saved.
pub(crate) fn open_custom(app: &mut DesignApp, settings: &FlattenerSettings) -> Result<(), String> {
    let under = app.ui.dialog.take_if(|d| d.id != ID).ok_or("no dialog is open to take the settings")?;
    let mut d = Dialog::new(ID, json!({SETTINGS: settings}));
    d.under = Some(Box::new(under));
    app.ui.dialog = Some(d);
    Ok(())
}

/// `app.flattenerPresetOptions`.
pub(crate) fn command(app: &mut DesignApp, p: &Value) -> Result<Value, String> {
    let text = |k: &str| p.get(k).and_then(Value::as_str);
    let custom = p.get("custom").filter(|v| !v.is_null());
    match (text("name"), text("basedOn"), custom) {
        (None, None, Some(value)) => {
            let resolved = flattener::resolve(&app.session, "app.flattenerPresetOptions", Some(value)).map_err(|e| e.to_string())?;
            open_custom(app, &resolved.map(|(_, settings)| settings).unwrap_or_default())
        }
        (Some(name), None, None) => open_edit(app, name),
        (None, based_on, None) => open_new(app, based_on),
        _ => Err("give one of `name`, `basedOn` and `custom`".into()),
    }
    .map(|()| Value::Null)
}

/// The first of "Untitled Preset", "Untitled Preset 2", … that no preset has.
fn untitled(app: &DesignApp) -> String {
    let base = tr(&app.ui.language, "Untitled Preset");
    let listed = presets::names::<FlattenerSettings>(&app.session);
    // One more name than there are presets, so one is free.
    std::iter::once(base.to_owned())
        .chain((2..=listed.len() + 2).map(|n| format!("{base} {n}")))
        .find(|name| !listed.iter().any(|l| same_name(&l.name, name)))
        .unwrap_or_else(|| base.to_owned())
}

/// Whether OK can save under the name typed: why not, or what to say when it replaces a preset. A
/// preset being edited keeps its own name or takes a free one; a new one may replace another.
fn check_name(app: &DesignApp, d: &Dialog) -> Result<Option<String>, String> {
    let lang = app.ui.language.as_str();
    let name = d.s(NAME);
    if name.trim().is_empty() {
        return Err(tr(lang, "Enter a preset name.").to_owned());
    }
    let name = presets::user_name::<FlattenerSettings>(&name)?;
    let original = d.fields.get(ORIGINAL).and_then(Value::as_str);
    let taken = presets::names::<FlattenerSettings>(&app.session).iter().any(|l| l.source == Source::User && same_name(&l.name, &name));
    match original {
        _ if !taken => Ok(None),
        Some(original) if same_name(original, &name) => Ok(None),
        Some(_) => Err(tr(lang, "A preset named {name} exists.").replace("{name}", &name)),
        None => Ok(Some(tr(lang, "A preset named {name} exists. OK replaces its settings.").replace("{name}", &name))),
    }
}

/// Whether OK is offered.
fn accepts(app: &DesignApp, d: &Dialog) -> bool {
    is_custom(d) || check_name(app, d).is_ok()
}

fn show(app: &mut DesignApp, ui: &mut Ui, d: &mut Dialog) -> Option<bool> {
    let lang = app.ui.language.clone();
    Stack::new().id_salt("flattener_preset").fill_width().show(ui, |ui, _| {
        if !is_custom(d) {
            name_field(app, ui, d);
        }
        let mut settings = shown_settings(d.fields.get(SETTINGS));
        if settings_fields(ui, &lang, &mut settings) {
            d.fields.insert(SETTINGS.into(), json!(settings));
            d.fields.remove("status");
        }
        // Why OK was refused, until the next edit.
        let status = d.s("status");
        if !status.is_empty() {
            Text::new(status).tone(Tone::Bad).sizing(Sizing::FillWidth).show(ui);
        }
    });
    None
}

/// The name, with what is wrong with it or what OK would replace as its help line.
fn name_field(app: &DesignApp, ui: &mut Ui, d: &mut Dialog) {
    let label = tr(&app.ui.language, "Name:").to_owned();
    let (tone, said) = match check_name(app, d) {
        Err(e) => (Tone::Bad, Some(e)),
        Ok(replaces) => (Tone::Warn, replaces),
    };
    let mut field = Field::new(label.clone()).id_salt("flattener_preset_name_field").sizing(Sizing::FillWidth);
    if let Some(text) = &said {
        field = field.help(Help::Status(tone, Label::from(text.clone())));
    }
    field.show(ui, |ui, _| {
        let now = d.s(NAME);
        let out = TextField::new(label.clone(), Bind::given(now.clone())).id_salt("flattener_preset_name").limit(NAME_CHARS).show(ui);
        if let Some(next) = out.events.landed().filter(|next| **next != now).cloned() {
            d.fields.insert(NAME.into(), json!(next));
            d.fields.remove("status");
            let said = match check_name(app, d) {
                Ok(replaces) => replaces,
                Err(e) => Some(e),
            };
            if let Some(text) = said {
                announce(ui.ctx(), text, Politeness::Polite);
            }
        }
    });
}

/// The controls of one flattener preset's settings, in the interface language `lang`. Returns whether
/// one was edited. Typed numbers are held to their range, which is announced; text that is no number
/// leaves the setting as it was.
pub(crate) fn settings_fields(ui: &mut Ui, lang: &str, settings: &mut FlattenerSettings) -> bool {
    let before = *settings;
    FieldGroup::new(tr(lang, "Transparency Flattener Settings").to_owned()).id_salt("flattener_settings").show(ui, |ui, _| {
        balance(ui, lang, &mut settings.raster_vector_balance);
        let hint = "600 to 1200 ppi suits fine text and thin lines.";
        ppi(ui, lang, "Line Art and Text Resolution:", hint, &mut settings.line_art_ppi);
        let hint = "150 to 300 ppi is enough for gradients.";
        ppi(ui, lang, "Gradient and Mesh Resolution:", hint, &mut settings.gradient_ppi);
    });
    check(ui, lang, "Convert All Text to Outlines", &mut settings.outline_text);
    if flattener::STROKES_OPTION {
        check(ui, lang, "Convert All Strokes to Outlines", &mut settings.outline_strokes);
    } else {
        Text::new(tr(lang, flattener::STROKES_NOTE).to_owned()).shade(Shade::Muted).sizing(Sizing::FillWidth).show(ui);
    }
    check(ui, lang, "Clip Complex Regions", &mut settings.clip_complex_regions);
    *settings != before
}

/// Raster/Vector Balance: a slider and its number.
fn balance(ui: &mut Ui, lang: &str, value: &mut u32) {
    let label = tr(lang, "Raster/Vector Balance:").to_owned();
    Field::new(label.clone()).id_salt("flattener_balance_field").sizing(Sizing::FillWidth).show(ui, |ui, _| {
        let marks = [(0.0, tr(lang, "More raster").to_owned()), (100.0, tr(lang, "More vector").to_owned())];
        let out = SliderField::new(label.clone(), Bind::given(f64::from(*value)), 0.0..=100.0)
            .id_salt("flattener_balance")
            .layout(SliderFieldLayout::Inline)
            .step(1.0)
            .marks_labelled(marks)
            .show(ui);
        if let Some(next) = out.events.landed().filter(|v| v.is_finite()) {
            // In range, so the cast is exact.
            *value = next.round().clamp(0.0, 100.0) as u32;
        }
        if out.out_of_range.is_some() {
            announce_held(ui, lang, &label, *value);
        }
    });
}

/// Says that a typed number became `value`, the nearest one allowed.
fn announce_held(ui: &Ui, lang: &str, label: &str, value: u32) {
    let said = tr(lang, "{label} set to {value}").replace("{label}", label.trim_end_matches(':')).replace("{value}", &value.to_string());
    announce(ui.ctx(), said, Politeness::Polite);
}

/// A resolution in whole ppi, with `hint` as its help line. A typed number outside the range becomes
/// its nearer end.
fn ppi(ui: &mut Ui, lang: &str, label: &'static str, hint: &str, value: &mut u32) {
    let caption = tr(lang, label).to_owned();
    let help = Help::Text(Label::from(tr(lang, hint).to_owned()));
    let (least, most) = (f64::from(FlattenerSettings::MIN_PPI), f64::from(FlattenerSettings::MAX_PPI));
    Field::new(caption.clone()).id_salt(("flattener_ppi_field", label)).help(help).sizing(Sizing::FillWidth).show(ui, |ui, _| {
        let out = NumberField::new(caption.clone(), Bind::given(Some(f64::from(*value))))
            .id_salt(("flattener_ppi", label))
            .range(least..=most)
            .step(1.0)
            .step_arrows(StepArrows::Leading)
            .snap_typed(true)
            .fixed_decimals(0)
            .commit_decimals(0)
            .unit("ppi")
            .show(ui);
        if let Some(next) = out.edit.events.landed().copied().flatten().filter(|v| v.is_finite()) {
            // In range, so the cast is exact.
            *value = next.round().clamp(least, most) as u32;
        }
        if out.out_of_range.is_some() {
            announce_held(ui, lang, &caption, *value);
        }
    });
}

fn check(ui: &mut Ui, lang: &str, label: &'static str, on: &mut bool) {
    let out = Checkbox::new(Bind::given(*on)).label(tr(lang, label).to_owned()).id_salt(("flattener_check", label)).show(ui);
    if let Some(next) = out.events.committed().copied() {
        *on = next;
    }
}

/// OK. A refusal keeps the dialog open and says why. Settings that can't be saved are refused before
/// the preset is renamed.
pub(crate) fn confirm(app: &mut DesignApp, mut d: Dialog) -> Result<Value, String> {
    let done = checked_settings(&d).and_then(|settings| {
        let saved = if is_custom(&d) { Value::Null } else { save(app, &mut d, &settings)? };
        Ok((settings, saved))
    });
    match done {
        Ok((settings, saved)) => {
            closed(app, &mut d);
            match (saved["name"].as_str(), app.ui.dialog.as_mut()) {
                (Some(name), Some(manager)) => {
                    crate::presets_dialog::select_user(manager, KIND, name);
                    let message = tr(&app.ui.language, "Saved {name}.").replace("{name}", name);
                    let message = crate::presets_dialog::with_warning(&app.ui.language, message, &saved);
                    crate::presets_dialog::report(app, message);
                }
                (None, Some(caller)) => crate::flattener_choice::give_settings(caller, &settings),
                _ => {}
            }
            Ok(saved)
        }
        Err(e) => {
            d.fields.insert("status".into(), json!(e));
            d.announce_status = true;
            app.ui.dialog = Some(d);
            Err(e)
        }
    }
}

/// Saves the preset with `settings`, renaming the one being edited first. Returns `{name, warning?}`.
fn save(app: &mut DesignApp, d: &mut Dialog, settings: &FlattenerSettings) -> Result<Value, String> {
    check_name(app, d)?;
    let name = d.s(NAME).trim().to_owned();
    let mut warning = Value::Null;
    if let Some(original) = d.fields.get(ORIGINAL).and_then(Value::as_str).filter(|o| *o != name).map(str::to_owned) {
        let renamed = app.run("preset.rename", json!({"kind": KIND, "name": original, "newName": name}))?;
        warning = renamed["warning"].clone();
        // This dialog and those under it are not in `app.ui.dialog` while it is confirmed.
        crate::flattener_choice::rename_in_dialogs(d.under.as_deref_mut(), &original, &name);
        // Should the save below fail, OK again saves the renamed preset.
        d.fields.insert(ORIGINAL.into(), json!(name));
    }
    let mut saved = app.run("preset.save", json!({"kind": KIND, "name": name, "settings": settings}))?;
    if !warning.is_null() {
        saved["warning"] = warning;
    }
    Ok(saved)
}

/// The dialog closes, by OK or Cancel: the one it was opened from shows again.
pub(crate) fn closed(app: &mut DesignApp, d: &mut Dialog) {
    app.ui.dialog = d.under.take().map(|under| *under);
}

#[cfg(test)]
mod tests {
    use egui::accesskit::Role;
    use egui::{Key, Modifiers};
    use serde_json::{Value, json};

    use crate::DesignApp;
    use crate::dialogs::table_layout_kit as kit;

    /// An app with user presets `Client A` (balance 80) and `Client C`, and the manager open on `select`.
    fn manager(select: &str) -> DesignApp {
        let mut app = kit::app(1, false);
        app.run("preset.save", json!({"kind": "flattener", "name": "Client A", "settings": {"rasterVectorBalance": 80}})).unwrap();
        app.run("preset.save", json!({"kind": "flattener", "name": "Client C", "settings": {}})).unwrap();
        app.run("app.managePresets", json!({"kind": "flattener", "select": select})).unwrap();
        app
    }

    fn set(app: &mut DesignApp, key: &str, value: Value) {
        app.ui.dialog.as_mut().unwrap().fields.insert(key.into(), value);
    }

    fn user_presets(app: &mut DesignApp) -> Vec<(String, Value)> {
        let list = app.run("preset.list", json!({"kind": "flattener", "settings": true})).unwrap();
        let user = list.as_array().unwrap().iter().filter(|l| l["source"] == "user");
        user.map(|l| (l["name"].as_str().unwrap().to_owned(), l["settings"].clone())).collect()
    }

    fn dialog_id(app: &DesignApp) -> Option<&str> {
        app.ui.dialog.as_ref().map(|d| d.id.as_str())
    }

    /// Which names OK takes. A new preset may replace a saved one, an edited one may not; neither takes an
    /// empty name or one kept for the built-ins. What OK refuses, confirming refuses too and saves nothing.
    #[test]
    fn ok_takes_a_free_name_and_replaces_only_for_a_new_preset() {
        let refused = ["", "  ", "[High Resolution]", "High Resolution", "high", "[Mine]"];
        let cases = refused.iter().map(|n| (*n, false, false)).chain([("Client B", true, true), ("client a", true, true), ("client c", true, false)]);
        for (name, for_new, for_edit) in cases {
            for (params, taken) in [(json!({}), for_new), (json!({"name": "Client A"}), for_edit)] {
                let mut app = manager("Client A");
                let before = user_presets(&mut app);
                app.run("app.flattenerPresetOptions", params.clone()).unwrap();
                set(&mut app, "name", json!(name));
                assert_eq!(super::accepts(&app, app.ui.dialog.as_ref().unwrap()), taken, "{name:?} {params}");
                assert_eq!(crate::dialogs::confirm(&mut app).is_ok(), taken, "{name:?} {params}");
                if !taken {
                    assert_eq!(dialog_id(&app), Some(super::ID), "a refusal keeps the dialog open");
                    assert_eq!(user_presets(&mut app), before, "{name:?} {params}");
                }
            }
        }
    }

    /// Editing under a new name renames the preset: one preset with the edited settings, still the default,
    /// and selected in the manager, which shows again. The document's undo history holds none of it.
    #[test]
    fn an_edit_under_a_new_name_renames_the_preset_and_returns_to_the_manager() {
        let mut app = manager("Client A");
        app.run("preset.setDefault", json!({"kind": "flattener", "name": "Client A"})).unwrap();
        let undo = app.session.doc().unwrap().history.undo.len();
        app.run("app.flattenerPresetOptions", json!({"name": "client a"})).unwrap();
        set(&mut app, "name", json!("Client B"));
        app.ui.dialog.as_mut().unwrap().fields["settings"]["lineArtPpi"] = json!(1200);
        crate::dialogs::confirm(&mut app).unwrap();

        let presets = user_presets(&mut app);
        assert_eq!(presets.iter().map(|(n, _)| n.as_str()).collect::<Vec<_>>(), ["Client B", "Client C"]);
        assert_eq!((&presets[0].1["lineArtPpi"], &presets[0].1["rasterVectorBalance"]), (&json!(1200), &json!(80)));
        assert_eq!(crate::flattener_choice::export_value(&app), "Client B");
        assert_eq!(dialog_id(&app), Some(crate::presets_dialog::ID));
        assert_eq!(app.ui.dialog.as_ref().unwrap().fields["selected"]["flattener"], "user:Client B");
        assert_eq!(app.session.doc().unwrap().history.undo.len(), undo);
    }

    /// New… starts from the preset selected in the manager, a built-in's name without its brackets; a typed
    /// number out of range becomes the nearest allowed one, text that is no number changes nothing, and the
    /// slider and its number are one value. Escape goes back to the manager and saves nothing.
    #[test]
    fn new_starts_from_the_selected_preset_and_holds_numbers_to_their_range() {
        let mut app = manager("[Low Resolution]");
        let before = user_presets(&mut app);
        let low = app.run("flattener.resolve", json!({"flatten": "low"})).unwrap()["settings"].clone();
        crate::presets_dialog::new_flattener_preset(&mut app);
        let mut h = kit::harness(app);
        let settings = |h: &egui_kittest::Harness<'_, DesignApp>| kit::draft(h).fields["settings"].clone();
        assert_eq!(settings(&h), low);
        assert!(!kit::draft(&h).s("name").contains('['));

        kit::type_and_commit_named_like(&mut h, "Gradient and Mesh Resolution", 0, "5000");
        assert_eq!(settings(&h)["gradientPpi"], 2400);
        kit::type_and_commit_named_like(&mut h, "Line Art and Text Resolution", 0, "10");
        assert_eq!(settings(&h)["lineArtPpi"], 36);
        kit::type_and_commit_named_like(&mut h, "Line Art and Text Resolution", 0, "abc");
        assert_eq!(settings(&h)["lineArtPpi"], 36);

        kit::click_named_like(&mut h, &[Role::Slider], "Raster/Vector Balance", 0);
        kit::key(&mut h, Key::Home, Modifiers::NONE);
        assert_eq!(settings(&h)["rasterVectorBalance"], 0);
        kit::type_and_commit_named_like(&mut h, "Raster/Vector Balance", 0, "60");
        assert_eq!(settings(&h)["rasterVectorBalance"], 60);

        kit::key(&mut h, Key::Escape, Modifiers::NONE);
        assert_eq!(dialog_id(h.state()), Some(crate::presets_dialog::ID));
        assert_eq!(user_presets(h.state_mut()), before);
    }

    /// Settings that can't be saved are refused before anything changes, whichever way they are wrong: an
    /// edited preset keeps its name and values, and the dialog under settings for one export keeps its choice.
    #[test]
    fn bad_settings_rename_nothing_and_never_become_the_defaults() {
        for bad in [json!("fine"), json!(-1), json!(5000), json!(300.5), Value::Null] {
            let mut app = manager("Client A");
            let before = user_presets(&mut app);
            app.run("app.flattenerPresetOptions", json!({"name": "Client A"})).unwrap();
            set(&mut app, "name", json!("Client B"));
            app.ui.dialog.as_mut().unwrap().fields["settings"]["lineArtPpi"] = bad.clone();
            assert!(crate::dialogs::confirm(&mut app).is_err(), "{bad}");
            assert_eq!(dialog_id(&app), Some(super::ID), "a refusal keeps the dialog open");
            assert_eq!(user_presets(&mut app), before, "{bad}");

            crate::dialogs::open_print(&mut app);
            set(&mut app, "flatten", json!("low"));
            app.run("app.flattenerPresetOptions", json!({"custom": {"gradientPpi": 100}})).unwrap();
            app.ui.dialog.as_mut().unwrap().fields["settings"]["lineArtPpi"] = bad.clone();
            assert!(crate::dialogs::confirm(&mut app).is_err(), "{bad}");
            let shown = super::shown_settings(app.ui.dialog.as_ref().unwrap().fields.get("settings"));
            assert_eq!(shown.gradient_ppi, 100, "the good settings still show with {bad}");
            crate::dialogs::cancel(&mut app);
            assert_eq!(app.ui.dialog.as_ref().unwrap().s("flatten"), "low", "{bad}");
        }
    }

    /// Settings for one export: OK gives them to the dialog they were opened from, whose export then sends
    /// them, and saves no preset; Cancel leaves that dialog as it was.
    #[test]
    fn custom_settings_go_to_the_dialog_they_were_opened_from() {
        let mut app = manager("Client A");
        let before = user_presets(&mut app);
        crate::dialogs::open_print(&mut app);
        set(&mut app, "flatten", json!("low"));
        let open = json!({"custom": {"gradientPpi": 100}});
        app.run("app.flattenerPresetOptions", open.clone()).unwrap();
        crate::dialogs::cancel(&mut app);
        assert_eq!(crate::dialogs::print_dialog::print_params(app.ui.dialog.as_ref().unwrap())["flatten"], "low");

        app.run("app.flattenerPresetOptions", open).unwrap();
        app.ui.dialog.as_mut().unwrap().fields["settings"]["lineArtPpi"] = json!(600);
        crate::dialogs::confirm(&mut app).unwrap();
        assert_eq!(dialog_id(&app), Some("print"));
        let sent = crate::dialogs::print_dialog::print_params(app.ui.dialog.as_ref().unwrap())["flatten"].clone();
        assert_eq!((&sent["gradientPpi"], &sent["lineArtPpi"]), (&json!(100), &json!(600)));
        assert_eq!(user_presets(&mut app), before);
    }
}
