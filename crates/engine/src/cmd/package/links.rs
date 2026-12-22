//! The placed files of a package: their copies in `Links`, and the document linked to them.

use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::Arc;

use designcraft_doc::{Asset, AssetId, Document, Fingerprint, LinkedSource, Storage, Unavailable};

use super::names::{Taken, link_name};
use super::output::{OutputRoot, path_error};
use crate::Result;

/// What the links of the written document read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Relink<'a> {
    /// What they read before.
    Keep,
    /// The copies in this folder beside the document (`Links/logo.png`), so a package holds no
    /// path from the machine that made it (#340).
    Beside(&'a str),
    /// The copies by their full paths (Links › Copy Link(s) To, which relinks the open document).
    Absolute,
}

/// The copies made so far in one folder.
pub(super) struct LinkCopies {
    dir: PathBuf,
    taken: Taken,
    /// The file name of each content copied, where one copy serves every file that holds it.
    by_content: Option<HashMap<String, String>>,
    pub(super) files: Vec<PathBuf>,
}

/// A document whose placed files were copied.
pub(super) struct Linked {
    pub(super) doc: Document,
    /// The file name of each asset's copy.
    pub(super) names: BTreeMap<AssetId, String>,
    /// The files that could not be read, and why; their links are as they were.
    pub(super) unread: Vec<(AssetId, Unavailable)>,
    pub(super) warnings: Vec<String>,
}

/// What a copy of `a`'s file is told by ([`LinkCopies::holds`]), going by the document: the file
/// isn't read.
pub(super) fn content_of(a: &Asset) -> String {
    match a.data.embedded_bytes() {
        Some(bytes) => crate::asset_io::content_hash(bytes),
        None => a.link_hash.clone().or_else(|| a.link.clone()).unwrap_or_default(),
    }
}

impl LinkCopies {
    /// Copies go into `dir`; with `once`, a file placed several times, by one document or by
    /// several, is copied once.
    pub(super) fn new(dir: PathBuf, once: bool) -> Self {
        LinkCopies { dir, taken: Taken::default(), by_content: once.then(HashMap::new), files: Vec::new() }
    }

    /// Whether a file with this content was copied.
    pub(super) fn holds(&self, content: &str) -> bool {
        self.by_content.as_ref().is_some_and(|known| known.contains_key(content))
    }

    /// Copies the files of the assets `ids` of `d`. `next` is called before each one and can stop
    /// the copying.
    pub(super) fn copy(
        &mut self,
        root: &OutputRoot,
        d: &Document,
        ids: &[AssetId],
        relink: Relink<'_>,
        next: &mut dyn FnMut(usize) -> Result<()>,
    ) -> Result<Linked> {
        let mut out = Linked { doc: d.clone(), names: BTreeMap::new(), unread: Vec::new(), warnings: Vec::new() };
        for (n, id) in ids.iter().enumerate() {
            let Some(a) = d.assets.get(id) else { continue };
            // A document profile's ICC bytes stay embedded in the packaged document.
            if a.is_icc_profile() {
                continue;
            }
            next(n)?;
            // A missing link has no bytes: an empty file under its name would read as present, so
            // it keeps its old (missing) path instead. So does one whose bytes can't be had. A
            // changed file is copied as it is on disk now, with a warning.
            let (bytes, modified) = match a.data.load_for_output() {
                Ok((bytes, modified)) if !bytes.is_empty() => (bytes, modified),
                Ok(_) => {
                    out.unread.push((*id, Unavailable::Missing));
                    continue;
                }
                Err(why) => {
                    out.unread.push((*id, why));
                    continue;
                }
            };
            if modified {
                out.warnings.push(format!("the linked file `{}` has changed; the file on disk is copied", a.name));
            }
            let hash = (self.by_content.is_some() || a.storage == Storage::Linked || a.auto_embedded).then(|| crate::asset_io::content_hash(&bytes));
            let copied = self.by_content.as_ref().zip(hash.as_ref()).and_then(|(known, hash)| known.get(hash).cloned());
            let name = match copied {
                Some(name) => name,
                None => {
                    let name = link_name(a.link.as_deref().unwrap_or(&a.name), *id, &mut self.taken);
                    root.validate_directory(&self.dir)?;
                    let path = self.dir.join(&name);
                    root.write(&path, bytes.as_slice())?;
                    self.files.push(path);
                    if let (Some(known), Some(hash)) = (self.by_content.as_mut(), hash.as_ref()) {
                        known.insert(hash.clone(), name.clone());
                    }
                    name
                }
            };
            out.names.insert(*id, name.clone());
            if relink == Relink::Keep {
                continue;
            }
            let path = self.dir.join(&name);
            // `dir` may be relative; links are read from the document, not from where this ran.
            let mut full = std::path::absolute(&path).map_err(|e| path_error(&path, e))?;
            // A `..` left in it (Unix) was taken through any link before it when the file was
            // written, but may be taken by name when the link is read: store where the copy is.
            if full.components().any(|c| c == std::path::Component::ParentDir) {
                full = std::fs::canonicalize(&self.dir).map_err(|e| path_error(&self.dir, e))?.join(&name);
            }
            let mut na = (**a).clone();
            let link = match relink {
                Relink::Beside(folder) => format!("{folder}/{name}"),
                Relink::Keep | Relink::Absolute => full.to_string_lossy().to_string(),
            };
            // The copy is the linked file now, and the original's size and time say nothing of
            // it. Its own are too recent to vouch for it yet: the first check compares the bytes
            // and keeps them (`remember_link_files`).
            let fingerprint = Fingerprint { size: bytes.len() as u64, mtime: crate::cmd::links::UNVERIFIED_MTIME };
            if na.storage == Storage::Linked || na.auto_embedded {
                // One that follows its file follows the copy, told by its size and hash until then.
                na.link_relative = matches!(relink, Relink::Beside(_)).then(|| link.clone());
                na.link_hash = hash.clone();
                na.set_link(Some(link), Some(fingerprint));
            } else {
                na.set_link(Some(link), None);
            }
            if na.storage == Storage::Linked {
                // The bytes are read from the copy (by its full path: the package's document reads its
                // copies once opened beside them).
                na.data = na.data.with_source(LinkedSource {
                    path: full.to_string_lossy().into_owned(),
                    relative: None,
                    document: None,
                    len: fingerprint.size,
                    fingerprint: Some(fingerprint),
                    hash,
                });
            }
            out.doc.assets.insert(*id, Arc::new(na));
        }
        Ok(out)
    }
}
