//! Layout menu and Pages/Layers panels: pages, spreads, parents, margins & columns, layers.

use designcraft_doc::{LAYER_COLORS, Layer, LayerId, Margins, SpreadId};
use serde_json::{Value, json};

use super::{CommandSpec, bad, cmd, has_doc, ok, str_param};
use crate::{Result, Session};

mod added_pages;
pub(crate) mod adjust;
mod duplicate_pages;
mod incoming_parents;
mod layers;
mod load_parents;
mod margins;
mod margins_columns;
mod move_parents;
mod other_document;
mod page_dims;
mod pages;
mod parent_make;
mod parent_offset;
mod parent_use;
mod parents;
mod registry;
mod sections;
mod thread_pages;

pub(crate) use added_pages::{reports_added_pages, update_added_pages};
pub(crate) use pages::{resize_pages, resize_pages_owned, with_adapted};
pub(super) use parents::{parent_page_target, parents_param};
pub use sections::chapter_numbering;

pub fn specs() -> Vec<CommandSpec> {
    let mut v = registry::specs();
    v.extend(other_document::specs());
    v.extend(move_parents::specs());
    v.extend(load_parents::specs());
    v.extend(parent_offset::specs());
    v
}

#[cfg(test)]
#[path = "parent_delete_tests.rs"]
mod parent_delete_tests;

#[cfg(test)]
#[path = "parent_resize_tests.rs"]
mod parent_resize_tests;
