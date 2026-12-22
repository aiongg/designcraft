//! The layers of a placed file, and which of them a placement shows. The choice is kept by name
//! ([`designcraft_doc::Item::pdf_hidden_layers`]).

use std::collections::{BTreeMap, HashSet};

use serde_json::{Value, json};

use super::bad;
use crate::Result;

/// The refusal for a graphic, or a selection, without layers to choose from.
pub(crate) const NO_LAYERS: &str = "this graphic has no layers";

/// A layer of a file, in the file's order.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct FileLayer {
    pub name: String,
    /// How many groups it is in.
    pub depth: usize,
    /// Whether the file shows it.
    pub visible: bool,
}

/// The layers of the file `bytes`: a PDF's. Empty for a file without layers.
pub(crate) fn file_layers(bytes: &[u8]) -> Vec<FileLayer> {
    if !designcraft_render::is_pdf(bytes) {
        return Vec::new();
    }
    designcraft_render::pdf_layers(bytes).into_iter().map(|(name, visible)| FileLayer { name, depth: 0, visible }).collect()
}

/// `layers` as `import.inspect` lists them.
pub(crate) fn listed(layers: &[FileLayer]) -> Value {
    layers.iter().map(|l| json!({"name": l.name, "depth": l.depth, "visible": l.visible})).collect()
}

/// `[{name, visible}]`: what to show and hide, by name. Of two rows of one name, the one that hides counts: layers of
/// one name can't be told apart.
pub(crate) fn changes_param(v: &Value, command: &str) -> Result<BTreeMap<String, bool>> {
    let rows = v.as_array().ok_or_else(|| bad(command, "`layers` must be a list of {name, visible}"))?;
    let mut changes = BTreeMap::new();
    for row in rows {
        let row = row.as_object().ok_or_else(|| bad(command, "`layers` must be a list of {name, visible}"))?;
        if let Some(key) = row.keys().find(|key| !matches!(key.as_str(), "name" | "visible")) {
            return Err(bad(command, format!("a row of `layers` has no `{key}`; it takes name and visible")));
        }
        let name = row.get("name").and_then(Value::as_str);
        let visible = row.get("visible").and_then(Value::as_bool);
        let (Some(name), Some(visible)) = (name, visible) else {
            return Err(bad(command, "each row of `layers` needs a name, and visible as true or false"));
        };
        changes.entry(name.to_string()).and_modify(|shown| *shown &= visible).or_insert(visible);
    }
    Ok(changes)
}

/// The names hidden once `changes` are made to a placement of `layers` that hides `current` (`None`: it shows them as
/// the file does). `None` when that is how the file shows them, which takes no choice of its own.
pub(crate) fn hidden_after(layers: &[FileLayer], current: Option<&[String]>, changes: &BTreeMap<String, bool>) -> Option<Vec<String>> {
    let current: Option<HashSet<&str>> = current.map(|hidden| hidden.iter().map(String::as_str).collect());
    let (mut names, mut hidden, mut off) = (Vec::new(), HashSet::new(), HashSet::new());
    for layer in layers {
        let name = layer.name.as_str();
        let shown = match (changes.get(name), &current) {
            (Some(shown), _) => *shown,
            (None, Some(hidden)) => !hidden.contains(name),
            (None, None) => layer.visible,
        };
        if !shown && hidden.insert(name) {
            names.push(layer.name.clone());
        }
        if !layer.visible {
            off.insert(name);
        }
    }
    (hidden != off).then_some(names)
}

/// Refuses to hide the layers `hidden` of `bytes`, and show its others, when the file can't be drawn that way: its
/// layers can be listed and still not be changed.
pub(crate) fn check_choice(bytes: &[u8], hidden: &[String], command: &str) -> Result<()> {
    if designcraft_render::pdf_hide_layers(bytes, hidden).is_some() {
        return Ok(());
    }
    Err(bad(
        command,
        "the selected PDF layers could not be changed (no readable optional-content layers, or an unsupported file); use the file defaults or replace the PDF",
    ))
}

/// Whether the choice to hide `hidden`, made for another file, means something for `bytes`: it has one of these
/// layers (or layers at all, when the choice was to show every one) and can be drawn that way.
pub(crate) fn still_applies(bytes: &[u8], hidden: &[String]) -> bool {
    let layers = file_layers(bytes);
    let named = if hidden.is_empty() { !layers.is_empty() } else { layers.iter().any(|layer| hidden.contains(&layer.name)) };
    named && designcraft_render::pdf_hide_layers(bytes, hidden).is_some()
}
