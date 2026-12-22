//! The picture in the import options dialog: a file as its import options would show it.

use designcraft_doc::ImportOptions;
use designcraft_images::colour::ReadAs;

use super::{Pixmap, Rendered, is_pdf, on_white, pdf_hide_layers, pdf_layers, unreadable_reason};
use crate::pdf_raster::{raster_pixmap, render_pdf_raster};
use crate::proxy::{bitmap_transparent_white, decode_at_least, fit, resample};

/// The largest side of a preview, in pixels.
const MAX_PREVIEW_SIDE: u32 = 4096;

/// Page `page` (0-based) of the PDF, or the picture, in `bytes` as `options` show it, at most
/// `max_side` pixels on the longer side: premultiplied RGBA. `hidden` names the PDF layers to
/// hide (`Some(&[])`: every layer shows); `None` leaves them as the file saves them. A JPEG or
/// TIFF much larger than the preview is decoded at a reduced size. The error says in English why
/// there is no preview.
pub fn import_preview(bytes: &[u8], page: u32, max_side: u32, options: &ImportOptions, hidden: Option<&[String]>) -> Result<Rendered, String> {
    let side = max_side.clamp(1, MAX_PREVIEW_SIDE);
    let pm = if is_pdf(bytes) { pdf(bytes, page, side, options, hidden)? } else { picture(bytes, page, side, options)? };
    Ok(Rendered { width: u32::from(pm.width()), height: u32::from(pm.height()), pixels: pm.data_as_u8_slice().to_vec() })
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
