//! What a library item holds: the snippet of its objects, and what is told about it without placing it.

use std::sync::Arc;

use designcraft_compose::Cache;
use designcraft_doc::{Content, Document, Item};

use super::super::bad;
use super::super::content::copies::drop_unfollowed;
use super::super::edit::{copied_bounds, drawn_png};
use super::super::file::{Form, base64_decode, base64_encode, from_bytes, snippet_of};
use super::super::snippet_source::{SnippetSource, refused_for};
use super::store::{ItemKind, LibraryItem};
use crate::Result;

/// The largest snippet of an item, in bytes.
pub(super) const MAX_SNIPPET: usize = 64 << 20;
/// The longest side of a thumbnail, in pixels.
pub const THUMB_SIDE: u32 = 256;
/// The longest thumbnail taken from a file, in base64 characters: more than a PNG of that size without compression.
const MAX_THUMB: usize = 512 << 10;
/// How many thumbnails the first change of an older file draws. The others are drawn when they are shown.
const THUMBS_AT_ONCE: usize = 200;

/// What a snippet says about itself.
pub(super) struct Described {
    pub kind: ItemKind,
    pub objects: usize,
    pub xml: bool,
}

impl Described {
    pub(super) fn of(document: &Document) -> Option<Described> {
        let items = &document.spreads.first()?.items;
        let first = items.iter().next()?;
        let kind = if items.len() > 1 { ItemKind::Mixed } else { kind_of(first) };
        Some(Described { kind, objects: items.len(), xml: !document.structure_items().is_empty() })
    }
}

fn kind_of(item: &Item) -> ItemKind {
    match &item.content {
        _ if item.is_group() => ItemKind::Grouped,
        Content::Text(_) => ItemKind::Text,
        Content::Graphic(_) => ItemKind::Image,
        _ => ItemKind::Geometry,
    }
}

/// A snippet ready to be an item's, with what is told about it.
pub(super) struct NewContent {
    snippet: Arc<str>,
    described: Described,
    thumb: Option<Arc<str>>,
    /// How many objects are stored without their content link: a library can't name the document of their parent.
    pub unlinked: usize,
}

impl NewContent {
    /// The objects on the first spread of `clip`, a document made for them.
    pub(super) fn of(mut clip: Document, command: &str) -> Result<NewContent> {
        let described = Described::of(&clip).ok_or_else(|| bad(command, "nothing to store in the library"))?;
        let unlinked = drop_unfollowed(&mut clip);
        let thumb = draw(&clip);
        let written = snippet_of(clip, Form::DesignCraft, None)?;
        if written.bytes.len() > MAX_SNIPPET {
            return Err(bad(command, "The selection is larger than 64 MB and can't be stored in a library."));
        }
        Ok(NewContent { snippet: base64_encode(&written.bytes).into(), described, thumb, unlinked })
    }

    /// A new item, made at `now`. Its id is for the library that takes it.
    pub(super) fn into_item(self, name: String, now: i64) -> LibraryItem {
        LibraryItem {
            id: String::new(),
            name,
            description: String::new(),
            kind: self.described.kind,
            kind_set: false,
            created: Some(now),
            modified: Some(now),
            objects: self.described.objects,
            xml: self.described.xml,
            no_thumb: self.thumb.is_none(),
            thumb: self.thumb,
            snippet: self.snippet,
            problem: None,
        }
    }

    /// Puts the objects in place of those of `item`, at `now`.
    pub(super) fn replace(self, item: &mut LibraryItem, now: i64) {
        if !item.kind_set {
            item.kind = self.described.kind;
        }
        item.objects = self.described.objects;
        item.xml = self.described.xml;
        item.no_thumb = self.thumb.is_none();
        item.thumb = self.thumb;
        item.snippet = self.snippet;
        item.modified = Some(now);
        item.problem = None;
    }
}

/// The document in `snippet`, or why it can't be read, in English.
fn document(snippet: &str) -> std::result::Result<Document, String> {
    crate::asset_io::install();
    from_bytes(&base64_decode(snippet)).map_err(|e| e.to_string())
}

pub(super) fn describe(snippet: &str) -> std::result::Result<Described, String> {
    Described::of(&document(snippet)?).ok_or_else(|| "it has no objects".into())
}

/// The objects of `item`, ready to be placed.
pub(super) fn source(item: &LibraryItem, command: &str) -> Result<SnippetSource> {
    // The name is only for files, whose extensions say what they are.
    SnippetSource::read("", &base64_decode(&item.snippet), None).map_err(|e| bad(command, format!("{}: {}", item.name, refused_for(&e))))
}

/// The thumbnail of the objects on the first spread of `document`. PSDs whose layers were chosen show as they are drawn
/// without waiting.
fn draw(document: &Document) -> Option<Arc<str>> {
    let bounds = copied_bounds(document)?;
    let side = f64::from(THUMB_SIDE);
    // Small objects aren't drawn larger than four pixels to a point.
    let scale = (side / bounds.width().max(bounds.height())).min(4.0);
    if !scale.is_finite() || scale <= 0.0 {
        return None;
    }
    let pixels = |points: f64| (points * scale).round().clamp(1.0, side) as u32;
    // A cache of its own: the stories here have the numbers of other stories in the open documents.
    let (png, ..) = drawn_png(document, &Cache::new(), bounds, (pixels(bounds.width()), pixels(bounds.height())), scale)?;
    Some(base64_encode(&png).into())
}

/// Draws the thumbnail of `item` if it hasn't one yet.
pub(super) fn add_thumb(item: &mut LibraryItem) {
    if item.thumb.is_none() && !item.no_thumb {
        item.thumb = document(&item.snippet).ok().and_then(|document| draw(&document));
        item.no_thumb = item.thumb.is_none();
    }
}

/// [`add_thumb`] for the first of `items` that need one.
pub(super) fn add_thumbs(items: &mut [LibraryItem]) {
    items.iter_mut().filter(|item| item.thumb.is_none() && !item.no_thumb && item.problem.is_none()).take(THUMBS_AT_ONCE).for_each(add_thumb);
}

/// Whether `thumb`, from a file, is a picture no larger than the ones stored here.
pub(super) fn is_thumb(thumb: &str) -> bool {
    // The signature, the length and name of the first chunk, then the width and height.
    let head = thumb.get(..32).map(base64_decode).unwrap_or_default();
    let side = |at: usize| head.get(at..at + 4).and_then(|b| b.try_into().ok()).map(u32::from_be_bytes);
    thumb.len() <= MAX_THUMB
        && head.starts_with(b"\x89PNG\r\n\x1a\n")
        && [16, 20].into_iter().all(|at| side(at).is_some_and(|side| (1..=THUMB_SIDE).contains(&side)))
}
