//! File menu: new, open, save, place, export, close.

use std::sync::Arc;

use designcraft_doc::build::{NewDocument, PRESETS};
use designcraft_doc::{Asset, AssetId, Content, Document, Graphic, Item, ItemId, PdfCrop, Selection, Shape};
use designcraft_geom::{Affine, Rect, shapes};
use serde_json::{Value, json};

use super::{CommandSpec, always, bad, cmd, f64_or, has_doc, ok, str_param};
use crate::{DocState, EngineError, Result, Session};

mod bytes;
mod new;
mod open;
mod package;
mod place;
mod place_captions;
mod place_incoming;
mod place_layout;
mod place_pages;
mod place_snippet;
mod registry;
mod save;
mod snippets;

pub(crate) use bytes::as_saved;
pub use bytes::{DOCUMENT_SNIFF_BYTES, base64_decode, base64_encode, from_bytes, is_document, to_bytes, with_document_extension};
#[cfg(not(target_arch = "wasm32"))]
pub use open::{ReadDocument, read_document};
pub use open::{RecentPreview, recent_preview};
pub(crate) use open::{document_fonts, load_document_fonts, open_profiles};
pub use package::is_zipped_package;
pub(crate) use package::keep_font_scope;
pub(crate) use place::{
    crop_pdf, crop_pdf_from, document_of, natural_size, pdf_page, pdf_page_info, policy_color, prepare_placed, read_source, shown_graphic,
    validate_placement,
};
pub(crate) use place_incoming::{default_crop, missing_box};
pub use registry::specs;
pub(crate) use save::keep_title;
pub(crate) use snippets::{Copies, Form, Placement, delivered, place_sources, snippet_bytes, snippet_of};

#[cfg(test)]
thread_local! {
    /// Makes [`to_bytes`] fail on this thread, standing in for writer errors that need gigabytes to reach.
    pub(crate) static FAIL_TO_BYTES: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

#[cfg(test)]
pub(crate) mod eps_place_tests;
#[cfg(test)]
mod place_captions_tests;
#[cfg(test)]
mod place_cursor_tests;
#[cfg(test)]
mod place_import_tests;
#[cfg(test)]
mod place_layout_tests;
#[cfg(test)]
mod place_pages_tests;
#[cfg(test)]
mod place_replace_tests;
#[cfg(test)]
mod save_format_tests;
#[cfg(test)]
mod snippets_tests;
