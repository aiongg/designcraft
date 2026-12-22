use designcraft_pdf::{GrayPage, PdfError};

use super::separation::Film;

/// The Rec. 709 luma of an opaque pixel.
pub(super) fn luma([r, g, b]: [u8; 3]) -> u8 {
    ((u32::from(r) * 2126 + u32::from(g) * 7152 + u32::from(b) * 722 + 5000) / 10_000) as u8
}

/// Render and paint the selected print pages like the network path in #1097, independently of
/// whether the target queue honors the driver's color hint. `film` turns each page.
pub(crate) fn convert(pdf: &[u8], title: &str, film: Film) -> designcraft_pdf::Result<Vec<u8>> {
    let sizes = designcraft_render::pdf_page_sizes(pdf).ok_or_else(|| PdfError::Write("cannot read print pages for grayscale".into()))?;
    let pages = sizes.into_iter().enumerate().map(|(index, (w, h))| {
        const DPI: f64 = 300.0;
        let side = (w.max(h) * DPI / 72.0).round().clamp(1.0, 8000.0) as u32;
        let raster = designcraft_render::render_pdf_page_checked(pdf, index, side)
            .map_err(|error| PdfError::Write(format!("cannot render page {} in grayscale: {error}", index + 1)))?;
        let mut pixels: Vec<u8> = raster
            .data()
            .iter()
            .map(|px| {
                // Composite the premultiplied samples onto white before applying Rec. 709 luma.
                let over_white = |channel: u8| (u32::from(channel) + (255 - u32::from(px.a))).min(255);
                luma([px.r, px.g, px.b].map(|c| over_white(c) as u8))
            })
            .collect();
        film.apply(&mut pixels, usize::from(raster.width()));
        Ok(GrayPage { points: (w as f32, h as f32), size: (u32::from(raster.width()), u32::from(raster.height())), pixels })
    });
    designcraft_pdf::gray_pdf(pages, title)
}
