//! How a graphic's file is read when another one, or a new version of it, takes its place, and what its placements keep
//! showing of the layers chosen for the old one. `links.relink` and `links.relinkFiles` take the same `import` options as
//! File › Place.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::Path;
use std::sync::Arc;

use designcraft_doc::assets::Placement;
use designcraft_doc::{Asset, AssetId, ClippingPath, Content, Document, Graphic, ImportOptions, Item, PdfCrop, UpdateLayers};

use super::too_deep;
use crate::cmd::file::{default_crop, missing_box};
use crate::cmd::file_kind::{FileKind, has_artboards};
use crate::cmd::graphic_layers::FileLayer;
use crate::cmd::import_param::ImportParam;
use crate::cmd::{bad, clip_source, graphic_layers};
use crate::{EngineError, Result};

/// Has `a`, a copy of a graphic that is relinked, read the file `bytes` called `name` as `import` asks. What it leaves
/// out stays as it was chosen for a file of the same type, and is as for a file just placed after another type: page 1,
/// the box its kind shows, and the file as it is stored.
pub(super) fn read_another(a: &mut Asset, bytes: &[u8], name: &str, import: Option<&ImportParam>) -> Result<()> {
    if let Some(import) = import {
        import.check_file(FileKind::of(name, bytes), bytes)?;
    }
    let pdf = designcraft_render::is_pdf(bytes);
    if a.mime != designcraft_render::image_mime(bytes) {
        a.page = 0;
        a.pdf_crop = if pdf { default_crop(has_artboards(name)) } else { PdfCrop::Crop };
        a.set_import(ImportOptions::STORED);
    }
    let Some(import) = import else { return Ok(()) };
    if pdf {
        let pages = designcraft_render::pdf_page_count(bytes)
            .ok_or_else(|| bad("links", format!("{name}: {}", designcraft_render::unreadable_reason(bytes))))?;
        a.page = import.one_page(pages, has_artboards(name))?.unwrap_or(a.page);
        a.pdf_crop = import.crop().unwrap_or(a.pdf_crop);
    }
    import.apply(a);
    Ok(())
}

/// What the `import` of a relink chose for the placements it touches, rather than for the file.
#[derive(Default)]
pub(super) struct Chosen {
    /// The file's layers, and which to show and hide. A placement keeps its own choice of the others.
    layers: Option<(Vec<FileLayer>, BTreeMap<String, bool>)>,
    clip: Option<Arc<ClippingPath>>,
    /// A clip was asked for and there is none: the one made for the old picture goes.
    unclipped: bool,
    /// What the file didn't have, for the result.
    warnings: Vec<String>,
}

impl Chosen {
    /// The choices of `import` for `fresh`, the graphic of natural size `size` just read with it. Refused when it names a
    /// layer the file lacks.
    pub(super) fn of(import: Option<&ImportParam>, fresh: &Asset, size: (f64, f64)) -> Result<Self> {
        let Some(import) = import else { return Ok(Self::default()) };
        let bytes = fresh.data.load().map_err(|e| EngineError::Other(format!("{}: {e}", fresh.name)))?;
        import.hidden_layers(&bytes)?;
        let layers = import.layer_changes().map(|changes| (graphic_layers::file_layers(&bytes), changes.clone()));
        let mut chosen = Self { layers, ..Self::default() };
        if let Some(clip) = import.clip() {
            match clip_source::build(&bytes, size, clip) {
                Ok(clip) => chosen.clip = clip.map(Arc::new),
                Err(reason) => chosen.warnings.push(reason),
            }
            chosen.unclipped = chosen.clip.is_none();
        }
        chosen.warnings.extend(missing_box(&bytes, &[fresh.page], fresh.pdf_crop).map(str::to_string));
        Ok(chosen)
    }

    /// Gives `it`, relinked already, these choices.
    pub(super) fn give(&self, it: &mut Item) {
        if let Some((layers, changes)) = &self.layers {
            let own = it.has_pdf_layer_override().then_some(it.pdf_hidden_layers.as_slice());
            let hidden = graphic_layers::hidden_after(layers, own, changes);
            it.pdf_layer_override = hidden.is_some();
            it.pdf_hidden_layers = hidden.unwrap_or_default();
        }
        if let Content::Graphic(g) = &mut it.content {
            self.settle(g);
        }
    }

    fn settle(&self, g: &mut Graphic) {
        if self.layers.is_some() {
            // The older choice of an imported document, which stands in while the item has none.
            g.layer_options = None;
        }
        if self.unclipped {
            g.clip = None;
        } else if let Some(clip) = &self.clip {
            g.clip = Some(Arc::clone(clip));
        }
    }

    /// [`Self::give`] for every placement of the graphic `id`. → the warnings of the relink. Fails, changing nothing, when
    /// a placement nests too deeply to be reached (`cmd` names the command).
    pub(super) fn give_all(&self, d: &mut Document, id: AssetId, cmd: &str) -> Result<Vec<String>> {
        let mut warnings = self.warnings.clone();
        if self.layers.is_none() && !self.unclipped && self.clip.is_none() {
            return Ok(warnings);
        }
        let mut in_a_cell = false;
        let reached = d.placements_of_mut(&BTreeSet::from([id]), &mut |placement| match placement {
            Placement::Item(it) => self.give(it),
            Placement::Cell(g, _) => {
                self.settle(g);
                in_a_cell = true;
            }
        });
        if !reached {
            return Err(too_deep(cmd));
        }
        if in_a_cell && self.layers.as_ref().is_some_and(|(layers, changes)| graphic_layers::hidden_after(layers, None, changes).is_some()) {
            warnings.push("A table cell doesn't keep which layers show: the picture shows them as its file does.".to_string());
        }
        Ok(warnings)
    }

    /// What to say when the choices go to one item ([`Self::give`]).
    pub(super) fn warnings(&self) -> &[String] {
        &self.warnings
    }
}

/// Whether a placement that hides the layers `hidden` of a file of type `old` goes on doing so when it is relinked to
/// `new`: another file of that type with these layers.
fn relinked_keeps(new: &Asset, old: &str, hidden: &[String]) -> bool {
    new.mime == old && new.data.load().is_ok_and(|bytes| graphic_layers::still_applies(&bytes, hidden))
}

/// Drops the choice of layers of `it`, relinked from a file of type `old` to `new`, when it means nothing there.
pub(super) fn keep_item_layers(it: &mut Item, new: &Asset, old: &str) {
    if it.has_pdf_layer_override() && !relinked_keeps(new, old, &it.pdf_hidden_layers) {
        it.forget_pdf_layers();
    }
}

/// [`keep_item_layers`] for every placement of the graphics of `old`, each relinked already, with the type of the file it
/// had. Fails, changing nothing, when a placement nests too deeply to be reached (`cmd` names the command).
pub(super) fn keep_layers(d: &mut Document, old: &BTreeMap<AssetId, String>, cmd: &str) -> Result<()> {
    settle_layers(d, old, cmd, relinked_keeps).map(|_| ())
}

/// What to say of `a`, a placed PDF that can't be read again from its file at `read`, when that is because the file no
/// longer has the page `a` shows.
pub(super) fn page_gone(a: &Asset, read: &Path) -> Option<String> {
    let (bytes, _) = super::reload(read).ok()?;
    let pages = designcraft_render::is_pdf(&bytes).then(|| designcraft_render::pdf_page_count(&bytes)).flatten()?;
    (a.page as usize >= pages).then(|| format!("{}: page {} no longer exists", a.name, u64::from(a.page) + 1))
}

/// The type of the file of each graphic of `ids`, for [`update_layers`] once they are read again.
pub(super) fn types_of(d: &Document, ids: impl Iterator<Item = AssetId>) -> BTreeMap<AssetId, String> {
    ids.filter_map(|id| Some((id, d.assets.get(&id)?.mime.clone()))).collect()
}

/// Updates the choices of layers of every placement of the graphics of `old`, each read again already, with the type of
/// the file it had: a graphic that shows its layers as an updated file saves them ([`UpdateLayers::File`]) loses them, one
/// imported with the document too. Else a choice stays, with the names the new version lacks, which hide nothing until a
/// version has them again. It goes only when the new version can't be drawn that way, as one without any layer can't: the
/// frame would be empty and the document couldn't be exported. → a warning for each graphic that lost a choice so. Fails,
/// changing nothing, when a placement nests too deeply to be reached (`cmd` names the command).
pub(super) fn update_layers(d: &mut Document, old: &BTreeMap<AssetId, String>, cmd: &str) -> Result<Vec<String>> {
    let name = |d: &Document, id: &AssetId| d.assets.get(id).map(|a| a.name.clone()).unwrap_or_default();
    let as_saved: BTreeSet<AssetId> =
        old.keys().copied().filter(|id| d.assets.get(id).is_some_and(|a| a.import_options().update_layers == UpdateLayers::File)).collect();
    let dropped = settle_layers(d, old, cmd, |new, was, hidden| {
        let keeps = new.import_options().update_layers == UpdateLayers::Keep;
        keeps && new.mime == was && new.data.load().is_ok_and(|bytes| graphic_layers::check_choice(&bytes, hidden, cmd).is_ok())
    })?;
    if !as_saved.is_empty() && d.has_graphic_layer_options() && !d.drop_layer_options(&as_saved) {
        return Err(too_deep(cmd));
    }
    let lost = dropped.difference(&as_saved).filter(|id| old.get(*id).is_some_and(|was| was == "application/pdf"));
    Ok(lost.map(|id| format!("{}: the layers of the new version can't be chosen, so it shows them as the file does", name(d, id))).collect())
}

/// Drops the choice of layers of every placement of the graphics of `old` that `keeps` refuses, asked with the graphic as
/// it is, the type of the file it had, and the layers hidden. → the graphics that lost a choice.
fn settle_layers(
    d: &mut Document,
    old: &BTreeMap<AssetId, String>,
    cmd: &str,
    keeps: impl Fn(&Asset, &str, &[String]) -> bool,
) -> Result<BTreeSet<AssetId>> {
    let mut dropped = BTreeSet::new();
    if !d.has_pdf_layer_overrides() {
        return Ok(dropped);
    }
    let new: BTreeMap<AssetId, Arc<Asset>> = old.keys().filter_map(|id| Some((*id, Arc::clone(d.assets.get(id)?)))).collect();
    // Copies of a graphic often make the same choice: each is checked against the file once.
    let mut known: HashMap<(AssetId, Vec<String>), bool> = HashMap::new();
    let reached = d.placements_of_mut(&old.keys().copied().collect(), &mut |placement| {
        // The graphic of a table cell has no choice of layers.
        let Placement::Item(it) = placement else { return };
        let Some(id) = it.graphic().map(|g| g.asset).filter(|_| it.has_pdf_layer_override()) else { return };
        let (Some(new), Some(old)) = (new.get(&id), old.get(&id)) else { return };
        let keep = *known.entry((id, it.pdf_hidden_layers.clone())).or_insert_with(|| keeps(new, old, &it.pdf_hidden_layers));
        if !keep {
            it.forget_pdf_layers();
            dropped.insert(id);
        }
    });
    if reached { Ok(dropped) } else { Err(too_deep(cmd)) }
}
