//! The spot inks of placed PDFs: the document has no swatch or setting for them, but each prints a plate.

use std::sync::{Arc, Mutex, PoisonError, Weak};

use designcraft_doc::{Asset, Document};

/// The resolution, in dpi, a page is separated at to name its inks: craft-prepress finds inks at no more.
const DPI: f32 = 7.2;

/// The inks of each asset seen while it is in use. A linked file that changes on disk is read again once
/// its link is updated.
static SEEN: Mutex<Vec<(Weak<Asset>, Vec<String>)>> = Mutex::new(Vec::new());

/// The spot inks the placed PDFs of `doc` paint, each once, in the order the graphics were placed.
pub(super) fn spots(doc: &Document) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for asset in doc.used_assets().iter().filter_map(|id| doc.assets.get(id)).filter(|asset| asset.mime == "application/pdf") {
        for name in of(asset) {
            if !out.contains(&name) {
                out.push(name);
            }
        }
    }
    out
}

fn of(asset: &Arc<Asset>) -> Vec<String> {
    {
        let mut seen = SEEN.lock().unwrap_or_else(PoisonError::into_inner);
        seen.retain(|(asset, _)| asset.strong_count() > 0);
        if let Some((_, names)) = seen.iter().find(|(known, _)| std::ptr::eq(known.as_ptr(), Arc::as_ptr(asset))) {
            return names.clone();
        }
    }
    let names = read(asset);
    SEEN.lock().unwrap_or_else(PoisonError::into_inner).push((Arc::downgrade(asset), names.clone()));
    names
}

/// None for a file that can't be read, and for its preview, which is a picture.
fn read(asset: &Asset) -> Vec<String> {
    let Some(bytes) = asset.output_bytes().ok().filter(|out| !out.proxied).map(|out| out.bytes) else { return Vec::new() };
    let Ok(plates) = craft_prepress::plates(&bytes, asset.page as usize, DPI, &craft_prepress::Options::default()) else { return Vec::new() };
    let spots = plates.inks.spots().map(|(_, spot)| spot.name.clone());
    spots.chain(plates.unseparated.iter().cloned()).collect()
}
