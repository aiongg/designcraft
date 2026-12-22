//! Every page of the PDF in the place cursor placed at one point, one over the other.

use designcraft_doc::{Asset, AssetId, ItemId, LayerId, Selection, SpreadRef};
use designcraft_geom::{Affine, Point, Rect};
use serde_json::{Value, json};

use super::bad;
use super::place::{MAX_LOADED_IMAGES, crops_pdf, insert_graphic, new_graphic, validate_placement};
use super::place_captions::add_beside;
use super::place_incoming::page_of;
use crate::cmd::captions::Setup;
use crate::{LoadedGraphic, Result, Session};

const ID: &str = "place.drop";

/// `place.drop {allPages: true}`: a frame for each page of `loaded`, all with their top left at `at`, each as large as
/// its page (or the box of it the graphic was loaded with), the first page at the back, and with the graphic's choices.
/// One edit; they are selected.
/// The file gets one `caption`, beside its first page. That page's frame, and the result.
pub(super) fn drop_all(
    s: &mut Session,
    loaded: LoadedGraphic,
    spread: SpreadRef,
    layer: LayerId,
    at: Point,
    caption: Option<&Setup>,
) -> Result<(ItemId, Value)> {
    if loaded.pages < 2 {
        return Err(bad(ID, "this file has one page"));
    }
    if loaded.pages as usize > MAX_LOADED_IMAGES {
        return Err(bad(ID, format!("this file has {} pages; up to {MAX_LOADED_IMAGES} can be placed at once", loaded.pages)));
    }
    let d = &s.doc()?.doc;
    if d.spread(spread).is_none() {
        return Err(bad(ID, "no such spread"));
    }
    let unreadable = || bad(ID, "the PDF can't be read");
    let source = d.assets.get(&loaded.asset).ok_or_else(unreadable)?.clone();
    let bytes = source.data.load().map_err(|_| unreadable())?;
    // The file may have changed since it was loaded: the pages it has now are placed.
    let sizes = designcraft_render::pdf_page_sizes(&bytes).filter(|sizes| !sizes.is_empty()).ok_or_else(unreadable)?;
    let boxes = if crops_pdf(&source) { designcraft_render::PdfBoxes::open(&bytes) } else { None };
    let mut pages = Vec::with_capacity(sizes.len());
    for (page, whole) in (0u32..).zip(sizes.into_iter().take(MAX_LOADED_IMAGES)) {
        let (asset, size) = if page == source.page {
            (None, loaded.size)
        } else {
            let (asset, size) = page_of(&source, page, whole, boxes.as_ref());
            (Some(asset), size)
        };
        let frame = Rect::new(at.x, at.y, at.x + size.0, at.y + size.1);
        validate_placement(size, frame, Affine::translate(at.to_vec2()), ID)?;
        pages.push((asset, size, frame));
    }
    let (ids, captions) = s.edit(|d, sel| {
        let mut ids = Vec::with_capacity(pages.len());
        for (asset, size, frame) in pages {
            let asset = match asset {
                None => loaded.asset,
                Some(asset) => {
                    let fresh = AssetId(d.alloc());
                    d.add_asset(Asset { id: fresh, ..asset })
                }
            };
            let graphic = new_graphic(asset, size, Affine::translate(at.to_vec2()), None);
            ids.push(insert_graphic(d, spread, layer, frame, graphic, loaded.choices.as_deref())?);
        }
        let first = ids.get(..1).unwrap_or_default();
        let captions = caption.map(|setup| add_beside(d, first, setup, layer, ID)).transpose()?;
        *sel = Selection::items(ids.clone());
        Ok((ids, captions))
    })?;
    let mut r = json!({"ids": ids.iter().map(|id| id.0).collect::<Vec<_>>(), "pages": ids.len()});
    if let Some(captions) = captions {
        r["captionIds"] = json!(captions.iter().map(|id| id.0).collect::<Vec<_>>());
    }
    let first = *ids.first().ok_or_else(unreadable)?;
    Ok((first, r))
}
