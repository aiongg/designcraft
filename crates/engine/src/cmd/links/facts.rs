//! What a placed file says about its own output: the colour space it is in, and the fonts a PDF
//! names but does not hold. Each file is read once for them.

use std::sync::Arc;

use designcraft_doc::Asset;
use designcraft_images::colour::{PlacedSpace, raster_space};

use super::LinkListChecks;

/// Files remembered. A long session's oldest ones are forgotten together.
const MAX_REMEMBERED: usize = 10_000;

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct FileFacts {
    pub(crate) space: PlacedSpace,
    /// Whether the file is an image of pixels.
    pub(crate) raster: bool,
    /// The fonts a PDF uses and does not embed.
    pub(crate) fonts: Vec<String>,
    /// Whether all of the PDF was looked at for `fonts`.
    pub(crate) fonts_complete: bool,
}

impl FileFacts {
    fn of(bytes: &[u8]) -> Self {
        if designcraft_render::is_pdf(bytes) {
            let space = match designcraft_pdf::first_page_components(bytes) {
                Some(1) => PlacedSpace::Gray,
                Some(3) => PlacedSpace::Rgb,
                Some(4) => PlacedSpace::Cmyk,
                _ => PlacedSpace::Unknown,
            };
            let (fonts, fonts_complete) = designcraft_pdf::unembedded_font_names(bytes);
            return FileFacts { space, raster: false, fonts, fonts_complete };
        }
        let space = raster_space(bytes);
        FileFacts { space: space.unwrap_or_default(), raster: space.is_some(), fonts: Vec::new(), fonts_complete: true }
    }
}

impl LinkListChecks {
    /// What the file placed as `a` says, as output would read it; `None` when it can't be read.
    pub(crate) fn facts(&mut self, a: &Asset) -> Option<Arc<FileFacts>> {
        if let Some(known) = self.facts.get(&a.data.key()) {
            return Some(Arc::clone(known));
        }
        let (bytes, changed) = a.data.load_for_output().ok().filter(|(bytes, _)| !bytes.is_empty())?;
        let found = Arc::new(FileFacts::of(&bytes));
        // The key names the bytes the document knows, not those of a file that changed since.
        if !changed {
            if self.facts.len() >= MAX_REMEMBERED {
                self.facts.clear();
            }
            self.facts.insert(a.data.key(), Arc::clone(&found));
        }
        Some(found)
    }
}
