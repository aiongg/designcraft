//! The layer comps of a placed picture: a drop-down over the list of its layers. Which comp shows is worked out from the
//! layers, so a layer shown or hidden by hand makes it "Custom".

use super::frame_forms::{field, unless};
use super::layer_list::Layer;
use crate::i18n::tr;
use craft_ui_widgets::contract::{Bind, Entry, Politeness, Props as _, Show as _, Sizing, announce};
use craft_ui_widgets::display::{Shade, Text};
use craft_ui_widgets::pickers::Select;
use egui::Ui;
use serde_json::Value;
use std::collections::HashSet;

/// The draft field with the entry chosen last, which decides between comps that show the same layers.
pub(super) const CHOSEN: &str = "layerComp";
/// The entry for the layers as the file shows them.
const FILE: &str = "file";
/// The entry for layers no other entry stands for.
const CUSTOM: &str = "custom";
const VISIBILITY_ONLY: &str = "Layer comps change layer visibility only.";

/// A comp: its name and the keys of the layers it hides.
struct Comp<'a> {
    name: &'a str,
    hidden: HashSet<&'a str>,
}

/// The comps of `listed`, `[{name, hidden}]`.
fn read(listed: &Value) -> Vec<Comp<'_>> {
    let listed = listed.as_array().into_iter().flatten();
    listed
        .map(|comp| Comp {
            name: comp["name"].as_str().unwrap_or_default(),
            hidden: comp["hidden"].as_array().into_iter().flatten().filter_map(Value::as_str).collect(),
        })
        .collect()
}

/// Whether `entry` shows `layer`; `None` when there is no such entry.
fn shows(entry: &str, comps: &[Comp<'_>], layer: &Layer) -> Option<bool> {
    if entry == FILE {
        return Some(layer.original);
    }
    let comp = comps.get(entry.parse::<usize>().ok()?)?;
    Some(!comp.hidden.contains(&layer.key.as_str()))
}

/// The entry that stands for `layers`: `chosen` when it does, else the first.
fn current(chosen: &str, comps: &[Comp<'_>], layers: &[Layer]) -> String {
    let stands = |entry: &str| layers.iter().all(|layer| shows(entry, comps, layer) == Some(layer.visible));
    if stands(chosen) {
        return chosen.to_owned();
    }
    let mut entries = std::iter::once(FILE.to_owned()).chain((0..comps.len()).map(|at| at.to_string()));
    entries.find(|entry| stands(entry)).unwrap_or_else(|| CUSTOM.to_owned())
}

/// The `warnings` of `import.inspect` and `object.graphicLayers`, which say that the comps can't be read.
pub(super) fn warnings(told: &Value, lang: &str) -> Vec<String> {
    told.as_array().into_iter().flatten().filter_map(Value::as_str).map(|warning| tr(lang, warning).to_string()).collect()
}

/// Shows the comps `listed`, when there are any, and sets `layers` to the entry that is chosen, which it gives back for
/// [`CHOSEN`]; `chosen` is the one before. With a `problem`, an i18n key, none can be chosen.
pub(super) fn show(ui: &mut Ui, lang: &str, chosen: &str, listed: &Value, layers: &mut [Layer], problem: Option<&str>) -> Option<String> {
    let comps = read(listed);
    if comps.is_empty() || layers.is_empty() {
        return None;
    }
    let before = current(chosen, &comps, layers);
    let mut entries = vec![Entry::new(FILE.to_owned(), tr(lang, "Last Document State").to_string())];
    entries.extend(comps.iter().enumerate().map(|(at, comp)| Entry::new(at.to_string(), comp.name.to_owned())));
    if before == CUSTOM {
        entries.push(Entry::new(CUSTOM.to_owned(), tr(lang, "Custom").to_string()));
    }
    let label = tr(lang, "Layer Comp");
    let mut next = None;
    field(ui, label, "layerComp", |ui| {
        let picker = Select::new(label.to_string(), Bind::given(before.clone()), &entries).keeps_name(true).id_salt("layer_comp");
        if let Some(entry) = unless(picker, problem, lang).show(ui).events.committed().filter(|entry| **entry != before) {
            next = Some(entry.clone());
        }
    });
    if before != FILE && before != CUSTOM {
        Text::new(tr(lang, VISIBILITY_ONLY).to_string()).shade(Shade::Muted).sizing(Sizing::FillWidth).show(ui);
    }
    let next = next.filter(|entry| entry != CUSTOM)?;
    for layer in layers.iter_mut() {
        layer.visible = shows(&next, &comps, layer).unwrap_or(layer.visible);
    }
    if next != FILE {
        announce(ui.ctx(), tr(lang, VISIBILITY_ONLY).to_string(), Politeness::Polite);
    }
    Some(next)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// The entry follows the layers. Of two comps that show the same, the one chosen last stays, and a layer of the same
    /// name in a group is one of its own.
    #[test]
    fn the_entry_follows_the_layers() {
        let layer = |key: &str, visible, original| Layer { key: key.into(), name: "Logo".into(), depth: 0, visible, original };
        let listed = json!([{"name": "Web", "hidden": ["Logo"]}, {"name": "Web", "hidden": ["Logo"]}, {"name": "Print", "hidden": ["Art/Logo"]}]);
        let comps = read(&listed);
        let mut layers = [layer("Logo", true, true), layer("Art/Logo", true, true)];
        assert_eq!(current("", &comps, &layers), FILE);
        assert_eq!(current("1", &comps, &layers), FILE, "a choice the layers left");
        layers[0].visible = false;
        assert_eq!(current("", &comps, &layers), "0");
        assert_eq!(current("1", &comps, &layers), "1");
        layers[1].visible = false;
        assert_eq!(current("1", &comps, &layers), CUSTOM);
        layers[0].visible = true;
        assert_eq!(current("1", &comps, &layers), "2");
    }
}
