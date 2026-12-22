//! Whether a graphic file can be placed, and what to say when it can't.

use designcraft_images::HeifError;

use super::decode::image_size;
use super::pdf_raster::unreadable_reason;

/// The pixel size of a graphic to place ([`image_size`]), or why it can't be placed: a message
/// that starts with the file's `name`. No pixel of a HEIC/HEIF is decoded.
pub fn placeable_size(name: &str, bytes: &[u8]) -> Result<(u32, u32), String> {
    if designcraft_images::is_heif(bytes) {
        return designcraft_images::heif_size(bytes).map_err(|e| match e {
            HeifError::NotInBuild => format!("{name}: this build of DesignCraft can't read HEIC/HEIF. It places {}.", format_list()),
            HeifError::TooLarge(w, h) => format!("{name}: too large to place ({w} × {h} px)"),
            HeifError::Unreadable(reason) => format!("{name}: {reason}"),
        });
    }
    if designcraft_images::placeable_by_content(bytes).is_none() {
        return Err(match designcraft_images::damaged_placeable(name, bytes) {
            Some(claimed) => format!("{name}: the file is damaged: it doesn't hold {} data", claimed.label),
            None => format!("{name}: DesignCraft can't place this kind of file. It places {}.", format_list()),
        });
    }
    image_size(bytes).ok_or_else(|| format!("{name}: {}", unreadable_reason(bytes)))
}

/// The placeable formats as a refusal lists them: "PDF, AI, … and EPS".
fn format_list() -> String {
    let labels: Vec<&str> = designcraft_images::placeable_formats().iter().map(|f| f.label).collect();
    match labels.split_last() {
        Some((last, rest)) if !rest.is_empty() => format!("{} and {last}", rest.join(", ")),
        _ => labels.concat(),
    }
}
