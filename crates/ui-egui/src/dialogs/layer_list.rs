//! The list of a placed file's layers: a check box for each, set in by the groups it is in. Import Options and Object
//! Layer Options show it.

use super::frame_forms::unless;
use crate::i18n::tr;
use craft_keymap::{Chord, Key, Mods};
use craft_ui_widgets::choice::Checkbox;
use craft_ui_widgets::contract::{Bind, FieldLayout, LabelKind, Politeness, Props as _, Show as _, ShowContainer as _, SideLabel, Sizing, announce};
use craft_ui_widgets::display::{Shade, Text};
use craft_ui_widgets::layout_components::{Row, Stack};
use craft_ui_widgets::runtime::keys;
use craft_ui_widgets::style::Span;
use egui::Ui;
use serde_json::{Value, json};
use std::collections::HashSet;

/// Hides the other layers from the keyboard, as Alt does with a click.
const ALONE: Chord = Chord::new(Mods::SHIFT, Key::Space);
/// The deepest a layer is set in.
const MOST_INDENT: usize = 12;
/// The most characters of a layer's name in the list; its tooltip and accessible name hold all of it.
const MOST_SHOWN: usize = 60;

/// A layer of the list.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Layer {
    /// What a choice names it by: layers with one key are one choice. The layers of a PDF have their names as keys.
    pub(super) key: String,
    pub(super) name: String,
    /// How many groups it is in. A group comes before what it holds.
    pub(super) depth: usize,
    /// Its own state: a layer in a hidden group keeps it.
    pub(super) visible: bool,
    /// Whether the file shows it.
    pub(super) original: bool,
}

impl Layer {
    /// A layer of a draft, `{name, key?, depth?, visible?, original?}`: without a key it is known by its name. `default` is
    /// the older name of `original`.
    pub(super) fn read(row: &Value) -> Self {
        let visible = row["visible"].as_bool().unwrap_or(true);
        let name = row["name"].as_str().unwrap_or_default();
        Self {
            key: row["key"].as_str().unwrap_or(name).to_owned(),
            name: name.to_owned(),
            depth: row["depth"].as_u64().and_then(|depth| usize::try_from(depth).ok()).unwrap_or(0),
            visible,
            original: row["original"].as_bool().or_else(|| row["default"].as_bool()).unwrap_or(visible),
        }
    }

    pub(super) fn draft(&self) -> Value {
        json!({"name": self.name, "key": self.key, "depth": self.depth, "visible": self.visible, "original": self.original})
    }

    /// What `layers` parameters say of it. A name would go to every layer called so.
    pub(super) fn change(&self) -> Value {
        json!({"key": self.key, "visible": self.visible})
    }
}

/// What says that `count` layers are drawn without what they do; `None` for none. A `count` of `None` is one that can't be
/// told.
pub(super) fn approximation(lang: &str, count: Option<u64>) -> Option<String> {
    Some(match count {
        Some(0) => return None,
        Some(1) => tr(lang, "Preview approximates this file: 1 effect or adjustment layer is not applied.").to_string(),
        Some(n) => tr(lang, "Preview approximates this file: {n} effect or adjustment layers are not applied.").replace("{n}", &n.to_string()),
        None => tr(lang, "Preview approximates this file: effect or adjustment layers may not be applied.").to_string(),
    })
}

/// Shows or hides the layer at `at` and every other with its key: a placement keeps its choice by key.
fn set(layers: &mut [Layer], at: usize, visible: bool) {
    let Some(key) = layers.get(at).map(|layer| layer.key.clone()) else { return };
    for layer in layers.iter_mut().filter(|layer| layer.key == key) {
        layer.visible = visible;
    }
}

/// Shows the layer at `at`, with the groups it is in, and hides the others; the layers inside it stay as they are. When
/// the list is like that already, every layer goes back to what the file shows. Whether it hid the others.
fn show_alone(layers: &mut [Layer], at: usize) -> bool {
    let Some(own) = layers.get(at).cloned() else { return false };
    let (mut shown, mut depth) = (HashSet::from([own.key.clone()]), own.depth);
    for layer in layers.iter().take(at).rev() {
        if layer.depth < depth {
            depth = layer.depth;
            shown.insert(layer.key.clone());
        }
    }
    let inside: HashSet<String> =
        layers.iter().skip(at.saturating_add(1)).take_while(|layer| layer.depth > own.depth).map(|layer| layer.key.clone()).collect();
    let alone: Vec<bool> = layers.iter().map(|layer| shown.contains(&layer.key) || (layer.visible && inside.contains(&layer.key))).collect();
    let already = layers.iter().zip(&alone).all(|(layer, alone)| layer.visible == *alone);
    for (layer, alone) in layers.iter_mut().zip(alone) {
        layer.visible = if already { layer.original } else { alone };
    }
    !already
}

/// For each layer, whether a group it is in is hidden.
fn in_hidden_group(layers: &[Layer]) -> Vec<bool> {
    let mut hidden: Option<usize> = None;
    layers
        .iter()
        .map(|layer| {
            hidden = hidden.filter(|depth| layer.depth > *depth);
            let inside = hidden.is_some();
            if !inside && !layer.visible {
                hidden = Some(layer.depth);
            }
            inside
        })
        .collect()
}

/// What was done to a layer's check box.
enum Press {
    Set(bool),
    Alone,
}

/// Shows `layers` and makes what is done to them. Whether it changed any. With a `problem`, an i18n key, they can't be
/// changed, and the list starts with that reason.
pub(super) fn show(ui: &mut Ui, lang: &str, layers: &mut [Layer], problem: Option<&str>) -> bool {
    let grouped = in_hidden_group(layers);
    let mut presses = Vec::new();
    Stack::new().id_salt("layer_list").show(ui, |ui, _| {
        if let Some(problem) = problem {
            Text::new(tr(lang, problem).to_string()).sizing(Sizing::FillWidth).show(ui);
        }
        for (at, (layer, grouped)) in layers.iter().zip(&grouped).enumerate() {
            if let Some(press) = eye(ui, lang, at, layer, *grouped, problem) {
                presses.push((at, press));
            }
        }
    });
    let before = layers.to_vec();
    for (at, press) in presses {
        match press {
            Press::Set(visible) => set(layers, at, visible),
            Press::Alone => {
                let name = layers.get(at).map(|layer| layer.name.clone()).unwrap_or_default();
                let said = if show_alone(layers, at) {
                    tr(lang, "Only layer {name} shows").replace("{name}", &name)
                } else {
                    tr(lang, "The layers show as in the file").to_string()
                };
                announce(ui.ctx(), said, Politeness::Polite);
            }
        }
    }
    *layers != *before
}

/// The check box of `layer`, the one at `at`; `grouped`: a group it is in is hidden; `problem`: why it is off.
fn eye(ui: &mut Ui, lang: &str, at: usize, layer: &Layer, grouped: bool, problem: Option<&str>) -> Option<Press> {
    let name = tr(lang, "Show layer {name}").replace("{name}", &layer.name);
    let mut shown: String = layer.name.chars().take(MOST_SHOWN).collect();
    if shown.len() < layer.name.len() {
        shown.push('\u{2026}');
    }
    let indent = u8::try_from(layer.depth.min(MOST_INDENT)).unwrap_or_default();
    Row::new()
        .id_salt(("layer_list_row", at))
        .indent(indent)
        .show(ui, |ui, cx| {
            let eye = Checkbox::new(Bind::given(layer.visible));
            let eye = if grouped { eye.description(tr(lang, "In a hidden group")) } else { eye };
            let eye = unless(eye, problem, lang);
            let text = Span::new(shown.clone());
            let text = Text::styled(vec![if layer.visible { text } else { text.strikethrough() }]).shade(if layer.visible && !grouped {
                Shade::Normal
            } else {
                Shade::Muted
            });
            let side = SideLabel::new().kind(LabelKind::Hidden).layout(FieldLayout::After);
            let out = cx.labelled_with(ui, "eye", name.clone().into(), side, eye, text);
            if problem.is_some() || ui.is_sizing_pass() || craft_ui_widgets::runtime::measure::active(ui.ctx()) {
                return None;
            }
            // Space with Shift does not activate a check box: it reaches the focused one as a chord it claims.
            keys::claim(ui.ctx(), out.response.id, ALONE);
            if keys::take_claimed(ui.ctx(), out.response.id, ALONE) {
                return Some(Press::Alone);
            }
            let visible = out.events.committed().copied()?;
            Some(if out.activation_mods.alt { Press::Alone } else { Press::Set(visible) })
        })
        .inner
        .flatten()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Groups: showing one layer alone shows the groups it is in and leaves what is inside it; a hidden group dims what
    /// it holds, however deep, and changes none of it.
    #[test]
    fn a_layer_alone_keeps_its_groups_and_what_it_holds() {
        let layer = |name: &str, depth, visible| Layer { key: name.into(), name: name.into(), depth, visible, original: visible };
        let mut layers = vec![
            layer("Page", 0, false),
            layer("Notes", 1, true),
            layer("Art", 1, true),
            layer("Ink", 2, true),
            layer("Wash", 2, false),
            layer("Paper", 0, true),
        ];
        let visible = |layers: &[Layer]| layers.iter().filter(|layer| layer.visible).map(|layer| layer.name.clone()).collect::<Vec<_>>();
        assert_eq!(in_hidden_group(&layers), [false, true, true, true, true, false]);
        let file = visible(&layers);
        assert!(show_alone(&mut layers, 2));
        assert_eq!(visible(&layers), ["Page", "Art", "Ink"]);
        assert!(show_alone(&mut layers, 1), "another layer alone");
        assert_eq!(visible(&layers), ["Page", "Notes"]);
        assert!(!show_alone(&mut layers, 1), "a second time restores the file");
        assert_eq!(visible(&layers), file);
    }
}
