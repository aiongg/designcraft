//! The levels of a placed picture that a clipping path is traced from: its transparency, an alpha channel, or how dark
//! it is over white.

use std::sync::{Arc, Mutex, PoisonError};

use designcraft_doc::{Asset, PdfCrop, SourceKey};
use designcraft_images::{AlphaPlane, AlphaSource};

use super::file_kind::FileKind;

/// Most bytes of planes kept for the next trace.
const MAX_KEPT: usize = 128 << 20;

/// The planes of the last pictures traced: a dialog's preview traces one picture again with every change, and reading a
/// large one is the slow part.
static KEPT: Mutex<Vec<(Key, Arc<AlphaPlane>)>> = Mutex::new(Vec::new());

/// What a plane is read from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Levels {
    /// 255 less the picture's lightness over white.
    Darkness,
    Alpha(AlphaSource),
}

/// All that decides what a plane holds.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Key {
    levels: Levels,
    pixels: SourceKey,
    page: u32,
    crop: PdfCrop,
    recorded_box: Option<[f64; 4]>,
    paper: bool,
    /// The colour settings the pixels were converted under.
    colour: u64,
}

/// The `levels` of the picture `asset`, whose file holds `bytes`: of the box of the page it shows, for a PDF. The error
/// says in English why there are none.
pub(super) fn plane(asset: &Asset, bytes: &[u8], levels: Levels) -> Result<Arc<AlphaPlane>, String> {
    let key = Key {
        levels,
        pixels: asset.pixels_key(),
        page: asset.page,
        crop: asset.pdf_crop,
        recorded_box: asset.pdf_recorded_box,
        paper: asset.opaque_paper(),
        colour: designcraft_color::cms::generation(),
    };
    let known = KEPT.lock().unwrap_or_else(PoisonError::into_inner).iter().find(|(k, _)| *k == key).map(|(_, plane)| Arc::clone(plane));
    if let Some(plane) = known {
        return Ok(plane);
    }
    let plane = Arc::new(read(asset, bytes, levels)?);
    keep(key, &plane);
    Ok(plane)
}

/// Keeps `plane` in place of the oldest ones.
fn keep(key: Key, plane: &Arc<AlphaPlane>) {
    if plane.data.len() > MAX_KEPT {
        return;
    }
    let mut kept = KEPT.lock().unwrap_or_else(PoisonError::into_inner);
    kept.retain(|(k, _)| *k != key);
    kept.push((key, Arc::clone(plane)));
    let mut held: usize = kept.iter().map(|(_, plane)| plane.data.len()).sum();
    while held > MAX_KEPT && !kept.is_empty() {
        held -= kept.remove(0).1.data.len();
    }
}

fn read(asset: &Asset, bytes: &[u8], levels: Levels) -> Result<AlphaPlane, String> {
    let which = match levels {
        Levels::Darkness => {
            return shown(asset, |r, g, b, a| {
                // Premultiplied over white.
                let light = 0.299 * f64::from(r) + 0.587 * f64::from(g) + 0.114 * f64::from(b) + 255.0 - f64::from(a);
                (255.0 - light).round().clamp(0.0, 255.0) as u8
            });
        }
        Levels::Alpha(which) => which,
    };
    let own = matches!(FileKind::of(&asset.name, bytes), FileKind::Psd | FileKind::Tiff | FileKind::Jpeg | FileKind::Png);
    let plane = match which {
        AlphaSource::Transparency if !own => shown(asset, |_, _, _, a| a)?,
        _ => designcraft_images::alpha_plane(bytes, which)?,
    };
    if which == AlphaSource::Transparency && plane.data.iter().all(|a| *a == u8::MAX) {
        return Err("The picture has no transparency.".into());
    }
    Ok(plane)
}

/// `level` of each pixel (premultiplied red, green and blue, and alpha) of the picture as it is drawn.
fn shown(asset: &Asset, level: impl Fn(u8, u8, u8, u8) -> u8) -> Result<AlphaPlane, String> {
    let pixels = designcraft_render::asset_pixels(asset).ok_or("The picture can't be read.")?;
    // A placed PDF cropped to a box: graphic space spans that box. The whole page would give another outline.
    let pixels = match designcraft_render::shown_box(asset) {
        Some(part) => designcraft_render::crop_pixmap(&pixels, part).ok_or("The page is too large to trace.")?,
        None => pixels,
    };
    let data = pixels.data().iter().map(|p| level(p.r, p.g, p.b, p.a)).collect();
    Ok(AlphaPlane { width: u32::from(pixels.width()), height: u32::from(pixels.height()), data })
}
