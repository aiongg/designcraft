//! What of the document an export or a print draws: `layers`, `includeNonPrinting` and `guides`, which mean the same in
//! every command that takes them, and the names those options don't have.

use designcraft_pdf::{ExportScope, LayerSet, PrintedGuides};
use serde_json::Value;

use super::bad;
use super::print::bool_opt;
use crate::Result;

/// The values of `layers`.
pub(crate) const LAYERS: [(&str, LayerSet); 3] =
    [("visibleAndPrintable", LayerSet::VisibleAndPrintable), ("visible", LayerSet::Visible), ("all", LayerSet::All)];

/// Which guides and grids the layout shows. The window keeps these switches, not the document; the
/// default is what a new window shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ShownGuides {
    /// Margins, columns and ruler guides.
    pub rulers: bool,
    pub baseline_grid: bool,
    pub document_grid: bool,
}

impl Default for ShownGuides {
    fn default() -> Self {
        ShownGuides { rulers: true, baseline_grid: false, document_grid: false }
    }
}

/// The layers and objects `p` asks command `id` to draw.
pub(crate) fn scope(id: &str, p: &Value) -> Result<ExportScope> {
    let layers = match p.get("layers") {
        None | Some(Value::Null) => LayerSet::default(),
        Some(v) => LAYERS
            .iter()
            .find(|(name, _)| v.as_str() == Some(name))
            .map(|(_, layers)| *layers)
            .ok_or_else(|| bad(id, "`layers` must be visibleAndPrintable, visible or all"))?,
    };
    Ok(ExportScope { layers, non_printing: bool_opt(id, p, "includeNonPrinting", false)? })
}

/// The members of a `guides` object.
pub(crate) const GUIDE_MEMBERS: [&str; 3] = ["rulers", "baselineGrid", "documentGrid"];

/// The guides `p` asks command `id` to draw, `None` for none: `true` is the ruler guides, margins and columns, and an
/// object names the kinds one by one.
pub(crate) fn guides(id: &str, p: &Value) -> Result<Option<ShownGuides>> {
    let members = match p.get("guides") {
        None | Some(Value::Null | Value::Bool(false)) => return Ok(None),
        Some(Value::Bool(true)) => return Ok(Some(ShownGuides::default())),
        Some(Value::Object(members)) => members,
        Some(_) => return Err(bad(id, "`guides` must be true, false or {rulers, baselineGrid, documentGrid}")),
    };
    if members.contains_key("guides") {
        return Err(bad(id, "unknown `guides.guides`: use `guides.rulers`"));
    }
    if let Some(key) = members.keys().find(|key| !GUIDE_MEMBERS.contains(&key.as_str())) {
        return Err(bad(id, format!("unknown `guides.{key}` (one of {})", GUIDE_MEMBERS.join(", "))));
    }
    let on = |key: &str| match members.get(key) {
        None | Some(Value::Null) => Ok(false),
        Some(Value::Bool(on)) => Ok(*on),
        Some(_) => Err(bad(id, format!("`guides.{key}` must be a boolean"))),
    };
    Ok(Some(ShownGuides { rulers: on("rulers")?, baseline_grid: on("baselineGrid")?, document_grid: on("documentGrid")? }))
}

/// [`guides`] of a command that prints, which has no document grid to draw.
pub(crate) fn printed_guides(id: &str, p: &Value) -> Result<PrintedGuides> {
    let Some(shown) = guides(id, p)? else { return Ok(PrintedGuides::default()) };
    if shown.document_grid {
        return Err(bad(id, "`guides.documentGrid`: printing can't draw the document grid yet"));
    }
    Ok(PrintedGuides { rulers: shown.rulers, baseline_grid: shown.baseline_grid })
}

/// `layers` as the Print dialog names it.
pub(crate) fn layers_label(layers: LayerSet) -> &'static str {
    match layers {
        LayerSet::VisibleAndPrintable => "Visible & Printable Layers",
        LayerSet::Visible => "Visible Layers",
        LayerSet::All => "All Layers",
    }
}

/// Names that say the same as an option of another name, and that option. `fonts` is an option of its own where a print
/// takes it.
const MISNAMED: [(&str, &str); 3] = [("exportLayers", "layers"), ("nonPrinting", "includeNonPrinting"), ("fonts", "fontSubsetPercent")];

/// The option meant by `key`, which isn't one of those a command `takes`.
pub(crate) fn right_name(key: &str, takes: &[&str]) -> Option<&'static str> {
    MISNAMED.iter().find(|(wrong, right)| *wrong == key && takes.contains(right) && !takes.contains(wrong)).map(|(_, right)| *right)
}

/// Why `key` is refused by what `takes` the option it means.
pub(crate) fn misnamed(key: &str, takes: &[&str]) -> Option<String> {
    right_name(key, takes).map(|right| format!("unknown option `{key}`: use `{right}`"))
}

/// Refuses, as command `id`, a key of `p` that is the wrong name of an option it `takes`, null included.
pub(crate) fn refuse_misnamed(id: &str, p: &Value, takes: &[&str]) -> Result<()> {
    match p.as_object().into_iter().flat_map(|p| p.keys()).find_map(|key| misnamed(key, takes)) {
        Some(why) => Err(bad(id, why)),
        None => Ok(()),
    }
}
