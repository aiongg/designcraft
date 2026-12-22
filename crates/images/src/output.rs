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
    let options = asset.import_options();
    let read = match (out.proxied, asset.mime.as_str()) {
        (false, _) => PngRead::of(options),
        (true, "image/png") => PngRead::of_preview(options),
        (true, _) => asset.opaque_paper().then_some(PngRead::ON_PAPER),
    };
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
