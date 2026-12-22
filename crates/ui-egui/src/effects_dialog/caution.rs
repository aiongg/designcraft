//! The notes under a blend mode of the Effects dialog and the Effects panel: the caution for a mode that can add unwanted
//! colors to the spot colors it blends, and in the dialog the advice about the transparency blend space. The dialog's
//! read the draft, the panel's the document, and neither refuses a mode.

use std::borrow::Borrow;

use craft_theme::variant::Tone;
use craft_ui_widgets::contract::{Politeness, Props as _, Show as _};
use craft_ui_widgets::display::{Shade, Text};
use craft_ui_widgets::notices::Notice;
use craft_ui_widgets::style::TypeRole;
use designcraft_color::BlendMode;
use designcraft_doc::{Effects, Item, ItemId, Level, Transparency};
use designcraft_engine::DocState;
use egui::Ui;
use serde_json::{Value, json};

use super::form::{PageCx, dialog_doc};
use super::{ID, OPENED, effects_json, ids, params, revision_key, targets};
use crate::DesignApp;
use crate::dialogs::Dialog;

/// The cautions for the shown level of the draft, each `{effect, mode, spots}` with a null `effect` for the level's own
/// blend. Finding them can compose text, so they stay until [`FOUND_FOR`] changes.
const FOUND: &str = "_cautions";
/// The document state, the level and its draft [`FOUND`] is for.
const FOUND_FOR: &str = "_cautionsFor";
/// The level, the page and the cautions last shown, to tell the ones an edit brought.
const SHOWN: &str = "_cautionsShown";

/// What the Difference and Exclusion modes need care with, whatever colors they blend.
const BLEND_SPACE_ADVICE: &str = "Difference and Exclusion change the look strongly when the transparency blend space changes.";

/// The caution for `mode` on something that uses the spot colors `spots`, in `lang`, naming up to three of them.
pub(crate) fn text(lang: &str, mode: BlendMode, spots: &[String]) -> String {
    const NAMED: usize = 3;
    let tr = |s: &str| crate::i18n::tr(lang, s).to_owned();
    let mut names: Vec<String> = spots.iter().take(NAMED).map(|name| crate::rtl::isolate(name)).collect();
    if spots.len() > NAMED {
        names.push(tr("{n} more").replace("{n}", &(spots.len() - NAMED).to_string()));
    }
    let names = match names.split_last() {
        Some((last, rest)) if !rest.is_empty() => tr("{names} and {last}").replace("{last}", last).replace("{names}", &rest.join(", ")),
        _ => names.concat(),
    };
    let message = if spots.len() == 1 {
        "{mode} can add unwanted colors to the spot color {names}. Choose another mode or convert the spot color to process."
    } else {
        "{mode} can add unwanted colors to the spot colors {names}. Choose another mode or convert the spot colors to process."
    };
    tr(message).replace("{mode}", &tr(mode.label())).replace("{names}", &names)
}

/// A mode that needs the caution, with the effect whose Mode it is (`None` for the level's own blend) and the spot colors
/// it blends on the objects that have it.
type Caution = (Option<&'static str>, BlendMode, Vec<String>);

/// The cautions for `level` of `items`, objects of `st`'s document or edited copies of them: each mode once.
fn find<I: Borrow<Item>>(app: &DesignApp, st: &DocState, items: impl IntoIterator<Item = I>, level: Level) -> Vec<Caution> {
    let mut found: Vec<Caution> = Vec::new();
    for item in items {
        for caution in designcraft_engine::cmd::blend_cautions(&st.doc, &app.session.cache, item.borrow(), level) {
            match found.iter_mut().find(|(effect, mode, _)| (*effect, *mode) == (caution.effect, caution.mode)) {
                Some((.., spots)) => {
                    for spot in caution.spots {
                        if !spots.contains(&spot) {
                            spots.push(spot);
                        }
                    }
                }
                None => found.push((caution.effect, caution.mode, caution.spots)),
            }
        }
    }
    found
}

/// Shows `caution` under the control of the blend mode, which `key` tells from another one's.
fn note(ui: &mut Ui, key: &str, caution: &str) {
    Notice::new(Tone::Warn, caution.to_owned()).id_salt(("fx_caution", key)).show(ui);
}

/// Says `caution` aloud, as one an edit brought.
fn say(ui: &Ui, lang: &str, caution: &str) {
    let said = crate::i18n::tr(lang, "Caution: {message}").replace("{message}", caution);
    craft_ui_widgets::contract::announce(ui.ctx(), said, Politeness::Polite);
}

/// Whether this run of the interface is only measured: nothing it shows is seen yet.
fn is_measured(ui: &Ui) -> bool {
    ui.is_sizing_pass() || craft_ui_widgets::runtime::measure::active(ui.ctx())
}

/// `t` with the edits `patch` makes to it, one level of the dialog's [`params`].
fn drafted(mut t: Transparency, patch: &Value) -> Transparency {
    fn merge(base: &mut Value, patch: &Value) {
        match (base, patch) {
            (Value::Object(base), Value::Object(patch)) => {
                for (k, v) in patch {
                    merge(base.entry(k.clone()).or_insert(Value::Null), v);
                }
            }
            (base, patch) => *base = patch.clone(),
        }
    }
    if let Some(blend) = patch["blend"].as_str().and_then(BlendMode::parse) {
        t.blend = blend;
    }
    if patch["effects"].is_object() {
        let mut fx = effects_json(&t.effects);
        merge(&mut fx, &patch["effects"]);
        if let Ok(effects) = serde_json::from_value::<Effects>(fx) {
            t.effects = effects;
        }
    }
    t
}

/// Finds the cautions for the shown level again when its draft or the document changed: over the objects OK sets, each
/// with the draft's edits. Object Style Options shows the same pages for a style, which has no object to look at.
pub(super) fn refresh(app: &DesignApp, d: &mut Dialog) {
    if !d.fields.contains_key(OPENED) {
        return;
    }
    let Some(st) = dialog_doc(app, d) else {
        // The document was closed.
        d.fields.remove(FOUND);
        d.fields.remove(FOUND_FOR);
        return;
    };
    let level = d.fields.get("level").and_then(Value::as_str).and_then(Level::parse).unwrap_or_default();
    let patch = params(d)["levels"][level.id()].clone();
    let found_for = json!([revision_key(st), level.id(), patch]);
    if d.fields.get(FOUND_FOR) == Some(&found_for) {
        return;
    }
    // The objects without the dialog's preview, which can be an edit behind the draft.
    let before = st.interaction.as_ref().map_or(&st.doc, |it| &it.doc);
    let edited = ids(d).into_iter().filter_map(|id| {
        let mut item = before.item(ItemId(id)).filter(|it| !it.locked).cloned()?;
        let was = item.transparency(level)?;
        item.set_transparency(level, drafted(was, &patch));
        Some(item)
    });
    let found: Vec<Value> = find(app, st, edited, level)
        .into_iter()
        .map(|(effect, mode, spots)| json!({"effect": effect, "mode": mode.label(), "spots": spots}))
        .collect();
    d.fields.insert(FOUND.into(), json!(found));
    d.fields.insert(FOUND_FOR.into(), found_for);
}

/// The notes under the blend mode control `label`, which has `mode` in the draft: a caution while it blends a spot
/// color, and the advice for the modes that depend on the blend space. The caution's text when it is shown.
pub(super) fn notes(cx: &PageCx, ui: &mut Ui, d: &Dialog, label: &str, effect: Option<&str>, mode: BlendMode) -> Option<String> {
    if !d.fields.contains_key(OPENED) {
        return None;
    }
    let found = d.fields.get(FOUND).and_then(Value::as_array);
    let caution = found.and_then(|all| all.iter().find(|c| c["effect"].as_str() == effect && c["mode"] == mode.label())).map(|c| {
        let spots: Vec<String> = c["spots"].as_array().into_iter().flatten().filter_map(|s| s.as_str().map(str::to_owned)).collect();
        text(cx.lang(), mode, &spots)
    });
    if let Some(caution) = &caution {
        note(ui, label, caution);
    }
    if designcraft_engine::cmd::depends_on_blend_space(mode) {
        Text::new(cx.tr(BLEND_SPACE_ADVICE)).id_salt(("fx_blend_space", label)).role(TypeRole::Caption).shade(Shade::Muted).show(ui);
    }
    caution
}

/// Says the `cautions` shown on `page` aloud when an edit brought them: the ones a level or a page has as it comes up
/// are read with it.
pub(super) fn announce(cx: &PageCx, ui: &Ui, d: &mut Dialog, page: &str, cautions: &[String]) {
    if !d.fields.contains_key(OPENED) || is_measured(ui) {
        return;
    }
    let text = cautions.join(" ");
    let level = d.fields.get("level").cloned().unwrap_or(Value::Null);
    let was = d.fields.insert(SHOWN.into(), json!([level, page, text]));
    let edited = was.is_some_and(|was| was[0] == level && was[1] == page && was[2] != text.as_str());
    if edited && !text.is_empty() {
        say(ui, cx.lang(), &text);
    }
}

/// What the Effects panel's blend mode acts on: the document (its `identity_epoch`), the objects and the level.
type PanelScope = (u64, Vec<ItemId>, Level);

/// The panel's cautions, kept until its scope or the document's state (the [`revision_key`]) changes.
#[derive(Clone)]
struct PanelFound {
    scope: PanelScope,
    revision: Value,
    cautions: Vec<Caution>,
}

/// The cautions the panel last showed, to tell the ones an edit brought.
#[derive(Clone)]
struct PanelShown {
    scope: PanelScope,
    /// Whether the Effects dialog was open: it has its own notes, which it says itself.
    dialog: bool,
    cautions: Vec<Caution>,
}

/// The notes under the Effects panel's Blending: a caution for each mode the selected objects have on `level` that blends
/// a spot color. One an edit brings is said aloud; one that stands as the objects or the level are chosen is read with
/// the panel.
pub(crate) fn under_blending(app: &DesignApp, ui: &mut Ui, level: Level) {
    let Some(st) = app.session.active() else { return };
    let scope: PanelScope = (st.identity_epoch, targets(app), level);
    let revision = revision_key(st);
    let (found_id, shown_id) = (ui.scope_id().with("fx-cautions-found"), ui.scope_id().with("fx-cautions-shown"));
    let kept = ui.data(|d| d.get_temp::<PanelFound>(found_id)).filter(|kept| kept.scope == scope && kept.revision == revision);
    let cautions = kept.map(|kept| kept.cautions).unwrap_or_else(|| {
        let mut cautions = find(app, st, scope.1.iter().filter_map(|id| st.doc.item(*id)), level);
        // An effect's own Mode is chosen in the dialog, which has its caution.
        cautions.retain(|(effect, ..)| effect.is_none());
        let found = PanelFound { scope: scope.clone(), revision, cautions: cautions.clone() };
        ui.data_mut(|d| d.insert_temp(found_id, found));
        cautions
    });
    let lang = &app.ui.language;
    let texts: Vec<String> = cautions.iter().map(|(_, mode, spots)| text(lang, *mode, spots)).collect();
    for ((_, mode, _), caution) in cautions.iter().zip(&texts) {
        note(ui, mode.label(), caution);
    }
    if is_measured(ui) {
        return;
    }
    let dialog = app.ui.dialog.as_ref().is_some_and(|d| d.id == ID);
    let was = ui.data(|d| d.get_temp::<PanelShown>(shown_id));
    let edited = !dialog && was.is_some_and(|was| !was.dialog && was.scope == scope && was.cautions != cautions);
    if edited && !texts.is_empty() {
        say(ui, lang, &texts.join(" "));
    }
    ui.data_mut(|d| d.insert_temp(shown_id, PanelShown { scope, dialog, cautions }));
}
