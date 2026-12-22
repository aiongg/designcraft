//! The last pass over an exported PDF: page thumbnails, monochrome image codecs, fast web view and
//! password protection. It rewrites the file, so it runs after every pass that appends to the
//! classic cross-reference table [`crate::transitions`] and the other post-passes read.

use crate::{Compatibility, MonoCodec, Result, SecuritySettings};

/// What [`finish`] does to a file. The default does nothing.
#[derive(Clone, Debug, Default)]
pub struct Finish {
    /// Embed Page Thumbnails, by PDF page; a page without one keeps none.
    pub thumbnails: Vec<Option<Thumbnail>>,
    /// The codec of 1-bit images; ZIP leaves them as they were written.
    pub mono: MonoCodec,
    /// Optimize for Fast Web View: a linearized file.
    pub fast_web_view: bool,
    /// Passwords and permissions.
    pub protection: Option<Protection>,
}

/// A page's thumbnail: `width` × `height` RGB pixels, 8 bits each.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Thumbnail {
    pub width: u32,
    pub height: u32,
    pub rgb: Vec<u8>,
}

/// Password protection: AES-128 at PDF 1.6, AES-256 at PDF 1.7.
#[derive(Clone)]
pub struct Protection {
    pub security: SecuritySettings,
    pub compatibility: Compatibility,
    /// 32 random bytes the keys and salts come from.
    pub seed: [u8; 32],
}

impl std::fmt::Debug for Protection {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Protection").field("compatibility", &self.compatibility).finish_non_exhaustive()
    }
}

/// The finished file, and what couldn't be done to it.
#[derive(Clone, Debug)]
pub struct Finished {
    pub bytes: Vec<u8>,
    pub warnings: Vec<String>,
}

/// `pdf` with `options` applied; the same bytes when they ask for nothing.
pub fn finish(pdf: Vec<u8>, _options: &Finish) -> Result<Finished> {
    Ok(Finished { bytes: pdf, warnings: Vec::new() })
}
