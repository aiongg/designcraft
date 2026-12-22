//! Whether a graphic file can be placed, and what to say when it can't.

use super::decode::image_size;
use super::pdf_raster::unreadable_reason;

/// The pixel size of a graphic to place ([`image_size`]), or why it can't be placed: a message
/// that starts with the file's `name`.
pub fn placeable_size(name: &str, bytes: &[u8]) -> Result<(u32, u32), String> {
    if designcraft_images::is_heif(bytes) {
        return Err(format!("{name}: {}", unreadable_reason(bytes)));
    }
    let not_placeable = || match designcraft_images::damaged_placeable(name, bytes) {
        Some(claimed) => format!("{name}: the file is damaged: it doesn't hold {} data", claimed.label),
        None => format!("{name}: DesignCraft can't place this kind of file. It places {}.", format_list()),
    };
    let held = designcraft_images::placeable_by_content(bytes).ok_or_else(not_placeable)?;
    image_size(bytes).ok_or_else(|| {
        // Some formats have no mark of their own and are guessed from a few plausible header bytes (TGA): what can't be
        // read then, under another kind of name, is no picture at all.
        let claimed = designcraft_images::placeable_by_name(name);
        if held.label == "TGA" && claimed != Some(held) { not_placeable() } else { format!("{name}: {}", unreadable_reason(bytes)) }
    })
}

/// The placeable formats as a refusal lists them: "PDF, AI, … and EPS".
fn format_list() -> String {
    let labels: Vec<&str> = designcraft_images::placeable_formats().iter().map(|f| f.label).collect();
    match labels.split_last() {
        Some((last, rest)) if !rest.is_empty() => format!("{} and {last}", rest.join(", ")),
        _ => labels.concat(),
    }
}
