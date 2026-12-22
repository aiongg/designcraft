//! A placed file as an export writes it.

use std::sync::Arc;

use designcraft_doc::{Asset, OutputBytes, Unavailable};

use crate::PngRead;

/// The bytes an export uses for `asset` ([`Asset::output_bytes`]) as its import options show the
/// file: a PNG they change is encoded again, and the preview standing for a missing PDF lies on
/// the page's opaque white. A PDF itself is given as it is: whoever draws it puts the white
/// beneath ([`Asset::opaque_paper`]).
pub fn output_bytes(asset: &Asset) -> Result<OutputBytes, Unavailable> {
    let out = asset.output_bytes()?;
    let read = if out.proxied { preview_read(asset) } else { PngRead::of(asset.import_options()) };
    let Some(read) = read.filter(|r| r.changes(&out.bytes)) else { return Ok(out) };
    Ok(match read.reencoded(&out.bytes) {
        Some(png) => OutputBytes { bytes: Arc::new(png), ..out },
        None => {
            let unread = format!("the import options of `{}` couldn't be applied; the file is used as it is stored", asset.name);
            let warning = Some(match &out.warning {
                Some(w) => format!("{w}; {unread}"),
                None => unread,
            });
            OutputBytes { warning, ..out }
        }
    })
}

/// `preview`, the bytes of `asset`'s preview, as a PNG that shows by itself what the import options make of it, as
/// [`output_bytes`] gives it for a missing file. `None` when they change nothing.
pub fn baked_preview(asset: &Asset, preview: &[u8]) -> Option<Vec<u8>> {
    preview_read(asset)?.reencoded(preview)
}

/// How the preview of `asset` is read: on the white of a page with opaque paper, or as its options read a PNG.
fn preview_read(asset: &Asset) -> Option<PngRead> {
    if asset.opaque_paper() { Some(PngRead::ON_PAPER) } else { PngRead::of_preview(asset) }
}
