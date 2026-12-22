//! The last pass over an exported PDF: page thumbnails, monochrome image codecs, fast web view and
//! password protection. It rewrites the file, so it runs after every pass that appends to the
//! classic cross-reference table [`crate::transitions`] and the other post-passes read.

mod mono;

use std::collections::HashSet;
use std::sync::Arc;

use craft_pdf::cos::{
    Algorithm, Dict, Document, NewEncryption, ObjRef, Object, SaveOptions, Stream, effective_password, write_full, write_linearized,
};

use crate::{Compatibility, MonoCodec, PdfError, Result, SecuritySettings};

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

/// `pdf` with `options` applied; the same bytes when they ask for nothing, or when nothing in the
/// file takes what they ask for. The header version stays, except that encryption raises it to the
/// version it needs, and without a protection the same input gives the same file.
pub fn finish(pdf: Vec<u8>, options: &Finish) -> Result<Finished> {
    let coder = mono::coder(options.mono)?;
    let encryption = options.protection.as_ref().map(encryption).transpose()?.flatten();
    let mut warnings = Vec::new();
    if coder.is_none() && encryption.is_none() && !options.fast_web_view && options.thumbnails.iter().all(Option::is_none) {
        return Ok(Finished { bytes: pdf, warnings });
    }
    // A file cut short inside its last update would open as the version before it.
    if !pdf.trim_ascii_end().ends_with(b"%%EOF") {
        return Err(failed(OPENING, "it is cut short or isn't a PDF"));
    }
    let source = Arc::new(pdf);
    let mut doc = Document::open(source.clone()).map_err(|e| failed(OPENING, e))?;
    // The object layer rebuilds a damaged file from what it finds; a rewrite of that would pass a
    // file with pages missing for a whole one.
    if doc.reconstructed() {
        return Err(failed(OPENING, "its cross-reference table is damaged"));
    }
    for line in doc.repair_log() {
        log::warn!("{OPENING}: {line}");
    }
    if let Some(coder) = coder {
        mono::recode(&mut doc, options.mono, coder, &mut warnings);
    }
    embed_thumbnails(&mut doc, &options.thumbnails, &mut warnings);
    if let Some(encryption) = encryption {
        doc.set_encryption(&encryption).map_err(|e| failed("protecting the exported file", e))?;
    }
    if !doc.is_modified() && !options.fast_web_view {
        drop(doc);
        return Ok(Finished { bytes: Arc::unwrap_or_clone(source), warnings });
    }
    let bytes = write(&doc, options.fast_web_view, &mut warnings)?;
    Ok(Finished { bytes, warnings })
}

const OPENING: &str = "opening the exported file";
const WRITING: &str = "writing the finished file";

fn failed(step: &str, why: impl std::fmt::Display) -> PdfError {
    PdfError::Write(format!("{step}: {why}"))
}

/// `n` things called `noun`, for warnings.
fn count(n: usize, noun: &str) -> String {
    if n == 1 { format!("1 {noun}") } else { format!("{n} {noun}s") }
}

fn write(doc: &Document, fast_web_view: bool, warnings: &mut Vec<String>) -> Result<Vec<u8>> {
    // Print workflows read classic cross-reference tables more widely than object streams.
    let options = SaveOptions { object_streams: false, ..Default::default() };
    let linearized = fast_web_view.then(|| write_linearized(doc, &options));
    let bytes = match linearized {
        Some(Ok(bytes)) => bytes,
        refused => {
            if let Some(Err(e)) = refused {
                log::warn!("fast web view: {e}");
                warnings.push("The file couldn't be optimized for fast web view.".into());
            }
            write_full(doc, &options).map_err(|e| failed(WRITING, e))?
        }
    };
    // The writers put null where an object can't be read.
    match doc.unreadable_objects().first() {
        Some(lost) => Err(failed(WRITING, lost)),
        None => Ok(bytes),
    }
}

/// The encryption `protection` asks for, `None` when it has no password. Its messages never hold a
/// password.
fn encryption(protection: &Protection) -> Result<Option<NewEncryption<'_>>> {
    let security = &protection.security;
    if !security.protected() {
        return Ok(None);
    }
    security.check(craft_pdf::settings::Standard::None, protection.compatibility).map_err(|e| PdfError::Unsupported(e.message))?;
    let algorithm = match protection.compatibility {
        Compatibility::Pdf13 | Compatibility::Pdf14 | Compatibility::Pdf15 => {
            return Err(PdfError::Unsupported("passwords need PDF 1.6 or later (AES encryption)".into()));
        }
        Compatibility::Pdf16 => Algorithm::Aes128,
        Compatibility::Pdf17 | Compatibility::Pdf20 => Algorithm::Aes256,
    };
    let (open, permissions) = (security.open_password.as_str(), security.permissions_password.as_str());
    // What counts is the bytes the file derives its keys from: different texts can give the same.
    let effective = |password: &str| effective_password(algorithm, password);
    for (name, password) in [("open", open), ("permissions", permissions)] {
        if !password.is_empty() && effective(password) == effective("") {
            return Err(PdfError::Unsupported(format!("the {name} password has no characters a PDF password can use")));
        }
    }
    if effective(open) == effective(permissions) {
        return Err(PdfError::Unsupported("the open and permissions passwords must differ".into()));
    }
    Ok(Some(NewEncryption {
        algorithm,
        user_password: open,
        // An empty owner password would open an AES-256 file, with owner rights, for anyone.
        owner_password: if permissions.is_empty() { open } else { permissions },
        permissions: security.permission_bits(),
        encrypt_metadata: !security.plaintext_metadata,
        seed: protection.seed,
    }))
}

/// Deepest page tree walked, and the most entries of it: a damaged tree can lead back to itself.
const MAX_TREE_DEPTH: usize = 64;
const MAX_TREE_ENTRIES: usize = 1 << 20;

/// The pages in page-tree order, one entry for each time a page is listed; `None` for a page that
/// is no object of its own, which can't be changed.
fn pages(doc: &Document) -> Vec<Option<ObjRef>> {
    let mut pages = Vec::new();
    let catalog = doc.root().map(|r| doc.get(r));
    let top = catalog.as_deref().and_then(Object::as_dict).and_then(|c| c.get(b"Pages")).cloned();
    let mut stack: Vec<(Object, usize)> = top.map(|t| (t, 0)).into_iter().collect();
    let mut left = MAX_TREE_ENTRIES;
    while let Some((entry, depth)) = stack.pop() {
        let object = doc.resolve(&entry);
        let Object::Dict(node) = &*object else { continue };
        let Some(kids) = node.get(b"Kids") else {
            pages.push(entry.as_ref());
            continue;
        };
        let kids = doc.resolve(kids);
        let Some(kids) = kids.as_array().filter(|_| depth < MAX_TREE_DEPTH) else { continue };
        let Some(rest) = left.checked_sub(kids.len()) else { break };
        left = rest;
        stack.extend(kids.iter().rev().map(|kid| (kid.clone(), depth + 1)));
    }
    pages
}

fn embed_thumbnails(doc: &mut Document, thumbnails: &[Option<Thumbnail>], warnings: &mut Vec<String>) {
    if thumbnails.iter().all(Option::is_none) {
        return;
    }
    let pages = pages(doc);
    // A page listed twice is one object: its first thumbnail stays.
    let mut done = HashSet::new();
    let mut missing = 0;
    for (i, page) in pages.iter().enumerate() {
        let thumbnail = match thumbnails.get(i) {
            Some(Some(t)) => t.xobject(),
            Some(None) => continue,
            None => None,
        };
        let embedded = match (page, thumbnail) {
            (Some(page), _) if done.contains(page) => true,
            (Some(page), Some(image)) => {
                let image = doc.add(image);
                doc.update_dict(*page, |d| d.set(b"Thumb".to_vec(), image)).is_ok() && done.insert(*page)
            }
            _ => false,
        };
        missing += usize::from(!embedded);
    }
    if missing > 0 {
        warnings.push(format!("{} got no thumbnail", count(missing, "page")));
    }
    let extra = thumbnails.iter().skip(pages.len()).flatten().count();
    if extra > 0 {
        warnings.push(format!("{} had no page in the file", count(extra, "thumbnail")));
    }
}

impl Thumbnail {
    /// The image a page's `/Thumb` names; `None` when the pixels aren't `width` × `height`.
    fn xobject(&self) -> Option<Stream> {
        let bytes = u64::from(self.width).checked_mul(u64::from(self.height))?.checked_mul(3)?;
        if bytes == 0 || u64::try_from(self.rgb.len()) != Ok(bytes) {
            return None;
        }
        let mut dict = Dict::new();
        dict.set(b"Type".to_vec(), Object::name("XObject"));
        dict.set(b"Subtype".to_vec(), Object::name("Image"));
        dict.set(b"Width".to_vec(), i64::from(self.width));
        dict.set(b"Height".to_vec(), i64::from(self.height));
        dict.set(b"ColorSpace".to_vec(), Object::name("DeviceRGB"));
        dict.set(b"BitsPerComponent".to_vec(), 8);
        Some(Stream::flate(dict, &self.rgb))
    }
}
