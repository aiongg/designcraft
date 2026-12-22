//! How a graphic's file is read when another one, or a new version of it, takes its place, and what its placements keep
//! showing of the layers chosen for the old one.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

use designcraft_doc::assets::Placement;
use designcraft_doc::{Asset, AssetId, Document, Item};

use super::too_deep;
use crate::Result;
use crate::cmd::graphic_layers;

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
