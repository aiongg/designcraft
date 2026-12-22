//! Object › Object Layer Options (show or hide the layers of a placed PDF or PSD) and Object › Placed PDF Page (show
//! another page or artboard).

use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use designcraft_doc::{Content, ItemId, SourceKey};
use serde_json::{Value, json};
use web_time::Instant;

use super::graphic_layers::{FileLayers, LayerChanges, LayerChoice, LayerFiles, NO_COMPS_READ, NO_LAYERS, has_layers};
use super::{CommandSpec, bad, cmd, has_selection, targets};
use crate::{Result, Session};

/// How long a command goes on telling how exactly the layers chosen can be drawn.
const TELLING: Duration = Duration::from_secs(1);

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
        st.selection.items.iter().filter_map(mime).any(has_layers)
    })
}

/// A placed PDF or PSD, with the layers of its file.
struct Layered {
    id: ItemId,
    /// Placements with the same key show the same file.
    key: SourceKey,
    file: Rc<FileLayers>,
}

/// The graphic `id` shows, when its file is of a kind that can have layers.
fn layered(s: &Session, files: &mut LayerFiles, id: ItemId) -> Option<Layered> {
    let d = &s.active()?.doc;
    let a = d.assets.get(&d.item(id)?.graphic()?.asset)?;
    let file = files.read(&a.data).filter(|file| file.can_have_layers())?;
    Some(Layered { id, key: a.data.key(), file })
}

/// The layers the placement `id` hides, when it has a choice of its own.
fn own_choice(s: &Session, id: ItemId) -> Result<Option<Vec<String>>> {
    Ok(s.doc()?.doc.item(id).filter(|it| it.has_pdf_layer_override()).map(|it| it.pdf_hidden_layers.clone()))
}

/// `object.pdfLayers`.
fn pdf_layers(s: &mut Session, p: &Value) -> Result<Value> {
    const ID: &str = "object.pdfLayers";
    let selected = || s.active().and_then(|d| d.selection.items.iter().copied().find(|id| placed_pdf(s, *id).is_some()));
    let id = super::id_param(p, "id").or_else(selected).ok_or_else(|| bad(ID, "no selection"))?;
    let bytes = placed_pdf(s, id).ok_or_else(|| bad(ID, "not a placed PDF"))?;
    let file = FileLayers::read(&bytes);
    let own = own_choice(s, id)?;
    let shown = file.shown(own.as_deref());
    let rows = file.layers().iter().zip(shown).map(|(layer, visible)| {
        json!({"visible": visible, "name": layer.name, "depth": layer.depth, "default": layer.visible, "overridden": own.is_some()})
    });
    Ok(rows.collect())
}

/// How many visible layers the pictures of `choices` can't show exactly, each a file and the layers hidden of it;
/// `None` when that can't be told in the time there is.
fn approximated<'a>(choices: impl Iterator<Item = (&'a FileLayers, &'a [String])>) -> Option<usize> {
    let started = Instant::now();
    let mut counts = choices.map(|(file, hidden)| file.approximated(Some(hidden), &|| started.elapsed() >= TELLING));
    counts.try_fold(0usize, |sum, count| Some(sum.saturating_add(count?)))
}

/// `r` with what [`approximated`] found. A count that can't be told is `null`, and counts as approximate.
fn with_approximated(mut r: Value, approximated: Option<usize>) -> Value {
    r["approximate"] = json!(approximated != Some(0));
    r["approximated"] = json!(approximated);
    r
}

/// `object.graphicLayers`: the layers of the first graphic that has any. When none has, but the layers of one can't be
/// read, that one without layers, with the reason.
fn graphic_layer_list(s: &mut Session, p: &Value) -> Result<Value> {
    const ID: &str = "object.graphicLayers";
    let mut files = LayerFiles::default();
    let mut unread = None;
    for id in targets(s, p)? {
        let Some(Layered { file, .. }) = layered(s, &mut files, id) else { continue };
        if file.layers().is_empty() {
            unread = unread.or(file.problem().map(|problem| (id, problem)));
            continue;
        }
        let own = own_choice(s, id)?;
        let rows = file.layers().iter().zip(file.shown(own.as_deref())).map(|(layer, visible)| {
            let mut row = layer.row(visible);
            row["originalVisible"] = json!(layer.visible);
            row
        });
        let (comps, warning) = file.listed_comps();
        let mut r = json!({"id": id.0, "layers": rows.collect::<Value>(), "comps": comps});
        if let Some(problem) = file.problem() {
            r["problem"] = json!(problem.text());
        }
        if let Some(warning) = warning {
            r["warnings"] = json!([warning]);
        }
        return Ok(with_approximated(r, approximated(own.iter().map(|hidden| (&*file, hidden.as_slice())))));
    }
    let (id, problem) = unread.ok_or_else(|| bad(ID, NO_LAYERS))?;
    Ok(with_approximated(json!({"id": id.0, "layers": [], "comps": [], "problem": problem.text()}), Some(0)))
}

/// `object.layerOptions`: the same `hidden` layers for every graphic, or a layer comp and `layers` shown and hidden in
/// those that have them.
fn layer_options(s: &mut Session, p: &Value) -> Result<Value> {
    const ID: &str = "object.layerOptions";
    let given = |key: &str| p.get(key).filter(|v| !v.is_null());
    let mut files = LayerFiles::default();
    let graphics: Vec<Layered> = targets(s, p)?.into_iter().filter_map(|id| layered(s, &mut files, id)).collect();
    let choice = LayerChoice {
        comp: given("comp").map(|v| v.as_str().map(str::to_string).ok_or_else(|| bad(ID, "`comp` must be text"))).transpose()?,
        changes: given("layers").map(|v| LayerChanges::parse(v, ID)).transpose()?,
    };
    if choice.is_given() {
        if given("hidden").is_some() || given("useDefaults").is_some() {
            return Err(bad(ID, "give either `comp` and `layers`, or `hidden` and `useDefaults`"));
        }
        return change_layers(s, &graphics, &choice);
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
    // A choice kept from another file can be reset on a PDF or PSD without layers.
    if graphics.is_empty() || !(use_defaults || graphics.iter().any(|graphic| !graphic.file.layers().is_empty())) {
        return Err(no_layers(&graphics));
    }
    // Validate every selected graphic before editing any item or recording undo, so a mixed request stays atomic. Any
    // explicit choice of a PDF's layers, including all-on (useDefaults:false with no hidden names), needs one actual
    // rewrite per distinct source: a PDF can list readable layers and still fail the rewrite, and a layerless PDF cannot
    // be rewritten at all. Resetting to the file defaults needs no variant and is always allowed.
    let mut choices: HashMap<SourceKey, Option<Vec<String>>> = HashMap::new();
    let mut next = Vec::new();
    for graphic in graphics.iter().filter(|graphic| use_defaults || graphic.file.is_meant(&hidden)) {
        let kept = match choices.get(&graphic.key) {
            _ if use_defaults => None,
            Some(kept) => kept.clone(),
            None => {
                let kept = graphic.file.hiding_only(&hidden, ID)?;
                choices.insert(graphic.key, kept.clone());
                kept
            }
        };
        next.push((graphic, kept));
    }
    if let Some(layer) = hidden.first().filter(|_| next.is_empty()) {
        return Err(bad(ID, format!("no selected graphic has a layer named \"{layer}\"")));
    }
    let mut r = give_layers(s, next)?;
    r["hidden"] = json!(hidden);
    r["useDefaults"] = json!(use_defaults);
    Ok(r)
}

/// The refusal for a selection whose files have no layers to choose from.
fn no_layers(graphics: &[Layered]) -> crate::EngineError {
    let unread = graphics.iter().find(|graphic| graphic.file.problem().is_some());
    bad("object.layerOptions", unread.map_or(NO_LAYERS, |graphic| graphic.file.no_layers()))
}

/// Makes `choice` in each of `graphics` that has the comp or a layer it names; the others stay as they are. A graphic
/// that then shows what its file does keeps no choice.
fn change_layers(s: &mut Session, graphics: &[Layered], choice: &LayerChoice) -> Result<Value> {
    const ID: &str = "object.layerOptions";
    if graphics.iter().all(|graphic| graphic.file.layers().is_empty()) {
        return Err(no_layers(graphics));
    }
    let changes = choice.changes.clone().unwrap_or_default();
    if let Some(layer) = changes.missing(graphics.iter().map(|graphic| &*graphic.file)) {
        return Err(bad(ID, format!("no selected graphic has a layer {layer}")));
    }
    let (mut comp_found, mut comps_unread) = (false, false);
    let mut checked = HashSet::new();
    let mut next = Vec::new();
    for graphic in graphics {
        let file = &graphic.file;
        let comp = match choice.comp.as_deref().map(|name| file.comp(name)) {
            None => None,
            Some(Ok(comp)) => comp,
            Some(Err(_)) => {
                comps_unread = true;
                None
            }
        };
        comp_found |= comp.is_some();
        let hidden = match comp {
            Some(shows) => file.hidden_after(shows, &changes),
            None if changes.touch(file) => file.hidden_after(&file.shown(own_choice(s, graphic.id)?.as_deref()), &changes),
            None => continue,
        };
        if let Some(hidden) = &hidden
            && checked.insert((graphic.key, hidden.clone()))
        {
            file.check(hidden, ID)?;
        }
        next.push((graphic, hidden));
    }
    if let Some(name) = choice.comp.as_ref().filter(|_| !comp_found) {
        let none = || format!("no selected graphic has a layer comp named \"{name}\"");
        return Err(bad(ID, if comps_unread { NO_COMPS_READ.to_string() } else { none() }));
    }
    give_layers(s, next)
}

/// Has each graphic hide the layers beside it, in one undo step; `None`: it shows them as its file does. A PSD then has
/// no layer options kept from an import any more: they would be a second choice, reported by preflight and written to IDML.
/// → `{ids, approximate, approximated}`.
fn give_layers(s: &mut Session, next: Vec<(&Layered, Option<Vec<String>>)>) -> Result<Value> {
    let ids: Vec<u64> = next.iter().map(|(graphic, _)| graphic.id.0).collect();
    let left_out = {
        // Copies that hide the same layers show one picture.
        let mut told = HashSet::new();
        let pictures = next.iter().filter_map(|(graphic, hidden)| Some((*graphic, hidden.as_deref()?)));
        let pictures = pictures.filter(|(graphic, hidden)| told.insert((graphic.key, *hidden)));
        approximated(pictures.map(|(graphic, hidden)| (&*graphic.file, hidden)))
    };
    let r = with_approximated(json!({"ids": ids}), left_out);
    if next.is_empty() {
        return Ok(r);
    }
    s.edit(|d, _| {
        for (graphic, hidden) in next {
            if let Some(it) = d.item_mut(graphic.id) {
                it.pdf_layer_override = hidden.is_some();
                it.pdf_hidden_layers = hidden.unwrap_or_default();
                if !graphic.file.is_pdf()
                    && let Content::Graphic(g) = &mut it.content
                {
                    g.layer_options = None;
                }
            }
        }
        Ok(r)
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
            "{ids?} → {id, layers: [{name, key?, depth: how many groups it is in, visible, originalVisible: what the file shows}], comps: [{name, hidden: [key]}] (a PSD's layer comps, and the layers each hides), approximate: bool, approximated: how many visible effect, adjustment and other layers are not drawn exactly (null: can't be told, which counts as approximate), problem?: why the layers can't be changed, or can't be read (`layers` is then empty), warnings?: [text]} — the layers of the first of these placed PDFs and PSDs that has any, a PSD's top first. `key` names one layer exactly; it is left out when it is the name",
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
            "{ids?, hidden: [layer], useDefaults?: bool, comp?: name, layers?: [{name | key, visible}]} — hide layers of placed PDFs and PSDs; useDefaults:false makes [] explicitly all on; legacy [] restores file defaults. An entry of `hidden` is a PDF layer's name, or a PSD layer's key or name; a PSD that has none of the entries stays as it is, and is left out of `ids`. In place of these two, `comp` shows the layers that the PSD layer comp of that name shows, in every graphic that has one, and `layers` then shows and hides layers in every graphic that has one of them; the layers it doesn't name stay as they are. A name is for every layer called so, a `key` (object.graphicLayers) for one, and wins over a name → {ids: the graphics changed, approximate, approximated (as object.graphicLayers), hidden?, useDefaults? (as given)}",
            has_selection,
            layer_options
        ),
    ]
}

#[cfg(test)]
pub(crate) mod tests;
