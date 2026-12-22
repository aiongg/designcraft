//! Placed PDF object commands: Object › Object Layer Options (show or hide the layers, optional
//! content) and Object › Placed PDF Page (show another page or artboard).

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;

use designcraft_doc::ItemId;
use serde_json::{Value, json};

use super::graphic_layers::{self, FileLayer, NO_LAYERS};
use super::{CommandSpec, bad, cmd, has_selection, targets};
use crate::{Result, Session};

/// The file of the placed PDF `id` shows.
fn placed_pdf(s: &Session, id: ItemId) -> Option<Arc<Vec<u8>>> {
    let d = &s.active()?.doc;
    let g = d.item(id)?.graphic()?;
    let a = d.assets.get(&g.asset)?;
    let bytes = a.data.load().ok()?;
    designcraft_render::is_pdf(&bytes).then_some(bytes)
}

/// Whether a selected graphic's file is of a kind that can have layers, for the menus: they ask on every frame, so the
/// file isn't read, and one that turns out to have none is refused when the command runs.
pub fn selection_can_have_layers(s: &Session) -> bool {
    s.active().is_some_and(|st| {
        let mime = |id: &ItemId| Some(st.doc.assets.get(&st.doc.item(*id)?.graphic()?.asset)?.mime.as_str());
        st.selection.items.iter().filter_map(mime).any(|mime| mime == "application/pdf")
    })
}

/// A layer as a placement shows it.
struct ShownLayer {
    layer: FileLayer,
    /// What the placement shows; [`FileLayer::visible`] is what the file does.
    visible: bool,
}

/// The layers `id`, a placement of the file `bytes`, shows and hides, and whether it has a choice of its own.
fn shown_layers(s: &Session, id: ItemId, bytes: &[u8]) -> Result<(Vec<ShownLayer>, bool)> {
    let hidden = s.doc()?.doc.item(id).filter(|it| it.has_pdf_layer_override()).map(|it| it.pdf_hidden_layers.clone());
    let shown = |layer: FileLayer| ShownLayer { visible: hidden.as_ref().map_or(layer.visible, |hidden| !hidden.contains(&layer.name)), layer };
    Ok((graphic_layers::file_layers(bytes).into_iter().map(shown).collect(), hidden.is_some()))
}

/// `object.pdfLayers`.
fn pdf_layers(s: &mut Session, p: &Value) -> Result<Value> {
    const ID: &str = "object.pdfLayers";
    let selected = || s.active().and_then(|d| d.selection.items.iter().copied().find(|id| placed_pdf(s, *id).is_some()));
    let id = super::id_param(p, "id").or_else(selected).ok_or_else(|| bad(ID, "no selection"))?;
    let bytes = placed_pdf(s, id).ok_or_else(|| bad(ID, "not a placed PDF"))?;
    let (layers, overridden) = shown_layers(s, id, &bytes)?;
    Ok(layers
        .into_iter()
        .map(|ShownLayer { layer, visible }| {
            json!({"visible": visible, "name": layer.name, "depth": layer.depth, "default": layer.visible, "overridden": overridden})
        })
        .collect())
}

/// `object.graphicLayers`: the layers of the first graphic that has any.
fn graphic_layer_list(s: &mut Session, p: &Value) -> Result<Value> {
    const ID: &str = "object.graphicLayers";
    for id in targets(s, p)? {
        let Some(bytes) = placed_pdf(s, id) else { continue };
        let (layers, _) = shown_layers(s, id, &bytes)?;
        if layers.is_empty() {
            continue;
        }
        let rows: Value = layers
            .iter()
            .map(|ShownLayer { layer, visible }| {
                json!({"name": layer.name, "depth": layer.depth, "visible": visible, "originalVisible": layer.visible})
            })
            .collect();
        return Ok(json!({"id": id.0, "layers": rows, "comps": [], "approximate": false}));
    }
    Err(bad(ID, NO_LAYERS))
}

/// `object.layerOptions`: the same `hidden` layers for every graphic, or `layers` shown and hidden by name in those
/// that have them.
fn layer_options(s: &mut Session, p: &Value) -> Result<Value> {
    const ID: &str = "object.layerOptions";
    let given = |key: &str| p.get(key).filter(|v| !v.is_null());
    if given("comp").is_some() {
        return Err(bad(ID, "this file has no layer comps"));
    }
    let targets = targets(s, p)?;
    let graphics: Vec<(ItemId, Arc<Vec<u8>>)> = targets.into_iter().filter_map(|id| Some((id, placed_pdf(s, id)?))).collect();
    if let Some(layers) = given("layers") {
        if given("hidden").is_some() || given("useDefaults").is_some() {
            return Err(bad(ID, "give either `layers`, or `hidden` and `useDefaults`"));
        }
        return change_layers(s, &graphics, &graphic_layers::changes_param(layers, ID)?);
    }
    let hidden: Vec<String> = p
        .get("hidden")
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(Value::as_str).map(str::to_string).collect())
        .unwrap_or_default();
    let use_defaults = match p.get("useDefaults") {
        None => hidden.is_empty(),
        Some(v) => v.as_bool().ok_or_else(|| bad(ID, "useDefaults must be a boolean"))?,
    };
    if use_defaults && !hidden.is_empty() {
        return Err(bad(ID, "useDefaults cannot be combined with hidden layers"));
    }
    // A choice kept from another file can be reset on a PDF without layers.
    let layered = || graphics.iter().any(|(_, bytes)| !graphic_layers::file_layers(bytes).is_empty());
    if graphics.is_empty() || !(use_defaults || layered()) {
        return Err(bad(ID, NO_LAYERS));
    }
    // Validate every selected PDF before editing any item or recording undo, so a
    // mixed request stays atomic. Any explicit choice, including all-on
    // (useDefaults:false with no hidden names), needs one actual rewrite per distinct
    // source: a PDF can list readable layers and still fail the rewrite, and a
    // layerless PDF cannot be rewritten at all. Resetting to the file defaults needs no
    // variant and is always allowed.
    if !use_defaults {
        let mut checked = HashSet::new();
        for (_, bytes) in &graphics {
            if checked.insert(Arc::as_ptr(bytes)) {
                graphic_layers::check_choice(bytes, &hidden, ID)?;
            }
        }
    }
    s.edit(|d, _| {
        for (id, _) in &graphics {
            if let Some(it) = d.item_mut(*id) {
                it.pdf_hidden_layers = hidden.clone();
                it.pdf_layer_override = !use_defaults;
            }
        }
        Ok(json!({"hidden": hidden, "useDefaults": use_defaults}))
    })
}

/// Makes `changes` to each of `graphics` that has a layer they name; the others stay as they are. A graphic that then
/// shows what its file does keeps no choice.
fn change_layers(s: &mut Session, graphics: &[(ItemId, Arc<Vec<u8>>)], changes: &BTreeMap<String, bool>) -> Result<Value> {
    const ID: &str = "object.layerOptions";
    // Copies of one graphic share their file: it is read once.
    let mut files: HashMap<*const Vec<u8>, Vec<FileLayer>> = HashMap::new();
    let mut checked = HashSet::new();
    let mut next = Vec::new();
    for (id, bytes) in graphics {
        let file = Arc::as_ptr(bytes);
        let layers = files.entry(file).or_insert_with(|| graphic_layers::file_layers(bytes));
        if !layers.iter().any(|layer| changes.contains_key(&layer.name)) {
            continue;
        }
        let current = s.doc()?.doc.item(*id).filter(|it| it.has_pdf_layer_override()).map(|it| it.pdf_hidden_layers.clone());
        let hidden = graphic_layers::hidden_after(layers, current.as_deref(), changes);
        if let Some(hidden) = &hidden
            && checked.insert((file, hidden.clone()))
        {
            graphic_layers::check_choice(bytes, hidden, ID)?;
        }
        next.push((*id, hidden));
    }
    let names: HashSet<&str> = files.values().flatten().map(|layer| layer.name.as_str()).collect();
    if names.is_empty() {
        return Err(bad(ID, NO_LAYERS));
    }
    if let Some(name) = changes.keys().find(|name| !names.contains(name.as_str())) {
        return Err(bad(ID, format!("no selected graphic has a layer named \"{name}\"")));
    }
    if next.is_empty() {
        return Ok(json!({"ids": []}));
    }
    s.edit(|d, _| {
        let ids: Vec<u64> = next.iter().map(|(id, _)| id.0).collect();
        for (id, hidden) in next {
            if let Some(it) = d.item_mut(id) {
                it.pdf_layer_override = hidden.is_some();
                it.pdf_hidden_layers = hidden.unwrap_or_default();
            }
        }
        Ok(json!({"ids": ids}))
    })
}

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            query "object.pdfLayers",
            "Object Layers",
            [],
            None,
            "{id?} → [{name, depth: 0, visible, default, overridden}] — the layers of the selected placed PDF",
            has_selection,
            pdf_layers
        ),
        cmd!(
            query "object.graphicLayers",
            "Object Layers",
            [],
            None,
            "{ids?} → {id, layers: [{name, depth: how many groups it is in, visible, originalVisible: what the file shows}], comps: [], approximate: false} — the layers of the first of these graphics that has any",
            has_selection,
            graphic_layer_list
        ),
        cmd!(query "object.pdfPageInfo", "Placed PDF Page", [], None, "{id?} → {id, page (1-based), pages, crop, artboards (the file is an .ai)} — the page shown by the placed PDF", has_selection, |s, p| super::file::pdf_page_info(s, p)),
        cmd!(
            "object.pdfPage",
            "Placed PDF Page…",
            ["Object"],
            None,
            "{ids?, page: n (1-based) or text naming one page, crop?: crop|art|trim|bleed|media|contentVisible|contentAll (default: keep the current one)} → {ids, page, crop, warnings?: a box the page lacks} — show another page (or artboard) of the selected placed PDFs, in place of the one shown",
            has_selection,
            |s, p| super::file::pdf_page(s, p)
        ),
        cmd!(
            "object.layerOptions",
            "Object Layer Options…",
            ["Object"],
            None,
            "{ids?, hidden: [layer name], useDefaults?: bool, layers?: [{name, visible}]} — hide layers; useDefaults:false makes [] explicitly all on; legacy [] restores file defaults. `layers`, in place of these two, shows and hides layers by name in every graphic that has one of them; the layers it doesn't name stay as they are",
            has_selection,
            layer_options
        ),
    ]
}

#[cfg(test)]
pub(crate) mod tests;
