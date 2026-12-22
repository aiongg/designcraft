//! The picture in the import options dialog: a file as its import options would show it.

use designcraft_doc::ImportOptions;
use designcraft_images::colour::ReadAs;
use designcraft_images::{LayerProblem, LayeredPicture};

use super::{Pixmap, Rendered, is_pdf, on_white, pdf_hide_layers, pdf_layers, unreadable_reason};
use crate::pdf_layers::NoVariant;
use crate::pdf_raster::{raster_pixmap, render_pdf_raster};
use crate::picture_layers::{SCREEN_LIMIT, Undrawn, draw};
use crate::proxy::{bitmap_transparent_white, decode_at_least, fit, resample};

/// The largest side of a preview, in pixels.
const MAX_PREVIEW_SIDE: u32 = 4096;

/// What [`import_preview`] shows of a file.
#[derive(Clone)]
pub struct ImportPreview {
    /// Premultiplied RGBA.
    pub picture: Rendered,
    /// How many visible layers of a PSD are not drawn exactly.
    pub approximated: usize,
    /// How many visible layers of a PSD are left out because they are damaged.
    pub unreadable: usize,
    /// Why the picture saved in a PSD is shown instead of the chosen layers.
    pub problem: Option<LayerProblem>,
    /// The caller's `stop` ended the drawing of a PSD's layers: the picture is the one saved in the file,
    /// and `problem` says nothing.
    pub cancelled: bool,
}

/// Page `page` (0-based) of the PDF, or the picture, in `bytes` as `options` show it, at most
/// `max_side` pixels on the longer side. `hidden` names the layers to hide (`Some(&[])`: every layer
/// shows), those of a PSD by their keys; `None` leaves them as the file saves them. A JPEG or TIFF
/// much larger than the preview is decoded at a reduced size. The error says in English why there is
/// no preview.
///
/// `stop` means that the caller doesn't want the preview any more. It is asked only for a choice of a
/// PSD's layers, often, also while another drawing has to end first. It needs no clock: from when it
/// is this drawing's turn, it may take 20 seconds, 5 in a browser, and is then
/// [`LayerProblem::TooLong`].
pub fn import_preview(
    bytes: &[u8],
    page: u32,
    max_side: u32,
    options: &ImportOptions,
    hidden: Option<&[String]>,
    stop: &dyn Fn() -> bool,
) -> Result<ImportPreview, String> {
    let side = max_side.clamp(1, MAX_PREVIEW_SIDE);
    let shown = |pm: Pixmap| ImportPreview {
        picture: Rendered { width: u32::from(pm.width()), height: u32::from(pm.height()), pixels: pm.data_as_u8_slice().to_vec() },
        approximated: 0,
        unreadable: 0,
        problem: None,
        cancelled: false,
    };
    if is_pdf(bytes) {
        return pdf(bytes, page, side, options, hidden).map(shown);
    }
    let Some(hidden) = hidden.filter(|_| designcraft_images::is_psd(bytes)) else { return picture(bytes, page, side, options).map(shown) };
    let why = match draw(|| LayeredPicture::read(bytes), hidden, SCREEN_LIMIT, stop) {
        Ok((flat, turn)) => {
            drop(turn);
            let preview = shown(picture(&flat.psd, page, side, options)?);
            return Ok(ImportPreview { approximated: flat.approximated, unreadable: flat.unreadable, ..preview });
        }
        Err(why) => why,
    };
    let saved = shown(picture(bytes, page, side, options)?);
    Ok(match why {
        Undrawn::Cancelled => ImportPreview { cancelled: true, ..saved },
        Undrawn::No(NoVariant::Stored(problem)) => ImportPreview { problem: Some(problem), ..saved },
        Undrawn::No(_) => saved,
    })
}

fn pdf(bytes: &[u8], page: u32, side: u32, options: &ImportOptions, hidden: Option<&[String]>) -> Result<Pixmap, String> {
    // A file without layers has none to hide.
    let rewritten = match hidden.filter(|_| !pdf_layers(bytes).is_empty()) {
        Some(hidden) => Some(pdf_hide_layers(bytes, hidden).ok_or("the selected PDF layers could not be hidden")?),
        None => None,
    };
    let raster = render_pdf_raster(rewritten.as_deref().unwrap_or(bytes), page as usize, side).map_err(|e| {
        // A file that doesn't open says why better than the renderer does.
        if super::pdf_page_count(bytes).is_none() { unreadable_reason(bytes).to_string() } else { e.to_string() }
    })?;
    let pm = raster_pixmap(&raster);
    Ok(if options.pdf_transparent { pm } else { on_white(&pm) })
}

fn picture(bytes: &[u8], page: u32, side: u32, options: &ImportOptions) -> Result<Pixmap, String> {
    let read = ReadAs::imported(options);
    let unreadable = || unreadable_reason(bytes).to_string();
    let pm = decode_at_least(bytes, page, side, &read).ok_or_else(unreadable)?;
    // The white of a 1-bit image is see-through where it is placed.
    let pm = if designcraft_images::is_bitmap_as(bytes, &read) { bitmap_transparent_white(&pm) } else { pm };
    let (w, h) = (u32::from(pm.width()), u32::from(pm.height()));
    match fit(w, h, side) {
        size if size == (w, h) => Ok(pm),
        (tw, th) => resample(&pm, tw, th).ok_or_else(unreadable),
    }
}
