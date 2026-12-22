//! The file name extensions File › Place and Relink offer, from the engine's one list of
//! placeable graphic formats.

use std::sync::LazyLock;

/// Text and tables Place flows into frames.
pub(crate) const TEXT: &[&str] = &["docx", "rtf", "txt", "md", "markdown", "xlsx", "xls", "ods"];
/// Documents whose page Place puts in as a group.
pub(crate) const LAYOUTS: &[&str] = &["idml", "designcraft"];

/// Whether a file of a folder chosen for Relink is read: a picture's name, also a HEIC/HEIF photo's, which the relink
/// then names with the reason it can't be used.
pub fn relinks_from_folder(name: &str) -> bool {
    designcraft_render::is_picture_name(name)
}

/// The extensions of the graphics Place and Relink read.
pub fn graphic_extensions() -> &'static [&'static str] {
    static LIST: LazyLock<Vec<&'static str>> =
        LazyLock::new(|| designcraft_render::placeable_formats().iter().flat_map(|f| f.extensions.iter().copied()).collect());
    LIST.as_slice()
}

/// The extensions Place takes where media can't be placed (the browser): graphics, text, tables
/// and layouts.
pub fn place_extensions() -> &'static [&'static str] {
    static LIST: LazyLock<Vec<&'static str>> = LazyLock::new(|| [graphic_extensions(), TEXT, LAYOUTS].concat());
    LIST.as_slice()
}
