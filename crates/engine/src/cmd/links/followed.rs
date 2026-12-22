//! The files a document follows: every one it reads again after it was opened, or looks for when
//! it is opened next. Losing one costs the user something the document does not hold, or not in
//! the same form.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use designcraft_doc::{Asset, DataFieldKind, Document};

use super::embedded_copy;

/// Where the file of the placed `a` may be, as the document at `document` looks for it; nothing for
/// a copy of the document's own. How the bytes are kept says nothing: a small bitmap is kept in the
/// document and follows its file all the same.
pub(super) fn link_paths(a: &Asset, document: Option<&Path>) -> Vec<PathBuf> {
    if embedded_copy(a) {
        return Vec::new();
    }
    let recorded = [&a.link, &a.link_relative].into_iter().flatten().filter_map(|link| crate::io::document_path(link, document).ok());
    let mut out: Vec<PathBuf> = Vec::new();
    for path in recorded.chain(a.data.linked_source().map(crate::asset_io::candidates).unwrap_or_default()) {
        if !out.contains(&path) {
            out.push(path);
        }
    }
    out
}

/// Every file that `d`, whose own file is `document`, follows: placed graphics (those nothing
/// places any more too, as Undo brings them back), linked text, the data source and the images its
/// records name, and the font files loaded for it. The files that placed files link are not among
/// them: nothing here opens those.
pub(crate) fn followed_files(d: &Document, document: Option<&Path>) -> BTreeSet<PathBuf> {
    let mut out: BTreeSet<PathBuf> = d.assets.values().flat_map(|a| link_paths(a, document)).collect();
    let texts = d.stories.values().filter_map(|st| st.file_link.as_ref());
    out.extend(texts.filter_map(|l| crate::io::document_path(&l.path, document).ok()));
    let folder = document.and_then(Path::parent);
    for source in &d.data_merge.sources {
        let stored = [&source.path, &source.relative_path].into_iter().flatten();
        let files: Vec<PathBuf> = stored.filter_map(|path| crate::io::document_path(path, document).ok()).collect();
        let images = source.fields.iter().enumerate().filter(|(_, field)| field.kind == DataFieldKind::Image).map(|(at, _)| at);
        let cells: BTreeSet<&String> = images.flat_map(|at| source.rows.iter().filter_map(move |row| row.get(at))).collect();
        for cell in cells {
            out.extend(crate::cmd::datamerge::image_candidates(cell, files.first().and_then(|f| f.parent()), folder));
        }
        out.extend(files);
    }
    out.extend(designcraft_fonts::FontDb::global().scoped(d.font_scope).loaded_files());
    out
}
