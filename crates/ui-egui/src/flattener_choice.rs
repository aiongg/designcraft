//! The transparency flattener preset the output dialogs offer and start with. The session's default
//! preset of kind `flattener` is the one a dialog shows until a flattener is chosen in it;
//! `UiState::flattener` is a copy of it for older builds, which know the built-ins' ids only.
//!
//! Values are those of [`flattener::choices`]: a built-in's id, a user preset's name, or empty to keep
//! transparency live.

use craft_ui_widgets::contract::{Politeness, Props as _, Show as _, Sizing, announce};
use craft_ui_widgets::display::{Shade, Text};
use designcraft_doc::page_range::{PageNumbering, resolve_page_range};
use designcraft_doc::{Document, FlattenerSettings, SpreadRef};
use designcraft_engine::flattener;
use designcraft_engine::presets::PresetKind;
use egui::Ui;
use serde_json::{Value, json};

use crate::DesignApp;
use crate::i18n::tr;

/// The value of the default flattener preset.
pub(crate) fn default_value(app: &DesignApp) -> String {
    flattener::default_choice(&app.session)
}

/// The value PDF export uses: the Export PDF dialog's last choice, else the default preset. A preset
/// that no longer exists counts as none, as the dialog shows it.
pub(crate) fn export_value(app: &DesignApp) -> String {
    let default = default_value(app);
    flattener::choice(&app.session, app.ui.pdf_export.resolved_flatten(&default)).unwrap_or_default()
}

/// Preset name `name` as shown: a built-in's is translated inside its brackets.
pub(crate) fn caption(lang: &str, name: &str) -> String {
    match name.strip_prefix('[').and_then(|n| n.strip_suffix(']')) {
        Some(builtin) => format!("[{}]", tr(lang, builtin)),
        None => name.to_owned(),
    }
}

/// The rows of a flattener select, as (value, caption): None, the built-ins, then the user presets.
pub(crate) fn rows(app: &DesignApp) -> Vec<(String, String)> {
    let lang = app.ui.language.as_str();
    std::iter::once((String::new(), tr(lang, "None").to_owned()))
        .chain(flattener::choices(&app.session).into_iter().map(|(value, name)| (value, caption(lang, &name))))
        .collect()
}

/// `app.flattener`: makes the preset `value` names (an id, a name, or empty for none) the default,
/// and lets the Export PDF dialog follow it again.
pub(crate) fn set_default(app: &mut DesignApp, value: &str) -> Result<Value, String> {
    let chosen = flattener::choice(&app.session, value).ok_or_else(|| format!("unknown preset `{value}`"))?;
    let named = flattener::resolve(&app.session, "app.flattener", (!chosen.is_empty()).then(|| json!(chosen)).as_ref()).map_err(|e| e.to_string())?;
    if export_value(app) != chosen {
        app.ui.pdf_export.preset = "Custom".into();
    }
    app.run("preset.setDefault", json!({"kind": FlattenerSettings::ID, "name": named.map(|(name, _)| name)}))?;
    app.ui.pdf_export.flatten.clear();
    app.ui.pdf_export.flatten_chosen = false;
    Ok(json!(chosen))
}

/// After a `preset.*` command: copies the default for older builds, and calls the remembered Export
/// PDF preset Custom when the dialog follows a default that preset doesn't flatten with.
pub(crate) fn follow_default(app: &mut DesignApp) {
    let default = default_value(app);
    app.ui.flattener = if flattener::builtin(&default).is_some() { default.clone() } else { String::new() };
    let pdf = &mut app.ui.pdf_export;
    let preset = designcraft_engine::cmd::pdf_preset(&pdf.preset);
    if pdf.uses_global_flatten() && preset.is_some_and(|p| p.0.get("flatten").and_then(Value::as_str).unwrap_or_default() != default) {
        pdf.preset = "Custom".into();
    }
}

impl DesignApp {
    /// At start, once the interface preferences and the presets are loaded: the global flattener an
    /// older build kept in the preferences becomes the default preset, unless there is one already.
    pub fn adopt_saved_flattener(&mut self) {
        let Some((name, _)) = flattener::builtin(&self.ui.flattener) else { return };
        if !default_value(self).is_empty() {
            return;
        }
        if let Err(e) = self.session.execute("preset.setDefault", &json!({"kind": FlattenerSettings::ID, "name": name})) {
            log::warn!("flattener: the saved default `{name}` could not become the default preset: {e}");
        }
    }
}

/// What to say under a flattener select, if anything. `standard` and `compatibility` are
/// `file.exportPdf`'s (`x1a`, `x3`; `1.3`), `chosen` the select's value, and `transparency` whether the
/// pages to output have any ([`pages_have_transparency`]).
pub(crate) fn note(lang: &str, standard: &str, compatibility: Option<&str>, chosen: &str, transparency: bool) -> Option<String> {
    let always = matches!(standard, "x1a" | "x3") || compatibility == Some("1.3");
    let said = match (chosen.is_empty(), transparency) {
        (false, false) => "These pages have no transparency: the preset has no effect.",
        (true, true) if always => "This setting always flattens transparency: [High Resolution] is used.",
        _ => return None,
    };
    Some(tr(lang, said).to_owned())
}

/// The note for a dialog whose stored preset `name` is gone, so that it shows None.
pub(crate) fn missing_note(lang: &str, name: &str) -> String {
    tr(lang, "Flattener preset {name} no longer exists. None is chosen.").replace("{name}", name)
}

/// Draws `note` muted, and says it once through the polite live region when it changes, since what
/// changed it can be another control. `salt` tells the dialogs apart.
pub(crate) fn show_note(ui: &mut Ui, salt: &'static str, note: Option<String>) {
    let drawn = !(ui.is_sizing_pass() || craft_ui_widgets::runtime::measure::active(ui.ctx()));
    let said = egui::Id::unique(("flattener_note_said", salt));
    if drawn && ui.ctx().data(|d| d.get_temp::<Option<String>>(said)).flatten() != note {
        ui.ctx().data_mut(|d| d.insert_temp(said, note.clone()));
        if let Some(text) = &note {
            announce(ui.ctx(), text.as_str(), Politeness::Polite);
        }
    }
    if let Some(text) = note {
        Text::new(text).shade(Shade::Muted).sizing(Sizing::FillWidth).show(ui);
    }
}

/// What [`pages_have_transparency`] was worked out from: the document's version and the range.
type PagesKey = (u64, u64, u64, PageNumbering, String);

/// Whether the pages `pages` names (as the dialogs' page fields: a range, `all` or empty) of the
/// active document show anything transparent. True when that can't be told: no document, or a range
/// the export would refuse. Kept in `ctx` per version of the document, since dialogs ask every pass.
pub(crate) fn pages_have_transparency(app: &DesignApp, ctx: &egui::Context, pages: &str, numbering: PageNumbering) -> bool {
    let Some(st) = app.session.active() else { return true };
    let doc: &Document = &st.doc;
    let key: PagesKey = (st.uid, st.identity_epoch, st.revision, numbering, pages.to_owned());
    let id = egui::Id::unique("flattener_pages_transparency");
    if let Some((kept, found)) = ctx.data(|d| d.get_temp::<(PagesKey, bool)>(id))
        && kept == key
    {
        return found;
    }
    let found = match resolve_page_range(Some(doc), pages, doc.page_count(), numbering) {
        Ok(range) => range.into_iter().any(|page| page_has_transparency(doc, page)),
        Err(_) => true,
    };
    ctx.data_mut(|d| d.insert_temp(id, (key, found)));
    found
}

/// Whether page `page` shows a transparent parent item, or its spread holds a transparent object
/// (which may reach the page from the one beside it).
fn page_has_transparency(doc: &Document, page: usize) -> bool {
    let Some((si, pi)) = doc.page_loc(page) else { return false };
    let own = doc.spreads.get(si).is_some_and(|sp| sp.items.iter().any(|it| !it.hidden && it.involves_transparency()));
    own || doc.shown_parent_items(SpreadRef::Doc(si), pi).iter().any(|shown| shown.item.involves_transparency())
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::note;
    use crate::UiState;
    use crate::dialogs::table_layout_kit as kit;

    /// Every combination of what the note depends on: it speaks of a preset without effect only when
    /// one is chosen and nothing is transparent, and of forced flattening only when None is chosen,
    /// something is transparent, and the output can't keep it.
    #[test]
    fn the_note_says_when_a_choice_has_no_effect_or_is_overruled() {
        for (standard, compatibility, always) in
            [("none", None, false), ("x4", Some("1.4"), false), ("x1a", None, true), ("x3", None, true), ("none", Some("1.3"), true)]
        {
            for chosen in ["", "high", "Fine"] {
                for transparency in [false, true] {
                    let said = note("en", standard, compatibility, chosen, transparency);
                    let case = format!("{standard} {compatibility:?} {chosen:?} {transparency}");
                    assert_eq!(said.as_ref().is_some_and(|s| s.contains("no effect")), !chosen.is_empty() && !transparency, "{case}");
                    assert_eq!(said.as_ref().is_some_and(|s| s.contains("always")), always && chosen.is_empty() && transparency, "{case}");
                }
            }
        }
    }

    /// The global flattener of an older build's preferences becomes the default preset once: a default
    /// set or cleared since is kept, and a default an older build can't read is not left in its setting.
    #[test]
    fn an_older_builds_global_flattener_becomes_the_default_preset_once() {
        let saved = json!({"flattener": "medium", "pdfExport": {"preset": "Custom", "flatten": ""}});
        let mut app = kit::app(1, false);
        app.ui = UiState::read_preferences(&serde_json::to_vec(&saved).unwrap()).unwrap().ui;
        app.adopt_saved_flattener();
        assert_eq!(super::export_value(&app), "medium");

        app.run("preset.save", json!({"kind": "flattener", "name": "Fine", "settings": {"gradientPpi": 300}})).unwrap();
        app.run("preset.setDefault", json!({"kind": "flattener", "name": "fine"})).unwrap();
        assert_eq!((super::export_value(&app).as_str(), app.ui.flattener.as_str()), ("Fine", ""));
        app.adopt_saved_flattener();
        assert_eq!(super::export_value(&app), "Fine");

        app.run("preset.setDefault", json!({"kind": "flattener", "name": null})).unwrap();
        app.adopt_saved_flattener();
        assert_eq!(super::export_value(&app), "");
    }

    /// The default set in the preset manager is what Export PDF and Print open on, also after a restart
    /// with the PDF preset the dialog starts with, until a flattener is chosen in the dialog.
    #[test]
    fn the_dialogs_open_on_the_default_preset_until_one_is_chosen() {
        let flatten = |app: &crate::DesignApp| app.ui.dialog.as_ref().unwrap().s("flatten");
        let mut app = kit::app(1, false);
        app.run("preset.save", json!({"kind": "flattener", "name": "Fine", "settings": {}})).unwrap();
        app.run("preset.setDefault", json!({"kind": "flattener", "name": "Fine"})).unwrap();
        app.ui = UiState::read_preferences(&serde_json::to_vec(&app.ui).unwrap()).unwrap().ui;
        app.adopt_saved_flattener();
        crate::dialogs::open_pdf_export(&mut app);
        assert_eq!(flatten(&app), "Fine");
        crate::dialogs::open_print(&mut app);
        assert_eq!(flatten(&app), "Fine");

        app.ui.pdf_export.flatten = "low".into();
        app.ui.pdf_export.flatten_chosen = true;
        crate::dialogs::open_pdf_export(&mut app);
        assert_eq!(flatten(&app), "low");
    }

    /// A chosen preset deleted since: the dialog shows None, says so, and exports with live transparency.
    #[test]
    fn a_deleted_preset_shows_as_none_with_a_note() {
        let mut app = kit::app(1, false);
        app.run("preset.save", json!({"kind": "flattener", "name": "Fine", "settings": {}})).unwrap();
        app.ui.pdf_export.flatten = "fine".into();
        app.ui.pdf_export.flatten_chosen = true;
        crate::dialogs::open_pdf_export(&mut app);
        assert_eq!(app.ui.dialog.as_ref().unwrap().s("flatten"), "Fine", "the preset as it is spelled now");
        app.run("preset.delete", json!({"kind": "flattener", "names": ["Fine"]})).unwrap();
        crate::dialogs::open_pdf_export(&mut app);
        assert_eq!(app.ui.dialog.as_ref().unwrap().s("flatten"), "");
        let h = kit::harness(app);
        use egui_kittest::kittest::Queryable as _;
        assert!(h.query_all_by_label_contains("no longer exists").next().is_some(), "the note shows");
    }
}
