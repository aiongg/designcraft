//! The layers chosen for the placements of a PSD, as the exports show them.
//!
//! [`with_picture_layers`] puts a picture of the chosen layers in for the file, for everything that
//! writes or renders pages. IDML keeps the file itself and names the layers beside it:
//! [`with_layer_options`].

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use designcraft_doc::{Asset, AssetData, AssetId, Content, Document, GraphicLayerOptions, Item, Storage, UpdateLayers};
use designcraft_images::{LayerProblem, LayeredPicture};
use designcraft_render::PictureLayers;

const PSD_MIME: &str = "image/vnd.adobe.photoshop";

/// A graphic, and the layers a placement of it hides.
type Choice = (AssetId, Vec<String>);

/// The layer choice `it` has of its own, the same for the same layers in any order.
fn choice_of(it: &Item) -> Option<Choice> {
    if !it.has_pdf_layer_override() {
        return None;
    }
    let asset = it.graphic()?.asset;
    let mut hidden = it.pdf_hidden_layers.clone();
    hidden.sort_unstable();
    hidden.dedup();
    Some((asset, hidden))
}

/// The PSD an export of `asset` reads, and the warning when it is no longer the file that was
/// placed. `None` for another kind of file, and for the preview that stands in for a missing one.
fn psd_output(asset: &Asset) -> Option<(Arc<Vec<u8>>, Option<String>)> {
    let out = asset.output_bytes().ok()?;
    (!out.proxied && designcraft_images::is_psd(&out.bytes)).then_some((out.bytes, out.warning))
}

/// What the pictures of one graphic lack, the most of any of its choices.
#[derive(Default)]
struct Lacks {
    approximated: usize,
    unreadable: usize,
    problem: Option<LayerProblem>,
}

impl Lacks {
    fn text(&self) -> Option<String> {
        let mut parts = Vec::new();
        if self.approximated > 0 {
            parts.push(format!("{} layer(s) are only approximated in the export", self.approximated));
        }
        if self.unreadable > 0 {
            parts.push(format!("{} layer(s) could not be read and are left out of the export", self.unreadable));
        }
        if let Some(problem) = self.problem {
            parts.push(problem.text().to_string());
        }
        (!parts.is_empty()).then(|| parts.join("; "))
    }
}

/// `d` for an export that draws or writes its graphics: each placement with its own choice of a
/// PSD's layers gets an embedded picture of them, drawn here, in place of the file. The
/// placements of one file with one choice share it. A choice that is what the file shows, or that
/// can't be drawn, leaves the picture saved in the file. No placement of a PSD keeps a choice, so
/// exporting the copy again draws nothing. The copy is for the export only: it is never saved.
///
/// Also → the warnings: the graphics whose layers are drawn only in part, or not as chosen, and
/// the linked files that changed since they were placed, which are drawn as they are on disk.
pub fn with_picture_layers(d: &Document) -> (Cow<'_, Document>, Vec<String>) {
    let choices: BTreeSet<Choice> = d.placed_items().into_iter().filter_map(choice_of).collect();
    let mut warnings = Vec::new();
    let mut lacks: BTreeMap<&str, Lacks> = BTreeMap::new();
    let mut pictures: BTreeMap<Choice, Option<AssetData>> = BTreeMap::new();
    for choice in choices {
        let Some(asset) = d.assets.get(&choice.0) else { continue };
        let Some((bytes, changed)) = psd_output(asset) else { continue };
        // Pictures are kept by the key of the file's bytes: those of a changed file take a key of
        // their own, or the picture of the older bytes would be found.
        let data = if changed.is_some() { AssetData::embedded(bytes) } else { asset.data.clone() };
        let lacking = lacks.entry(asset.name.as_str()).or_default();
        let picture = match designcraft_render::picture_layers(&data, &choice.1) {
            PictureLayers::AsSaved => None,
            PictureLayers::Drawn { data, approximated, unreadable } => {
                lacking.approximated = lacking.approximated.max(approximated);
                lacking.unreadable = lacking.unreadable.max(unreadable);
                // The writers say it for a file they read; this picture is no longer one.
                add_warnings(&mut warnings, changed);
                Some(data)
            }
            PictureLayers::Stored(problem) => {
                lacking.problem = Some(problem);
                None
            }
        };
        pictures.insert(choice, picture);
    }
    if pictures.is_empty() {
        return (Cow::Borrowed(d), warnings);
    }
    warnings.extend(lacks.iter().filter_map(|(name, lacks)| Some(format!("{name}: {}", lacks.text()?))));
    let mut out = d.clone();
    let mut shown: BTreeMap<Choice, AssetId> = BTreeMap::new();
    for (choice, picture) in pictures {
        let mut id = choice.0;
        if let (Some(data), Some(source)) = (picture, d.assets.get(&choice.0)) {
            id = AssetId(out.alloc());
            let mut asset = Asset {
                id,
                data,
                link_relative: None,
                link_hash: None,
                storage: Storage::Embedded,
                auto_embedded: false,
                proxy: None,
                ..Asset::clone(source)
            };
            asset.set_link(None, None);
            out.assets.insert(id, Arc::new(asset));
        }
        shown.insert(choice, id);
    }
    out.update_placed_items(
        |it| choice_of(it).is_some_and(|choice| shown.contains_key(&choice)),
        |it| {
            let Some(id) = choice_of(it).and_then(|choice| shown.get(&choice).copied()) else { return };
            it.pdf_hidden_layers.clear();
            it.pdf_layer_override = false;
            if let Content::Graphic(g) = &mut it.content {
                g.asset = id;
                g.layer_options = None;
            }
        },
    );
    (Cow::Owned(out), warnings)
}

/// Adds the `more` warnings that `warnings` doesn't have: a writer says some of them itself for
/// another placement of the same file.
pub(crate) fn add_warnings(warnings: &mut Vec<String>, more: impl IntoIterator<Item = String>) {
    for warning in more {
        if !warnings.contains(&warning) {
            warnings.push(warning);
        }
    }
}

/// A layer of a PSD as IDML names it.
struct NamedLayer {
    key: String,
    name: String,
    visible: bool,
    parent: Option<usize>,
}

/// The layers of the PSD `asset`, top first and a group before what it holds; none for another
/// kind of file or one without layers. `None` when it can't be read.
fn named_layers(asset: &Asset) -> Option<Vec<NamedLayer>> {
    let Some((bytes, _)) = psd_output(asset) else {
        let missing = asset.mime == PSD_MIME && !asset.output_bytes().is_ok_and(|out| !out.proxied);
        return (!missing).then(Vec::new);
    };
    let Some(picture) = LayeredPicture::read(&bytes).ok()? else { return Some(Vec::new()) };
    let mut layers = Vec::new();
    // The groups the next layer can be in, outermost first.
    let mut open: Vec<usize> = Vec::new();
    for (i, layer) in picture.layers().iter().enumerate() {
        open.truncate(layer.depth);
        layers.push(NamedLayer { key: layer.key.clone(), name: layer.name.clone(), visible: layer.visible, parent: open.last().copied() });
        open.push(i);
    }
    Some(layers)
}

/// The layer options that hide `hidden` of `layers`. What `kept` says about the same layers beside
/// their visibility stays.
fn layer_options(layers: &[NamedLayer], hidden: &[String], update: UpdateLayers, kept: Option<&GraphicLayerOptions>) -> GraphicLayerOptions {
    let same = |kept: &&GraphicLayerOptions| {
        kept.layers.len() == layers.len()
            && kept.layers.iter().zip(layers).enumerate().all(|(i, (row, layer))| {
                let name = row.get("Name").map(|name| name.strip_prefix("$ID/").unwrap_or(name));
                name == Some(layer.name.as_str()) && kept.parents.get(i).copied().flatten() == layer.parent
            })
    };
    let mut options = kept.filter(same).cloned().unwrap_or_else(|| GraphicLayerOptions {
        attributes: BTreeMap::new(),
        layers: layers.iter().map(|layer| BTreeMap::from([("Name".to_string(), layer.name.clone())])).collect(),
        parents: layers.iter().map(|layer| layer.parent).collect(),
    });
    for (row, layer) in options.layers.iter_mut().zip(layers) {
        row.insert("OriginalVisibility".into(), layer.visible.to_string());
        row.insert("CurrentVisibility".into(), (!hidden.contains(&layer.key)).to_string());
    }
    match update {
        UpdateLayers::Keep => {
            options.attributes.entry("UpdateLinkOption".into()).or_insert_with(|| "KeepOverrides".into());
        }
        UpdateLayers::File => {
            options.attributes.remove("UpdateLinkOption");
        }
    }
    options
}

/// `d` for an IDML package: each placement with its own choice of a PSD's layers says so in its
/// graphic's layer options, by the layers of the file as it is on disk. The file is written as it
/// is, embedded or linked. Also → a warning for each PSD whose layers can't be read, which is
/// written without the choice.
pub(crate) fn with_layer_options(d: &Document) -> (Cow<'_, Document>, Vec<String>) {
    let mut files: BTreeMap<AssetId, Vec<NamedLayer>> = BTreeMap::new();
    let mut warnings = Vec::new();
    let chosen: BTreeSet<AssetId> =
        d.placed_items().into_iter().filter(|it| it.has_pdf_layer_override()).filter_map(|it| Some(it.graphic()?.asset)).collect();
    for (id, asset) in chosen.into_iter().filter_map(|id| Some((id, d.assets.get(&id)?))) {
        match named_layers(asset) {
            Some(layers) if layers.is_empty() => {}
            Some(layers) => {
                files.insert(id, layers);
            }
            None => add_warnings(
                &mut warnings,
                [format!("{}: the layers chosen for it are not written to IDML, because the layers of the file can't be read", asset.name)],
            ),
        }
    }
    if files.is_empty() {
        return (Cow::Borrowed(d), warnings);
    }
    let mut out = d.clone();
    let layers_of = |it: &Item| files.get(&it.graphic()?.asset).filter(|_| it.has_pdf_layer_override());
    out.update_placed_items(
        |it| layers_of(it).is_some(),
        |it| {
            let Some(layers) = layers_of(it) else { return };
            if let Content::Graphic(g) = &mut it.content {
                let update = d.assets.get(&g.asset).map_or(UpdateLayers::Keep, |asset| asset.import_options().update_layers);
                g.layer_options = Some(Box::new(layer_options(layers, &it.pdf_hidden_layers, update, g.layer_options.as_deref())));
            }
        },
    );
    (Cow::Owned(out), warnings)
}
