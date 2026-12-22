//! What the Links panel says about how a placed EPS is drawn: from its artwork, from its preview or as a placeholder.

use std::collections::HashSet;

use craft_ui_widgets::contract::{Politeness, announce};
use craft_ui_widgets::runtime::focus;
use designcraft_doc::AssetId;
use egui::Id;
use serde_json::Value;

use super::pass::list_id;
use super::rows::text;
use crate::i18n::tr;
use crate::list_select::DocKey;

/// How a graphic is drawn, in words.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct Drawn {
    pub text: String,
    /// Not all of it is drawn as the file describes it.
    pub warning: bool,
}

/// How the graphic of a `links.list` value is drawn; `None` when it isn't an EPS or its file can't be read.
pub(super) fn drawn(value: &Value, lang: &str) -> Option<Drawn> {
    let mode = value["epsMode"].as_str()?;
    if value["epsPending"] == true {
        return Some(Drawn { text: tr(lang, "Drawn from its preview while its artwork is read").to_owned(), warning: false });
    }
    let because = |words: &str| tr(lang, words).replace("{reason}", tr(lang, value["epsReason"].as_str().unwrap_or_default()));
    let text = match mode {
        "vector" => tr(lang, "Drawn as vector artwork").to_owned(),
        "vectorWarnings" => match value["epsWarnings"].as_array().map_or(0, Vec::len) {
            1 => tr(lang, "Drawn as vector artwork; 1 warning").to_owned(),
            n => tr(lang, "Drawn as vector artwork; {n} warnings").replace("{n}", &n.to_string()),
        },
        "placeholder" => because("Drawn as a placeholder: no preview and the artwork could not be read: {reason}"),
        _ => because("Drawn from its preview: {reason}"),
    };
    Some(Drawn { text, warning: mode != "vector" })
}

/// Whether the graphic of a `links.list` value is an EPS drawn as vectors, which have no resolution.
pub(super) fn is_vector(value: &Value) -> bool {
    value["epsPending"] != true && matches!(value["epsMode"].as_str(), Some("vector" | "vectorWarnings"))
}

/// The fonts replaced in the artwork of a `links.list` value, a sentence for each.
pub(super) fn replaced_fonts(value: &Value, lang: &str) -> Vec<String> {
    let sentence = tr(lang, "Font {name} replaced by {default}").replace("{default}", designcraft_fonts::DEFAULT_FAMILY);
    fonts(value).iter().map(|font| sentence.replace("{name}", &text(font))).collect()
}

fn fonts(value: &Value) -> &[Value] {
    value["substitutedFonts"].as_array().map_or(&[], Vec::as_slice)
}

/// What else isn't drawn as the file describes it. `links.list` gives the warnings about fonts first.
pub(super) fn other_warnings(value: &Value) -> Vec<String> {
    value["epsWarnings"].as_array().into_iter().flatten().skip(fonts(value).len()).map(text).collect()
}

/// The graphics whose artwork was still being read when the panel last showed document `doc`, and that document.
type Waiting = (DocKey, HashSet<AssetId>);

/// While the list has the keyboard focus, says which of the `links.list` values `values` are drawn as vector artwork that
/// were drawn from their preview when the panel last showed.
pub(super) fn say_converted(ctx: &egui::Context, doc: DocKey, values: &[Value], lang: &str) {
    let memory = Id::unique("links_eps_waiting");
    let asset = |value: &Value| value["asset"].as_u64().map(AssetId);
    let waiting: HashSet<AssetId> = values.iter().filter(|value| value["epsPending"] == true).filter_map(asset).collect();
    let before = ctx.data(|d| d.get_temp::<Waiting>(memory)).filter(|(of, _)| *of == doc).map(|(_, assets)| assets).unwrap_or_default();
    if before == waiting {
        return;
    }
    let done = |value: &&Value| is_vector(value) && asset(value).is_some_and(|id| before.contains(&id));
    let said: Vec<String> =
        values.iter().filter(done).map(|value| tr(lang, "{name}: drawn as vector artwork").replace("{name}", &text(&value["name"]))).collect();
    if !said.is_empty() && focus::has(ctx, list_id(doc)) {
        announce(ctx, said.join(". "), Politeness::Polite);
    }
    ctx.data_mut(|d| d.insert_temp::<Waiting>(memory, (doc, waiting)));
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::super::LinkKey;
    use super::super::info::groups;
    use super::super::rows::Model;
    use super::*;

    /// The row and Link Info of an EPS tell how it is drawn, and only an artwork has no resolution.
    #[test]
    fn a_row_and_link_info_say_how_an_eps_is_drawn() {
        let row = |fields: Value| {
            let mut value = json!({"asset": 1, "name": "a.eps", "path": "/job/a.eps", "status": "ok", "type": "EPS", "pixels": [20, 10],
                "epsWarnings": [], "substitutedFonts": [], "uses": [{"id": 11, "name": "", "page": "1", "pageIndex": 0}]});
            for (key, field) in fields.as_object().unwrap() {
                value[key] = field.clone();
            }
            value
        };
        let fonts = json!(["Font Foo is not in the file; Bar is used.", "Drawing stopped."]);
        for (value, says, warning, vector) in [
            (row(json!({"epsMode": "vector"})), "vector artwork", false, true),
            (row(json!({"epsMode": "vectorWarnings", "epsWarnings": fonts, "substitutedFonts": ["Foo"]})), "2 warnings", true, true),
            (row(json!({"epsMode": "preview", "epsReason": "No artwork."})), "preview: No artwork.", true, false),
            (row(json!({"epsMode": "placeholder", "epsReason": "No artwork."})), "placeholder", true, false),
            (row(json!({"epsMode": "preview", "epsPending": true})), "preview while", false, false),
        ] {
            let model = Model::new(&std::sync::Arc::new(vec![value.clone()]), None, "");
            let shown = &model.rows[0];
            assert!(shown.caption("").contains(says) && shown.tip().contains(says) && shown.accessible.contains(says), "{shown:?}");
            assert_eq!(shown.drawn.as_ref().unwrap().warning, warning, "{shown:?}");
            let info: Vec<_> = groups(&value, LinkKey::Asset(AssetId(1)), "").into_iter().flat_map(|group| group.rows).collect();
            let field = |name: &str| info.iter().find(|row| row.name == name).map(|row| row.value.as_str());
            assert!(field("Artwork").is_some_and(|text| text.contains(says)), "{says}");
            assert_eq!(field("Pixel Size").is_none(), vector, "{says}");
            if says == "2 warnings" {
                assert!(field("Fonts").is_some_and(|text| text.starts_with("Font Foo replaced by")));
                assert_eq!(field("Warnings"), Some("Drawing stopped."));
            }
        }
    }
}
