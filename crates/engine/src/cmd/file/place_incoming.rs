//! A graphic file on its way into the document: which of its pages come, how they are read and what every placement of
//! them gets.

use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

use designcraft_doc::{Asset, PdfCrop};
use designcraft_render::PdfBoxes;
use serde_json::Value;

use super::place::{Source, crop_pdf_in, crops_pdf, eps_size, natural_size};
use super::{bad, str_param};
use crate::cmd::clip_source::{self, ClipChoice};
use crate::cmd::file_kind::{FileKind, has_artboards};
use crate::cmd::import_param::ImportParam;
use crate::cmd::native_links::Pending;
use crate::place_cursor::PlacementChoices;
use crate::Result;

/// A file read and checked, with nothing in the document yet.
pub(super) struct Incoming {
    /// An asset for each page to place, in order, each with its natural size: the box of the page it shows.
    pub pages: Vec<(Asset, (f64, f64))>,
    /// The natural size of the first page before its crop.
    pub whole: (f64, f64),
    /// How many pages Alt-click places: the file's, or 1 when the pages were chosen.
    pub on_offer: u32,
    pub choices: Option<Arc<PlacementChoices>>,
    /// What the file didn't have, for the result.
    pub warnings: Vec<String>,
    /// The hashes and proxies left to make ([`super::prepare_placed`]).
    pub pending: Vec<Pending>,
}

/// The pages, crop and other import options `import` and the older `pdfPage` and `pdfCrop` of `p` ask for of the
/// graphic file `source`, which links to its file relative to `document`. `clip` is the command's own, which wins over
/// the one of `import`; without either the path the file marks clips the picture. The file is parsed once for the sizes
/// of all its pages, and its bytes are kept once for all their assets.
pub(super) fn read_pages(
    source: Source,
    p: &Value,
    (import, clip): (Option<&ImportParam>, Option<ClipChoice>),
    document: Option<&Path>,
    command: &str,
) -> Result<Incoming> {
    let bytes = Arc::clone(&source.bytes);
    let name = source.name.clone();
    if let Some(import) = import {
        import.check_file(FileKind::of(&name, &bytes), &bytes)?;
    }
    let eps = eps_size(&bytes, command)?;
    let artboards = has_artboards(&name);
    let mut on_offer = 1;
    let (first, whole, pixels, pages) = if designcraft_render::is_pdf(&bytes) {
        designcraft_render::check_pdf_input_size(bytes.len()).map_err(|e| bad(command, e.to_string()))?;
        let sizes = designcraft_render::pdf_page_sizes(&bytes)
            .filter(|sizes| !sizes.is_empty())
            .ok_or_else(|| bad(command, format!("{name}: {}", designcraft_render::unreadable_reason(&bytes))))?;
        let listed = import.map(|import| import.page_list(sizes.len(), artboards)).transpose()?.flatten();
        let named = p.get("pdfPage").filter(|v| !v.is_null());
        if listed.is_none() && named.is_none() {
            on_offer = u32::try_from(sizes.len()).unwrap_or(u32::MAX);
        }
        let chosen = match listed {
            Some(pages) => pages,
            None => vec![named.and_then(Value::as_u64).map_or(Ok(0), |n| pdf_page(n, sizes.len(), command))?],
        };
        let sized = chosen.into_iter().map(|page| sizes.get(page as usize).map(|size| (page, *size)));
        let pages: Vec<(u32, (f64, f64))> = sized.collect::<Option<_>>().ok_or_else(|| bad(command, "can't read that PDF page"))?;
        let (first, size) = *pages.first().ok_or_else(|| bad(command, "no page to place"))?;
        (first, whole_page(size), page_pixels(size), Some(pages))
    } else {
        let pixels = designcraft_render::placeable_size(&name, &bytes).map_err(|e| bad(command, e))?;
        (0, natural_size(&bytes, eps, 0, pixels), pixels, None)
    };
    let pdf_crop = match (import.and_then(ImportParam::crop), &pages) {
        (_, None) => PdfCrop::Crop,
        (Some(crop), Some(_)) => crop,
        (None, Some(_)) => old_crop(p, command)?.unwrap_or(default_crop(artboards)),
    };
    let mut asset =
        Asset { page: first, name, mime: designcraft_render::image_mime(&bytes).to_string(), pixels: Some(pixels), pdf_crop, ..Default::default() };
    let mut warnings = Vec::new();
    let mut choices = PlacementChoices::default();
    if let Some(import) = import {
        import.apply(&mut asset);
        choices.layers_chosen = import.chooses_layers();
        choices.hidden_layers = import.hidden_layers(&bytes)?;
    }
    let clip = clip.or(import.and_then(ImportParam::clip)).unwrap_or_default();
    let (clip, warning) = clip_source::build_or_warn(&bytes, whole, clip);
    choices.clip = clip;
    warnings.extend(warning);
    if let Some(pages) = &pages {
        let pages: Vec<u32> = pages.iter().map(|(page, _)| *page).collect();
        warnings.extend(missing_box(&bytes, &pages, pdf_crop).map(str::to_string));
    }
    let mut pending: Vec<Pending> = source.give(&mut asset, document).into_iter().collect();
    let pages = match pages {
        None => vec![(asset, whole)],
        Some(pages) => {
            let boxes = if crops_pdf(&asset) { PdfBoxes::open(&bytes) } else { None };
            // A page listed twice is cropped and prepared once.
            let mut built: HashMap<u32, (Asset, (f64, f64))> = HashMap::new();
            let mut out = Vec::with_capacity(pages.len());
            for (page, size) in pages {
                let entry = built.entry(page).or_insert_with(|| {
                    let more = pending.first().filter(|_| page != first).map(|work| work.for_page(page));
                    pending.extend(more);
                    page_of(&asset, page, size, boxes.as_ref())
                });
                out.push(entry.clone());
            }
            out
        }
    };
    let chosen = choices.layers_chosen || choices.clip.is_some();
    Ok(Incoming { pages, whole, on_offer, choices: chosen.then(|| Arc::new(choices)), warnings, pending })
}

/// The asset that shows `page` of the PDF `source` is an asset of, and its natural size: the box `source` shows, or the
/// whole page (of `size` points) when that box can't be found, which the asset then says. `boxes` is the PDF, opened when
/// `source` shows another box than the crop box.
pub(super) fn page_of(source: &Asset, page: u32, size: (f64, f64), boxes: Option<&PdfBoxes>) -> (Asset, (f64, f64)) {
    let mut asset = Asset { page, pixels: Some(page_pixels(size)), pdf_recorded_box: None, proxy: None, ..source.clone() };
    let shown = boxes.and_then(|file| crop_pdf_in(&mut asset, file)).unwrap_or_else(|| {
        asset.pdf_crop = PdfCrop::Crop;
        whole_page(size)
    });
    (asset, shown)
}

/// The box a page shows without a choice: the crop box, and of an artboard what is drawn on it, as a drawing is
/// seldom as large as its artboard. One with nothing drawn shows whole.
pub(crate) fn default_crop(artboards: bool) -> PdfCrop {
    if artboards { PdfCrop::ContentVisible } else { PdfCrop::Crop }
}

/// What to say when one of `pages` lacks the box `crop` and shows its crop box.
pub(crate) fn missing_box(bytes: &[u8], pages: &[u32], crop: PdfCrop) -> Option<&'static str> {
    let text = match crop {
        PdfCrop::Trim => "Trim box missing; the page's crop box is used.",
        PdfCrop::Bleed => "Bleed box missing; the page's crop box is used.",
        PdfCrop::Art => "Art box missing; the page's crop box is used.",
        PdfCrop::Crop | PdfCrop::Media | PdfCrop::ContentVisible | PdfCrop::ContentAll => return None,
    };
    designcraft_render::pdf_pages_define_box(bytes, pages, crop).contains(&false).then_some(text)
}

/// A page's size as its graphic has it: never nothing.
fn whole_page((w, h): (f64, f64)) -> (f64, f64) {
    (w.max(1e-3), h.max(1e-3))
}

fn page_pixels((w, h): (f64, f64)) -> (u32, u32) {
    (w.round().max(1.0) as u32, h.round().max(1.0) as u32)
}

/// Page `n` of `pdfPage`, from 0.
fn pdf_page(n: u64, count: usize, command: &str) -> Result<u32> {
    let page = usize::try_from(n).ok().filter(|n| *n <= count).and_then(|n| n.checked_sub(1)).and_then(|n| u32::try_from(n).ok());
    page.ok_or_else(|| bad(command, format!("the PDF has {count} page(s)")))
}

/// The `pdfCrop` of `p`.
fn old_crop(p: &Value, command: &str) -> Result<Option<PdfCrop>> {
    let Some(k) = str_param(p, "pdfCrop") else { return Ok(None) };
    let crop = PdfCrop::from_name(k);
    crop.map(Some).ok_or_else(|| bad(command, format!("unknown pdfCrop `{k}` (crop, art, trim, bleed, media, contentVisible, contentAll)")))
}
