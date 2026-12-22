//! The notes under a blend mode of the Effects dialog: the caution for a mode that can add unwanted colors to the spot
//! colors it blends, and the advice about the transparency blend space. They read the draft and never refuse a mode.

use craft_theme::variant::Tone;
use craft_ui_widgets::contract::{Politeness, Props as _, Show as _};
use craft_ui_widgets::display::{Shade, Text};
use craft_ui_widgets::notices::Notice;
use craft_ui_widgets::style::TypeRole;
use designcraft_color::BlendMode;
use designcraft_doc::{Effects, ItemId, Level, Transparency};
use egui::Ui;
use serde_json::{Value, json};

use super::form::{PageCx, dialog_doc};
use super::{OPENED, effects_json, ids, params, revision_key};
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
    let mut found: Vec<(Option<&'static str>, BlendMode, Vec<String>)> = Vec::new();
    for id in ids(d) {
        let Some(mut item) = before.item(ItemId(id)).filter(|it| !it.locked).cloned() else { continue };
        let Some(was) = item.transparency(level) else { continue };
        item.set_transparency(level, drafted(was, &patch));
        for caution in designcraft_engine::cmd::blend_cautions(&st.doc, &app.session.cache, &item, level) {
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
    let found: Vec<Value> = found.into_iter().map(|(effect, mode, spots)| json!({"effect": effect, "mode": mode.label(), "spots": spots})).collect();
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
        Notice::new(Tone::Warn, caution.clone()).id_salt(("fx_caution", label)).show(ui);
    }
    if designcraft_engine::cmd::depends_on_blend_space(mode) {
        Text::new(cx.tr(BLEND_SPACE_ADVICE)).id_salt(("fx_blend_space", label)).role(TypeRole::Caption).shade(Shade::Muted).show(ui);
    }
    caution
}

/// Says the `cautions` shown on `page` aloud when an edit brought them: the ones a level or a page has as it comes up
/// are read with it.
pub(super) fn announce(cx: &PageCx, ui: &Ui, d: &mut Dialog, page: &str, cautions: &[String]) {
    if !d.fields.contains_key(OPENED) || ui.is_sizing_pass() || craft_ui_widgets::runtime::measure::active(ui.ctx()) {
        return;
    }
    let text = cautions.join(" ");
    let level = d.fields.get("level").cloned().unwrap_or(Value::Null);
    let was = d.fields.insert(SHOWN.into(), json!([level, page, text]));
    let edited = was.is_some_and(|was| was[0] == level && was[1] == page && was[2] != text.as_str());
    if edited && !text.is_empty() {
        let said = cx.tr("Caution: {message}").replace("{message}", &text);
        craft_ui_widgets::contract::announce(ui.ctx(), said, Politeness::Polite);
    }
}
